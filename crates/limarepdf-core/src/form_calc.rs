//! Working out a form's calculated fields (#232), read without running anything: Acrobat's
//! `AFSimple_Calculate` (the sum, product, average, smallest or largest of fields), its
//! simplified field notation, and short scripts of fields' values, numbers, arithmetic,
//! comparisons and rounding, such as
//! `event.value = Math.round(rate.value * volume.value * 100) / 100;`. Each is read into
//! LimarePDF's own steps ([`Calculation`]) and worked out natively, as JavaScript works out
//! numbers and text. A script holding anything else (a function of its own, a loop, a date,
//! another field written) isn't read, and its field isn't worked out ([`NotDone`]).
//!
//! After every change to a form's values, the fields its calculation order (`/CO`) lists are
//! worked out in the same step ([`Pdf::work_out`]): each after the fields it reads, else in
//! the form's order, so the result is the one Acrobat's settles on; fields that work each
//! other out in a loop aren't. A field LimarePDF doesn't work out is emptied when it is
//! read-only, with the fields worked out from it, so that no old result is shown as current;
//! one that can be typed in keeps what was typed.
//!
//! `AFSimple_Calculate` and `AFMakeNumber` follow pdf.js's `aform.js` (Apache-2.0; read, not
//! copied), its published tests' expected values the tests' oracle; JavaScript's own rules are
//! checked against node running the tests' own scripts. A field's value is read as pdf.js reads
//! it (a number when its text is one, a decimal comma taken), but a value of spaces only stays
//! text; a calculation starts from its field's own value, as in Acrobat (pdf.js starts from
//! none, which would empty the fields that round what is typed in them).

use crate::budget::{TooComplex, Work};
use crate::form_scripts::{js_number, js_space, tokens_lines, Token, Trigger, MAX_SCRIPT};
use crate::form_write::empty;
use crate::forms::{self, LeftOut, Node, Reach};
use crate::{Field, FieldKind, FieldValue, Pdf};
use lopdf::ObjectId;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How deep a script's statements and expressions may nest, each operator of a run of them
/// a level: a deeper one isn't read.
const MAX_NESTING: usize = 64;

/// The steps working out a form's calculations may take, each statement, expression, field
/// read and character made a step: far more than any real form takes.
const CALC_STEPS: u64 = 1 << 24;

const WORKING_OUT: &str = "working out the form's calculations";

/// Names a script's variables can't take: JavaScript's own words, and the names of what
/// scripts call and read.
const RESERVED: &str = "AFMakeNumber AFSimple_Calculate Array Boolean Date Infinity Math NaN \
    Number Object String app arguments async await break case catch class color console const \
    continue debugger default delete display do else enum eval event export extends false finally \
    for function getField global globalThis if implements import in instanceof interface isNaN let \
    new null of package parseFloat parseInt private protected public return static super switch \
    this throw true try typeof undefined util var";

/// Whether `name` is one of the [`RESERVED`] names.
fn reserved(name: &str) -> bool {
    RESERVED.split_ascii_whitespace().any(|r| r == name)
}

/// How a field's value is worked out from others, as LimarePDF reads its calculation script
/// (`/AA /C`).
#[derive(Clone, Debug, PartialEq)]
pub struct Calculation {
    body: Vec<Stmt>,
    /// How many variables it has.
    vars: usize,
    reads: Vec<String>,
    /// Whether it reads its field's own value (`event.value`).
    own: bool,
    kind: CalcKind,
    notation: Option<String>,
}

/// What a calculation works out, as Acrobat's Calculate tab names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcKind {
    /// The sum of fields (`AFSimple_Calculate("SUM", …)`).
    Sum,
    /// Their product (`"PRD"`).
    Product,
    /// Their average (`"AVG"`).
    Average,
    /// The smallest of them (`"MIN"`).
    Smallest,
    /// The largest of them (`"MAX"`).
    Largest,
    /// A formula: in simplified field notation, or a script of its own.
    Formula,
}

impl Calculation {
    /// The fields it names, by full name, each once, in the order it names them: a parent's
    /// name stands for the fields under it.
    pub fn reads(&self) -> &[String] {
        &self.reads
    }

    pub fn kind(&self) -> CalcKind {
        self.kind
    }

    /// The formula in simplified field notation (`Line1 + Line2`), when written in it.
    pub fn notation(&self) -> Option<&str> {
        self.notation.as_deref()
    }

    /// Whether it reads the value of `field`, its own: then what is typed in the field counts
    /// (a calculation that rounds what was typed), else what it works out replaces it.
    pub fn reads_own(&self, field: &str) -> bool {
        self.own || (self.reads.iter()).any(|r| r == field || under(field, r))
    }
}

/// Whether the field named `name` is under the parent named `parent`.
fn under(name: &str, parent: &str) -> bool {
    (name.strip_prefix(parent)).is_some_and(|rest| rest.starts_with('.'))
}

#[derive(Clone, Debug, PartialEq)]
enum Stmt {
    /// A variable given a value.
    Var(usize, Expr),
    /// The field's own value given one: `event.value = …`.
    Own(Expr),
    /// A field's value given one, `f.value = …`: only its own may be.
    FieldValue(Expr, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// `AFSimple_Calculate`: the function, and the fields named.
    Simple(Simple, Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Simple {
    Sum,
    Product,
    Average,
    Min,
    Max,
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Lit(Val),
    Var(usize),
    /// `event.value`.
    Own,
    /// `this.getField("…")`, or `getField("…")`.
    Field(String),
    /// `.value`, or `.valueAsString` when true.
    Value(Box<Expr>, bool),
    Unary(Un, Box<Expr>),
    Binary(Bin, Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Fun, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Un {
    Neg,
    Plus,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Gt,
    Le,
    Ge,
}

/// What a script may call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fun {
    Round,
    Floor,
    Ceil,
    Abs,
    Min,
    Max,
    Number,
    ParseFloat,
    IsNaN,
    MakeNumber,
}

/// A value as JavaScript has it.
#[derive(Clone, Debug, PartialEq)]
enum Val {
    Num(f64),
    Str(String),
    Bool(bool),
    Null,
    Undefined,
    /// A field, by its full name.
    Field(String),
}

// Reading a script.

/// A calculation script, read as LimarePDF reads it: `Ok(None)` for one of nothing (spaces,
/// comments and semicolons), `Err(())` for one it doesn't read.
pub(crate) fn read_calculation(js: &str) -> Result<Option<Calculation>, ()> {
    if js.len() > MAX_SCRIPT {
        return Err(());
    }
    let toks = tokens_lines(js).ok_or(())?;
    if toks.iter().all(|t| t.0 == Token::Punct(';')) {
        return Ok(None);
    }
    let mut p = Parser {
        toks,
        at: 0,
        vars: Vec::new(),
        set: Vec::new(),
        depth: 0,
        reads: Vec::new(),
        own: false,
    };
    let body = p.statements(false)?;
    let kind = match body.as_slice() {
        [Stmt::Simple(s, _)] => match s {
            Simple::Sum => CalcKind::Sum,
            Simple::Product => CalcKind::Product,
            Simple::Average => CalcKind::Average,
            Simple::Min => CalcKind::Smallest,
            Simple::Max => CalcKind::Largest,
        },
        _ => CalcKind::Formula,
    };
    Ok(Some(Calculation {
        body,
        vars: p.vars.len(),
        reads: p.reads,
        own: p.own,
        kind,
        notation: notation(js),
    }))
}

/// The simplified field notation Acrobat keeps in a comment before the script it writes for
/// it: `/** BVCALC Line1 + Line2 EVCALC **/`.
fn notation(js: &str) -> Option<String> {
    let rest = js.trim_start().strip_prefix("/**")?.trim_start();
    let (n, _) = rest.strip_prefix("BVCALC")?.split_once("EVCALC")?;
    let n = n.trim();
    (!n.is_empty()).then(|| n.to_string())
}

type Read<T> = Result<T, ()>;

/// Reading a script's tokens into statements: refused at anything else.
struct Parser {
    toks: Vec<(Token, bool)>,
    at: usize,
    vars: Vec<String>,
    /// Whether each variable surely holds a value at this point of the script: one read
    /// before isn't, as it could hold another script's.
    set: Vec<bool>,
    depth: usize,
    reads: Vec<String>,
    own: bool,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.at).map(|t| &t.0)
    }

    fn next(&mut self) -> Read<Token> {
        let t = self.toks.get(self.at).ok_or(())?.0.clone();
        self.at += 1;
        Ok(t)
    }

    fn eat(&mut self, t: &Token) -> bool {
        let here = self.peek() == Some(t);
        self.at += usize::from(here);
        here
    }

    fn punct(&mut self, c: char) -> bool {
        self.eat(&Token::Punct(c))
    }

    fn word(&mut self, w: &str) -> bool {
        let here = matches!(self.peek(), Some(Token::Name(n)) if n == w);
        self.at += usize::from(here);
        here
    }

    fn expect(&mut self, c: char) -> Read<()> {
        self.punct(c).then_some(()).ok_or(())
    }

    fn expect_word(&mut self, w: &str) -> Read<()> {
        self.word(w).then_some(()).ok_or(())
    }

    /// `f` a level deeper, refused past [`MAX_NESTING`].
    fn nest<T>(&mut self, f: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        self.depth += 1;
        let out = match self.depth > MAX_NESTING {
            true => Err(()),
            false => f(self),
        };
        self.depth -= 1;
        out
    }

    /// The variable named `name`'s place, a new one when it has none.
    fn slot(&mut self, name: &str) -> usize {
        match self.vars.iter().position(|v| v == name) {
            Some(i) => i,
            None => {
                self.vars.push(name.into());
                self.set.push(false);
                self.vars.len() - 1
            }
        }
    }

    fn read_field(&mut self, name: &str) {
        if !self.reads.iter().any(|r| r == name) {
            self.reads.push(name.into());
        }
    }

    /// Statements up to the script's end, or up to the `}` closing a block, which is taken.
    fn statements(&mut self, block: bool) -> Read<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            match self.peek() {
                None if block => return Err(()),
                None => return Ok(out),
                Some(Token::Punct('}')) if block => {
                    self.at += 1;
                    return Ok(out);
                }
                _ => self.nest(|p| p.statement(&mut out))?,
            }
        }
    }

    fn statement(&mut self, out: &mut Vec<Stmt>) -> Read<()> {
        if self.punct(';') {
            return Ok(());
        }
        if self.punct('{') {
            out.extend(self.statements(true)?);
            return Ok(());
        }
        if self.word("var") {
            loop {
                let slot = match self.next()? {
                    Token::Name(n) if !reserved(&n) => self.slot(&n),
                    _ => return Err(()),
                };
                if self.punct('=') {
                    let e = self.expr()?;
                    self.set[slot] = true;
                    out.push(Stmt::Var(slot, e));
                }
                if !self.punct(',') {
                    return self.end();
                }
            }
        }
        if self.word("if") {
            self.expect('(')?;
            let cond = self.expr()?;
            self.expect(')')?;
            let before = self.set.clone();
            let mut then = Vec::new();
            self.nest(|p| p.statement(&mut then))?;
            let after = std::mem::replace(&mut self.set, before);
            self.set.resize(after.len(), false);
            let mut other = Vec::new();
            if self.word("else") {
                self.nest(|p| p.statement(&mut other))?;
            }
            // Surely set after it when set after both.
            for (i, s) in self.set.iter_mut().enumerate() {
                *s &= after.get(i).copied().unwrap_or(false);
            }
            out.push(Stmt::If(cond, then, other));
            return Ok(());
        }
        if self.word("AFSimple_Calculate") {
            let s = self.simple()?;
            out.push(s);
            return self.end();
        }
        if self.word("event") {
            self.expect('.')?;
            self.expect_word("value")?;
            self.expect('=')?;
            let e = self.expr()?;
            out.push(Stmt::Own(e));
            return self.end();
        }
        // A variable given a value; one never declared becomes one too, as in JavaScript.
        if let Some(Token::Name(n)) = self.peek() {
            let next = self.toks.get(self.at + 1);
            if next.is_some_and(|t| t.0 == Token::Punct('=')) && !reserved(n) {
                let n = n.clone();
                self.at += 2;
                let e = self.expr()?;
                let slot = self.slot(&n);
                self.set[slot] = true;
                out.push(Stmt::Var(slot, e));
                return self.end();
            }
        }
        // A field's value given one.
        let Expr::Value(field, false) = self.postfix()? else {
            return Err(());
        };
        self.expect('=')?;
        let e = self.expr()?;
        out.push(Stmt::FieldValue(*field, e));
        self.end()
    }

    /// The end of a statement: a semicolon or, where JavaScript puts one left out, a line end
    /// (before what can't go on with the statement), a `}` or the script's end.
    fn end(&mut self) -> Read<()> {
        if self.punct(';') {
            return Ok(());
        }
        match self.toks.get(self.at) {
            None | Some((Token::Punct('}'), _)) => Ok(()),
            // On the next line, these would go on with the statement in JavaScript.
            Some((Token::Punct('(' | '['), _)) => Err(()),
            Some((_, line)) => line.then_some(()).ok_or(()),
        }
    }

    /// `AFSimple_Calculate("SUM", new Array("A", "B"))`, its name taken: its function and the
    /// fields named, in an array or in a string listing them ("A, B").
    fn simple(&mut self) -> Read<Stmt> {
        self.expect('(')?;
        let Token::Str(f) = self.next()? else {
            return Err(());
        };
        let f = match f.as_str() {
            "SUM" => Simple::Sum,
            "PRD" => Simple::Product,
            "AVG" => Simple::Average,
            "MIN" => Simple::Min,
            "MAX" => Simple::Max,
            _ => return Err(()),
        };
        self.expect(',')?;
        let names: Vec<String> = match self.next()? {
            // As `AFMakeArrayFromList`: split at each comma, and one space after it.
            Token::Str(list) => (list.split(',').enumerate())
                .map(|(i, n)| match i {
                    0 => n,
                    _ => n.strip_prefix(' ').unwrap_or(n),
                })
                .map(str::to_string)
                .collect(),
            Token::Name(n) if n == "new" => {
                self.expect_word("Array")?;
                self.expect('(')?;
                self.strings(')')?
            }
            Token::Punct('[') => self.strings(']')?,
            _ => return Err(()),
        };
        self.expect(')')?;
        for n in &names {
            self.read_field(n);
        }
        Ok(Stmt::Simple(f, names))
    }

    /// Strings joined by commas, up to `close`, which is taken.
    fn strings(&mut self, close: char) -> Read<Vec<String>> {
        let mut out = Vec::new();
        if self.punct(close) {
            return Ok(out);
        }
        loop {
            let Token::Str(s) = self.next()? else {
                return Err(());
            };
            out.push(s);
            if self.punct(close) {
                return Ok(out);
            }
            self.expect(',')?;
        }
    }

    fn expr(&mut self) -> Read<Expr> {
        self.nest(|p| {
            let c = p.binary(0)?;
            if !p.punct('?') {
                return Ok(c);
            }
            let a = p.expr()?;
            p.expect(':')?;
            let b = p.expr()?;
            Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)))
        })
    }

    /// A run of operands at precedence `level` and above, joined by its operators from the
    /// left: a level deeper for each operator, as the steps it makes nest.
    fn binary(&mut self, level: usize) -> Read<Expr> {
        if level == LEVELS {
            return self.unary();
        }
        let mut e = self.binary(level + 1)?;
        let depth = self.depth;
        while let Some(op) = self.peek().and_then(|t| operator(level, t)) {
            self.at += 1;
            self.depth += 1;
            if self.depth > MAX_NESTING {
                return Err(());
            }
            let r = Box::new(self.binary(level + 1)?);
            let l = Box::new(e);
            e = match op {
                Op::And => Expr::And(l, r),
                Op::Or => Expr::Or(l, r),
                Op::Bin(b) => Expr::Binary(b, l, r),
            };
        }
        self.depth = depth;
        Ok(e)
    }

    fn unary(&mut self) -> Read<Expr> {
        let op = match self.peek() {
            Some(Token::Punct('-')) => Un::Neg,
            Some(Token::Punct('+')) => Un::Plus,
            Some(Token::Punct('!')) => Un::Not,
            _ => return self.postfix(),
        };
        self.at += 1;
        let e = self.nest(|p| p.unary())?;
        Ok(Expr::Unary(op, Box::new(e)))
    }

    /// A value, with `.value` or `.valueAsString` read from it.
    fn postfix(&mut self) -> Read<Expr> {
        let mut e = self.primary()?;
        let depth = self.depth;
        while self.punct('.') {
            let text = match self.next()? {
                Token::Name(n) if n == "value" => false,
                Token::Name(n) if n == "valueAsString" => true,
                _ => return Err(()),
            };
            self.depth += 1;
            if self.depth > MAX_NESTING {
                return Err(());
            }
            e = Expr::Value(Box::new(e), text);
        }
        self.depth = depth;
        Ok(e)
    }

    fn primary(&mut self) -> Read<Expr> {
        Ok(match self.next()? {
            Token::Num(n) => Expr::Lit(Val::Num(n)),
            Token::Str(s) => Expr::Lit(Val::Str(s)),
            Token::Punct('(') => {
                let e = self.expr()?;
                self.expect(')')?;
                e
            }
            Token::Name(n) => match n.as_str() {
                "true" => Expr::Lit(Val::Bool(true)),
                "false" => Expr::Lit(Val::Bool(false)),
                "null" => Expr::Lit(Val::Null),
                "event" => {
                    self.expect('.')?;
                    self.expect_word("value")?;
                    self.own = true;
                    Expr::Own
                }
                "this" => {
                    self.expect('.')?;
                    self.expect_word("getField")?;
                    self.field()?
                }
                "getField" => self.field()?,
                "Math" => {
                    self.expect('.')?;
                    let f = match self.next()? {
                        Token::Name(m) => match m.as_str() {
                            "round" => Fun::Round,
                            "floor" => Fun::Floor,
                            "ceil" => Fun::Ceil,
                            "abs" => Fun::Abs,
                            "min" => Fun::Min,
                            "max" => Fun::Max,
                            _ => return Err(()),
                        },
                        _ => return Err(()),
                    };
                    Expr::Call(f, self.args()?)
                }
                "Number" => Expr::Call(Fun::Number, self.args()?),
                "parseFloat" => Expr::Call(Fun::ParseFloat, self.args()?),
                "isNaN" => Expr::Call(Fun::IsNaN, self.args()?),
                "AFMakeNumber" => Expr::Call(Fun::MakeNumber, self.args()?),
                n if reserved(n) => return Err(()),
                n => {
                    let slot = self.vars.iter().position(|v| v == n).ok_or(())?;
                    if !self.set[slot] {
                        return Err(());
                    }
                    Expr::Var(slot)
                }
            },
            _ => return Err(()),
        })
    }

    /// `("name")` after `getField`: the field it names.
    fn field(&mut self) -> Read<Expr> {
        self.expect('(')?;
        let Token::Str(name) = self.next()? else {
            return Err(());
        };
        self.expect(')')?;
        self.read_field(&name);
        Ok(Expr::Field(name))
    }

    /// A call's arguments, in brackets.
    fn args(&mut self) -> Read<Vec<Expr>> {
        self.expect('(')?;
        let mut out = Vec::new();
        if self.punct(')') {
            return Ok(out);
        }
        loop {
            out.push(self.expr()?);
            if self.punct(')') {
                return Ok(out);
            }
            self.expect(',')?;
        }
    }
}

/// How many levels of precedence [`operator`] has.
const LEVELS: usize = 6;

enum Op {
    And,
    Or,
    Bin(Bin),
}

/// The operator `t` is at precedence `level`, from `||` (0) to `*` and `/` (5), if it is one.
fn operator(level: usize, t: &Token) -> Option<Op> {
    Some(match (level, t) {
        (0, Token::Op("||")) => Op::Or,
        (1, Token::Op("&&")) => Op::And,
        (2, Token::Op("==")) => Op::Bin(Bin::Eq),
        (2, Token::Op("!=")) => Op::Bin(Bin::Ne),
        (2, Token::Op("===")) => Op::Bin(Bin::StrictEq),
        (2, Token::Op("!==")) => Op::Bin(Bin::StrictNe),
        (3, Token::Punct('<')) => Op::Bin(Bin::Lt),
        (3, Token::Punct('>')) => Op::Bin(Bin::Gt),
        (3, Token::Op("<=")) => Op::Bin(Bin::Le),
        (3, Token::Op(">=")) => Op::Bin(Bin::Ge),
        (4, Token::Punct('+')) => Op::Bin(Bin::Add),
        (4, Token::Punct('-')) => Op::Bin(Bin::Sub),
        (5, Token::Punct('*')) => Op::Bin(Bin::Mul),
        (5, Token::Punct('/')) => Op::Bin(Bin::Div),
        _ => return None,
    })
}

// Working one out.

/// Why working a calculation out stopped.
#[derive(Debug)]
pub(crate) enum Stop {
    /// It can't work on these fields: it reads one the form doesn't have, uses a field as a
    /// number or text, writes another field, or gives its field no value.
    Fails,
    Work(TooComplex),
}

impl From<TooComplex> for Stop {
    fn from(e: TooComplex) -> Stop {
        Stop::Work(e)
    }
}

/// The form's fields' values as calculations read them: each field's text (`valueAsString`)
/// by its full name, the first field of a name's, with its place in the form, kept up to date
/// as fields are worked out.
pub(crate) struct Values {
    by_name: BTreeMap<String, (usize, String)>,
}

impl Values {
    /// The fields' names and texts, in the form's order.
    pub(crate) fn new(fields: impl IntoIterator<Item = (String, String)>) -> Values {
        let mut by_name = BTreeMap::new();
        for (i, (name, text)) in fields.into_iter().enumerate() {
            by_name.entry(name).or_insert((i, text));
        }
        Values { by_name }
    }

    pub(crate) fn set(&mut self, name: &str, text: String) {
        if let Some(v) = self.by_name.get_mut(name) {
            v.1 = text;
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.by_name.get(name).map(|v| v.1.as_str())
    }

    /// Whether a field has the name `name`, or is under a parent of that name.
    fn exists(&self, name: &str) -> bool {
        self.get(name).is_some() || self.kids(name).next().is_some()
    }

    /// The fields under the parent named `name`, by name.
    fn kids<'a>(&'a self, name: &str) -> impl Iterator<Item = (&'a String, &'a (usize, String))> {
        let prefix = format!("{name}.");
        (self.by_name.range(prefix.clone()..)).take_while(move |(k, _)| k.starts_with(&prefix))
    }

    /// The fields `name` names, by their place in the form, in its order: the field of that
    /// name, or those under a parent of that name.
    pub(crate) fn places(&self, name: &str, work: &mut Work) -> Result<Vec<usize>, TooComplex> {
        if let Some(v) = self.by_name.get(name) {
            return Ok(vec![v.0]);
        }
        let mut out = Vec::new();
        for (_, v) in self.kids(name) {
            work.take(1)?;
            out.push(v.0);
        }
        out.sort_unstable();
        Ok(out)
    }

    /// The texts of the fields `name` names ([`Values::places`]).
    fn texts(&self, name: &str, work: &mut Work) -> Result<Vec<&str>, TooComplex> {
        if let Some(t) = self.get(name) {
            return Ok(vec![t]);
        }
        let mut out: Vec<(usize, &str)> = Vec::new();
        for (_, v) in self.kids(name) {
            work.take(1)?;
            out.push((v.0, &v.1));
        }
        out.sort_unstable_by_key(|v| v.0);
        Ok(out.into_iter().map(|v| v.1).collect())
    }
}

impl Calculation {
    /// What the calculation gives the field named `own` when the form's fields hold `values`
    /// (its own among them): the field's new text, as JavaScript writes the value given it. A
    /// script that gives it none leaves it as it is.
    pub(crate) fn run(&self, own: &str, values: &Values, work: &mut Work) -> Result<String, Stop> {
        let text = values.get(own).unwrap_or_default().to_string();
        let mut m = Machine {
            name: own,
            values,
            own: field_val(&text),
            given: false,
            vars: vec![Val::Undefined; self.vars],
            work,
        };
        m.exec(&self.body)?;
        if !m.given {
            return Ok(text);
        }
        match m.own {
            Val::Num(x) => Ok(js_number(x)),
            Val::Str(s) => Ok(s),
            Val::Bool(b) => Ok(b.to_string()),
            Val::Null | Val::Undefined | Val::Field(_) => Err(Stop::Fails),
        }
    }
}

/// Working a calculation out.
struct Machine<'a> {
    /// Its field's name.
    name: &'a str,
    values: &'a Values,
    /// Its field's value, as the script has it.
    own: Val,
    /// Whether the script gave its field a value.
    given: bool,
    vars: Vec<Val>,
    work: &'a mut Work,
}

impl Machine<'_> {
    fn exec(&mut self, body: &[Stmt]) -> Result<(), Stop> {
        for s in body {
            self.work.take(1)?;
            match s {
                Stmt::Var(slot, e) => self.vars[*slot] = self.eval(e)?,
                Stmt::Own(e) => {
                    self.own = self.eval(e)?;
                    self.given = true;
                }
                Stmt::FieldValue(f, e) => {
                    match self.eval(f)? {
                        Val::Field(n) if n == self.name => {}
                        _ => return Err(Stop::Fails),
                    }
                    self.own = self.eval(e)?;
                    self.given = true;
                }
                Stmt::If(c, then, other) => {
                    let c = self.eval(c)?;
                    self.exec(if truthy(&c) { then } else { other })?;
                }
                Stmt::Simple(f, names) => {
                    self.own = Val::Num(self.simple(*f, names)?);
                    self.given = true;
                }
            }
        }
        Ok(())
    }

    /// What `e` gives, each step charged, and the text each gives by its length.
    fn eval(&mut self, e: &Expr) -> Result<Val, Stop> {
        self.work.take(1)?;
        let v = self.value_of(e)?;
        self.work.take(size(&v))?;
        Ok(v)
    }

    fn value_of(&mut self, e: &Expr) -> Result<Val, Stop> {
        Ok(match e {
            Expr::Lit(v) => v.clone(),
            Expr::Var(slot) => self.vars[*slot].clone(),
            Expr::Own => self.own.clone(),
            // `getField` gives null for a name no field has.
            Expr::Field(n) => match n == self.name || self.values.exists(n) {
                true => Val::Field(n.clone()),
                false => Val::Null,
            },
            Expr::Value(f, as_text) => match self.eval(f)? {
                Val::Field(n) if n == self.name => match as_text {
                    true => Val::Str(text(&self.own)?),
                    false => self.own.clone(),
                },
                Val::Field(n) => {
                    // A parent's value isn't one LimarePDF reads.
                    let t = self.values.get(&n).ok_or(Stop::Fails)?;
                    self.work.take(t.len() as u64)?;
                    match as_text {
                        true => Val::Str(t.to_string()),
                        false => field_val(t),
                    }
                }
                _ => return Err(Stop::Fails),
            },
            Expr::Unary(op, x) => {
                let v = self.eval(x)?;
                match op {
                    Un::Neg => Val::Num(-number(&v)?),
                    Un::Plus => Val::Num(number(&v)?),
                    Un::Not => Val::Bool(!truthy(&v)),
                }
            }
            Expr::And(a, b) => {
                let l = self.eval(a)?;
                match truthy(&l) {
                    true => self.eval(b)?,
                    false => l,
                }
            }
            Expr::Or(a, b) => {
                let l = self.eval(a)?;
                match truthy(&l) {
                    true => l,
                    false => self.eval(b)?,
                }
            }
            Expr::Binary(op, a, b) => {
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                self.binary(*op, &l, &r)?
            }
            Expr::Cond(c, a, b) => {
                let c = self.eval(c)?;
                match truthy(&c) {
                    true => self.eval(a)?,
                    false => self.eval(b)?,
                }
            }
            Expr::Call(f, args) => {
                let mut vs = Vec::with_capacity(args.len());
                for a in args {
                    let v = self.eval(a)?;
                    self.work.take(size(&v))?;
                    vs.push(v);
                }
                call(*f, &vs)?
            }
        })
    }

    fn binary(&mut self, op: Bin, l: &Val, r: &Val) -> Result<Val, Stop> {
        self.work.take(size(l) + size(r))?;
        let num = |f: fn(f64, f64) -> f64| -> Result<Val, Stop> {
            Ok(Val::Num(f(number(l)?, number(r)?)))
        };
        Ok(match op {
            Bin::Add if matches!(l, Val::Str(_)) || matches!(r, Val::Str(_)) => {
                let (a, b) = (text(l)?, text(r)?);
                self.work.take((a.len() + b.len()) as u64)?;
                Val::Str(a + &b)
            }
            Bin::Add => num(|a, b| a + b)?,
            Bin::Sub => num(|a, b| a - b)?,
            Bin::Mul => num(|a, b| a * b)?,
            Bin::Div => num(|a, b| a / b)?,
            Bin::Eq => Val::Bool(loose_eq(l, r)?),
            Bin::Ne => Val::Bool(!loose_eq(l, r)?),
            Bin::StrictEq => Val::Bool(strict_eq(l, r)),
            Bin::StrictNe => Val::Bool(!strict_eq(l, r)),
            Bin::Lt => Val::Bool(less(l, r)? == Some(true)),
            Bin::Gt => Val::Bool(less(r, l)? == Some(true)),
            Bin::Le => Val::Bool(less(r, l)? == Some(false)),
            Bin::Ge => Val::Bool(less(l, r)? == Some(false)),
        })
    }

    /// `AFSimple_Calculate`, as pdf.js's: each field named, or under a parent named, read as a
    /// number (0 when it isn't one), names no field has passed over; 0 when none is read; the
    /// result rounded to six decimals.
    fn simple(&mut self, f: Simple, names: &[String]) -> Result<f64, Stop> {
        let mut xs = Vec::new();
        for n in names {
            self.work.take(1)?;
            for t in self.values.texts(n, self.work)? {
                self.work.take(t.len() as u64)?;
                xs.push(make_number(&field_val(t)).unwrap_or(0.0));
            }
        }
        if xs.is_empty() {
            return Ok(0.0);
        }
        let x = match f {
            Simple::Sum => exact_sum(&xs),
            Simple::Average => exact_sum(&xs) / xs.len() as f64,
            Simple::Product => xs.iter().fold(1.0, |p, x| p * x),
            Simple::Min => js_min(&xs),
            Simple::Max => js_max(&xs),
        };
        Ok(js_round(1e6 * x) / 1e6)
    }
}

/// A field's value as a calculation reads it (`.value`), from its text: a number when the
/// text is one (trimmed, its first comma a point, as pdf.js reads it), else the text; empty,
/// and spaces only, stay text.
fn field_val(text: &str) -> Val {
    let t = js_trim(text).replacen(',', ".", 1);
    match t.is_empty() || string_to_number(&t).is_nan() {
        true => Val::Str(text.into()),
        false => Val::Num(parse_float(&t)),
    }
}

/// What working on `v` costs: its length when it is text.
fn size(v: &Val) -> u64 {
    match v {
        Val::Str(s) | Val::Field(s) => s.len() as u64,
        _ => 0,
    }
}

/// `v` as JavaScript writes it as text (`String(v)`); a field isn't.
fn text(v: &Val) -> Result<String, Stop> {
    Ok(match v {
        Val::Num(x) => js_number(*x),
        Val::Str(s) => s.clone(),
        Val::Bool(b) => b.to_string(),
        Val::Null => "null".into(),
        Val::Undefined => "undefined".into(),
        Val::Field(_) => return Err(Stop::Fails),
    })
}

/// `v` as JavaScript reads it as a number (`Number(v)`); a field isn't.
fn number(v: &Val) -> Result<f64, Stop> {
    Ok(match v {
        Val::Num(x) => *x,
        Val::Str(s) => string_to_number(s),
        Val::Bool(b) => f64::from(u8::from(*b)),
        Val::Null => 0.0,
        Val::Undefined => f64::NAN,
        Val::Field(_) => return Err(Stop::Fails),
    })
}

fn truthy(v: &Val) -> bool {
    match v {
        Val::Num(x) => *x != 0.0 && !x.is_nan(),
        Val::Str(s) => !s.is_empty(),
        Val::Bool(b) => *b,
        Val::Null | Val::Undefined => false,
        Val::Field(_) => true,
    }
}

/// `a == b`, as JavaScript compares: a number and text as numbers, true and false as 1 and 0,
/// null and undefined only each other. A field with anything but a field, null or undefined
/// isn't compared.
fn loose_eq(a: &Val, b: &Val) -> Result<bool, Stop> {
    use Val::*;
    Ok(match (a, b) {
        (Num(x), Num(y)) => x == y,
        (Str(x), Str(y)) => x == y,
        (Bool(x), Bool(y)) => x == y,
        (Field(x), Field(y)) => x == y,
        (Null | Undefined, Null | Undefined) => true,
        (Null | Undefined, _) | (_, Null | Undefined) => false,
        (Num(x), Str(s)) | (Str(s), Num(x)) => *x == string_to_number(s),
        (Bool(x), _) => loose_eq(&Num(f64::from(u8::from(*x))), b)?,
        (_, Bool(y)) => loose_eq(a, &Num(f64::from(u8::from(*y))))?,
        (Field(_), _) | (_, Field(_)) => return Err(Stop::Fails),
    })
}

/// `a === b`.
fn strict_eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Null, Val::Null) | (Val::Undefined, Val::Undefined) => true,
        _ => a == b && !matches!(a, Val::Num(_)),
    }
}

/// Whether `a < b`, as JavaScript compares: text with text by its UTF-16 code units, else as
/// numbers; `None` when one isn't a number (NaN).
fn less(a: &Val, b: &Val) -> Result<Option<bool>, Stop> {
    if let (Val::Str(x), Val::Str(y)) = (a, b) {
        return Ok(Some(x.encode_utf16().lt(y.encode_utf16())));
    }
    let (x, y) = (number(a)?, number(b)?);
    Ok((!x.is_nan() && !y.is_nan()).then_some(x < y))
}

fn call(f: Fun, args: &[Val]) -> Result<Val, Stop> {
    let first = args.first().unwrap_or(&Val::Undefined);
    Ok(match f {
        Fun::Round => Val::Num(js_round(number(first)?)),
        Fun::Floor => Val::Num(number(first)?.floor()),
        Fun::Ceil => Val::Num(number(first)?.ceil()),
        Fun::Abs => Val::Num(number(first)?.abs()),
        Fun::Min | Fun::Max => {
            let xs: Vec<f64> = (args.iter()).map(number).collect::<Result<_, Stop>>()?;
            Val::Num(match f {
                Fun::Min => js_min(&xs),
                _ => js_max(&xs),
            })
        }
        Fun::Number if args.is_empty() => Val::Num(0.0),
        Fun::Number => Val::Num(number(first)?),
        Fun::ParseFloat => Val::Num(parse_float(&text(first)?)),
        Fun::IsNaN => Val::Bool(number(first)?.is_nan()),
        Fun::MakeNumber => make_number(first).map_or(Val::Null, Val::Num),
    })
}

/// `AFMakeNumber`, as pdf.js's: a number as it is; text trimmed, its first comma a point, and
/// read as `parseFloat` reads it, `None` (null) when that isn't a finite number; `None` for
/// anything else.
fn make_number(v: &Val) -> Option<f64> {
    match v {
        Val::Num(x) => Some(*x),
        Val::Str(s) => {
            let x = parse_float(&js_trim(s).replacen(',', ".", 1));
            x.is_finite().then_some(x)
        }
        _ => None,
    }
}

// Numbers as JavaScript has them.

fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

/// `Math.round`: the nearest whole number, a half going up (towards +∞); −0 kept, and one
/// from −0.5 up to 0 is −0.
fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let f = x.floor();
    // `x - f` is exact.
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    match r == 0.0 && x < 0.0 {
        true => -0.0,
        false => r,
    }
}

/// `Math.min`: NaN with a NaN among them, −0 below 0, +∞ for none.
fn js_min(xs: &[f64]) -> f64 {
    let mut out = f64::INFINITY;
    for &x in xs {
        if x.is_nan() {
            return f64::NAN;
        }
        if x < out || x == 0.0 && out == 0.0 && x.is_sign_negative() {
            out = x;
        }
    }
    out
}

/// `Math.max`: NaN with a NaN among them, 0 above −0, −∞ for none.
fn js_max(xs: &[f64]) -> f64 {
    let mut out = f64::NEG_INFINITY;
    for &x in xs {
        if x.is_nan() {
            return f64::NAN;
        }
        if x > out || x == 0.0 && out == 0.0 && x.is_sign_positive() {
            out = x;
        }
    }
    out
}

/// Text as JavaScript reads it as a number (`Number("…")`): trimmed, empty as 0, a decimal
/// number (`.5`, `5.`, `1e3`, signed or not), `Infinity`, or whole digits in base 16, 8 or 2
/// (`0x1A`, `0o17`, `0b11`, unsigned); NaN for anything else.
pub(crate) fn string_to_number(s: &str) -> f64 {
    let t = js_trim(s);
    match t {
        "" => return 0.0,
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let b = t.as_bytes();
    if b.len() > 2 && b[0] == b'0' {
        let radix = match b[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix != 0 {
            return whole_in(&t[2..], radix);
        }
    }
    match decimal_prefix(t) {
        Some(n) if n == t.len() => t.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// `parseFloat`: the decimal number (or `Infinity`) text starts with after its spaces; NaN
/// when it starts with none.
pub(crate) fn parse_float(s: &str) -> f64 {
    let t = s.trim_start_matches(js_space);
    let (sign, rest) = match t.as_bytes().first() {
        Some(b'-') => (-1.0, &t[1..]),
        Some(b'+') => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    if rest.starts_with("Infinity") {
        return sign * f64::INFINITY;
    }
    match decimal_prefix(t) {
        Some(n) => t[..n].parse().unwrap_or(f64::NAN),
        None => f64::NAN,
    }
}

/// How long the decimal number `t` starts with is, as JavaScript reads one: a sign, digits
/// with a point or after one, and an exponent when digits follow its `e`; `None` for none.
fn decimal_prefix(t: &str) -> Option<usize> {
    let b = t.as_bytes();
    let digits = |i: &mut usize| {
        let start = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i - start
    };
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let mut n = digits(&mut i);
    if b.get(i) == Some(&b'.') && (n > 0 || b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
        i += 1;
        n += digits(&mut i);
    }
    if n == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if digits(&mut j) > 0 {
            i = j;
        }
    }
    Some(i)
}

/// Whole digits `d` in base `radix` (2, 8 or 16), rounded once to the nearest number; NaN for
/// none, or for a character that isn't one.
fn whole_in(d: &str, radix: u32) -> f64 {
    if d.is_empty() || !d.chars().all(|c| c.is_digit(radix)) {
        return f64::NAN;
    }
    let bits = radix.trailing_zeros();
    // The first 120 bits or more taken whole, the rest counted and kept as one bit, which is
    // all rounding needs of them.
    let (mut acc, mut scale, mut rest) = (0u128, 0i32, false);
    for c in d.trim_start_matches('0').chars() {
        let v = u128::from(c.to_digit(radix).unwrap_or(0));
        if acc < 1 << (127 - bits) {
            acc = acc << bits | v;
        } else {
            scale = scale.saturating_add(bits as i32);
            rest |= v != 0;
        }
    }
    if rest {
        acc |= 1;
    }
    (acc as f64) * 2f64.powi(scale)
}

/// The sum of `xs`, exact and then rounded once to the nearest number (a tie to the even one),
/// as JavaScript's `Math.sumPrecise` gives it, pdf.js's sum and average: NaN with a NaN, or
/// both infinities, among them; an infinity with one; −0 only when all are −0.
fn exact_sum(xs: &[f64]) -> f64 {
    let plus = xs.contains(&f64::INFINITY);
    let minus = xs.contains(&f64::NEG_INFINITY);
    if xs.iter().any(|x| x.is_nan()) || plus && minus {
        return f64::NAN;
    }
    if plus {
        return f64::INFINITY;
    }
    if minus {
        return f64::NEG_INFINITY;
    }
    // A whole number of 2⁻¹⁰⁷⁴ units in two's complement: 36 words of 64 bits hold any finite
    // number's 2098 bits, a sum of up to 2⁶⁰ of them, and the sign.
    const WORDS: usize = 36;
    let mut acc = [0u64; WORDS];
    for &x in xs {
        let bits = x.to_bits();
        let exp = ((bits >> 52) & 0x7ff) as usize;
        let frac = bits & ((1 << 52) - 1);
        let (mant, shift) = match exp {
            0 => (frac, 0),
            e => (frac | 1 << 52, e - 1),
        };
        if mant == 0 {
            continue;
        }
        let (word, bit) = (shift / 64, shift % 64);
        let lo = mant << bit;
        let hi = if bit == 0 { 0 } else { mant >> (64 - bit) };
        add_at(&mut acc, word, lo, hi, x < 0.0);
    }
    let negative = acc[WORDS - 1] >> 63 == 1;
    if negative {
        let mut carry = true;
        for w in acc.iter_mut() {
            let (s, c) = (!*w).overflowing_add(u64::from(carry));
            *w = s;
            carry = c;
        }
    }
    let Some(top) = acc.iter().rposition(|&w| w != 0) else {
        let all_minus = xs.iter().all(|x| x.is_sign_negative());
        return if all_minus { -0.0 } else { 0.0 };
    };
    let bit = |k: usize| acc[k / 64] >> (k % 64) & 1 == 1;
    // The highest bit set, in units: the number is 2^(h − 1074) and more.
    let h = top * 64 + 63 - acc[top].leading_zeros() as usize;
    let magnitude = if h < 53 {
        // Exact: a multiple of the smallest number below 2⁵³ of it.
        (acc[0] as f64) * f64::from_bits(1)
    } else {
        // The 53 highest bits, rounded on the rest.
        let low = h - 52;
        let highest = (low..=h).rev();
        let mut mant = highest.fold(0u64, |m, k| m << 1 | u64::from(bit(k)));
        let half = bit(low - 1);
        let more = (0..low - 1).any(bit);
        let mut e = h as i64 - 1074;
        if half && (more || mant & 1 == 1) {
            mant += 1;
            if mant == 1 << 53 {
                mant >>= 1;
                e += 1;
            }
        }
        match e > 1023 {
            true => f64::INFINITY,
            false => f64::from_bits(((e + 1023) as u64) << 52 | (mant & ((1 << 52) - 1))),
        }
    };
    if negative {
        -magnitude
    } else {
        magnitude
    }
}

/// Add (or, when `minus`, take away) `hi:lo`, placed at word `at`, to the two's complement
/// number `acc`.
fn add_at(acc: &mut [u64], at: usize, lo: u64, hi: u64, minus: bool) {
    let mut carry = false;
    for (i, w) in acc.iter_mut().enumerate().skip(at) {
        let v = match i - at {
            0 => lo,
            1 => hi,
            _ if !carry => break,
            _ => 0,
        };
        let (s, c1, c2) = match minus {
            false => {
                let (s, c1) = w.overflowing_add(v);
                let (s, c2) = s.overflowing_add(u64::from(carry));
                (s, c1, c2)
            }
            true => {
                let (s, c1) = w.overflowing_sub(v);
                let (s, c2) = s.overflowing_sub(u64::from(carry));
                (s, c1, c2)
            }
        };
        *w = s;
        carry = c1 || c2;
    }
}

// The form's calculations.

/// A field the form works out from others ([`Pdf::calculations`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calculated {
    pub name: String,
    /// Why LimarePDF doesn't work it out, if it doesn't. It is then emptied when the form's
    /// values change, when it is read-only, and keeps what is typed in it when it isn't.
    pub not_done: Option<NotDone>,
}

/// Why LimarePDF doesn't work a calculated field out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotDone {
    /// Its script isn't one LimarePDF reads.
    Script,
    /// It and other fields work each other out, in a loop.
    Loop,
    /// Its script can't work on this form: it reads a field the form doesn't have, uses a
    /// field as a number, writes another field, or gives its field no value.
    Fails,
    /// It is worked out from the field named, which LimarePDF doesn't work out and empties.
    Reads(String),
    /// A hybrid form's XFA scripts work it out, in Adobe Reader.
    Xfa,
}

impl NotDone {
    /// Why, for people, after "LimarePDF can't work this field out: ".
    pub fn said(&self) -> String {
        match self {
            NotDone::Script => "its script does more than LimarePDF reads".into(),
            NotDone::Loop => "it and other fields work each other out, in a loop".into(),
            NotDone::Fails => "its script reads a field this form doesn't have, or does more \
                               than give the field a value"
                .into(),
            NotDone::Reads(n) => format!(
                "it is worked out from \"{}\", which LimarePDF can't work out",
                crate::display_line(n, 60)
            ),
            NotDone::Xfa => "Adobe Reader works it out, with the form's XFA scripts".into(),
        }
    }
}

/// Whether two values are the same as a calculation reads them: text that is the same number
/// (`12.50` and `12.5`), or the same.
pub(crate) fn same_value(a: &FieldValue, b: &FieldValue) -> bool {
    match (a, b) {
        (FieldValue::Text(x), FieldValue::Text(y)) => {
            x == y || matches!((field_val(x), field_val(y)), (Val::Num(m), Val::Num(n)) if m == n)
        }
        _ => a == b,
    }
}

/// A field's value as a calculation reads it, as text (`valueAsString`): a checkbox's export
/// value or Off, a radio group's or list's choice. A password isn't read: it is never kept.
fn js_text(field: &Field, v: &FieldValue) -> String {
    match (&field.kind, v) {
        (FieldKind::Text { password: true, .. }, _) => String::new(),
        (_, FieldValue::Text(t)) => t.clone(),
        (_, FieldValue::Check(true)) => (field.widgets.iter())
            .find_map(|w| w.export.clone())
            .unwrap_or_else(|| "Yes".into()),
        (_, FieldValue::Check(false)) => "Off".into(),
        (kind, FieldValue::Choice(c)) => c.first().cloned().unwrap_or_else(|| {
            let off = *kind == FieldKind::Radio;
            if off { "Off" } else { "" }.into()
        }),
        (_, FieldValue::None) => String::new(),
    }
}

/// Which of the calculated fields `left` holds are in a loop, each worked out, through others,
/// from itself (`reads` giving the fields each reads): the groups of two or more that Tarjan's
/// algorithm finds, each field in such a group reaching all the others. Without recursion.
fn in_loops(reads: &[Vec<usize>], left: &[bool], work: &mut Work) -> Result<Vec<bool>, TooComplex> {
    const NONE: usize = usize::MAX;
    let n = reads.len();
    let (mut index, mut low) = (vec![NONE; n], vec![0; n]);
    let (mut stack, mut on_stack) = (Vec::new(), vec![false; n]);
    let mut out = vec![false; n];
    let mut next = 0;
    for root in (0..n).filter(|&k| left[k]) {
        if index[root] != NONE {
            continue;
        }
        // The fields being looked at, each with the next of those it reads to look at.
        let mut path = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&(v, e)) = path.last() {
            work.take(1)?;
            if let Some(&w) = reads[v].get(e) {
                if let Some(top) = path.last_mut() {
                    top.1 += 1;
                }
                if !left[w] {
                    continue;
                }
                if index[w] == NONE {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    path.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            path.pop();
            if let Some(&(u, _)) = path.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                let mut group = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    group.push(w);
                    if w == v {
                        break;
                    }
                }
                if group.len() > 1 {
                    for w in group {
                        out[w] = true;
                    }
                }
            }
        }
    }
    Ok(out)
}

/// The calculated fields `order` (by their places in `all`), each with its calculation, or why
/// there is none LimarePDF reads.
fn with_calculations(
    all: &[(Field, Node)],
    order: Vec<usize>,
) -> Vec<(usize, Result<&Calculation, NotDone>)> {
    // One with no calculation of its own is worked out by the form's XFA scripts
    // ([`Pdf::calculated_fields`]).
    let calc = |i: usize| {
        let s = &all[i].0.scripts;
        (s.calculate.as_ref()).ok_or(match s.unread.contains(&Trigger::Calculate) {
            true => NotDone::Script,
            false => NotDone::Xfa,
        })
    };
    (order.into_iter()).map(|i| (i, calc(i))).collect()
}

/// The calculated fields each of `calcs` reads, by their places in `calcs`, each once (`texts`
/// naming the form's fields).
fn read_graph(
    calcs: &[(usize, Result<&Calculation, NotDone>)],
    texts: &Values,
    work: &mut Work,
) -> Result<Vec<Vec<usize>>, TooComplex> {
    let place: HashMap<usize, usize> = (calcs.iter().enumerate()).map(|(k, c)| (c.0, k)).collect();
    let mut reads: Vec<Vec<usize>> = vec![Vec::new(); calcs.len()];
    for (k, (_, c)) in calcs.iter().enumerate() {
        let Ok(c) = c else {
            continue;
        };
        for name in &c.reads {
            for i in texts.places(name, work)? {
                reads[k].extend(place.get(&i).filter(|&&d| d != k));
            }
        }
        reads[k].sort_unstable();
        reads[k].dedup();
    }
    Ok(reads)
}

/// The order calculated fields are worked out in, `reads` giving those each reads, by their
/// places: each once all it reads is worked out, the first in the form's order first. When
/// those left all wait, the fields in loops among them come next, each marked as in a loop
/// (not worked out), and those reading them after them.
fn work_order(reads: &[Vec<usize>], work: &mut Work) -> Result<Vec<(usize, bool)>, TooComplex> {
    let n = reads.len();
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, r) in reads.iter().enumerate() {
        for &d in r {
            readers[d].push(k);
        }
    }
    let mut waiting: Vec<usize> = reads.iter().map(Vec::len).collect();
    let mut ready: BTreeSet<usize> = (0..n).filter(|&k| waiting[k] == 0).collect();
    let (mut done, mut looped) = (vec![false; n], vec![false; n]);
    let mut out = Vec::with_capacity(n);
    loop {
        let Some(k) = ready.pop_first() else {
            let left: Vec<bool> = done.iter().map(|d| !d).collect();
            if !left.contains(&true) {
                break;
            }
            let mut l = in_loops(reads, &left, work)?;
            if !l.contains(&true) {
                // Never: what is left waits on a loop.
                l = left;
            }
            for k in (0..n).filter(|&k| l[k]) {
                looped[k] = true;
                ready.insert(k);
            }
            continue;
        };
        if done[k] {
            continue;
        }
        done[k] = true;
        work.take(1 + readers[k].len() as u64)?;
        for &r in &readers[k] {
            waiting[r] = waiting[r].saturating_sub(1);
            if waiting[r] == 0 && !done[r] {
                ready.insert(r);
            }
        }
        out.push((k, looped[k]));
    }
    Ok(out)
}

impl Pdf {
    /// The fields of `all` the form works out: those its calculation order (`/CO`) lists, by
    /// field or by widget, that have a calculation script, by their place in `all`, each once,
    /// in the form's order; then a hybrid form's fields of no calculation of their own that its
    /// XFA scripts work out (not a page number). Refused when one may be among the fields
    /// after those read (`left_out`).
    pub(crate) fn calculated_fields(
        &self,
        all: &[(Field, Node)],
        left_out: Option<LeftOut>,
    ) -> anyhow::Result<Vec<usize>> {
        let mut out = self.ordered_fields(all, left_out)?;
        for i in self.xfa_calculated(all) {
            let s = &all[i].0.scripts;
            let own = s.calculate.is_some() || s.unread.contains(&Trigger::Calculate);
            if !own && !out.contains(&i) {
                out.push(i);
            }
        }
        Ok(out)
    }

    /// The fields of `all` the calculation order (`/CO`) lists ([`Pdf::calculated_fields`]).
    fn ordered_fields(
        &self,
        all: &[(Field, Node)],
        left_out: Option<LeftOut>,
    ) -> anyhow::Result<Vec<usize>> {
        let co = (self.acro_form())
            .and_then(|f| f.get(b"CO").ok())
            .and_then(|o| self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok());
        let Some(co) = co else {
            return Ok(Vec::new());
        };
        let mut at: HashMap<ObjectId, usize> = HashMap::new();
        for (i, (_, n)) in all.iter().enumerate() {
            for &id in std::iter::once(&n.id).chain(&n.widgets) {
                at.entry(id).or_insert(i);
            }
        }
        let (mut seen, mut out) = (HashSet::new(), Vec::new());
        for o in co {
            let Ok(id) = o.as_reference() else {
                continue;
            };
            match at.get(&id) {
                Some(&i) if seen.insert(i) => {
                    let s = &all[i].0.scripts;
                    if s.calculate.is_some() || s.unread.contains(&Trigger::Calculate) {
                        out.push(i);
                    }
                }
                Some(_) => {}
                None if left_out == Some(LeftOut::Large) && self.doc.get_dictionary(id).is_ok() => {
                    return Err(forms::too_large().into());
                }
                None => {}
            }
        }
        Ok(out)
    }

    /// Work out the form's calculated fields (#232) from `values`, each field of `all`'s as a
    /// change leaves it, each written into `values`: those LimarePDF doesn't work out emptied
    /// when read-only (and so the fields worked out from them), left when not. Each calculated
    /// field, by its place in `all`, in the order worked out, with why it wasn't, if it wasn't.
    pub(crate) fn work_out(
        &self,
        all: &[(Field, Node)],
        left_out: Option<LeftOut>,
        values: &mut [FieldValue],
    ) -> anyhow::Result<Vec<(usize, Option<NotDone>)>> {
        let order = self.calculated_fields(all, left_out)?;
        if order.is_empty() {
            return Ok(Vec::new());
        }
        let mut work = Work::new(WORKING_OUT, CALC_STEPS);
        let named = all.iter().zip(values.iter());
        let mut texts = Values::new(named.map(|((f, _), v)| (f.name.clone(), js_text(f, v))));
        let calcs = with_calculations(all, order);
        let reads = read_graph(&calcs, &texts, &mut work)?;
        let mut emptied = vec![false; calcs.len()];
        let mut out = Vec::with_capacity(calcs.len());
        for (k, looped) in work_order(&reads, &mut work)? {
            let (i, c) = &calcs[k];
            let field = &all[*i].0;
            let not_done = match c {
                _ if looped => Some(NotDone::Loop),
                Err(n) => Some(n.clone()),
                Ok(c) => match reads[k].iter().find(|&&d| emptied[d]) {
                    Some(&d) => Some(NotDone::Reads(all[calcs[d].0].0.name.clone())),
                    None => match c.run(&field.name, &texts, &mut work) {
                        Ok(t) => {
                            values[*i] = FieldValue::Text(t.clone());
                            texts.set(&field.name, t);
                            None
                        }
                        Err(Stop::Fails) => Some(NotDone::Fails),
                        Err(Stop::Work(e)) => return Err(e.into()),
                    },
                },
            };
            if not_done.is_some() && field.read_only {
                emptied[k] = true;
                values[*i] = empty(&field.kind);
                texts.set(&field.name, js_text(field, &values[*i]));
            }
            out.push((*i, not_done));
        }
        Ok(out)
    }

    /// Each field the form works out from others (#232), in the order LimarePDF works them
    /// out, with why it doesn't work one out, if it doesn't, as the form's values are now.
    /// Empty without a form, or for one holding more than LimarePDF works out.
    pub fn calculations(&self) -> Vec<Calculated> {
        let (all, left_out) = self.field_nodes(Reach::Every);
        let mut values: Vec<FieldValue> = all.iter().map(|(f, _)| f.value.clone()).collect();
        match self.work_out(&all, left_out, &mut values) {
            Ok(steps) => (steps.into_iter())
                .map(|(i, not_done)| Calculated {
                    name: all[i].0.name.clone(),
                    not_done,
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Refuses the calculation the field named `name` was just given (#232's stage 3), its
    /// field listed in the form's calculation order: one LimarePDF can't read back, one
    /// reading a field the form doesn't have or the field itself, and one working the field
    /// out from itself through others, in a loop. Else the fields the form works out, in the
    /// order LimarePDF works them out ([`Pdf::work_out`]): the calculation order to write.
    pub(crate) fn check_calculation(&self, name: &str) -> anyhow::Result<Vec<ObjectId>> {
        let (all, left_out) = self.field_nodes(Reach::Every);
        let Some(i) = all.iter().position(|(f, _)| f.name == name) else {
            anyhow::bail!(
                "there is no field named \"{}\"",
                crate::display_line(name, 60)
            );
        };
        let Some(c) = &all[i].0.scripts.calculate else {
            anyhow::bail!(
                "LimarePDF can't work out a calculation this long: name fewer fields, or \
                 shorter ones"
            );
        };
        let mut work = Work::new(WORKING_OUT, CALC_STEPS);
        let texts = Values::new(all.iter().map(|(f, _)| (f.name.clone(), String::new())));
        for read in c.reads() {
            let places = texts.places(read, &mut work)?;
            if places.is_empty() {
                let read = crate::display_line(read, 60);
                anyhow::bail!("there is no field named \"{read}\" in this form");
            }
            if places.contains(&i) {
                anyhow::bail!("a field can't be worked out from itself");
            }
        }
        // The order to write lists only fields with calculations of their own.
        let calcs = with_calculations(&all, self.ordered_fields(&all, left_out)?);
        let reads = read_graph(&calcs, &texts, &mut work)?;
        let order = work_order(&reads, &mut work)?;
        if order.iter().any(|&(k, looped)| looped && calcs[k].0 == i) {
            anyhow::bail!(
                "\"{}\" would be worked out from itself through other fields, in a loop",
                crate::display_line(name, 60)
            );
        }
        Ok(order
            .into_iter()
            .map(|(k, _)| all[calcs[k].0].1.id)
            .collect())
    }
}

/// Work `c` out as field `T`'s, the form's fields named and filled by `values` (`name=text`;
/// one without `=` an empty field of that name), `T` among them: for the fuzz target
/// ([`crate::fuzz_seam`]). Worked out again from the same values, it gives the same.
#[cfg(fuzzing)]
pub(crate) fn fuzz_run(c: &Calculation, values: &[&str]) {
    let named = (values.iter()).map(|v: &&str| v.split_once('=').unwrap_or((*v, "")));
    let named = (named.chain([("T", "")])).map(|(n, t)| (n.to_string(), t.to_string()));
    let values = Values::new(named);
    let _ = (c.kind(), c.notation(), c.reads_own("T"));
    let mut work = Work::new(WORKING_OUT, CALC_STEPS);
    for name in c.reads() {
        let _ = values.places(name, &mut work);
    }
    let fresh = || Work::new(WORKING_OUT, CALC_STEPS);
    let run = || c.run("T", &values, &mut fresh()).ok();
    let once = run();
    assert_eq!(once, run(), "{c:?}");
    if let Some(t) = once {
        let _ = field_val(&t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a script gives field `T` holding `t`, with the fields `fields` (name, text) and
    /// `T`; `None` when it isn't read or can't work on them.
    fn run(js: &str, fields: &[(&str, &str)], t: &str) -> Option<String> {
        let c = read_calculation(js).ok()??;
        let all = (fields.iter().copied()).chain([("T", t)]);
        let values = Values::new(all.map(|(n, v)| (n.to_string(), v.to_string())));
        let mut work = Work::new(WORKING_OUT, CALC_STEPS);
        c.run("T", &values, &mut work).ok()
    }

    // Scripts like the survey's forms', as the oracle ran them.
    const ROUND_CENTS: &str = "//load value\nvar currentvalue = event.value;\n//round\nvar newvalue = Math.round(currentvalue*100)/100;\nif (newvalue==0)\n{\nevent.value=\"\";\n}\nelse\n{\nevent.value=newvalue;\n}";
    const ROUND_WHOLE: &str = "var currentvalue = event.value;\nvar newvalue = Math.round(currentvalue);\nif (newvalue==0) { event.value=\"\"; } else { event.value=newvalue; }";
    const A_LESS_B: &str = "var a = this.getField(\"A\")\nvar b = this.getField(\"B\")\n\nevent.value = a.value - b.value";
    const RATE: &str = "\n//Get rate and volume\nvar rate = this.getField(\"A\");\nvar volume = this.getField(\"B\");\n\n//Multiply, rounding to two decimal places\nevent.value = Math.round(rate.value * volume.value * 100) / 100;\n";
    const SHARE: &str = "var m1 = this.getField (\"A\");\n\nvar mm1 = m1.value\n\nif (mm1 == \"\"){mm1=0}\n\nvar ss1 = (mm1 * 0.2250)\nif (ss1 == 0){event.value = \"\"}\nelse{event.value = ss1}";
    const A_B_LESS_C: &str = "var a = this.getField(\"A\");\nvar b = this.getField(\"B\");\nvar c = this.getField(\"C\");\nevent.value = a.value + b.value - c.value";
    const GET_A_B: &str = "event.value = getField(\"A\").value + getField(\"B\").value";
    const DIVIDE: &str = "var c = this.getField(\"A\");\nvar d = this.getField(\"B\");\nvar newvalue;\nvar currentvalue;\n\n//test for division by 0\nif (d.value == 0){\n  event.value = 0;\n}\n\nelse{\n    currentvalue= c.value / d.value;\n    newvalue= Math.round(currentvalue * 100) / 100;\n    event.value=newvalue;\n}";
    const NUMBERS: &str = "var n1 = Number(this.getField(\"A\").valueAsString);\nvar n2 = Number(this.getField(\"B\").valueAsString);\nvar n3 = Number(this.getField(\"C\").valueAsString);\nvar nSum = n1 + n2 - n3;\nevent.value = nSum;";
    const ME: &str = "var me = this.getField(\"T\");\nvar taxdue = this.getField(\"A\");\n\nme.value = taxdue.value;\n";
    const NOTATION: &str = "/** BVCALC A-B*0.04 EVCALC **/event.value=AFMakeNumber(getField(\"A\").value)-AFMakeNumber(getField(\"B\").value)*0.04";

    /// Other fields' names and texts.
    type Fields = &'static [(&'static str, &'static str)];

    /// Each script, the other fields' texts and `T`'s before it, and what node gives `T`
    /// running it ("FAIL": a field used as a value, a missing field read, or no value given),
    /// from the cycle's `runs/form-calculations/js-oracle/` (node v26.13.1).
    #[rustfmt::skip]
    const NODE: &[(&str, Fields, &str, &str)] = &[
        (ROUND_CENTS, &[], "12.345", "12.35"),
        (ROUND_CENTS, &[], "12.355", "12.36"),
        (ROUND_CENTS, &[], "", ""),
        (ROUND_CENTS, &[], "0", ""),
        (ROUND_CENTS, &[], "0.004", ""),
        (ROUND_CENTS, &[], "abc", "NaN"),
        (ROUND_CENTS, &[], "-2.675", "-2.67"),
        (ROUND_CENTS, &[], "1,005", "1"),
        (ROUND_CENTS, &[], " 7 ", "7"),
        (ROUND_WHOLE, &[], "12.5", "13"),
        (ROUND_WHOLE, &[], "-12.5", "-12"),
        (ROUND_WHOLE, &[], "0.4", ""),
        (ROUND_WHOLE, &[], "1e21", "1e+21"),
        (A_LESS_B, &[("A", "10"), ("B", "")], "", "10"),
        (A_LESS_B, &[("A", ""), ("B", "")], "5", "0"),
        (A_LESS_B, &[("A", "abc"), ("B", "1")], "", "NaN"),
        (A_LESS_B, &[("A", "1.1"), ("B", "0.2")], "", "0.9000000000000001"),
        (RATE, &[("A", "0.1245"), ("B", "1000")], "", "124.5"),
        (RATE, &[("A", "0.0333"), ("B", "")], "", "0"),
        (RATE, &[("A", "0.07"), ("B", "1234.5")], "", "86.42"),
        (SHARE, &[("A", "")], "1", ""),
        (SHARE, &[("A", "10")], "", "2.25"),
        (SHARE, &[("A", "abc")], "", "NaN"),
        (SHARE, &[("A", "0")], "9", ""),
        (A_B_LESS_C, &[("A", ""), ("B", "5"), ("C", "1")], "", "4"),
        (A_B_LESS_C, &[("A", "2"), ("B", ""), ("C", "1")], "", "1"),
        (A_B_LESS_C, &[("A", "2"), ("B", "3"), ("C", "")], "", "5"),
        (A_B_LESS_C, &[("A", "abc"), ("B", "1"), ("C", "1")], "", "NaN"),
        (A_B_LESS_C, &[("A", ""), ("B", ""), ("C", "")], "4", "0"),
        (GET_A_B, &[("A", ""), ("B", "")], "4", ""),
        (GET_A_B, &[("A", "1"), ("B", "")], "", "1"),
        (GET_A_B, &[("A", "1.5"), ("B", "2,25")], "", "3.75"),
        (DIVIDE, &[("A", "5"), ("B", "0")], "", "0"),
        (DIVIDE, &[("A", "5"), ("B", "")], "", "0"),
        (DIVIDE, &[("A", "10"), ("B", "3")], "", "3.33"),
        (DIVIDE, &[("A", ""), ("B", "4")], "", "0"),
        (NUMBERS, &[("A", "1"), ("B", "2"), ("C", "0.5")], "", "2.5"),
        (NUMBERS, &[("A", ""), ("B", ""), ("C", "")], "", "0"),
        (NUMBERS, &[("A", "abc"), ("B", "2"), ("C", "0")], "", "NaN"),
        (NUMBERS, &[("A", "1,5"), ("B", " 2 "), ("C", "0x10")], "", "NaN"),
        (ME, &[("A", "12.50")], "3", "12.5"),
        (ME, &[("A", "")], "3", ""),
        (ME, &[("A", "abc")], "", "abc"),
        (NOTATION, &[("A", "100"), ("B", "50")], "", "98"),
        (NOTATION, &[("A", ""), ("B", "")], "", "0"),
        (NOTATION, &[("A", "1,5"), ("B", "abc")], "", "1.5"),
        ("event.value = Number(\"  12  \");", &[], "", "12"),
        ("event.value = Number(\"0x1A\");", &[], "", "26"),
        ("event.value = Number(\"0b11\") + Number(\"0o17\");", &[], "", "18"),
        ("event.value = Number(\"-0x1A\");", &[], "", "NaN"),
        ("event.value = Number(\".5\") + Number(\"5.\");", &[], "", "5.5"),
        ("event.value = Number(\".\");", &[], "", "NaN"),
        ("event.value = Number(\"Infinity\");", &[], "", "Infinity"),
        ("event.value = Number(\"-Infinity\");", &[], "", "-Infinity"),
        ("event.value = Number(\"infinity\");", &[], "", "NaN"),
        ("event.value = Number(\"1_000\");", &[], "", "NaN"),
        ("event.value = Number(\"\\u00a012\");", &[], "", "12"),
        ("event.value = Number(\"\\u008512\");", &[], "", "NaN"),
        ("event.value = Number(\"\\ufeff12\");", &[], "", "12"),
        ("event.value = Number(\"\");", &[], "", "0"),
        ("event.value = Number(true) + Number(null);", &[], "", "1"),
        ("event.value = Number(\"1e3\") + Number(\"+1E-2\");", &[], "", "1000.01"),
        ("event.value = Number(\"1e\");", &[], "", "NaN"),
        ("event.value = parseFloat(\"  -12.5e1xyz\");", &[], "", "-125"),
        ("event.value = parseFloat(\".5x\");", &[], "", "0.5"),
        ("event.value = parseFloat(\"Infinityx\");", &[], "", "Infinity"),
        ("event.value = parseFloat(\"e5\");", &[], "", "NaN"),
        ("event.value = parseFloat(\"1e+\");", &[], "", "1"),
        ("event.value = parseFloat(\"\");", &[], "", "NaN"),
        ("event.value = parseFloat(\"  -0x10\");", &[], "", "0"),
        ("event.value = parseFloat(12.5);", &[], "", "12.5"),
        ("event.value = isNaN(\"abc\");", &[], "", "true"),
        ("event.value = isNaN(\"\");", &[], "", "false"),
        ("event.value = isNaN(\" 3 \");", &[], "", "false"),
        ("event.value = 1e21;", &[], "", "1e+21"),
        ("event.value = 1e-7;", &[], "", "1e-7"),
        ("event.value = 0.000001;", &[], "", "0.000001"),
        ("event.value = 0.1 + 0.2;", &[], "", "0.30000000000000004"),
        ("event.value = 1 / 3;", &[], "", "0.3333333333333333"),
        ("event.value = -1 / 0;", &[], "", "-Infinity"),
        ("event.value = 0 / 0;", &[], "", "NaN"),
        ("event.value = -0;", &[], "", "0"),
        ("event.value = 123456789012345680000;", &[], "", "123456789012345680000"),
        ("event.value = 5e-324;", &[], "", "5e-324"),
        ("event.value = Math.round(-2.5);", &[], "", "-2"),
        ("event.value = Math.round(2.5);", &[], "", "3"),
        ("event.value = Math.round(-0.4);", &[], "", "0"),
        ("event.value = Math.round(0.49999999999999994);", &[], "", "0"),
        ("event.value = Math.round(4503599627370495.5);", &[], "", "4503599627370496"),
        ("event.value = Math.round(-4503599627370495.5);", &[], "", "-4503599627370495"),
        ("event.value = Math.round(\"12.5\");", &[], "", "13"),
        ("event.value = Math.round();", &[], "", "NaN"),
        ("event.value = Math.floor(\"12.9\") + Math.ceil(-1.5);", &[], "", "11"),
        ("event.value = Math.floor(-0.5);", &[], "", "-1"),
        ("event.value = Math.ceil(-0.5);", &[], "", "0"),
        ("event.value = Math.abs(\"-3\");", &[], "", "3"),
        ("event.value = Math.min();", &[], "", "Infinity"),
        ("event.value = Math.max();", &[], "", "-Infinity"),
        ("event.value = Math.max(\"a\", 1);", &[], "", "NaN"),
        ("event.value = Math.min(1, \"2\", \"\");", &[], "", "0"),
        ("event.value = Math.max(-0, 0);", &[], "", "0"),
        ("event.value = \"\" + 5;", &[], "", "5"),
        ("event.value = 5 + \"\";", &[], "", "5"),
        ("event.value = \"1\" + 2 + 3;", &[], "", "123"),
        ("event.value = 1 + 2 + \"3\";", &[], "", "33"),
        ("event.value = \"1\" - 2 + 3;", &[], "", "2"),
        ("event.value = \"a\" * 2;", &[], "", "NaN"),
        ("event.value = true + 1;", &[], "", "2"),
        ("event.value = null + 1;", &[], "", "1"),
        ("event.value = \"x\" + null;", &[], "", "xnull"),
        ("event.value = \"x\" + true;", &[], "", "xtrue"),
        ("event.value = \"x\" + 0.1 * 3;", &[], "", "x0.30000000000000004"),
        ("event.value = - \"\";", &[], "", "0"),
        ("event.value = + \" 4 \";", &[], "", "4"),
        ("event.value = -\"abc\";", &[], "", "NaN"),
        ("event.value = \"6\" / \"4\";", &[], "", "1.5"),
        ("event.value = (0 == \"\") + \",\" + (0 == \" \") + \",\" + (\"\" == \"0\") + \",\" + (null == 0) + \",\" + (null == \"\");", &[], "", "true,true,false,false,false"),
        ("event.value = (\"1\" == 1) + \",\" + (\"1.0\" == 1) + \",\" + (true == \"1\") + \",\" + (false == \"\") + \",\" + (0 / 0 == 0 / 0);", &[], "", "true,true,true,true,false"),
        ("event.value = (\"1\" === 1) + \",\" + (1 === 1) + \",\" + (\"a\" !== \"a\") + \",\" + (1 != \"1\");", &[], "", "false,true,false,false"),
        ("event.value = (\"10\" < \"9\") + \",\" + (\"10\" < 9) + \",\" + (\"a\" < \"b\") + \",\" + (null >= 0) + \",\" + (\"abc\" > 1) + \",\" + (\"abc\" <= 1);", &[], "", "true,false,true,true,false,false"),
        ("event.value = (0 && \"x\") + \",\" + (1 && \"x\") + \",\" + (\"\" || \"y\") + \",\" + (\"z\" || \"y\") + \",\" + (!\"\") + \",\" + (!\"0\");", &[], "", "0,x,y,z,true,false"),
        ("event.value = \"\" ? 1 : 2;", &[], "", "2"),
        ("event.value = \"0\" ? 1 : 2;", &[], "", "1"),
        ("event.value = 0 / 0 ? 1 : 2;", &[], "", "2"),
        ("event.value = 1 < 2 ? \"yes\" : \"no\";", &[], "", "yes"),
        ("event.value = 2 - 3 * 4 / 8 + 1;", &[], "", "1.5"),
        ("event.value = -(2 - 5) * -2;", &[], "", "-6"),
        ("event.value = 1 - - 1;", &[], "", "2"),
        ("event.value = true;", &[], "", "true"),
        ("event.value = \"text\";", &[], "", "text"),
        ("event.value = 'single \\x41\\u0042';", &[], "", "single AB"),
        ("event.value = this.getField(\"A\").value + this.getField(\"B\").value;", &[("A", "1,5"), ("B", "1")], "", "2.5"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", "   ")], "", "   1"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", "0x1A")], "", "1"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", "Infinity")], "", "Infinity"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", "1,234.5")], "", "1,234.51"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", " 12 ")], "", "13"),
        ("event.value = this.getField(\"A\").valueAsString + 1;", &[("A", " 12 ")], "", " 12 1"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", "1e3")], "", "1001"),
        ("event.value = this.getField(\"A\").value + 1;", &[("A", "Off")], "", "Off1"),
        ("event.value = event.value + 1;", &[], "2", "3"),
        ("event.value = event.value + 1;", &[], "", "1"),
        ("event.value = this.getField(\"Missing\").value;", &[], "", "FAIL"),
        ("event.value = this.getField(\"A\");", &[("A", "1")], "", "FAIL"),
        ("event.value = this.getField(\"A\") + 1;", &[("A", "1")], "", "FAIL"),
        ("event.value = null;", &[], "", "FAIL"),
        ("var x; event.value = x;", &[], "", "FAIL"),
        ("var x = 1, y = x + 1; event.value = x + y;", &[], "", "3"),
        ("var x = 1; x = x + 1; x = x * 3; event.value = x;", &[], "", "6"),
        ("var a = 1; var a; event.value = a;", &[], "", "1"),
        ("if (1) event.value = \"a\"; else event.value = \"b\";", &[], "", "a"),
        ("if (0) { event.value = \"a\" } else if (\"\") { event.value = \"b\" } else { event.value = \"c\" }", &[], "", "c"),
        ("event.value = 1\nevent.value = event.value + 1\n;;", &[], "", "2"),
        ("event.value = 1 +\n2", &[], "", "3"),
        ("event.value = 7\n-2", &[], "", "5"),
        ("/* a comment */ event.value = 3 // another\n", &[], "", "3"),
    ];

    #[test]
    fn scripts_give_what_node_gives() {
        assert_eq!(NODE.len(), 156);
        for (js, fields, t, want) in NODE {
            let got = run(js, fields, t);
            let got = got.as_deref().unwrap_or("FAIL");
            assert_eq!(got, *want, "{js:?} with {fields:?}, T {t:?}");
        }
    }

    #[test]
    fn simple_calculate_as_pdf_js_tests_it() {
        // pdf.js's test/unit/scripting_spec.js: fields given values one after the other, an
        // unknown name passed over.
        for js in [
            "AFSimple_Calculate(\"SUM\", new Array(\"field1\", \"field2\", \"field3\", \"unknown\"));",
            "AFSimple_Calculate(\"SUM\", \"field1, field2, field3, unknown\");",
        ] {
            let three = |a, b, c| [("field1", a), ("field2", b), ("field3", c)];
            assert_eq!(run(js, &three("1", "", ""), "").as_deref(), Some("1"));
            assert_eq!(run(js, &three("1", "2", ""), "").as_deref(), Some("3"));
            assert_eq!(run(js, &three("1", "2", "3"), "").as_deref(), Some("6"));
        }
        let max = "AFSimple_Calculate(\"MAX\", new Array(\"field1\", \"field2\", \"field3\", \"unknown\"));";
        let three = |a, b, c| [("field1", a), ("field2", b), ("field3", c)];
        assert_eq!(run(max, &three("1", "", ""), "").as_deref(), Some("1"));
        assert_eq!(run(max, &three("1", "2", ""), "").as_deref(), Some("2"));
        assert_eq!(run(max, &three("1", "2", "3"), "").as_deref(), Some("3"));
        // A parent's name takes in the fields under it, however deep.
        let tree = "AFSimple_Calculate(\"SUM\", new Array(\"field1\"));";
        let under = |a, b| [("field1.field3", a), ("field1.field2.field4.field5", b)];
        assert_eq!(run(tree, &under("123", ""), "").as_deref(), Some("123"));
        assert_eq!(run(tree, &under("123", "456"), "").as_deref(), Some("579"));
    }

    #[test]
    fn simple_calculate_reads_numbers_and_rounds() {
        let two = |f: &str| format!("AFSimple_Calculate(\"{f}\", [\"A\", \"B\"]);");
        let got = |f: &str, a: &str, b: &str| run(&two(f), &[("A", a), ("B", b)], "");
        assert_eq!(got("SUM", "0.1", "0.2").as_deref(), Some("0.3"));
        assert_eq!(got("PRD", "1,5", "4").as_deref(), Some("6"));
        assert_eq!(got("PRD", "1.5", "").as_deref(), Some("0"));
        assert_eq!(got("AVG", "1", "2").as_deref(), Some("1.5"));
        assert_eq!(got("MIN", "abc", "2").as_deref(), Some("0"));
        assert_eq!(got("MAX", "-1", "-2").as_deref(), Some("-1"));
        assert_eq!(got("SUM", "1/3", "1e-7").as_deref(), Some("1"));
        // None of the fields named: 0.
        assert_eq!(run(&two("MIN"), &[], "5").as_deref(), Some("0"));
        let median = read_calculation("AFSimple_Calculate(\"MEDIAN\", [\"A\"]);");
        assert_eq!(median, Err(()));
    }

    #[test]
    fn make_number_as_pdf_js_tests_it() {
        let s = |t: &str| Val::Str(t.into());
        assert_eq!(make_number(&s("123.456")), Some(123.456));
        assert_eq!(make_number(&Val::Num(123.456)), Some(123.456));
        assert_eq!(make_number(&s("-123.456")), Some(-123.456));
        assert_eq!(make_number(&s("-123,456")), Some(-123.456));
        assert_eq!(make_number(&s("not a number")), None);
        assert_eq!(make_number(&s("Infinity")), None);
        assert_eq!(make_number(&Val::Null), None);
    }

    #[test]
    fn a_list_splits_as_pdf_js_tests_it() {
        let c = read_calculation("AFSimple_Calculate(\"SUM\", \"aaaa,  bbbbbbb,cc,ddd, e\");");
        let c = c.ok().flatten().map(|c| c.reads);
        let want = ["aaaa", " bbbbbbb", "cc", "ddd", "e"].map(String::from);
        assert_eq!(c, Some(want.to_vec()));
    }

    #[test]
    fn exact_sums_are_python_fsums() {
        // Python's math.fsum, or exact fractions where it overflows on the way.
        #[rustfmt::skip]
        let cases: &[(&[f64], f64)] = &[
            (&[0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1], 1.0),
            (&[0.1, 0.2, 0.3], 0.6),
            (&[1e+100, 1.0, -1e+100], 1.0),
            (&[1e+308, 1e+308, -1e+308], 1e+308),
            (&[9007199254740992.0, 1.0, 1.0], 9007199254740994.0),
            (&[9007199254740992.0, 1.0], 9007199254740992.0),
            (&[9007199254740992.0, 1.0, 8.673617379884035e-19], 9007199254740994.0),
            (&[1.0, 1.1102230246251565e-16], 1.0),
            (&[1.0, 1.1102230246251565e-16, 8.271806125530277e-25], 1.0000000000000002),
            (&[-1.0, -1.1102230246251565e-16, -8.271806125530277e-25], -1.0000000000000002),
            (&[1.0, -5.551115123125783e-17], 1.0),
            (&[1.0, 2.220446049250313e-16, 1.1102230246251565e-16], 1.0000000000000004),
            (&[5e-324, 5e-324], 1e-323),
            (&[1e-310, -5e-311], 4.9999999999997e-311),
            (&[2.2250738585072014e-308, -5e-324], 2.225073858507201e-308),
            (&[1.7976931348623157e+308, -1.7976931348623157e+308, 1.0], 1.0),
            (&[-0.1, -0.2, 0.3], -2.7755575615628914e-17),
            (&[3.0, -3.0], 0.0),
            (&[123.456, -0.0001, 1e-20, 7.25], 130.7059),
            (&[-5.5, 2.25], -3.25),
            (&[-4.379614126225697e-11, 7.497645926547667e-21, 7.107798897159935e-08, 6.408569407568248e+35, -6.7950678738265605e-15, 4.000059064348461e-21, -0.03740672428865279, -2.7681850448777297e-21, 5.885676627058026e-08, -1.0904813617918128e+26, 6.3965913136166e+29, -653433311735252.1], 6.408575803069081e+35),
            (&[850.5862353130107, 37747386683174.41, 5.8048956197322206e-08, -8.523512285384053e-14, -9863646706383.926, -2.8285632452875236e+33, -68219121229.633606, -2.4411452920331646e-25, -5.867737362430088e-25, 5.809119097700285e-25, 5128108414858731.0, -3.342101672263687e-12], -2.8285632452875236e+33),
            (&[-8.030034323977855e-11, -0.0935091356937021, -8.090584194527018e-06, -768365.7895428442, -2.741685735475294e+16, -3.5605822099433085e+26, 6.773937556456058e-11, 6.011132444368394e-10, 803482241.0086938, 3.7638736128320175e-21, -8.517695494249056e+19, -4.2527250352332017e+27], -4.6087833414319043e+27),
            (&[-7.373958706281416e-21, -1.2104902292175683e-16, 8.918482139202208e-12, 4.254636811862271e-14, -1.6930454807643932e+30, -4.5361545722431635e+30, 7.461569836139298e+29, -3.624794039054973e-05, -4.654765858315377e-13, -74.9035872778425, -164504508417.6045, -818756363.5214279], -5.483043069393627e+30),
        ];
        for (xs, want) in cases {
            assert_eq!(exact_sum(xs).to_bits(), want.to_bits(), "{xs:?}");
        }
        // Math.sumPrecise's own rules.
        assert_eq!(exact_sum(&[-0.0, -0.0]).to_bits(), (-0.0f64).to_bits());
        assert_eq!(exact_sum(&[-0.0, 0.0]).to_bits(), 0.0f64.to_bits());
        assert_eq!(exact_sum(&[1.0, -1.0]).to_bits(), 0.0f64.to_bits());
        assert!(exact_sum(&[1.0, f64::NAN]).is_nan());
        assert!(exact_sum(&[f64::INFINITY, f64::NEG_INFINITY]).is_nan());
        assert_eq!(exact_sum(&[f64::NEG_INFINITY, 1e308]), f64::NEG_INFINITY);
        assert_eq!(exact_sum(&[f64::MAX, f64::MAX]), f64::INFINITY);
        assert_eq!(exact_sum(&[-f64::MAX, -f64::MAX]), f64::NEG_INFINITY);
    }

    #[test]
    fn long_whole_numbers_round_once() {
        // Python's correctly rounded float(int(…)).
        #[rustfmt::skip]
        let cases = [
            ("0x1FFFFFFFFFFFFF", 9007199254740991.0),
            ("0x20000000000001", 9007199254740992.0),
            ("0x20000000000003", 9007199254740996.0),
            ("0x100000000000000000000000000000000000000001", 2.3384026197294447e+49),
            ("0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", 1.461501637330903e+48),
            ("0b111111111111111111111111111111111111111111111111111111", 1.8014398509481984e+16),
            ("0o7777777777777777777", 1.4411518807585587e+17),
            ("0x800000000000000000000000000000001", 2.722258935367508e+39),
            ("0x100000000000008000000000000000000000000000000", 9.578097130411805e+52),
            ("0x100000000000008000000000000000000000000000001", 9.578097130411807e+52),
        ];
        for (s, want) in cases {
            assert_eq!(string_to_number(s), want, "{s}");
        }
        assert!(string_to_number("0x").is_nan());
        assert!(string_to_number("0xG").is_nan());
        let all_ones = format!("0x{}", "F".repeat(300));
        assert_eq!(string_to_number(&all_ones), f64::INFINITY);
    }

    #[test]
    fn what_isnt_read() {
        for js in [
            "event.value = x;",
            "for (;;) {}",
            "function f() { return 1; }",
            "event.value = 1\n(2)",
            "event.value = 1\n[2]",
            "event.value = 1 2",
            "event.value = Math.pow(2, 3);",
            "event.value = util.printf(\"%.2f\", 1);",
            "var event = 1;",
            "if (x) event.value = 1;",
            "if (1) var y = 1; event.value = y;",
            "this.getField(\"A\").display = display.hidden;",
            "event.value = a.value;",
            "event.value = (1",
            "{ event.value = 1;",
            "event.value = 1 ? 2;",
            "AFSimple_Calculate(\"SUM\", new Array(A, B));",
            "event.value = new Date();",
            "event.value = 1 ** 2;",
            "x++;",
        ] {
            assert_eq!(read_calculation(js), Err(()), "{js:?}");
        }
        assert_eq!(read_calculation(" ;; // nothing\n/* at all */"), Ok(None));
        assert_eq!(read_calculation(""), Ok(None));
        let long = format!("event.value = 1;{}", " ".repeat(MAX_SCRIPT));
        assert_eq!(read_calculation(&long), Err(()));
        // Set in both branches, surely set after them.
        let both = "if (1) y = 1; else y = 2; event.value = y;";
        assert_eq!(run(both, &[], "").as_deref(), Some("1"));
    }

    #[test]
    fn nesting_has_a_limit() {
        let parens = |n: usize| format!("event.value = {}1{};", "(".repeat(n), ")".repeat(n));
        let chain = |n: usize| format!("event.value = 1{};", " + 1".repeat(n));
        let blocks = |n: usize| format!("{}event.value = 1;{}", "{".repeat(n), "}".repeat(n));
        let minus = |n: usize| format!("event.value = {}1;", "- ".repeat(n));
        assert_eq!(run(&parens(20), &[], "").as_deref(), Some("1"));
        assert_eq!(run(&chain(40), &[], "").as_deref(), Some("41"));
        assert_eq!(run(&blocks(40), &[], "").as_deref(), Some("1"));
        assert_eq!(run(&minus(40), &[], "").as_deref(), Some("1"));
        for js in [parens(200), chain(200), blocks(200), minus(200)] {
            assert_eq!(read_calculation(&js), Err(()), "{js}");
        }
    }

    #[test]
    fn what_a_calculation_reads() {
        let c = read_calculation(NOTATION).ok().flatten();
        let c = c.as_ref();
        assert_eq!(c.map(Calculation::notation), Some(Some("A-B*0.04")));
        assert_eq!(c.map(Calculation::kind), Some(CalcKind::Formula));
        let ab = ["A", "B"].map(String::from);
        assert_eq!(c.map(Calculation::reads), Some(&ab[..]));
        assert_eq!(c.map(|c| c.reads_own("T")), Some(false));
        let sum = "AFSimple_Calculate(\"SUM\", new Array(\"Line\", \"Line\", \"T\"));";
        let sum = read_calculation(sum).ok().flatten();
        assert_eq!(sum.as_ref().map(Calculation::kind), Some(CalcKind::Sum));
        let line_t = ["Line", "T"].map(String::from);
        assert_eq!(sum.as_ref().map(Calculation::reads), Some(&line_t[..]));
        // Its own, or a parent of it, named: what is typed in it counts.
        assert_eq!(sum.as_ref().map(|c| c.reads_own("T")), Some(true));
        assert_eq!(sum.as_ref().map(|c| c.reads_own("Line.2")), Some(true));
        assert_eq!(sum.as_ref().map(|c| c.reads_own("Lines")), Some(false));
        let own = read_calculation(ROUND_WHOLE).ok().flatten();
        assert_eq!(own.map(|c| c.reads_own("T")), Some(true));
    }

    #[test]
    fn a_script_giving_no_value_leaves_the_field() {
        assert_eq!(run("var a = 1;", &[], "7").as_deref(), Some("7"));
        let never = "if (0) event.value = 1;";
        assert_eq!(run(never, &[], "x").as_deref(), Some("x"));
        // Writing another field isn't done.
        let other = "this.getField(\"A\").value = 1;";
        assert_eq!(run(other, &[("A", "")], ""), None);
    }

    #[test]
    fn text_costs_work() {
        let (long, doubled) = ("x".repeat(1000), "a = a + a;".repeat(20));
        let js = format!("var a = \"{long}\"; {doubled} event.value = a;");
        let c = read_calculation(&js).ok().flatten();
        let values = Values::new([("T".to_string(), String::new())]);
        let got = c.map(|c| c.run("T", &values, &mut Work::new(WORKING_OUT, CALC_STEPS)));
        assert!(matches!(got, Some(Err(Stop::Work(_)))), "{got:?}");
    }

    #[test]
    fn loops_are_found() {
        // 0 reads 1, 1 reads 2, 2 reads 0: a loop; 3 reads 0, below it; 4 reads itself only.
        let reads = vec![vec![1], vec![2], vec![0], vec![0], vec![]];
        let left = vec![true; 5];
        let got = in_loops(&reads, &left, &mut Work::new(WORKING_OUT, CALC_STEPS));
        assert_eq!(got.ok(), Some(vec![true, true, true, false, false]));
    }
}

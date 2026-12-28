//! What a text field's format, keystroke and validate scripts do (#232), read without running
//! anything: Acrobat's standard calls with literal arguments (`AFNumber_Format(2, 0, 0, 0,
//! "$", true);` and the others its Format and Validate tabs write), and the one-line
//! `event.change = event.change.toUpperCase();`, recognised exactly and done natively. Any
//! other script is named as one LimarePDF doesn't run ([`Trigger`]).
//!
//! A value is kept plain in the file (`/V`) and drawn formatted ([`FieldScripts::shown`]);
//! what is typed is checked as Acrobat checks it, key by key ([`FieldScripts::typing`]) and as
//! a whole when it is kept ([`FieldScripts::entered`]). How each call behaves follows pdf.js's
//! `aform.js` and `util.js` (Apache-2.0; read, not copied), its published tests' expected
//! strings the tests' oracle. Where pdf.js shows a value that isn't a number as empty, or a
//! date that doesn't exist as another, LimarePDF shows the value as it is and refuses the date.

use crate::budget::{TooComplex, Work};
use crate::doc::decode_text;
use crate::form_calc::{read_calculation, Calculation};
use crate::{FieldKind, Pdf};
use chrono::{Datelike, NaiveDate};
use lopdf::{Dictionary, Object};

/// The longest script read for a standard call: Acrobat's are under 100 bytes. A longer one is
/// a script of its own, not read.
pub(crate) const MAX_SCRIPT: usize = 4096;

/// The most decimals a number is shown with, as JavaScript's `toFixed` allows.
pub(crate) const MAX_DECIMALS: u32 = 100;

/// Acrobat's numbered date formats (`AFDate_Format(n)`), as pdf.js has them.
const DATE_FORMATS: [&str; 14] = [
    "m/d",
    "m/d/yy",
    "mm/dd/yy",
    "mm/yy",
    "d-mmm",
    "d-mmm-yy",
    "dd-mmm-yy",
    "yy-mm-dd",
    "mmm-yy",
    "mmmm-yy",
    "mmm d, yyyy",
    "mmmm d, yyyy",
    "m/d/yy h:MM tt",
    "m/d/yy HH:MM",
];

/// Acrobat's numbered time formats (`AFTime_Format(n)`).
const TIME_FORMATS: [&str; 4] = ["HH:MM", "h:MM tt", "HH:MM:ss", "h:MM:ss tt"];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// What a field's scripts do, as far as LimarePDF reads them: its format, its check of what is
/// typed and its check of a value kept, each when it is one of Acrobat's standard ones, how its
/// value is worked out from others, and the scripts it doesn't read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldScripts {
    /// How its value is shown (`/AA /F`).
    pub format: Option<Format>,
    /// What may be typed in it (`/AA /K`).
    pub keystroke: Option<Keystroke>,
    /// What a value kept must be (`/AA /V`).
    pub validate: Option<Validate>,
    /// How its value is worked out (`/AA /C`), when it is a text field: it is, when the form
    /// lists it in its calculation order ([`Pdf::calculations`]).
    pub calculate: Option<Calculation>,
    /// Its scripts LimarePDF doesn't read, by what they would do, each once: they don't run.
    pub unread: Vec<Trigger>,
}

/// When one of a field's scripts would run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// To show its value (`/AA /F`).
    Format,
    /// As a key is pressed in it (`/AA /K`).
    Keystroke,
    /// As its value is kept (`/AA /V`).
    Validate,
    /// To work out its value from others (`/AA /C`).
    Calculate,
}

/// How a value is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Format {
    /// A number (`AFNumber_Format`).
    Number(NumberFormat),
    /// A number as a percentage, the value times 100 (`AFPercent_Format`).
    Percent {
        decimals: u32,
        /// The separators, as [`NumberFormat::sep`].
        sep: u8,
        /// The `%` before the number, not after it.
        before: bool,
    },
    /// A date or a time, in the format given, such as `yyyy/mm/dd` (`AFDate_FormatEx`,
    /// `AFTime_FormatEx` and the numbered ones).
    Date(String),
    /// A ZIP code, a phone number or a social security number (`AFSpecial_Format`).
    Special(Special),
    /// In capitals (`event.value = event.value.toUpperCase();`).
    Upper,
}

/// How a number is shown (`AFNumber_Format`).
#[derive(Clone, Debug, PartialEq)]
pub struct NumberFormat {
    pub decimals: u32,
    /// The separators: 0 `1,234.56`, 1 `1234.56`, 2 `1.234,56`, 3 `1234,56`, 4 `1'234.56`.
    pub sep: u8,
    /// A negative number: 0 with a minus, 1 in red, 2 in brackets, 3 in red and brackets.
    pub neg: u8,
    /// A currency symbol or other text shown with it, such as `$ `.
    pub currency: String,
    /// The currency before the number, not after it.
    pub before: bool,
}

/// Acrobat's special formats (`AFSpecial_Format`, `AFSpecial_Keystroke`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// A ZIP code: 12345.
    Zip,
    /// A ZIP+4 code: 12345-6789.
    ZipPlus4,
    /// A phone number: (555) 123-4567, or 123-4567.
    Phone,
    /// A social security number: 123-45-6789.
    Ssn,
}

/// What may be typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Keystroke {
    /// A number: digits, one decimal mark and a sign (`AFNumber_Keystroke`,
    /// `AFPercent_Keystroke`). The mark is a comma when `comma`, and a value kept is written
    /// with a point.
    Number { comma: bool },
    /// Anything while typing; a date or a time in this format once kept (`AFDate_KeystrokeEx`
    /// and the others).
    Date(String),
    /// A special format's characters ([`Special`]).
    Special(Special),
    /// Characters fitting a pattern, such as `999-AAA` (`AFSpecial_KeystrokeEx`): 9 a digit, A
    /// a letter, O a letter or digit, X any character, anything else itself.
    Mask(String),
    /// In capitals: what is typed (`event.change = event.change.toUpperCase();`), or the whole
    /// value once kept (`event.value = …`), when `whole`.
    Upper { whole: bool },
}

/// What a value kept must be.
#[derive(Clone, Debug, PartialEq)]
pub enum Validate {
    /// A number in a range, either end open when `None` (`AFRange_Validate`). Text that isn't
    /// a number isn't checked.
    Range { min: Option<f64>, max: Option<f64> },
}

/// A value as a field shows it ([`FieldScripts::shown`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formatted {
    pub text: String,
    /// Drawn in red: a negative number its format shows in red.
    pub red: bool,
}

impl FieldScripts {
    /// The value `value` (as `/V` holds it) as the field shows it. Empty stays empty; a value
    /// its format can't read (text in a number field, say) is shown as it is.
    pub fn shown(&self, value: &str) -> Formatted {
        match &self.format {
            Some(f) => f.shown(value),
            None => Formatted {
                text: value.to_string(),
                red: false,
            },
        }
    }

    /// The text to keep showing while typing changes it from `before` to `after`: `after`, in
    /// capitals where the field asks for them, or refused saying why, `before` staying.
    pub fn typing(&self, before: &str, after: &str) -> Result<String, String> {
        let Some(k) = &self.keystroke else {
            return Ok(after.to_string());
        };
        match k {
            Keystroke::Upper { whole: false } => Ok(upper_change(before, after)),
            Keystroke::Upper { whole: true } | Keystroke::Date(_) => Ok(after.to_string()),
            Keystroke::Number { comma } => match typing_number(after.trim(), *comma) {
                true => Ok(after.to_string()),
                false => Err(self.not_a_number(*comma)),
            },
            Keystroke::Special(s) => match special_keystroke(*s, after, false) {
                true => Ok(after.to_string()),
                false => Err(special_said(*s)),
            },
            Keystroke::Mask(m) => match mask_keystroke(m, after, false) {
                true => Ok(after.to_string()),
                false => Err(mask_said(m)),
            },
        }
    }

    /// The value kept when `value` is entered whole, as typing it and leaving the field does,
    /// or as a value given for the field is: checked as the field checks what is typed and
    /// what is kept, in capitals where it asks for them, a number with a decimal comma written
    /// with a point. Refused saying why: the sentence follows the field's name ("takes a
    /// number, such as 1234.56"). Empty is always taken. A value it keeps is taken again as
    /// it is.
    pub fn entered(&self, value: &str) -> Result<String, String> {
        let kept = match &self.keystroke {
            None => value.to_string(),
            Some(Keystroke::Upper { .. }) => value.to_uppercase(),
            Some(Keystroke::Number { comma }) => {
                entered_number(value, *comma).map_err(|_| self.not_a_number(*comma))?
            }
            Some(Keystroke::Date(format)) => {
                let blank = value.trim().is_empty();
                if !blank && parse_date(format, value, this_year()).is_none() {
                    return Err(date_said(format));
                }
                value.to_string()
            }
            Some(Keystroke::Special(s)) => match special_keystroke(*s, value, true) {
                true => value.to_string(),
                false => return Err(special_said(*s)),
            },
            Some(Keystroke::Mask(m)) => match mask_keystroke(m, value, true) {
                true => value.to_string(),
                false => return Err(mask_said(m)),
            },
        };
        if let Some(Validate::Range { min, max }) = &self.validate {
            let out = |x: f64| min.is_some_and(|m| x < m) || max.is_some_and(|m| x > m);
            if plain_number(&kept).is_some_and(out) {
                return Err(range_said(*min, *max));
            }
        }
        Ok(kept)
    }

    /// Why a number field refuses what isn't a number: what it takes, its range when it
    /// checks one.
    fn not_a_number(&self, comma: bool) -> String {
        match &self.validate {
            Some(Validate::Range { min, max }) => range_said(*min, *max),
            None => number_said(comma),
        }
    }

    /// How the field shows a value, for people: an example ("$ 1,234.50", a date today), and
    /// how a number below zero is shown when not with a minus; `None` without a format read.
    pub fn shows(&self) -> Option<String> {
        let f = self.format.as_ref()?;
        Some(match f {
            Format::Number(n) => {
                let example = f.shown("1234.5").text;
                match n.neg {
                    1 => format!("{example}; below zero in red"),
                    2 => format!("{example}; below zero in brackets"),
                    3 => format!("{example}; below zero in red, in brackets"),
                    _ => example,
                }
            }
            Format::Percent { .. } => f.shown("0.125").text,
            Format::Date(format) => print_date(format, &today()),
            Format::Special(s) => {
                let example = match s {
                    Special::Zip => "12345",
                    Special::ZipPlus4 => "123456789",
                    Special::Phone => "5551234567",
                    Special::Ssn => "123456789",
                };
                f.shown(example).text
            }
            Format::Upper => "In capitals".into(),
        })
    }

    /// What the field's checks take, for people: "A number from 0 to 100"; `None` without
    /// checks read. As its refusals say it, after "takes".
    pub fn takes(&self) -> Option<String> {
        let said = match (&self.validate, &self.keystroke) {
            (Some(Validate::Range { min, max }), _) => range_said(*min, *max),
            (None, Some(Keystroke::Number { comma })) => number_said(*comma),
            (None, Some(Keystroke::Date(format))) => date_said(format),
            (None, Some(Keystroke::Special(s))) => special_said(*s),
            (None, Some(Keystroke::Mask(m))) => mask_said(m),
            (None, Some(Keystroke::Upper { .. })) => "takes text, in capitals".into(),
            (None, None) => return None,
        };
        let said = said.strip_prefix("takes ").unwrap_or(&said);
        let mut c = said.chars();
        Some(c.next().map_or_else(String::new, |f| {
            f.to_uppercase().chain(c).collect::<String>()
        }))
    }
}

impl Format {
    /// [`FieldScripts::shown`] in this format.
    pub fn shown(&self, value: &str) -> Formatted {
        let as_is = || Formatted {
            text: value.to_string(),
            red: false,
        };
        if value.is_empty() {
            return as_is();
        }
        let text = match self {
            Format::Number(f) => match number_shown(f, value) {
                Some(shown) => return shown,
                None => return as_is(),
            },
            Format::Percent {
                decimals,
                sep,
                before,
            } => match plain_number(value) {
                Some(x) => {
                    let n = number_text(x * 100.0, *decimals, *sep);
                    if *before {
                        format!("%{n}")
                    } else {
                        format!("{n}%")
                    }
                }
                None => return as_is(),
            },
            Format::Date(format) => match parse_date(format, value, this_year()) {
                Some(when) => print_date(format, &when),
                None => return as_is(),
            },
            // Its numbers set in the pattern; without any, it is shown as it is.
            Format::Special(_) if !value.chars().any(|c| c.is_ascii_digit()) => return as_is(),
            Format::Special(s) => printx(special_mask(*s, value), value),
            Format::Upper => value.to_uppercase(),
        };
        Formatted { text, red: false }
    }
}

/// This year, for a date typed without one.
fn this_year() -> i32 {
    chrono::Local::now().year()
}

// Reading the scripts.

/// A literal argument of a call.
#[derive(Clone, Debug, PartialEq)]
enum Lit {
    Num(f64),
    Str(String),
    Bool(bool),
}

/// The one statement a script holds, when it is one LimarePDF reads.
#[derive(Clone, Debug, PartialEq)]
enum Stmt {
    /// A call of a function by its name, with literal arguments.
    Call(String, Vec<Lit>),
    /// `event.X = event.X.toUpperCase()`: `change` when X is `change`, else `value`.
    Upper { change: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Token {
    Name(String),
    Num(f64),
    Str(String),
    Punct(char),
    /// An operator of more than one character ([`OPS`]).
    Op(&'static str),
}

/// JavaScript's operators of more than one character, the longest first, as it reads them:
/// each one token, so that `a++b` or `x += 1` isn't read as something else.
const OPS: [&str; 33] = [
    ">>>=", "===", "!==", "**=", "<<=", ">>=", ">>>", "...", "&&=", "||=", "??=", "==", "!=", "<=",
    ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "=>",
    "**", "<<", ">>",
];

/// A script's tokens, or `None` for one holding what a standard call never does (a regular
/// expression, a string that doesn't end).
fn tokens(src: &str) -> Option<Vec<Token>> {
    Some(tokens_lines(src)?.into_iter().map(|t| t.0).collect())
}

/// Whether `c` is space as JavaScript reads a script and trims text: its white space and line
/// ends (not U+0085, which Rust counts as space).
pub(crate) fn js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// A script's tokens, each with whether a line ends before it (in a comment too), as
/// JavaScript reads them where a statement ends without a semicolon; `None` for a script
/// LimarePDF doesn't read (a character no script it reads has, a string or comment that
/// doesn't end, a number in another base).
pub(crate) fn tokens_lines(src: &str) -> Option<Vec<(Token, bool)>> {
    let s: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = false;
    let at = |i: usize| s.get(i).copied();
    while let Some(c) = at(i) {
        if js_space(c) {
            line |= is_line_end(c);
            i += 1;
        } else if c == '/' && at(i + 1) == Some('/') {
            while at(i).is_some_and(|c| !is_line_end(c)) {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == Some('*') {
            i += 2;
            loop {
                match (at(i), at(i + 1)) {
                    (Some('*'), Some('/')) => break,
                    (Some(c), _) => {
                        line |= is_line_end(c);
                        i += 1;
                    }
                    (None, _) => return None,
                }
            }
            i += 2;
        } else {
            let start = out.len();
            i = token(&s, i, &mut out)?;
            if let Some(t) = out.get_mut(start) {
                t.1 = std::mem::take(&mut line);
            }
        }
    }
    Some(out)
}

/// The token starting at `i` of `s`, pushed to `out` (with no line end before it yet), and
/// where it ends; `None` for one LimarePDF doesn't read.
fn token(s: &[char], mut i: usize, out: &mut Vec<(Token, bool)>) -> Option<usize> {
    let at = |i: usize| s.get(i).copied();
    let c = at(i)?;
    let mut push = |t: Token| out.push((t, false));
    if c.is_alphabetic() || c == '_' || c == '$' {
        let start = i;
        while at(i).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$') {
            i += 1;
        }
        push(Token::Name(s[start..i].iter().collect()));
    } else if c.is_ascii_digit() || c == '.' && at(i + 1).is_some_and(|c| c.is_ascii_digit()) {
        let start = i;
        let digits = |i: &mut usize| {
            while at(*i).is_some_and(|c| c.is_ascii_digit()) {
                *i += 1;
            }
        };
        digits(&mut i);
        if at(i) == Some('.') {
            i += 1;
            digits(&mut i);
        }
        if matches!(at(i), Some('e' | 'E')) {
            i += 1;
            if matches!(at(i), Some('+' | '-')) {
                i += 1;
            }
            let exp = i;
            digits(&mut i);
            if i == exp {
                return None;
            }
        }
        let text: String = s[start..i].iter().collect();
        // A leading zero before more digits is an old octal number: not read.
        let b = text.as_bytes();
        if b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit() {
            return None;
        }
        // `0x10`, `5px`: a number runs straight into a name.
        if at(i).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$') {
            return None;
        }
        push(Token::Num(text.parse().ok()?));
    } else if c == '"' || c == '\'' {
        let (text, end) = string_literal(s, i + 1, c)?;
        push(Token::Str(text));
        i = end;
    } else if let Some(op) = op_at(s, i) {
        push(Token::Op(op));
        i += op.len();
    } else if "(){}[],;.=+-*/%<>!?:&|^~".contains(c) {
        push(Token::Punct(c));
        i += 1;
    } else {
        return None;
    }
    Some(i)
}

/// The operator of more than one character ([`OPS`]) starting at `i` of `s`, if one does.
fn op_at(s: &[char], i: usize) -> Option<&'static str> {
    (OPS.iter().copied()).find(|op| (op.chars().enumerate()).all(|(k, o)| s.get(i + k) == Some(&o)))
}

fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// A string literal's text from just after its opening `quote` at `start`, with its escapes
/// read as JavaScript reads them, and where it ends; `None` when it doesn't end on its line or
/// holds an old octal escape.
fn string_literal(s: &[char], start: usize, quote: char) -> Option<(String, usize)> {
    let mut units: Vec<u16> = Vec::new();
    let push = |units: &mut Vec<u16>, c: char| {
        let mut buf = [0; 2];
        units.extend_from_slice(c.encode_utf16(&mut buf));
    };
    let hex = |from: usize, n: usize| -> Option<u32> {
        let h: String = s.get(from..from + n)?.iter().collect();
        if h.chars().all(|c| c.is_ascii_hexdigit()) {
            u32::from_str_radix(&h, 16).ok()
        } else {
            None
        }
    };
    let mut i = start;
    loop {
        let c = *s.get(i)?;
        i += 1;
        if c == quote {
            break;
        }
        if is_line_end(c) {
            return None;
        }
        if c != '\\' {
            push(&mut units, c);
            continue;
        }
        let e = *s.get(i)?;
        i += 1;
        match e {
            'n' => push(&mut units, '\n'),
            'r' => push(&mut units, '\r'),
            't' => push(&mut units, '\t'),
            'b' => push(&mut units, '\u{8}'),
            'f' => push(&mut units, '\u{c}'),
            'v' => push(&mut units, '\u{b}'),
            '0' if !s.get(i).is_some_and(|c| c.is_ascii_digit()) => push(&mut units, '\0'),
            '0'..='7' => return None,
            'x' => {
                units.push(hex(i, 2)? as u16);
                i += 2;
            }
            'u' if s.get(i) == Some(&'{') => {
                let end = (i + 1..s.len()).find(|&j| s[j] == '}')?;
                let code = hex(i + 1, end - i - 1)?;
                push(&mut units, char::from_u32(code)?);
                i = end + 1;
            }
            'u' => {
                units.push(hex(i, 4)? as u16);
                i += 4;
            }
            // A line continued: nothing.
            '\r' if s.get(i) == Some(&'\n') => i += 1,
            e if is_line_end(e) => {}
            e => push(&mut units, e),
        }
    }
    // A surrogate left alone becomes U+FFFD, as it can't be shown.
    let text = char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{fffd}'))
        .collect();
    Some((text, i))
}

/// The one statement `src` holds when it is a call with literal arguments or the one-line
/// capitals; `Ok(None)` for a script of nothing (spaces, comments and semicolons);
/// `Err(())` for anything else.
fn statement(src: &str) -> Result<Option<Stmt>, ()> {
    let t = tokens(src).ok_or(())?;
    let semi = |t: &Token| *t == Token::Punct(';');
    let start = t.iter().position(|t| !semi(t)).unwrap_or(t.len());
    let end = t.iter().rposition(|t| !semi(t)).map_or(start, |e| e + 1);
    let t = &t[start..end];
    if t.is_empty() {
        return Ok(None);
    }
    let name = |t: &Token, n: &str| matches!(t, Token::Name(x) if x == n);
    let p = |t: &Token, c: char| *t == Token::Punct(c);
    // event.X = event.X.toUpperCase()
    if t.first().is_some_and(|t| name(t, "event")) {
        let [_, d1, Token::Name(x), eq, e2, d2, x2, d3, up, open, close] = t else {
            return Err(());
        };
        let shape = (x == "change" || x == "value") && p(d1, '.') && p(eq, '=');
        let shape = shape && name(e2, "event") && p(d2, '.') && name(x2, x) && p(d3, '.');
        if shape && name(up, "toUpperCase") && p(open, '(') && p(close, ')') {
            return Ok(Some(Stmt::Upper {
                change: x == "change",
            }));
        }
        return Err(());
    }
    let [Token::Name(f), open, rest @ .., close] = t else {
        return Err(());
    };
    if !p(open, '(') || !p(close, ')') {
        return Err(());
    }
    let mut args = Vec::new();
    let mut rest = rest;
    while !rest.is_empty() {
        let (lit, after) = match rest {
            [Token::Punct(sign @ ('-' | '+')), Token::Num(n), after @ ..] => {
                (Lit::Num(if *sign == '-' { -n } else { *n }), after)
            }
            [Token::Num(n), after @ ..] => (Lit::Num(*n), after),
            [Token::Str(s), after @ ..] => (Lit::Str(s.clone()), after),
            [Token::Name(b), after @ ..] if b == "true" || b == "false" => {
                (Lit::Bool(b == "true"), after)
            }
            _ => return Err(()),
        };
        args.push(lit);
        rest = match after {
            [] => after,
            [comma, after @ ..] if p(comma, ',') && !after.is_empty() => after,
            _ => return Err(()),
        };
    }
    Ok(Some(Stmt::Call(f.clone(), args)))
}

/// A literal as a number, as `AFMakeNumber` takes one: a number, or a string holding one.
fn num(l: &Lit) -> Option<f64> {
    match l {
        Lit::Num(n) => Some(*n),
        Lit::Str(s) => plain_number(s),
        Lit::Bool(_) => None,
    }
}

/// A literal as a whole number up to `max`.
fn whole(l: &Lit, max: u32) -> Option<u32> {
    let n = num(l)?;
    (n.fract() == 0.0 && (0.0..=f64::from(max)).contains(&n)).then_some(n as u32)
}

/// A literal as JavaScript takes it for true or false.
fn truth(l: &Lit) -> bool {
    match l {
        Lit::Bool(b) => *b,
        Lit::Num(n) => *n != 0.0 && !n.is_nan(),
        Lit::Str(s) => !s.is_empty(),
    }
}

/// A separator style, as pdf.js takes it: rounded down, into 0 to 4.
fn sep_style(l: &Lit) -> Option<u8> {
    let n = num(l)?;
    Some(n.floor().clamp(0.0, 4.0) as u8)
}

/// A date format given by its number in `list`, or as a string.
fn format_arg(l: &Lit, list: &[&str]) -> Option<String> {
    match l {
        Lit::Str(s) => Some(s.clone()),
        l => Some(list.get(whole(l, u32::MAX)? as usize)?.to_string()),
    }
}

fn special(l: &Lit) -> Option<Special> {
    Some(match whole(l, 3)? {
        0 => Special::Zip,
        1 => Special::ZipPlus4,
        2 => Special::Phone,
        _ => Special::Ssn,
    })
}

/// A format script's format, when it is one LimarePDF reads.
fn read_format(s: &Stmt) -> Option<Format> {
    let Stmt::Call(f, a) = s else {
        return (*s == Stmt::Upper { change: false }).then_some(Format::Upper);
    };
    Some(match (f.as_str(), a.as_slice()) {
        ("AFNumber_Format", [dec, sep, neg, _, Lit::Str(currency), before]) => {
            Format::Number(NumberFormat {
                decimals: whole(dec, MAX_DECIMALS)?,
                sep: sep_style(sep)?,
                neg: whole(neg, 3)? as u8,
                currency: currency.clone(),
                before: truth(before),
            })
        }
        ("AFPercent_Format", [dec, sep, rest @ ..]) if rest.len() <= 1 => Format::Percent {
            decimals: whole(dec, MAX_DECIMALS)?,
            sep: sep_style(sep)?,
            before: rest.first().is_some_and(truth),
        },
        ("AFDate_FormatEx" | "AFTime_FormatEx", [Lit::Str(f)]) => Format::Date(f.clone()),
        ("AFDate_Format", [f]) => Format::Date(format_arg(f, &DATE_FORMATS)?),
        ("AFTime_Format", [f]) => Format::Date(format_arg(f, &TIME_FORMATS)?),
        ("AFSpecial_Format", [psf]) => Format::Special(special(psf)?),
        _ => return None,
    })
}

/// A keystroke script's check, when it is one LimarePDF reads.
fn read_keystroke(s: &Stmt) -> Option<Keystroke> {
    let Stmt::Call(f, a) = s else {
        let Stmt::Upper { change } = s else {
            return None;
        };
        return Some(Keystroke::Upper { whole: !change });
    };
    let numbered = |l: &Lit, list: &[&str]| {
        let n = whole(l, u32::MAX)? as usize;
        Some(Keystroke::Date(list.get(n)?.to_string()))
    };
    Some(match (f.as_str(), a.as_slice()) {
        ("AFNumber_Keystroke", [_, sep, _, _, _, _]) | ("AFPercent_Keystroke", [_, sep]) => {
            Keystroke::Number {
                comma: num(sep)? > 1.0,
            }
        }
        ("AFDate_KeystrokeEx" | "AFTime_KeystrokeEx", [Lit::Str(f)]) => Keystroke::Date(f.clone()),
        ("AFDate_Keystroke", [n]) => numbered(n, &DATE_FORMATS)?,
        ("AFTime_Keystroke", [n]) => numbered(n, &TIME_FORMATS)?,
        ("AFSpecial_Keystroke", [psf]) => Keystroke::Special(special(psf)?),
        ("AFSpecial_KeystrokeEx", [Lit::Str(m)]) => Keystroke::Mask(m.clone()),
        _ => return None,
    })
}

/// A validate script's check, when it is one LimarePDF reads.
fn read_validate(s: &Stmt) -> Option<Validate> {
    let Stmt::Call(f, a) = s else {
        return None;
    };
    match (f.as_str(), a.as_slice()) {
        ("AFRange_Validate", [gt, min, lt, max]) => {
            let end = |on: &Lit, n: &Lit| match truth(on) {
                true => num(n).map(Some),
                false => Some(None),
            };
            Some(Validate::Range {
                min: end(gt, min)?,
                max: end(lt, max)?,
            })
        }
        _ => None,
    }
}

/// The [`FieldScripts`] of a text field whose format, keystroke, validate and calculate scripts
/// are these, as [`Pdf::field_scripts`] reads them: for the fuzz targets
/// ([`crate::fuzz_seam`]).
#[cfg(fuzzing)]
pub(crate) fn scripts_of(
    format: &str,
    keystroke: &str,
    validate: &str,
    calculate: &str,
) -> FieldScripts {
    let read = |js: &str| match js.len() > MAX_SCRIPT {
        true => None,
        false => statement(js).ok().flatten(),
    };
    FieldScripts {
        format: read(format).and_then(|s| read_format(&s)),
        keystroke: read(keystroke).and_then(|s| read_keystroke(&s)),
        validate: read(validate).and_then(|s| read_validate(&s)),
        calculate: read_calculation(calculate).ok().flatten(),
        unread: Vec::new(),
    }
}

/// What one of a field's additional actions holds.
enum Script {
    /// No script, or one of nothing.
    None,
    /// A script's text.
    Text(String),
    /// Another action, a chain of them, or a script too long or broken to read.
    Other,
}

impl Pdf {
    /// What the field `d` (of `kind`) does with its value through its scripts (`/AA`), read as
    /// [`FieldScripts`] reads them, charged to `work` a step for each action and each byte
    /// read. Only a text field's scripts are read; other fields' scripts are named as not
    /// read.
    pub(crate) fn field_scripts(
        &self,
        d: &Dictionary,
        kind: &FieldKind,
        work: &mut Work,
    ) -> Result<FieldScripts, TooComplex> {
        let mut out = FieldScripts::default();
        let Some(aa) = d.get(b"AA").ok().and_then(|o| self.dict_of(o)) else {
            return Ok(out);
        };
        let text = matches!(kind, FieldKind::Text { .. });
        for (key, trigger) in [
            (b"F", Trigger::Format),
            (b"K", Trigger::Keystroke),
            (b"V", Trigger::Validate),
            (b"C", Trigger::Calculate),
        ] {
            let Ok(o) = aa.get(key) else {
                continue;
            };
            work.take(1)?;
            let script = self.script_of(o, work)?;
            if trigger == Trigger::Calculate {
                match script {
                    Script::None => {}
                    Script::Text(js) => match read_calculation(&js) {
                        Ok(None) => {}
                        Ok(Some(c)) if text => out.calculate = Some(c),
                        _ => out.unread.push(trigger),
                    },
                    Script::Other => out.unread.push(trigger),
                }
                continue;
            }
            let s = match script {
                Script::None => continue,
                Script::Other => None,
                Script::Text(js) => match statement(&js) {
                    Ok(None) => continue,
                    Ok(Some(s)) => text.then_some(s),
                    Err(()) => None,
                },
            };
            let read = match (trigger, &s) {
                (Trigger::Format, Some(s)) => read_format(s).map(|f| out.format = Some(f)),
                (Trigger::Keystroke, Some(s)) => read_keystroke(s).map(|k| out.keystroke = Some(k)),
                (Trigger::Validate, Some(s)) => read_validate(s).map(|v| out.validate = Some(v)),
                _ => None,
            };
            if read.is_none() {
                out.unread.push(trigger);
            }
        }
        Ok(out)
    }

    /// The script the action `o` runs.
    fn script_of(&self, o: &Object, work: &mut Work) -> Result<Script, TooComplex> {
        let Some(a) = self.dict_of(o) else {
            return Ok(Script::None);
        };
        let kind = a.get(b"S").ok().and_then(|o| self.name_value(o));
        if kind != Some(b"JavaScript") || a.has(b"Next") {
            return Ok(Script::Other);
        }
        let Some(js) = a.get(b"JS").ok().and_then(|o| self.doc.dereference(o).ok()) else {
            return Ok(Script::None);
        };
        let bytes = match js.1 {
            Object::String(s, _) if s.len() <= MAX_SCRIPT => s.clone(),
            Object::Stream(s) => match s.decompressed_content_with_limit(MAX_SCRIPT) {
                Ok(data) => data,
                Err(_) => return Ok(Script::Other),
            },
            _ => return Ok(Script::Other),
        };
        work.take(bytes.len() as u64)?;
        Ok(Script::Text(decode_text(&bytes)))
    }
}

// Numbers.

/// A number as a field's value holds it: optional sign, digits with a point (or a comma, when
/// there is no point) and an exponent, around spaces; `None` for anything else, also numbers
/// too large to hold.
pub(crate) fn plain_number(s: &str) -> Option<f64> {
    let t = s.trim();
    let t = match t.contains('.') {
        true => t.to_string(),
        false => t.replacen(',', ".", 1),
    };
    let b = t.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    let digits = |i: &mut usize| {
        let start = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i - start
    };
    let mut n = digits(&mut i);
    if b.get(i) == Some(&b'.') {
        i += 1;
        n += digits(&mut i);
    }
    if n == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    t.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// Whether `t` (trimmed) can still become a number: what a number field takes while typing.
fn typing_number(t: &str, comma: bool) -> bool {
    let mark = if comma { ',' } else { '.' };
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    let mut marks = 0;
    t.chars().all(|c| match c {
        '0'..='9' => true,
        c if c == mark => {
            marks += 1;
            marks == 1
        }
        _ => false,
    })
}

/// Whether `t` (trimmed) is a number a number field keeps: a sign, digits and one decimal
/// mark (a comma when `comma`), with a digit somewhere.
fn whole_number(t: &str, comma: bool) -> bool {
    typing_number(t, comma) && t.chars().any(|c| c.is_ascii_digit())
}

/// [`FieldScripts::entered`] for a number field: one with a decimal comma takes a comma or a
/// point, and keeps a number with a point.
fn entered_number(value: &str, comma: bool) -> Result<String, String> {
    let t = value.trim();
    if t.is_empty() {
        return Ok(value.to_string());
    }
    match comma {
        // Acrobat keeps the number read, as JavaScript writes it; where that takes an exponent,
        // or the number is too large to hold, the digits typed, which the field takes again.
        true if whole_number(t, true) || whole_number(t, false) => Ok(
            match plain_number(&t.replacen(',', ".", 1)).map(js_number) {
                Some(n) if !n.contains('e') => n,
                _ => number_digits(t),
            },
        ),
        false if whole_number(t, false) => Ok(value.to_string()),
        _ => Err(number_said(comma)),
    }
}

/// A number typed with a comma or a point, written with a point and without a `+`, leading
/// zeros or zeros ending its decimals.
fn number_digits(t: &str) -> String {
    let minus = t.starts_with('-');
    let t = t.trim_start_matches(['+', '-']);
    let (whole, part) = t.split_once([',', '.']).unwrap_or((t, ""));
    let (whole, part) = (whole.trim_start_matches('0'), part.trim_end_matches('0'));
    let mut out = String::new();
    if minus && !(whole.is_empty() && part.is_empty()) {
        out.push('-');
    }
    out.push_str(match whole.is_empty() {
        true => "0",
        false => whole,
    });
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
    out
}

/// A number as JavaScript writes it (`String(x)`): the fewest digits that read back as it, of
/// two as close the even one, with an exponent from 10²¹ and below 10⁻⁶; `NaN`, `Infinity`.
pub(crate) fn js_number(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    // How many digits Rust's shortest form takes, then the number rounded to them from its
    // exact digits, a tie to even: Rust's own choice between two as close isn't JavaScript's.
    let short = format!("{:e}", x.abs());
    let k = short
        .split('e')
        .next()
        .map_or(1, |m| m.bytes().filter(u8::is_ascii_digit).count());
    let exact = format!("{:.*e}", 800, x.abs());
    let (mantissa, exp) = exact.split_once('e').unwrap_or((&exact, "0"));
    let mut exp: i32 = exp.parse().unwrap_or(0);
    let all: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    let (mut d, rest) = (all[..k].to_vec(), &all[k..]);
    let up = match rest.first() {
        Some(b'6'..=b'9') => true,
        Some(b'5') => rest[1..].iter().any(|&c| c != b'0') || d[k - 1] % 2 == 1,
        _ => false,
    };
    if up {
        let mut i = k;
        loop {
            if i == 0 {
                d.insert(0, b'1');
                d.pop();
                exp += 1;
                break;
            }
            i -= 1;
            if d[i] == b'9' {
                d[i] = b'0';
            } else {
                d[i] += 1;
                break;
            }
        }
    }
    while d.len() > 1 && d.last() == Some(&b'0') {
        d.pop();
    }
    let digits = String::from_utf8(d).unwrap_or_default();
    let sign = if x < 0.0 { "-" } else { "" };
    let n = digits.len() as i32;
    let body = if (-6..21).contains(&exp) {
        if exp >= n - 1 {
            format!("{digits}{}", "0".repeat((exp - n + 1) as usize))
        } else if exp >= 0 {
            let (int, frac) = digits.split_at(exp as usize + 1);
            format!("{int}.{frac}")
        } else {
            format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let (first, more) = digits.split_at(1);
        let more = if more.is_empty() {
            String::new()
        } else {
            format!(".{more}")
        };
        let e = if exp >= 0 {
            format!("+{exp}")
        } else {
            exp.to_string()
        };
        format!("{first}{more}e{e}")
    };
    format!("{sign}{body}")
}

/// [`Format::shown`] for a number: `None` when the value isn't one.
fn number_shown(f: &NumberFormat, value: &str) -> Option<Formatted> {
    let x = plain_number(value)?;
    let neg = x < 0.0;
    let mut out = String::new();
    if neg && f.before && f.neg == 0 {
        out.push('-');
    }
    let brackets = neg && (f.neg == 2 || f.neg == 3);
    if brackets {
        out.push('(');
    }
    if f.before {
        out.push_str(&f.currency);
    }
    let x = if neg && (f.neg != 0 || f.before) {
        -x
    } else {
        x
    };
    out.push_str(&number_text(x, f.decimals, f.sep));
    if !f.before {
        out.push_str(&f.currency);
    }
    if brackets {
        out.push(')');
    }
    Some(Formatted {
        text: out,
        red: neg && (f.neg == 1 || f.neg == 3),
    })
}

/// `x` with `decimals` decimals and separator style `sep` ([`NumberFormat::sep`]), as
/// Acrobat's `util.printf("%,S.Nf")` writes it.
fn number_text(x: f64, decimals: u32, sep: u8) -> String {
    let (thousands, mark) = match sep {
        0 => (",", '.'),
        1 => ("", '.'),
        2 => (".", ','),
        3 => ("", ','),
        _ => ("'", '.'),
    };
    let mut int = x.trunc();
    let fixed = to_fixed((x - int).abs(), decimals);
    // The fraction rounded to 1 carries into the whole part.
    if fixed.starts_with('1') {
        int += x.signum();
    }
    let dec = match fixed.split_once('.') {
        Some((_, d)) => format!("{mark}{d}"),
        None => String::new(),
    };
    let neg = int < 0.0 || x < 0.0;
    let digits = format!("{:.0}", int.abs());
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push_str(thousands);
        }
        grouped.push(c);
    }
    format!("{}{grouped}{dec}", if neg { "-" } else { "" })
}

/// JavaScript's `x.toFixed(n)` for `x` from 0 to below 1: `x` rounded to `n` decimals, a tie
/// going up.
fn to_fixed(x: f64, n: u32) -> String {
    let n = n as usize;
    // A tie when `x` is an odd number of 2^-(n+1): then x × 10^n ends in exactly .5.
    let t = x * 2f64.powi(n as i32 + 1);
    let tie = t < 9_007_199_254_740_992.0 && t.fract() == 0.0 && t % 2.0 == 1.0;
    if !tie {
        return format!("{x:.n$}");
    }
    // Exact with one more decimal, a 5: dropped, and the rest one more.
    let exact = format!("{:.*}", n + 1, x);
    let mut digits: Vec<u8> = exact[..exact.len() - 1].bytes().collect();
    if digits.last() == Some(&b'.') {
        digits.pop();
    }
    for d in digits.iter_mut().rev() {
        match *d {
            b'.' => continue,
            b'9' => *d = b'0',
            _ => {
                *d += 1;
                break;
            }
        }
    }
    // Below 1, the whole part is 0 and takes the carry, so it never grows a digit.
    String::from_utf8(digits).unwrap_or_default()
}

// Dates and times.

/// A date and time, as a format reads and writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct When {
    year: i32,
    /// From 0.
    month: u32,
    day: u32,
    hours: u32,
    minutes: u32,
    seconds: u32,
}

impl When {
    fn date(&self) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(self.year, self.month.checked_add(1)?, self.day)
    }

    /// Itself, when it is a date and time that exists.
    fn checked(self) -> Option<When> {
        let time = self.hours < 24 && self.minutes < 60 && self.seconds < 60;
        (time && self.date().is_some()).then_some(self)
    }
}

/// A piece of a date format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Lit(char),
    Tok(&'static str),
}

const TOKENS: [&str; 20] = [
    "mmmm", "mmm", "mm", "m", "dddd", "ddd", "dd", "d", "yyyy", "yy", "HH", "H", "hh", "h", "MM",
    "M", "ss", "s", "tt", "t",
];

/// A date format's pieces: at each place the longest token, a character after `\` as itself.
fn parts(format: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut rest = format;
    while let Some(c) = rest.chars().next() {
        if c == '\\' {
            let mut chars = rest[1..].chars();
            if let Some(e) = chars.next() {
                out.push(Part::Lit(e));
            }
            rest = chars.as_str();
            continue;
        }
        match TOKENS.iter().find(|t| rest.starts_with(**t)) {
            Some(t) => {
                out.push(Part::Tok(t));
                rest = &rest[t.len()..];
            }
            None => {
                out.push(Part::Lit(c));
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// `when` written in `format`, as `util.printd` writes it.
fn print_date(format: &str, when: &When) -> String {
    let h12 = 1 + (when.hours + 11) % 12;
    let weekday = when
        .date()
        .map_or(0, |d| d.weekday().num_days_from_sunday() as usize);
    let month = MONTHS[when.month as usize % 12];
    let mut out = String::new();
    for p in parts(format) {
        match p {
            Part::Lit(c) => out.push(c),
            Part::Tok(t) => out.push_str(&match t {
                "mmmm" => month.to_string(),
                "mmm" => month[..3].to_string(),
                "mm" => format!("{:02}", when.month + 1),
                "m" => (when.month + 1).to_string(),
                "dddd" => DAYS[weekday].to_string(),
                "ddd" => DAYS[weekday][..3].to_string(),
                "dd" => format!("{:02}", when.day),
                "d" => when.day.to_string(),
                "yyyy" => format!("{:04}", when.year),
                "yy" => format!("{:02}", when.year.rem_euclid(100)),
                "HH" => format!("{:02}", when.hours),
                "H" => when.hours.to_string(),
                "hh" => format!("{h12:02}"),
                "h" => h12.to_string(),
                "MM" => format!("{:02}", when.minutes),
                "M" => when.minutes.to_string(),
                "ss" => format!("{:02}", when.seconds),
                "s" => when.seconds.to_string(),
                "tt" => (if when.hours < 12 { "am" } else { "pm" }).to_string(),
                _ => (if when.hours < 12 { "a" } else { "p" }).to_string(),
            }),
        }
    }
    out
}

/// A year of two digits: below 50 in this century, else the last.
fn full_year(y: i32) -> i32 {
    match y {
        0..=49 => y + 2000,
        50..=99 => y + 1900,
        y => y,
    }
}

/// The date and time `text` gives in `format`, a missing year being `year`: written in the
/// format exactly (month and day names in any case), else as an ISO date (2026-12-09), else
/// read from its numbers and a month's name ([`guess_date`]). `None` when it gives none, or
/// one that doesn't exist (31 February).
fn parse_date(format: &str, text: &str, year: i32) -> Option<When> {
    let parts = parts(format);
    let found = (exact_date(&parts, text))
        .or_else(|| iso_date(text))
        .or_else(|| guess_date(&parts, text, year));
    found.and_then(When::checked)
}

/// `text`, a date a field takes in `format`, as an XFA form's data holds dates (2026-12-11), to
/// the month or the year when the format shows no day or no month: `None` when it gives none.
pub(crate) fn data_date(format: &str, text: &str) -> Option<String> {
    let parts = parts(format);
    let has = |toks: &[&str]| (parts.iter()).any(|p| matches!(p, Part::Tok(t) if toks.contains(t)));
    let w = parse_date(format, text, this_year())?;
    Some(if has(&["dd", "d"]) {
        format!("{:04}-{:02}-{:02}", w.year, w.month + 1, w.day)
    } else if has(&["mmmm", "mmm", "mm", "m"]) {
        format!("{:04}-{:02}", w.year, w.month + 1)
    } else {
        format!("{:04}", w.year)
    })
}

/// What the format's tokens read, before the date is put together.
#[derive(Clone, Copy, Debug, Default)]
struct Read {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
    hours: Option<u32>,
    minutes: Option<u32>,
    seconds: Option<u32>,
    pm: Option<bool>,
}

impl Read {
    fn when(&self, defaults: When) -> When {
        let mut hours = self.hours.unwrap_or(defaults.hours);
        if let Some(pm) = self.pm {
            hours = hours % 12 + if pm { 12 } else { 0 };
        }
        When {
            year: self.year.unwrap_or(defaults.year),
            month: self.month.unwrap_or(defaults.month),
            day: self.day.unwrap_or(defaults.day),
            hours,
            minutes: self.minutes.unwrap_or(defaults.minutes),
            seconds: self.seconds.unwrap_or(defaults.seconds),
        }
    }
}

/// The most characters one of a format's parts takes: a month's or a weekday's name
/// (September, Wednesday). Each takes one at least.
const LONGEST_PART: usize = 9;

/// The ends [`match_parts`] has found dead: the parts left that can't match the text left,
/// whatever was read before them. A format whose tokens can each be read two ways (`dHdH…`
/// against a run of digits) has as many readings as two to the power of its tokens, nearly
/// all of them through the same few ends, so each end is tried once.
struct Dead {
    /// A bit for each count of parts left and of characters left.
    ends: Vec<u64>,
    /// The characters in the text, and one.
    across: usize,
    /// The ends tried.
    #[cfg(test)]
    tried: u64,
}

impl Dead {
    fn new(parts: usize, text: usize) -> Dead {
        let across = text + 1;
        Dead {
            ends: vec![0; ((parts + 1) * across).div_ceil(64)],
            across,
            #[cfg(test)]
            tried: 0,
        }
    }

    fn is(&self, parts: usize, text: usize) -> bool {
        let at = parts * self.across + text;
        self.ends[at / 64] >> (at % 64) & 1 == 1
    }

    fn set(&mut self, parts: usize, text: usize) {
        let at = parts * self.across + text;
        self.ends[at / 64] |= 1 << (at % 64);
    }
}

/// `text` written in the format `parts` exactly, as `util.scand` reads it.
fn exact_date(parts: &[Part], text: &str) -> Option<When> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < parts.len() || chars.len() > LONGEST_PART * parts.len() {
        return None;
    }
    let mut dead = Dead::new(parts.len(), chars.len());
    let read = match_parts(parts, &chars, Read::default(), &mut dead)?;
    // As pdf.js: year 2000, 1 January, midnight, for what the format doesn't give.
    Some(read.when(When {
        year: 2000,
        month: 0,
        day: 1,
        hours: 0,
        minutes: 0,
        seconds: 0,
    }))
}

/// Match `parts` against all of `text`, trying the longer reading of a token first. Whether
/// the parts left match the text left doesn't hang on what was `read` before, so an end found
/// `dead` isn't tried again: the reading found is the one found without that, in as many
/// steps as the format has parts times the text has characters, at most.
fn match_parts(parts: &[Part], text: &[char], read: Read, dead: &mut Dead) -> Option<Read> {
    let Some((first, rest)) = parts.split_first() else {
        return text.is_empty().then_some(read);
    };
    if dead.is(parts.len(), text.len()) {
        return None;
    }
    #[cfg(test)]
    {
        dead.tried += 1;
    }
    let found = match *first {
        Part::Lit(c) => match text.first() {
            Some(&t) if t == c => match_parts(rest, &text[1..], read, dead),
            _ => None,
        },
        Part::Tok(tok) => (token_ways(tok, text, read).into_iter())
            .find_map(|(len, r)| match_parts(rest, &text[len..], r, dead)),
    };
    if found.is_none() {
        dead.set(parts.len(), text.len());
    }
    found
}

/// The ways the token `tok` can be read at the start of `text`, the longer first: how many
/// characters each takes, and `read` with what it reads.
fn token_ways(tok: &str, text: &[char], read: Read) -> Vec<(usize, Read)> {
    let starts = |word: &str| {
        let n = word.chars().count();
        text.len() >= n && (text.iter().zip(word.chars())).all(|(a, b)| a.eq_ignore_ascii_case(&b))
    };
    let number = |len: usize| -> Option<u32> {
        let s = text.get(..len)?;
        if !s.iter().all(char::is_ascii_digit) {
            return None;
        }
        s.iter().collect::<String>().parse().ok()
    };
    let mut out = Vec::new();
    let mut way = |len: usize, set: &dyn Fn(&mut Read)| {
        let mut r = read;
        set(&mut r);
        out.push((len, r));
    };
    match tok {
        "mmmm" | "mmm" | "dddd" | "ddd" => {
            let month = tok.starts_with('m');
            let list: &[&str] = if month { &MONTHS } else { &DAYS };
            let mut names: Vec<(usize, u32)> = (list.iter().enumerate())
                .map(|(i, n)| (if tok.len() == 3 { &n[..3] } else { n }, i as u32))
                .filter(|(n, _)| starts(n))
                .map(|(n, i)| (n.len(), i))
                .collect();
            names.sort_by_key(|w| std::cmp::Reverse(w.0));
            // A weekday's name is only checked: the day comes from its number.
            for (len, i) in names {
                way(len, &|r: &mut Read| {
                    if month {
                        r.month = Some(i);
                    }
                });
            }
        }
        "yyyy" => {
            if let Some(n) = number(4) {
                way(4, &|r: &mut Read| r.year = Some(n as i32));
            }
        }
        "yy" => {
            if let Some(n) = number(2) {
                way(2, &|r: &mut Read| r.year = Some(full_year(n as i32)));
            }
        }
        "tt" | "t" => {
            let half = text.first().map(char::to_ascii_lowercase);
            let m = tok.len() == 1 || text.get(1).is_some_and(|c| c.eq_ignore_ascii_case(&'m'));
            if let Some(h @ ('a' | 'p')) = half.filter(|_| m) {
                way(tok.len(), &|r: &mut Read| r.pm = Some(h == 'p'));
            }
        }
        t => {
            let lens: &[usize] = if t.len() == 2 { &[2] } else { &[2, 1] };
            for &len in lens {
                let Some(n) = number(len) else {
                    continue;
                };
                match t.chars().next() {
                    Some('m') if (1..=12).contains(&n) => {
                        way(len, &|r: &mut Read| r.month = Some(n - 1));
                    }
                    Some('m') => {}
                    Some('d') => way(len, &|r: &mut Read| r.day = Some(n)),
                    Some('H' | 'h') => way(len, &|r: &mut Read| r.hours = Some(n)),
                    Some('M') => way(len, &|r: &mut Read| r.minutes = Some(n)),
                    _ => way(len, &|r: &mut Read| r.seconds = Some(n)),
                }
            }
        }
    }
    out
}

/// What a format's token takes when a date is read from its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Year,
    Month,
    Day,
    Hours,
    Minutes,
    Seconds,
}

/// `text` read from its numbers in the order of the format's tokens, as Acrobat reads a date
/// typed another way (2026-12-9 for yyyy/mm/dd): a number of three digits or more is the
/// year wherever it is, a month's name the month, and am or pm the half of the day when the
/// format has one. Only the year may be missing, then `year`, and minutes and seconds at the
/// end, then 0; one run of digits is cut where the format's numbers end (20261209).
fn guess_date(parts: &[Part], text: &str, year: i32) -> Option<When> {
    let has_half = (parts.iter()).any(|p| matches!(p, Part::Tok("t" | "tt")));
    let mut slots: Vec<(Slot, usize)> = (parts.iter())
        .filter_map(|p| match p {
            Part::Tok(t) => Some(*t),
            Part::Lit(_) => None,
        })
        .filter_map(|t| {
            let slot = match t.chars().next()? {
                'y' => Slot::Year,
                'm' => Slot::Month,
                'd' if t.len() <= 2 => Slot::Day,
                'H' | 'h' => Slot::Hours,
                'M' => Slot::Minutes,
                's' => Slot::Seconds,
                _ => return None,
            };
            Some((slot, if t == "yyyy" { 4 } else { 2 }))
        })
        .collect();
    // The numbers and words typed.
    let mut numbers: Vec<String> = Vec::new();
    let (mut month_word, mut pm) = (None, None);
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        if chars[i].is_ascii_digit() {
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            numbers.push(chars[start..i].iter().collect());
        } else if chars[i].is_alphabetic() {
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let w: Vec<char> = chars[start..i].to_vec();
            let is = |word: &str| {
                w.len() <= word.len()
                    && (w.iter().zip(word.chars())).all(|(a, b)| a.eq_ignore_ascii_case(&b))
            };
            // A month's name of three letters or more; a, am, p and pm.
            match MONTHS.iter().position(|m| w.len() >= 3 && is(m)) {
                Some(m) => month_word = Some(m as u32),
                None if is("am") => pm = Some(false),
                None if is("pm") => pm = Some(true),
                None => {}
            }
        } else {
            i += 1;
        }
    }
    let mut read = Read {
        month: month_word,
        pm: pm.filter(|_| has_half),
        ..Read::default()
    };
    if month_word.is_some() {
        slots.retain(|s| s.0 != Slot::Month);
    }
    // One run of digits for a format of several numbers: cut where each ends.
    if let [one] = numbers.as_slice() {
        let widths: usize = slots.iter().map(|s| s.1).sum();
        if slots.len() > 1 && one.len() == widths {
            let mut at = 0;
            numbers = (slots.iter())
                .map(|s| {
                    at += s.1;
                    one[at - s.1..at].to_string()
                })
                .collect();
        }
    }
    // A number of three digits or more is the year, wherever it is written.
    let long: Vec<usize> = (numbers.iter().enumerate())
        .filter(|(_, n)| n.len() >= 3)
        .map(|(i, _)| i)
        .collect();
    if let ([at], true) = (long.as_slice(), slots.iter().any(|s| s.0 == Slot::Year)) {
        let y = numbers.remove(*at);
        read.year = Some(full_year(y.parse().ok()?));
        slots.retain(|s| s.0 != Slot::Year);
    }
    if numbers.is_empty() && month_word.is_none() && read.year.is_none() {
        return None;
    }
    // What must be given: all but the minutes and seconds at the end.
    let need = (slots.iter())
        .rposition(|s| !matches!(s.0, Slot::Minutes | Slot::Seconds))
        .map_or(0, |i| i + 1);
    if numbers.len() < need {
        match slots.iter().position(|s| s.0 == Slot::Year) {
            Some(y) if y < need && numbers.len() + 1 == need => {
                slots.remove(y);
                read.year = Some(year);
            }
            _ => return None,
        }
    }
    for ((slot, _), n) in slots.iter().zip(&numbers) {
        let n: u32 = n.parse().ok()?;
        let ok = match slot {
            Slot::Year => {
                read.year = Some(full_year(i32::try_from(n).ok()?));
                true
            }
            Slot::Month => {
                read.month = n.checked_sub(1);
                (1..=12).contains(&n)
            }
            Slot::Day => {
                read.day = Some(n);
                (1..=31).contains(&n)
            }
            Slot::Hours => {
                read.hours = Some(n);
                n <= 23
            }
            Slot::Minutes => {
                read.minutes = Some(n);
                n <= 59
            }
            Slot::Seconds => {
                read.seconds = Some(n);
                n <= 59
            }
        };
        if !ok {
            return None;
        }
    }
    // As pdf.js: this year, 1 January, noon, for what isn't given.
    Some(read.when(When {
        year,
        month: 0,
        day: 1,
        hours: 12,
        minutes: 0,
        seconds: 0,
    }))
}

/// An ISO date, with a time or not: 2026-12-09, 2026-12-09T14:30.
fn iso_date(text: &str) -> Option<When> {
    let t = text.trim();
    let (date, time) = match t.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t)),
        None => (t, None),
    };
    let n = |s: &str, max: usize| -> Option<u32> {
        (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())?
    };
    let mut d = date.split('-');
    let (y, m, day) = (d.next()?, d.next()?, d.next()?);
    if d.next().is_some() || y.len() != 4 {
        return None;
    }
    let mut when = When {
        year: n(y, 4)? as i32,
        month: n(m, 2)?.checked_sub(1)?,
        day: n(day, 2)?,
        hours: 0,
        minutes: 0,
        seconds: 0,
    };
    if let Some(time) = time {
        let mut t = time.split(':');
        when.hours = n(t.next()?, 2)?;
        when.minutes = n(t.next()?, 2)?;
        if let Some(s) = t.next() {
            when.seconds = n(s, 2)?;
        }
        if t.next().is_some() {
            return None;
        }
    }
    Some(when)
}

// Special formats and patterns.

/// The pattern a special format shows `value` in.
fn special_mask(s: Special, value: &str) -> &'static str {
    match s {
        Special::Zip => "99999",
        Special::ZipPlus4 => "99999-9999",
        Special::Phone if printx("9999999999", value).chars().count() >= 10 => "(999) 999-9999",
        Special::Phone => "999-9999",
        Special::Ssn => "999-99-9999",
    }
}

/// `src` set in the pattern `mask`, as `util.printx` sets it: `9` takes the next digit, `A` the
/// next letter, `X` the next letter or digit, `?` the next character and `*` the rest, those
/// passed over dropped; `>` and `<` turn what follows to capitals or small letters, `=` back;
/// `\` takes the next character as itself, as do all others. It stops where `src` ends.
fn printx(mask: &str, src: &str) -> String {
    let src: Vec<char> = src.chars().collect();
    let (mut i, mut escaped, mut case) = (0, false, '=');
    let mut out = String::new();
    let put = |out: &mut String, c: char, case: char| match case {
        '>' => out.extend(c.to_uppercase()),
        '<' => out.extend(c.to_lowercase()),
        _ => out.push(c),
    };
    for m in mask.chars() {
        if escaped {
            out.push(m);
            escaped = false;
            continue;
        }
        if i >= src.len() {
            break;
        }
        let mut next = |out: &mut String, fits: fn(&char) -> bool, cased: bool| {
            while let Some(&c) = src.get(i) {
                i += 1;
                if fits(&c) {
                    put(out, c, if cased { case } else { '=' });
                    break;
                }
            }
        };
        match m {
            '?' => {
                put(&mut out, src[i], case);
                i += 1;
            }
            'X' => next(&mut out, char::is_ascii_alphanumeric, true),
            'A' => next(&mut out, char::is_ascii_alphabetic, true),
            '9' => next(&mut out, char::is_ascii_digit, false),
            '*' => {
                while let Some(&c) = src.get(i) {
                    put(&mut out, c, case);
                    i += 1;
                }
            }
            '\\' => escaped = true,
            '>' | '<' | '=' => case = m,
            m => out.push(m),
        }
    }
    out
}

/// Whether `value` fits the pattern `mask`: in full when `commit`, else as far as it goes.
/// Empty fits any.
fn mask_fits(mask: &str, value: &str, commit: bool) -> bool {
    let (m, v): (Vec<char>, Vec<char>) = (mask.chars().collect(), value.chars().collect());
    if m.is_empty() || v.is_empty() {
        return true;
    }
    if v.len() > m.len() || commit && v.len() < m.len() {
        return false;
    }
    v.iter().zip(&m).all(|(c, m)| match m {
        '9' => c.is_ascii_digit(),
        'A' => c.is_ascii_alphabetic(),
        'O' => c.is_ascii_alphanumeric(),
        'X' => true,
        m => m == c,
    })
}

/// `AFSpecial_KeystrokeEx`: `value` fits the pattern's letters alone (1234567 for 999-9999),
/// or the whole pattern.
fn mask_keystroke(mask: &str, value: &str, commit: bool) -> bool {
    let letters: String = mask.chars().filter(|c| "9AOX".contains(*c)).collect();
    mask_fits(&letters, value, commit) || mask_fits(mask, value, commit)
}

/// `AFSpecial_Keystroke`: `value` fits the special format's pattern (a phone number's short or
/// long one), or does without its brackets, dashes and spaces.
fn special_keystroke(s: Special, value: &str, commit: bool) -> bool {
    let (short, long) = match s {
        Special::Zip => ("99999", None),
        Special::ZipPlus4 => ("99999-9999", None),
        Special::Phone => ("999-9999", Some("(999) 999-9999")),
        Special::Ssn => ("999-99-9999", None),
    };
    let masks: Vec<&str> = std::iter::once(short).chain(long).collect();
    if masks.iter().any(|m| mask_fits(m, value, commit)) {
        return true;
    }
    let plain = |s: &str| -> String {
        s.chars()
            .filter(|c| !"-()".contains(*c) && !c.is_whitespace())
            .collect()
    };
    let stripped = plain(value);
    // As pdf.js: nothing left reads the value as typed.
    let v = if stripped.is_empty() {
        value
    } else {
        &stripped
    };
    if masks.iter().any(|m| mask_fits(&plain(m), v, commit)) {
        return true;
    }
    let digits = stripped.chars().filter(char::is_ascii_digit).count();
    let last = match long {
        Some(long) if digits > 7 => long,
        _ => short,
    };
    mask_keystroke(last, value, commit)
}

// What a field takes, said after its name.

fn number_said(comma: bool) -> String {
    match comma {
        true => "takes a number, such as 1234,56".into(),
        false => "takes a number, such as 1234.56".into(),
    }
}

fn date_said(format: &str) -> String {
    let parts = parts(format);
    let has = |c: &[char]| {
        (parts.iter())
            .any(|p| matches!(p, Part::Tok(t) if c.contains(&t.chars().next().unwrap_or(' '))))
    };
    let what = match (has(&['y', 'm', 'd']), has(&['H', 'h', 'M', 's', 't'])) {
        (true, true) => "a date and time",
        (false, true) => "a time",
        _ => "a date",
    };
    let example = print_date(format, &today());
    format!("takes {what} written as {format}, such as {example}")
}

/// Today at 14:30, for examples.
fn today() -> When {
    let now = chrono::Local::now().naive_local();
    When {
        year: now.year(),
        month: now.month0(),
        day: now.day(),
        hours: 14,
        minutes: 30,
        seconds: 0,
    }
}

fn special_said(s: Special) -> String {
    match s {
        Special::Zip => "takes a ZIP code of 5 digits, such as 12345",
        Special::ZipPlus4 => "takes a ZIP+4 code, such as 12345-6789",
        Special::Phone => "takes a phone number, such as (555) 123-4567 or 123-4567",
        Special::Ssn => "takes a social security number, such as 123-45-6789",
    }
    .into()
}

fn mask_said(mask: &str) -> String {
    format!(
        "takes text in the pattern {mask}, where 9 is a digit, A a letter, O a letter or digit \
         and X any character"
    )
}

fn range_said(min: Option<f64>, max: Option<f64>) -> String {
    match (min, max) {
        (Some(a), Some(b)) => format!("takes a number from {} to {}", js_number(a), js_number(b)),
        (Some(a), None) => format!("takes a number of at least {}", js_number(a)),
        (None, Some(b)) => format!("takes a number of at most {}", js_number(b)),
        (None, None) => "takes any number".into(),
    }
}

/// `after` with what typing changed from `before` in capitals: the characters between what
/// both begin and end with.
fn upper_change(before: &str, after: &str) -> String {
    let (b, a): (Vec<char>, Vec<char>) = (before.chars().collect(), after.chars().collect());
    let head = b.iter().zip(&a).take_while(|(x, y)| x == y).count();
    let room = b.len().min(a.len()) - head;
    let tail = (b.iter().rev().zip(a.iter().rev()))
        .take(room)
        .take_while(|(x, y)| x == y)
        .count();
    let mut out: String = a[..head].iter().collect();
    for c in &a[head..a.len() - tail] {
        out.extend(c.to_uppercase());
    }
    out.extend(&a[a.len() - tail..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stmt(js: &str) -> Option<Stmt> {
        statement(js).ok().flatten()
    }

    fn format(js: &str) -> Option<Format> {
        read_format(&stmt(js)?)
    }

    fn keystroke(js: &str) -> Option<Keystroke> {
        read_keystroke(&stmt(js)?)
    }

    fn scripts(f: &str, k: &str, v: &str) -> FieldScripts {
        FieldScripts {
            format: (!f.is_empty()).then(|| format(f).expect(f)),
            keystroke: (!k.is_empty()).then(|| keystroke(k).expect(k)),
            validate: (!v.is_empty()).then(|| read_validate(&stmt(v).expect(v)).expect(v)),
            calculate: None,
            unread: Vec::new(),
        }
    }

    fn shown(f: &str, value: &str) -> String {
        format(f).expect(f).shown(value).text
    }

    #[test]
    fn standard_calls_are_read_as_the_survey_found_them() {
        let number = |dec, sep, neg, currency: &str, before| {
            Some(Format::Number(NumberFormat {
                decimals: dec,
                sep,
                neg,
                currency: currency.into(),
                before,
            }))
        };
        assert_eq!(
            format("AFNumber_Format(2, 0, 0, 0, \"\", true);"),
            number(2, 0, 0, "", true)
        );
        // A JavaScript escape for the dollar sign, as BC's forms write it.
        assert_eq!(
            format("AFNumber_Format(2, 0, 0, 0, \"\\u0024 \", true);"),
            number(2, 0, 0, "$ ", true)
        );
        assert_eq!(
            format("AFNumber_Format(2,0,2,0,'\\x24',false)"),
            number(2, 0, 2, "$", false)
        );
        assert_eq!(
            format("  // total\r\n AFNumber_Format(0, 1, 0, 0, \"\", true) ;; "),
            number(0, 1, 0, "", true)
        );
        assert_eq!(
            format("AFDate_FormatEx(\"yyyy/mm/dd\");"),
            Some(Format::Date("yyyy/mm/dd".into()))
        );
        assert_eq!(
            format("AFDate_Format(11)"),
            Some(Format::Date("mmmm d, yyyy".into()))
        );
        assert_eq!(
            format("AFTime_Format(1)"),
            Some(Format::Date("h:MM tt".into()))
        );
        assert_eq!(
            format("AFSpecial_Format(2);"),
            Some(Format::Special(Special::Phone))
        );
        assert_eq!(
            format("AFPercent_Format(2, 1, false)"),
            Some(Format::Percent {
                decimals: 2,
                sep: 1,
                before: false
            })
        );
        assert_eq!(
            format("event.value=event.value.toUpperCase()"),
            Some(Format::Upper)
        );
        assert_eq!(
            keystroke("event.change=event.change.toUpperCase();"),
            Some(Keystroke::Upper { whole: false })
        );
        assert_eq!(
            keystroke("event.value = event.value.toUpperCase();"),
            Some(Keystroke::Upper { whole: true })
        );
        assert_eq!(
            keystroke("AFNumber_Keystroke(2, 2, 0, 0, \"\", true);"),
            Some(Keystroke::Number { comma: true })
        );
        assert_eq!(
            keystroke("AFDate_KeystrokeEx(\"mmddyyyy\");"),
            Some(Keystroke::Date("mmddyyyy".into()))
        );
        assert_eq!(
            keystroke("AFSpecial_KeystrokeEx(\"999-AAA\")"),
            Some(Keystroke::Mask("999-AAA".into()))
        );
        assert_eq!(
            read_validate(&stmt("AFRange_Validate(true, 1, true, 31);").unwrap()),
            Some(Validate::Range {
                min: Some(1.0),
                max: Some(31.0)
            })
        );
        assert_eq!(
            read_validate(&stmt("AFRange_Validate(false, 0, true, -2.5)").unwrap()),
            Some(Validate::Range {
                min: None,
                max: Some(-2.5)
            })
        );
    }

    #[test]
    fn other_scripts_are_not_read() {
        for js in [
            "Limitnum();",
            "AFNumber_Format(x, 0, 0, 0, \"\", true);",
            "AFNumber_Format(2, 0, 0, 0, \"\");",
            "AFNumber_Format(2, 0, 7, 0, \"\", true);",
            "AFNumber_Format(2.5, 0, 0, 0, \"\", true);",
            "AFNumber_Format(2, 0, 0, 0, \"\", true); app.alert(1);",
            "AFNumber_Format(2, 0, 0, 0, \"\", true,);",
            "AFNumber_Format(2, 0, 0, 0, \"unended, true);",
            "AFNumber_Format(010, 0, 0, 0, \"\", true);",
            "AFDate_FormatEx(\"yyyy\" + \"/mm\");",
            "AFSpecial_Format(4);",
            "AFDate_Format(14);",
            "event.value = event.change.toUpperCase();",
            "event.change = event.change.toLowerCase();",
            "if (event.value) AFNumber_Format(2, 0, 0, 0, \"\", true);",
            "/* never ends",
        ] {
            assert_eq!(format(js), None, "{js}");
            assert_eq!(keystroke(js), None, "{js}");
        }
        // Nothing to run: no script at all.
        for js in ["", "  \r\n", ";", "// nothing\n/* here */ ;"] {
            assert_eq!(statement(js), Ok(None), "{js:?}");
        }
    }

    #[test]
    fn string_escapes_are_read_as_javascript_reads_them() {
        let s = |js: &str| match tokens(js).as_deref() {
            Some([Token::Str(s)]) => Some(s.clone()),
            _ => None,
        };
        assert_eq!(s("\"\\u20ac\\u0024\"").as_deref(), Some("€$"));
        assert_eq!(s(r#""\u{1F600}""#).as_deref(), Some("😀"));
        assert_eq!(s(r#""😀""#).as_deref(), Some("😀"));
        assert_eq!(s(r#""\uD83D""#).as_deref(), Some("\u{fffd}"));
        assert_eq!(
            s(r#"'it\'s \"x\" \\ \t'"#).as_deref(),
            Some("it's \"x\" \\ \t")
        );
        assert_eq!(s("\"a\\\r\nb\""), Some("ab".into()));
        assert_eq!(s(r#""\0""#).as_deref(), Some("\0"));
        assert_eq!(s(r#""\01""#), None);
        assert_eq!(s(r#""\u12""#), None);
        assert_eq!(s("\"line\nbreak\""), None);
    }

    /// pdf.js's tests' expected strings (`scripting_spec.js`, AFNumber_Format, AFPercent_Format
    /// and util.printf), and JavaScript's rounding of ties up.
    #[test]
    fn numbers_are_shown_as_acrobat_shows_them() {
        assert_eq!(
            shown("AFNumber_Format(2, 0, 0, 0, \"€\", false)", "0"),
            "0.00€"
        );
        assert_eq!(
            shown("AFNumber_Format(2, 0, 0, 0, \"€\", false)", "123456.789"),
            "123,456.79€"
        );
        assert_eq!(
            shown("AFNumber_Format(1, 3, 0, 0, \"$\", true)", "223456.789"),
            "$223456,8"
        );
        let red = format("AFNumber_Format(2, 0, 1, 0, \"€\", false)").unwrap();
        assert_eq!(
            red.shown("-323456.789"),
            Formatted {
                text: "323,456.79€".into(),
                red: true
            }
        );
        assert!(!red.shown("5").red);
        assert_eq!(
            shown("AFNumber_Format(2, 0, 2, 0, \"€\", false)", "-423456.789"),
            "(423,456.79€)"
        );
        let both = format("AFNumber_Format(2, 0, 3, 0, \"€\", false)").unwrap();
        assert_eq!(
            both.shown("-52345.678"),
            Formatted {
                text: "(52,345.68€)".into(),
                red: true
            }
        );
        assert_eq!(shown("AFPercent_Format(2, 1, false)", "0.456789"), "45.68%");
        assert_eq!(shown("AFPercent_Format(2, 1, true)", "0.456789"), "%45.68");
        // util.printf's: rounding, signs below 1, and each separator style.
        assert_eq!(number_text(1234567.89123, 3, 0), "1,234,567.891");
        assert_eq!(number_text(-12.34567, 2, 0), "-12.35");
        assert_eq!(number_text(4.95, 0, 0), "5");
        assert_eq!(number_text(4.49, 0, 0), "4");
        assert_eq!(number_text(-4.95, 0, 0), "-5");
        assert_eq!(number_text(-4.49, 0, 0), "-4");
        assert_eq!(number_text(-0.5, 2, 0), "-0.50");
        assert_eq!(number_text(-0.996, 2, 0), "-1.00");
        assert_eq!(number_text(999.996, 2, 0), "1,000.00");
        assert_eq!(number_text(1234567.5, 2, 2), "1.234.567,50");
        assert_eq!(number_text(1234567.5, 2, 4), "1'234'567.50");
        // Ties go up, as toFixed takes the larger: 0.125 is exactly a tie; 1.005 is below one.
        assert_eq!(number_text(0.125, 2, 0), "0.13");
        assert_eq!(number_text(2.5, 0, 0), "3");
        assert_eq!(number_text(-2.5, 0, 0), "-3");
        assert_eq!(number_text(1.005, 2, 0), "1.00");
        assert_eq!(number_text(0.045, 2, 0), "0.04");
        // The survey's shapes.
        let dollars = "AFNumber_Format(2, 0, 0, 0, \"\\u0024 \", true);";
        assert_eq!(shown(dollars, "1234.5"), "$ 1,234.50");
        assert_eq!(shown(dollars, "-7"), "-$ 7.00");
        assert_eq!(
            shown("AFNumber_Format(0, 1, 0, 0, \"\", true)", "1234.5"),
            "1235"
        );
        // Empty stays empty; what isn't a number is shown as it is.
        assert_eq!(shown(dollars, ""), "");
        assert_eq!(shown(dollars, "n/a"), "n/a");
        assert_eq!(shown(dollars, "1,234.56"), "1,234.56");
        assert_eq!(shown(dollars, " 12,5 "), "$ 12.50");
    }

    #[test]
    fn numbers_are_read_and_written_as_javascript_does() {
        assert_eq!(plain_number("12"), Some(12.0));
        assert_eq!(plain_number(" -0.5 "), Some(-0.5));
        assert_eq!(plain_number(".5"), Some(0.5));
        assert_eq!(plain_number("5."), Some(5.0));
        assert_eq!(plain_number("1e3"), Some(1000.0));
        assert_eq!(plain_number("12,5"), Some(12.5));
        for no in [
            "", "-", ".", "1e", "12abc", "1.2.3", "Infinity", "NaN", "1e999", "0x10",
        ] {
            assert_eq!(plain_number(no), None, "{no}");
        }
        assert_eq!(js_number(1234.5), "1234.5");
        assert_eq!(js_number(-0.0), "0");
        assert_eq!(js_number(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(js_number(1e21), "1e+21");
        assert_eq!(js_number(1.5e-7), "1.5e-7");
        assert_eq!(js_number(123456789012345680000.0), "123456789012345680000");
        assert_eq!(js_number(1e-6), "0.000001");
        assert_eq!(js_number(-4.3383261561393734e-7), "-4.3383261561393734e-7");
        // Of two shortest as close, the even one, as node writes them (Rust takes the other).
        assert_eq!(js_number(0.028154373168945313), "0.028154373168945312");
        assert_eq!(js_number(1416206359863.2813), "1416206359863.2812");
    }

    #[test]
    fn number_fields_take_digits_one_mark_and_a_sign() {
        let dot = scripts("", "AFNumber_Keystroke(2, 0, 0, 0, \"\", true);", "");
        for ok in ["", "1", "-", "+1", "12.", ".5", "-1.25", " 12 "] {
            assert_eq!(dot.typing("", ok), Ok(ok.to_string()), "{ok:?}");
        }
        for no in ["a", "1a", "1.2.3", "1,2", "--1", "1-", "1 2"] {
            assert_eq!(
                dot.typing("", no),
                Err("takes a number, such as 1234.56".into()),
                "{no:?}"
            );
        }
        // Kept: a whole number; the value as typed.
        assert_eq!(dot.entered("12."), Ok("12.".into()));
        assert_eq!(
            dot.entered("-"),
            Err("takes a number, such as 1234.56".into())
        );
        assert_eq!(
            dot.entered("."),
            Err("takes a number, such as 1234.56".into())
        );
        assert_eq!(dot.entered(""), Ok("".into()));
        // pdf.js's test: 123s456.789 refused.
        assert!(dot.entered("123s456.789").is_err());
        assert_eq!(dot.entered("123456.789"), Ok("123456.789".into()));
        // A decimal comma: typed with a comma, kept with a point, and a point taken too.
        let comma = scripts("", "AFNumber_Keystroke(2, 2, 0, 0, \"\", true);", "");
        assert!(comma.typing("", "1,5").is_ok());
        assert!(comma.typing("", "1.5").is_err());
        assert_eq!(comma.entered("1234,5"), Ok("1234.5".into()));
        assert_eq!(comma.entered("1234,"), Ok("1234".into()));
        assert_eq!(comma.entered(",5"), Ok("0.5".into()));
        assert_eq!(comma.entered("1234.5"), Ok("1234.5".into()));
        assert_eq!(comma.entered("+0012,500"), Ok("12.5".into()));
        assert_eq!(
            comma.entered("1.234,5"),
            Err("takes a number, such as 1234,56".into())
        );
        // Where JavaScript would write an exponent, or can't hold the number, the digits typed
        // (the fuzzer found an exponent the field then refused).
        let big = "888888888888888888888888888888";
        assert_eq!(comma.entered(big), Ok(big.into()));
        assert_eq!(comma.entered(&format!("+00{big},000")), Ok(big.into()));
        assert_eq!(comma.entered("-,0000001"), Ok("-0.0000001".into()));
        let huge = "9".repeat(400);
        assert_eq!(comma.entered(&huge), Ok(huge.clone()));
    }

    #[test]
    fn ranges_are_checked_on_numbers_kept() {
        let day = scripts(
            "",
            "AFNumber_Keystroke(0, 0, 0, 0, \"\", true);",
            "AFRange_Validate(true, 1, true, 31);",
        );
        assert_eq!(day.entered("31"), Ok("31".into()));
        assert_eq!(day.entered("32"), Err("takes a number from 1 to 31".into()));
        assert_eq!(day.entered("0"), Err("takes a number from 1 to 31".into()));
        assert_eq!(day.entered(""), Ok("".into()));
        // What isn't a number is refused naming the range, typed or kept.
        assert_eq!(
            day.typing("4", "4a"),
            Err("takes a number from 1 to 31".into())
        );
        assert_eq!(day.entered("4a"), Err("takes a number from 1 to 31".into()));
        // pdf.js's test: 12 refused in [123, 456]; 321 kept.
        let r = scripts("", "", "AFRange_Validate(true, 123, true, 456);");
        assert!(r.entered("12").is_err());
        assert_eq!(r.entered("321"), Ok("321".into()));
        // Text that isn't a number isn't checked.
        assert_eq!(r.entered("n/a"), Ok("n/a".into()));
        let min = scripts("", "", "AFRange_Validate(true, 2000, false, 0);");
        assert_eq!(
            min.entered("1999"),
            Err("takes a number of at least 2000".into())
        );
        let max = scripts("", "", "AFRange_Validate(false, 0, true, 2.5);");
        assert_eq!(
            max.entered("3"),
            Err("takes a number of at most 2.5".into())
        );
    }

    #[test]
    fn dates_are_shown_in_their_format() {
        let at = |y: i32, m: u32, d: u32| When {
            year: y,
            month: m - 1,
            day: d,
            hours: 0,
            minutes: 0,
            seconds: 0,
        };
        // util.printd's tests: 15 April 2007, 03:14:15.
        let april = When {
            hours: 3,
            minutes: 14,
            seconds: 15,
            ..at(2007, 4, 15)
        };
        assert_eq!(print_date("mmmm mmm mm m", &april), "April Apr 04 4");
        assert_eq!(print_date("dddd ddd dd d", &april), "Sunday Sun 15 15");
        assert_eq!(
            print_date("m/d/yy h:MM:ss tt", &april),
            "4/15/07 3:14:15 am"
        );
        assert_eq!(
            print_date("yyyy.mm.dd HH:MM:ss", &april),
            "2007.04.15 03:14:15"
        );
        assert_eq!(print_date("\\m mm \\d dd \\\\ é", &april), "m 04 d 15 \\ é");
        // AFDate_Format(0) and (12) on that date.
        assert_eq!(print_date(DATE_FORMATS[0], &april), "4/15");
        assert_eq!(print_date(DATE_FORMATS[12], &april), "4/15/07 3:14 am");
        // pdf.js's AFDate_FormatEx("mm.dd.yyyy") tests.
        let f = "AFDate_FormatEx(\"mm.dd.yyyy\")";
        assert_eq!(shown(f, "12.06.2023"), "12.06.2023");
        assert_eq!(shown(f, "12.06.202"), "12.06.0202");
        assert_eq!(shown(f, "02.06.2023"), "02.06.2023");
        assert_eq!(shown(f, "2.6.2023"), "02.06.2023");
        // The survey's formats, from what people type.
        let ymd = "AFDate_FormatEx(\"yyyy/mm/dd\");";
        assert_eq!(shown(ymd, "2026/12/09"), "2026/12/09");
        assert_eq!(shown(ymd, "2026-12-9"), "2026/12/09");
        assert_eq!(shown(ymd, "20261209"), "2026/12/09");
        assert_eq!(shown(ymd, "Dec 9 2026"), "2026/12/09");
        assert_eq!(
            shown("AFDate_FormatEx(\"mmddyyyy\");", "12/9/2026"),
            "12092026"
        );
        assert_eq!(
            shown("AFDate_FormatEx(\"mmddyyyy\");", "12092026"),
            "12092026"
        );
        assert_eq!(
            shown("AFDate_FormatEx(\"dd-mmm-yyyy\");", "9/12/2026"),
            "09-Dec-2026"
        );
        assert_eq!(
            shown("AFDate_FormatEx(\"dd-mmm-yyyy\");", "09-dec-2026"),
            "09-Dec-2026"
        );
        assert_eq!(
            shown("AFDate_FormatEx(\"yyyy-mmm-dd\");", "2026 12 9"),
            "2026-Dec-09"
        );
        assert_eq!(
            shown("AFDate_FormatEx(\"mmmm d, yyyy\");", "december 9, 2026"),
            "December 9, 2026"
        );
        assert_eq!(
            shown("AFDate_FormatEx(\"mm/dd/yyyy\");", "2026-12-09"),
            "12/09/2026"
        );
        // A date that doesn't exist, or text, is shown as it is.
        assert_eq!(shown(ymd, "2026/02/31"), "2026/02/31");
        assert_eq!(shown(ymd, "soon"), "soon");
        // Two-digit years: below 50 this century (util.scand's tests).
        let year = |f: &str, t: &str| parse_date(f, t, 2026).map(|w| w.year);
        assert_eq!(year("mm/dd/yy", "01/02/00"), Some(2000));
        assert_eq!(year("mm/dd/yy", "01/02/49"), Some(2049));
        assert_eq!(year("mm/dd/yy", "01/02/50"), Some(1950));
        assert_eq!(year("mm/dd/yy", "1/2/99"), Some(1999));
        assert_eq!(year("mm/dd/yy", "01-02-50"), Some(1950));
        assert_eq!(year("mm/dd/yyyy", "1/2/2050"), Some(2050));
        // Read from its numbers, at noon as pdf.js has it (util.scand's test).
        let noon = |y, m, d| {
            Some(When {
                hours: 12,
                ..at(y, m, d)
            })
        };
        assert_eq!(
            parse_date("mmddyyyy", "07a15b2007", 2026),
            noon(2007, 7, 15)
        );
        // A missing year is this one; only the year may be missing.
        assert_eq!(parse_date("mm/dd/yyyy", "3/4", 2026), noon(2026, 3, 4));
        assert_eq!(parse_date("mm/dd/yyyy", "3", 2026), None);
        assert_eq!(parse_date("mm/yyyy", "Dec 2026", 2026), noon(2026, 12, 1));
        let hours = |t: &str| parse_date("h:MM tt", t, 2026).map(|w| w.hours);
        assert_eq!(hours("3:30 pm"), Some(15));
        assert_eq!(hours("9:15 PM"), Some(21));
        assert_eq!(hours("12:00 am"), Some(0));
        assert_eq!(hours("3:30"), Some(3));
    }

    /// A format whose tokens each read one digit or two, against digits that fit it in
    /// millions of ways and a last character that doesn't: each end is tried once, not once
    /// for every reading that leads to it.
    #[test]
    fn a_date_with_many_readings_is_matched_in_steps_of_its_size() {
        let steps = |tokens: usize, digits: usize| {
            let parts = parts(&format!("{}x", "dH".repeat(tokens / 2)));
            let text: Vec<char> = format!("{}y", "1".repeat(digits)).chars().collect();
            let mut dead = Dead::new(parts.len(), text.len());
            let read = match_parts(&parts, &text, Read::default(), &mut dead);
            assert!(read.is_none());
            dead.tried
        };
        // 24 tokens read 36 digits in 2,704,156 ways: 24,509,874 steps before.
        let tried = steps(24, 36);
        assert!(tried <= 25 * 38, "{tried}");
        // As long as a script can make a format (4,096 bytes).
        let tried = steps(4_094, 6_000);
        assert!(tried <= 4_095 * 6_002, "{tried}");
        // What is read is what was read before: the longer reading of each token first.
        assert_eq!(
            parse_date("dH", "123", 2026).map(|w| (w.day, w.hours)),
            Some((12, 3))
        );
        assert_eq!(parse_date("dHx", "123y", 2026), None);
        let long = "dH".repeat(2_047);
        let read = parse_date(&long, &"1".repeat(6_000), 2026);
        assert_eq!(read.map(|w| (w.day, w.hours)), Some((1, 1)));
        assert_eq!(parse_date(&long, &"1".repeat(9_000), 2026), None);
    }

    #[test]
    fn dates_are_checked_when_kept() {
        let ymd = scripts(
            "AFDate_FormatEx(\"yyyy/mm/dd\")",
            "AFDate_KeystrokeEx(\"yyyy/mm/dd\")",
            "",
        );
        // Anything while typing.
        assert_eq!(ymd.typing("", "20x"), Ok("20x".into()));
        assert_eq!(ymd.entered("2026-12-9"), Ok("2026-12-9".into()));
        assert_eq!(ymd.entered(""), Ok("".into()));
        for no in ["2026/02/31", "2026/13/01", "tomorrow", "2026"] {
            let why = ymd.entered(no).unwrap_err();
            assert!(
                why.starts_with("takes a date written as yyyy/mm/dd, such as "),
                "{why}"
            );
        }
        let time = scripts("", "AFTime_Keystroke(0)", "");
        assert!(time
            .entered("25:00")
            .unwrap_err()
            .starts_with("takes a time written as HH:MM"));
        assert_eq!(time.entered("14:30"), Ok("14:30".into()));
    }

    #[test]
    fn special_formats_follow_their_patterns() {
        assert_eq!(
            printx("9 (999) 999-9999", "aaa14159697489zzz"),
            "1 (415) 969-7489"
        );
        assert_eq!(printx(">AAA<A", "abCD"), "ABCd");
        assert_eq!(printx("\\9 999", "12"), "9 12");
        assert_eq!(
            shown("AFSpecial_Format(2);", "5551234567"),
            "(555) 123-4567"
        );
        assert_eq!(shown("AFSpecial_Format(2);", "123 4567"), "123-4567");
        assert_eq!(shown("AFSpecial_Format(0);", "12345"), "12345");
        assert_eq!(shown("AFSpecial_Format(1);", "123456789"), "12345-6789");
        assert_eq!(shown("AFSpecial_Format(3);", "123456789"), "123-45-6789");
        // pdf.js's keystroke tests: a ZIP code takes digits, then no more than 5.
        let zip = scripts("", "AFSpecial_Keystroke(0)", "");
        let mut typed = String::new();
        for c in "12345".chars() {
            let next = format!("{typed}{c}");
            typed = zip.typing(&typed, &next).unwrap();
        }
        assert!(zip.typing(&typed, "12345A").is_err());
        assert!(zip.typing(&typed, "123456").is_err());
        assert!(zip.typing("", "A").is_err());
        assert_eq!(zip.entered("1234"), Err(special_said(Special::Zip)));
        // A phone number: long or short, with or without its brackets and dashes.
        let phone = scripts("", "AFSpecial_Keystroke(2)", "");
        for each in [
            "(123) 456-7890",
            "1234567890",
            "123-456-7890",
            "123-4567",
            "1234567",
        ] {
            let mut typed = String::new();
            for c in each.chars() {
                let next = format!("{typed}{c}");
                typed = phone
                    .typing(&typed, &next)
                    .unwrap_or_else(|e| panic!("{next}: {e}"));
            }
            assert!(
                phone.typing(&typed, &format!("{typed}A")).is_err(),
                "{each}"
            );
            assert_eq!(phone.entered(each), Ok(each.to_string()), "{each}");
        }
        assert!(phone.entered("12345").is_err());
        // pdf.js's AFSpecial_KeystrokeEx("9AXO") test.
        let mask = scripts("", "AFSpecial_KeystrokeEx(\"9AXO\")", "");
        assert!(mask.typing("", "3").is_ok());
        assert!(mask.typing("3", "3F").is_ok());
        assert!(mask.typing("3F", "3F?").is_ok());
        assert!(mask.typing("3F?", "3F?@").is_err());
        assert_eq!(mask.entered("3F?0"), Ok("3F?0".into()));
        assert!(mask.entered("3F?").is_err());
    }

    #[test]
    fn capitals_are_typed_or_kept() {
        let change = scripts("", "event.change=event.change.toUpperCase();", "");
        assert_eq!(change.typing("ab", "abc"), Ok("abC".into()));
        assert_eq!(change.typing("Ab", "Axyb"), Ok("AXYb".into()));
        assert_eq!(change.typing("abc", "ac"), Ok("ac".into()));
        assert_eq!(change.typing("", "straße"), Ok("STRASSE".into()));
        assert_eq!(change.entered("v8z 1a1"), Ok("V8Z 1A1".into()));
        let whole = scripts("", "event.value=event.value.toUpperCase();", "");
        assert_eq!(whole.typing("ab", "abc"), Ok("abc".into()));
        assert_eq!(whole.entered("abc"), Ok("ABC".into()));
        assert_eq!(shown("event.value=event.value.toUpperCase()", "abc"), "ABC");
    }

    /// What a field keeps is taken again as it is: the app checks typing before it is kept,
    /// and core checks it again as it fills the field.
    #[test]
    fn a_value_kept_is_taken_again() {
        let all = [
            scripts(
                "AFNumber_Format(2, 2, 0, 0, \"\", true)",
                "AFNumber_Keystroke(2, 2, 0, 0, \"\", true)",
                "",
            ),
            scripts(
                "AFDate_FormatEx(\"yyyy/mm/dd\")",
                "AFDate_KeystrokeEx(\"yyyy/mm/dd\")",
                "",
            ),
            scripts("AFSpecial_Format(2)", "AFSpecial_Keystroke(2)", ""),
            scripts("", "event.change=event.change.toUpperCase();", ""),
            scripts(
                "",
                "AFNumber_Keystroke(0, 0, 0, 0, \"\", true)",
                "AFRange_Validate(true, 1, true, 31)",
            ),
        ];
        for s in &all {
            for typed in [
                "1234,5",
                "2026-12-9",
                "(555) 123-4567",
                "abc",
                "17",
                "",
                "x",
                "888888888888888888888888888888",
                "-,0000001",
            ] {
                if let Ok(kept) = s.entered(typed) {
                    assert_eq!(s.entered(&kept), Ok(kept.clone()), "{s:?} {typed}");
                }
            }
        }
    }

    /// What the inspector says a field shows and takes.
    #[test]
    fn what_a_field_shows_and_takes_is_said() {
        let amount = scripts(
            "AFNumber_Format(2, 0, 3, 0, \"$ \", true);",
            "AFNumber_Keystroke(2, 0, 3, 0, \"$ \", true);",
            "",
        );
        assert_eq!(
            amount.shows().as_deref(),
            Some("$ 1,234.50; below zero in red, in brackets")
        );
        assert_eq!(amount.takes().as_deref(), Some("A number, such as 1234.56"));
        let day = scripts(
            "AFNumber_Format(0, 1, 0, 0, \"\", true);",
            "AFNumber_Keystroke(0, 1, 0, 0, \"\", true);",
            "AFRange_Validate(true, 1, true, 31);",
        );
        assert_eq!(day.shows().as_deref(), Some("1235"));
        assert_eq!(day.takes().as_deref(), Some("A number from 1 to 31"));
        let phone = scripts("AFSpecial_Format(2);", "AFSpecial_Keystroke(2);", "");
        assert_eq!(phone.shows().as_deref(), Some("(555) 123-4567"));
        let share = scripts("AFPercent_Format(1, 0);", "", "");
        assert_eq!(share.shows().as_deref(), Some("12.5%"));
        assert_eq!(share.takes(), None);
        let when = scripts(
            "AFDate_FormatEx(\"yyyy\");",
            "AFDate_KeystrokeEx(\"yyyy\");",
            "",
        );
        let year = chrono::Local::now().year().to_string();
        assert_eq!(when.shows(), Some(year.clone()));
        let takes = format!("A date written as yyyy, such as {year}");
        assert_eq!(when.takes(), Some(takes));
        let code = scripts("", "event.change = event.change.toUpperCase();", "");
        assert_eq!(code.takes().as_deref(), Some("Text, in capitals"));
        assert_eq!(
            (code.shows(), FieldScripts::default().takes()),
            (None, None)
        );
    }
}

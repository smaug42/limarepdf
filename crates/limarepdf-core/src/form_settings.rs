//! Making a text field's format, calculation and check (#232's stage 3), as Acrobat's Format,
//! Calculate and Validate tabs make them. Each is written as the standard script Acrobat writes
//! for it (`AFNumber_Format(2, 0, 0, 0, "$ ", true);`, `AFSimple_Calculate("SUM", new Array
//! ("Line1", "Line2"));`, a formula in its simplified field notation), and read back by
//! `form_scripts.rs` and `form_calc.rs`: what is written must read back as the setting it was
//! made from, or it isn't written. A script of the field's own, which LimarePDF doesn't make,
//! is kept as it is until another setting takes its place.
//!
//! A field given a calculation is listed in the form's calculation order (`/CO`), which is
//! written in the order LimarePDF works the fields out ([`Pdf::check_calculation`]): each after
//! the fields it reads, so that Acrobat, which follows the list, comes to the same values. One
//! whose calculation is taken away leaves it.

use crate::form_calc::CalcKind;
use crate::form_make::text;
use crate::form_scripts::{
    js_number, js_space, FieldScripts, Format, Special, Trigger, Validate, MAX_DECIMALS,
};
use crate::forms::Node;
use crate::Pdf;
use anyhow::{anyhow, bail, Result};
use lopdf::{dictionary, Dictionary, Object, ObjectId};
use std::collections::HashSet;

/// A text field's format, calculation and check, as LimarePDF makes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextScripts {
    /// How its value is shown, and what may be typed in it (`/AA /F` and `/K`).
    pub format: Setting<Format>,
    /// How its value is worked out from other fields' (`/AA /C`), the field listed in the
    /// form's calculation order.
    pub calculate: Setting<CalcSetting>,
    /// What a value kept must be (`/AA /V`).
    pub check: Setting<Validate>,
}

/// One of a text field's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Setting<T> {
    #[default]
    None,
    /// One of Acrobat's standard settings.
    Standard(T),
    /// A script of the field's own, which LimarePDF doesn't make: kept as it is. A format in
    /// capitals, read and done, is one.
    Own,
}

/// A calculation, as Acrobat's Calculate tab makes one.
#[derive(Clone, Debug, PartialEq)]
pub enum CalcSetting {
    /// The sum, product, average, smallest or largest (never [`CalcKind::Formula`]) of the
    /// fields named, by full name: a parent's name takes the fields under it.
    Of(CalcKind, Vec<String>),
    /// A formula in Acrobat's simplified field notation, such as `Line1 + Line2 - Line3`:
    /// fields by name, numbers, `+ - * /` and brackets. A character of a name other than a
    /// letter, a digit, `_` or `$` is written after a backslash: `Line\ 1`, `Text1\.0`.
    Formula(String),
}

/// The date formats offered for a field, Acrobat's among them; a format of one's own can be
/// typed too.
pub const DATE_CHOICES: [&str; 24] = [
    "m/d",
    "m/d/yy",
    "m/d/yyyy",
    "mm/dd/yy",
    "mm/dd/yyyy",
    "mm/yy",
    "mm/yyyy",
    "mmddyyyy",
    "d-mmm",
    "d-mmm-yy",
    "d-mmm-yyyy",
    "dd-mmm-yy",
    "dd-mmm-yyyy",
    "yy-mm-dd",
    "yyyy-mm-dd",
    "yyyy-mmm-dd",
    "yyyy/mm/dd",
    "dd/mm/yy",
    "dd/mm/yyyy",
    "dd.mm.yyyy",
    "mmm d, yyyy",
    "mmmm d, yyyy",
    "m/d/yy h:MM tt",
    "yyyy-mm-dd HH:MM",
];

/// The time formats Acrobat's Format tab offers.
pub const TIME_CHOICES: [&str; 4] = ["HH:MM", "h:MM tt", "HH:MM:ss", "h:MM:ss tt"];

/// Whether the date format `format` shows only a time: hours, minutes, seconds or am and pm,
/// without a day, month or year. Such a format is written as Acrobat's time format.
pub fn is_time(format: &str) -> bool {
    let has = |set: &str| format.chars().any(|c| set.contains(c));
    !has("dmy") && has("HhMst")
}

impl TextScripts {
    /// The settings a text field's scripts `s`, as LimarePDF reads them, stand for. A format
    /// is the format script's; a keystroke script alone is the field's own.
    pub(crate) fn of(s: &FieldScripts) -> TextScripts {
        let unread = |t: Trigger| s.unread.contains(&t);
        let format = match &s.format {
            Some(Format::Upper) => Setting::Own,
            Some(f) => Setting::Standard(f.clone()),
            None if s.keystroke.is_some()
                || unread(Trigger::Format)
                || unread(Trigger::Keystroke) =>
            {
                Setting::Own
            }
            None => Setting::None,
        };
        let calculate = match &s.calculate {
            Some(c) => match (c.kind(), c.notation()) {
                (CalcKind::Formula, Some(n)) => Setting::Standard(CalcSetting::Formula(n.into())),
                (CalcKind::Formula, None) => Setting::Own,
                (kind, _) => Setting::Standard(CalcSetting::Of(kind, c.reads().to_vec())),
            },
            None if unread(Trigger::Calculate) => Setting::Own,
            None => Setting::None,
        };
        let check = match &s.validate {
            Some(v) => Setting::Standard(v.clone()),
            None if unread(Trigger::Validate) => Setting::Own,
            None => Setting::None,
        };
        TextScripts {
            format,
            calculate,
            check,
        }
    }

    /// As it is kept: a formula without the spaces around it.
    fn kept(&self) -> TextScripts {
        let mut k = self.clone();
        if let Setting::Standard(CalcSetting::Formula(f)) = &mut k.calculate {
            *f = f.trim().to_string();
        }
        k
    }
}

const OWN: &str =
    "a field's own script can't be made here: choose another setting, or keep it as it is";

/// Refuses settings no field can have, before the document is looked at: those of `new` that
/// differ from `was`, the field's.
pub(crate) fn check_scripts(new: &TextScripts, was: &TextScripts) -> Result<()> {
    if new.format != was.format {
        match &new.format {
            Setting::Own => bail!(OWN),
            Setting::Standard(f) => check_format(f)?,
            Setting::None => {}
        }
    }
    if new.calculate != was.calculate {
        match &new.calculate {
            Setting::Own => bail!(OWN),
            Setting::Standard(c) => _ = calculation_script(c)?,
            Setting::None => {}
        }
    }
    if new.check != was.check {
        match &new.check {
            Setting::Own => bail!(OWN),
            Setting::Standard(Validate::Range { min, max }) => {
                if min.is_none() && max.is_none() {
                    bail!("a range needs a smallest value, a largest one, or both");
                }
                if !min.iter().chain(max).all(|x| x.is_finite()) {
                    bail!("a range's ends are numbers");
                }
                if let (Some(min), Some(max)) = (min, max) {
                    if min > max {
                        bail!("a range's smallest value can't be more than its largest");
                    }
                }
            }
            Setting::None => {}
        }
    }
    Ok(())
}

fn check_format(f: &Format) -> Result<()> {
    match f {
        Format::Number(n) => {
            if n.decimals > MAX_DECIMALS {
                bail!("a number is shown with at most {MAX_DECIMALS} decimals");
            }
            if n.sep > 4 || n.neg > 3 {
                bail!(
                    "a number's separators and negative numbers are each one of Acrobat's styles"
                );
            }
        }
        Format::Percent { decimals, sep, .. } => {
            if *decimals > MAX_DECIMALS {
                bail!("a percentage is shown with at most {MAX_DECIMALS} decimals");
            }
            if *sep > 4 {
                bail!("a number's separators are one of Acrobat's styles");
            }
        }
        Format::Date(d) if d.trim().is_empty() => bail!("a date's or time's format can't be empty"),
        Format::Date(_) | Format::Special(_) => {}
        Format::Upper => bail!("LimarePDF doesn't make a format in capitals"),
    }
    Ok(())
}

/// `s` as a JavaScript string, in double quotes: `"` and `\` after a backslash, and every
/// character but printable ASCII as `\uXXXX`, so that the script stays ASCII; a dollar sign
/// too, as Acrobat writes it (every one in the survey's 378 currency formats).
fn js_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ' '..='~' if c != '$' => out.push(c),
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// The format and keystroke scripts Acrobat writes for the format `f`; `None` for one it
/// has no standard script for.
fn format_scripts(f: &Format) -> Option<(String, String)> {
    Some(match f {
        Format::Number(n) => {
            let (dec, sep, neg) = (n.decimals, n.sep, n.neg);
            let args = format!(
                "{dec}, {sep}, {neg}, 0, {}, {}",
                js_string(&n.currency),
                n.before
            );
            (
                format!("AFNumber_Format({args});"),
                format!("AFNumber_Keystroke({args});"),
            )
        }
        Format::Percent {
            decimals,
            sep,
            before,
        } => {
            let format = match before {
                true => format!("AFPercent_Format({decimals}, {sep}, true);"),
                false => format!("AFPercent_Format({decimals}, {sep});"),
            };
            (format, format!("AFPercent_Keystroke({decimals}, {sep});"))
        }
        Format::Date(d) => {
            let (kind, d) = (if is_time(d) { "Time" } else { "Date" }, js_string(d));
            (
                format!("AF{kind}_FormatEx({d});"),
                format!("AF{kind}_KeystrokeEx({d});"),
            )
        }
        Format::Special(s) => {
            let n = match s {
                Special::Zip => 0,
                Special::ZipPlus4 => 1,
                Special::Phone => 2,
                Special::Ssn => 3,
            };
            (
                format!("AFSpecial_Format({n});"),
                format!("AFSpecial_Keystroke({n});"),
            )
        }
        Format::Upper => return None,
    })
}

/// The validate script Acrobat writes for the check `v`.
fn check_script(v: &Validate) -> String {
    let Validate::Range { min, max } = v;
    let end = |x: &Option<f64>| (x.is_some(), js_number(x.unwrap_or(0.0)));
    let ((gt, min), (lt, max)) = (end(min), end(max));
    format!("AFRange_Validate({gt}, {min}, {lt}, {max});")
}

/// The calculate script Acrobat writes for the calculation `c`, or why it can't be one.
fn calculation_script(c: &CalcSetting) -> Result<String> {
    match c {
        CalcSetting::Of(kind, names) => {
            let f = match kind {
                CalcKind::Sum => "SUM",
                CalcKind::Product => "PRD",
                CalcKind::Average => "AVG",
                CalcKind::Smallest => "MIN",
                CalcKind::Largest => "MAX",
                CalcKind::Formula => bail!(
                    "a calculation of fields is their sum, product, average, smallest or largest"
                ),
            };
            if names.is_empty() {
                bail!("choose the fields to work the value out from");
            }
            if names.iter().any(String::is_empty) {
                bail!("a field's name can't be empty");
            }
            let list: Vec<String> = names.iter().map(|n| js_string(n)).collect();
            Ok(format!(
                "AFSimple_Calculate(\"{f}\", new Array ({}));",
                list.join(", ")
            ))
        }
        CalcSetting::Formula(text) => {
            let text = text.trim();
            if text.is_empty() {
                bail!("a formula can't be empty");
            }
            match read_formula(text) {
                Ok(f) => Ok(f.js),
                Err(why) => bail!("LimarePDF can't read the formula \"{text}\": {why}"),
            }
        }
    }
}

// Simplified field notation.

/// A formula in simplified field notation, read: the script Acrobat writes for it, and the
/// fields it names, each once, in its order.
struct Formula {
    js: String,
    names: Vec<String>,
}

/// How deep a formula's signs and brackets may nest.
const MAX_FORMULA_NESTING: usize = 32;

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Name(String),
    /// A number, as written.
    Num(String),
    /// `+ - * / ( )`.
    Op(char),
}

/// The fields the formula `text`, in Acrobat's simplified field notation, names, each once, in
/// its order; or why LimarePDF can't read it, said after "LimarePDF can't read the formula:".
pub fn formula_fields(text: &str) -> Result<Vec<String>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("it is empty".into());
    }
    read_formula(text).map(|f| f.names)
}

/// The formula `text` (trimmed, not empty) read, as Acrobat writes its script: the notation
/// in a comment, then each field's value as a number (`AFMakeNumber(getField("A").value)`),
/// the numbers, signs and brackets as written, without spaces.
fn read_formula(text: &str) -> Result<Formula, String> {
    // Acrobat's comment holding the notation ends at the first `*/`, and its notation at the
    // first EVCALC.
    if text.contains("*/") {
        return Err("it has * right before /: put a space between them".into());
    }
    if text.contains("EVCALC") {
        return Err("it holds EVCALC, which ends Acrobat's note of a formula".into());
    }
    let mut p = Parser {
        pieces: pieces(text)?,
        at: 0,
        js: String::new(),
        names: Vec::new(),
        depth: 0,
    };
    p.sum()?;
    match p.pieces.get(p.at) {
        None => {}
        Some(Piece::Op(')')) => return Err("a bracket closes that wasn't opened".into()),
        Some(_) => {
            return Err("two fields or numbers come together: put + - * or / between them".into())
        }
    }
    Ok(Formula {
        js: format!("/** BVCALC {text} EVCALC **/event.value={}", p.js),
        names: p.names,
    })
}

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The field name `name` as simplified field notation writes it: each character but a letter,
/// a digit, `_` and `$` after a backslash, as is a digit it starts with (`Line\ 1`,
/// `Text1\.0`, `\1st`).
pub fn notation_name(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if !name_char(c) || (i == 0 && c.is_ascii_digit()) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The formula `text`'s fields, numbers, signs and brackets.
fn pieces(text: &str) -> Result<Vec<Piece>, String> {
    let s: Vec<char> = text.chars().collect();
    let at = |i: usize| s.get(i).copied();
    let digit = |i: usize| at(i).is_some_and(|c| c.is_ascii_digit());
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = at(i) {
        if js_space(c) {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && digit(i + 1)) {
            let start = i;
            while digit(i) {
                i += 1;
            }
            if at(i) == Some('.') {
                i += 1;
                let decimals = i;
                while digit(i) {
                    i += 1;
                }
                if i == decimals {
                    return Err("a number ends with a point: write its decimals after it".into());
                }
            }
            let num: String = s[start..i].iter().collect();
            let b = num.as_bytes();
            if b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit() {
                return Err(format!("write {num} without the zero before it"));
            }
            if at(i).is_some_and(|c| name_char(c) || c == '\\' || c == '.') {
                return Err(format!(
                    "put + - * or / between the number {num} and what follows"
                ));
            }
            out.push(Piece::Num(num));
        } else if name_char(c) || c == '\\' {
            let mut name = String::new();
            loop {
                match at(i) {
                    Some('\\') => {
                        let Some(e) = at(i + 1) else {
                            return Err("it ends with \\, which puts the next character in a \
                                        field's name"
                                .into());
                        };
                        name.push(e);
                        i += 2;
                    }
                    Some(c) if name_char(c) => {
                        name.push(c);
                        i += 1;
                    }
                    Some('.') if at(i + 1).is_some_and(|c| name_char(c) || c == '\\') => {
                        return Err("a period in a field's name is written \\. in a formula, \
                                    as in Text1\\.0"
                            .into());
                    }
                    _ => break,
                }
            }
            out.push(Piece::Name(name));
        } else if "+-*/()".contains(c) {
            out.push(Piece::Op(c));
            i += 1;
        } else {
            return Err(format!(
                "\"{c}\" isn't a field, a number or + - * / ( ): in a field's name, write it \
                 after \\"
            ));
        }
    }
    Ok(out)
}

/// Reading a formula's pieces as a sum of products of signed fields, numbers and formulas in
/// brackets, writing its script as it goes.
struct Parser {
    pieces: Vec<Piece>,
    at: usize,
    js: String,
    names: Vec<String>,
    depth: usize,
}

impl Parser {
    fn op_at(&self) -> Option<char> {
        match self.pieces.get(self.at) {
            Some(Piece::Op(c)) => Some(*c),
            _ => None,
        }
    }

    /// Writes the operator `c`, apart from a sign before it that would join it into another
    /// operator (`- -`, not `--`).
    fn op(&mut self, c: char) {
        if matches!(c, '+' | '-') && self.js.ends_with(c) {
            self.js.push(' ');
        }
        self.js.push(c);
        self.at += 1;
    }

    fn sum(&mut self) -> Result<(), String> {
        self.product()?;
        while let Some(c @ ('+' | '-')) = self.op_at() {
            self.op(c);
            self.product()?;
        }
        Ok(())
    }

    fn product(&mut self) -> Result<(), String> {
        self.signed()?;
        while let Some(c @ ('*' | '/')) = self.op_at() {
            self.op(c);
            self.signed()?;
        }
        Ok(())
    }

    fn signed(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_FORMULA_NESTING {
            return Err("its signs and brackets nest too deeply".into());
        }
        match self.op_at() {
            Some(c @ ('+' | '-')) => {
                self.op(c);
                self.signed()?;
            }
            _ => self.value()?,
        }
        self.depth -= 1;
        Ok(())
    }

    fn value(&mut self) -> Result<(), String> {
        let piece = self.pieces.get(self.at).cloned();
        self.at += 1;
        match piece {
            Some(Piece::Num(n)) => self.js.push_str(&n),
            Some(Piece::Name(n)) => {
                self.js
                    .push_str(&format!("AFMakeNumber(getField({}).value)", js_string(&n)));
                if !self.names.contains(&n) {
                    self.names.push(n);
                }
            }
            Some(Piece::Op('(')) => {
                self.js.push('(');
                self.sum()?;
                if self.op_at() != Some(')') {
                    return Err("a bracket isn't closed".into());
                }
                self.js.push(')');
                self.at += 1;
            }
            Some(Piece::Op(c)) => {
                return Err(format!("{c} comes where a field or a number should"))
            }
            None => return Err("it ends where a field or a number should come".into()),
        }
        Ok(())
    }
}

impl Pdf {
    /// Write the settings of `new` that differ from `was` as the scripts of the text field
    /// `node`, named `name`, which the widget `widget` shows, as [`Pdf::set_field_properties`]
    /// does: a format as its format and keystroke scripts, a calculation as its calculate
    /// script with the field in the form's calculation order (listed again in the order the
    /// fields are worked out), a check as its validate script; none taking its scripts away.
    /// Refused when what is written doesn't read back as the settings, and for a calculation
    /// [`Pdf::check_calculation`] refuses.
    pub(crate) fn put_scripts(
        &mut self,
        widget: ObjectId,
        node: &Node,
        name: &str,
        was: &TextScripts,
        new: &TextScripts,
    ) -> Result<()> {
        let new = &new.kept();
        let mut aa: Dictionary = (self.doc.get_dictionary(node.id)?.get(b"AA").ok())
            .and_then(|o| self.dict_of(o))
            .cloned()
            .unwrap_or_default();
        let script = |js: String| dictionary! { "S" => "JavaScript", "JS" => text(&js) };
        if new.format != was.format {
            match &new.format {
                Setting::Standard(f) => {
                    let (format, keystroke) = format_scripts(f)
                        .ok_or_else(|| anyhow!("LimarePDF doesn't make this format"))?;
                    aa.set("F", script(format));
                    aa.set("K", script(keystroke));
                }
                Setting::None => {
                    aa.remove(b"F");
                    aa.remove(b"K");
                }
                Setting::Own => bail!(OWN),
            }
        }
        if new.check != was.check {
            match &new.check {
                Setting::Standard(v) => aa.set("V", script(check_script(v))),
                Setting::None => _ = aa.remove(b"V"),
                Setting::Own => bail!(OWN),
            }
        }
        let calculated = new.calculate != was.calculate;
        if calculated {
            match &new.calculate {
                Setting::Standard(c) => aa.set("C", script(calculation_script(c)?)),
                Setting::None => _ = aa.remove(b"C"),
                Setting::Own => bail!(OWN),
            }
        }
        let d = self.doc.get_dictionary_mut(node.id)?;
        match aa.is_empty() {
            true => _ = d.remove(b"AA"),
            false => d.set("AA", aa),
        }
        if calculated {
            // Out of the calculation order, then in it again, in its place, when it calculates.
            let (at, mut co) = self.calculation_order()?;
            let its = |o: &Object| {
                (o.as_reference().ok()).is_some_and(|r| r == node.id || node.widgets.contains(&r))
            };
            co.retain(|o| !its(o));
            let worked = matches!(new.calculate, Setting::Standard(_));
            if worked {
                co.push(Object::Reference(node.id));
            }
            self.set_calculation_order(at, co)?;
            if worked {
                self.order_calculations(name)?;
            }
        }
        let (field, _) = self.widget_field(widget)?;
        let read = TextScripts::of(&field.scripts);
        if read.format != new.format || read.check != new.check {
            bail!("LimarePDF can't read back the format or check it would write, so it isn't made");
        }
        if read.calculate != new.calculate {
            bail!(
                "LimarePDF can't work out a calculation this long: name fewer fields, or shorter \
                 ones"
            );
        }
        Ok(())
    }

    /// Write the form's calculation order (`/CO`) in the order LimarePDF works its fields out,
    /// as [`Pdf::check_calculation`] gives it once the field `name` is given its calculation;
    /// what it listed that isn't a field worked out kept after them.
    fn order_calculations(&mut self, name: &str) -> Result<()> {
        let order = self.check_calculation(name)?;
        let (at, co) = self.calculation_order()?;
        let (all, _) = self.field_nodes(crate::forms::Reach::Every);
        let worked: HashSet<ObjectId> = order.iter().copied().collect();
        let listed: HashSet<ObjectId> = (all.iter())
            .filter(|(_, n)| worked.contains(&n.id))
            .flat_map(|(_, n)| std::iter::once(n.id).chain(n.widgets.iter().copied()))
            .collect();
        let rest =
            (co.into_iter()).filter(|o| o.as_reference().map_or(true, |r| !listed.contains(&r)));
        let list: Vec<Object> = (order.into_iter().map(Object::Reference))
            .chain(rest)
            .collect();
        self.set_calculation_order(at, list)
    }
}

/// Each of Acrobat's settings a field's scripts `s` stand for, written as LimarePDF writes it
/// and read again, is the same setting; and `formula`, read as simplified field notation and
/// written, reads back as the same notation, naming the same fields, unless it is longer or
/// deeper than LimarePDF reads (then [`Pdf::put_scripts`] refuses it). For the fuzz target
/// ([`crate::fuzz_seam`]).
#[cfg(fuzzing)]
pub(crate) fn fuzz_round_trip(s: &FieldScripts, formula: &str) {
    use crate::form_calc::read_calculation;
    use crate::form_scripts::{scripts_of, MAX_SCRIPT};
    let made = TextScripts::of(s);
    let fits = |js: &str| js.len() <= MAX_SCRIPT;
    if let Setting::Standard(f) = &made.format {
        if check_format(f).is_ok() {
            let (format, keystroke) = format_scripts(f).expect("a format read is written");
            if fits(&format) && fits(&keystroke) {
                let back = TextScripts::of(&scripts_of(&format, &keystroke, "", ""));
                assert_eq!(back.format, made.format, "{format} {keystroke}");
            }
        }
    }
    let check = TextScripts {
        check: made.check.clone(),
        ..TextScripts::default()
    };
    if let (Setting::Standard(v), Ok(())) =
        (&made.check, check_scripts(&check, &TextScripts::default()))
    {
        let js = check_script(v);
        assert_eq!(
            TextScripts::of(&scripts_of("", "", &js, "")).check,
            made.check,
            "{js}"
        );
    }
    // A formula's notation, read from a script, is checked as `formula` is below.
    if let Setting::Standard(c @ CalcSetting::Of(..)) = &made.calculate {
        match calculation_script(c) {
            Ok(js) if fits(&js) => {
                let back = TextScripts::of(&scripts_of("", "", "", &js));
                assert_eq!(back.calculate, made.calculate, "{js}");
            }
            _ => {}
        }
    }
    let formula = formula.trim();
    if formula.is_empty() {
        return;
    }
    let Ok(read) = read_formula(formula) else {
        return;
    };
    let ops = (pieces(formula).expect("read once").iter())
        .filter(|p| matches!(p, Piece::Op(_)))
        .count();
    match read_calculation(&read.js) {
        Ok(Some(c)) => {
            assert_eq!(c.notation(), Some(formula), "{}", read.js);
            assert_eq!(c.reads(), read.names, "{}", read.js);
        }
        _ => assert!(
            ops > 8 || !fits(&read.js),
            "{formula}: {} isn't read",
            read.js
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_written_as_javascript_reads_them() {
        assert_eq!(js_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(js_string("$ "), "\"\\u0024 \"");
        assert_eq!(
            js_string("\u{20AC}\u{1F600}\n"),
            "\"\\u20AC\\uD83D\\uDE00\\u000A\""
        );
    }

    #[test]
    fn formulas_name_their_fields_once_each() {
        assert_eq!(
            formula_fields(" A + B * A "),
            Ok(vec!["A".into(), "B".into()])
        );
        assert_eq!(
            formula_fields("Line\\ 1 - \\1st"),
            Ok(vec!["Line 1".into(), "1st".into()])
        );
        assert_eq!(formula_fields("-(.5 + x)"), Ok(vec!["x".into()]));
    }

    #[test]
    fn names_are_written_as_the_notation_reads_them() {
        for (name, written) in [
            ("Line1", "Line1"),
            ("Line 1", "Line\\ 1"),
            ("Text1.0", "Text1\\.0"),
            ("1st", "\\1st"),
            ("a*/b", "a\\*\\/b"),
            ("Coût_$", "Coût_$"),
        ] {
            assert_eq!(notation_name(name), written);
            assert_eq!(formula_fields(written), Ok(vec![name.to_string()]));
        }
    }

    #[test]
    fn formulas_that_cant_be_read_say_why() {
        for (text, said) in [
            ("", "empty"),
            ("A\\*/B", "* right before /"),
            ("A + EVCALC", "EVCALC"),
            ("A.B", "\\."),
            ("A + 007", "without the zero"),
            ("2A", "between the number 2"),
            ("1.", "point"),
            ("A \\", "ends with \\"),
            ("A % B", "\"%\""),
            ("(A", "isn't closed"),
            ("A)", "wasn't opened"),
            ("A B", "come together"),
            ("A * / B", "/ comes where"),
            ("A -", "it ends"),
        ] {
            let e = formula_fields(text).unwrap_err();
            assert!(e.contains(said), "{text}: {e}");
        }
        let deep = format!("{}A{}", "(".repeat(40), ")".repeat(40));
        assert!(formula_fields(&deep).unwrap_err().contains("too deeply"));
    }

    #[test]
    fn times_are_told_from_dates() {
        assert!(TIME_CHOICES.iter().all(|t| is_time(t)));
        assert!(DATE_CHOICES.iter().all(|d| !is_time(d)));
    }
}

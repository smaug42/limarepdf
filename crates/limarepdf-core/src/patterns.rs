//! Text found by its form rather than its words, to be marked for redaction (#254): phone
//! numbers, email addresses, card numbers, dates and identity numbers, of several countries
//! at once, and shapes and regular expressions of the user's own. [`find_patterns`] looks
//! through a page's text as search reads it.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::LazyLock;

use anyhow::{anyhow, bail};
use regex::{Regex, RegexBuilder};

/// A kind of text found by its form (#254).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PatternKind {
    /// Phone numbers of Canada and the US, the UK, France, Germany and Australia, and any
    /// number written with `+` (or `00`) and a country code.
    Phone,
    /// Email addresses.
    Email,
    /// Payment card numbers: a major issuer's prefix and length, passing the Luhn check.
    Card,
    /// Dates in figures, and in English, French or German words.
    Date,
    /// Canada's social insurance number, the US social security number, the UK National
    /// Insurance number, France's social security number (NIR), Germany's tax identification
    /// number and Australia's tax file number, with their checks where they have them.
    Identity,
}

impl PatternKind {
    /// Every kind, in the order the app lists them.
    pub const ALL: [PatternKind; 5] = [
        PatternKind::Phone,
        PatternKind::Email,
        PatternKind::Card,
        PatternKind::Date,
        PatternKind::Identity,
    ];

    /// As the app lists it.
    pub fn label(self) -> &'static str {
        match self {
            PatternKind::Phone => "Phone numbers",
            PatternKind::Email => "Email addresses",
            PatternKind::Card => "Card numbers",
            PatternKind::Date => "Dates",
            PatternKind::Identity => "Identity numbers",
        }
    }

    /// For settings and the command line.
    pub fn key(self) -> &'static str {
        match self {
            PatternKind::Phone => "phone",
            PatternKind::Email => "email",
            PatternKind::Card => "card",
            PatternKind::Date => "date",
            PatternKind::Identity => "id",
        }
    }

    /// The kind whose [`key`](Self::key) this is, in capitals or not.
    pub fn from_key(key: &str) -> Option<PatternKind> {
        let key = key.trim();
        PatternKind::ALL
            .into_iter()
            .find(|kind| kind.key().eq_ignore_ascii_case(key))
    }
}

/// What to look for.
#[derive(Clone, Debug)]
pub enum Pattern {
    /// Text of a built-in kind.
    Kind(PatternKind),
    /// Text of a shape such as `@@-####` ([`Pattern::shape`]).
    Shape(Shape),
    /// Text a regular expression matches ([`Pattern::regex`]).
    Regex(Expr),
}

/// A shape ([`Pattern::shape`]) made into the expression that finds it.
#[derive(Clone, Debug)]
pub struct Shape {
    /// The shape as the user wrote it.
    source: String,
    /// What finds it, with its boundaries ([`bounded`]).
    regex: Regex,
}

/// A regular expression of the user's ([`Pattern::regex`]), compiled.
#[derive(Clone, Debug)]
pub struct Expr {
    /// The expression as the user wrote it.
    source: String,
    /// What finds it, as written.
    regex: Regex,
}

impl Pattern {
    /// A shape: `#` a digit, `@` a letter, `?` a letter or digit, a space one or more spaces,
    /// `\` before any of these (or `\`) that character itself, anything else itself (letters
    /// compared ignoring case). Refused when empty or only spaces, when it has no `#`, `@` or
    /// `?` at all (that is a word to search for, not a pattern), or when it is too long.
    pub fn shape(source: &str) -> anyhow::Result<Pattern> {
        // Each `@` stands for every alphabet's letters: about 80 letters or 400 digits fit.
        let regex = limited(&bounded(&shape_core(source)?));
        let regex = regex.map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => anyhow!("the shape is too long"),
            _ => anyhow!("the shape can't be read"),
        })?;
        let source = source.to_string();
        Ok(Pattern::Shape(Shape { source, regex }))
    }

    /// A regular expression (the regex crate's syntax), matched as written: case matters
    /// unless it says `(?i)`. Refused when it doesn't compile, is too large, or can match
    /// nothing at all (an empty match), as `a*` can.
    pub fn regex(source: &str) -> anyhow::Result<Pattern> {
        let regex = limited(source).map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => anyhow!("the expression is too large"),
            regex::Error::Syntax(message) => {
                anyhow!("the expression can't be read: {}", reason(&message))
            }
            _ => anyhow!("the expression can't be read"),
        })?;
        if matches_empty(&regex) {
            bail!("the expression can match nothing at all: it has to need at least one character");
        }
        let source = source.to_string();
        Ok(Pattern::Regex(Expr { source, regex }))
    }

    /// What it was made from: the kind's key, or the shape's or expression's source.
    pub fn source(&self) -> String {
        self.id().1.to_string()
    }

    /// Which variant it is, and what it was made from: what tells two patterns apart.
    fn id(&self) -> (u8, &str) {
        match self {
            Pattern::Kind(kind) => (0, kind.key()),
            Pattern::Shape(shape) => (1, &shape.source),
            Pattern::Regex(expr) => (2, &expr.source),
        }
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for Pattern {}

impl Hash for Pattern {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

/// `pattern` compiled no larger than a page's search can afford: a huge pattern is refused,
/// not built. A class of every alphabet's letters, as `\w` and a shape's `@` are, takes much
/// of it: 4 MiB holds 80 of them.
fn limited(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern)
        .size_limit(1 << 22)
        .dfa_size_limit(1 << 22)
        .build()
}

/// What the regex crate says is wrong, without the lines before it that show the expression.
fn reason(message: &str) -> &str {
    message
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("error:"))
        .map_or(message.trim(), str::trim)
}

/// Whether `re` can match empty text, tried in texts that offer what an empty match may
/// need: the text's ends, a line's and a word's. A find that is empty anyway is passed over.
fn matches_empty(re: &Regex) -> bool {
    ["", " ", "a", "0", "\u{e9}", "a b", "\n", "\r\n"]
        .iter()
        .any(|text| re.find_iter(text).any(|m| m.is_empty()))
}

/// The expression `core` found only where no letter or digit is next to it: the character
/// before and the one after, if any, are matched too, and group 1 is the text itself.
fn bounded(core: &str) -> String {
    format!(r"(?:\A|[^\p{{Alphabetic}}\p{{N}}])({core})(?:[^\p{{Alphabetic}}\p{{N}}]|\z)")
}

/// The expression a shape stands for ([`Pattern::shape`]), without its boundaries.
fn shape_core(source: &str) -> anyhow::Result<String> {
    let mut core = String::new();
    let (mut any, mut wild, mut space) = (false, false, false);
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            // Spaces at the ends are dropped and a run of them is one.
            space = any;
            continue;
        }
        if std::mem::take(&mut space) {
            core.push_str(r"\s+");
        }
        any = true;
        wild |= matches!(c, '#' | '@' | '?');
        match c {
            '#' => core.push_str(r"\p{N}"),
            '@' => core.push_str(r"\p{Alphabetic}"),
            '?' => core.push_str(r"[\p{Alphabetic}\p{N}]"),
            '\\' => {
                let escaped = chars.next_if(|n| matches!(n, '#' | '@' | '?' | ' ' | '\\'));
                push_literal(&mut core, escaped.unwrap_or('\\'));
            }
            _ => push_literal(&mut core, c),
        }
    }
    if !any {
        bail!("the shape is empty");
    }
    if !wild {
        bail!("a shape needs at least one #, @ or ?");
    }
    Ok(core)
}

/// `c` matched as itself, a letter in either case.
fn push_literal(core: &mut String, c: char) {
    let text = regex::escape(c.encode_utf8(&mut [0; 4]));
    if c.is_lowercase() || c.is_uppercase() {
        core.push_str("(?i:");
        core.push_str(&text);
        core.push(')');
    } else {
        core.push_str(&text);
    }
}

/// Where `patterns` occur in `text`, a page's text as search reads it (its words in reading
/// order with one space between them, a line break read as a space; soft hyphens U+00AD may
/// occur and are passed over), as non-overlapping `start..end` ranges of `text` (char
/// indices), in order, each starting at or after `from` and before `until` (a match may end
/// after `until`, up to `text.len()`). Where matches of different patterns overlap, the one
/// starting first is kept, of two starting together the longer.
pub fn find_patterns(
    patterns: &[Pattern],
    text: &[char],
    from: usize,
    until: usize,
) -> Vec<(usize, usize)> {
    let until = until.min(text.len());
    if from >= until || patterns.is_empty() {
        return Vec::new();
    }
    let view = View::new(text);
    let (from, until) = (view.first_at(from), view.first_at(until));
    let mut found = Vec::new();
    for pattern in patterns {
        match pattern {
            Pattern::Kind(kind) => found.extend(kind_finds(*kind, &view, from, until)),
            Pattern::Shape(shape) => {
                found.extend(bounded_finds(&shape.regex, &view, from, until, |_| true))
            }
            Pattern::Regex(expr) => found.extend(expression_finds(&expr.regex, &view, from, until)),
        }
    }
    let mut found: Vec<(usize, usize)> = found
        .into_iter()
        .filter_map(|(s, e)| view.original(s, e))
        .collect();
    found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut kept: Vec<(usize, usize)> = Vec::new();
    for (s, e) in found {
        if kept.last().is_none_or(|&(_, end)| s >= end) {
            kept.push((s, e));
        }
    }
    kept
}

/// A page's text as the patterns read it: soft hyphens left out, and as a string for the
/// expressions, with where each character came from.
struct View {
    /// The page's characters but its soft hyphens.
    chars: Vec<char>,
    /// The index in the page's text of each character.
    orig: Vec<usize>,
    /// The characters as one string.
    hay: String,
    /// The byte in `hay` where each character starts, and `hay`'s length after them.
    bytes: Vec<usize>,
}

impl View {
    /// The view of a page's text.
    fn new(text: &[char]) -> View {
        let mut view = View {
            chars: Vec::with_capacity(text.len()),
            orig: Vec::with_capacity(text.len()),
            hay: String::with_capacity(text.len()),
            bytes: Vec::with_capacity(text.len() + 1),
        };
        for (i, &c) in text.iter().enumerate() {
            if c != '\u{ad}' {
                view.chars.push(c);
                view.orig.push(i);
                view.bytes.push(view.hay.len());
                view.hay.push(c);
            }
        }
        view.bytes.push(view.hay.len());
        view
    }

    /// The first character at or after index `i` of the page's text.
    fn first_at(&self, i: usize) -> usize {
        self.orig.partition_point(|&o| o < i)
    }

    /// Where character `i` starts in `hay`: its end for one past the last.
    fn byte(&self, i: usize) -> usize {
        self.bytes.get(i).copied().unwrap_or(self.hay.len())
    }

    /// The character that starts at byte `b` of `hay`.
    fn index(&self, b: usize) -> usize {
        self.bytes.partition_point(|&x| x < b)
    }

    /// The byte after the character at byte `b`: past `hay`'s end when there is none.
    fn after(&self, b: usize) -> usize {
        self.byte(self.index(b) + 1).max(b + 1)
    }

    /// Characters `s..e` as a range of the page's text, soft hyphens inside it included.
    fn original(&self, s: usize, e: usize) -> Option<(usize, usize)> {
        let start = *self.orig.get(s)?;
        let last = *self.orig.get(e.checked_sub(1)?)?;
        (e > s).then_some((start, last + 1))
    }
}

/// Where text of `kind` starts in `from..until` of the view, and ends.
fn kind_finds(kind: PatternKind, view: &View, from: usize, until: usize) -> Vec<(usize, usize)> {
    match kind {
        PatternKind::Phone => starts(view, from, until, phone_at),
        PatternKind::Card => starts(view, from, until, card_at),
        PatternKind::Email => emails(view, from, until),
        PatternKind::Date => DATES
            .iter()
            .flat_map(|re| bounded_finds(re, view, from, until, |_| true))
            .map(|(s, e)| without_dot(view, s, e))
            .collect(),
        PatternKind::Identity => IDENTITIES
            .iter()
            .flat_map(|(re, check)| bounded_finds(re, view, from, until, *check))
            .collect(),
    }
}

/// Whether no letter or digit is just before character `p`.
fn starts_word(c: &[char], p: usize) -> bool {
    p.checked_sub(1)
        .and_then(|i| c.get(i))
        .is_none_or(|x| !x.is_alphanumeric())
}

/// Whether no letter or digit is at `e`, just after a match that ends there.
fn ends_word(c: &[char], e: usize) -> bool {
    c.get(e).is_none_or(|x| !x.is_alphanumeric())
}

/// The numbers `at` reads from each place in `from..until` where a word may start.
fn starts(
    view: &View,
    from: usize,
    until: usize,
    at: fn(&[char], usize) -> Option<usize>,
) -> Vec<(usize, usize)> {
    let c = view.chars.as_slice();
    (from..until)
        .filter(|&p| starts_word(c, p))
        .filter_map(|p| Some((p, at(c, p)?)))
        .collect()
}

/// Where `re`, made by [`bounded`], finds its group 1 in the view, as `start..end` of its
/// characters starting in `from..until`, that `keep` takes. A find `keep` refuses leaves
/// the text after its first character to be searched again, so a number failing its check
/// doesn't hide one that starts inside it.
fn bounded_finds(
    re: &Regex,
    view: &View,
    from: usize,
    until: usize,
    keep: impl Fn(&str) -> bool,
) -> Vec<(usize, usize)> {
    let hay = view.hay.as_str();
    let until = view.byte(until);
    // The character before `from` may be the boundary before a find.
    let mut pos = from.checked_sub(1).map_or(0, |i| view.byte(i));
    let mut out = Vec::new();
    while pos <= hay.len() {
        let Some(m) = re.captures_at(hay, pos).and_then(|caps| caps.get(1)) else {
            break;
        };
        if m.start() >= until {
            break;
        }
        let next = if !m.is_empty() && keep(m.as_str()) {
            out.push((view.index(m.start()), view.index(m.end())));
            // The next find may start just after this one, with this one's last character
            // as the boundary before it when that is no letter or digit.
            match m.as_str().chars().next_back() {
                Some(c) if !c.is_alphanumeric() => m.end().saturating_sub(c.len_utf8()),
                _ => m.end(),
            }
        } else {
            m.start()
        };
        pos = if next > pos { next } else { view.after(pos) };
    }
    out
}

/// Where a user's expression matches in the view, as `start..end` of its characters
/// starting in `from..until`; empty matches are passed over.
fn expression_finds(re: &Regex, view: &View, from: usize, until: usize) -> Vec<(usize, usize)> {
    let hay = view.hay.as_str();
    let until = view.byte(until);
    let mut pos = view.byte(from);
    let mut out = Vec::new();
    while pos <= hay.len() {
        let Some(m) = re.find_at(hay, pos) else {
            break;
        };
        if m.start() >= until {
            break;
        }
        if m.is_empty() {
            pos = view.after(m.start());
            continue;
        }
        out.push((view.index(m.start()), view.index(m.end())));
        pos = m.end();
    }
    out
}

/// Where the run of ASCII digits from `i` ends, looking no more than `limit` digits on:
/// a longer run is too long for any number here.
fn digits_end(c: &[char], i: usize, limit: usize) -> usize {
    let mut e = i;
    while e - i <= limit && c.get(e).is_some_and(char::is_ascii_digit) {
        e += 1;
    }
    e
}

/// The values of the ASCII digits in `c[s..e]`.
fn digit_values(c: &[char], s: usize, e: usize) -> impl Iterator<Item = u8> + '_ {
    c.get(s..e)
        .unwrap_or_default()
        .iter()
        .filter_map(|x| x.to_digit(10))
        .map(|x| x as u8)
}

/// The values of the ASCII digits in `s`, in order.
fn ascii_digits(s: &str) -> Vec<u8> {
    s.chars()
        .filter_map(|x| x.to_digit(10))
        .map(|x| x as u8)
        .collect()
}

/// The number digits `d[r]` make, 0 when they aren't there.
fn value(d: &[u8], r: Range<usize>) -> u64 {
    d.get(r)
        .map_or(0, |x| x.iter().fold(0, |n, &v| n * 10 + u64::from(v)))
}

/// Whether digits `d` pass the Luhn check, as card numbers and Canada's social insurance
/// numbers do.
fn luhn(d: &[u8]) -> bool {
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &x)| {
            let x = u32::from(x) * if i % 2 == 1 { 2 } else { 1 };
            if x > 9 {
                x - 9
            } else {
                x
            }
        })
        .sum();
    sum % 10 == 0
}

/// The most digits a phone number is read to: the 15 that E.164 allows, with a `00` before
/// them and a `(0)` among them.
const PHONE_DIGITS: usize = 18;

/// The most groups of digits a phone number is read to.
const PHONE_GROUPS: usize = 8;

/// A run of digits in a number as written.
#[derive(Clone, Copy, Debug)]
struct Group {
    /// Where its first digit is in the text.
    start: usize,
    /// Where it ends, after its last digit.
    end: usize,
    /// What joins it to the group before: a space, `-`, `.` or `/`, or nothing but a
    /// parenthesis (and nothing for the first group).
    join: Option<char>,
    /// Written in parentheses, as an area code or the `(0)` after a country code is.
    parens: bool,
}

impl Group {
    /// How many digits it has.
    fn size(&self) -> usize {
        self.end.saturating_sub(self.start)
    }
}

/// The digits of `groups`, in order.
fn digits(c: &[char], groups: &[Group]) -> Vec<u8> {
    groups
        .iter()
        .flat_map(|g| digit_values(c, g.start, g.end))
        .collect()
}

/// The end of the phone number written from `p`, if one is: the longest the groups of
/// digits there make.
fn phone_at(c: &[char], p: usize) -> Option<usize> {
    if !matches!(c.get(p), Some('0'..='9' | '+' | '(')) {
        return None;
    }
    let (plus, groups) = phone_groups(c, p);
    (1..=groups.len()).rev().find_map(|k| {
        let groups = groups.get(..k)?;
        let last = groups.last()?;
        (!last.parens && ends_word(c, last.end) && is_phone(c, plus, groups)).then_some(last.end)
    })
}

/// The groups of digits of a phone number written from `p`, as far as its form goes, and
/// whether it starts with `+`. Reading stops after more digits than any phone number has.
fn phone_groups(c: &[char], p: usize) -> (bool, Vec<Group>) {
    let at = |i: usize| c.get(i).copied();
    let plus = at(p) == Some('+');
    let mut i = if plus { p + 1 } else { p };
    let mut groups: Vec<Group> = Vec::new();
    let mut join = None;
    let mut count = 0;
    loop {
        // A country code is written straight after the `+`, not in parentheses.
        let parens = at(i) == Some('(') && !(plus && groups.is_empty());
        let start = if parens { i + 1 } else { i };
        let end = digits_end(c, start, PHONE_DIGITS);
        count += end - start;
        if end == start
            || (parens && at(end) != Some(')'))
            || count > PHONE_DIGITS
            || groups.len() == PHONE_GROUPS
        {
            break;
        }
        groups.push(Group {
            start,
            end,
            join,
            parens,
        });
        i = if parens { end + 1 } else { end };
        join = match at(i) {
            Some(' ') if !parens && at(i + 1) == Some('/') && at(i + 2) == Some(' ') => {
                i += 3;
                Some('/')
            }
            Some(x @ (' ' | '-' | '.')) => {
                i += 1;
                Some(x)
            }
            Some('/') if !parens => {
                i += 1;
                Some('/')
            }
            _ => None,
        };
        if join.is_none() && !parens && at(i) != Some('(') {
            break;
        }
    }
    (plus, groups)
}

/// Whether `groups`, read from `+` when `plus`, are a phone number: international, or as
/// written within Canada and the US, the UK, France, Germany or Australia.
fn is_phone(c: &[char], plus: bool, groups: &[Group]) -> bool {
    if plus {
        return international(c, groups);
    }
    let Some(first) = groups.first() else {
        return false;
    };
    if !first.parens && first.size() > 2 && c.get(first.start..first.start + 2) == Some(&['0'; 2]) {
        // `00`, the international call prefix of most of Europe, in place of `+`.
        let mut groups = groups.to_vec();
        if let Some(g) = groups.first_mut() {
            g.start += 2;
        }
        return international(c, &groups);
    }
    north_american(c, groups) || national(c, groups) || australian_hundred(c, groups)
}

/// Whether `groups`, after a `+`, are a phone number: a country code and 8 to 15 digits in
/// all, as E.164 allows, those of Canada and the US, the UK, France, Germany and Australia
/// as many as each country's numbers have. The `0` dialled within the country may follow
/// the country code in parentheses, as in `+44 (0)20`, and isn't counted.
fn international(c: &[char], groups: &[Group]) -> bool {
    if groups.iter().enumerate().any(|(i, g)| g.parens && i != 1) {
        return false;
    }
    let trunk = groups
        .get(1)
        .is_some_and(|g| g.parens && digits(c, std::slice::from_ref(g)) == [0]);
    let real: Vec<Group> = groups
        .iter()
        .enumerate()
        .filter(|&(i, _)| !(trunk && i == 1))
        .map(|(_, g)| *g)
        .collect();
    // Only the country code and the group after it may be a single digit.
    if real.iter().skip(2).any(|g| g.size() < 2) {
        return false;
    }
    let d = digits(c, &real);
    let n = d.len();
    match d.as_slice() {
        [0, ..] => false,
        [1, area, _, _, exchange, ..] => n == 11 && *area >= 2 && *exchange >= 2,
        [4, 4, next, ..] => n == 12 && *next != 0,
        [3, 3, next, ..] | [6, 1, next, ..] => n == 11 && *next != 0,
        [4, 9, next, ..] => (8..=13).contains(&n) && *next != 0,
        _ => (8..=15).contains(&n),
    }
}

/// Whether `groups` are a number of Canada and the US: an area code and exchange starting
/// 2 to 9 and four digits, in three groups, perhaps with a `1` before them and the area code
/// in parentheses.
fn north_american(c: &[char], groups: &[Group]) -> bool {
    let (lead, rest) = match groups {
        [lead, rest @ ..] if rest.len() == 3 => (Some(lead), rest),
        _ => (None, groups),
    };
    let [area, exchange, line] = rest else {
        return false;
    };
    if let Some(lead) = lead {
        let joined = matches!(area.join, Some(' ' | '-' | '.')) || area.parens;
        if lead.parens || digits(c, std::slice::from_ref(lead)) != [1] || !joined {
            return false;
        }
    }
    let after_area = match area.parens {
        true => matches!(exchange.join, None | Some(' ' | '-')),
        false => matches!(exchange.join, Some(' ' | '-' | '.')),
    };
    let starts = |g: &Group| {
        digit_values(c, g.start, g.end)
            .next()
            .is_some_and(|x| x >= 2)
    };
    (area.size(), exchange.size(), line.size()) == (3, 3, 4)
        && !exchange.parens
        && !line.parens
        && after_area
        && matches!(line.join, Some(' ' | '-' | '.'))
        && starts(area)
        && starts(exchange)
}

/// Whether `groups` are a number as written within the UK, France, Germany or Australia:
/// `0`, then not `0`; 10 or 11 digits in all (the UK's 11, France's and Australia's 10),
/// or, after an area code of 2 to 5 digits, 7 to 12 (Germany's). Groups have two digits or
/// more; only the first, the area code, may be in parentheses, and only it may be followed
/// by `/`.
fn national(c: &[char], groups: &[Group]) -> bool {
    let Some(first) = groups.first() else {
        return false;
    };
    let d = digits(c, groups);
    let n = d.len();
    let joins = groups
        .iter()
        .enumerate()
        .skip(1)
        .all(|(i, g)| match g.join {
            Some(' ' | '-' | '.') => !g.parens,
            Some('/') => i == 1 && !g.parens,
            None => i == 1 && first.parens && !g.parens,
            _ => false,
        });
    let length = match (groups.len(), first.size()) {
        (1, _) | (_, 2) => n == 10 || n == 11,
        (_, 3..=6) => (7..=12).contains(&n),
        _ => false,
    };
    matches!(d.as_slice(), [0, 1..=9, ..])
        && groups.len() <= 6
        && groups.iter().all(|g| g.size() >= 2)
        && joins
        && length
}

/// Whether `groups` are an Australian 1300 or 1800 number: `1300 123 456`.
fn australian_hundred(c: &[char], groups: &[Group]) -> bool {
    let d = digits(c, groups);
    let sizes: Vec<usize> = groups.iter().map(Group::size).collect();
    matches!(d.as_slice(), [1, 3 | 8, 0, 0, ..])
        && d.len() == 10
        && (sizes == [4, 6] || sizes == [4, 3, 3])
        && groups.iter().all(|g| !g.parens)
        && groups
            .iter()
            .skip(1)
            .all(|g| matches!(g.join, Some(' ' | '-')))
}

/// The lengths most card issuers' numbers come in.
const LONG: &[usize] = &[16, 17, 18, 19];

/// The lengths Diners Club numbers come in.
const DINERS: &[usize] = &[14, 15, 16, 17, 18, 19];

/// The lengths Maestro numbers come in, from 13 on.
const MAESTRO: &[usize] = &[13, 14, 15, 16, 17, 18, 19];

/// Card issuers by the first digits of their numbers, `low..=high` (both as many digits as
/// they look at), with the lengths each issues: Visa, Mastercard, American Express,
/// Discover, Diners Club, JCB, UnionPay and Maestro.
const ISSUERS: [(u32, u32, &[usize]); 15] = [
    (4, 4, &[13, 16, 19]),
    (51, 55, &[16]),
    (2221, 2720, &[16]),
    (34, 34, &[15]),
    (37, 37, &[15]),
    (6011, 6011, LONG),
    (644, 649, LONG),
    (65, 65, LONG),
    (300, 305, DINERS),
    (36, 36, DINERS),
    (38, 39, DINERS),
    (3528, 3589, LONG),
    (62, 62, LONG),
    (50, 50, MAESTRO),
    (56, 69, MAESTRO),
];

/// Whether digits `d` start as an issuer's card numbers do, and are as many as it issues.
fn issued(d: &[u8]) -> bool {
    ISSUERS.iter().any(|&(low, high, lengths)| {
        let k = low.checked_ilog10().map_or(1, |l| l as usize + 1);
        let prefix = d.get(..k).map(|p| value(p, 0..k));
        lengths.contains(&d.len())
            && prefix.is_some_and(|p| (u64::from(low)..=u64::from(high)).contains(&p))
    })
}

/// The end of the card number written from `p`, if one is: 13 to 19 digits together, or
/// in groups joined all by single spaces or all by single `-`, of 3 to 7 digits (as
/// `3782 822463 10005`) or of four with fewer left over at the end (`3056 9309 0259 04`).
fn card_at(c: &[char], p: usize) -> Option<usize> {
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut sep = None;
    let mut i = p;
    let mut count = 0;
    loop {
        let end = digits_end(c, i, 19);
        count += end - i;
        // No card number has more than six groups: 19 digits in groups of three or more.
        if end == i || count > 19 || groups.len() == 6 {
            break;
        }
        groups.push((i, end));
        match c.get(end) {
            Some(&x @ (' ' | '-'))
                if sep.is_none_or(|s| s == x)
                    && c.get(end + 1).is_some_and(char::is_ascii_digit) =>
            {
                sep = Some(x);
                i = end + 1;
            }
            _ => break,
        }
    }
    (1..=groups.len()).rev().find_map(|k| {
        let groups = groups.get(..k)?;
        let &(_, end) = groups.last()?;
        let size = |&(s, e): &(usize, usize)| e - s;
        let fours = groups.split_last().is_some_and(|(last, rest)| {
            (1..=4).contains(&size(last)) && rest.iter().all(|g| size(g) == 4)
        });
        let sized = k == 1 || fours || groups.iter().all(|g| (3..=7).contains(&size(g)));
        if !sized || !ends_word(c, end) {
            return None;
        }
        let d: Vec<u8> = groups
            .iter()
            .flat_map(|&(s, e)| digit_values(c, s, e))
            .collect();
        (issued(&d) && luhn(&d)).then_some(end)
    })
}

/// Whether `c` may be in an address's local part, before the `@`.
fn local_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')
}

/// Whether `c` may be in an address's domain.
fn domain_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '.')
}

/// The email addresses starting in `from..until` of the view. An address starts where its
/// run of local-part characters does, so none is found inside a longer run.
fn emails(view: &View, from: usize, until: usize) -> Vec<(usize, usize)> {
    let c = view.chars.as_slice();
    let mut out = Vec::new();
    // Where the run of local-part characters through `i` starts.
    let mut run = from;
    while run > 0 && c.get(run - 1).is_some_and(|&x| local_char(x)) {
        run -= 1;
    }
    let mut i = from;
    while run < until {
        let Some(&x) = c.get(i) else {
            break;
        };
        if x == '@' {
            if run >= from {
                out.extend(email_end(c, run, i).map(|end| (run, end)));
            }
            run = i + 1;
        } else if !local_char(x) {
            run = i + 1;
        }
        i += 1;
    }
    out
}

/// The end of the address whose local part is `c[start..at]` and whose `@` is at `at`, if
/// it is one: a local part not starting or ending with `.` and without `..`; a domain of two
/// or more labels, none starting or ending with `-`, the last of two letters or more. A `.`
/// after it, the end of a sentence, isn't part of it.
fn email_end(c: &[char], start: usize, at: usize) -> Option<usize> {
    let local = c.get(start..at)?;
    let dotted = local.first() == Some(&'.')
        || local.last() == Some(&'.')
        || local.windows(2).any(|w| w == ['.', '.']);
    if local.is_empty() || dotted {
        return None;
    }
    let mut end = at + 1;
    while c.get(end).is_some_and(|&x| domain_char(x)) {
        end += 1;
    }
    while end > at + 1 && c.get(end - 1) == Some(&'.') {
        end -= 1;
    }
    let labels: Vec<&[char]> = c.get(at + 1..end)?.split(|&x| x == '.').collect();
    let top = labels.last()?;
    let good = |l: &&[char]| !l.is_empty() && l.first() != Some(&'-') && l.last() != Some(&'-');
    (labels.len() >= 2
        && labels.iter().all(good)
        && top.len() >= 2
        && top.iter().all(|x| x.is_alphabetic()))
    .then_some(end)
}

/// A find `s..e` of the dates without a `.` at its end: after a month's short name it may as
/// well end the sentence.
fn without_dot(view: &View, s: usize, e: usize) -> (usize, usize) {
    match e.checked_sub(1).and_then(|i| view.chars.get(i)) {
        Some('.') if e > s + 1 => (s, e - 1),
        _ => (s, e),
    }
}

/// The expression that finds dates, with its boundaries.
static DATES: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(&bounded(&date_core())).ok());

/// What a date is, as an expression: day, month and year in figures in either order, or
/// year first, one separator throughout (a two-digit year only with `/` or `-`, so that
/// version numbers aren't dates); or in English, French or German words, with or without
/// the year where a day is given, or a month and year.
fn date_core() -> String {
    let day = "(?:0?[1-9]|[12][0-9]|3[01])";
    let month = "(?:0?[1-9]|1[0-2])";
    let year = "[12][0-9]{3}";
    let short = "[0-9]{2}";
    let ordinal = "(?:st|nd|rd|th)";
    let en = "(?:january|february|march|april|may|june|july|august|september|october|november|december|(?:jan|feb|mar|apr|jun|jul|aug|sept|sep|oct|nov|dec)\\.?)";
    let fr = "(?:janvier|f[\u{e9}e]vrier|mars|avril|mai|juin|juillet|ao[u\u{fb}]t|septembre|octobre|novembre|d[\u{e9}e]cembre|(?:janv|f[\u{e9}e]vr|f[\u{e9}e]v|avr|juil|sept|oct|nov|d[\u{e9}e]c)\\.?)";
    let de = "(?:januar|j[\u{e4}a]nner|februar|m[\u{e4}a]rz|maerz|april|mai|juni|juli|august|september|oktober|november|dezember|(?:jan|feb|m[\u{e4}a]r|mrz|apr|jun|jul|aug|sept|sep|okt|nov|dez)\\.?)";
    let figures = [
        format!("(?:{day}/{month}|{month}/{day})/(?:{year}|{short})"),
        format!("(?:{day}-{month}|{month}-{day})-(?:{year}|{short})"),
        format!("(?:{day}\\.{month}|{month}\\.{day})\\.{year}"),
        format!("{year}/{month}/{day}|{year}-{month}-{day}|{year}\\.{month}\\.{day}"),
    ];
    let words = [
        format!("{day}{ordinal}? {en}(?:,? {year})?"),
        format!("{en} {day}{ordinal}?(?:,? {year})?"),
        format!("(?:1er|{day}) {fr}(?: {year})?"),
        format!("{day}\\. {de}(?: {year})?"),
        format!("(?:{en}|{fr}|{de}) {year}"),
    ];
    format!("(?i:{}|{})", figures.join("|"), words.join("|"))
}

/// A check of an identity number as found, by the expression it was found with.
type Check = fn(&str) -> bool;

/// The expressions that find identity numbers, with their boundaries, each with its check.
static IDENTITIES: LazyLock<Vec<(Regex, Check)>> = LazyLock::new(|| {
    let forms: [(&str, Check); 5] = [
        (
            "[0-9]{3} [0-9]{3} [0-9]{3}|[0-9]{3}-[0-9]{3}-[0-9]{3}|[0-9]{9}",
            nine_digits,
        ),
        (
            "[0-9]{3}-[0-9]{2}-[0-9]{4}|[0-9]{3} [0-9]{2} [0-9]{4}",
            social_security,
        ),
        ("[0-9]{2} [0-9]{3} [0-9]{3} [0-9]{3}|[0-9]{11}", tax_id),
        (
            "[A-Za-z]{2} ?[0-9]{2} ?[0-9]{2} ?[0-9]{2} ?[A-Da-d]",
            insurance,
        ),
        (
            "[12] ?[0-9]{2} ?[0-9]{2} ?(?:(?:[0-9]{2}|2[ABab]) ?[0-9]{3}|[0-9]{3} ?[0-9]{2}) ?[0-9]{3} ?[0-9]{2}",
            nir,
        ),
    ];
    forms
        .into_iter()
        .filter_map(|(core, check)| Some((Regex::new(&bounded(core)).ok()?, check)))
        .collect()
});

/// Whether `s`, nine digits, is Canada's social insurance number (not starting with 0 or 8,
/// passing the Luhn check) or Australia's tax file number (its digits weighted 1, 4, 3, 7,
/// 5, 8, 6, 9, 10 summing to a multiple of 11; spaced, not with `-`).
fn nine_digits(s: &str) -> bool {
    let d = ascii_digits(s);
    let insurance = !matches!(d.first(), Some(0 | 8)) && luhn(&d);
    let weighted: u32 = d
        .iter()
        .zip([1, 4, 3, 7, 5, 8, 6, 9, 10])
        .map(|(&x, w)| u32::from(x) * w)
        .sum();
    let tax = !s.contains('-') && d.iter().any(|&x| x != 0) && weighted % 11 == 0;
    d.len() == 9 && (insurance || tax)
}

/// Whether `s` is a US social security number: area 001 to 899 but not 666, group 01 to
/// 99, serial 0001 to 9999.
fn social_security(s: &str) -> bool {
    let d = ascii_digits(s);
    let area = value(&d, 0..3);
    d.len() == 9
        && (1..=899).contains(&area)
        && area != 666
        && value(&d, 3..5) != 0
        && value(&d, 5..9) != 0
}

/// Whether `s` is Germany's tax identification number: not starting with 0, one digit of
/// the first ten there two or three times and the others once at most, and the check digit
/// ISO 7064 MOD 11,10 gives.
fn tax_id(s: &str) -> bool {
    let d = ascii_digits(s);
    let (Some((&check, body)), Some(&first)) = (d.split_last(), d.first()) else {
        return false;
    };
    let mut counts = [0u8; 10];
    for &x in body {
        if let Some(n) = counts.get_mut(usize::from(x)) {
            *n += 1;
        }
    }
    let repeated: Vec<u8> = counts.into_iter().filter(|&n| n > 1).collect();
    d.len() == 11
        && first != 0
        && matches!(repeated.as_slice(), [2] | [3])
        && mod_11_10(body) == u32::from(check)
}

/// The check digit ISO 7064 MOD 11,10 gives `body`.
fn mod_11_10(body: &[u8]) -> u32 {
    let mut product = 10;
    for &x in body {
        let sum = match (u32::from(x) + product) % 10 {
            0 => 10,
            sum => sum,
        };
        product = sum * 2 % 11;
    }
    (11 - product) % 10
}

/// Whether `s` is a UK National Insurance number: its first letter not D, F, I, Q, U or V,
/// its second not D, F, I, O, Q, U or V, not starting BG, GB, KN, NK, NT, TN or ZZ, and its
/// letters all in one case.
fn insurance(s: &str) -> bool {
    let letters: Vec<char> = s.chars().filter(char::is_ascii_alphabetic).collect();
    let one_case = letters.iter().all(char::is_ascii_uppercase)
        || letters.iter().all(char::is_ascii_lowercase);
    let prefix: String = letters
        .iter()
        .take(2)
        .map(char::to_ascii_uppercase)
        .collect();
    let mut p = prefix.chars();
    let (Some(a), Some(b)) = (p.next(), p.next()) else {
        return false;
    };
    one_case
        && !"DFIQUV".contains(a)
        && !"DFIOQUV".contains(b)
        && !["BG", "GB", "KN", "NK", "NT", "TN", "ZZ"].contains(&prefix.as_str())
}

/// Whether `s` is France's social security number (NIR): sex 1 or 2, a birth month of 01
/// to 12, 20 to 42 or 50 to 99, and the key, 97 less the first 13 characters modulo 97,
/// with Corsica's 2A and 2B read as 19 and 18.
fn nir(s: &str) -> bool {
    let mut t: String = s.chars().filter(|x| !x.is_whitespace()).collect();
    t.make_ascii_uppercase();
    match t.get(5..7) {
        Some("2A") => t.replace_range(5..7, "19"),
        Some("2B") => t.replace_range(5..7, "18"),
        _ => {}
    }
    let d = ascii_digits(&t);
    let month = value(&d, 3..5);
    d.len() == 15
        && t.len() == 15
        && matches!(d.first(), Some(1 | 2))
        && matches!(month, 1..=12 | 20..=42 | 50..=99)
        && 97 - value(&d, 0..13) % 97 == value(&d, 13..15)
}

#[cfg(test)]
mod tests {
    use super::PatternKind::{Card, Date, Email, Identity, Phone};
    use super::*;

    /// The texts `patterns` find in `text`.
    fn texts(patterns: &[Pattern], text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        find_patterns(patterns, &chars, 0, chars.len())
            .into_iter()
            .map(|(s, e)| chars[s..e].iter().collect())
            .collect()
    }

    /// The texts of `kind` found in `text`.
    fn kind(kind: PatternKind, text: &str) -> Vec<String> {
        texts(&[Pattern::Kind(kind)], text)
    }

    /// The ranges `patterns` find in `text` from `from` to before `until`.
    fn ranges(patterns: &[Pattern], text: &str, from: usize, until: usize) -> Vec<(usize, usize)> {
        let chars: Vec<char> = text.chars().collect();
        find_patterns(patterns, &chars, from, until)
    }

    /// Each of `samples` is found, alone, in a sentence; none of `misses` finds anything.
    fn check(k: PatternKind, samples: &[&str], misses: &[&str]) {
        for sample in samples {
            let text = format!("See {sample}, please.");
            assert_eq!(kind(k, &text), [*sample], "{k:?} in {text:?}");
        }
        for miss in misses {
            assert_eq!(kind(k, miss), Vec::<String>::new(), "{k:?} in {miss:?}");
        }
    }

    #[test]
    fn kinds_have_labels_and_keys() {
        let labels: Vec<&str> = PatternKind::ALL.iter().map(|k| k.label()).collect();
        assert_eq!(
            labels,
            [
                "Phone numbers",
                "Email addresses",
                "Card numbers",
                "Dates",
                "Identity numbers"
            ]
        );
        let keys: Vec<&str> = PatternKind::ALL.iter().map(|k| k.key()).collect();
        assert_eq!(keys, ["phone", "email", "card", "date", "id"]);
        for k in PatternKind::ALL {
            assert_eq!(PatternKind::from_key(k.key()), Some(k));
        }
        assert_eq!(PatternKind::from_key(" ID "), Some(Identity));
        assert_eq!(PatternKind::from_key("phones"), None);
    }

    #[test]
    fn patterns_compare_by_variant_and_source() {
        use std::collections::hash_map::DefaultHasher;
        let hash = |p: &Pattern| {
            let mut hasher = DefaultHasher::new();
            p.hash(&mut hasher);
            hasher.finish()
        };
        let shape = Pattern::shape("###-####").unwrap();
        let expr = Pattern::regex("###-####").unwrap();
        assert_eq!(Pattern::Kind(Phone).source(), "phone");
        assert_eq!(shape.source(), "###-####");
        assert_eq!(expr.source(), "###-####");
        assert_eq!(shape, Pattern::shape("###-####").unwrap());
        assert_ne!(shape, expr);
        assert_ne!(Pattern::Kind(Phone), Pattern::Kind(Card));
        assert_eq!(hash(&shape), hash(&Pattern::shape("###-####").unwrap()));
        assert_ne!(hash(&shape), hash(&expr));
        assert_eq!(hash(&Pattern::Kind(Date)), hash(&Pattern::Kind(Date)));
    }

    #[test]
    fn built_in_expressions_compile() {
        assert!(DATES.is_some());
        assert_eq!(IDENTITIES.len(), 5);
    }

    #[test]
    fn phones_of_canada_and_the_us() {
        check(
            Phone,
            &[
                "(613) 555-0123",
                "(613)555-0123",
                "613-555-0123",
                "613.555.0123",
                "613 555 0123",
                "+1 613 555 0123",
                "+1-613-555-0123",
                "+1 (613) 555-0123",
                "+16135550123",
                "1-800-555-0199",
                "1 (613) 555-0123",
            ],
            &[
                "6135550123",
                "613-155-0123",
                "113-555-0123",
                "613-555-012",
                "613-555-01234",
                "613/555/0123",
                "x613-555-0123",
                "613-555-0123x",
                "2613-555-0123",
                "+1 613 555 012",
                "+1 113 555 0123",
            ],
        );
        assert_eq!(
            ranges(&[Pattern::Kind(Phone)], "Call (613) 555-0123 now.", 0, 24),
            [(5, 19)]
        );
    }

    #[test]
    fn phones_of_the_uk() {
        check(
            Phone,
            &[
                "020 7946 0958",
                "01632 960961",
                "07700 900123",
                "07700 900 123",
                "(020) 7946 0958",
                "07700900123",
                "+44 20 7946 0958",
                "+44 (0)20 7946 0958",
                "+44 (0) 20 7946 0958",
                "+447700900123",
                "0044 20 7946 0958",
            ],
            &[
                "+44 20 7946 095",
                "+44 (0)20 7946",
                "020 79",
                "0207946095812",
            ],
        );
        // A digit run on is left off, and the number found without it.
        assert_eq!(kind(Phone, "+44 20 7946 0958 1"), ["+44 20 7946 0958"]);
    }

    #[test]
    fn phones_of_france() {
        check(
            Phone,
            &[
                "01 23 45 67 89",
                "01.23.45.67.89",
                "01-23-45-67-89",
                "0123456789",
                "06 12 34 56 78",
                "+33 1 23 45 67 89",
                "+33 (0)1 23 45 67 89",
                "+33 6 12 34 56 78",
            ],
            &[
                "01 23 45 67 8",
                "00 12 34 56 78",
                "+33 1 23 45 67 8",
                "+33 0 23 45 67 89",
            ],
        );
    }

    #[test]
    fn phones_of_germany() {
        check(
            Phone,
            &[
                "030 1234567",
                "030/1234567",
                "030 / 1234567",
                "030-1234567",
                "(030) 12345678",
                "0171 1234567",
                "089 123 456 78",
                "+49 30 1234567",
                "+49 (0)30 1234567",
                "0049 30 1234567",
            ],
            &[
                "030 123",
                "030 1234567890",
                "+49 30 12",
                "030 12/34567",
                "030-12/34567",
            ],
        );
        // An unclosed parenthesis isn't part of the number.
        assert_eq!(kind(Phone, "(030 1234567"), ["030 1234567"]);
    }

    #[test]
    fn phones_of_australia() {
        check(
            Phone,
            &[
                "02 9876 5432",
                "(02) 9876 5432",
                "0412 345 678",
                "+61 2 9876 5432",
                "+61 412 345 678",
                "1300 123 456",
                "1800 123 456",
                "1800 123456",
            ],
            &[
                "1300 123 45",
                "1900 123 456",
                "+61 2 9876 543",
                "1300 12 3456",
            ],
        );
    }

    #[test]
    fn international_phones() {
        check(
            Phone,
            &[
                "+81 3 1234 5678",
                "+353 1 234 5678",
                "+86 10 1234 5678",
                "+7 495 123-45-67",
                "+4930123456",
            ],
            &[
                "+0 123 456 789",
                "+12",
                "+81 3 1234",
                "+1234567890123456",
                "5+81 3 1234 5678",
                "+ 81 3 1234 5678",
                "+81 3 1 2 3 4 5 6",
            ],
        );
    }

    #[test]
    fn a_phone_across_a_line_break_and_soft_hyphens() {
        // The space joins two lines.
        assert_eq!(kind(Phone, "call 613 555\u{20}0123 now"), ["613 555 0123"]);
        let text = "Call 613-555-01\u{ad}23.";
        assert_eq!(ranges(&[Pattern::Kind(Phone)], text, 0, 100), [(5, 18)]);
        // A soft hyphen joins a word: `x613` isn't a number on its own.
        assert!(kind(Phone, "x\u{ad}613-555-0123").is_empty());
    }

    #[test]
    fn emails() {
        check(
            Email,
            &[
                "jean.dupont@example.com",
                "user+tag@mail.example.org",
                "Anna_Lee-2@sub-domain.example.co.uk",
                "MUELLER@EXAMPLE.DE",
                "fran\u{e7}ois@exemple.fr",
                "m\u{fc}ller@b\u{fc}cher.example",
                "a@b.ca",
                "100%@example.net",
            ],
            &[
                "user@localhost",
                "user@example.c",
                "user@example.123",
                "user..name@example.com",
                "a..b@example.com",
                ".user@example.com",
                "user.@example.com",
                "user@-example.com",
                "user@example-.com",
                "user@example..com",
                "user@.example.com",
                "@example.com",
                "user@",
            ],
        );
        assert_eq!(kind(Email, "Write to a@example.com."), ["a@example.com"]);
        assert_eq!(kind(Email, "mailto:info@example.ca"), ["info@example.ca"]);
        assert_eq!(
            kind(Email, "a@example.com,b@example.org"),
            ["a@example.com", "b@example.org"]
        );
        assert_eq!(
            ranges(&[Pattern::Kind(Email)], "Write to a@b.ca now", 0, 19),
            [(9, 15)]
        );
    }

    #[test]
    fn cards() {
        check(
            Card,
            &[
                "4111 1111 1111 1111",
                "4111-1111-1111-1111",
                "4111111111111111",
                "4012 8888 8888 1881",
                "4222222222222",
                "4222 2222 2222 2",
                "4111111111111111110",
                "5555 5555 5555 4444",
                "2221 0000 0000 0009",
                "3782 822463 10005",
                "3714 496353 98431",
                "6011 1111 1111 1117",
                "3056 9309 0259 04",
                "3530 1113 3330 0000",
                "6200 0000 0000 0005",
                "6759 6498 2643 8453",
                "5018000000000009",
            ],
            &[
                "4111 1111 1111 1112",
                "4111-1111 1111-1111",
                "4111  1111 1111 1111",
                "41111111111111111",
                "4111 1111 1111 111",
                "1234 5678 9012 3456",
                "94111111111111111",
                "x4111111111111111",
                "4111111111111111x",
                "41-11-11-11-11-11-11-11",
                "411111111111111111111",
            ],
        );
        assert_eq!(
            kind(Card, "Card 4111 1111 1111 1111, CVV 123"),
            ["4111 1111 1111 1111"]
        );
    }

    #[test]
    fn identity_numbers_of_canada() {
        check(
            Identity,
            &["130 692 544", "130-692-544", "130692544", "123 456 782"],
            &[
                "130 692 545",
                "046 454 286",
                "1130 692 544",
                "130 692 5441",
                "130-692 544",
            ],
        );
    }

    #[test]
    fn identity_numbers_of_the_us() {
        check(
            Identity,
            &["123-45-6789", "123 45 6789"],
            &[
                "666-12-3456",
                "000-12-3456",
                "900-12-3456",
                "123-00-6789",
                "123-45-0000",
                "123456789",
                "123-45-67890",
            ],
        );
    }

    #[test]
    fn identity_numbers_of_the_uk() {
        check(
            Identity,
            &["AB 12 34 56 C", "AB123456C", "ab123456c", "ZY 98 76 54 D"],
            &[
                "QQ 12 34 56 C",
                "AO 12 34 56 A",
                "GB 12 34 56 A",
                "NK123456A",
                "AB 12 34 56 E",
                "AB 12 34 56",
                "XAB123456C",
                "AB123456CD",
                "Ab123456C",
            ],
        );
    }

    #[test]
    fn identity_numbers_of_france() {
        check(
            Identity,
            &[
                "1 84 12 76 451 089 46",
                "184127645108946",
                "1 85 05 2A 123 456 33",
                "2 90 03 2B 004 012 61",
                "1 55 08 99 123 456 70",
            ],
            &[
                "1 84 12 76 451 089 47",
                "1 85 05 2A 123 456 34",
                "1 95 13 75 116 001 85",
                "1 60 44 75 116 001 65",
                "3 84 12 76 451 089 46",
                "1 84 12 76 451 089 461",
            ],
        );
    }

    #[test]
    fn identity_numbers_of_germany() {
        check(
            Identity,
            &["36 574 261 809", "36574261809", "65929970489"],
            &["36574261808", "12345678903", "06574261809", "365742618091"],
        );
    }

    #[test]
    fn identity_numbers_of_australia() {
        check(
            Identity,
            &["876 543 210", "876543210", "865 414 088"],
            &["876 543 211", "876-543-210", "000 000 000"],
        );
    }

    #[test]
    fn dates_in_figures() {
        check(
            Date,
            &[
                "26/12/2026",
                "12/26/2026",
                "2026-12-26",
                "2026/12/26",
                "26.12.2026",
                "26-12-2026",
                "26/12/26",
                "12-26-26",
                "1/2/2026",
                "01.02.1999",
            ],
            &[
                "32/12/2026",
                "26/13/2026",
                "13/13/2026",
                "26.12.26",
                "1.2.3",
                "3.4.21",
                "10.0.19045",
                "26/12-2026",
                "26/12/3026",
                "26/12/202",
                "126/12/2026",
                "26/12/2026x",
                "v26/12/2026",
                "2026-13-01",
            ],
        );
    }

    #[test]
    fn dates_in_words() {
        check(
            Date,
            &[
                "26 December 2026",
                "December 26, 2026",
                "December 26 2026",
                "Dec. 26, 2026",
                "26 Dec 2026",
                "26th December 2026",
                "December 26th, 2026",
                "Sept. 3, 2026",
                "26 DECEMBER 2026",
                "26 d\u{e9}cembre 2026",
                "1er janvier 2026",
                "26 d\u{e9}c. 2026",
                "3 ao\u{fb}t 2026",
                "26. Dezember 2026",
                "26. Dez. 2026",
                "3. M\u{e4}rz 2026",
                "26 December",
                "December 26",
                "December 2026",
                "d\u{e9}cembre 2026",
                "Dezember 2026",
            ],
            &[
                "December",
                "26",
                "26 Decembers",
                "Mayday 2026",
                "Decembers 2026",
                "26 de 2026",
            ],
        );
        assert_eq!(kind(Date, "32 December 2026"), ["December 2026"]);
        assert_eq!(kind(Date, "It was on 26 Dec."), ["26 Dec"]);
        assert_eq!(
            ranges(&[Pattern::Kind(Date)], "Due on 26 December 2026.", 0, 24),
            [(7, 23)]
        );
    }

    #[test]
    fn overlapping_matches_keep_one() {
        let card = Pattern::Kind(Card);
        let groups = Pattern::regex(r"\d{4}").unwrap();
        assert_eq!(
            ranges(
                &[groups.clone(), card.clone()],
                "4111 1111 1111 1111",
                0,
                19
            ),
            [(0, 19)]
        );
        let all = Pattern::shape("################").unwrap();
        assert_eq!(
            texts(&[all, card, groups], "Pay 4111111111111111 now"),
            ["4111111111111111"]
        );
        // The match starting first is kept, of two starting together the longer.
        let tail = Pattern::shape("###-####").unwrap();
        let head = Pattern::regex("613-555").unwrap();
        let phone = Pattern::Kind(Phone);
        assert_eq!(
            texts(&[tail, head, phone], "613-555-0123"),
            ["613-555-0123"]
        );
        let mixed = [
            Pattern::Kind(Email),
            Pattern::Kind(Date),
            Pattern::Kind(Phone),
        ];
        assert_eq!(
            texts(&mixed, "On 26/12/2026 a@b.ca called 613-555-0123."),
            ["26/12/2026", "a@b.ca", "613-555-0123"]
        );
    }

    #[test]
    fn shapes() {
        let phone = Pattern::shape("###-###-####").unwrap();
        assert_eq!(
            texts(std::slice::from_ref(&phone), "Call 613-555-0123 now"),
            ["613-555-0123"]
        );
        assert!(texts(&[phone], "Call 1613-555-0123 now").is_empty());
        let plate = Pattern::shape("@@-####").unwrap();
        assert_eq!(
            texts(&[plate], "AB-1234, ab-5678, ABC-1234, AB-12345"),
            ["AB-1234", "ab-5678"]
        );
        let order = Pattern::shape(r"\#####").unwrap();
        assert_eq!(texts(&[order], "Order #1234 and 5678"), ["#1234"]);
        let spaced = Pattern::shape("### ###").unwrap();
        assert_eq!(
            texts(&[spaced], "613 555, 613  555, 613\u{20}555"),
            ["613 555", "613  555", "613 555"]
        );
        let either = Pattern::shape("??-??").unwrap();
        assert_eq!(texts(&[either], "a1-b2 and 12-ab"), ["a1-b2", "12-ab"]);
        let labelled = Pattern::shape("ID-###").unwrap();
        assert_eq!(
            texts(&[labelled], "id-123 and Id-456"),
            ["id-123", "Id-456"]
        );
        // A find's last character may be the boundary before the next.
        let bracketed = Pattern::shape("(#)").unwrap();
        assert_eq!(texts(&[bracketed], "(1)(2) x(3)"), ["(1)", "(2)"]);
        let soft = Pattern::shape("####").unwrap();
        assert_eq!(ranges(&[soft], "PIN 12\u{ad}34.", 0, 10), [(4, 9)]);
    }

    #[test]
    fn shapes_refused() {
        let message = |s: &str| Pattern::shape(s).unwrap_err().to_string();
        assert_eq!(message(""), "the shape is empty");
        assert_eq!(message("   "), "the shape is empty");
        assert_eq!(message("abc-def"), "a shape needs at least one #, @ or ?");
        assert_eq!(message(r"\#\@\?"), "a shape needs at least one #, @ or ?");
        assert_eq!(message(&"#".repeat(50_000)), "the shape is too long");
        assert!(Pattern::shape(&"@".repeat(40)).is_ok());
        assert!(Pattern::shape(&"?".repeat(40)).is_ok());
    }

    #[test]
    fn regular_expressions() {
        let plate = Pattern::regex(r"[A-Z]{3}-\d{4}").unwrap();
        assert_eq!(
            texts(std::slice::from_ref(&plate), "Plate ABC-1234."),
            ["ABC-1234"]
        );
        assert!(texts(&[plate], "plate abc-1234").is_empty());
        let folded = Pattern::regex("(?i)abc").unwrap();
        assert_eq!(texts(&[folded], "xABCx"), ["ABC"]);
        let exact = Pattern::regex("abc").unwrap();
        assert!(texts(std::slice::from_ref(&exact), "ABC").is_empty());
        // Characters, not bytes: `é` and `€` take more than one byte each.
        let multibyte = "\u{e9}\u{20ac} abc";
        assert_eq!(
            ranges(std::slice::from_ref(&exact), multibyte, 0, 6),
            [(3, 6)]
        );
        assert_eq!(ranges(&[exact], "\u{e9}ab\u{ad}c", 0, 5), [(1, 5)]);
        for source in [
            r"\b\w+@\w+\.\w{2,}\b",
            r"[A-Z]{2}\d{6}[A-D]",
            r"\d{3}-\d{2}-\d{4}",
        ] {
            assert!(Pattern::regex(source).is_ok(), "{source}");
        }
    }

    #[test]
    fn regular_expressions_refused() {
        let message = |s: &str| Pattern::regex(s).unwrap_err().to_string();
        assert_eq!(
            message("(abc"),
            "the expression can't be read: unclosed group"
        );
        for empty in ["a*", "", "x?", r"\b", "^", "(?m)$", "a|"] {
            assert!(message(empty).contains("nothing at all"), "{empty}");
        }
        assert_eq!(message(r"\w{1000}"), "the expression is too large");
        assert!(Pattern::regex(r"\w{40}").is_ok());
    }

    #[test]
    fn from_and_until() {
        let phone = [Pattern::Kind(Phone)];
        let text = "613-555-0123 and 613-555-0199";
        assert_eq!(ranges(&phone, text, 0, 100), [(0, 12), (17, 29)]);
        assert_eq!(ranges(&phone, text, 0, 17), [(0, 12)]);
        assert_eq!(ranges(&phone, text, 0, 18), [(0, 12), (17, 29)]);
        // A match may end after `until`.
        assert_eq!(ranges(&phone, text, 0, 1), [(0, 12)]);
        assert_eq!(ranges(&phone, text, 1, 100), [(17, 29)]);
        assert_eq!(ranges(&phone, text, 17, 17), []);
        assert_eq!(ranges(&phone, text, 20, 10), []);
        assert_eq!(ranges(&phone, text, 100, 200), []);
        assert_eq!(ranges(&[], text, 0, 100), []);
        // A match just after `from` keeps its boundary before it.
        let all = [
            Pattern::Kind(Date),
            Pattern::Kind(Identity),
            Pattern::Kind(Email),
            Pattern::Kind(Card),
        ];
        let text = "x 26/12/2026 a@b.ca 130 692 544 4111111111111111";
        assert_eq!(
            ranges(&all, text, 2, 100),
            [(2, 12), (13, 19), (20, 31), (32, 48)]
        );
        assert_eq!(ranges(&all, text, 3, 100), [(13, 19), (20, 31), (32, 48)]);
        assert_eq!(ranges(&all, text, 14, 100), [(20, 31), (32, 48)]);
    }

    #[test]
    fn random_texts_keep_the_rules() {
        // Arbitrary text, as fuzzing gives it, made of pieces of the forms looked for: what
        // is found is in order, apart, and starts in `from..until`.
        let pieces = [
            "0", "1", "4111", "613", "555-", "0123", " ", "  ", "-", ".", "/", "(", ")", "+", "@",
            "a", "AB", "example", ".com", "\u{ad}", "\u{e9}", "\u{20ac}", "December", "26", "/12/",
            "2A", "\n", "00", "#", "%",
        ];
        let mut patterns: Vec<Pattern> = PatternKind::ALL.into_iter().map(Pattern::Kind).collect();
        patterns.push(Pattern::regex(r"\d+").unwrap());
        patterns.push(Pattern::shape("## ?@").unwrap());
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..3000 {
            let count = next(24);
            let text: String = (0..count).map(|_| pieces[next(pieces.len())]).collect();
            let chars: Vec<char> = text.chars().collect();
            let (from, until) = (next(chars.len() + 3), next(chars.len() + 3));
            let found = find_patterns(&patterns, &chars, from, until);
            assert!(found.windows(2).all(|w| w[0].1 <= w[1].0), "{text:?}");
            for &(s, e) in &found {
                assert!(
                    s >= from && s < until && s < e && e <= chars.len(),
                    "{text:?}"
                );
            }
        }
    }

    #[test]
    fn long_adversarial_texts_finish() {
        let mut patterns: Vec<Pattern> = PatternKind::ALL.into_iter().map(Pattern::Kind).collect();
        patterns.push(Pattern::regex(r"\d+-\d+").unwrap());
        patterns.push(Pattern::shape("### @@").unwrap());
        let texts = [
            "1-".repeat(100_000),
            "a@a.".repeat(50_000),
            "a@".repeat(100_000),
            "4111 1111 ".repeat(20_000),
            "613 555 0123 ".repeat(15_000),
            "26/12/".repeat(35_000),
            "+1 (".repeat(50_000),
            "(0)".repeat(70_000),
            "AB 12 ".repeat(35_000),
            "1 84 12 ".repeat(25_000),
            "0".repeat(200_000),
            "1 ".repeat(100_000),
            "130 692 545 ".repeat(17_000),
            format!("{}@example.com", "a".repeat(200_000)),
            "1.".repeat(100_000),
            ". ".repeat(100_000),
            "December 2".repeat(20_000),
            "\u{ad}".repeat(200_000),
        ];
        for text in texts {
            let chars: Vec<char> = text.chars().collect();
            let found = find_patterns(&patterns, &chars, 0, chars.len());
            assert!(found.windows(2).all(|w| w[0].1 <= w[1].0));
        }
    }
}

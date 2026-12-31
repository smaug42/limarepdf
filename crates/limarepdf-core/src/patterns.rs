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
                found.extend(bounded_finds(&shape.regex, &view, from, until, |_, _| true))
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
            .flat_map(|re| bounded_finds(re, view, from, until, |_, _| true))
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
/// characters starting in `from..until`, that `keep` takes, given the find and the page's
/// text before it. A find `keep` refuses leaves the text after its first character to be
/// searched again, so a number failing its check doesn't hide one that starts inside it.
fn bounded_finds(
    re: &Regex,
    view: &View,
    from: usize,
    until: usize,
    keep: impl Fn(&str, &str) -> bool,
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
        let next = if !m.is_empty() && keep(m.as_str(), &hay[..m.start()]) {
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

/// A check of an identity number as found, by the expression it was found with, given the
/// page's text before it.
type Check = fn(&str, &str) -> bool;

/// The expressions that find identity numbers, with their boundaries, each with its check.
static IDENTITIES: LazyLock<Vec<(Regex, Check)>> = LazyLock::new(|| {
    let forms: [(&str, Check); 6] = [
        ("[0-9]{3} [0-9]{3} [0-9]{3}|[0-9]{3}-[0-9]{3}-[0-9]{3}", |s, _| {
            nine_digits(s)
        }),
        // Nine digits in a row are as often an order or account number: only after its name.
        ("[0-9]{9}", |s, before| named(before) && nine_digits(s)),
        (
            "[0-9]{3}-[0-9]{2}-[0-9]{4}|[0-9]{3} [0-9]{2} [0-9]{4}",
            |s, _| social_security(s),
        ),
        ("[0-9]{2} [0-9]{3} [0-9]{3} [0-9]{3}|[0-9]{11}", |s, _| {
            tax_id(s)
        }),
        (
            "[A-Za-z]{2} ?[0-9]{2} ?[0-9]{2} ?[0-9]{2} ?[A-Da-d]",
            |s, _| insurance(s),
        ),
        (
            "[12] ?[0-9]{2} ?[0-9]{2} ?(?:(?:[0-9]{2}|2[ABab]) ?[0-9]{3}|[0-9]{3} ?[0-9]{2}) ?[0-9]{3} ?[0-9]{2}",
            |s, _| nir(s),
        ),
    ];
    forms
        .into_iter()
        .filter_map(|(core, check)| Some((Regex::new(&bounded(core)).ok()?, check)))
        .collect()
});

/// How far back from a number its name is looked for, in characters: a long name and a
/// mark between them fit.
const NAMED_WITHIN: usize = 40;

/// The names of the nine-digit numbers, each with a mark or none after it, then the number:
/// Canada's social insurance number in English and French, Australia's tax file number.
static NAMES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let names = [
        r"\bS\.?I\.?N\.?",
        r"\bNAS\b",
        r"\bTFN\b",
        r"\bsocial insurance (?:number|no\.?)",
        r"\bnum[ée]ro d['’]assurance sociale",
        r"\btax file (?:number|no\.?)",
    ];
    let mark = r"(?:[:#]|\bno\.|n°)";
    Regex::new(&format!(r"(?i)(?:{})\s*{mark}?\s*\z", names.join("|"))).ok()
});

/// Whether `before`, a page's text before a number, ends with the number's name ([`NAMES`]):
/// "SIN: ", "NAS n° ", "Tax file number ".
fn named(before: &str) -> bool {
    let start = (before.char_indices().rev())
        .nth(NAMED_WITHIN - 1)
        .map_or(0, |(i, _)| i);
    let near = &before[start..];
    NAMES.as_ref().is_some_and(|re| re.is_match(near))
}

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
mod tests;

//! Fuzzed bytes as patterns and the text they are looked for in (#254), as search looks for
//! them in a page's text. The first byte picks the built-in kinds (its low five bits), and
//! whether the bytes up to the first zero byte are a shape (bit 5) or a regular expression
//! (bit 6) of your own as well; the rest is the text. With bit 7, the matches are looked for
//! in its middle only, as a page's are with the start of the next page's text after it.
//! Every match must be in the text, start where it was looked for, and come after the one
//! before it without overlapping it.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::patterns::find_patterns;
use limarepdf_core::{Pattern, PatternKind};
use std::cell::RefCell;

/// The most shapes and expressions kept once made.
const KEPT: usize = 256;

thread_local! {
    /// Shapes and expressions made, by whether each is an expression and its source: making
    /// one takes far longer than looking for it, and the fuzzer changes the text far more
    /// often than the source.
    static MADE: RefCell<Vec<(bool, String, Option<Pattern>)>> = const { RefCell::new(Vec::new()) };
}

/// The shape, or with `regex` the expression, made from `source`, if it can be.
fn made(regex: bool, source: &str) -> Option<Pattern> {
    MADE.with_borrow_mut(|kept| {
        if let Some((_, _, p)) = kept.iter().find(|(r, s, _)| *r == regex && s == source) {
            return p.clone();
        }
        let p = match regex {
            true => Pattern::regex(source).ok(),
            false => Pattern::shape(source).ok(),
        };
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((regex, source.to_string(), p.clone()));
        p
    })
}

fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else {
        return;
    };
    let (source, text) = match rest.iter().position(|&b| b == 0) {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (&rest[..0], rest),
    };
    let mut patterns: Vec<Pattern> = (PatternKind::ALL.iter().enumerate())
        .filter(|(i, _)| pick & (1 << i) != 0)
        .map(|(_, &k)| Pattern::Kind(k))
        .collect();
    let source = String::from_utf8_lossy(source);
    if pick & 0x20 != 0 {
        patterns.extend(made(false, &source));
    }
    if pick & 0x40 != 0 {
        patterns.extend(made(true, &source));
    }
    let text: Vec<char> = String::from_utf8_lossy(text).chars().collect();
    let n = text.len();
    let (from, until) = match pick & 0x80 != 0 {
        true => (n / 3, n - n / 4),
        false => (0, n),
    };
    let found = find_patterns(&patterns, &text, from, until);
    let mut end = from;
    for &(start, stop) in &found {
        let fits = end <= start && start < stop && start < until && stop <= n;
        assert!(
            fits,
            "{found:?} in {n} characters from {from} until {until}"
        );
        end = stop;
    }
});

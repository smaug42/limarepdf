//! Cleaning text from a file before it is shown, so a link, title or comment can't hide
//! what it is: bidi controls (which can make `moc.evil` read as `live.com`), invisible
//! characters and control characters are removed, and long text is shortened. Also the
//! app's own times, in local time.

/// Characters that change how text around them is ordered or that show nothing: bidi
/// embeddings, overrides, isolates and marks, plus zero-width spaces and the byte order
/// mark. The zero-width joiner stays, as emoji need it.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// `s` as one line for a label, title or dialog: invisible characters removed, line breaks
/// and other control characters turned into spaces (runs of them into one), trimmed, and
/// cut to `max` characters with "…" when longer.
pub fn display_line(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max.saturating_mul(4)));
    let mut space = false;
    for c in s.chars().filter(|&c| !invisible(c)) {
        if c.is_control() || c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    shorten(out, max)
}

/// `s` as [`display_line`] shows it, but cut in its middle when longer than `max` characters,
/// so both its ends stay: a sentence naming a long name keeps what it says of it.
pub(crate) fn display_ends(s: &str, max: usize) -> String {
    let s = display_line(s, usize::MAX);
    let n = s.chars().count();
    if n <= max {
        return s;
    }
    let start = max / 2;
    let end = max.saturating_sub(start + 1);
    let first: String = s.chars().take(start).collect();
    let last: String = s.chars().skip(n - end).collect();
    format!("{}…{}", first.trim_end(), last.trim_start())
}

/// `s` as text that may run over several lines, such as a comment: like [`display_line`],
/// but line breaks are kept (`\r\n` and `\r` become `\n`) and tabs stay.
pub fn display_text(s: &str, max: usize) -> String {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let out: String = s
        .chars()
        .filter(|&c| !invisible(c) && (!c.is_control() || c == '\n' || c == '\t'))
        .collect();
    shorten(out.trim().to_string(), max)
}

/// Names from a file in quotes, each as [`display_line`] shows it: `"A"`, `"A" and "B"`,
/// `"A", "B" and "C"`; after four, `"A", "B", "C", "D" and 3 more`.
pub fn quoted_list(names: &[String]) -> String {
    const SHOWN: usize = 4;
    let q: Vec<String> = names
        .iter()
        .take(SHOWN)
        .map(|n| format!("\"{}\"", display_line(n, 60)))
        .collect();
    match q.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        _ if names.len() > SHOWN => format!("{} and {} more", q.join(", "), names.len() - SHOWN),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// "A", "A and B", "A, B and C"; after four, "A, B, C, D and 3 more".
pub fn short_list(items: &[&str]) -> String {
    const SHOWN: usize = 4;
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        _ if items.len() > SHOWN => {
            let more = items.len() - SHOWN;
            format!("{} and {more} more", items[..SHOWN].join(", "))
        }
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn shorten(s: String, max: usize) -> String {
    match s.char_indices().nth(max.saturating_sub(1)) {
        Some((i, _)) if s[i..].chars().nth(1).is_some() => format!("{}…", s[..i].trim_end()),
        _ => s,
    }
}

/// `t` in this computer's time zone, as 2026-10-19 14:23 (the app's own times, such as when
/// a recovery copy was made).
pub fn local_time(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

/// The date of `t` in this computer's time zone, as 2026-10-19.
pub fn local_date(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t)
        .format("%Y-%m-%d")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_bidi_and_controls() {
        assert_eq!(
            display_line("https://\u{202E}moc.live\u{202C}", 100),
            "https://moc.live"
        );
        assert_eq!(display_line("  a\n\r\tb\u{0}c  ", 100), "a b c");
        assert_eq!(display_line("x\u{200B}y\u{FEFF}", 100), "xy");
        assert_eq!(display_text("a\r\n\u{2067}b\u{7}\n\tc", 100), "a\nb\n\tc");
    }

    #[test]
    fn shortens() {
        assert_eq!(display_line("abcdef", 6), "abcdef");
        assert_eq!(display_line("abcdefg", 6), "abcde…");
        assert_eq!(display_line("ééééééé", 3), "éé…");
        assert_eq!(display_line("", 3), "");
    }

    #[test]
    fn shortens_in_the_middle() {
        assert_eq!(display_ends("abcdefghij", 10), "abcdefghij");
        assert_eq!(display_ends("abcdefghij", 5), "ab…ij");
        assert_eq!(display_ends("\"aaaa\u{1b}[31m\" isn't", 9), "\"aaa…sn't");
        let long = format!("\"{}\" isn't a field of this form", "a".repeat(1000));
        let shown = display_ends(&long, 300);
        assert_eq!(shown.chars().count(), 300);
        assert!(
            shown.ends_with("aaa\" isn't a field of this form"),
            "{shown}"
        );
    }

    #[test]
    fn lists_names() {
        let names = |n: &[&str]| -> Vec<String> { n.iter().map(|s| s.to_string()).collect() };
        assert_eq!(quoted_list(&[]), "");
        assert_eq!(quoted_list(&names(&["a\nb"])), "\"a b\"");
        assert_eq!(
            quoted_list(&names(&["a", "b", "c"])),
            "\"a\", \"b\" and \"c\""
        );
        assert_eq!(
            quoted_list(&names(&["a", "b", "c", "d", "e", "f"])),
            "\"a\", \"b\", \"c\", \"d\" and 2 more"
        );
    }
}

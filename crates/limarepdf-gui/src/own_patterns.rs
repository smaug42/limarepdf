//! Patterns of your own for Search to find (#254), listed after the built-in kinds (phone
//! numbers, email addresses, card numbers, dates and identity numbers): shapes, `#` a digit,
//! `@` a letter and `?` either, or regular expressions. Each has a name, and they are kept
//! in the settings.

use crate::dialogs::{self, Btn, Outcome, Shell};
use crate::theme;
use eframe::egui;
use limarepdf_core::Pattern;

/// The most patterns of your own, and the longest name and pattern one can have.
pub const MAX_PATTERNS: usize = 50;
pub const MAX_NAME: usize = 60;
pub const MAX_SOURCE: usize = 500;

/// A pattern of your own: its name, as Search lists it, and the pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnPattern {
    pub name: String,
    pub pattern: Pattern,
}

impl OwnPattern {
    /// Its settings line: `shape` or `regex`, its name and the pattern as written, apart by
    /// tabs, which neither can hold.
    pub fn line(&self) -> String {
        let kind = match self.pattern {
            Pattern::Regex(_) => "regex",
            _ => "shape",
        };
        format!("{kind}\t{}\t{}", self.name, self.pattern.source())
    }

    /// The pattern a settings line holds ([`OwnPattern::line`]), if it can be made.
    pub fn read(line: &str) -> Option<OwnPattern> {
        let (kind, rest) = line.split_once('\t')?;
        let (name, source) = rest.split_once('\t')?;
        let (name, pattern) = made(name, source, kind == "regex").ok()?;
        matches!(kind, "shape" | "regex").then_some(OwnPattern { name, pattern })
    }
}

/// The pattern named `name` that `source` is, a regular expression when `regex`, else a
/// shape; or why it can't be made.
fn made(name: &str, source: &str, regex: bool) -> Result<(String, Pattern), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the pattern a name.".into());
    }
    if name.chars().any(char::is_control) || source.chars().any(char::is_control) {
        return Err("A pattern can't hold tabs or line breaks.".into());
    }
    if name.chars().count() > MAX_NAME || source.chars().count() > MAX_SOURCE {
        return Err("That is too long.".into());
    }
    let pattern = match regex {
        true => Pattern::regex(source),
        false => Pattern::shape(source),
    };
    let pattern = pattern.map_err(|e| {
        let why = e.to_string();
        let mut c = why.chars();
        let first = c.next().map(|f| f.to_uppercase().collect::<String>());
        format!("{}{}.", first.unwrap_or_default(), c.as_str())
    })?;
    Ok((name.to_string(), pattern))
}

/// The Add a pattern window's fields: the name, the pattern as typed, and whether it is a
/// regular expression rather than a shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatternAsk {
    pub name: String,
    pub source: String,
    pub regex: bool,
}

impl PatternAsk {
    /// The pattern as typed, if it can be made.
    pub fn made(&self) -> Option<OwnPattern> {
        let (name, pattern) = made(&self.name, &self.source, self.regex).ok()?;
        Some(OwnPattern { name, pattern })
    }
}

/// The Add a pattern window (#254): a name and a shape, or a regular expression with its
/// tick, said wrong as it is typed. `taken`: the names of your own patterns, which a new one
/// can't have. Applied only once the pattern can be made ([`PatternAsk::made`]).
pub fn ask(ctx: &egui::Context, a: &mut PatternAsk, taken: &[String]) -> Outcome {
    let made = made(&a.name, &a.source, a.regex);
    let why = match &made {
        _ if a.source.trim().is_empty() => None,
        Ok((name, _)) if taken.contains(name) => Some("You have a pattern of that name.".into()),
        Ok(_) => None,
        Err(why) => Some(why.clone()),
    };
    let ready = made.is_ok() && why.is_none();
    let untouched = *a == PatternAsk::default();
    let shell = Shell::new("Add a pattern").width(480.0).esc(untouched);
    let add = Btn::primary("Add").enabled(ready);
    let out = dialogs::modal(ctx, shell, add, true, |ui| {
        ui.add(
            egui::Label::new(
                "Search finds text of this pattern with the built-in kinds. In a shape, # is a \
                 digit, @ a letter and ? either; a space is one or more spaces; \\ before one \
                 of them is that character itself. ##-@@@ finds 12-abc.",
            )
            .wrap(),
        );
        ui.add_space(dialogs::GAP / 2.0);
        dialogs::field(ui, "Name", |ui| {
            let edit = egui::TextEdit::singleline(&mut a.name)
                .char_limit(MAX_NAME)
                .hint_text("Case number")
                .desired_width(f32::INFINITY);
            ui.add(theme::field(edit))
        });
        ui.add_space(dialogs::GAP / 2.0);
        let label = match a.regex {
            true => "Regular expression",
            false => "Shape",
        };
        let hint = match a.regex {
            true => r"[A-Z]{2}\d{6}",
            false => "@@-######",
        };
        let r = dialogs::field(ui, label, |ui| {
            let edit = egui::TextEdit::singleline(&mut a.source)
                .char_limit(MAX_SOURCE)
                .font(egui::TextStyle::Monospace)
                .hint_text(hint)
                .desired_width(f32::INFINITY);
            ui.add(theme::field(edit))
        });
        let tick = ui.checkbox(&mut a.regex, "Regular expression");
        tick.on_hover_text(
            "Matched as written, in the regex crate's syntax: case matters unless it starts \
             with (?i).",
        );
        if let Some(why) = &why {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready
    });
    match out {
        Outcome::Apply if !ready => Outcome::Open,
        out => out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pattern's line reads back as it was; lines that can't be made read as none.
    #[test]
    fn patterns_are_kept_as_lines() {
        for (name, source, regex) in [("Plate", "@@-####", false), ("Case", r"C-\d{4}", true)] {
            let (name, pattern) = made(name, source, regex).unwrap();
            let p = OwnPattern { name, pattern };
            assert_eq!(OwnPattern::read(&p.line()), Some(p));
        }
        let wrong = ["shape\tNo wild\tabc", "regex\tEmpty\ta*", "other\tX\t##"];
        for line in wrong.into_iter().chain(["shape\t\t##"]) {
            assert!(OwnPattern::read(line).is_none(), "{line}");
        }
    }

    /// What is wrong is said as a sentence.
    #[test]
    fn what_is_wrong_is_said() {
        let why = |name, source, regex| made(name, source, regex).unwrap_err();
        assert_eq!(why("", "##", false), "Give the pattern a name.");
        let wild = why("X", "abc", false);
        assert_eq!(wild, "A shape needs at least one #, @ or ?.");
        let unread = why("X", "(abc", true);
        let said = unread.starts_with("The expression can't be read");
        assert!(said, "{unread}");
        assert!(made("X", "a\tb", true).is_err());
    }
}

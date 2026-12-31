//! Redaction codes (#253): the exemption a redacted area falls under, written over it once
//! applied, as access-to-information releases show them. Four lists come built in, checked
//! against the laws' official texts on 2026-12-26: the U.S. Freedom of Information Act's
//! and Privacy Act's exemptions, written as Acrobat's two built-in sets write them
//! (`(b)(6)`), and the exemptions and exclusions of Canada's Access to Information Act and
//! Privacy Act, at the level the Treasury Board's reporting forms cite them (`19(1)`).
//! Lists of your own are kept in the settings; a built-in list can't be changed, but it can
//! be copied into one of your own.

use crate::dialogs::{self, Btn, Outcome, Shell};
use crate::theme;
use eframe::egui;

/// A list of redaction codes: its name and its codes, each with what it covers (empty for
/// one of your own).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodeList {
    pub name: String,
    pub codes: Vec<(String, String)>,
}

/// Most lists of your own, and most codes in one: far more than any law has.
pub const MAX_LISTS: usize = 50;
pub const MAX_CODES: usize = 500;

/// The built-in lists, in the order the Codes menu shows them.
pub fn built_in() -> Vec<CodeList> {
    BUILT_IN
        .iter()
        .map(|(name, codes)| CodeList {
            name: name.to_string(),
            codes: (codes.iter())
                .map(|(c, about)| (c.to_string(), about.to_string()))
                .collect(),
        })
        .collect()
}

/// The built-in lists' names and codes, each with what it covers.
const BUILT_IN: [(&str, &[(&str, &str)]); 4] = [
    ("U.S. FOIA", US_FOIA),
    ("U.S. Privacy Act", US_PRIVACY),
    ("Canada: Access to Information Act", CA_ACCESS),
    ("Canada: Privacy Act", CA_PRIVACY),
];

/// 5 U.S.C. § 552(b).
#[rustfmt::skip]
const US_FOIA: &[(&str, &str)] = &[
    ("(b)(1)", "Classified: national defence or foreign policy"),
    ("(b)(2)", "Internal personnel rules and practices"),
    ("(b)(3)", "Exempted by another statute"),
    ("(b)(4)", "Trade secrets, confidential business information"),
    ("(b)(5)", "Privileged inter- or intra-agency records"),
    ("(b)(6)", "Personal privacy"),
    ("(b)(7)(A)", "Interference with enforcement proceedings"),
    ("(b)(7)(B)", "Fair trial or impartial adjudication"),
    ("(b)(7)(C)", "Personal privacy (law enforcement)"),
    ("(b)(7)(D)", "Confidential source"),
    ("(b)(7)(E)", "Law enforcement techniques and procedures"),
    ("(b)(7)(F)", "Life or physical safety"),
    ("(b)(8)", "Financial institution supervision reports"),
    ("(b)(9)", "Geological and geophysical data on wells"),
];

/// 5 U.S.C. § 552a.
#[rustfmt::skip]
const US_PRIVACY: &[(&str, &str)] = &[
    ("(d)(5)", "Prepared for a civil action"),
    ("(j)(1)", "Central Intelligence Agency records"),
    ("(j)(2)", "Criminal law enforcement records"),
    ("(k)(1)", "Classified information"),
    ("(k)(2)", "Law enforcement investigatory material"),
    ("(k)(3)", "Presidential protective services"),
    ("(k)(4)", "Statistical records only"),
    ("(k)(5)", "Suitability investigation: confidential source"),
    ("(k)(6)", "Testing or examination material"),
    ("(k)(7)", "Military promotion evaluation: confidential source"),
];

/// The Access to Information Act, R.S.C., 1985, c. A-1, as the Treasury Board's form
/// TBS/SCT 350-62 cites it.
#[rustfmt::skip]
const CA_ACCESS: &[(&str, &str)] = &[
    ("13(1)(a)", "Confidence: foreign government"),
    ("13(1)(b)", "Confidence: international organization"),
    ("13(1)(c)", "Confidence: provincial government"),
    ("13(1)(d)", "Confidence: municipal or regional government"),
    ("13(1)(e)", "Confidence: Aboriginal government"),
    ("14", "Federal-provincial affairs"),
    ("14(a)", "Federal-provincial consultations or deliberations"),
    ("14(b)", "Federal-provincial strategy or tactics"),
    ("15(1)", "International affairs and defence"),
    ("15(1) - I.A.", "International affairs"),
    ("15(1) - Def.", "Defence of Canada or allies"),
    ("15(1) - S.A.", "Subversive or hostile activities"),
    ("16(1)(a)(i)", "Investigative body: crime"),
    ("16(1)(a)(ii)", "Investigative body: law enforcement"),
    ("16(1)(a)(iii)", "Investigative body: security threats"),
    ("16(1)(b)", "Investigative techniques or plans"),
    ("16(1)(c)", "Injury to law enforcement or investigations"),
    ("16(1)(d)", "Security of penal institutions"),
    ("16(2)", "Could facilitate an offence"),
    ("16(2)(a)", "Criminal methods or techniques"),
    ("16(2)(b)", "Technical information on weapons"),
    ("16(2)(c)", "Vulnerability of buildings or systems"),
    ("16(3)", "RCMP provincial or municipal policing"),
    ("16.1(1)(a)", "Auditor General investigation or audit"),
    ("16.1(1)(b)", "Official Languages Commissioner investigation"),
    ("16.1(1)(c)", "Information Commissioner investigation"),
    ("16.1(1)(d)", "Privacy Commissioner investigation"),
    ("16.2(1)", "Commissioner of Lobbying investigation"),
    ("16.3", "Canada Elections Act investigation"),
    ("16.4(1)(a)", "Integrity Commissioner investigation"),
    ("16.4(1)(b)", "Reprisal complaint conciliation"),
    ("16.5", "Public servant wrongdoing disclosure"),
    ("16.6", "National security committee secretariat"),
    ("17", "Safety of individuals"),
    ("18(a)", "Government trade secrets or valuable information"),
    ("18(b)", "Government competitive position or negotiations"),
    ("18(c)", "Government researcher's publication priority"),
    ("18(d)", "Government financial or economic interests"),
    ("18.1(1)(a)", "Canada Post business information"),
    ("18.1(1)(b)", "Export Development Canada business information"),
    ("18.1(1)(c)", "Public Sector Pension Board business information"),
    ("18.1(1)(d)", "VIA Rail business information"),
    ("19(1)", "Personal information"),
    ("20(1)(a)", "Third-party trade secrets"),
    ("20(1)(b)", "Confidential third-party business information"),
    ("20(1)(b.1)", "Third-party emergency management vulnerabilities"),
    ("20(1)(c)", "Third-party financial loss or competitive harm"),
    ("20(1)(d)", "Third-party contractual or other negotiations"),
    ("20.1", "Public Sector Pension Board: investment advice"),
    ("20.2", "CPP Investment Board: investment advice"),
    ("20.4", "National Arts Centre: artists, donors"),
    ("21(1)(a)", "Advice or recommendations"),
    ("21(1)(b)", "Consultations or deliberations"),
    ("21(1)(c)", "Negotiation positions or plans"),
    ("21(1)(d)", "Personnel or administrative plans"),
    ("22", "Testing or audit procedures"),
    ("22.1(1)", "Internal audit drafts and working papers"),
    ("23", "Solicitor-client or litigation privilege"),
    ("23.1", "Patent or trademark agent privilege"),
    ("24(1)", "Prohibited by statute (Schedule II)"),
    ("26", "To be published within 90 days"),
    ("68(a)", "Published or purchasable material"),
    ("68(b)", "Library or museum reference material"),
    ("68(c)", "Material deposited in archives or museums"),
    ("68.1", "CBC journalistic, creative or programming"),
    ("68.2", "Atomic Energy of Canada Limited"),
    ("69(1)", "Cabinet confidence"),
    ("69(1)(a)", "Cabinet confidence: memorandum to Cabinet"),
    ("69(1)(b)", "Cabinet confidence: discussion paper"),
    ("69(1)(c)", "Cabinet confidence: agenda or decisions"),
    ("69(1)(d)", "Cabinet confidence: ministers' communications"),
    ("69(1)(e)", "Cabinet confidence: ministerial briefing"),
    ("69(1)(f)", "Cabinet confidence: draft legislation"),
    ("69(1)(g) re (a)", "About a memorandum to Cabinet"),
    ("69(1)(g) re (b)", "About a Cabinet discussion paper"),
    ("69(1)(g) re (c)", "About Cabinet agendas or decisions"),
    ("69(1)(g) re (d)", "About ministers' communications"),
    ("69(1)(g) re (e)", "About a ministerial briefing"),
    ("69(1)(g) re (f)", "About draft legislation"),
    ("69.1(1)", "Canada Evidence Act certificate"),
];

/// The Privacy Act, R.S.C., 1985, c. P-21, as the Treasury Board's form TBS/SCT 350-63
/// cites it, and the Act's 19(1)(e.1) and (g), which the form lacks.
#[rustfmt::skip]
const CA_PRIVACY: &[(&str, &str)] = &[
    ("18(2)", "Exempt personal information bank"),
    ("19(1)(a)", "Confidence: foreign government"),
    ("19(1)(b)", "Confidence: international organization"),
    ("19(1)(c)", "Confidence: provincial government"),
    ("19(1)(d)", "Confidence: municipal or regional government"),
    ("19(1)(e)", "Confidence: Westbank First Nation council"),
    ("19(1)(e.1)", "Confidence: Whitecap Dakota Government"),
    ("19(1)(f)", "Confidence: First Nation (B.C. education)"),
    ("19(1)(g)", "Confidence: Anishinabek Nation governments"),
    ("20", "Federal-provincial affairs"),
    ("21", "International affairs and defence"),
    ("22(1)(a)(i)", "Investigative body: crime"),
    ("22(1)(a)(ii)", "Investigative body: law enforcement"),
    ("22(1)(a)(iii)", "Investigative body: security threats"),
    ("22(1)(b)", "Injury to law enforcement or investigations"),
    ("22(1)(c)", "Security of penal institutions"),
    ("22(2)", "RCMP provincial or municipal policing"),
    ("22.1", "Privacy Commissioner investigation or audit"),
    ("22.2", "Integrity Commissioner investigation"),
    ("22.3", "Public servant wrongdoing disclosure"),
    ("22.4", "National security committee secretariat"),
    ("23(a)", "Security clearance source: federal"),
    ("23(b)", "Security clearance source: provincial or foreign"),
    ("24(a)", "Sentenced person: release program disruption"),
    ("24(b)", "Sentenced person: confidential information"),
    ("25", "Safety of individuals"),
    ("26", "Another individual's personal information"),
    ("27", "Solicitor-client or litigation privilege"),
    ("27.1", "Patent or trademark agent privilege"),
    ("28", "Health information against requester's interest"),
    ("69(1)(a)", "Library or museum reference material"),
    ("69(1)(b)", "Material deposited in archives or museums"),
    ("69.1", "CBC journalistic, artistic or literary"),
    ("70(1)", "Cabinet confidence"),
    ("70(1)(a)", "Cabinet confidence: memorandum to Cabinet"),
    ("70(1)(b)", "Cabinet confidence: discussion paper"),
    ("70(1)(c)", "Cabinet confidence: agenda or decisions"),
    ("70(1)(d)", "Cabinet confidence: ministers' communications"),
    ("70(1)(e)", "Cabinet confidence: ministerial briefing"),
    ("70(1)(f)", "Cabinet confidence: draft legislation"),
    ("70.1", "Canada Evidence Act certificate"),
];

/// The codes ticked in overlay text `text`, which joins them with ", ", as the Codes menu
/// writes it.
pub fn ticked(text: &str) -> Vec<&str> {
    let codes = text.split(", ").map(str::trim);
    codes.filter(|c| !c.is_empty()).collect()
}

/// Overlay text `text` with `code` ticked (added after the others) or not (taken out).
pub fn tick(text: &str, code: &str, on: bool) -> String {
    let mut codes = ticked(text);
    codes.retain(|c| *c != code);
    if on {
        codes.push(code);
    }
    codes.join(", ")
}

/// The longest name a list of your own can have, and the longest code: a code is written
/// over an area whole, so it is kept to what overlay text can hold.
pub const MAX_NAME: usize = 100;
pub const MAX_CODE: usize = 60;

/// The Redaction codes window's state: the lists of your own as edited, the one chosen, and
/// its codes as typed, one a line; and the lists as they were, so that Esc doesn't lose
/// what was changed.
#[derive(Clone, Debug, PartialEq)]
pub struct CodesEdit {
    lists: Vec<CodeList>,
    was: Vec<CodeList>,
    chosen: usize,
    typed: String,
}

impl CodesEdit {
    pub fn new(lists: &[CodeList]) -> Self {
        let mut e = CodesEdit {
            lists: lists.to_vec(),
            was: lists.to_vec(),
            chosen: 0,
            typed: String::new(),
        };
        e.choose(0);
        e
    }

    /// Chooses list `i`, its codes to be typed.
    fn choose(&mut self, i: usize) {
        self.chosen = i;
        let codes = self.lists.get(i).map(|l| &l.codes[..]).unwrap_or_default();
        let lines: Vec<&str> = codes.iter().map(|(c, _)| c.as_str()).collect();
        self.typed = lines.join("\n");
    }

    /// Takes the codes typed into the chosen list: each line one, trimmed, empty lines and
    /// repeats left out, at most [`MAX_CODES`] of [`MAX_CODE`] characters. A code kept keeps
    /// what it covers.
    fn take_typed(&mut self) {
        let Some(l) = self.lists.get_mut(self.chosen) else {
            return;
        };
        let mut codes: Vec<(String, String)> = Vec::new();
        for line in self.typed.lines() {
            let code: String = line.trim().chars().filter(|c| !c.is_control()).collect();
            let code: String = code.chars().take(MAX_CODE).collect();
            if code.is_empty() || codes.iter().any(|(c, _)| *c == code) {
                continue;
            }
            let about = l.codes.iter().find(|(c, _)| *c == code);
            let about = about.map(|(_, a)| a.clone()).unwrap_or_default();
            codes.push((code, about));
        }
        codes.truncate(MAX_CODES);
        l.codes = codes;
    }

    /// Adds `list` after the others and chooses it, named apart from them.
    fn add(&mut self, mut list: CodeList) {
        self.take_typed();
        let base = list.name.clone();
        let mut n = 1;
        while self.lists.iter().any(|l| l.name == list.name) {
            n += 1;
            list.name = format!("{base} {n}");
        }
        self.lists.push(list);
        self.choose(self.lists.len() - 1);
    }

    /// The lists as they are kept: the codes typed taken in, those without a name named.
    pub fn finished(mut self) -> Vec<CodeList> {
        self.take_typed();
        for (i, l) in self.lists.iter_mut().enumerate() {
            l.name = l.name.trim().chars().take(MAX_NAME).collect();
            if l.name.is_empty() {
                l.name = format!("Codes {}", i + 1);
            }
        }
        self.lists
    }
}

/// The Redaction codes window (#253): lists of codes of your own, which the Codes menu offers
/// after the built-in ones. A new list starts empty or as a copy of a built-in one.
pub fn window(ctx: &egui::Context, e: &mut CodesEdit) -> Outcome {
    let changed = {
        let mut now = e.clone();
        now.take_typed();
        now.lists != e.was
    };
    let shell = Shell::new("Redaction codes").width(520.0).esc(!changed);
    dialogs::modal(ctx, shell, Btn::primary("Save"), true, |ui| {
        ui.add(
            egui::Label::new(
                "The Codes menu of redaction marks offers these lists after the built-in ones. \
                 Each code is written over the area as it is typed here.",
            )
            .wrap(),
        );
        ui.add_space(dialogs::GAP / 2.0);
        ui.horizontal(|ui| {
            let room = e.lists.len() < MAX_LISTS;
            let new = ui.add_enabled(room, egui::Button::new("New list"));
            if new.clicked() {
                e.add(CodeList {
                    name: "My codes".into(),
                    codes: Vec::new(),
                });
            }
            ui.add_enabled_ui(room, |ui| {
                theme::menu_button(ui, "Copy a built-in list", |ui| {
                    for l in built_in() {
                        if ui.button(&l.name).clicked() {
                            e.add(l);
                            ui.close();
                        }
                    }
                });
            });
            let any = !e.lists.is_empty();
            let delete = ui.add_enabled(any, egui::Button::new("Delete list"));
            if delete.clicked() {
                e.lists.remove(e.chosen);
                e.choose(e.chosen.min(e.lists.len().saturating_sub(1)));
            }
        });
        ui.add_space(dialogs::GAP / 2.0);
        if e.lists.is_empty() {
            ui.weak("No lists of your own yet.");
            return false;
        }
        let names: Vec<String> = e.lists.iter().map(|l| l.name.clone()).collect();
        let mut pick = e.chosen;
        let r = egui::ComboBox::from_id_salt("code list")
            .width(ui.available_width())
            .selected_text(&names[e.chosen])
            .show_index(ui, &mut pick, names.len(), |i| &names[i]);
        dialogs::set_name(&r, "List");
        if pick != e.chosen {
            e.take_typed();
            e.choose(pick);
        }
        ui.add_space(dialogs::GAP / 2.0);
        let name = &mut e.lists[e.chosen].name;
        dialogs::field(ui, "Name", |ui| {
            let edit = egui::TextEdit::singleline(name)
                .char_limit(MAX_NAME)
                .desired_width(f32::INFINITY);
            ui.add(theme::field(edit))
        });
        ui.add_space(dialogs::GAP / 2.0);
        dialogs::field(ui, "Codes, one a line", |ui| {
            let edit = egui::TextEdit::multiline(&mut e.typed)
                .desired_rows(10)
                .desired_width(f32::INFINITY);
            let scroll = egui::ScrollArea::vertical().max_height(240.0);
            scroll.show(ui, |ui| ui.add(theme::field(edit))).inner
        });
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in lists hold the counts checked, each code once in its list, each code
    /// and what it covers short enough to show.
    #[test]
    fn built_in_lists_are_as_checked() {
        let counts: Vec<usize> = built_in().iter().map(|l| l.codes.len()).collect();
        assert_eq!(counts, [14, 10, 80, 41]);
        for l in built_in() {
            let mut seen = std::collections::HashSet::new();
            for (c, about) in &l.codes {
                assert!(seen.insert(c.clone()), "{} lists {c} twice", l.name);
                let shown = c.len() <= 20 && !about.is_empty() && about.len() <= 60;
                assert!(shown, "{c}");
            }
        }
    }

    /// Ticking a code adds it after the others; unticking takes it out, wherever it is.
    #[test]
    fn codes_tick_on_and_off() {
        let t = tick("", "(b)(6)", true);
        let t = tick(&t, "(b)(7)(C)", true);
        assert_eq!(t, "(b)(6), (b)(7)(C)");
        assert_eq!(ticked(&t), ["(b)(6)", "(b)(7)(C)"]);
        assert_eq!(tick(&t, "(b)(6)", false), "(b)(7)(C)");
        assert_eq!(tick("REDACTED", "19(1)", true), "REDACTED, 19(1)");
    }

    /// Codes typed one a line are kept trimmed, once each, without empty lines; a copied
    /// list's codes keep what they cover; lists are named apart, and named when left
    /// unnamed.
    #[test]
    fn lists_are_kept_as_typed() {
        let mut e = CodesEdit::new(&[]);
        e.add(built_in().remove(0));
        e.typed = " (b)(6) \n\n(b)(6)\nMine\n".into();
        e.add(CodeList {
            name: "U.S. FOIA".into(),
            codes: Vec::new(),
        });
        e.lists[1].name = "  ".into();
        let lists = e.finished();
        assert_eq!(lists[0].name, "U.S. FOIA");
        let codes: Vec<&str> = lists[0].codes.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(codes, ["(b)(6)", "Mine"]);
        assert_eq!(lists[0].codes[0].1, "Personal privacy");
        assert!(lists[0].codes[1].1.is_empty());
        assert_eq!(lists[1].name, "Codes 2");
    }
}

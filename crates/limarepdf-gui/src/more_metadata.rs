//! More metadata (#255, Q1 A): the fields of the document's XMP metadata that the
//! inspector's Properties doesn't show. First the description's, as Acrobat's Additional
//! Metadata has them: the author's title, the description's writer and the copyright; then
//! every other field, by its group, each changed or removed (a structure, such as the
//! document's history, is kept as written, only removed), and fields added. A template
//! holds what documents share (Q2 A): saved from this document, or put on it. OK keeps the
//! dialog's changes as one undo step.

use crate::dialogs::{self, Btn, Outcome, Shell};
use crate::theme;
use eframe::egui;
use limarepdf_core::display_line;
use limarepdf_core::metadata::{self as md, Field, Metadata, Template};
use std::collections::HashMap;

/// The description's fields, shown first: each one's label, namespace and name.
const DESCRIPTION: [(&str, &str, &str); 4] = [
    ("Author title", md::PHOTOSHOP, "AuthorsPosition"),
    ("Description writer", md::PHOTOSHOP, "CaptionWriter"),
    ("Copyright notice", md::DC, "rights"),
    ("Copyright info URL", md::RIGHTS, "WebStatement"),
];

/// Whether the document is copyrighted (`xmpRights:Marked`): not said, true or false.
const MARKED: (&str, &str) = (md::RIGHTS, "Marked");

/// A file the dialog asks the app to choose.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    SaveTemplate,
    ApplyTemplate,
}

/// The dialog's state.
pub struct MetaEdit {
    /// The document's metadata as the dialog opened on it, and as changed in it.
    pub was: Metadata,
    pub now: Metadata,
    /// The text of each field being typed in, by its label, so that a list's separator
    /// typed stays until its next item is.
    typed: HashMap<String, String>,
    /// The field being added: its name, `prefix:Name`, and its value.
    new_name: String,
    new_value: String,
    /// Why something asked for can't be done, shown until the next change.
    pub problem: Option<String>,
    /// What the last template applied brought, shown until the next.
    pub said: Option<String>,
    /// A file chooser to open for the dialog.
    pub want: Option<Want>,
}

impl MetaEdit {
    pub fn new(m: Metadata) -> Self {
        MetaEdit {
            was: m.clone(),
            now: m,
            typed: HashMap::new(),
            new_name: String::new(),
            new_value: String::new(),
            problem: None,
            said: None,
            want: None,
        }
    }

    pub fn changed(&self) -> bool {
        self.now != self.was
    }

    /// Whether Add a field holds something typed, not added yet.
    fn adding(&self) -> bool {
        !self.new_name.trim().is_empty() || !self.new_value.is_empty()
    }

    fn field(&self, ns: &str, name: &str) -> Option<&Field> {
        (self.now.fields.iter()).find(|f| f.ns == ns && f.name == name)
    }

    /// Sets field `ns`:`name` to show `text`, of the kind XMP gives it; empty, it goes.
    fn set(&mut self, ns: &str, name: &str, text: &str) {
        let at = (self.now.fields.iter()).position(|f| f.ns == ns && f.name == name);
        match (at, text.is_empty()) {
            (Some(i), true) => {
                self.now.fields.remove(i);
            }
            (Some(i), false) => {
                let f = &mut self.now.fields[i];
                f.value = f.value.with_shown(text);
            }
            (None, true) => {}
            (None, false) => {
                (self.now.fields).push(Field::new(ns, name, md::value_for(ns, name, text)))
            }
        }
    }

    /// Puts template `t` on the document as changed here.
    pub fn take_template(&mut self, t: &Template) {
        self.now.take_template(t);
        self.typed.clear();
        let mut brought = Vec::new();
        for (what, there) in [
            ("the author", t.author.is_some()),
            ("the subject", t.subject.is_some()),
            ("the keywords", t.keywords.is_some()),
        ] {
            if there {
                brought.push(what.to_string());
            }
        }
        let count = |n: usize, one: &str, more: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {more}"),
        };
        if !t.custom.is_empty() {
            brought.push(count(
                t.custom.len(),
                "custom property",
                "custom properties",
            ));
        }
        if !t.fields.is_empty() {
            brought.push(count(t.fields.len(), "other field", "other fields"));
        }
        self.problem = None;
        let brought: Vec<&str> = brought.iter().map(String::as_str).collect();
        self.said = Some(match brought.is_empty() {
            true => "The template holds nothing to put on the document.".into(),
            false => format!(
                "The template brought {}; OK keeps them.",
                limarepdf_core::short_list(&brought)
            ),
        });
    }

    /// Adds the field typed in, or says why it can't be.
    fn add(&mut self) {
        let key = self.new_name.trim().to_string();
        let shown = display_line(&key, 80);
        let problem = match key.split_once(':') {
            None => Some(format!(
                "Write the field's name with its prefix, such as dc:source, not \"{shown}\"."
            )),
            Some((prefix, name)) => match self.now.namespace(prefix) {
                None => {
                    let known: Vec<&str> = md::KNOWN.iter().map(|(_, p, _)| *p).collect();
                    Some(format!(
                        "LimarePDF doesn't know the prefix \"{}\": use one of {}, or one this \
                         document's fields have.",
                        display_line(prefix, 40),
                        known.join(", ")
                    ))
                }
                Some(_) if !md::valid_field_name(name) => {
                    Some(format!("\"{shown}\" can't be the name of an XMP field."))
                }
                Some(ns) if ns == md::PDFX => {
                    Some("Custom properties are added in Properties.".into())
                }
                Some(ns) if md::shown_elsewhere(&ns, name) => Some(format!(
                    "{shown} is in Properties, or set as the document is saved."
                )),
                Some(ns) if self.field(&ns, name).is_some() => {
                    Some(format!("The document has {shown} already."))
                }
                Some(_) if self.new_value.is_empty() => Some("Type the field's value.".into()),
                Some(ns) => {
                    let value = md::value_for(&ns, name, &self.new_value);
                    self.now.fields.push(Field {
                        ns,
                        prefix: prefix.to_string(),
                        name: name.to_string(),
                        value,
                    });
                    self.new_name.clear();
                    self.new_value.clear();
                    None
                }
            },
        };
        self.problem = problem;
    }
}

/// Shows the dialog: `Apply` once OK is pressed, `Open` meanwhile, with [`MetaEdit::want`]
/// set when a template's file is to be chosen. OK adds the field Add a field holds first,
/// or stays, saying why it can't be added; Esc doesn't close it while that holds anything,
/// as it doesn't once something changed.
pub fn window(ctx: &egui::Context, e: &mut MetaEdit) -> Outcome {
    let shell = (Shell::new("More metadata").width(600.0)).esc(!e.changed() && !e.adding());
    let out = dialogs::modal(ctx, shell, Btn::primary("OK"), true, |ui| {
        description_ui(ui, e);
        ui.add_space(dialogs::FIELD_GAP);
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .auto_shrink([false, true])
            .show(ui, |ui| others_ui(ui, e));
        ui.add_space(dialogs::FIELD_GAP);
        add_ui(ui, e);
        ui.add_space(dialogs::FIELD_GAP);
        ui.horizontal(|ui| {
            let hint = "An XMP file of what documents share: the author, subject, keywords, \
                        custom properties, copyright and other fields; never the title, the \
                        dates or the document's own IDs";
            if ui.button("Save as template…").on_hover_text(hint).clicked() {
                e.want = Some(Want::SaveTemplate);
            }
            let hint = "Put a template's fields on this document, in place of those of the \
                        same names; the rest stay";
            if ui.button("Apply template…").on_hover_text(hint).clicked() {
                e.want = Some(Want::ApplyTemplate);
            }
        });
        for (text, bad) in [(&e.problem, true), (&e.said, false)] {
            if let Some(t) = text {
                match bad {
                    true => ui.colored_label(ui.visuals().error_fg_color, t),
                    false => ui.label(t),
                };
            }
        }
        false
    });
    if out == Outcome::Apply && e.adding() {
        e.add();
        if e.problem.is_some() {
            return Outcome::Open;
        }
    }
    out
}

/// The description's fields and the copyright status.
fn description_ui(ui: &mut egui::Ui, e: &mut MetaEdit) {
    egui::Grid::new("more-description")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            for (label, ns, name) in DESCRIPTION {
                ui.label(label);
                match e
                    .field(ns, name)
                    .map(|f| (f.value.editable(), f.value.shown()))
                {
                    Some((false, shown)) => {
                        ui.weak(format!("{} (kept as written)", display_line(&shown, 200)));
                    }
                    was => {
                        let start = was.map(|(_, s)| s).unwrap_or_default();
                        let text = e.typed.entry(format!("{ns} {name}")).or_insert(start);
                        let edit = theme::field(egui::TextEdit::singleline(text))
                            .desired_width(f32::INFINITY);
                        let r = ui.add(edit);
                        dialogs::set_name(&r, label);
                        if r.changed() {
                            let text = text.clone();
                            e.set(ns, name, &text);
                        }
                    }
                }
                ui.end_row();
            }
            ui.label("Copyright status");
            let marked = e.field(MARKED.0, MARKED.1).map(|f| f.value.shown());
            let mut status = match marked.as_deref() {
                Some(t) if t.eq_ignore_ascii_case("true") => 1,
                Some(t) if t.eq_ignore_ascii_case("false") => 2,
                _ => 0,
            };
            let names = ["Unknown", "Copyrighted", "Public domain"];
            let before = status;
            let r = egui::ComboBox::from_id_salt("copyright-status")
                .selected_text(names[status])
                .show_index(ui, &mut status, names.len(), |i| names[i]);
            dialogs::set_name(&r, "Copyright status");
            if status != before {
                let text = ["", "True", "False"][status];
                e.set(MARKED.0, MARKED.1, text);
            }
            ui.end_row();
        });
}

/// Every other field, by group: changed as typed, removed with ×.
fn others_ui(ui: &mut egui::Ui, e: &mut MetaEdit) {
    let shown_first = |f: &Field| {
        DESCRIPTION
            .iter()
            .any(|(_, ns, name)| f.ns == *ns && f.name == *name)
            || (f.ns.as_str(), f.name.as_str()) == MARKED
    };
    let mut groups: Vec<String> = Vec::new();
    for f in e.now.fields.iter().filter(|f| !shown_first(f)) {
        if !groups.contains(&f.group()) {
            groups.push(f.group());
        }
    }
    if groups.is_empty() {
        ui.weak("The document's XMP metadata has no other fields.");
        return;
    }
    let mut remove = None;
    let mut change = None;
    for g in &groups {
        ui.strong(display_line(g, 80));
        // The value and its × in the grid's last column: a column before the last is as wide
        // as it was the frame before, which kept a field as narrow as on the first frame.
        egui::Grid::new(("more-group", g))
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                for (i, f) in e.now.fields.iter().enumerate() {
                    if &f.group() != g || shown_first(f) {
                        continue;
                    }
                    let label = f.label();
                    ui.label(display_line(&label, 80));
                    // As tall as a field from the start, so the field's middle is the row's,
                    // where its name is: a row as tall as `interact_size` grew down from there.
                    let size = egui::vec2(ui.available_width(), theme::DIALOG_CONTROL);
                    let layout = egui::Layout::left_to_right(egui::Align::Center);
                    ui.allocate_ui_with_layout(size, layout, |ui| {
                        // What the × leaves, a point short so rounding never widens the row.
                        let gap = ui.spacing().item_spacing.x;
                        let x_room = theme::icon_button_width(ui, crate::icon::X);
                        let room = (ui.available_width() - x_room - gap - 1.0).max(0.0);
                        if f.value.editable() {
                            let start = f.value.shown();
                            let text = e.typed.entry(label.clone()).or_insert(start);
                            let edit =
                                theme::field(egui::TextEdit::singleline(text)).desired_width(room);
                            let r = ui.add(edit);
                            dialogs::set_name(&r, &label);
                            if r.changed() {
                                change = Some((i, text.clone()));
                            }
                        } else {
                            let shown = display_line(&f.value.shown(), 120);
                            let kept = egui::RichText::new(format!("{shown} (kept as written)"));
                            ui.allocate_ui(egui::vec2(room, 0.0), |ui| {
                                ui.add(egui::Label::new(kept.weak()).wrap())
                            });
                        }
                        let what = format!("Remove {label}");
                        if theme::icon_button(ui, crate::icon::X, &what).clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.end_row();
                }
            });
        ui.add_space(4.0);
    }
    if let Some((i, text)) = change {
        let f = &mut e.now.fields[i];
        f.value = f.value.with_shown(&text);
    }
    if let Some(i) = remove {
        let f = e.now.fields.remove(i);
        e.typed.remove(&f.label());
    }
}

/// The row adding a field: its name and value as wide as the window leaves beside Add, at
/// most 160 and 300 points, so the row fits a narrow window.
fn add_ui(ui: &mut egui::Ui, e: &mut MetaEdit) {
    ui.label("Add a field");
    ui.horizontal(|ui| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let placeholder = egui::Color32::PLACEHOLDER;
        let galley = ui.fonts_mut(|f| f.layout_no_wrap("Add".into(), font, placeholder));
        let add = galley.size().x + 2.0 * ui.spacing().button_padding.x;
        let gaps = 2.0 * ui.spacing().item_spacing.x;
        // A point short so rounding never widens the row, as the fields' rows above.
        let room = (ui.available_width() - add - gaps - 1.0).max(0.0);
        let name_w = (room * 0.35).min(160.0);
        let name = theme::field(egui::TextEdit::singleline(&mut e.new_name))
            .hint_text("prefix:Name")
            .desired_width(name_w);
        let r = ui.add(name);
        dialogs::set_name(&r, "New field's name");
        let value = theme::field(egui::TextEdit::singleline(&mut e.new_value))
            .hint_text("Value")
            .desired_width((room - name_w).min(300.0));
        let v = ui.add(value);
        dialogs::set_name(&v, "New field's value");
        let enter = v.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button("Add").clicked() || enter {
            e.add();
        }
    });
}

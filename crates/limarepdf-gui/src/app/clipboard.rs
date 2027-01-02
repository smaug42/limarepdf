//! Copy, Cut, Paste and Duplicate: the pages (PF-48), form fields (#402) and objects (#240)
//! LimarePDF holds to paste in any tab, what it gave the system's clipboard with them and
//! knowing that again (#240's Q3), pasting on a page or where pages go, pages cut in one tab
//! taken out of it once pasted in another, the band's Copy, Cut and Paste for text being
//! typed, and what the system pastes with no text box having the keyboard.

use super::{
    objects_said, pages_named, pages_said, undrawable, xfa_pages, App, AppendForms, Asked, Dialog,
    Loaded, PagesGo,
};
use crate::dialogs as dlg;
use crate::editor::Action as EdAction;
use crate::selection::{ObjKind, Selection};
use crate::tab::Tab;
use eframe::egui;
use limarepdf_core::Pdf;
use std::collections::HashMap;
use std::sync::Arc;

/// Pages cut in one tab and pasted in another (PF-48): taken out of their own tab once
/// added to the other, as text cut in one document and pasted in another moves.
pub(super) struct CutFrom {
    tab: u64,
    /// The pages, by object, as they were cut.
    pages: Vec<(u32, u16)>,
    /// The tab's name, and its history ([`Tab::history`]) as they were copied out of it.
    name: String,
    history: (u64, usize, usize),
}

/// Pages copied to paste in any tab (PF-48): a document of them, as Extract makes, kept
/// while nothing else is copied or cut in LimarePDF.
pub(super) struct CopiedPages {
    pub(super) doc: Pdf,
    /// The name of the document they were copied from, for the questions about them.
    name: String,
    /// They come from a password-protected document.
    protected: bool,
}

/// Form fields (#402) or objects (#240) cut or copied to paste in any tab, kept while
/// nothing newer is copied or cut, in LimarePDF or another app.
pub(super) struct Held<T> {
    what: Arc<T>,
    /// The tab they were cut or copied from.
    tab: u64,
    /// For each page pasted on, by tab and page, how many times 10 points right and down
    /// the next paste there goes: each paste goes on from the last. On the page they came
    /// from 1 at first after Copy, 0 after Cut; on another 0, where they were.
    steps: HashMap<(u64, usize), usize>,
    /// They come from a password-protected document.
    protected: bool,
}

/// What LimarePDF gave the system's clipboard with what it holds to paste (pages, form
/// fields or objects): a paste of something else is of what was copied since, in another
/// app or a box being typed in, which wins, as in a word processor (#240's Q3).
pub(super) enum Gave {
    Text(String),
    Picture(Seen),
    /// A picture still being drawn ([`Loaded::PictureCopied`]), or that couldn't be: what
    /// is pasted meanwhile is LimarePDF's.
    Drawing,
}

/// A picture given the system's clipboard, as it is known again: its size and some of its
/// pixels, unpremultiplied.
pub(super) struct Seen {
    size: [usize; 2],
    pixels: Vec<(usize, [u8; 4])>,
}

impl Seen {
    /// Pixels of a picture looked at: about 32 across and 32 down.
    const ACROSS: usize = 32;

    pub(super) fn of(b: &limarepdf_core::render::Bitmap) -> Self {
        let (w, h) = (b.width, b.height);
        let pixels = Self::places(w, h)
            .filter_map(|i| Some((i, b.rgba.get(4 * i..4 * i + 4)?.try_into().ok()?)))
            .collect();
        Seen {
            size: [w, h],
            pixels,
        }
    }

    fn places(w: usize, h: usize) -> impl Iterator<Item = usize> {
        let (sx, sy) = ((w / Self::ACROSS).max(1), (h / Self::ACROSS).max(1));
        let row = move |y| (0..w).step_by(sx).map(move |x| y * w + x);
        (0..h).step_by(sy).flat_map(row)
    }

    /// Whether `image` is this picture back from the system's clipboard: as large, and its
    /// opaque pixels close to these, as a system may store a picture in another form (one
    /// without transparency, or in another colour space).
    fn is(&self, image: &egui::ColorImage) -> bool {
        if image.resolution() != self.size {
            return false;
        }
        let solid: Vec<_> = self.pixels.iter().filter(|(_, p)| p[3] == 255).collect();
        let close = (solid.iter())
            .filter(|(i, p)| {
                let q = image.pixels()[*i].to_srgba_unmultiplied();
                (0..3).all(|k| p[k].abs_diff(q[k]) <= 40)
            })
            .count();
        close * 10 >= solid.len() * 9
    }
}

/// Said when something is pasted while a task changes the document.
const PASTE_WAITS: &str = "Paste waits until the task under way finishes";

/// Copy, Cut or Paste in the band, for the text being typed: asked of the system once the
/// typing has the keyboard back ([`App::clipboard`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Clip {
    Copy,
    Cut,
    Paste,
}

/// How long Paste waits for the system's clipboard before saying nothing came, in seconds:
/// a picture takes several frames to come on X11 (#463's click-through), where one frame was
/// waited and the picture came after the word that nothing had.
const PASTE_WAIT: f64 = 1.0;
const NOTHING_TO_PASTE: &str = "There's nothing on the clipboard to paste here";

impl App {
    /// Copy, Cut or Paste clicked in the band for the text being typed: once that text has
    /// the keyboard back, the system copies or cuts what is selected in it, or pastes at its
    /// caret. Dropped if the typing ends first.
    pub(super) fn clipboard(&mut self, ctx: &egui::Context) {
        let Some((clip, id)) = self.clip else {
            return;
        };
        let typing = self.tabs.get(self.active).and_then(|t| t.ed.typing_id());
        if typing != Some(id) {
            self.clip = None;
            return;
        }
        if ctx.memory(|m| m.has_focus(id)) && !ctx.input(|i| i.pointer.any_down()) {
            ctx.send_viewport_cmd(match clip {
                Clip::Copy => egui::ViewportCommand::RequestCopy,
                Clip::Cut => egui::ViewportCommand::RequestCut,
                Clip::Paste => egui::ViewportCommand::RequestPaste,
            });
            self.clip = None;
        }
    }

    /// Pages copied or cut, waiting to be pasted (PF-48).
    pub(super) fn pages_to_paste(&self) -> bool {
        self.copied_pages.is_some() || self.tabs.iter().any(Tab::has_cut)
    }

    /// Whether what came from the system's clipboard, `image` or `text`, is what LimarePDF
    /// gave it with the pages, fields or objects it holds (#240's Q3); anything while their
    /// picture is still being drawn.
    fn gave_it(&self, image: Option<&egui::ColorImage>, text: Option<&str>) -> bool {
        match (&self.gave, image, text) {
            (Some(Gave::Drawing), _, _) => true,
            (Some(Gave::Text(gave)), None, Some(text)) => gave.trim_end() == text.trim_end(),
            (Some(Gave::Picture(seen)), Some(image), _) => seen.is(image),
            _ => false,
        }
    }

    /// Lets go of the pages, form fields or objects copied or cut: the clipboard holds one
    /// thing, so what is copied or cut next, in LimarePDF or another app, replaces them.
    /// Pages cut stay where they are, no longer cut.
    pub(super) fn let_go(&mut self) {
        self.copied_pages = None;
        self.copied_fields = None;
        self.copied_objects = None;
        self.gave = None;
        // A picture of objects still being drawn doesn't reach the clipboard.
        self.picture_copies += 1;
        for t in &mut self.tabs {
            t.take_back_cut();
        }
    }

    /// Copy, or Cut (`cut`), with nothing being typed: what is selected in the tab in front,
    /// by its kind (#535: each kind is matched here, none left to a catch-all).
    pub(super) fn copy_selected(&mut self, ctx: &egui::Context, cut: bool) {
        let t = &mut self.tabs[self.active];
        match t.ed.selection {
            // Form fields (#402) and objects (#240): copied or cut whole, and pasted on a page.
            Selection::Fields { .. } => self.copy_fields(ctx, cut),
            Selection::Objects { .. } => self.copy_objects(ctx, cut),
            // Pages are cut to paste elsewhere; the system's clipboard gets their names, so
            // that the paste keys work wherever the clipboard was empty.
            Selection::Pages(ref chosen) if cut => {
                let chosen: Vec<usize> = chosen.iter().copied().collect();
                let names = pages_named(t, &chosen);
                // Before they are cut: letting go takes back pages cut before.
                self.let_go();
                let t = &mut self.tabs[self.active];
                ctx.copy_text(names.clone());
                self.gave = Some(Gave::Text(names));
                let n = t.cut_selected_pages();
                self.status = format!(
                    "Cut {}: paste to put them where the insertion bar is, or after the pages \
                     selected, in this document or another.",
                    pages_said(n)
                );
            }
            Selection::Pages(_) => self.copy_pages(ctx),
            // The words as text; cut, they are then deleted as Delete deletes them.
            Selection::Words { .. } => {
                let Some(text) = t.ed.selected_text() else {
                    return;
                };
                self.let_go();
                ctx.copy_text(text);
                if !cut {
                    self.status = "Copied the selected text.".into();
                    return;
                }
                let t = &mut self.tabs[self.active];
                self.status = match t.ed.delete_words(&t.pdf) {
                    None => "Cut the selected text.".into(),
                    // None of it could be taken out: copied only.
                    Some(said) => {
                        t.info = Some(said);
                        "Copied the selected text.".into()
                    }
                };
                t.apply_actions(ctx);
            }
            // Copy and Cut are greyed for these: nothing is copied.
            Selection::Annots { .. } | Selection::Link { .. } | Selection::None => {}
        }
    }

    /// Copies the pages selected in the tab in front (PF-48): a document of them is kept to
    /// paste in any tab, and the system's clipboard gets their names, as Cut gives it. What
    /// is typed but not yet kept, such as a draft reply, is kept first, as Cut keeps it.
    fn copy_pages(&mut self, ctx: &egui::Context) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let chosen: Vec<usize> =
            (t.ed.selection.pages()).map_or(Vec::new(), |s| s.iter().copied().collect());
        let doc = match t.pdf.extract(&chosen) {
            Ok(doc) => doc,
            Err(e) => {
                t.error = Some(format!("{e:#}"));
                return;
            }
        };
        let names = pages_named(t, &chosen);
        let (name, protected) = (t.name(), t.is_protected());
        // Done: what was held before is let go of only now, kept if this failed.
        self.let_go();
        ctx.copy_text(names.clone());
        self.gave = Some(Gave::Text(names));
        self.copied_pages = Some(CopiedPages {
            doc,
            name,
            protected,
        });
        self.status = format!(
            "Copied {}: paste to put a copy where the insertion bar is, or after the pages \
             selected, in this document or another.",
            pages_said(chosen.len())
        );
    }

    /// Copies the form fields selected in the tab in front, or cuts them (one undo step;
    /// #402): what they are made of is kept to paste in any tab, and the system's clipboard
    /// gets their names, as it gets copied pages'. What is typed but not yet kept, such as a
    /// name in the inspector, is kept first.
    pub(super) fn copy_fields(&mut self, ctx: &egui::Context, cut: bool) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let Some((page, ids)) = (t.ed.selection.fields()).map(|(p, ids)| (p, ids.to_vec())) else {
            return;
        };
        let fields = match t.pdf.copy_form_fields(&ids) {
            Ok(fields) => fields,
            Err(e) => {
                t.error = Some(format!("{e:#}"));
                return;
            }
        };
        let said = match ids.len() {
            1 => "the field".to_string(),
            n => format!("{n} fields"),
        };
        if cut {
            t.ed.delete_selected();
            t.apply_actions(ctx);
            // Not deleted: the reason is said, and nothing is cut.
            if t.ed.selection.fields().is_some() {
                return;
            }
            t.notice = Some(format!("Cut {said}"));
        }
        let (tab, protected) = (t.id, t.is_protected());
        // Done: what was held before is let go of only now, kept if this was refused.
        self.let_go();
        let names = fields.names().join("\n");
        ctx.copy_text(names.clone());
        self.gave = Some(Gave::Text(names));
        self.copied_fields = Some(Held {
            what: Arc::new(fields),
            tab,
            steps: HashMap::from([((tab, page), usize::from(!cut))]),
            protected,
        });
        let them = if ids.len() == 1 { "it" } else { "them" };
        let done = if cut { "Cut" } else { "Copied" };
        self.status = format!(
            "{done} {said}: paste to put {them} on the page in view, in this document or \
             another."
        );
    }

    /// Copies the objects selected in the tab in front, or cuts them (one undo step; #240):
    /// what they are drawn with is kept to paste in any tab. The system's clipboard gets the
    /// text of lines alone, else a picture of the objects as they show, drawn on a thread
    /// ([`Loaded::PictureCopied`]): of one picture, its own pixels. What is typed but not
    /// yet kept, such as a line being edited, is kept first.
    fn copy_objects(&mut self, ctx: &egui::Context, cut: bool) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let Some((page, held)) = (t.ed.selection.objects()).map(|(p, h)| (p, h.to_vec())) else {
            return;
        };
        let ids: Vec<usize> = held.iter().map(|h| h.id).collect();
        let copied = match t.pdf.copy_objects(page, &ids) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                let (title, done) = match cut {
                    true => ("Cut", "cut"),
                    false => ("Copy", "copied"),
                };
                let text = format!("Nothing was {done}: {e:#}.");
                self.show(Dialog::Message(title.into(), text));
                return;
            }
        };
        let lines = (held.iter()).all(|h| matches!(h.kind, ObjKind::Text | ObjKind::HiddenText));
        let text = lines.then(|| t.ed.selected_line_text().join("\n"));
        let said = objects_said(&held);
        if cut {
            t.ed.delete_selected();
            t.apply_actions(ctx);
            // Not deleted: the reason is said, and nothing is cut.
            if t.ed.selection.objects().is_some() {
                return;
            }
            // Undo's toast says what was done: cut, not deleted.
            t.notice = Some(format!("Cut {said}"));
        }
        let (tab, protected) = (t.id, t.is_protected());
        // Done: what was held before is let go of only now, kept if this was refused.
        self.let_go();
        self.copied_objects = Some(Held {
            what: copied.clone(),
            tab,
            steps: HashMap::from([((tab, page), usize::from(!cut))]),
            protected,
        });
        let (them, its) = match ids.len() {
            1 => ("it", "its"),
            _ => ("them", "their"),
        };
        let other = match text {
            Some(text) => {
                ctx.copy_text(text.clone());
                self.gave = Some(Gave::Text(text));
                format!("{its} text")
            }
            None => {
                self.gave = Some(Gave::Drawing);
                let (n, tx, ctx) = (self.picture_copies, self.tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let drawn = crate::guard(|| copied.picture()).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(Loaded::PictureCopied(n, drawn));
                    ctx.request_repaint();
                });
                format!("a picture of {them}")
            }
        };
        let done = if cut { "Cut" } else { "Copied" };
        self.status = format!(
            "{done} {said}: paste to put {them} on the page in view, in this document or \
             another; other apps get {other}."
        );
    }

    /// Pastes the form fields cut or copied (#402).
    fn paste_fields(&mut self, ctx: &egui::Context) {
        self.paste_on_page(
            ctx,
            |a| &mut a.copied_fields,
            "form fields",
            EdAction::PasteFields,
        );
    }

    /// Pastes the objects cut or copied (#240).
    fn paste_objects(&mut self, ctx: &egui::Context) {
        self.paste_on_page(
            ctx,
            |a| &mut a.copied_objects,
            "objects",
            EdAction::PasteObjects,
        );
    }

    /// Pastes the form fields or objects that `held` holds, `what` they are, in the tab in
    /// front, on the page of the fields or objects selected there while it shows, else the
    /// page in view, in one step, selected and brought into view: on another page first
    /// where they were, on the page they came from 10 points right and down after Copy, and
    /// each paste on a page 10 points on from the last there. Those of a password-protected
    /// document withdraw this one's recovery copies first, as its pages do. It waits for a
    /// task changing this document (#444).
    fn paste_on_page<T>(
        &mut self,
        ctx: &egui::Context,
        held: fn(&mut Self) -> &mut Option<Held<T>>,
        what: &str,
        paste: impl FnOnce(usize, Arc<T>, (f32, f32)) -> EdAction,
    ) {
        let i = self.active;
        let waits = self.held(self.tabs[i].id);
        let t = &mut self.tabs[i];
        if waits {
            t.info = Some(PASTE_WAITS.into());
            return;
        }
        if t.organising() {
            t.info = Some(format!("To paste {what}, go back to the page view first"));
            return;
        }
        let s = &t.ed.selection;
        let on = (s.fields().map(|(p, _)| p)).or(s.objects().map(|(p, _)| p));
        // Copied, they stay selected: scrolled out of sight, their page isn't the paste's.
        let page = on.filter(|&p| t.on_screen(p)).unwrap_or(t.current);
        let (tab, revision) = (t.id, t.revision);
        let Some(c) = held(self).as_ref() else {
            return;
        };
        let step = c.steps.get(&(tab, page)).copied().unwrap_or(0);
        let by = 10.0 * step as f32;
        let protected = c.protected && c.tab != tab;
        let copies = c.what.clone();
        if protected {
            let done = format!("added the {what} of the password-protected document");
            if let Err(stop) = self.withdraw_copies(i, &done) {
                self.show(stop);
                return;
            }
        }
        let t = &mut self.tabs[i];
        t.ed.actions.push(paste(page, copies, (by, by)));
        t.apply_actions(ctx);
        if t.revision != revision {
            t.copy.protected |= protected;
            if let Some(c) = held(self).as_mut() {
                c.steps.insert((tab, page), step + 1);
            }
        }
    }

    /// Duplicate (#402, #240): a copy of each form field or object selected in the tab in
    /// front 10 points right of and below it, in one step, the copies selected; what was
    /// copied before stays to paste. What is typed but not yet kept is kept first.
    pub(super) fn duplicate(&mut self, ctx: &egui::Context) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let by = (10.0, 10.0);
        let paste = match t.ed.selection {
            Selection::Fields { page, ref ids } => {
                let fields = t.pdf.copy_form_fields(ids);
                fields.map(|f| EdAction::PasteFields(page, Arc::new(f), by))
            }
            Selection::Objects { page, ref held, .. } => {
                let ids: Vec<usize> = held.iter().map(|h| h.id).collect();
                let objects = t.pdf.copy_objects(page, &ids);
                objects.map(|o| EdAction::PasteObjects(page, Arc::new(o), by))
            }
            // Duplicate is greyed for these.
            Selection::Annots { .. }
            | Selection::Link { .. }
            | Selection::Pages(_)
            | Selection::Words { .. }
            | Selection::None => return,
        };
        match paste {
            Ok(paste) => {
                t.ed.actions.push(paste);
                t.apply_actions(ctx);
            }
            Err(e) => {
                let text = format!("Nothing was duplicated: {e:#}.");
                self.show(Dialog::Message("Duplicate".into(), text));
            }
        }
    }

    /// Pastes the pages cut or copied into the tab in front, where pages go there
    /// ([`Tab::insert_at`]), in one step, selected (PF-48): pages cut in it move; pages cut
    /// in another tab are added, then taken out of their own, as text cut in one document
    /// and pasted in another moves; pages copied are added, each time. Their form fields
    /// join the document's, as Append PDFs joins them (#235); into a form made for Adobe
    /// Reader alone (XFA) they are asked about first. Like the band's Paste, it waits for
    /// a task changing this document, or the one they were cut from (#444).
    fn paste_pages(&mut self, ctx: &egui::Context) {
        let i = self.active;
        let cut_held = (self.tabs.iter()).any(|t| t.has_cut() && self.held(t.id));
        let waits = cut_held || self.held(self.tabs[i].id);
        let t = &mut self.tabs[i];
        if waits {
            t.info = Some(PASTE_WAITS.into());
            return;
        }
        if t.has_cut() {
            if let Some(said) = t.paste_pages(ctx) {
                t.info = Some(said.into());
            }
            return;
        }
        let (doc, name, protected, cut_from) = match self.tabs.iter().position(|t| t.has_cut()) {
            Some(s) => {
                // What is typed in their tab, not yet kept, goes with them (PB-204): it is
                // kept first, as before any command that uses the document.
                let src = &mut self.tabs[s];
                if !src.keep_typing(ctx) {
                    let (name, why) = (src.name(), src.error.clone().unwrap_or_default());
                    self.tabs[i].error = Some(format!(
                        "Nothing was pasted: what is typed in “{name}” couldn't be kept: {why}"
                    ));
                    return;
                }
                let s = &self.tabs[s];
                let pages: Vec<usize> = s.cut_pages().into_iter().collect();
                let from = CutFrom {
                    tab: s.id,
                    pages: s.cut_ids().to_vec(),
                    name: s.name(),
                    history: s.history(),
                };
                match s.pdf.extract(&pages) {
                    Ok(doc) => (doc, s.name(), s.is_protected(), Some(from)),
                    Err(e) => {
                        self.tabs[i].error = Some(format!("{e:#}"));
                        return;
                    }
                }
            }
            None => match &self.copied_pages {
                Some(c) => (c.doc.clone(), c.name.clone(), c.protected, None),
                None => return,
            },
        };
        let t = &self.tabs[i];
        let at = t.insert_at();
        let to = PagesGo::After(at.checked_sub(1).and_then(|p| t.page_id(p)));
        if doc.xfa_only() {
            self.show(xfa_pages(&name));
            return;
        }
        if t.pdf.xfa_only() && !doc.form_fields().is_empty() {
            if let Some(stop) = undrawable(&doc, &name) {
                self.show(stop);
                return;
            }
            let asked = Asked::of(t);
            self.show(Dialog::ConfirmAppendForms(Box::new(AppendForms {
                asked,
                to,
                docs: vec![doc],
                names: vec![name],
                protected,
                cut_from,
            })));
            return;
        }
        if self.add_pages(ctx, i, vec![doc], &[name], to, protected) {
            self.take_out_cut(ctx, cut_from);
        }
    }

    /// Takes pages cut in one tab out of it once they are pasted in another (PF-48), in
    /// one step there. When they are all its pages it keeps them, as a document needs at
    /// least one: the paste was a copy, and the tab in front says so; and so when they
    /// can't be taken out, with why.
    pub(super) fn take_out_cut(&mut self, ctx: &egui::Context, from: Option<CutFrom>) {
        let Some(from) = from else {
            return;
        };
        let Some(s) = self.tabs.iter().position(|t| t.id == from.tab) else {
            return;
        };
        let src = &mut self.tabs[s];
        if src.cut_ids() == from.pages {
            src.take_back_cut();
        }
        let pages: Vec<usize> = (from.pages.iter())
            .filter_map(|&id| src.page_of(id))
            .collect();
        let name = src.name();
        if pages.len() == src.page_count() {
            self.tabs[self.active].info = Some(format!(
                "Pasted a copy: “{name}” keeps its pages, as a document needs at least one"
            ));
            return;
        }
        if pages.is_empty() {
            return;
        }
        if src.arrange(ctx, &[], |p| p.delete_pages(&pages)) {
            self.status = format!("Moved {} from “{name}”.", pages_said(pages.len()));
        } else {
            // Said where the pages went, not in their tab, behind.
            let why = src.error.take().unwrap_or_default();
            self.tabs[self.active].info = Some(format!(
                "Pasted a copy: the pages couldn't be taken out of “{name}”: {why}"
            ));
        }
    }

    /// Whether the tab pages were cut from is still open and unchanged since they were
    /// copied out of it to paste ([`CutFrom`]), as [`App::still`] asks of the tab they go
    /// to. If not, nothing is pasted, and a message says why.
    pub(super) fn cut_still(&mut self, from: Option<&CutFrom>) -> bool {
        let Some(from) = from else {
            return true;
        };
        let found = self.tabs.iter().find(|t| t.id == from.tab);
        if found.is_some_and(|t| t.history() == from.history) {
            return true;
        }
        let what = if found.is_some() {
            "changed"
        } else {
            "was closed or reloaded"
        };
        self.dialog = Dialog::Message(
            "Nothing was done".into(),
            format!(
                "“{}”, where the pages were cut, {what} while the question was open, so \
                 nothing was pasted. Cut them again if you still want to move them.",
                from.name
            ),
        );
        false
    }

    /// Text typed or pasted with no text box having the keyboard goes over the words
    /// selected in the tab in front, as a word processor types over a selection, or into a
    /// line just opened on its page ([`crate::editor::Editor::type_over`]).
    ///
    /// A picture pasted from the system's clipboard with nothing being typed goes on the page
    /// in view ([`Tab::paste_picture`], NEW-09's stage 3).
    ///
    /// What the system pastes that LimarePDF gave it with the pages, form fields or objects
    /// it holds pastes those; anything else was copied since and wins, and they are let go
    /// of (#240's Q3).
    pub(super) fn type_over(&mut self, ctx: &egui::Context) {
        if self.palette.is_some() || dlg::any_open(ctx) {
            return;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            })
        });
        // Paste asked the system for its clipboard and nothing came in the wait.
        let pasted = image.is_some()
            || ctx.input(|i| (i.events.iter()).any(|e| matches!(e, egui::Event::Paste(_))));
        let now = ctx.input(|i| i.time);
        let asked = (self.paste_asked).take_if(|&mut at| pasted || now - at >= PASTE_WAIT);
        if let Some(at) = self.paste_asked {
            let left = (PASTE_WAIT - (now - at)).max(0.0);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        // What comes later still is pasted all the same: the word that nothing came goes.
        let here = self.tabs.get(self.active).map(|t| t.id);
        if pasted {
            (self.toasts).retain(|x| !(Some(x.tab) == here && x.text == NOTHING_TO_PASTE));
        }
        let waits = (self.tabs.get(self.active)).is_some_and(|t| self.held(t.id));
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        if image.is_some() && t.ed.typing_id().is_some() {
            t.info = Some(
                "A picture can't go into text being typed: press Esc to finish typing, then \
                 paste"
                    .into(),
            );
            return;
        }
        if ctx.egui_wants_keyboard_input() && !t.holds_keys(ctx) {
            return;
        }
        // What was copied last wins (#240's Q3): something else than LimarePDF gave the
        // system's clipboard with the pages, fields or objects it holds was copied since, in
        // another app or in a box being typed in, and they are let go of.
        let text = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            })
        });
        if pasted && !self.gave_it(image.as_deref(), text.as_deref()) {
            self.let_go();
        }
        let held = self.pages_to_paste();
        let fields_held = self.copied_fields.is_some();
        let objects_held = self.copied_objects.is_some();
        let t = &mut self.tabs[self.active];
        if let Some(image) = image {
            if objects_held {
                // Their picture: the objects themselves are pasted.
                self.paste_objects(ctx);
            } else if t.organising() {
                t.info = Some("To paste the picture, go back to the page view first".into());
            } else if waits {
                t.info = Some(PASTE_WAITS.into());
            } else if t.paste_picture(ctx, &image) {
                self.status = "Pasted the picture.".into();
            }
            return;
        }
        // An input method's too: with words selected it is on ([`Editor::type_over`]).
        let typed: Vec<egui::Event> = ctx.input(|i| {
            (i.events.iter())
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Ime(
                                egui::ImeEvent::Preedit { .. } | egui::ImeEvent::Commit(_)
                            )
                    )
                })
                .cloned()
                .collect()
        });
        let paste = typed.iter().any(|e| matches!(e, egui::Event::Paste(_)));
        // Pages cut or copied, in this tab or another, go where pages are selected, or in
        // Organise where the bar is; with nothing selected or typed, after the current page,
        // as the band's Paste puts them.
        let none = matches!(t.ed.selection, Selection::None) && t.ed.typing_id().is_none();
        let pages = t.organising() || t.ed.selection.pages().is_some() || none;
        // Form fields (#402) and objects (#240) cut or copied go on the page, unless words
        // take the paste.
        let on_page = t.ed.typing_id().is_none() && t.ed.selection.words().is_none();
        let goes = (pages && held) || ((fields_held || objects_held) && on_page);
        // Paste asked the system for its clipboard and nothing came in the wait: what
        // LimarePDF holds is pasted all the same.
        let nothing = asked.is_some() && !pasted;
        if nothing && !goes {
            t.info = Some(NOTHING_TO_PASTE.into());
        }
        if (paste || nothing) && goes {
            if objects_held {
                self.paste_objects(ctx);
            } else if fields_held {
                self.paste_fields(ctx);
            } else {
                self.paste_pages(ctx);
            }
        } else if !typed.is_empty() && t.ed.type_over(ctx, &t.pdf, typed) {
            ctx.request_repaint();
        } else if paste && t.organising() {
            t.info = Some(
                "To move or copy pages, cut or copy them, then paste them where they go".into(),
            );
        } else if paste && t.ed.typing_id().is_none() {
            // Nowhere to paste: where to click.
            t.info = Some(
                "To paste, click in text being typed, or choose Add text and click where the \
                 text goes"
                    .into(),
            );
        }
    }
}

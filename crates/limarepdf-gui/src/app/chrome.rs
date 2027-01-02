//! The window's chrome around the pages: the document tabs' strip, the inspector (its panel,
//! strip and pop-out), the status bar's page box and zoom, Minimal's row, the side panel's
//! views, the toasts, the command palette, and what shows for no document or one that
//! can't be shown. `eframe::App::ui`, in `app.rs`, lays them out.

use super::{pages_said, App, OCR_AREA_EDIT_JOB};
use crate::about;
use crate::actions::{self, menu_item, tooltip, Act, Action, Ctx};
use crate::band;
use crate::dialogs as dlg;
use crate::icon;
use crate::inspector;
use crate::menu::{self, file_name};
use crate::regions::{self, Region};
use crate::settings::{Layout, Settings};
use crate::tab::{Side, Tab};
use crate::theme;
use eframe::egui::{self, AtomExt as _, Key};
use std::path::PathBuf;
use std::sync::Arc;

/// Atop the inspector, greyed while a task changes the document (#444).
const HELD_WAITS: &str = "Changes wait until the task under way finishes.";

/// Width of the inspector panel, and of its rail when collapsed (build plan 2.2's
/// workspace: 205 points).
pub(super) const INSPECTOR_WIDTH: f32 = 205.0;
pub(super) const RAIL_WIDTH: f32 = 36.0;
/// Width of the side panel showing the pages, as the workspace has it.
pub(super) const SIDE_WIDTH: f32 = 132.0;
/// Width of the side panel showing search results, bookmarks, comments or signatures.
const SIDE_TEXT_WIDTH: f32 = 220.0;
/// Below this window width the inspector collapses to its strip by itself.
pub(super) const NARROW_WIDTH: f32 = 960.0;
/// Below this window width the side panel folds away by itself (View > Side panel brings
/// it back).
pub(super) const SIDE_NARROW_WIDTH: f32 = 760.0;
/// Below this window height the commands are compact by themselves (Compact commands).
pub(super) const SHORT_HEIGHT: f32 = 600.0;

/// An accessible name for a control showing only an icon.
pub(super) fn named(label: &str) -> egui::WidgetInfo {
    egui::WidgetInfo::labeled(egui::Role::Button, true, label)
}

/// How long the undo toast stays, in seconds.
pub(super) const TOAST_SECONDS: f64 = 6.0;
/// How long a toast offering a next step stays, in seconds: time to read it and choose.
const TOAST_NEXT_SECONDS: f64 = 10.0;

/// How long a toast waits while its tab is behind another, in seconds, and the least it
/// shows for when that tab comes back to the front within the wait.
const TOAST_AWAY: f64 = 30.0;
const TOAST_BACK: f64 = 3.0;

/// A brief notice at the bottom of the window about something that happened in one tab,
/// shown while that tab is in front. Undo takes back the change it tells of, and goes as
/// soon as that change isn't the last thing in the tab (BUG-02).
pub(super) struct Toast {
    pub(super) tab: u64,
    pub(super) text: String,
    /// The tab's [`Tab::history`] just after the change, for a change Undo takes back.
    pub(super) undo: Option<(u64, usize, usize)>,
    /// The area whose text was just recognised (page, box in displayed-page points, whether
    /// it is a picture's), which Make text editable makes editable next (#369).
    pub(super) then: Option<(usize, [f32; 4], bool)>,
    /// The frame it was made in ([`egui::Context::cumulative_pass_nr`]) and how long it shows.
    made: (u64, f64),
    /// When it goes away (egui input time), while its tab is in front; `None` until the frame
    /// after the one it was made in, which starts its time (#393): a file chooser holds up the
    /// frame it closes in, whose time is from before it opened.
    until: Option<f64>,
    /// While its tab is behind another: since when, and the seconds it had left.
    away: Option<(f64, f64)>,
}

/// The command palette (Ctrl+Shift+P) while it is open.
#[derive(Default)]
pub(super) struct Palette {
    query: String,
    /// Highlighted row among the matches.
    row: usize,
}

impl App {
    /// The front tab's toast, bottom centre above the status bar, until it times out, is
    /// dismissed, or its Undo or Make text editable is pressed. The toasts of tabs behind wait,
    /// for a while.
    pub(super) fn toast_ui(&mut self, ctx: &egui::Context) {
        let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
        let front = self.tabs.get(self.active).map(|t| t.id);
        let tabs = &self.tabs;
        self.toasts.retain_mut(|toast| {
            let Some(t) = tabs.iter().find(|t| t.id == toast.tab) else {
                return false;
            };
            // Something came after its change: another change, Undo, Redo, or typing.
            let later = |h| h != t.history() || t.ed.pending() || t.typing_in_forms();
            if toast.undo.is_some_and(later) {
                return false;
            }
            let (made, seconds) = toast.made;
            if toast.until.is_none() && pass > made {
                toast.until = Some(now + seconds);
            }
            let until = toast.until.unwrap_or(f64::INFINITY);
            match (Some(t.id) == front, toast.away) {
                (true, None) => now < until,
                (true, Some((since, left))) => {
                    toast.until = Some(now + left.max(TOAST_BACK));
                    toast.away = None;
                    now - since < TOAST_AWAY
                }
                (false, None) => {
                    toast.away = Some((now, toast.until.map_or(seconds, |u| u - now)));
                    now < until
                }
                (false, Some((since, _))) => now - since < TOAST_AWAY,
            }
        });
        let Some(toast) = self.toasts.iter().find(|t| Some(t.tab) == front) else {
            return;
        };
        match toast.until {
            Some(until) => {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            }
            // The next frame starts its time.
            None => ctx.request_repaint(),
        }
        let (mut undo, mut close, mut edit) = (false, false, None);
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&toast.text);
                            ui.add_space(8.0);
                            // The next step for the area just recognised (#369).
                            if let Some((page, rect, picture)) = toast.then {
                                let b = egui::Button::new("Make text editable");
                                let tip = "Write its recognised lines as text that can be \
                                           edited, in the font their print matches, and take \
                                           their print out of the picture";
                                if ui.add(b).on_hover_text(tip).clicked() {
                                    (edit, close) = (Some(((page, rect), picture)), true);
                                }
                            }
                            if toast.undo.is_some() {
                                let b = egui::Button::new(egui::RichText::new("Undo").strong());
                                let tip = tooltip(ctx, actions::get(Act::Undo));
                                if ui.add(b).on_hover_text(tip).clicked() {
                                    (undo, close) = (true, true);
                                }
                            }
                            let x = egui::Button::new(theme::icon(icon::X));
                            let x = ui.add(x.frame_when_inactive(false));
                            x.widget_info(|| named("Dismiss"));
                            if x.on_hover_text("Dismiss").clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            self.toasts.retain(|t| Some(t.tab) != front);
        }
        // At once, while its change is still the last thing in the tab, as checked above.
        if undo {
            self.run_command(ctx, actions::name(Act::Undo), |app, ctx| {
                app.act(ctx, Act::Undo)
            });
        }
        if let Some((area, picture)) = edit {
            self.run_command(ctx, OCR_AREA_EDIT_JOB, |app, ctx| {
                app.make_area_editable(ctx, area, picture, None)
            });
        }
    }

    /// Show a toast about something that just happened in tab `i`, replacing the tab's
    /// earlier one; `undo` for a change Undo takes back.
    pub(super) fn notify(&mut self, ctx: &egui::Context, i: usize, text: String, undo: bool) {
        self.notify_then(ctx, i, text, undo, None);
    }

    /// [`App::notify`], offering to make the text in `then` editable next (#369), the area
    /// whose text was just recognised.
    pub(super) fn notify_then(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        text: String,
        undo: bool,
        then: Option<(usize, [f32; 4], bool)>,
    ) {
        let t = &self.tabs[i];
        let seconds = then.map_or(TOAST_SECONDS, |_| TOAST_NEXT_SECONDS);
        let toast = Toast {
            tab: t.id,
            text,
            undo: undo.then(|| t.history()),
            then,
            made: (ctx.cumulative_pass_nr(), seconds),
            until: None,
            away: None,
        };
        self.toasts.retain(|x| x.tab != toast.tab);
        self.toasts.push(toast);
    }

    /// The command palette (Ctrl+Shift+P): type to filter the commands, Up and Down to move,
    /// Enter or a click to run, Esc or a click outside to close.
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context, c: &Ctx, acts: &mut Vec<Act>) {
        let Some(p) = self.palette.as_mut() else {
            return;
        };
        let items = actions::palette_matches(&p.query);
        let (up, down, enter) = ctx.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            (
                i.consume_key(none, Key::ArrowUp),
                i.consume_key(none, Key::ArrowDown),
                i.consume_key(none, Key::Enter),
            )
        });
        let last = items.len().saturating_sub(1);
        if up {
            p.row = p.row.saturating_sub(1);
        }
        if down {
            p.row = (p.row + 1).min(last);
        }
        p.row = p.row.min(last);
        let mut run = None;
        // In the dialogs' look, as a launcher: no title or buttons (option A of the mockup).
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(16);
        let width = (ctx.content_rect().width() - 32.0).clamp(240.0, 480.0);
        let modal = egui::Modal::new(egui::Id::unique("palette"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                theme::dialog_style(ui.style_mut());
                let field = theme::field(
                    egui::TextEdit::singleline(&mut p.query)
                        .hint_text("Type a command")
                        .desired_width(f32::INFINITY),
                )
                .margin(egui::Margin {
                    left: 36,
                    right: 12,
                    top: 0,
                    bottom: 0,
                });
                let r = ui.add(field);
                // The search icon, inside the field before the text.
                let at = r.rect.left_center() + egui::vec2(12.0, 0.0);
                let weak = ui.visuals().weak_text_color();
                let font = egui::FontId::new(16.0, theme::icons());
                let glass = icon::MAGNIFYING_GLASS;
                ui.painter()
                    .text(at, egui::Align2::LEFT_CENTER, glass, font, weak);
                dlg::set_name(&r, "Command");
                r.request_focus();
                if r.changed() {
                    p.row = 0;
                }
                ui.add_space(12.0);
                ui.add(egui::Separator::default().spacing(0.0));
                ui.add_space(8.0);
                let columns = palette_columns(ui, &items);
                let list = egui::ScrollArea::vertical().max_height(360.0);
                list.show(ui, |ui| {
                    if items.is_empty() {
                        ui.weak("No matching command.");
                    }
                    for (n, a) in items.iter().enumerate() {
                        let on = n == p.row;
                        let r = palette_row(ui, a, on, (a.enabled)(c), columns);
                        if on && (up || down) {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            run = Some(a.act);
                        }
                    }
                });
            });
        if enter {
            if let Some(a) = items.get(p.row).filter(|a| (a.enabled)(c)) {
                run = Some(a.act);
            }
        }
        if run.is_some() || modal.should_close() {
            self.palette = None;
        }
        acts.extend(run);
    }
}

/// A thin upright line between groups of buttons in a row.
pub(super) fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(11.0, 20.0), egui::Sense::hover());
    let stroke = egui::Stroke::new(1.0, theme::border(ui.visuals().dark_mode));
    ui.painter().vline(rect.center().x, rect.y_range(), stroke);
}

/// The most a document tab takes; a longer name is cut short with "…".
const TAB_MOST: f32 = 240.0;
/// The least a document tab shrinks to as more open, before the tabs scroll instead: room
/// for its icon, about ten characters of its name and its close button.
const TAB_LEAST: f32 = 160.0;
/// The least room a tab's name keeps beside the word "Unsaved", about ten characters; a tab
/// with less shows a dot for the word.
const NAME_LEAST: f32 = 70.0;
/// A document tab's height, and the room between two tabs.
pub(super) const TAB_HEIGHT: f32 = 34.0;
pub(super) const TAB_GAP: f32 = 6.0;
/// A document tab's margins at its left and right, the room between its parts, and its close
/// button's size.
const TAB_LEFT: f32 = 12.0;
const TAB_RIGHT: f32 = 6.0;
const TAB_SPACE: f32 = 8.0;
const TAB_CLOSE: f32 = 22.0;
/// The size of each of the arrows and the documents button at the tab strip's right.
const STRIP_BUTTON: f32 = 26.0;
/// An arrow held down steps the tabs again after this many seconds, then every
/// [`HOLD_EVERY`], as a scroll bar's arrows do.
const HOLD_FIRST: f64 = 0.4;
const HOLD_EVERY: f64 = 0.12;
/// The most a name takes in the menu of open documents.
const MENU_NAME_MOST: f32 = 360.0;

/// The parts every document tab has, laid out once a frame: its icon, the word "Unsaved" and
/// the dot standing for it on a tab too narrow for the word, and the names' font.
struct TabParts {
    icon: Arc<egui::Galley>,
    unsaved: Arc<egui::Galley>,
    dot: Arc<egui::Galley>,
    font: egui::FontId,
}

impl TabParts {
    fn new(ui: &egui::Ui) -> Self {
        let lay = |text: &str, font| {
            let p = ui.painter();
            p.layout_no_wrap(text.into(), font, egui::Color32::PLACEHOLDER)
        };
        Self {
            icon: lay(icon::FILE_TEXT, egui::FontId::new(16.0, theme::icons())),
            unsaved: lay("Unsaved", egui::FontId::proportional(11.0)),
            dot: lay(icon::CIRCLE, egui::FontId::new(8.0, theme::icons_fill())),
            font: egui::TextStyle::Button.resolve(ui.style()),
        }
    }

    /// What a tab takes besides its name and its unsaved mark.
    fn fixed(&self) -> f32 {
        TAB_LEFT + self.icon.size().x + TAB_SPACE + TAB_SPACE + TAB_CLOSE + TAB_RIGHT
    }

    /// The room the word "Unsaved" takes after a name, and the dot standing for it.
    fn word(&self) -> f32 {
        TAB_SPACE + self.unsaved.size().x
    }

    fn dot(&self) -> f32 {
        TAB_GAP + self.dot.size().x
    }

    /// The width of a tab showing all of `name`, up to [`TAB_MOST`].
    fn own_width(&self, ui: &egui::Ui, name: &str, dirty: bool) -> f32 {
        let mark = if dirty { self.word() } else { 0.0 };
        let name = text_width(ui, name, &self.font);
        (self.fixed() + name + mark).ceil().min(TAB_MOST)
    }
}

/// The width of `text` in `font`, on one line.
fn text_width(ui: &egui::Ui, text: &str, font: &egui::FontId) -> f32 {
    let p = ui.painter();
    let g = p.layout_no_wrap(text.into(), font.clone(), egui::Color32::PLACEHOLDER);
    g.size().x
}

/// `text` as it fits `room` points in `font`: as it is, or its start cut short with "…".
fn shortened(ui: &egui::Ui, text: &str, font: &egui::FontId, room: f32) -> String {
    if text_width(ui, text, font) <= room {
        return text.to_string();
    }
    let cut = |kept: usize| {
        let end = text.char_indices().nth(kept).map_or(text.len(), |(i, _)| i);
        format!("{}…", text[..end].trim_end())
    };
    // The most characters that fit with "…" after them.
    let (mut lo, mut hi) = (0, text.chars().count());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if text_width(ui, &cut(mid), font) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// The widths of tabs whose own widths are `own` in `room` points: their own while they all
/// fit; else the widest cut to an equal share of what the narrower leave, none below
/// [`TAB_LEAST`] (or its own width, when less), and then they don't all fit.
fn shared_widths(own: &[f32], room: f32) -> Vec<f32> {
    let gaps = TAB_GAP * own.len().saturating_sub(1) as f32;
    if own.iter().sum::<f32>() + gaps <= room {
        return own.to_vec();
    }
    let mut narrow_first = own.to_vec();
    narrow_first.sort_by(f32::total_cmp);
    let (mut left, mut share) = (room - gaps, 0.0);
    for (i, w) in narrow_first.iter().enumerate() {
        share = left / (narrow_first.len() - i) as f32;
        if *w > share {
            break;
        }
        left -= w;
    }
    let share = share.floor().max(TAB_LEAST);
    own.iter().map(|w| w.min(share)).collect()
}

/// A tab's name for screen readers: its document's, saying when it has unsaved changes.
fn tab_title(name: &str, dirty: bool) -> String {
    if dirty {
        format!("{name}, unsaved")
    } else {
        name.to_string()
    }
}

/// How far the document tabs are scrolled, with the tab in front, the number of tabs and the
/// room they were last drawn with: when any of those changes, the tab in front is scrolled
/// into view. `held` is the arrow held down (-1 left, 1 right) and when it steps next.
#[derive(Clone, Copy, Default)]
struct TabScroll {
    offset: f32,
    front: Option<u64>,
    count: usize,
    room: f32,
    held: Option<(i8, f64)>,
}

impl TabScroll {
    /// Whether the arrow `r` toward `dir` steps the tabs this frame, at `now`: once when it
    /// is pressed, clicked or chosen with the keyboard, then again and again while it is held
    /// down. Letting it go after holding it doesn't step again.
    fn steps(&mut self, ctx: &egui::Context, r: &egui::Response, dir: i8, now: f64) -> bool {
        let down = r.is_pointer_button_down_on();
        match self.held.filter(|&(d, _)| d == dir) {
            Some((_, next)) if down => {
                let step = now >= next;
                if step {
                    self.held = Some((dir, now + HOLD_EVERY));
                }
                let wait = self.held.map_or(0.0, |(_, next)| next - now);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.0)));
                step
            }
            Some(_) => {
                self.held = None;
                false
            }
            None if down => {
                self.held = Some((dir, now + HOLD_FIRST));
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(HOLD_FIRST));
                true
            }
            None => r.clicked(),
        }
    }
}

/// What was done to a document tab this frame.
struct TabUse {
    /// The tab was clicked, to bring it to the front.
    pick: bool,
    close: bool,
    /// The tab or its close button has just been given the keyboard.
    focused: bool,
}

/// A document tab at `rect` in the tab strip `ui` (clipped to the part of the strip seen):
/// the file's icon and name, cut short with "…" when the tab is narrower than the name,
/// "Unsaved" while it has unsaved changes (a dot for the word when there is no room for it),
/// and a close button; the full name on hover. The tab shown is a card joined to the
/// commands below it. Its ids come from the tab's `id`, so the keyboard and a click stay on
/// it as tabs before it close.
fn tab_button(
    ui: &mut egui::Ui,
    parts: &TabParts,
    id: u64,
    (name, dirty): (&str, bool),
    rect: egui::Rect,
    on: bool,
) -> TabUse {
    let id = egui::Id::unique(("document tab", id));
    let mut ui = ui.new_child(egui::UiBuilder::new().scope_id(id).max_rect(rect));
    let dark = ui.visuals().dark_mode;
    // A tab, saying whether it is the one shown.
    let pick = ui.interact(rect, id.with("pick"), egui::Sense::click());
    let title = tab_title(name, dirty);
    pick.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, &title));
    ui.ctx()
        .accesskit_node_builder(pick.id, |n| n.set_selected(on));
    let top = egui::CornerRadius {
        nw: 7,
        ne: 7,
        sw: 0,
        se: 0,
    };
    let p = ui.painter();
    if on {
        let fill = theme::surface(dark);
        p.rect_filled(rect, top, fill);
        let edge = egui::Stroke::new(1.0, theme::border(dark));
        p.rect_stroke(rect, top, edge, egui::StrokeKind::Inside);
        // Open at the bottom, onto the commands.
        let across = rect.left() + 1.0..=rect.right() - 1.0;
        p.hline(across, rect.bottom() - 0.5, egui::Stroke::new(1.0, fill));
    }
    if pick.has_focus() {
        let ring = ui.visuals().selection.stroke;
        p.rect_stroke(rect.shrink(1.0), top, ring, egui::StrokeKind::Inside);
    }
    let mid = rect.center().y;
    let at = |x: f32, g: &egui::Galley| egui::pos2(x, mid - g.size().y / 2.0);
    let mut x = rect.left() + TAB_LEFT;
    let plain = ui.visuals().text_color();
    p.galley(at(x, &parts.icon), parts.icon.clone(), plain);
    x += parts.icon.size().x + TAB_SPACE;
    // The name, and "Unsaved" after it while there is room for the word beside about ten
    // characters of the name (or all of it), else a dot.
    let room = rect.width() - parts.fixed();
    let whole = text_width(&ui, name, &parts.font);
    let word = dirty && room - parts.word() >= whole.min(NAME_LEAST);
    let mark = match (dirty, word) {
        (false, _) => 0.0,
        (true, true) => parts.word(),
        (true, false) => parts.dot(),
    };
    let shown = shortened(&ui, name, &parts.font, room - mark);
    let ink = if on || pick.hovered() {
        ui.style().interact(&pick).text_color()
    } else {
        theme::muted(dark)
    };
    let g = p.layout_no_wrap(shown, parts.font.clone(), ink);
    p.galley(at(x, &g), g.clone(), ink);
    x += g.size().x;
    if dirty {
        let (gap, g) = match word {
            true => (TAB_SPACE, &parts.unsaved),
            false => (TAB_GAP, &parts.dot),
        };
        p.galley(at(x + gap, g), g.clone(), theme::muted(dark));
    }
    let centre = egui::pos2(rect.right() - TAB_RIGHT - TAB_CLOSE / 2.0, mid);
    // Narrow enough for the glyph to fit its place.
    ui.spacing_mut().button_padding.x = 4.0;
    let closer = egui::Button::new(theme::icon(icon::X).size(12.0))
        .frame_when_inactive(false)
        .min_size(egui::Vec2::splat(TAB_CLOSE));
    let closer = ui.put(
        egui::Rect::from_center_size(centre, egui::Vec2::splat(TAB_CLOSE)),
        closer,
    );
    closer.widget_info(|| named(&format!("Close {name}")));
    let focused = pick.gained_focus() || closer.gained_focus();
    let close = closer.on_hover_text("Close tab").clicked();
    let tip = if dirty {
        format!("{name}\nUnsaved changes")
    } else {
        name.to_string()
    };
    TabUse {
        pick: pick.on_hover_text(tip).clicked(),
        close,
        focused,
    }
}

/// The row of document tabs: each at its own width up to [`TAB_MOST`]; when they don't all
/// fit, sharing the room, down to [`TAB_LEAST`]; past that the row scrolls, by the wheel over
/// it (an upright wheel too, as in web browsers) or the arrows at its right, and a button
/// there lists every open document. The tab in front is scrolled into view when it, the
/// number of tabs or the room changes, and a tab given the keyboard is too. Every part is
/// placed by measure, so the row is as wide as the room and one tab high whatever the tabs.
/// Returns the tab chosen and the one whose close button was clicked.
pub(super) fn tab_strip(
    ui: &mut egui::Ui,
    tabs: &[Tab],
    active: usize,
) -> (Option<usize>, Option<u64>) {
    let parts = TabParts::new(ui);
    let names: Vec<(String, bool)> = tabs.iter().map(|t| (t.name(), t.unsaved())).collect();
    let own: Vec<f32> = (names.iter())
        .map(|(name, dirty)| parts.own_width(ui, name, *dirty))
        .collect();
    let room = ui.available_width();
    let widths = shared_widths(&own, room);
    // Where each tab starts, from the first one's left.
    let mut starts = Vec::with_capacity(tabs.len());
    let mut end = 0.0f32;
    for w in &widths {
        starts.push(end);
        end += w + TAB_GAP;
    }
    let content = (end - TAB_GAP).max(0.0);
    let more = content > room + 0.5;
    let (row, _) = ui.allocate_exact_size(egui::vec2(room, TAB_HEIGHT), egui::Sense::hover());
    let ends = if more {
        TAB_GAP + 3.0 * STRIP_BUTTON
    } else {
        0.0
    };
    let right = (row.right() - ends).max(row.left());
    let view = egui::Rect::from_min_max(row.min, egui::pos2(right, row.bottom()));
    let most = (content - view.width()).max(0.0);
    // `offset` moved the least that shows tab `i` whole (its start, if it is wider than the
    // part seen).
    let into_view = |offset: f32, i: usize| {
        let shows_end = starts[i] + widths[i] - view.width();
        offset.max(shows_end).min(starts[i])
    };
    let key = ui.scope_id().with("document tabs");
    let mut s: TabScroll = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let front = tabs.get(active).map(|t| t.id);
    let changed = s.front != front || s.count != tabs.len() || (s.room - room).abs() > 0.5;
    if changed && active < tabs.len() {
        s.offset = into_view(s.offset, active);
    }
    if more && ui.rect_contains_pointer(row) {
        let wheel = ui.input(|i| i.smooth_scroll_delta);
        if wheel != egui::Vec2::ZERO {
            s.offset -= wheel.x + wheel.y;
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
    }
    s.offset = s.offset.clamp(0.0, most);
    let drawn_at = s.offset;

    // Every tab, those out of view too, so a click egui follows on one isn't lost.
    let mut strip = ui.new_child(egui::UiBuilder::new().max_rect(view));
    strip.shrink_clip_rect(view);
    let (mut pick, mut close, mut shown) = (None, None, None);
    for (i, t) in tabs.iter().enumerate() {
        let min = egui::pos2(view.left() + starts[i] - s.offset, row.top());
        let rect = egui::Rect::from_min_size(min, egui::vec2(widths[i], TAB_HEIGHT));
        let (name, dirty) = &names[i];
        let on = i == active;
        let used = tab_button(&mut strip, &parts, t.id, (name, *dirty), rect, on);
        if on {
            shown = Some(rect);
        }
        if used.pick {
            pick = Some(i);
        }
        if used.close {
            close = Some(t.id);
        }
        if used.focused {
            s.offset = into_view(s.offset, i);
        }
    }

    // The arrows and the documents button, while the tabs don't all fit.
    if more {
        let dark = ui.visuals().dark_mode;
        let place = |k: f32| {
            let x = view.right() + TAB_GAP + (k + 0.5) * STRIP_BUTTON;
            let centre = egui::pos2(x, row.center().y);
            egui::Rect::from_center_size(centre, egui::Vec2::splat(STRIP_BUTTON))
        };
        let ends_id = key.with("ends");
        let mut ends = ui.new_child(egui::UiBuilder::new().scope_id(ends_id).max_rect(row));
        // Narrow enough for each glyph to fit its place.
        ends.spacing_mut().button_padding.x = 4.0;
        let mut arrow = |k: f32, glyph: &str, name: &str, enabled: bool| {
            let b = egui::Button::new(theme::icon(glyph).size(14.0))
                .frame_when_inactive(false)
                .min_size(egui::Vec2::splat(STRIP_BUTTON));
            let r = ends.put(place(k), |ui: &mut egui::Ui| ui.add_enabled(enabled, b));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
            r.on_hover_text(name)
        };
        let (can_left, can_right) = (s.offset > 0.5, s.offset < most - 0.5);
        let left = arrow(0.0, icon::CARET_LEFT, "Scroll tabs left", can_left);
        let right = arrow(1.0, icon::CARET_RIGHT, "Scroll tabs right", can_right);
        let now = ui.input(|i| i.time);
        let (to_left, to_right) = (
            s.steps(ui.ctx(), &left, -1, now),
            s.steps(ui.ctx(), &right, 1, now),
        );
        if to_left {
            // The last tab starting left of the part seen, to its left edge.
            let i = starts.iter().rposition(|&x| x < s.offset - 0.5);
            s.offset = i.map_or(0.0, |i| starts[i]);
        }
        if to_right {
            // The first tab ending right of it, to its right edge.
            let seen_to = s.offset + view.width() + 0.5;
            let i = (0..tabs.len()).find(|&i| starts[i] + widths[i] > seen_to);
            s.offset = i.map_or(most, |i| starts[i] + widths[i] - view.width());
        }
        // An arrow scrolled to its end is greyed and can't keep the keyboard (PB-49): it goes
        // to the other arrow.
        if to_right && s.offset >= most - 0.5 && right.has_focus() {
            left.request_focus();
        }
        if to_left && s.offset <= 0.5 && left.has_focus() {
            right.request_focus();
        }
        let list = egui::Button::new(theme::icon(icon::CARET_DOWN).size(14.0))
            .frame_when_inactive(false)
            .min_size(egui::Vec2::splat(STRIP_BUTTON));
        let all = "All open documents";
        // Every open document in tab order, the one in front chosen.
        let menu = |ui: &mut egui::Ui| {
            for (i, (name, dirty)) in names.iter().enumerate() {
                let mut text = egui::Atoms::new(shortened(ui, name, &parts.font, MENU_NAME_MOST));
                if *dirty {
                    let unsaved = egui::RichText::new("Unsaved").size(11.0);
                    text.push_right(unsaved.color(theme::muted(dark)));
                }
                let on = i == active;
                let r = ui.add(egui::RadioButton::new(on, text));
                let title = tab_title(name, *dirty);
                let role = egui::Role::RadioButton;
                r.widget_info(|| egui::WidgetInfo::selected(role, true, on, &title));
                if r.clicked() {
                    pick = Some(i);
                    ui.close();
                }
            }
        };
        ends.put(place(2.0), |ui: &mut egui::Ui| {
            let (r, _) = egui::containers::menu::MenuButton::from_button(list).ui(ui, menu);
            r.widget_info(|| named(all));
            r.on_hover_text(all)
        });
    }
    if s.offset != drawn_at {
        ui.ctx().request_repaint();
    }
    s.front = front;
    s.count = tabs.len();
    s.room = room;
    ui.data_mut(|d| d.insert_temp(key, s));

    // The line under the tabs, open under the one shown where it is seen, which joins the
    // commands below it.
    let y = row.bottom() - 0.5;
    let across = ui.clip_rect().x_range();
    let stroke = egui::Stroke::new(1.0, theme::border(ui.visuals().dark_mode));
    let p = ui.painter();
    let open = shown.map(|r| r.x_range().intersection(view.x_range()));
    match open.filter(|r| r.span() > 0.0) {
        Some(at) => {
            p.hline(across.min..=at.min, y, stroke);
            p.hline(at.max..=across.max, y, stroke);
        }
        None => {
            p.hline(across, y, stroke);
        }
    }
    (pick, close)
}

/// The inspector's heading: what it shows ("Selected text", "Document").
fn inspector_heading(title: &str) -> egui::RichText {
    egui::RichText::new(title)
        .size(15.0)
        .family(theme::medium())
}

/// The inspector's heading row, in the panel (`collapse`) or its pop-out: what it shows, then
/// the Keep tool active pin of a tool that puts things down, a button that closes the task
/// open (PF-40) and, in the panel, the one that collapses it, in reading order for Tab.
/// Closing from the keyboard leaves the keyboard in the inspector: on the collapse button,
/// or the strip's button that opens the pop-out. The pin's choice is app-wide: lent from
/// `s` and saved there when changed. Returns whether the collapse button was clicked.
pub(super) fn inspector_head(
    ui: &mut egui::Ui,
    s: &mut Settings,
    t: &mut Tab,
    collapse: bool,
) -> bool {
    let title = inspector::title(t);
    let task = t.forms.task;
    let pin = t.ed.keeps_pin();
    let mut collapsed = false;
    // The buttons' width when last drawn, for `dialogs::reading_order`; with another number
    // of them, more than they will take, so that the panel is never widened by them showing
    // past their place, and keeps that width.
    let measured = ui.scope_id().with("inspector-head-buttons");
    let buttons = usize::from(pin) + usize::from(task.is_some()) + usize::from(collapse);
    let last = ui
        .data(|d| d.get_temp::<(usize, f32)>(measured))
        .filter(|(n, _)| *n == buttons)
        .map_or(buttons as f32 * 48.0, |(_, width)| width);
    // A tool's long name ("Headers, footers, Bates") goes on two lines, whole, as the
    // menu and the command search have it.
    egui::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| ui.label(inspector_heading(&title)),
        |ui| {
            let width = dlg::reading_order(ui, Some(last), |ui| {
                let mut keys_back = false;
                if pin {
                    t.ed.keep.clone_from(&s.keep_tools);
                    t.ed.keep_button(ui);
                    if t.ed.keep != s.keep_tools {
                        s.keep_tools.clone_from(&t.ed.keep);
                        s.save();
                    }
                }
                if let Some(task) = task {
                    let name = format!("Close {}", task.title());
                    let b = egui::Button::new(theme::icon(icon::X)).frame_when_inactive(false);
                    let r = ui.add(b);
                    r.widget_info(|| named(&name));
                    if r.on_hover_text("Close").clicked() {
                        t.forms.task = None;
                        keys_back = !ui.input(|i| i.pointer.any_click());
                    }
                }
                if collapse {
                    let hide = egui::Button::new(theme::icon(icon::CARET_DOUBLE_RIGHT))
                        .frame_when_inactive(false);
                    // Ids of its own, the same with or without the close button before it,
                    // for the keyboard to go to as that goes.
                    let own = egui::UiBuilder::new().scope_id(egui::Id::unique(COLLAPSE));
                    let r = ui.scope_builder(own, |ui| ui.add(hide)).inner;
                    r.widget_info(|| named("Collapse the inspector"));
                    if keys_back {
                        r.request_focus();
                    }
                    collapsed = r.on_hover_text("Collapse the inspector").clicked();
                } else if keys_back {
                    let opener = egui::Id::unique(POPOUT_OPENER);
                    if let Some(id) = ui.data(|d| d.get_temp::<egui::Id>(opener)) {
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(measured, (buttons, width)));
        },
    );
    collapsed
}

/// The side panel's views, top to bottom on the strip at the window's left edge: each with
/// the command that shows it, for its icon, and its name. View's Side panel ▾ lists them
/// too (#461).
pub(crate) const SIDE_VIEWS: [(Side, Act, &str); 7] = [
    (Side::Pages, Act::PagesView, "Pages"),
    (Side::Search, Act::SearchView, "Search results"),
    (Side::Bookmarks, Act::Bookmarks, "Bookmarks"),
    (Side::Comments, Act::Comments, "Comments"),
    (Side::FormFields, Act::FormFieldsView, "Form fields"),
    (Side::Spelling, Act::Spelling, "Spelling"),
    (Side::Signatures, Act::Signatures, "Digital signatures"),
];

/// Commands that work on the page view: chosen while organising, they go back to it
/// (NEW-14). The Pages view is the thumbnails beside it.
pub(super) fn of_the_page(a: Act) -> bool {
    matches!(
        a,
        Act::Tool(_)
            | Act::EditObjectText
            | Act::MoveText
            | Act::ReplaceImage
            | Act::CropImage
            | Act::SaveImage
            | Act::NextField
            | Act::PrevField
            | Act::ClearField
            | Act::SignWith(_)
            | Act::CreateSign(_)
            | Act::SignDigital
            | Act::Certify
            | Act::FitWidth
            | Act::Layout(_)
            | Act::ToggleCover
            | Act::PagesView
            | Act::Crop
            | Act::GoToPage
    )
}

/// The side panel showing view `side`: its id, so that each view keeps the width it is
/// given, and the width it starts at: the pages' as the workspace has it, the views of text
/// wider, so that their lines don't wrap a word or two at a time (ENH-38).
pub(super) fn side_panel(side: Side) -> (&'static str, f32) {
    match side {
        Side::Pages => ("side", SIDE_WIDTH),
        Side::Search => ("side-search", SIDE_TEXT_WIDTH),
        Side::Bookmarks => ("side-bookmarks", SIDE_TEXT_WIDTH),
        Side::Comments => ("side-comments", SIDE_TEXT_WIDTH),
        Side::FormFields => ("side-form-fields", SIDE_TEXT_WIDTH),
        Side::Spelling => ("side-spelling", SIDE_TEXT_WIDTH),
        Side::Signatures => ("side-signatures", SIDE_TEXT_WIDTH),
    }
}

/// What new fields of `kind` are called, as Use this look for new fields says it.
pub(super) fn kinds_of(kind: limarepdf_core::NewField) -> &'static str {
    use limarepdf_core::NewField as K;
    match kind {
        K::Text => "text fields",
        K::Checkbox => "checkboxes",
        K::Radio => "radio buttons",
        K::Dropdown => "drop-down lists",
        K::List => "list boxes",
        K::Button => "buttons",
        K::Signature => "signature fields",
    }
}

/// What the side panel calls its view `side`.
pub(super) fn side_name(side: Side) -> &'static str {
    SIDE_VIEWS
        .iter()
        .find(|(s, ..)| *s == side)
        .map_or("", |(.., name)| name)
}

/// The id of the status bar's page box ([`page_box`]), which Go to page… gives the keyboard.
pub(super) const PAGE_BOX: &str = "page-box";

/// How the page box's word that a page isn't there starts, which going to a page takes away.
pub(super) const NO_PAGE: &str = "There's no page ";

/// The status bar's page (#453): "Page", a box holding the page being read as the app calls
/// it ([`Tab::page_name`]), then the count, with the page's label or number too where they
/// differ (both always show). The box looks as the text beside it until pointed at or given
/// the keyboard (a click, Tab or Go to page…), which selects its text to type over; Enter
/// goes to the page typed ([`Tab::page_named`]); a page that isn't there keeps the box, its
/// text selected again; Esc or leaving it puts it back. `typed` is what is typed while it
/// has the keyboard, `select` that its text is to be selected. What was asked: a page to go
/// to, or why there is none.
pub(super) fn page_box(
    ui: &mut egui::Ui,
    t: &Tab,
    typed: &mut Option<String>,
    select: &mut bool,
) -> Option<Result<usize, String>> {
    let id = egui::Id::unique(PAGE_BOX);
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted(dark);
    let small = |text: &str| egui::RichText::new(text).size(12.0).color(muted);
    let (n, label, count) = (t.current + 1, t.page_label(t.current), t.page_count());
    let shown = t.page_name(t.current);
    let focused = ui.memory(|m| m.has_focus(id));
    // Given the keyboard: its page to type over. Without it, what was typed goes (but for
    // a page that wasn't there, whose box takes the keyboard back now).
    if focused && typed.is_none() {
        *typed = Some(shown.clone());
        *select = true;
    } else if !focused && !*select {
        *typed = None;
    }
    let after = match (label == n.to_string(), t.use_labels) {
        (true, _) => format!("of {count}"),
        (false, true) => format!("({n} of {count})"),
        (false, false) => format!("of {count} ({label})"),
    };
    let mut asked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(small("Page"));
        let font = egui::FontId::proportional(12.0);
        let mut kept = shown.clone();
        let text = typed.as_mut().unwrap_or(&mut kept);
        let wide = |s: &str| {
            let laid = ui.painter().layout_no_wrap(s.into(), font.clone(), muted);
            laid.size().x
        };
        let width = wide(text).max(wide(&count.to_string())) + 4.0;
        // Selected before the box reads this frame's typing, which then types over it.
        if *select && focused {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
            *select = false;
        }
        let colour = if focused {
            ui.visuals().text_color()
        } else {
            muted
        };
        let edit = egui::TextEdit::singleline(text)
            .id(id)
            .font(font)
            .text_color(colour)
            .desired_width(width)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(2, 0))
            // In the middle of the box, a control's height (the style's alignment puts it at
            // the top): level with the words beside it.
            .align(egui::Align2::CENTER_CENTER);
        let r = ui.add(edit);
        dlg::set_name(&r, "Page");
        // Its frame, while pointed at or typed in.
        if r.hovered() || r.has_focus() {
            let edge = match r.has_focus() {
                true => theme::accent(dark),
                false => theme::border(dark),
            };
            let stroke = egui::Stroke::new(1.0, edge);
            let p = ui.painter();
            p.rect_stroke(r.rect.expand(1.0), 3.0, stroke, egui::StrokeKind::Outside);
        }
        let r = r.on_hover_text(actions::tooltip(ui.ctx(), actions::get(Act::GoToPage)));
        if r.lost_focus() {
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            match typed.take() {
                Some(text) if enter => match t.page_named(&text) {
                    Some(p) => asked = Some(Ok(p)),
                    None => {
                        let (no, has) = (text.trim(), pages_said(count));
                        let said = format!("{NO_PAGE}{no}: this document has {has}.");
                        asked = Some(Err(said));
                        *typed = Some(text);
                        *select = true;
                        r.request_focus();
                    }
                },
                // Esc, Tab or a click away: as it was.
                _ => {}
            }
        }
        ui.label(small(&after));
    });
    asked
}

/// The zoom in the status bar, "96%": a menu of the zoom (Fit width ticked while it
/// follows the width) and the page layouts. It is as wide for any zoom, so the buttons
/// beside it stay where they are as the zoom changes.
fn zoom_menu(ui: &mut egui::Ui, zoom: f32, c: &Ctx, acts: &mut Vec<Act>) {
    let level = format!("{:.0}%", zoom * 100.0);
    let muted = theme::muted(ui.visuals().dark_mode);
    let font = egui::FontId::proportional(12.0);
    let widest = ui.painter().layout_no_wrap("1000%".into(), font, muted);
    let room = widest.size().x + 2.0 * ui.spacing().button_padding.x;
    let b = egui::Button::new(egui::RichText::new(&level).size(12.0).color(muted))
        .frame_when_inactive(false);
    // The menu at the box's right, the end of the bar.
    let size = egui::vec2(room, ui.spacing().interact_size.y);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        egui::containers::menu::MenuButton::from_button(b)
            .ui(ui, |ui| {
                for act in [Act::ZoomIn, Act::ZoomOut, Act::Actual, Act::FitWidth] {
                    menu_item(ui, actions::get(act), c, acts);
                }
                ui.separator();
                for l in [Layout::Continuous, Layout::Facing, Layout::Single] {
                    menu_item(ui, actions::get(Act::Layout(l)), c, acts);
                }
                ui.separator();
                menu_item(ui, actions::get(Act::ToggleCover), c, acts);
            })
            .0
            .on_hover_text("Zoom and page layout")
            .widget_info(|| named(&format!("Zoom {level}")));
    });
}

/// Minimal's status bar beside the zoom (ENH-45): the page layout's menu and Fit width, the
/// commands the band's View has, as the reference keeps them at the bottom right.
pub(super) fn view_choices(ui: &mut egui::Ui, c: &Ctx, acts: &mut Vec<Act>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let size = egui::vec2(22.0, 20.0);
        let b = egui::Button::new(theme::icon(icon::COLUMNS).size(14.0))
            .frame_when_inactive(false)
            .min_size(size);
        egui::containers::menu::MenuButton::from_button(b)
            .ui(ui, |ui| {
                for l in [Layout::Continuous, Layout::Facing, Layout::Single] {
                    menu_item(ui, actions::get(Act::Layout(l)), c, acts);
                }
                ui.separator();
                menu_item(ui, actions::get(Act::ToggleCover), c, acts);
            })
            .0
            .on_hover_text("Page layout")
            .widget_info(|| named("Page layout"));
        let a = actions::get(Act::FitWidth);
        let (on, enabled) = (c.fit, (a.enabled)(c));
        let b = egui::Button::new(theme::icon(icon::ARROWS_HORIZONTAL).size(14.0))
            .selected(on)
            .frame_when_inactive(on)
            .min_size(size);
        let r = ui.add_enabled(enabled, b);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, a.label));
        let tip = tooltip(ui.ctx(), a);
        if r.on_hover_text(tip)
            .on_disabled_hover_ui(|ui| actions::greyed_tip(ui, a, c))
            .clicked()
        {
            acts.push(Act::FitWidth);
        }
    });
}

/// Minimal's Tools (ENH-45): labelled at every width, as the reference has it, opening
/// [`band::tools`] (`add`). Returns its button.
pub(super) fn tools_button(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let glyph = theme::icon(icon::TOOLBOX).size(16.0);
    let caret = egui::Atom::from(theme::icon(icon::CARET_DOWN).size(10.0));
    let b = egui::Button::new((glyph, "Tools", caret))
        .frame_when_inactive(false)
        .min_size(egui::vec2(28.0, 28.0));
    // Open while a command's own menu in it is used; picking a command closes it.
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (r, _) = egui::containers::menu::MenuButton::from_button(b)
        .config(config)
        .ui(ui, add);
    r.widget_info(|| named("Tools"));
    r.on_hover_text("Tools: the commands a task starts from, by kind")
}

/// Minimal's row's commands in reading order, for More's menu.
pub(super) const ROW_ORDER: [Act; 8] = [
    Act::ToggleSide,
    Act::Open,
    Act::Save,
    Act::Undo,
    Act::Redo,
    Act::Find,
    Act::ToggleInspector,
    Act::Print,
];

/// The order Minimal's row's commands go under More as room runs out (ENH-45): first the
/// panels' buttons, which their strips at the window's edges also have, then Print and
/// Find, and the file's and history's last. The File menu and Tools always show.
pub(super) const MORE_ORDER: [Act; 8] = [
    Act::ToggleSide,
    Act::ToggleInspector,
    Act::Print,
    Act::Find,
    Act::Redo,
    Act::Undo,
    Act::Save,
    Act::Open,
];

/// How many of [`MORE_ORDER`] go under More in a row `room` wide, Tools `tools` wide: none
/// while every command fits (always, at the window's least width today).
pub(super) fn more_folded(room: f32, tools: f32) -> usize {
    // A button with the gap after it; the dividers either side of Undo and Redo.
    const BUTTON: f32 = 30.0;
    const DIVIDERS: f32 = 26.0;
    let need = |n: usize| {
        let history = MORE_ORDER[n..].contains(&Act::Undo) || MORE_ORDER[n..].contains(&Act::Redo);
        // The File menu, those shown and More.
        let buttons = 1 + (MORE_ORDER.len() - n) + usize::from(n > 0);
        let dividers = if history { DIVIDERS } else { 0.0 };
        buttons as f32 * BUTTON + tools + 2.0 + dividers + 8.0
    };
    (0..=MORE_ORDER.len())
        .find(|&n| need(n) <= room)
        .unwrap_or(MORE_ORDER.len())
}

/// Minimal's More (ENH-45): the row's commands without room (`folded`), in the row's order.
pub(super) fn more_button(ui: &mut egui::Ui, folded: &[Act], c: &Ctx, acts: &mut Vec<Act>) {
    let b = egui::Button::new(theme::icon(icon::DOTS_THREE).size(16.0))
        .frame_when_inactive(false)
        .min_size(egui::vec2(28.0, 28.0));
    let (r, _) = egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
        for a in ROW_ORDER.into_iter().filter(|a| folded.contains(a)) {
            menu_item(ui, actions::get(a), c, acts);
        }
    });
    r.widget_info(|| named("More"));
    r.on_hover_text("More commands, without room in the row");
}

/// The window's width under which the status bar's zoom has no slider, only its buttons.
const SLIDER_ROOM: f32 = 900.0;

/// The interface's switch at the tab strip's right end (ENH-45): labelled with what it does,
/// as a button is (the user, 2026-11-03), the interface it goes to with arrows in or out,
/// and named so for screen readers; View's Minimal interface, ticked or not, says which is
/// in use. Its own id, so the keyboard stays on it through a switch.
pub(super) fn interface_switch(ui: &mut egui::Ui, minimal: bool) -> egui::Response {
    let a = actions::get(Act::ToggleMinimal);
    let (glyph, text, name, what) = match minimal {
        true => (
            icon::ARROWS_OUT_SIMPLE,
            "Full",
            SWITCH_TO_FULL,
            "the band, with every command's button",
        ),
        false => (
            icon::ARROWS_IN_SIMPLE,
            "Minimal",
            SWITCH_TO_MINIMAL,
            "one quiet row of commands",
        ),
    };
    let tip = match actions::shown_key(ui.ctx(), a) {
        Some(k) => format!("{name} ({})\n{what}", actions::key_text(ui.ctx(), &k)),
        None => format!("{name}\n{what}"),
    };
    // As wide with either word, so the tabs beside it don't move with a switch.
    let wide = |t: egui::RichText| {
        let (mode, style) = (Some(egui::TextWrapMode::Extend), egui::TextStyle::Button);
        let g = egui::WidgetText::from(t).into_galley(ui, mode, f32::INFINITY, style);
        g.size().x
    };
    let words = wide("Minimal".into()).max(wide("Full".into()));
    let s = ui.spacing();
    let room = s.icon_spacing + 2.0 * s.button_padding.x;
    let width = wide(theme::icon(glyph).size(16.0)) + words + room;
    let b = egui::Button::new((theme::icon(glyph).size(16.0), text))
        .frame_when_inactive(false)
        .min_size(egui::vec2(width, 28.0));
    let scope = egui::UiBuilder::new().scope_id(egui::Id::unique("interface switch"));
    let r = ui.scope_builder(scope, |ui| ui.add(b)).inner;
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    r.on_hover_text(tip)
}

/// The interface's switch's names, by what it does.
pub(super) const SWITCH_TO_MINIMAL: &str = "Switch to the Minimal interface";
pub(super) const SWITCH_TO_FULL: &str = "Switch to the Full interface";

/// The status bar's view buttons, as a word processor's: the pages as they read, and
/// Organise's grid (NEW-14), the one showing marked.
pub(super) fn view_buttons(ui: &mut egui::Ui, organise: bool, acts: &mut Vec<Act>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let views = [
            (icon::FILE_TEXT, "Page view", !organise),
            (icon::SQUARES_FOUR, "Organise pages", organise),
        ];
        for (glyph, name, on) in views {
            let b = egui::Button::new(theme::icon(glyph).size(14.0))
                .selected(on)
                .frame_when_inactive(on)
                .min_size(egui::vec2(22.0, 20.0));
            let r = ui.add(b);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            if r.on_hover_text(name).clicked() && !on {
                acts.push(Act::Organise);
            }
        }
    });
}

/// The status bar's zoom, as a word processor's: − and + beside a slider, then the zoom's
/// menu with its level. Organising, they size the grid's cards. The slider changes the
/// zoom only when moved: one beyond its ends (a key's 6400%) stays as it is.
pub(super) fn zoom_bar(ui: &mut egui::Ui, zoom: f32, organise: bool, c: &Ctx, acts: &mut Vec<Act>) {
    use crate::settings::{ORGANISE_MAX, ORGANISE_MIN};
    let button = |ui: &mut egui::Ui, glyph: &str, name: &str| {
        let b = egui::Button::new(theme::icon(glyph).size(14.0))
            .frame_when_inactive(false)
            .min_size(egui::vec2(20.0, 20.0));
        let r = ui.add(b);
        r.widget_info(|| named(name));
        r.on_hover_text(name).clicked()
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if button(ui, icon::MINUS, "Zoom out") {
            acts.push(Act::ZoomOut);
        }
        if ui.ctx().content_rect().width() >= SLIDER_ROOM {
            let (lo, hi) = match organise {
                true => (ORGANISE_MIN, ORGANISE_MAX),
                false => (0.1, 10.0),
            };
            let mut percent = zoom * 100.0;
            ui.spacing_mut().slider_width = 96.0;
            let slider = egui::Slider::new(&mut percent, lo * 100.0..=hi * 100.0)
                .logarithmic(true)
                .show_value(false)
                .clamping(egui::SliderClamping::Never);
            let r = ui.add(slider);
            let level = f64::from(zoom * 100.0);
            r.widget_info(|| egui::WidgetInfo::slider(true, level, "Zoom"));
            if r.changed() {
                acts.push(Act::ZoomTo(percent.round().max(1.0) as u32));
            }
        }
        if button(ui, icon::PLUS, "Zoom in") {
            acts.push(Act::ZoomIn);
        }
    });
    let mut c = *c;
    c.fit &= !organise;
    zoom_menu(ui, zoom, &c, acts);
}

/// The button that takes docked selection buttons back to a bar by the selection.
pub(super) fn float_button(ui: &mut egui::Ui, acts: &mut Vec<Act>) {
    let name = "Float controls near selection";
    if theme::icon_button(ui, icon::PICTURE_IN_PICTURE, name).clicked() {
        acts.push(Act::ToggleDock);
    }
}

/// Minimal's inspector's top while text is the target (ENH-45): Edit's Font group and the
/// four alignments ([`band::text_look`]), in the tab's own ids, as the inspector's body.
pub(super) fn inspector_text_look(ui: &mut egui::Ui, t: &mut Tab, c: &Ctx, acts: &mut Vec<Act>) {
    let scope = t.ed.scope();
    ui.push_id((scope, "text-look"), |ui| {
        let mut font = |ui: &mut egui::Ui| t.guarded(|t| t.ed.font_band(ui, false));
        band::text_look(ui, c, &mut font, acts);
    });
    ui.separator();
}

/// What Minimal's inspector's Font and Paragraph groups have, which the docked buttons
/// beside them then leave out.
pub(super) fn in_text_look(act: Act) -> bool {
    matches!(
        act,
        Act::Bold
            | Act::Italic
            | Act::Underline
            | Act::Strikethrough
            | Act::AlignText(_)
            | Act::Indent(_)
            | Act::LineSpacing(_)
            | Act::ParagraphOptions
    )
}

/// The collapsed inspector: a strip with a button to expand it at the top, the docked
/// selection buttons (`groups`, empty when floating or nothing is selected) with the
/// float button, and a button for the inspector's contents in a pop-out. Returns
/// whether expand, and the pop-out button, were clicked.
pub(super) fn inspector_strip(
    ui: &mut egui::Ui,
    groups: &[Vec<&'static Action>],
    c: &Ctx,
    acts: &mut Vec<Act>,
) -> (bool, bool) {
    let mut clicked = (false, false);
    ui.vertical_centered(|ui| {
        ui.add_space(4.0);
        let expand = "Expand the inspector";
        clicked.0 = theme::icon_button(ui, icon::CARET_DOUBLE_LEFT, expand).clicked();
        ui.separator();
        if !groups.is_empty() {
            actions::context_buttons(ui, groups, c, acts);
            ui.separator();
            float_button(ui, acts);
            ui.separator();
        }
        let options = "Options for the selection or the document";
        let r = theme::icon_button(ui, icon::SLIDERS_HORIZONTAL, options);
        ui.data_mut(|d| d.insert_temp(egui::Id::unique(POPOUT_OPENER), r.id));
        clicked.1 = r.clicked();
    });
    clicked
}

/// The inspector's contents: the editor's section for a selected object or words or a
/// tool that adds content; otherwise the selected pages or the document. Returns a
/// panel command pressed.
pub(super) fn inspector_body(
    s: &mut Settings,
    t: &mut Tab,
    ui: &mut egui::Ui,
    c: &Ctx,
) -> Option<inspector::Apply> {
    let mut apply = None;
    // Sections' contents a little in from their headers, as the workspace has them.
    ui.spacing_mut().indent = 10.0;
    theme::inspector_style(ui.style_mut());
    // A task changes the document: nothing here changes it meanwhile (#444).
    if c.held {
        inspector::note(ui, HELD_WAITS);
        ui.disable();
    }
    t.guarded(|t| {
        if !t.ed.owns_panel() {
            apply = inspector::show(ui, t, c);
            return;
        }
        // Stamp choices and the author's name are app-wide: lent to the tab's inspector
        // and saved when it changes them.
        let author = s.author();
        t.ed.author = author.clone();
        t.ed.stamp_name_date = s.stamp_name_date;
        t.ed.stamp_pictures = s.stamp_pictures.clone();
        t.ed.stamp_wordings = s.stamp_wordings.clone();
        t.ed.sign_kit = s.sign.clone();
        // Lent for the tools' placing; the pin in the heading changes it (`inspector_head`).
        t.ed.keep.clone_from(&s.keep_tools);
        // The selected comment's, comments' (#246) or form fields' page by its label, as the
        // Comments view names it.
        let sel = &t.ed.selection;
        let fields = sel.fields().map(|(p, _)| p);
        let page = sel.annots().map(|(p, _)| p).or(fields);
        t.ed.annot_page = page.map(|p| t.page_name(p));
        // For the selected link's page box.
        t.ed.page_count = t.page_count();
        t.ed.inspector(ui);
        if std::mem::take(&mut t.ed.apply_redactions) {
            t.requested.push(Act::ApplyRedactions);
        }
        if std::mem::take(&mut t.ed.finish_signing) {
            t.requested.push(Act::FinishSigning);
        }
        if t.ed.sign_kit != s.sign {
            let kept = t.ed.sign_kit.kept_since(&s.sign);
            s.sign = t.ed.sign_kit.clone();
            s.save_sign(kept);
        }
        // The look new redaction marks are given (#253), chosen here: an installed family
        // still to be found is dropped for the one chosen.
        if t.ed.redact_look != s.redact_look {
            s.redact_look = t.ed.redact_look.clone();
            s.redact_family = None;
            s.save();
        }
        if std::mem::take(&mut t.ed.edit_codes) {
            t.requested.push(Act::RedactionCodes);
        }
        if (
            t.ed.stamp_name_date,
            &t.ed.stamp_pictures,
            &t.ed.stamp_wordings,
            &t.ed.author,
        ) != (
            s.stamp_name_date,
            &s.stamp_pictures,
            &s.stamp_wordings,
            &author,
        ) {
            s.stamp_name_date = t.ed.stamp_name_date;
            s.stamp_pictures = t.ed.stamp_pictures.clone();
            s.stamp_wordings = t.ed.stamp_wordings.clone();
            if t.ed.author != author {
                s.author = Some(t.ed.author.clone());
            }
            s.save();
        }
    });
    apply
}

/// Where the inspector strip keeps the id of its button that opens the pop-out.
pub(super) const POPOUT_OPENER: &str = "inspector-popout-opener";
/// The ids of the button that collapses the inspector.
const COLLAPSE: &str = "inspector-collapse";

/// The inspector's contents in a pop-out over the pages, left of its strip (`strip`),
/// for windows too narrow for the panel. Changes made in it stay when it closes. Returns
/// a panel command pressed, and whether it stays open: a click outside it (and outside
/// the strip, whose button opens and closes it) closes it, as Esc does (see
/// `App::shortcuts`).
pub(super) fn inspector_popout(
    ctx: &egui::Context,
    strip: egui::Rect,
    s: &mut Settings,
    t: &mut Tab,
    c: &Ctx,
    acts: &mut Vec<Act>,
) -> (Option<inspector::Apply>, bool, egui::Rect) {
    let mut apply = None;
    let height = (strip.height() - 16.0).max(120.0);
    let area = egui::Area::new(egui::Id::unique("inspector-popout"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(strip.left() - 4.0, strip.top() + 4.0))
        .pivot(egui::Align2::RIGHT_TOP)
        .constrain(true)
        .show(ctx, |ui| {
            regions::name(ui, Region::Inspector);
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(INSPECTOR_WIDTH);
                inspector_head(ui, s, t, false);
                if c.minimal && t.ed.text_targeted() {
                    inspector_text_look(ui, t, c, acts);
                }
                ui.add_space(4.0);
                let scope = t.ed.scope();
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        apply = ui.push_id(scope, |ui| inspector_body(s, t, ui, c)).inner;
                    });
            });
        });
    let clicked_outside = ctx.input(|i| {
        let at = i.pointer.interact_pos();
        i.pointer.any_click()
            && at.is_some_and(|p| !area.response.rect.contains(p) && !strip.contains(p))
    });
    // A menu or colour picker opened from the pop-out is outside it, but part of it.
    let child_open = egui::Popup::is_any_open(ctx);
    (apply, !(clicked_outside && !child_open), area.response.rect)
}

/// The widths of the command search's category and shortcut columns: the widest of each
/// among `items`.
fn palette_columns(ui: &egui::Ui, items: &[&Action]) -> (f32, f32) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |text: String| {
        let g = ui
            .painter()
            .layout_no_wrap(text, font.clone(), egui::Color32::PLACEHOLDER);
        g.size().x
    };
    let mut columns = (0.0_f32, 0.0_f32);
    for a in items {
        columns.0 = columns.0.max(width(menu::category(a.act).to_string()));
        if let Some(k) = actions::shown_key(ui.ctx(), a) {
            columns.1 = columns.1.max(width(actions::key_text(ui.ctx(), &k)));
        }
    }
    columns
}

/// A row of the command search: the command's icon and name, then its category and
/// shortcut in columns `columns` wide, aligned down the list.
fn palette_row(
    ui: &mut egui::Ui,
    a: &Action,
    on: bool,
    enabled: bool,
    columns: (f32, f32),
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let size = egui::vec2(ui.available_width(), theme::DIALOG_CONTROL);
    let (rect, r) = ui.allocate_exact_size(size, sense);
    let spoken = actions::spoken_title(a);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &spoken));
    dlg::set_name(&r, &spoken);
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let v = ui.visuals();
    let radius = f32::from(theme::RADIUS);
    if on {
        ui.painter().rect_filled(rect, radius, v.selection.bg_fill);
    } else if r.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, radius, v.widgets.hovered.weak_bg_fill);
    }
    let (mut text, mut weak) = (v.text_color(), v.weak_text_color());
    if on {
        text = v.selection.stroke.color;
    }
    if !enabled {
        text = weak;
        weak = weak.gamma_multiply(0.7);
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let pad = 10.0;
    let gap = 24.0;
    let y = rect.center().y;
    let painter = ui.painter_at(rect);
    if !a.icon.is_empty() {
        let at = egui::pos2(rect.left() + pad, y);
        let icons = egui::FontId::new(16.0, theme::icons());
        painter.text(at, egui::Align2::LEFT_CENTER, a.icon, icons, text);
    }
    // The shortcut flush right, the category in its column before it.
    let key_left = rect.right() - pad - columns.1;
    if let Some(k) = actions::shown_key(ui.ctx(), a) {
        let at = egui::pos2(rect.right() - pad, y);
        let key = actions::key_text(ui.ctx(), &k);
        painter.text(at, egui::Align2::RIGHT_CENTER, key, font.clone(), weak);
    }
    let cat_left = key_left - if columns.1 > 0.0 { gap } else { 0.0 } - columns.0;
    let at = egui::pos2(cat_left, y);
    let category = menu::category(a.act);
    painter.text(at, egui::Align2::LEFT_CENTER, category, font.clone(), weak);
    // The name after its submenu's, in the weak colour, cut short with … if it would reach
    // the category.
    let left = rect.left() + pad + 26.0;
    let mut job = egui::text::LayoutJob::default();
    let part = |colour| egui::TextFormat::simple(font.clone(), colour);
    if let Some(sub) = menu::submenu(a.act) {
        job.append(&format!("{sub} › "), 0.0, part(weak));
    }
    job.append(a.label, 0.0, part(text));
    job.wrap = egui::text::TextWrapping::truncate_at_width((cat_left - gap - left).max(0.0));
    let galley = ui.painter().layout_job(job);
    let at = egui::pos2(left, y - galley.size().y / 2.0);
    painter.galley(at, galley, text);
    r
}

/// A tab whose document could not be shown: what happened, and ways out that don't
/// need the pages drawn.
pub(super) fn broken_state(ui: &mut egui::Ui, why: &str, acts: &mut Vec<Act>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() / 3.0);
        ui.heading("This document can't be shown");
        ui.add_space(8.0);
        ui.label(why);
        ui.weak("Your other tabs are not affected. Changes made here can still be saved.");
        ui.add_space(16.0);
        if ui.button("Save a copy…").clicked() {
            acts.push(Act::SaveAs);
        }
        if ui.button("Close this tab").clicked() {
            acts.push(Act::CloseTab);
        }
    });
}

/// The window with no document: a card to open a PDF or start from images. The card
/// is a drop target and is clickable as a whole; it lights up while files are dragged
/// over the window.
pub(super) fn empty_state(ui: &mut egui::Ui, recent: &[&PathBuf], acts: &mut Vec<Act>) {
    let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
    let room = ui.max_rect();
    // Up to five recent files under the buttons, with a heading.
    let shown = recent.len().min(5);
    let extra = if shown > 0 {
        36.0 + 30.0 * shown as f32
    } else {
        0.0
    };
    let size = egui::vec2(440.0, 342.0 + extra).min(room.size() - egui::vec2(32.0, 32.0));
    let card = egui::Rect::from_center_size(room.center(), size.max(egui::vec2(1.0, 1.0)));
    let id = egui::Id::unique("empty-card");
    // A click anywhere on it opens a file; the keyboard has Open PDF… for that, so the
    // card is no stop for Tab or F6 of its own.
    let r = ui
        .interact(card, id, egui::Sense::CLICK)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let v = ui.visuals();
    let accent = theme::accent(v.dark_mode);
    // Lit while the pointer is anywhere on the card: the buttons inside take the hover
    // from the card, so `r.hovered()` would flicker as the pointer crosses them.
    let stroke = if dragging || ui.rect_contains_pointer(card) {
        egui::Stroke::new(2.0, accent)
    } else {
        egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
    };
    let inside = egui::StrokeKind::Inside;
    ui.painter().rect(card, 12, v.panel_fill, stroke, inside);

    let layout = egui::Layout::top_down(egui::Align::Center);
    let inner = card.shrink(24.0);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
    ui.add_space(8.0);
    ui.label(theme::icon(icon::FILE_PDF).size(44.0).color(accent));
    ui.add_space(8.0);
    let heading = if dragging {
        "Drop to open"
    } else {
        "Open a PDF to get started"
    };
    ui.heading(heading);
    ui.add_space(16.0);
    let open = theme::primary_button("Open PDF…").min_size(egui::vec2(180.0, 32.0));
    if ui.add(open).clicked() {
        acts.push(Act::Open);
    }
    ui.add_space(4.0);
    // As Word's start screen offers Blank document.
    let blank = egui::Button::new("New blank document").min_size(egui::vec2(180.0, 28.0));
    if ui.add(blank).clicked() {
        acts.push(Act::NewBlank);
    }
    ui.add_space(4.0);
    let images = egui::Button::new("Make a PDF from images…").min_size(egui::vec2(180.0, 28.0));
    let images = ui
        .add(images)
        .on_hover_text("Turn photos or scanned pages into a new PDF");
    if images.clicked() {
        acts.push(Act::NewFromImages);
    }
    if shown > 0 {
        ui.add_space(16.0);
        ui.label(egui::RichText::new("Recent").family(theme::semibold()));
        ui.add_space(4.0);
        for (i, path) in recent.iter().take(shown).enumerate() {
            // The name, not the icon, is the part that shrinks: cut short with "…".
            // The growing space after it keeps the rows left-aligned.
            let label = file_name(path);
            let name = label.clone().atom_shrink(true);
            let glyph = theme::icon(icon::FILE_PDF).size(14.0);
            let row = egui::Button::new((glyph, name, egui::Atom::grow()))
                .truncate()
                .frame_when_inactive(false)
                .min_size(egui::vec2(ui.available_width(), 26.0));
            let tip = path.display().to_string();
            let r = ui.add(row);
            dlg::set_name(&r, &label);
            if r.on_hover_text(tip).clicked() {
                acts.push(Act::OpenRecent(i));
            }
        }
    }
    ui.add_space(16.0);
    ui.weak("or drop PDF and image files anywhere in this window");
    let keys = |a: Act| {
        let k = actions::get(a).keys[0];
        actions::key_text(ui.ctx(), &k)
    };
    ui.weak(format!(
        "{} to open  ·  {} for all commands",
        keys(Act::Open),
        keys(Act::Palette)
    ));
    ui.add_space(10.0);
    about::made_in_canada(&mut ui, "start-canada", true);
    if r.clicked() {
        acts.push(Act::Open);
    }
}

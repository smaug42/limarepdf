//! Recognising text (OCR) and making it editable: the languages OCR reads and their files
//! (#228), the jobs' titles, the recogniser each job makes, recognising an area or a picture
//! (#226), making pages, a page clicked or an area editable (#229, #347, #369), and what each
//! job says when it ends.

use super::{plural, App, Dialog};
use crate::actions::Act;
use crate::editor::ScanClick;
use crate::inspector::Section;
use crate::menu;
use crate::settings::Settings;
use eframe::egui;
use limarepdf_core::{
    short_list, EditableFonts, LanguageFiles, Ocr, OcrLanguage, OcrResult, Pdf, Tilt,
};
use std::path::{Path, PathBuf};

/// Title of the OCR background job, also used to recognise its result.
pub(super) const OCR_JOB: &str = "Recognise text";
/// Title of Make text editable's job (#229): a scan's text is there after it too.
pub(super) const OCR_TEXT_JOB: &str = "Make text editable";
/// Title of the job making a scanned page's text editable as editing starts on its print
/// (#347): said in a toast, the line clicked opened after it.
pub(super) const OCR_EDIT_JOB: &str = "Make the page's text editable";
/// Title of an area's OCR job (#226), its own: the rest of a scan is still to recognise, so
/// the scan banner stays.
pub(super) const OCR_AREA_JOB: &str = "Recognise text in an area";
/// Title of the job making an area's text editable, a picture's (#369): said in a toast, the
/// line clicked opened after it when editing started on the picture.
pub(super) const OCR_AREA_EDIT_JOB: &str = "Make text editable in an area";
/// Title of Remove recognised text's job, which leaves scans without text again.
pub(super) const OCR_REMOVE_JOB: &str = "Remove recognised text";

/// The languages OCR can read (#228): the model built in reads them, or their language
/// file is in the folder beside the settings. Checked as the app starts, when the Recognise
/// text tool opens and as a file is added or removed.
pub(super) fn ocr_readable(settings: &Settings) -> Vec<OcrLanguage> {
    let files = settings.ocr_languages_folder().map(LanguageFiles::new);
    let added = |l| files.as_ref().is_some_and(|f| f.has(l));
    (OcrLanguage::ALL.into_iter())
        .filter(|&l| l.file().is_none() || added(l))
        .collect()
}

/// Makes the recogniser for `language`, with its file from `folder` when it is read with one
/// (#228); in the task, as loading a language file takes a moment.
pub(super) fn ocr_maker(
    language: OcrLanguage,
    folder: Option<PathBuf>,
) -> impl FnOnce() -> limarepdf_core::Result<Ocr> + Send + 'static {
    move || match (language.file(), folder) {
        (Some(_), None) => Err(anyhow::anyhow!(
            "{} is read with a language file, and LimarePDF has no settings folder to keep it in",
            language.name()
        )),
        (_, folder) => Ocr::for_language(language, &LanguageFiles::new(folder.unwrap_or_default())),
    }
}

/// Summary of an OCR run for the user, and whether any page changed.
pub(super) fn ocr_summary(report: &[(usize, OcrResult)]) -> (bool, String) {
    let (mut pages, mut words, mut unsure, mut any_tilted) = (0, 0, 0, false);
    let (mut skipped, mut lay) = (Vec::new(), Vec::new());
    for (p, r) in report {
        match r {
            OcrResult::Added {
                words: w,
                turned: t,
                tilted,
                uncertain,
                ..
            } => {
                pages += 1;
                words += w;
                unsure += uncertain;
                let was = match t {
                    0 => None,
                    180 => Some("upside down"),
                    _ => Some("on its side"),
                };
                let tilt = tilted.map(|a| format!("tilted {:.1}°", a.abs()));
                any_tilted |= tilt.is_some();
                let how = match (was, tilt) {
                    (Some(was), Some(tilt)) => format!("turned upright, as it was {was}; {tilt}"),
                    (Some(was), None) => format!("turned upright, as it was {was}"),
                    (None, Some(tilt)) => tilt,
                    (None, None) => continue,
                };
                lay.push(format!("Page {}: {how}.", p + 1));
            }
            // Removing's and converting's, not recognising's.
            OcrResult::Removed { .. } | OcrResult::Converted { .. } => {}
            OcrResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mut text = format!(
        "Text added to {}: {}.",
        plural(pages, "1 page", "{n} pages"),
        plural(words, "1 word", "{n} words")
    );
    match unsure {
        0 => {}
        1 => text.push_str(" 1 of them was read unsurely, and is marked for checking."),
        n => text.push_str(&format!(
            " {n} of them were read unsurely, and are marked for checking."
        )),
    }
    for s in lay.iter().take(12) {
        text.push('\n');
        text.push_str(s);
    }
    if lay.len() > 12 {
        text.push_str("\n…");
    }
    if any_tilted {
        text.push_str(&format!(
            "\n\nA tilted page stays tilted, and its text is written level, so a word found near \
             the side of the page is highlighted a little off it. To straighten the page, remove \
             its recognised text ({}), optimise it ({}), then recognise it again.",
            menu::way(Act::Ocr),
            menu::way(Act::Scans)
        ));
    }
    if pages > 0 {
        text.push_str(&format!(
            "\n\nThe text is invisible. To see it, search for a word, or turn on {}; misread \
             words can be corrected with the arrow tool.",
            menu::way(Act::ToggleHidden)
        ));
    }
    if unsure > 0 {
        text.push_str(&format!(
            " The words read unsurely show in orange, underlined: {} goes through them.",
            menu::way(Act::CheckUncertain)
        ));
    }
    push_skipped(&mut text, &skipped);
    (pages > 0, text)
}

/// Summary of reading one area (#226), a picture's when `picture`, for the user, and whether
/// it added text: a toast's when it did, else a message's saying why not.
fn area_summary(report: &[(usize, OcrResult)], picture: bool) -> (bool, String) {
    match report.first().map(|(_, r)| r) {
        Some(OcrResult::Added {
            words, uncertain, ..
        }) => {
            let s = if *words == 1 { "" } else { "s" };
            let area = if picture { "picture" } else { "area" };
            let mut text = format!("{words} word{s} recognised in the {area}, as invisible text");
            if *uncertain > 0 {
                text.push_str(&format!(", {uncertain} read unsurely"));
            }
            (true, text)
        }
        Some(OcrResult::Skipped(why)) => (false, format!("Nothing was added: {why}.")),
        _ => (false, "Nothing was added.".into()),
    }
}

/// Summary of removing recognised text for the user, and whether any page changed.
pub(super) fn removal_summary(report: &[(usize, OcrResult)]) -> (bool, String) {
    let (mut pages, mut lines) = (0, 0);
    let mut skipped = Vec::new();
    for (p, r) in report {
        match r {
            OcrResult::Removed { lines: l } => {
                pages += 1;
                lines += l;
            }
            OcrResult::Added { .. } | OcrResult::Converted { .. } => {}
            OcrResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mut text = format!(
        "Recognised text removed from {}: {}.",
        plural(pages, "1 page", "{n} pages"),
        plural(lines, "1 line", "{n} lines")
    );
    push_skipped(&mut text, &skipped);
    (pages > 0, text)
}

/// Summary of making recognised text editable (#229) for the user: the lines written and
/// their fonts (#349), the pages straightened first or left tilted with why (#352), and each
/// line left recognised with why.
pub(super) fn editable_summary(report: &[(usize, OcrResult)]) -> String {
    let (mut pages, mut lines, mut unchecked) = (0, 0, 0);
    let (mut left, mut skipped, mut fonts) = (Vec::new(), Vec::new(), Vec::new());
    let mut tilted = Vec::new();
    for (p, r) in report {
        match r {
            OcrResult::Converted {
                lines: l,
                fonts: f,
                left: kept,
                tilt,
                unchecked: u,
            } => {
                pages += usize::from(*l > 0);
                lines += l;
                unchecked += u;
                for f in f {
                    if !fonts.contains(&f.as_str()) {
                        fonts.push(f.as_str());
                    }
                }
                let tilt = tilt.as_ref().map(tilt_words);
                tilted.extend(tilt.map(|t| format!("Page {}: {t}.", p + 1)));
                let kept = kept
                    .iter()
                    .map(|(t, why)| format!("Page {}: “{t}”: {why}.", p + 1));
                left.extend(kept);
            }
            // Recognising's and removing's.
            OcrResult::Added { .. } | OcrResult::Removed { .. } => {}
            OcrResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mut text = format!(
        "Text made editable on {}: {}",
        plural(pages, "1 page", "{n} pages"),
        plural(lines, "1 line", "{n} lines")
    );
    if !fonts.is_empty() {
        text.push_str(&format!(", in {}", short_list(&fonts)));
    }
    text.push('.');
    if lines > 0 {
        text.push_str(&format!(
            "\n\nEach line is edited as any page's: double-click a word, or {} for its paragraph. \
             Look the pages over: {} takes them all back to the scan.",
            menu::way(Act::EditParagraph),
            menu::way(Act::Undo)
        ));
    }
    if unchecked > 0 {
        let (words, they, them) = match unchecked {
            1 => ("1 word".to_string(), "it is", "it"),
            n => (format!("{n} words"), "they are", "them"),
        };
        text.push_str(&format!(
            "\n\n{words} that recognising text was unsure of hadn't been checked: {they} \
             written as read, so read the text over, or undo and check {them} first ({}).",
            menu::way(Act::CheckUncertain)
        ));
    }
    if !tilted.is_empty() {
        text.push_str("\n\nTilted pages:");
        for s in tilted.iter().take(12) {
            text.push('\n');
            text.push_str(s);
        }
        if tilted.len() > 12 {
            text.push_str("\n…");
        }
    }
    if !left.is_empty() {
        text.push_str(&format!(
            "\n\n{} left recognised, invisible over the scan:",
            plural(left.len(), "1 line", "{n} lines")
        ));
        for s in left.iter().take(12) {
            text.push('\n');
            text.push_str(s);
        }
        if left.len() > 12 {
            text.push_str("\n…");
        }
    }
    push_skipped(&mut text, &skipped);
    text
}

/// Summary of making one scanned page's text editable as editing started on its print
/// (#347), for a toast: the lines written, and those left as scanned with why. `changed`: the
/// page was read first, so its text can be searched even when none of its lines is written.
pub(super) fn page_editable_summary(report: &[(usize, OcrResult)], changed: bool) -> String {
    editable_said(report, changed, None)
}

/// Summary of making the text in one area editable (#369), a picture's when `picture`, for a
/// toast, as [`page_editable_summary`] says a page's.
pub(super) fn area_editable_summary(
    report: &[(usize, OcrResult)],
    changed: bool,
    picture: bool,
) -> String {
    editable_said(report, changed, Some(picture))
}

/// [`page_editable_summary`], or with `picture` [`area_editable_summary`].
fn editable_said(report: &[(usize, OcrResult)], changed: bool, picture: Option<bool>) -> String {
    let Some((p, r)) = report.first() else {
        let whose = match picture {
            None => "The page's",
            Some(true) => "The picture's",
            Some(false) => "The area's",
        };
        return format!("{whose} text wasn't made editable");
    };
    let n = p + 1;
    // Whose text, where its lines are, and how lines not written are left: one, and more.
    let (scanned, kept) = (["as scanned"; 2], ["as it was", "as they were"]);
    let (whose, on, left_as) = match picture {
        None => (format!("Page {n}'s"), format!("on page {n}"), scanned),
        Some(true) => ("The picture's".into(), "in the picture".into(), kept),
        Some(false) => ("The area's".into(), "in the area".into(), kept),
    };
    let (lines, fonts, left, tilt, unchecked) = match r {
        OcrResult::Converted {
            lines,
            fonts,
            left,
            tilt,
            unchecked,
        } => (*lines, fonts, left, tilt.as_ref(), *unchecked),
        OcrResult::Skipped(why) => return format!("{whose} text wasn't made editable: {why}"),
        OcrResult::Added { .. } | OcrResult::Removed { .. } => {
            return format!("{whose} text wasn't made editable")
        }
    };
    let why = match left.first() {
        Some((_, why)) if left.iter().all(|l| &l.1 == why) => Some(why.as_str()),
        _ => None,
    };
    if lines == 0 {
        let mut text = format!("No line {on} could be made editable");
        match why {
            Some(why) => text.push_str(&format!(": {why}")),
            None if left.len() > 1 => text.push_str(", for several reasons"),
            None => {}
        }
        if changed {
            text.push_str("; its text was recognised, so it can be searched and copied");
        }
        if let Some(t) = tilt {
            text.push_str(&format!("; the page was {}", tilt_words(t)));
        }
        return text;
    }
    let s = if lines == 1 { "" } else { "s" };
    let mut text = format!("{whose} text made editable: {lines} line{s}");
    if !fonts.is_empty() {
        let fonts: Vec<&str> = fonts.iter().map(String::as_str).collect();
        text.push_str(&format!(" in {}", short_list(&fonts)));
    }
    let [one, more] = left_as;
    match (left.len(), why) {
        (0, _) => {}
        (1, Some(why)) => text.push_str(&format!("; one left {one} because {why}")),
        (k, Some(why)) => text.push_str(&format!("; {k} left {more}, each because {why}")),
        (k, None) => text.push_str(&format!("; {k} left {more}, for several reasons")),
    }
    if let Some(t) = tilt {
        text.push_str(&format!("; the page was {}", tilt_words(t)));
    }
    match unchecked {
        0 => {}
        1 => text.push_str("; one word was read unsurely: read it over"),
        k => text.push_str(&format!("; {k} words were read unsurely: read them over")),
    }
    text
}

/// How a page made editable was tilted (#352), as "straightened 2.5°" or "tilted 2.5°, not
/// straightened: why".
fn tilt_words(t: &Tilt) -> String {
    match t {
        Tilt::Straightened(a) => format!("straightened {:.1}°", a.abs()),
        Tilt::Left(a, why) => format!("tilted {:.1}°, not straightened: {why}", a.abs()),
    }
}

/// The text of pages `idx` made editable (#229) with the recogniser `ocr` makes, in `fonts`
/// (#349): whether the pages changed (one read first has, even when none of its lines is
/// written), and the report.
fn editable_pages(
    p: &mut Pdf,
    idx: &[usize],
    ocr: impl FnOnce() -> limarepdf_core::Result<Ocr>,
    fonts: EditableFonts,
) -> limarepdf_core::Result<(bool, Vec<(usize, OcrResult)>)> {
    let ocr = ocr()?;
    let drawn = |p: &Pdf| {
        let ids = p.page_ids();
        (idx.iter())
            .map(|&i| p.doc.get_page_content(ids[i]))
            .collect::<Vec<_>>()
    };
    let was = drawn(p);
    let report = p.ocr_to_text(idx, &ocr, fonts)?;
    Ok((drawn(p) != was, report))
}

/// The text in an area (page, 0-based; box in displayed-page points) made editable (#369)
/// with the recogniser `ocr` makes, in `fonts`, read first when it has no recognised text:
/// whether its page changed (one read first has, even when none of its lines is written), and
/// the report.
fn editable_area(
    p: &mut Pdf,
    (page, rect): (usize, [f32; 4]),
    ocr: impl FnOnce() -> limarepdf_core::Result<Ocr>,
    fonts: EditableFonts,
) -> limarepdf_core::Result<(bool, Vec<(usize, OcrResult)>)> {
    let ocr = ocr()?;
    let drawn = |p: &Pdf| (p.page_ids().get(page)).map(|&id| p.doc.get_page_content(id));
    let was = drawn(p);
    let report = p.ocr_areas_to_text(&[(page, rect)], &ocr, fonts)?;
    Ok((drawn(p) != was, report))
}

pub(super) fn push_skipped(text: &mut String, skipped: &[String]) {
    if skipped.is_empty() {
        return;
    }
    text.push_str("\n\n");
    text.push_str(&plural(
        skipped.len(),
        "1 page left as it was:",
        "{n} pages left as they were:",
    ));
    for s in skipped.iter().take(12) {
        text.push('\n');
        text.push_str(s);
    }
    if skipped.len() > 12 {
        text.push_str("\n…");
    }
}

impl App {
    /// A language file for OCR to add. Never the system's chooser in tests.
    #[cfg(not(test))]
    pub(super) fn pick_ocr_language() -> Option<PathBuf> {
        let d = Self::chooser_starting(None);
        Self::pick_file(d.add_filter("OCR language files (.onnx)", &["onnx"]))
    }

    #[cfg(test)]
    pub(super) fn pick_ocr_language() -> Option<PathBuf> {
        None
    }

    /// Adds the language file `file` for OCR (#228), refused unless it is one published for
    /// a language, and reads that language from now on; says what was added, or why not.
    pub(super) fn add_ocr_language(&mut self, ctx: &egui::Context, file: &Path) {
        let not_added = "Language file not added";
        let Some(folder) = self.settings.ocr_languages_folder() else {
            let text = "LimarePDF has no settings folder to keep language files in.".into();
            self.show(Dialog::Message(not_added.into(), text));
            return;
        };
        match LanguageFiles::new(folder).add(file) {
            Ok(l) => {
                self.settings.ocr_language = l;
                self.settings.save();
                self.ocr_readable = ocr_readable(&self.settings);
                let text = format!("Added the language file for {}", l.name());
                self.notify(ctx, self.active, text, false);
            }
            Err(e) => self.show(Dialog::Message(not_added.into(), format!("{e:#}"))),
        }
    }

    /// Removes the language file of the language OCR reads (#228).
    pub(super) fn remove_ocr_language(&mut self, ctx: &egui::Context) {
        let l = self.settings.ocr_language;
        let Some(folder) = self.settings.ocr_languages_folder() else {
            return;
        };
        match LanguageFiles::new(folder).remove(l) {
            Ok(_) => {
                self.ocr_readable = ocr_readable(&self.settings);
                let text = format!("Removed the language file for {}", l.name());
                self.notify(ctx, self.active, text, false);
            }
            Err(e) => {
                let title = "Language file not removed".into();
                self.show(Dialog::Message(title, format!("{e:#}")));
            }
        }
    }

    /// Whether OCR reads the language chosen, its file looked for again (a file may have
    /// been added with the command line since). Without its file, the Recognise text (OCR)
    /// section shows, which says how to add it, and false: every way to recognise or make
    /// text editable asks this first (#391).
    pub(super) fn ocr_ready(&mut self) -> bool {
        self.ocr_readable = ocr_readable(&self.settings);
        let ready = self.ocr_readable.contains(&self.settings.ocr_language);
        if !ready {
            self.reveal(Section::Ocr);
        }
        ready
    }

    /// Recognise the text in an area of the active tab's page (displayed-page points), a box
    /// dragged with the area tool or a picture's (`picture`, #226), in the background. While
    /// a task runs the area isn't read, and a toast says to try again. Without the language's
    /// file the OCR section shows, which says how to add it.
    pub(super) fn recognise_area(
        &mut self,
        ctx: &egui::Context,
        (page, rect, picture): (usize, [f32; 4], bool),
    ) {
        if self.busy {
            let area = if picture { "picture" } else { "area" };
            let text = format!(
                "The {area} wasn't read: wait for the task under way to finish, then try again"
            );
            self.notify(ctx, self.active, text, false);
            return;
        }
        if !self.ocr_ready() {
            return;
        }
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        self.spawn_job(ctx, OCR_AREA_JOB, Vec::new(), move |p| {
            Ok(area_summary(
                &p.ocr_areas(&[(page, rect)], &ocr()?)?,
                picture,
            ))
        });
        if self.busy {
            self.area_read = Some((page, rect, picture));
        }
    }

    /// Make the text in an area of the active tab's page editable (#369), a picture's when
    /// `picture`, in the background, read first when it has no recognised text; said in a
    /// toast, with Undo. `click`: editing started on the picture there, and its line opens when
    /// it is done. While a task runs nothing starts, and a toast says to try again. Without the
    /// language's file the OCR section shows, which says how to add it.
    pub(super) fn make_area_editable(
        &mut self,
        ctx: &egui::Context,
        (page, rect): (usize, [f32; 4]),
        picture: bool,
        click: Option<ScanClick>,
    ) {
        if self.busy {
            let text = "The text wasn't made editable: wait for the task under way to finish, \
                        then try again"
                .into();
            self.notify(ctx, self.active, text, false);
            return;
        }
        if !self.ocr_ready() {
            return;
        }
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        let fonts = s.ocr_fonts;
        self.spawn_job(ctx, OCR_AREA_EDIT_JOB, Vec::new(), move |p| {
            let (changed, report) = editable_area(p, (page, rect), ocr, fonts)?;
            Ok((changed, area_editable_summary(&report, changed, picture)))
        });
        if self.busy {
            self.scan_click = click;
        }
    }

    /// Make the text of the active tab's pages `idx` editable (#229) in the background, said
    /// in a message when done.
    pub(super) fn make_editable(&mut self, ctx: &egui::Context, idx: Vec<usize>) {
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        let fonts = s.ocr_fonts;
        self.spawn_job(ctx, OCR_TEXT_JOB, Vec::new(), move |p| {
            let (changed, report) = editable_pages(p, &idx, ocr, fonts)?;
            Ok((changed, editable_summary(&report)))
        });
    }

    /// Make the text of the page clicked editable, editing having started on its print
    /// (#347), in the background; the line clicked opens when it is done. While a task runs
    /// nothing starts, and a toast says to try again. Without the language's file the OCR
    /// section shows, which says how to add it.
    pub(super) fn make_page_editable(&mut self, ctx: &egui::Context, c: ScanClick) {
        // On a picture: its text alone (#369).
        if let Some(b) = c.area {
            return self.make_area_editable(ctx, (c.page, b), true, Some(c));
        }
        if self.busy {
            let text = "The page's text wasn't made editable: wait for the task under way to \
                        finish, then try again"
                .into();
            self.notify(ctx, self.active, text, false);
            return;
        }
        if !self.ocr_ready() {
            return;
        }
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        let fonts = s.ocr_fonts;
        self.spawn_job(ctx, OCR_EDIT_JOB, Vec::new(), move |p| {
            let (changed, report) = editable_pages(p, &[c.page], ocr, fonts)?;
            Ok((changed, page_editable_summary(&report, changed)))
        });
        if self.busy {
            self.scan_click = Some(c);
        }
    }
}

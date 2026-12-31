//! Every user-facing command, defined once. The menu, the top bar, the command palette
//! (Ctrl+Shift+P) and the keyboard shortcuts are all built from [`ACTIONS`]; what a command
//! does is in `App::act`.

use crate::editor::{Align, Aligns, Axis, Extent, TextAlign, Tool, Turn};
use crate::icon;
use crate::markup::{self, Mark};
use crate::menu;
use crate::selection::{ObjKind, Selection, Toward};
use crate::settings::{Accent, Layout, PageLook};
use crate::signing::SignPick;
use crate::theme;
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, ThemePreference};
use limarepdf_core::page_colours::PageColours;
use limarepdf_core::{Flip, LineSpacing, NewField, Order, ReviewState, SignRole};

/// A command. Running one goes through `App::act`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Open,
    /// Open the nth file in the recent-files list (of those that still exist). Built
    /// from the list at run time, so not in [`ACTIONS`].
    OpenRecent(usize),
    /// Empty the recent-files list. Shown with the list, so not in [`ACTIONS`].
    ClearRecent,
    /// Open a new document of one blank page, on the region's paper (NEW-09).
    NewBlank,
    NewFromImages,
    Save,
    SaveAs,
    /// Make the pictures smaller, with a preview (ENH-19): File > Reduce file size….
    ReduceSize,
    /// Read the document's file again, as it now is on disk, after asking when there are
    /// unsaved changes.
    Reload,
    ExportImages,
    ExportText,
    /// Save every picture the pages show to a folder (NEW-09's stage 2).
    SaveAllImages,
    Print,
    /// Print, opened as Word's Print preview opens it: the same dialog, with its preview.
    PrintPreview,
    CloseTab,
    /// Bring the open document after the one in front to the front (the first after the
    /// last), or the one before it, as Ctrl+Tab goes through a web browser's tabs.
    NextDocument,
    PrevDocument,
    /// Keep recovery copies of documents with unsaved changes, or stop.
    ToggleRecovery,
    /// Show, in the file manager, the recovery file the active tab's notice names. Offered
    /// by the notice, so not in [`ACTIONS`].
    ShowRecoveryFile,
    Quit,
    Undo,
    Redo,
    /// Copy: what is selected in the text being typed, else the selected words, else the
    /// selected lines of page text; the form fields selected (#402).
    Copy,
    /// Cut: what [`Act::Copy`] copies, copied and then taken out.
    Cut,
    /// Paste into the text being typed on the page, at its caret; form fields copied on the
    /// page.
    Paste,
    /// Put a copy of each form field selected beside it (#402), the clipboard left as it is.
    Duplicate,
    /// Copy fields to other pages… (#402): the selected form fields put on other pages, as
    /// the same field or separate ones, as asked.
    CopyToPages,
    /// Detect fields… (#234): fields made where the pages asked for draw blanks to fill in.
    DetectFields,
    SelectAllText,
    /// Select every object on the page in front, with the arrow.
    SelectAllObjects,
    /// Select every page, in Organise.
    SelectAllPages,
    /// Print the selected words, as cropped pages or as plain text.
    PrintSelection,
    /// Save the selected words as a PDF (cropped pages or plain text) or a text file.
    SaveSelection,
    /// Bold on or off for the selected words, or the lines selected with the arrow, by
    /// Word's rule: all bold becomes not bold, anything else all bold.
    Bold,
    /// Italic on or off, as [`Act::Bold`].
    Italic,
    /// Underline on or off, as [`Act::Bold`] (NEW-07).
    Underline,
    /// Strikethrough on or off, as [`Act::Bold`].
    Strikethrough,
    /// Align the text's paragraph left, centred, right or justified, as Word's Paragraph
    /// group's buttons: one already so goes back to left (NEW-15).
    AlignText(TextAlign),
    /// Move the left indent of the paragraph being edited in to the next stop, half an inch
    /// on (Word's Increase indent, `true`), or back to the stop before (Decrease indent), its
    /// first line with it (#241).
    Indent(bool),
    /// Move the lines after the first of the paragraph being edited in to the next stop, a
    /// hanging indent (Word's Ctrl+T, `true`), or back to the stop before (Ctrl+Shift+T), its
    /// first line staying where it starts.
    HangingIndent(bool),
    /// Set the paragraph being edited's line spacing to one of Word's by name.
    LineSpacing(LinePreset),
    /// Open the inspector's Indents and spacing, for the paragraph's in full (Word's Line
    /// spacing options…).
    ParagraphOptions,
    /// Mark the selected words, in the colour last chosen for the kind.
    Mark(Mark),
    /// Choose the colour for highlights, or (`line`) for the other marks: an index into
    /// [`crate::markup::HIGHLIGHTS`] or [`crate::markup::LINES`]. Shown in the markup
    /// menu, so not in [`ACTIONS`].
    MarkColor {
        line: bool,
        index: usize,
    },
    /// Add a link to the selected words, or change the selected link, in the Insert link
    /// window; with neither, turn the Link tool on or off (ENH-17).
    Link,
    /// Change where the selected link goes, or its look, in the Edit link window.
    EditLink,
    /// Follow the selected link, as clicking it with the read tool does.
    OpenLink,
    /// Copy the selected link's web or email address.
    CopyLinkAddress,
    /// Remove the selected link, leaving the page as it is.
    RemoveLink,
    /// Mark the selected words for redaction.
    MarkRedact,
    /// Mark the results of the last search ticked in Search results for redaction.
    MarkResultsRedact,
    /// Find phone numbers, email addresses and other text by its form to mark for redaction:
    /// Search results with Find's Patterns (#254).
    MarkPatternsRedact,
    /// Add a pattern of your own for Search to find, in the Add a pattern window (#254).
    AddPattern,
    /// Make lists of redaction codes of your own, in the Redaction codes window (#253).
    RedactionCodes,
    /// Remove everything under the redaction marks, after asking.
    ApplyRedactions,
    /// Draw the fill-and-sign items into the pages, after asking.
    FinishSigning,
    /// Choose kinds of hidden information (metadata, scripts…) to remove.
    RemoveHidden,
    /// Set the name written into comments and markup.
    CommentName,
    /// Set the selected comment's review status, as Acrobat's Set Status (#244): one more
    /// state under the comment name, the earlier ones kept as its history.
    SetStatus(ReviewState),
    /// Tick the selected comment, or take the tick off: the comment name's own, as Acrobat's
    /// check marks (#244).
    Tick,
    /// A point on the side of the selected polygon or polyline right-clicked, there; and the
    /// point right-clicked deleted (#243). In its right-click menu only.
    AddPoint,
    DeletePoint,
    /// Open the selected file attachment's file (#245): a PDF in a tab of its own, any other
    /// file with the system's app for it after a warning; programs and scripts never.
    OpenAttached,
    /// Save the selected file attachment's file where the user chooses (#245).
    SaveAttached,
    /// Delete the selected objects, or the selected pages.
    DeleteSelection,
    /// Lock the selected form field, so it can't be moved, changed or deleted until it is
    /// unlocked (#231); offered in its right-click menu.
    LockField,
    UnlockField,
    /// Give new fields of the selected form field's kind its look (#231), remembered between
    /// runs; offered in its right-click menu.
    UseFieldLook,
    /// Copy the text of the selected lines of page text, in reading order.
    CopyObjectText,
    /// Put the keyboard in the inspector's text box for the selected text object.
    EditObjectText,
    /// Go through the recognised words OCR was unsure of (#353), from the page in front:
    /// each one's line opens with it selected, recognised text shown.
    CheckUncertain,
    /// Take the uncertain word selected as read: its mark goes, its text stays (#353).
    AcceptUncertain,
    /// Move or resize the selected line of page text: the arrow tool, keeping it selected.
    MoveText,
    /// Edit the selected line's block as a paragraph, or the paragraph being edited a line
    /// at a time (Edit > Text flow's Paragraph; NEW-01).
    EditParagraph,
    /// Join the word of the line-end hyphen marked in the paragraph being edited.
    JoinHyphen,
    /// Keep the marked line-end hyphen in the paragraph being edited as a typed hyphen.
    KeepHyphen,
    /// The Fill and sign tool, putting this down next (its button's menu).
    SignWith(SignPick),
    /// The Fill and sign tool, with the Create window open for a new signature or
    /// initials.
    CreateSign(SignRole),
    /// Replace the selected image with one from a file.
    ReplaceImage,
    /// Crop the selected picture on the page, or stop cropping it (#239), as Word's Crop.
    CropImage,
    /// Save the selected picture as a file, as Word's Save as Picture (NEW-09's stage 2).
    SaveImage,
    DeleteObject,
    /// Move the selected object by this many points (×10 with Shift).
    Nudge(i8, i8),
    /// Line up the selected objects: two or more by each other, one alone by the page
    /// (Edit > Arrange's Align objects; NEW-08).
    Align(Align),
    /// Space out three or more selected objects evenly, the outer two staying.
    Distribute(Axis),
    /// Give the form fields selected the width, height or both of the one framed with
    /// handles (#402).
    SameSize(Extent),
    /// Put the selected objects in front of the others or behind them (Edit > Arrange's
    /// Order; #237).
    Order(Order),
    /// Turn the selected objects, each about its own middle (Edit > Arrange's Rotate; #238).
    Turn(Turn),
    /// Mirror the selected objects, each across the line through its own middle (Rotate's
    /// Flip horizontally and Flip vertically; #239).
    Flip(limarepdf_core::Flip),
    /// Snap objects moved or resized to the page's and the other objects' edges and
    /// middles, or not.
    ToggleSnap,
    /// Show lengths in these units: the rulers, and the boxes for places, sizes and margins
    /// (#242).
    Units(crate::units::Unit),
    /// Show rulers along the top and left of the pages, or hide them (#242).
    ToggleRulers,
    /// Show the grid over the pages, or hide it (#242).
    ToggleGrid,
    /// Snap what is moved or resized to the grid's lines while it shows, or not (#242).
    ToggleSnapGrid,
    /// Show the guides dragged onto the pages from the rulers, which what is moved or
    /// resized snaps to, or hide them (#242).
    ToggleGuides,
    /// Take away the guides on the page being read, or on the page of the guide whose menu
    /// it was chosen from (#242).
    ClearPageGuides,
    /// Take away the guides on every page (#242).
    ClearGuides,
    /// Move the moving end of the words selected (Shift with an arrow, Home or End).
    Extend(Toward),
    /// Cancel what is in progress: new text, a drawing tool, or the selection.
    Escape,
    Find,
    /// Go to the next match of the search, or the one before (F3, Shift+F3), from
    /// wherever the keyboard is; with nothing searched, Find.
    FindNext,
    FindPrevious,
    /// Search results with Replace's field (NEW-04a).
    Replace,
    /// Type Replace's text over the current match: Search results' Replace.
    ReplaceMatch,
    /// Replace every match of the search, reviewed first: Search results' Replace all
    /// (NEW-04b).
    ReplaceAll,
    ZoomIn,
    ZoomOut,
    /// Zoom to this percentage: the status bar's slider. Not in [`ACTIONS`].
    ZoomTo(u32),
    FitWidth,
    Actual,
    /// Show the document's pages as a grid to select, move, turn and remove them, or
    /// the pages again (NEW-14).
    Organise,
    NextPage,
    PrevPage,
    FirstPage,
    LastPage,
    /// The status bar's page box given the keyboard, its page selected to type over (#453).
    GoToPage,
    /// The page layout; Facing pages again, when on, goes back to continuous pages.
    Layout(Layout),
    /// In the facing layout, show the first page alone, or pair it with the second.
    ToggleCover,
    ToggleSide,
    /// Show the side panel's page thumbnails.
    PagesView,
    /// Show the side panel's search results.
    SearchView,
    /// Show the side panel's Bookmarks view.
    Bookmarks,
    Comments,
    /// Show the side panel's Form fields view: the fields by page in tab order (#231).
    FormFieldsView,
    /// Show the side panel's Spelling view, which goes through the comments' and form
    /// fields' words spelt wrongly (NEW-06; Word's Review > Spelling, F7).
    Spelling,
    /// Check spelling as you type, or not (Review > Proofing > Language).
    SpellAsYouType,
    /// Check spelling in the nth language of Review > Proofing > Language. Built from the
    /// dictionaries there are, so not in [`ACTIONS`].
    SpellingLanguage(usize),
    /// Add a spelling dictionary: a LibreOffice dictionary extension, or Hunspell's two files.
    AddDictionary,
    /// Select the comment before or after the selected one, as the Comments view lists
    /// them, and show its mark (Word's Review > Previous and Next).
    PrevComment,
    NextComment,
    /// Show the side panel's Signatures tab.
    Signatures,
    /// Ask the servers the active document's signatures' certificates name whether any was
    /// withdrawn (#252).
    CheckOnline,
    /// Add long-term validation to the active document: its window (#252).
    AddValidation,
    /// The details of the active document's nth digital signature. Opened from the
    /// Signatures tab or a signed field, so not in [`ACTIONS`].
    SignatureDetails(usize),
    /// Open the version of the document the nth signature signed, in a new tab. Not in
    /// [`ACTIONS`].
    SignedVersion(usize),
    /// The signers and certificate authorities trusted in LimarePDF.
    TrustedCertificates,
    /// Create, import, export and remove digital IDs.
    DigitalIds,
    /// Sign with a digital ID: choose the place, then the ID.
    SignDigital,
    /// Certify the document with a digital ID.
    Certify,
    /// The digital signature tool has its place: open the signing window. Not in
    /// [`ACTIONS`].
    DigitalPlaced,
    FlattenAnnots,
    ToggleInspector,
    /// Put the selection's controls in the inspector, or back in a bar by the selection.
    ToggleDock,
    ToggleHidden,
    /// Tint every form field, and outline the required ones.
    ToggleFields,
    /// Call pages by the document's page labels, or by their numbers.
    TogglePageLabels,
    /// Show the features planned but not built where they will be, greyed (ENH-41).
    TogglePlanned,
    /// The band's commands on one row, as icons, or full.
    ToggleCompact,
    /// The Minimal interface, one quiet row of commands, or the Full one (ENH-45).
    ToggleMinimal,
    /// The accent colour: the desktop's, or LimarePDF's.
    Accent(Accent),
    NextField,
    PrevField,
    /// Empty the form field with the keyboard.
    ClearField,
    ResetForm,
    /// Fill the form in from a form data file (FDF, XFDF; a sheet, #428), or save its values
    /// as one (#233).
    ImportFormData,
    ExportFormData,
    /// Put filled-in forms' values into one sheet, a row each (#428): with or without a
    /// document.
    GatherFormData,
    FlattenForm,
    Theme(ThemePreference),
    /// How pages are coloured on screen (display only).
    PageColours(PageLook),
    /// Page colour modes recolour pictures too.
    TogglePicturesToo,
    Palette,
    /// Move the keyboard to the next region of the window (F6), or the one before
    /// (Shift+F6): see [`crate::regions`].
    NextRegion,
    PrevRegion,
    Tool(Tool),
    RotR,
    RotL,
    Crop,
    /// Resize the pages to a paper size (#248): the inspector's Resize pages.
    Resize,
    Delete,
    RemoveBlank,
    Extract,
    Blank,
    InsertImages,
    /// Insert the pages of other PDFs where the insertion bar is in Organise, else after
    /// the selected pages or the current page.
    InsertPdf,
    /// Move the selected pages, as Word moves paragraphs with Alt+Shift and an arrow.
    MovePages(PageMove),
    Scans,
    Ocr,
    /// Make the document's scanned text editable, as the OCR section's Make text editable
    /// does for every page (#347). Offered by the scan notice, so not in [`ACTIONS`].
    OcrToText,
    Merge,
    Split,
    /// Open the inspector's page labels for the selected pages, or the current page.
    PageLabels,
    HeaderFooter,
    Watermark,
    Props,
    Security,
    /// The Settings window (ENH-49): what is set for every document, in one place.
    Settings,
    /// Open the user guide, or the issues page to report a problem, in the browser.
    UserGuide,
    ReportProblem,
    About,
}

/// A line spacing by name, as Word's Line spacing button lists them (#241): multiples of the
/// font's own line height.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinePreset {
    Single,
    OneFifteen,
    OneHalf,
    Double,
}

impl LinePreset {
    /// The spacing it names, one of [`LineSpacing::PRESETS`].
    pub fn spacing(self) -> LineSpacing {
        LineSpacing::Multiple(LineSpacing::PRESETS[self as usize])
    }
}

/// How far Increase and Decrease indent, and a hanging indent's keys, move an indent: half an
/// inch, Word's default stops.
pub const INDENT_STEP: f32 = 36.0;

/// Where [`Act::MovePages`] moves the selected pages: a place earlier or later, a row up or
/// down (in Organise's grid; in the thumbnails a row is a page), or to the start or end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageMove {
    Earlier,
    Later,
    Up,
    Down,
    Start,
    End,
}

impl Act {
    /// Whether the command uses the document as it is: changes, saves, prints, exports or
    /// signs it, or asks a question about it. What is being typed goes into the document
    /// first (BUG-01). Commands that only show something, open a section of the inspector
    /// or choose a tool leave the typing as it is; closing asks about it.
    pub fn uses_document(self) -> bool {
        match self {
            Act::Save
            | Act::SaveAs
            | Act::ReduceSize
            | Act::Reload
            | Act::ExportText
            | Act::SaveAllImages
            | Act::SaveImage
            | Act::Print
            | Act::PrintPreview
            | Act::PrintSelection
            | Act::SaveSelection
            | Act::Bold
            | Act::Italic
            | Act::Underline
            | Act::Strikethrough
            | Act::AlignText(_)
            | Act::CheckUncertain
            | Act::AcceptUncertain
            | Act::Undo
            | Act::Redo
            | Act::Mark(_)
            | Act::Link
            | Act::EditLink
            | Act::RemoveLink
            | Act::MarkRedact
            | Act::MarkResultsRedact
            | Act::ReplaceMatch
            | Act::ReplaceAll
            | Act::ApplyRedactions
            | Act::FinishSigning
            | Act::RemoveHidden
            | Act::SetStatus(_)
            | Act::Tick
            | Act::AddPoint
            | Act::DeletePoint
            | Act::OpenAttached
            | Act::SaveAttached
            | Act::DeleteSelection
            | Act::LockField
            | Act::UnlockField
            | Act::UseFieldLook
            | Act::Cut
            | Act::Duplicate
            | Act::CopyToPages
            | Act::DetectFields
            | Act::MoveText
            | Act::ReplaceImage
            | Act::CropImage
            | Act::DeleteObject
            | Act::Nudge(..)
            | Act::Align(_)
            | Act::Distribute(_)
            | Act::SameSize(_)
            | Act::Order(_)
            | Act::Turn(_)
            | Act::Flip(_)
            | Act::ClearPageGuides
            | Act::ClearGuides
            | Act::SignDigital
            | Act::Certify
            | Act::DigitalPlaced
            | Act::AddValidation
            | Act::FlattenAnnots
            | Act::ResetForm
            | Act::ImportFormData
            | Act::ExportFormData
            | Act::FlattenForm
            | Act::RotR
            | Act::RotL
            | Act::Delete
            | Act::RemoveBlank
            | Act::Extract
            | Act::Blank
            | Act::InsertImages
            | Act::InsertPdf
            | Act::MovePages(_)
            | Act::OcrToText
            | Act::Merge => true,
            Act::Open
            | Act::OpenRecent(_)
            | Act::ClearRecent
            | Act::NewBlank
            | Act::NewFromImages
            | Act::ExportImages
            | Act::CloseTab
            | Act::NextDocument
            | Act::PrevDocument
            | Act::ToggleRecovery
            | Act::ShowRecoveryFile
            | Act::GatherFormData
            | Act::Quit
            | Act::OpenLink
            | Act::CopyLinkAddress
            | Act::Copy
            | Act::Paste
            | Act::SelectAllText
            | Act::SelectAllObjects
            | Act::SelectAllPages
            | Act::MarkColor { .. }
            | Act::CommentName
            | Act::RedactionCodes
            | Act::MarkPatternsRedact
            | Act::AddPattern
            | Act::CopyObjectText
            | Act::EditObjectText
            | Act::EditParagraph
            | Act::JoinHyphen
            | Act::KeepHyphen
            | Act::SignWith(_)
            | Act::CreateSign(_)
            | Act::Escape
            | Act::Find
            | Act::FindNext
            | Act::FindPrevious
            | Act::Replace
            | Act::ZoomIn
            | Act::ZoomOut
            | Act::ZoomTo(_)
            | Act::FitWidth
            | Act::Actual
            | Act::Organise
            | Act::NextPage
            | Act::PrevPage
            | Act::FirstPage
            | Act::LastPage
            | Act::GoToPage
            | Act::Extend(_)
            | Act::Layout(_)
            | Act::ToggleCover
            | Act::ToggleSide
            | Act::PagesView
            | Act::SearchView
            | Act::Bookmarks
            | Act::Comments
            | Act::FormFieldsView
            | Act::Spelling
            | Act::SpellAsYouType
            | Act::SpellingLanguage(_)
            | Act::AddDictionary
            | Act::PrevComment
            | Act::NextComment
            | Act::Signatures
            | Act::CheckOnline
            | Act::SignatureDetails(_)
            | Act::SignedVersion(_)
            | Act::TrustedCertificates
            | Act::DigitalIds
            | Act::ToggleInspector
            | Act::ToggleDock
            | Act::ToggleHidden
            | Act::ToggleFields
            | Act::TogglePageLabels
            | Act::TogglePlanned
            | Act::ToggleCompact
            | Act::ToggleMinimal
            | Act::ToggleSnap
            | Act::Units(_)
            | Act::ToggleRulers
            | Act::ToggleGrid
            | Act::ToggleSnapGrid
            | Act::ToggleGuides
            | Act::Accent(_)
            | Act::NextField
            | Act::PrevField
            | Act::ClearField
            | Act::Theme(_)
            | Act::PageColours(_)
            | Act::TogglePicturesToo
            | Act::Palette
            | Act::NextRegion
            | Act::PrevRegion
            | Act::Tool(_)
            | Act::Crop
            | Act::Resize
            | Act::Split
            | Act::PageLabels
            | Act::HeaderFooter
            | Act::Watermark
            | Act::Props
            | Act::Security
            | Act::Scans
            | Act::Ocr
            | Act::Settings
            | Act::UserGuide
            | Act::ReportProblem
            | Act::About => false,
            // The paragraph being edited, which stays open, as an alignment there does.
            Act::Indent(_)
            | Act::HangingIndent(_)
            | Act::LineSpacing(_)
            | Act::ParagraphOptions => false,
        }
    }
}

/// Where the check of the active document's digital signatures is ([`Ctx::sig_check`]).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum SigCheck {
    /// It has no digital signatures, or there is no document.
    #[default]
    None,
    /// They are being checked.
    Pending,
    /// They couldn't be checked.
    Failed,
    /// Checked, and their certificates' servers are being asked.
    Asking,
    /// Checked, with nothing being asked.
    Ready,
}

/// What the commands' conditions are checked against, taken once per frame.
#[derive(Clone, Copy, Default)]
pub struct Ctx {
    /// A document is open.
    pub doc: bool,
    /// How many documents are open.
    pub docs: usize,
    /// The document was opened from or saved to a file.
    pub file: bool,
    /// A background job (OCR, optimising, exporting, printing) is running: another waits.
    pub busy: bool,
    /// A background job is changing this document (OCR, Detect fields, Remove blank pages,
    /// Replace all): changes to it wait, as one made meanwhile would throw the job's result
    /// away (#444). Other documents' don't.
    pub held: bool,
    /// Form data is being gathered into a sheet (#428), with or without a document.
    pub gathering: bool,
    /// The active tab's save is being written.
    pub saving: bool,
    /// The document is digitally signed (`Tab::signed`): its saves add the changes after
    /// what was signed.
    pub signed: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Words are selected with the read tool.
    pub words: bool,
    /// Objects are selected, one or several.
    pub object: bool,
    /// How many objects are selected.
    pub objects: usize,
    /// How many form fields are selected (#402).
    pub fields: usize,
    /// The document has more than one page.
    pub many_pages: bool,
    /// The selected objects can be moved with the current tool: page text only with the
    /// arrow, or just after it was added.
    pub object_moves: bool,
    /// What the selected object is, when one is selected.
    pub obj_kind: Option<ObjKind>,
    /// Some of the selected objects are lines of page text, visible or not.
    pub obj_text: bool,
    /// Some of the selected objects are lines of visible page text.
    pub obj_lines: bool,
    /// Every selected object is a line of page text, visible or not.
    pub obj_only_text: bool,
    /// Pages are selected in the thumbnails or Organise's grid.
    pub pages: bool,
    /// The active tab shows its pages as Organise's grid (NEW-14).
    pub organise: bool,
    /// Pages are cut or copied, in this tab or another, waiting to be pasted.
    pub cut: bool,
    pub tool: Option<Tool>,
    /// The Annotate button's tool, the one last used.
    pub annot_tool: Option<Tool>,
    pub side: bool,
    pub inspector: bool,
    /// The selection's controls are docked in the inspector.
    pub docked: bool,
    /// The active tab's zoom follows the width of the view.
    pub fit: bool,
    pub layout: Layout,
    /// See [`Act::ToggleCover`].
    pub cover: bool,
    pub hidden_text: bool,
    /// The document has form fields.
    pub form: bool,
    /// A form field has the keyboard.
    pub field: bool,
    /// The form field with the keyboard is a push button, which holds no value (#401).
    pub field_button: bool,
    pub fields_shown: bool,
    /// Spelling is checked as one types.
    pub spelling: bool,
    /// The word selected is a recognised word marked uncertain (#353).
    pub uncertain_word: bool,
    /// The language OCR reads (#228), and whether it can: the model built in reads it, or
    /// its language file has been added.
    pub ocr_language: limarepdf_core::OcrLanguage,
    pub ocr_ready: bool,
    /// The fonts Make text editable writes in (#349).
    pub ocr_fonts: limarepdf_core::EditableFonts,
    pub theme: ThemePreference,
    pub page_look: PageLook,
    pub pictures_too: bool,
    /// Recovery copies are kept.
    pub recovery: bool,
    /// See [`Act::TogglePageLabels`].
    pub page_labels: bool,
    /// See [`Act::TogglePlanned`].
    pub planned: bool,
    /// See [`Act::ToggleCompact`]: the setting, whatever a short window does.
    pub compact: bool,
    /// See [`Act::ToggleMinimal`].
    pub minimal: bool,
    /// See [`Act::ToggleSnap`].
    pub snap: bool,
    /// See [`Act::Units`].
    pub units: crate::units::Unit,
    /// See [`Act::ToggleRulers`].
    pub rulers: bool,
    /// See [`Act::ToggleGrid`] and [`Act::ToggleSnapGrid`], and the grid set.
    pub grid: bool,
    pub snap_grid: bool,
    pub grid_lines: crate::rulers::Grid,
    /// See [`Act::ToggleGuides`].
    pub guides: bool,
    /// The page [`Act::ClearPageGuides`] clears has guides, and any page has
    /// ([`Act::ClearGuides`]).
    pub page_guides: bool,
    pub any_guides: bool,
    pub accent: Accent,
    /// Text is being typed on the page: new text, a line of page text, a note or a text
    /// box, open whether or not it has the keyboard just now.
    pub typing: bool,
    /// A line or paragraph of page text is being edited on the page.
    pub line_edit: bool,
    /// Edit text shows pressed ([`crate::editor::Editor::edit_text_on`]).
    pub edit_text: bool,
    /// Paragraph editing is on: page text opens as paragraphs where it can be one.
    pub paragraph: bool,
    /// A paragraph is being edited, which the indents and line spacing act on (#241), and
    /// its line spacing.
    pub para_open: bool,
    pub para_line: Option<LineSpacing>,
    /// The paragraph being edited has a marked line-end hyphen at the right-click or the
    /// caret.
    pub hyphen: bool,
    /// What the alignment commands act on ([`crate::editor::Editor::aligns_text`]).
    pub aligns: Aligns,
    /// How the text the alignment commands act on is aligned, when it is all aligned alike
    /// ([`crate::editor::Editor::text_align`]).
    pub text_align: Option<TextAlign>,
    /// A link is selected (ENH-17), and whether it goes somewhere LimarePDF follows, and
    /// to a web or email address.
    pub link: bool,
    pub link_opens: bool,
    pub link_address: bool,
    /// An annotation is selected, or several (#246), how many, and whether any may not be
    /// changed.
    pub annot: bool,
    pub annots: usize,
    pub annot_locked: bool,
    /// The selected comment's status ([`ReviewState::None`] when none is set), or several's
    /// when they share it, and whether it has the comment name's tick, or each has (#244).
    pub annot_status: Option<ReviewState>,
    pub annot_ticked: bool,
    /// The selected comment is a file attachment whose file the document holds, and whether
    /// that file is of a type LimarePDF opens: not a program, a script, or a file with no
    /// type (#245).
    pub annot_file: bool,
    pub annot_opens: bool,
    /// Form fields are selected (#231, #402); whether any is locked, and whether every one
    /// can be moved, changed or deleted now (not locked, nor a signed signature field).
    pub field_sel: bool,
    pub field_locked: bool,
    pub field_changes: bool,
    /// The selected form field's look can be given to new fields: it isn't a push button.
    pub field_look: bool,
    /// The document's form is XFA-only: no form fields can be made in it.
    pub xfa_only: bool,
    /// The selected annotation can be moved with the current tool.
    pub annot_moves: bool,
    /// The selected annotation can be turned with the current tool by quarter turns, and by
    /// any angle: a text box turns by quarter turns only (#247).
    pub annot_turns: bool,
    pub annot_steps: bool,
    /// The selected polygon or polyline was right-clicked on a side, and on a point it can
    /// do without (#243).
    pub point_side: bool,
    pub point_corner: bool,
    /// Fill and sign items are on the pages, not yet finished.
    pub signing: bool,
    /// Where the check of the document's digital signatures is, for Check online.
    pub sig_check: SigCheck,
    /// Areas are marked for redaction, not yet applied.
    pub marked: bool,
    /// The crop is being set: the pages shown whole with their crop box (Crop).
    pub cropping: bool,
    /// The picture selected is being cropped (Crop image, #239).
    pub picture_crop: bool,
    /// The search shown, for the query and the document as they are, has a current match
    /// Replace can type over.
    pub found_match: bool,
    /// The search for the query as it is is still to run or come back for the document as
    /// it is now, or its current match to come.
    pub search_waits: bool,
    /// The search shown is still looking through the pages.
    pub search_running: bool,
    /// The markup colours last chosen; see [`Act::MarkColor`].
    pub highlight: usize,
    pub line: usize,
}

pub struct Action {
    pub act: Act,
    pub label: &'static str,
    /// Phosphor glyph, or "" for none.
    pub icon: &'static str,
    /// Shortcuts; the first is the one shown.
    pub keys: &'static [KeyboardShortcut],
    pub enabled: fn(&Ctx) -> bool,
    /// For on/off commands: whether it is on.
    pub checked: Option<fn(&Ctx) -> bool>,
    /// Longer explanation, shown on hover.
    pub hint: &'static str,
    /// Listed in the command search. Where it is in the File menu is [`crate::menu`]'s.
    pub palette: bool,
}

fn always(_: &Ctx) -> bool {
    true
}
fn doc(c: &Ctx) -> bool {
    c.doc
}
fn idle(c: &Ctx) -> bool {
    c.doc && !c.busy
}
/// Another open document to go to.
fn other_docs(c: &Ctx) -> bool {
    c.docs > 1
}
/// The document's file, which waits while it is saved.
fn file(c: &Ctx) -> bool {
    c.file && !c.busy && !c.saving
}
/// Reduce file size: not for a signed document, whose saves add to what was signed.
fn reducible(c: &Ctx) -> bool {
    c.doc && !c.busy && !c.saving && !c.signed
}
/// Signing, which replaces the tab with the signed file: not while the tab is saved.
fn signable(c: &Ctx) -> bool {
    c.doc && !c.busy && !c.saving
}
fn undo(c: &Ctx) -> bool {
    c.can_undo && !c.held
}
fn redo(c: &Ctx) -> bool {
    c.can_redo && !c.held
}
/// Words selected, for a task (printing or saving them).
fn words_idle(c: &Ctx) -> bool {
    c.words && !c.busy
}
/// Words selected, for a change to the document (#444).
fn words_editable(c: &Ctx) -> bool {
    c.words && !c.held
}
/// Something to copy: the text being typed (what is selected in it), words, objects (#240),
/// pages or form fields, to paste in this document or another.
fn copyable(c: &Ctx) -> bool {
    c.typing || c.words || c.object || ((c.pages || c.field_sel) && !c.busy)
}
/// Something to cut: what is selected in the text being typed, words, objects (#240) or
/// pages, to paste elsewhere; form fields that can be deleted (#402).
fn cuttable(c: &Ctx) -> bool {
    c.typing || ((c.words || c.object || c.pages) && !c.held) || field_moves(c)
}
/// Objects (#240) or form fields (#402) selected, which Duplicate copies.
fn duplicable(c: &Ctx) -> bool {
    c.object && !c.held || fields_copied(c)
}
/// Form fields selected, to copy where they are (#402): new fields, so not in an XFA-only
/// form.
fn fields_copied(c: &Ctx) -> bool {
    c.field_sel && !c.held && !c.xfa_only
}
/// Somewhere to paste: the text being typed, words to type over, pages cut or copied to put
/// here, or the page in view, for a picture on the system's clipboard (NEW-09's stage 3).
fn pasteable(c: &Ctx) -> bool {
    c.typing || ((c.words || c.cut || (c.doc && !c.organise)) && !c.held)
}
/// Pages selected, to move.
fn pages_selected(c: &Ctx) -> bool {
    c.pages && !c.held
}
/// A document to change, not while a task changes it (#444).
fn editable(c: &Ctx) -> bool {
    c.doc && !c.held
}
/// A current match to type over, the search for the document as it is now.
fn replaceable(c: &Ctx) -> bool {
    editable(c) && c.found_match && !c.search_waits
}
/// Every match found, the search for the document as it is now finished: a task, so not
/// while another runs.
fn all_replaceable(c: &Ctx) -> bool {
    replaceable(c) && !c.busy && !c.search_running
}
fn signing(c: &Ctx) -> bool {
    editable(c) && c.signing
}
/// Signatures checked, their certificates' servers not being asked already.
fn checkable_online(c: &Ctx) -> bool {
    c.doc && c.sig_check == SigCheck::Ready
}
/// The signatures checked and no task under way: what is added replaces the tab once saved,
/// as a signature does (#252).
fn validatable(c: &Ctx) -> bool {
    signable(c) && c.sig_check == SigCheck::Ready
}
fn marked(c: &Ctx) -> bool {
    editable(c) && c.marked
}
fn object(c: &Ctx) -> bool {
    c.object
}
/// An object or annotation that can be moved with the current tool.
fn nudgeable(c: &Ctx) -> bool {
    let link = c.link && c.tool == Some(Tool::Link);
    (c.object_moves || c.annot_moves || link || field_moves(c)) && !c.held
}
/// Form fields selected that can be moved: with the arrow or a field tool, none locked nor
/// signed.
fn field_moves(c: &Ctx) -> bool {
    c.field_sel && c.field_changes && !c.held
}
/// The form field tools (#231), in the order Create fields lists them, as Acrobat's.
pub const FIELD_TOOLS: [Act; 7] = [
    Act::Tool(Tool::Field(NewField::Text)),
    Act::Tool(Tool::Field(NewField::Checkbox)),
    Act::Tool(Tool::Field(NewField::Radio)),
    Act::Tool(Tool::Field(NewField::Dropdown)),
    Act::Tool(Tool::Field(NewField::List)),
    Act::Tool(Tool::Field(NewField::Button)),
    Act::Tool(Tool::Field(NewField::Signature)),
];

/// Create fields' menu: the tools, then Detect fields… (#234).
pub const CREATE_FIELDS: [Act; 8] = {
    let t = FIELD_TOOLS;
    [t[0], t[1], t[2], t[3], t[4], t[5], t[6], Act::DetectFields]
};

/// The form field tools (#231): not in an XFA-only form, whose fields LimarePDF can't make.
fn fields_made(c: &Ctx) -> bool {
    c.doc && !c.xfa_only && !c.held && !c.organise
}
/// Objects selected that the current tool can move, or form fields that can be (#402):
/// what Align lines up.
fn alignable(c: &Ctx) -> bool {
    (c.object_moves && !c.held) || field_moves(c)
}
/// Objects selected that the current tool can move (#237): what Order puts in front or
/// behind. Not form fields, which are always drawn above the page.
fn orderable(c: &Ctx) -> bool {
    c.object_moves && !c.held
}
/// Objects selected that the current tool can move (#238), or an annotation it can turn
/// (#247): what Rotate's quarter turns turn.
fn turnable(c: &Ctx) -> bool {
    (c.object_moves || c.annot_turns) && !c.held
}
/// What Alt and the arrows turn 15°: what [`turnable`] says, but a text box (#247).
fn steppable(c: &Ctx) -> bool {
    (c.object_moves || c.annot_steps) && !c.held
}
/// Objects selected that the current tool can move, but a line of text, which mirrored
/// couldn't be read or edited (#239). Not annotations.
fn flippable(c: &Ctx) -> bool {
    c.object_moves && !c.held && !lines_among(c)
}
/// Three or more of them, which Distribute spaces out.
fn distributable(c: &Ctx) -> bool {
    (c.object_moves && !c.held && c.objects >= 3) || (field_moves(c) && c.fields >= 3)
}
/// Two or more form fields that can be moved, which Same width, height and size match to
/// the one framed with handles (#402).
fn sizable(c: &Ctx) -> bool {
    field_moves(c) && c.fields >= 2
}
fn words_selected(c: &Ctx) -> bool {
    c.words
}
/// Page text selected with the read tool, which moves only with the arrow.
fn fixed_text(c: &Ctx) -> bool {
    one_line(c) && !c.object_moves
}
/// One line of page text selected.
fn one_line(c: &Ctx) -> bool {
    c.object && matches!(c.obj_kind, Some(ObjKind::Text | ObjKind::HiddenText))
}
/// Lines of page text among the selected objects.
fn lines_among(c: &Ctx) -> bool {
    c.object && c.obj_text
}
/// Selected words, or lines of visible page text among the selected objects: what Bold and
/// Italic change.
fn styleable(c: &Ctx) -> bool {
    (c.words || (c.object && c.obj_lines)) && !c.held
}
/// Text the text alignments act on (NEW-15): a paragraph or line being edited, selected
/// words, lines selected with the arrow, new text being typed, or a text box.
fn text_alignable(c: &Ctx) -> bool {
    !matches!(c.aligns, Aligns::Nothing | Aligns::Field) && !c.held
}
/// Text Justify acts on: page text. New text's lines each end at Enter, and a text box
/// can't keep justified text.
fn justifiable(c: &Ctx) -> bool {
    c.aligns == Aligns::PageText && !c.held
}
/// A paragraph being edited: what the indents and line spacing act on (#241).
fn paragraph_open(c: &Ctx) -> bool {
    c.para_open && !c.held
}
fn arrow_tool(c: &Ctx) -> bool {
    c.doc && c.tool == Some(Tool::Select) && !c.organise
}
/// Organise's grid shows the pages (NEW-14).
fn organising(c: &Ctx) -> bool {
    c.doc && c.organise
}
fn deletable(c: &Ctx) -> bool {
    let what = c.object || c.pages || (c.annot && !c.annot_locked) || c.words || c.link;
    (what && !c.held) || field_moves(c)
}
/// A comment is selected, to set its status or tick: a locked one too, as it can be answered
/// (#244).
fn comment_selected(c: &Ctx) -> bool {
    c.annot && !c.held
}
/// The selected comment's attached file can be saved, and opened ([`opens_attached`]).
fn file_selected(c: &Ctx) -> bool {
    c.annot_file && !c.held
}
fn opens_attached(c: &Ctx) -> bool {
    file_selected(c) && c.annot_opens
}
/// Why a program, a script or a file with no type isn't opened (#245, the plan's Q2).
pub const OPENS_NOT: &str = "LimarePDF doesn't open programs, scripts or files with no type: \
                             they could harm your computer. Save it instead.";
/// What a status's command says.
const STATUS_HINT: &str = "Set the selected comment's status, under your comment name. Its \
                           earlier statuses are kept, with who set them.";
fn image_object(c: &Ctx) -> bool {
    c.object && c.obj_kind == Some(ObjKind::Image)
}
/// The tools that select words: the read tool, and the Text tool with a drag.
fn text_tool(c: &Ctx) -> bool {
    matches!(c.tool, Some(Tool::Read | Tool::Text)) && !c.organise
}
fn any_tool(c: &Ctx) -> bool {
    c.doc && c.tool.is_some()
}

const C: Modifiers = Modifiers::COMMAND;
const CS: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const N: Modifiers = Modifiers::NONE;
const S: Modifiers = Modifiers::SHIFT;
const AS: Modifiers = Modifiers::ALT.plus(Modifiers::SHIFT);
/// Alt, Option on a Mac.
const A: Modifiers = Modifiers::ALT;
/// Ctrl itself, on a Mac too, where Cmd+Tab goes from app to app.
const CT: Modifiers = Modifiers::CTRL;
/// Cmd+Shift on a Mac only: a key the command has there and not elsewhere.
const MAC_CS: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: true,
    command: true,
};
const CTS: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);
const fn k(m: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(m, key)
}

/// Strikethrough's key: Cmd+Shift+X on a Mac, as Word for Mac has it; none elsewhere, as in
/// Word.
pub const STRIKE_KEY: KeyboardShortcut = k(MAC_CS, Key::X);

/// Print preview's keys: Word's Ctrl+F2 (⌘F2 on a Mac), and on Linux LibreOffice's
/// Ctrl+Shift+O first, as KDE takes Ctrl+F2 for its second desktop.
const PREVIEW_KEYS: &[KeyboardShortcut] = if cfg!(target_os = "linux") {
    &[k(CS, Key::O), k(C, Key::F2)]
} else {
    &[k(C, Key::F2)]
};

/// Why Compact commands is greyed in the Minimal interface (ENH-45).
pub const FULL_ONLY: &str = "Compact commands are for the Full interface's band.";

/// Minimal interface's keys: Word's Ctrl+F1, which folds its ribbon away, and on a Mac Word
/// for Mac's Option+Cmd+R. (KDE takes Ctrl+F1 for its first desktop: there the switch and
/// View reach it.)
const MINIMAL_KEYS: &[KeyboardShortcut] = if cfg!(target_os = "macos") {
    &[k(Modifiers::ALT.plus(Modifiers::COMMAND), Key::R)]
} else {
    &[k(C, Key::F1)]
};

/// Spelling's keys: Word's F7, and on a Mac Word for Mac's Option+Cmd+L.
const SPELLING_KEYS: &[KeyboardShortcut] = if cfg!(target_os = "macos") {
    &[k(Modifiers::ALT.plus(Modifiers::COMMAND), Key::L)]
} else {
    &[k(N, Key::F7)]
};

/// A command with the usual settings: listed in the menu and the palette, no
/// shortcut, icon, hint or separator. Fields are overridden with struct update syntax.
const BASE: Action = Action {
    act: Act::About,
    label: "",
    icon: "",
    keys: &[],
    enabled: doc,
    checked: None,
    hint: "",
    palette: true,
};

pub static ACTIONS: &[Action] = &[
    // ---------------------------------------------------------------- File
    Action {
        act: Act::Open,
        label: "Open…",
        icon: icon::FOLDER_OPEN,
        keys: &[k(C, Key::O)],
        enabled: always,
        ..BASE
    },
    Action {
        act: Act::NewBlank,
        label: "New blank document",
        // Not Insert blank page's (#462).
        icon: icon::FILE_DASHED,
        keys: &[k(C, Key::N)],
        enabled: always,
        hint: "Starts a new document of one blank page",
        ..BASE
    },
    Action {
        act: Act::NewFromImages,
        label: "Make a PDF from images…",
        icon: icon::IMAGES,
        enabled: always,
        ..BASE
    },
    Action {
        act: Act::Save,
        label: "Save",
        icon: icon::FLOPPY_DISK,
        keys: &[k(C, Key::S)],
        ..BASE
    },
    Action {
        act: Act::SaveAs,
        label: "Save As…",
        keys: &[k(CS, Key::S)],
        ..BASE
    },
    Action {
        act: Act::ReduceSize,
        label: "Reduce file size…",
        icon: icon::FILE_ARROW_UP,
        enabled: reducible,
        hint: "Makes the pictures smaller, with a preview of the result.",
        ..BASE
    },
    Action {
        act: Act::Reload,
        label: "Reload from disk",
        icon: icon::ARROWS_CLOCKWISE,
        enabled: file,
        hint: "Reads the file again as it now is, after asking when there are unsaved \
               changes, which reloading loses",
        ..BASE
    },
    Action {
        act: Act::ExportImages,
        label: "Export pages as images…",
        icon: icon::FILE_IMAGE,
        enabled: idle,
        ..BASE
    },
    Action {
        act: Act::ExportText,
        label: "Export text…",
        icon: icon::FILE_TEXT,
        ..BASE
    },
    Action {
        act: Act::SaveAllImages,
        label: "Save all images…",
        icon: icon::IMAGES,
        enabled: idle,
        hint: "Save every picture in the document to a folder, each as a file.",
        ..BASE
    },
    Action {
        act: Act::Print,
        label: "Print…",
        icon: icon::PRINTER,
        keys: &[k(C, Key::P)],
        enabled: idle,
        ..BASE
    },
    Action {
        act: Act::PrintPreview,
        label: "Print preview",
        icon: icon::PRINTER,
        keys: PREVIEW_KEYS,
        enabled: idle,
        hint: "See each sheet as it will print, with the paper size, orientation and scale.",
        ..BASE
    },
    Action {
        act: Act::CloseTab,
        label: "Close tab",
        icon: icon::X,
        keys: &[k(C, Key::W)],
        ..BASE
    },
    Action {
        act: Act::ToggleRecovery,
        label: "Keep recovery copies of unsaved changes",
        icon: icon::LIFEBUOY,
        enabled: always,
        checked: Some(|c| c.recovery),
        hint: "Keeps a private copy of each document with unsaved changes, about a minute \
               behind, so that LimarePDF can offer it back if it stops without closing \
               normally. Your own files are never changed. Not for password-protected \
               documents.",
        ..BASE
    },
    Action {
        act: Act::Quit,
        label: "Quit",
        icon: icon::SIGN_OUT,
        // Ctrl+Q, ⌘Q on a Mac, where the app menu's Quit takes it first and comes here too
        // (macos.rs, #437).
        keys: &[k(C, Key::Q)],
        enabled: always,
        ..BASE
    },
    // ---------------------------------------------------------------- Edit
    Action {
        act: Act::Undo,
        label: "Undo",
        icon: icon::ARROW_COUNTER_CLOCKWISE,
        keys: &[k(C, Key::Z)],
        enabled: undo,
        ..BASE
    },
    Action {
        act: Act::Redo,
        label: "Redo",
        icon: icon::ARROW_CLOCKWISE,
        keys: &[k(C, Key::Y), k(CS, Key::Z)],
        enabled: redo,
        ..BASE
    },
    Action {
        act: Act::Cut,
        label: "Cut",
        icon: icon::SCISSORS,
        keys: &[k(C, Key::X)],
        enabled: cuttable,
        hint: "Copy what is selected in the text being typed, else the selected words, and \
               take it out. Undo brings it back. Objects, pages or form fields selected are \
               cut to move them where you paste them, in this document or another.",
        ..BASE
    },
    Action {
        act: Act::Copy,
        label: "Copy",
        icon: icon::COPY,
        keys: &[k(C, Key::C)],
        enabled: copyable,
        hint: "Copy what is selected in the text being typed, else the selected words, or the \
               objects, pages or form fields selected, to paste in this document or another. \
               Other apps get the text of lines, and a picture of other objects as they show.",
        ..BASE
    },
    Action {
        act: Act::Paste,
        label: "Paste",
        icon: icon::CLIPBOARD_TEXT,
        // Shown, not matched: the system sends the key as a paste (App::type_over).
        keys: &[k(C, Key::V)],
        enabled: pasteable,
        hint: "Paste what was copied last, here or in another app, into the text being typed, \
               at its caret, or in place of the words selected. A picture or screenshot copied \
               goes in the middle of the page in view. Pages cut or copied go where the \
               insertion bar is in Organise, else after the selected pages. Objects and form \
               fields go on the page where they were, 10 points on from those copied on \
               theirs.",
        ..BASE
    },
    Action {
        act: Act::Duplicate,
        label: "Duplicate",
        icon: icon::COPY_SIMPLE,
        keys: &[k(C, Key::D)],
        enabled: duplicable,
        hint: "Put a copy of each selected object or form field 10 points right of and below \
               it. What you copied before stays to paste.",
        ..BASE
    },
    Action {
        act: Act::CopyToPages,
        label: "Copy fields to other pages…",
        icon: icon::FILES,
        enabled: |c| fields_copied(c) && c.many_pages,
        hint: "Put the selected form fields on other pages, where they are on their own: as \
               the same field, filled in once and shown on each page, or as separate fields.",
        ..BASE
    },
    Action {
        act: Act::SelectAllText,
        label: "Select all text on the page",
        icon: icon::SELECTION_ALL,
        keys: &[k(C, Key::A)],
        enabled: text_tool,
        ..BASE
    },
    Action {
        act: Act::SelectAllObjects,
        label: "Select all on the page",
        icon: icon::SELECTION_ALL,
        keys: &[k(C, Key::A)],
        enabled: arrow_tool,
        hint: "Every picture, shape and line of text on the page, to move, restyle or \
               delete together.",
        ..BASE
    },
    Action {
        act: Act::SelectAllPages,
        label: "Select all pages",
        icon: icon::SELECTION_ALL,
        keys: &[k(C, Key::A)],
        enabled: organising,
        ..BASE
    },
    Action {
        act: Act::Bold,
        label: "Bold",
        icon: icon::TEXT_B,
        keys: &[k(C, Key::B)],
        enabled: styleable,
        ..BASE
    },
    Action {
        act: Act::Italic,
        label: "Italic",
        icon: icon::TEXT_ITALIC,
        keys: &[k(C, Key::I)],
        enabled: styleable,
        ..BASE
    },
    Action {
        act: Act::Underline,
        label: "Underline",
        icon: icon::TEXT_UNDERLINE,
        keys: &[k(C, Key::U)],
        enabled: styleable,
        ..BASE
    },
    Action {
        act: Act::Strikethrough,
        label: "Strikethrough",
        icon: icon::TEXT_STRIKETHROUGH,
        keys: &[STRIKE_KEY],
        enabled: styleable,
        ..BASE
    },
    // Word's Paragraph group's alignments, with its keys (⌘ on a Mac, as Word for Mac).
    Action {
        act: Act::AlignText(TextAlign::Left),
        label: "Align left",
        icon: icon::TEXT_ALIGN_LEFT,
        keys: &[k(C, Key::L)],
        enabled: text_alignable,
        checked: Some(|c| c.text_align == Some(TextAlign::Left)),
        hint: "Line the paragraph's lines up along its left edge.",
        ..BASE
    },
    Action {
        act: Act::AlignText(TextAlign::Centre),
        label: "Centre",
        icon: icon::TEXT_ALIGN_CENTER,
        keys: &[k(C, Key::E)],
        enabled: text_alignable,
        checked: Some(|c| c.text_align == Some(TextAlign::Centre)),
        hint: "Centre the paragraph's lines between its edges.",
        ..BASE
    },
    Action {
        act: Act::AlignText(TextAlign::Right),
        label: "Align right",
        icon: icon::TEXT_ALIGN_RIGHT,
        keys: &[k(C, Key::R)],
        enabled: text_alignable,
        checked: Some(|c| c.text_align == Some(TextAlign::Right)),
        hint: "Line the paragraph's lines up along its right edge.",
        ..BASE
    },
    Action {
        act: Act::AlignText(TextAlign::Justified),
        label: "Justify",
        icon: icon::TEXT_ALIGN_JUSTIFY,
        keys: &[k(C, Key::J)],
        enabled: justifiable,
        checked: Some(|c| c.text_align == Some(TextAlign::Justified)),
        hint: "Spread the paragraph's lines from edge to edge, the last line left as it is.",
        ..BASE
    },
    // Word's Paragraph group's indents and line spacing (#241), with its keys.
    Action {
        act: Act::Indent(false),
        label: "Decrease indent",
        icon: icon::TEXT_OUTDENT,
        keys: &[k(CS, Key::M)],
        enabled: paragraph_open,
        hint: "Move the paragraph's left indent back half an inch.",
        ..BASE
    },
    Action {
        act: Act::Indent(true),
        label: "Increase indent",
        icon: icon::TEXT_INDENT,
        keys: &[k(C, Key::M)],
        enabled: paragraph_open,
        hint: "Move the paragraph's left indent in half an inch, inside its frame.",
        ..BASE
    },
    Action {
        act: Act::HangingIndent(true),
        label: "Hanging indent",
        keys: &[k(C, Key::T)],
        enabled: paragraph_open,
        hint: "Move the paragraph's lines after the first in half an inch, the first line \
               staying where it starts.",
        ..BASE
    },
    Action {
        act: Act::HangingIndent(false),
        label: "Reduce hanging indent",
        keys: &[k(CS, Key::T)],
        enabled: paragraph_open,
        hint: "Move the paragraph's lines after the first back half an inch.",
        ..BASE
    },
    Action {
        act: Act::LineSpacing(LinePreset::Single),
        label: "Single spacing",
        enabled: paragraph_open,
        checked: Some(|c| c.para_line == Some(LinePreset::Single.spacing())),
        hint: "Set the paragraph's lines one line apart: its font's own line height.",
        ..BASE
    },
    Action {
        act: Act::LineSpacing(LinePreset::OneFifteen),
        label: "1.15 lines",
        enabled: paragraph_open,
        checked: Some(|c| c.para_line == Some(LinePreset::OneFifteen.spacing())),
        hint: "Set the paragraph's lines 1.15 lines apart.",
        ..BASE
    },
    Action {
        act: Act::LineSpacing(LinePreset::OneHalf),
        label: "1.5 lines",
        enabled: paragraph_open,
        checked: Some(|c| c.para_line == Some(LinePreset::OneHalf.spacing())),
        hint: "Set the paragraph's lines one and a half lines apart.",
        ..BASE
    },
    Action {
        act: Act::LineSpacing(LinePreset::Double),
        label: "Double spacing",
        enabled: paragraph_open,
        checked: Some(|c| c.para_line == Some(LinePreset::Double.spacing())),
        hint: "Set the paragraph's lines two lines apart.",
        ..BASE
    },
    Action {
        act: Act::ParagraphOptions,
        label: "Line spacing options…",
        enabled: paragraph_open,
        hint: "Set the paragraph's indents, line spacing and the space before and after it in \
               the inspector.",
        ..BASE
    },
    Action {
        act: Act::PrintSelection,
        label: "Print selected text…",
        icon: icon::PRINTER,
        enabled: words_idle,
        ..BASE
    },
    Action {
        act: Act::SaveSelection,
        label: "Save selected text…",
        icon: icon::FLOPPY_DISK,
        enabled: words_idle,
        ..BASE
    },
    Action {
        act: Act::Mark(Mark::Highlight),
        label: "Highlight",
        icon: icon::HIGHLIGHTER,
        keys: &[k(CS, Key::H)],
        enabled: words_editable,
        hint: "Highlight the selected text, in the colour last chosen.",
        ..BASE
    },
    // Comments marking the words, named apart from the Underline and Strikethrough styles.
    Action {
        act: Act::Mark(Mark::Underline),
        label: "Underline comment",
        icon: icon::TEXT_UNDERLINE,
        enabled: words_editable,
        hint: "Mark the selected text with an underline comment, in the line colour last \
               chosen. The text itself isn't changed.",
        ..BASE
    },
    Action {
        act: Act::Mark(Mark::StrikeOut),
        label: "Strike-out comment",
        icon: icon::TEXT_STRIKETHROUGH,
        enabled: words_editable,
        hint: "Mark the selected text with a strike-out comment, in the line colour last \
               chosen. The text itself isn't changed.",
        ..BASE
    },
    Action {
        act: Act::Mark(Mark::Squiggly),
        label: "Squiggly underline",
        icon: icon::WAVE_SINE,
        enabled: words_editable,
        ..BASE
    },
    Action {
        act: Act::MarkRedact,
        label: "Mark for redaction",
        icon: icon::EYE_SLASH,
        enabled: words_editable,
        hint: "Mark the selected text to be removed for good when the marks are applied.",
        ..BASE
    },
    Action {
        act: Act::MarkResultsRedact,
        label: "Mark search results for redaction",
        icon: icon::EYE_SLASH,
        enabled: editable,
        hint: "Mark the matches of the last search ticked in Search results, all of them \
               unless some are unticked, to be removed when the marks are applied.",
        ..BASE
    },
    Action {
        act: Act::MarkPatternsRedact,
        label: "Mark patterns for redaction…",
        icon: icon::LIST_MAGNIFYING_GLASS,
        hint: "Find phone numbers, email addresses, card numbers, dates, identity numbers \
               and patterns of your own in Search results, to mark them for redaction.",
        ..BASE
    },
    Action {
        act: Act::AddPattern,
        label: "Add a pattern…",
        icon: icon::LIST_PLUS,
        enabled: always,
        hint: "Add a pattern of your own for Search to find, as a shape such as @@-#### or \
               as a regular expression.",
        ..BASE
    },
    Action {
        act: Act::RedactionCodes,
        label: "Redaction codes…",
        icon: icon::TAG,
        enabled: always,
        hint: "Make lists of redaction codes of your own, which a mark's Codes menu offers \
               to write over its area once applied.",
        ..BASE
    },
    Action {
        act: Act::CommentName,
        label: "Your name for comments…",
        icon: icon::USER,
        enabled: always,
        hint: "The name saved in comments and markup you add, so others see who made them.",
        ..BASE
    },
    // Acrobat's Set Status, in its order (#244): the status in use chosen.
    Action {
        act: Act::SetStatus(ReviewState::None),
        label: "None",
        enabled: comment_selected,
        checked: Some(|c| c.annot_status == Some(ReviewState::None)),
        hint: "Take the selected comment's status off. Its earlier statuses are kept, with \
               who set them.",
        ..BASE
    },
    Action {
        act: Act::SetStatus(ReviewState::Accepted),
        label: "Accepted",
        enabled: comment_selected,
        checked: Some(|c| c.annot_status == Some(ReviewState::Accepted)),
        hint: STATUS_HINT,
        ..BASE
    },
    Action {
        act: Act::SetStatus(ReviewState::Cancelled),
        label: "Cancelled",
        enabled: comment_selected,
        checked: Some(|c| c.annot_status == Some(ReviewState::Cancelled)),
        hint: STATUS_HINT,
        ..BASE
    },
    Action {
        act: Act::SetStatus(ReviewState::Completed),
        label: "Completed",
        enabled: comment_selected,
        checked: Some(|c| c.annot_status == Some(ReviewState::Completed)),
        hint: STATUS_HINT,
        ..BASE
    },
    Action {
        act: Act::SetStatus(ReviewState::Rejected),
        label: "Rejected",
        enabled: comment_selected,
        checked: Some(|c| c.annot_status == Some(ReviewState::Rejected)),
        hint: STATUS_HINT,
        ..BASE
    },
    Action {
        act: Act::Tick,
        label: "Tick",
        icon: icon::CHECK,
        enabled: comment_selected,
        checked: Some(|c| c.annot_ticked),
        hint: "A tick of your own on the selected comment, to keep track of it: others see \
               only their own ticks.",
        ..BASE
    },
    // A polygon's or polyline's right-click menu, as Acrobat's (#243).
    Action {
        act: Act::AddPoint,
        label: "Add point",
        icon: icon::PLUS,
        enabled: |c| c.point_side && !c.held,
        hint: "A point where the side was right-clicked, to move on its own.",
        palette: false,
        ..BASE
    },
    Action {
        act: Act::DeletePoint,
        label: "Delete point",
        icon: icon::MINUS,
        enabled: |c| c.point_corner && !c.held,
        hint: "Take the point right-clicked out: a polygon keeps three, a polyline two.",
        palette: false,
        ..BASE
    },
    // Acrobat's Open File and Save Embedded File to Disk (#245).
    Action {
        act: Act::OpenAttached,
        label: "Open file",
        enabled: opens_attached,
        hint: "Open the file attached here: a PDF in a tab of its own, any other file with \
               the app your system has for it, after a warning.",
        ..BASE
    },
    Action {
        act: Act::SaveAttached,
        label: "Save file…",
        enabled: file_selected,
        hint: "Save the file attached here where you choose.",
        ..BASE
    },
    Action {
        act: Act::EditObjectText,
        label: "Edit text",
        icon: icon::PENCIL_SIMPLE,
        enabled: editable,
        hint: "Change the words of the selected line of page text. With none selected, click \
               a line to change it, or somewhere empty to add text.",
        ..BASE
    },
    Action {
        act: Act::CheckUncertain,
        label: "Check uncertain words",
        icon: icon::LIST_CHECKS,
        enabled: editable,
        hint: "Go through the recognised words OCR was unsure of, each selected in its line: \
               correct it or leave it, then press Enter for the next. Esc stops.",
        ..BASE
    },
    Action {
        act: Act::AcceptUncertain,
        label: "Accept word as read",
        icon: icon::CHECK,
        enabled: |c| editable(c) && c.uncertain_word,
        hint: "Take the uncertain word selected as recognised: its mark goes, its text stays.",
        ..BASE
    },
    Action {
        act: Act::MoveText,
        label: "Move or resize text",
        icon: icon::ARROWS_OUT_CARDINAL,
        enabled: fixed_text,
        hint: "Move or resize the selected line of page text: drag it or its handles, \
               until you select something else.",
        ..BASE
    },
    Action {
        act: Act::EditParagraph,
        label: "Edit as paragraph",
        icon: icon::PARAGRAPH,
        enabled: editable,
        checked: Some(|c| c.paragraph),
        hint: "Edit page text a paragraph at a time, its lines rewrapping as you type, the \
               text being edited too. Off, it is edited a line at a time.",
        ..BASE
    },
    Action {
        act: Act::JoinHyphen,
        label: "Join the hyphenated word",
        enabled: |c| c.hyphen && !c.held,
        hint: "Take out the marked hyphen, which ended a line, making the word one.",
        ..BASE
    },
    Action {
        act: Act::KeepHyphen,
        label: "Keep the line-end hyphen",
        enabled: |c| c.hyphen && !c.held,
        hint: "Keep the marked hyphen, which ended a line, as part of the word.",
        ..BASE
    },
    Action {
        act: Act::ReplaceImage,
        label: "Replace image…",
        icon: icon::IMAGE,
        enabled: |c| image_object(c) && !c.held,
        ..BASE
    },
    Action {
        act: Act::CropImage,
        label: "Crop image",
        icon: icon::CROP,
        enabled: |c| image_object(c) && !c.held && !c.cropping,
        checked: Some(|c| c.picture_crop),
        hint: "Crop the selected picture: drag the handles to choose what shows, or drag the \
               picture to move it under its crop.",
        ..BASE
    },
    Action {
        act: Act::SaveImage,
        label: "Save image as…",
        icon: icon::FLOPPY_DISK,
        enabled: |c| image_object(c) && !c.busy,
        hint: "Save the selected picture as a file.",
        ..BASE
    },
    Action {
        act: Act::CopyObjectText,
        label: "Copy the selected text lines",
        icon: icon::COPY,
        enabled: lines_among,
        ..BASE
    },
    Action {
        act: Act::DeleteSelection,
        label: "Delete the selection",
        icon: icon::TRASH,
        keys: &[k(N, Key::Delete), k(N, Key::Backspace)],
        enabled: deletable,
        hint: "The selected words, object, comment, markup, link or form field, or the pages \
               selected in the thumbnails. Undo brings them back.",
        ..BASE
    },
    Action {
        act: Act::DeleteObject,
        label: "Delete the object",
        icon: icon::TRASH,
        enabled: |c| object(c) && !c.held,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Find,
        label: "Find…",
        icon: icon::MAGNIFYING_GLASS,
        keys: &[k(C, Key::F)],
        ..BASE
    },
    // F3 as Windows and Linux apps have it, Ctrl+G (Cmd+G) as browsers and Mac apps do.
    Action {
        act: Act::FindNext,
        label: "Find next",
        icon: icon::CARET_DOWN,
        keys: &[k(N, Key::F3), k(C, Key::G)],
        hint: "Go to the next match of the search.",
        ..BASE
    },
    Action {
        act: Act::FindPrevious,
        label: "Find previous",
        icon: icon::CARET_UP,
        keys: &[k(S, Key::F3), k(CS, Key::G)],
        hint: "Go to the match before the current one.",
        ..BASE
    },
    Action {
        act: Act::Replace,
        label: "Replace…",
        icon: icon::SWAP,
        // Ctrl on a Mac too, where Cmd+H hides the app, as Word for Mac has it.
        keys: &[k(CT, Key::H)],
        hint: "Find text and replace it, a match at a time or all at once.",
        ..BASE
    },
    Action {
        act: Act::ReplaceMatch,
        label: "Replace current match",
        icon: icon::SWAP,
        enabled: replaceable,
        hint: "Type the replacement over the current match, then go on to the next.",
        ..BASE
    },
    Action {
        act: Act::ReplaceAll,
        label: "Replace all matches…",
        icon: icon::SWAP,
        enabled: all_replaceable,
        hint: "Replace every match of the search, after saying what that changes.",
        ..BASE
    },
    Action {
        act: Act::Escape,
        label: "Cancel or deselect",
        keys: &[k(N, Key::Escape)],
        enabled: any_tool,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Nudge(-1, 0),
        label: "Move left",
        keys: &[k(N, Key::ArrowLeft)],
        enabled: nudgeable,
        palette: false,
        hint: "One point; with Shift, ten.",
        ..BASE
    },
    Action {
        act: Act::Nudge(1, 0),
        label: "Move right",
        keys: &[k(N, Key::ArrowRight)],
        enabled: nudgeable,
        palette: false,
        hint: "One point; with Shift, ten.",
        ..BASE
    },
    Action {
        act: Act::Nudge(0, -1),
        label: "Move up",
        keys: &[k(N, Key::ArrowUp)],
        enabled: nudgeable,
        palette: false,
        hint: "One point; with Shift, ten.",
        ..BASE
    },
    Action {
        act: Act::Nudge(0, 1),
        label: "Move down",
        keys: &[k(N, Key::ArrowDown)],
        enabled: nudgeable,
        palette: false,
        hint: "One point; with Shift, ten.",
        ..BASE
    },
    // Word's Align menu, in its order: two or more objects line up by each other, one
    // alone by the page.
    Action {
        act: Act::Align(Align::Left),
        label: "Align left",
        icon: icon::ALIGN_LEFT,
        enabled: alignable,
        hint: "Line up the left edges of the selected objects, or put one alone at the \
               page's left edge.",
        ..BASE
    },
    Action {
        act: Act::Align(Align::Centre),
        label: "Align centre",
        icon: icon::ALIGN_CENTER_HORIZONTAL,
        enabled: alignable,
        hint: "Line up the middles of the selected objects across, or centre one alone on \
               the page.",
        ..BASE
    },
    Action {
        act: Act::Align(Align::Right),
        label: "Align right",
        icon: icon::ALIGN_RIGHT,
        enabled: alignable,
        hint: "Line up the right edges of the selected objects, or put one alone at the \
               page's right edge.",
        ..BASE
    },
    Action {
        act: Act::Align(Align::Top),
        label: "Align top",
        icon: icon::ALIGN_TOP,
        enabled: alignable,
        hint: "Line up the tops of the selected objects, or put one alone at the top of \
               the page.",
        ..BASE
    },
    Action {
        act: Act::Align(Align::Middle),
        label: "Align middle",
        icon: icon::ALIGN_CENTER_VERTICAL,
        enabled: alignable,
        hint: "Line up the middles of the selected objects down the page, or put one alone \
               halfway down it.",
        ..BASE
    },
    Action {
        act: Act::Align(Align::Bottom),
        label: "Align bottom",
        icon: icon::ALIGN_BOTTOM,
        enabled: alignable,
        hint: "Line up the bottoms of the selected objects, or put one alone at the foot \
               of the page.",
        ..BASE
    },
    Action {
        act: Act::Distribute(Axis::Across),
        label: "Distribute horizontally",
        icon: icon::COLUMNS,
        enabled: distributable,
        hint: "Space three or more selected objects evenly across, the outer two staying \
               where they are.",
        ..BASE
    },
    Action {
        act: Act::Distribute(Axis::Down),
        label: "Distribute vertically",
        icon: icon::ROWS,
        enabled: distributable,
        hint: "Space three or more selected objects evenly down the page, the top and \
               bottom ones staying where they are.",
        ..BASE
    },
    // Acrobat's Match Size, for form fields (#402): to the field framed with handles.
    Action {
        act: Act::SameSize(Extent::Width),
        label: "Same width",
        icon: icon::ARROWS_OUT_LINE_HORIZONTAL,
        enabled: sizable,
        hint: "Make the selected form fields as wide as the one with handles.",
        ..BASE
    },
    Action {
        act: Act::SameSize(Extent::Height),
        label: "Same height",
        icon: icon::ARROWS_OUT_LINE_VERTICAL,
        enabled: sizable,
        hint: "Make the selected form fields as tall as the one with handles.",
        ..BASE
    },
    Action {
        act: Act::SameSize(Extent::Both),
        label: "Same size",
        icon: icon::CORNERS_OUT,
        enabled: sizable,
        hint: "Make the selected form fields the size of the one with handles.",
        ..BASE
    },
    Action {
        act: Act::ToggleSnap,
        label: "Snap to objects",
        icon: icon::MAGNET,
        enabled: always,
        checked: Some(|c| c.snap),
        hint: "Pictures, shapes and text you move or resize line up with the edges and \
               middles of the page and of other objects, a pink line showing where. Hold \
               Alt to place them freely.",
        ..BASE
    },
    // The units, as a ruler's right-click menu and Word's Options have them (#242).
    Action {
        act: Act::Units(crate::units::Unit::In),
        label: "Inches",
        enabled: always,
        checked: Some(|c| c.units == crate::units::Unit::In),
        hint: "Show the rulers, places, sizes and margins in inches.",
        ..BASE
    },
    Action {
        act: Act::Units(crate::units::Unit::Mm),
        label: "Millimetres",
        enabled: always,
        checked: Some(|c| c.units == crate::units::Unit::Mm),
        hint: "Show the rulers, places, sizes and margins in millimetres.",
        ..BASE
    },
    Action {
        act: Act::Units(crate::units::Unit::Pt),
        label: "Points",
        enabled: always,
        checked: Some(|c| c.units == crate::units::Unit::Pt),
        hint: "Show the rulers, places, sizes and margins in points, 72 to the inch.",
        ..BASE
    },
    // PowerPoint's View > Ruler; Ctrl+R is Align right, as Word's (#242).
    Action {
        act: Act::ToggleRulers,
        label: "Rulers",
        icon: icon::RULER,
        enabled: always,
        checked: Some(|c| c.rulers),
        hint: "Show rulers along the top and left of the pages, measuring from the page \
               under the pointer. Right-click one to change the units.",
        ..BASE
    },
    // Acrobat's graph paper; Ctrl+U is Underline, as Word's.
    Action {
        act: Act::ToggleGrid,
        label: "Grid",
        icon: icon::GRID_NINE,
        enabled: always,
        checked: Some(|c| c.grid),
        hint: "Show a grid over the pages, as graph paper, to line things up by. It isn't \
               printed or saved. Its spacing is in Settings.",
        ..BASE
    },
    Action {
        act: Act::ToggleSnapGrid,
        label: "Snap to grid",
        icon: icon::MAGNET,
        enabled: always,
        checked: Some(|c| c.snap_grid),
        hint: "While the grid shows, pictures, shapes and text you move or resize line up \
               with its lines. Hold Alt to place them freely.",
        ..BASE
    },
    // Acrobat's guides, dragged from the rulers; PowerPoint's View > Guides. Clear guides
    // on this page and Clear all guides are Acrobat's, from a ruler's right-click.
    Action {
        act: Act::ToggleGuides,
        label: "Guides",
        icon: icon::CROSSHAIR_SIMPLE,
        enabled: always,
        checked: Some(|c| c.guides),
        hint: "Show the guides you drag onto the pages from the rulers. Pictures, shapes and \
               text you move or resize line up with them while they show. They are kept \
               with the document and aren't printed.",
        ..BASE
    },
    Action {
        act: Act::ClearPageGuides,
        label: "Clear guides on this page",
        enabled: |c| editable(c) && c.page_guides,
        hint: "Take away the guides on this page.",
        ..BASE
    },
    Action {
        act: Act::ClearGuides,
        label: "Clear all guides",
        enabled: |c| editable(c) && c.any_guides,
        hint: "Take away the guides on every page.",
        ..BASE
    },
    // Word's and Google Docs' Order (#237), with PowerPoint's keys. Shift+] arrives as
    // `}` on most keyboards, so each Shift key is listed both ways.
    Action {
        act: Act::Order(Order::Front),
        label: "Bring to front",
        icon: icon::SELECTION_FOREGROUND,
        keys: &[
            k(CS, Key::CloseBracket),
            k(CS, Key::CloseCurlyBracket),
        ],
        enabled: orderable,
        hint: "Put the selected objects in front of everything they overlap.",
        ..BASE
    },
    Action {
        act: Act::Order(Order::Forward),
        label: "Bring forward",
        icon: icon::ARROW_FAT_UP,
        keys: &[k(C, Key::CloseBracket)],
        enabled: orderable,
        hint: "Put the selected objects one step forward, in front of the next object over \
               them.",
        ..BASE
    },
    Action {
        act: Act::Order(Order::Backward),
        label: "Send backward",
        icon: icon::ARROW_FAT_DOWN,
        keys: &[k(C, Key::OpenBracket)],
        enabled: orderable,
        hint: "Put the selected objects one step back, behind the next object under them.",
        ..BASE
    },
    Action {
        act: Act::Order(Order::Back),
        label: "Send to back",
        icon: icon::SELECTION_BACKGROUND,
        keys: &[k(CS, Key::OpenBracket), k(CS, Key::OpenCurlyBracket)],
        enabled: orderable,
        hint: "Put the selected objects behind everything they overlap, but in front of the \
               page's background, such as a scanned page.",
        ..BASE
    },
    // Google Slides' Rotate (#238), each object about its own middle; PowerPoint's Alt and
    // the arrows turn by 15°.
    Action {
        act: Act::Turn(Turn::Clockwise),
        label: "Rotate clockwise 90°",
        icon: icon::ARROW_CLOCKWISE,
        enabled: turnable,
        hint: "Turn the selected objects a quarter clockwise, each about its own middle, or \
               the selected comment about its middle.",
        ..BASE
    },
    Action {
        act: Act::Turn(Turn::CounterClockwise),
        label: "Rotate counter-clockwise 90°",
        icon: icon::ARROW_COUNTER_CLOCKWISE,
        enabled: turnable,
        hint: "Turn the selected objects a quarter counter-clockwise, each about its own \
               middle, or the selected comment about its middle.",
        ..BASE
    },
    Action {
        act: Act::Turn(Turn::StepClockwise),
        label: "Rotate clockwise 15°",
        icon: icon::ARROW_CLOCKWISE,
        keys: &[k(A, Key::ArrowRight)],
        enabled: steppable,
        hint: "Turn the selected objects 15° clockwise, each about its own middle, or the \
               selected comment about its middle.",
        ..BASE
    },
    Action {
        act: Act::Turn(Turn::StepCounterClockwise),
        label: "Rotate counter-clockwise 15°",
        icon: icon::ARROW_COUNTER_CLOCKWISE,
        keys: &[k(A, Key::ArrowLeft)],
        enabled: steppable,
        hint: "Turn the selected objects 15° counter-clockwise, each about its own middle, \
               or the selected comment about its middle.",
        ..BASE
    },
    // Google Slides' Flip (#239), each object across the line through its own middle; no
    // keys, as in PowerPoint.
    Action {
        act: Act::Flip(Flip::Horizontal),
        label: "Flip horizontally",
        icon: icon::FLIP_HORIZONTAL,
        enabled: flippable,
        hint: "Mirror the selected objects left to right, each about its own middle.",
        ..BASE
    },
    Action {
        act: Act::Flip(Flip::Vertical),
        label: "Flip vertically",
        icon: icon::FLIP_VERTICAL,
        enabled: flippable,
        hint: "Mirror the selected objects top to bottom, each about its own middle.",
        ..BASE
    },
    Action {
        act: Act::Extend(Toward::Left),
        label: "To the word before",
        keys: &[k(S, Key::ArrowLeft)],
        enabled: words_selected,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Extend(Toward::Right),
        label: "To the word after",
        keys: &[k(S, Key::ArrowRight)],
        enabled: words_selected,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Extend(Toward::Up),
        label: "To the line above",
        keys: &[k(S, Key::ArrowUp)],
        enabled: words_selected,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Extend(Toward::Down),
        label: "To the line below",
        keys: &[k(S, Key::ArrowDown)],
        enabled: words_selected,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Extend(Toward::LineStart),
        label: "To the start of the line",
        keys: &[k(S, Key::Home)],
        enabled: words_selected,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Extend(Toward::LineEnd),
        label: "To the end of the line",
        keys: &[k(S, Key::End)],
        enabled: words_selected,
        palette: false,
        ..BASE
    },
    // ---------------------------------------------------------------- View
    Action {
        act: Act::ZoomIn,
        label: "Zoom in",
        icon: icon::MAGNIFYING_GLASS_PLUS,
        // + too: a key of its own on many keyboards, and the keypad's (#355).
        keys: &[k(C, Key::Equals), k(C, Key::Plus)],
        ..BASE
    },
    Action {
        act: Act::ZoomOut,
        label: "Zoom out",
        icon: icon::MAGNIFYING_GLASS_MINUS,
        keys: &[k(C, Key::Minus)],
        ..BASE
    },
    Action {
        act: Act::FitWidth,
        label: "Fit width",
        icon: icon::ARROWS_OUT,
        keys: &[k(C, Key::Num0)],
        checked: Some(|c| c.fit),
        hint: "Keep the pages as wide as the space between the side panels, as the window or \
               panels change. Zooming turns it off; this turns it back on.",
        ..BASE
    },
    Action {
        act: Act::Actual,
        label: "Actual size",
        keys: &[k(C, Key::Num1)],
        ..BASE
    },
    Action {
        act: Act::Organise,
        label: "Organise pages",
        icon: icon::SQUARES_FOUR,
        checked: Some(|c| c.organise),
        hint: "Every page as a card, to select, move, turn, take out and delete pages; again \
               for the pages as they read.",
        ..BASE
    },
    Action {
        act: Act::NextPage,
        label: "Next page",
        keys: &[k(N, Key::PageDown)],
        ..BASE
    },
    Action {
        act: Act::PrevPage,
        label: "Previous page",
        keys: &[k(N, Key::PageUp)],
        ..BASE
    },
    Action {
        act: Act::FirstPage,
        label: "First page",
        keys: &[k(N, Key::Home)],
        ..BASE
    },
    Action {
        act: Act::LastPage,
        label: "Last page",
        keys: &[k(N, Key::End)],
        ..BASE
    },
    Action {
        act: Act::GoToPage,
        label: "Go to page…",
        // Acrobat's: Ctrl+G is Find next.
        keys: &[k(CS, Key::N)],
        hint: "Type a page's number or label in the status bar's page box, and press Enter \
               to go there.",
        ..BASE
    },
    Action {
        act: Act::NextDocument,
        label: "Next document",
        keys: &[k(CT, Key::Tab), k(CT, Key::F6)],
        enabled: other_docs,
        hint: "Bring the open document after this one to the front, the first after the last.",
        ..BASE
    },
    Action {
        act: Act::PrevDocument,
        label: "Previous document",
        keys: &[k(CTS, Key::Tab), k(CTS, Key::F6)],
        enabled: other_docs,
        hint: "Bring the open document before this one to the front, the last before the \
               first.",
        ..BASE
    },
    Action {
        act: Act::Layout(Layout::Continuous),
        label: "Continuous pages",
        icon: icon::ROWS,
        enabled: always,
        checked: Some(|c| c.layout == Layout::Continuous),
        hint: "One column of pages, scrolling through the document.",
        ..BASE
    },
    Action {
        act: Act::Layout(Layout::Facing),
        label: "Facing pages",
        icon: icon::BOOK_OPEN,
        enabled: always,
        checked: Some(|c| c.layout == Layout::Facing),
        hint: "Two pages side by side, scrolling through the document.",
        ..BASE
    },
    Action {
        act: Act::Layout(Layout::Single),
        label: "Single page",
        icon: icon::FILE,
        enabled: always,
        checked: Some(|c| c.layout == Layout::Single),
        hint: "One page at a time. Scrolling past its top or bottom turns the page.",
        ..BASE
    },
    Action {
        act: Act::ToggleCover,
        label: "Show cover page alone",
        enabled: |c| c.layout == Layout::Facing,
        checked: Some(|c| c.cover),
        hint: "In facing pages, show the first page on its own, as in a book, so even \
               pages are on the left. Off pairs the first page with the second.",
        ..BASE
    },
    Action {
        act: Act::ToggleSide,
        label: "Side panel",
        icon: icon::SIDEBAR_SIMPLE,
        enabled: always,
        checked: Some(|c| c.side),
        hint: "The panel on the left, showing the view chosen on the strip at the window's \
               left edge.",
        ..BASE
    },
    Action {
        act: Act::PagesView,
        label: "Pages",
        icon: icon::FILES,
        hint: "Show the page thumbnails in the side panel.",
        ..BASE
    },
    Action {
        act: Act::SearchView,
        label: "Search results",
        icon: icon::LIST_MAGNIFYING_GLASS,
        hint: "Show the results of the last search in the side panel.",
        ..BASE
    },
    Action {
        act: Act::Bookmarks,
        label: "Bookmarks",
        icon: icon::BOOKMARK_SIMPLE,
        hint: "Show the document's outline in the side panel.",
        ..BASE
    },
    Action {
        act: Act::Comments,
        label: "Comments",
        icon: icon::CHAT_TEXT,
        hint: "List the document's comments, notes and markup in the side panel.",
        ..BASE
    },
    Action {
        act: Act::FormFieldsView,
        label: "Form fields",
        icon: icon::TEXTBOX,
        hint: "List the form's fields by page in the order Tab goes through them, to select \
               them and change that order; a form made for Adobe Reader, its answers.",
        ..BASE
    },
    Action {
        act: Act::Spelling,
        label: "Spelling",
        icon: icon::TEXT_AA,
        keys: SPELLING_KEYS,
        enabled: |c| c.doc,
        hint: "Go through the words spelt wrongly in the comments, text boxes and form \
               fields.",
        ..BASE
    },
    // The app's settings, with no document too, as in the Settings window (#466).
    Action {
        act: Act::SpellAsYouType,
        label: "Check spelling as you type",
        enabled: always,
        checked: Some(|c| c.spelling),
        hint: "Mark the words spelt wrongly in the text you type.",
        ..BASE
    },
    Action {
        act: Act::AddDictionary,
        label: "Add a dictionary…",
        enabled: always,
        hint: "Add a spelling dictionary for another language: a LibreOffice dictionary \
               extension (.oxt), or a Hunspell dictionary's two files (.dic and .aff).",
        ..BASE
    },
    Action {
        act: Act::PrevComment,
        label: "Previous comment",
        icon: icon::CARET_UP,
        hint: "Select the comment before this one, as the Comments view lists them, and \
               show it on the page.",
        ..BASE
    },
    Action {
        act: Act::NextComment,
        label: "Next comment",
        icon: icon::CARET_DOWN,
        hint: "Select the comment after this one, as the Comments view lists them, and \
               show it on the page.",
        ..BASE
    },
    Action {
        act: Act::ToggleInspector,
        label: "Inspector",
        icon: icon::SLIDERS_HORIZONTAL,
        enabled: always,
        checked: Some(|c| c.inspector),
        hint: "The panel on the right: options for what is selected, or for the \
               document when nothing is.",
        ..BASE
    },
    Action {
        act: Act::ToggleDock,
        label: "Selection controls on the right",
        icon: icon::SIDEBAR_SIMPLE,
        enabled: always,
        checked: Some(|c| c.docked),
        hint: "Show the buttons for selected text or objects at the top of the inspector \
               (or its strip) instead of in a bar by the selection.",
        ..BASE
    },
    Action {
        act: Act::ToggleHidden,
        label: "Show recognised text",
        checked: Some(|c| c.hidden_text),
        hint: "Show the invisible text added by OCR in blue over the page. Double-click a \
               line to correct it.",
        ..BASE
    },
    Action {
        act: Act::TogglePageLabels,
        label: "Use the document's page labels",
        enabled: always,
        checked: Some(|c| c.page_labels),
        hint: "Call pages by the numbering the document gives them, such as iii or A-1, \
               in thumbnails, search results and bookmarks. Off numbers them 1, 2, 3 \
               from the first page. The status bar shows both.",
        ..BASE
    },
    Action {
        act: Act::TogglePlanned,
        label: "Show planned features",
        icon: icon::EYE,
        enabled: always,
        checked: Some(|c| c.planned),
        hint: "Show features not built yet, greyed, where they will be.",
        ..BASE
    },
    Action {
        act: Act::ToggleCompact,
        label: "Compact commands",
        icon: icon::CARET_UP,
        enabled: |c| !c.minimal,
        checked: Some(|c| c.compact),
        hint: "The commands on one row, as icons: their names show on hover. Short windows \
               show them so anyway.",
        ..BASE
    },
    Action {
        act: Act::ToggleMinimal,
        label: "Minimal interface",
        icon: icon::ARROWS_IN_SIMPLE,
        keys: MINIMAL_KEYS,
        enabled: always,
        checked: Some(|c| c.minimal),
        hint: "One quiet row of commands in place of the band; every command stays in the \
               menu.",
        ..BASE
    },
    Action {
        act: Act::ToggleFields,
        label: "Highlight fields",
        enabled: |c| c.form,
        checked: Some(|c| c.fields_shown),
        hint: "Tint the form's fields, and outline the required ones.",
        ..BASE
    },
    Action {
        act: Act::NextField,
        label: "Next field",
        enabled: |c| c.form,
        hint: "Tab also moves to the next field.",
        ..BASE
    },
    Action {
        act: Act::PrevField,
        label: "Previous field",
        enabled: |c| c.form,
        hint: "Shift+Tab also moves to the previous field.",
        ..BASE
    },
    Action {
        act: Act::ClearField,
        label: "Clear field",
        enabled: |c| c.field && !c.field_button && !c.held,
        hint: "Empty the form field being filled in.",
        ..BASE
    },
    Action {
        act: Act::Theme(ThemePreference::System),
        label: "System",
        enabled: always,
        checked: Some(|c| c.theme == ThemePreference::System),
        ..BASE
    },
    Action {
        act: Act::Theme(ThemePreference::Light),
        label: "Light",
        enabled: always,
        checked: Some(|c| c.theme == ThemePreference::Light),
        ..BASE
    },
    Action {
        act: Act::Theme(ThemePreference::Dark),
        label: "Dark",
        enabled: always,
        checked: Some(|c| c.theme == ThemePreference::Dark),
        ..BASE
    },
    Action {
        act: Act::Accent(Accent::Desktop),
        label: "Desktop",
        enabled: always,
        checked: Some(|c| c.accent == Accent::Desktop),
        hint: "The accent colour your desktop uses, where it says one; else LimarePDF's.",
        ..BASE
    },
    Action {
        act: Act::Accent(Accent::LimarePdf),
        label: "LimarePDF",
        enabled: always,
        checked: Some(|c| c.accent == Accent::LimarePdf),
        hint: "LimarePDF's own teal.",
        ..BASE
    },
    Action {
        act: Act::PageColours(PageLook::Fixed(PageColours::Normal)),
        label: "Normal",
        enabled: always,
        checked: Some(|c| c.page_look == PageLook::Fixed(PageColours::Normal)),
        hint: "Pages in their own colours.",
        ..BASE
    },
    Action {
        act: Act::PageColours(PageLook::Automatic),
        label: "Automatic",
        enabled: always,
        checked: Some(|c| c.page_look == PageLook::Automatic),
        hint: "Dark pages while the app's theme is dark, normal pages while it is light.",
        ..BASE
    },
    Action {
        act: Act::PageColours(PageLook::Fixed(PageColours::Dark)),
        label: "Dark",
        enabled: always,
        checked: Some(|c| c.page_look == PageLook::Fixed(PageColours::Dark)),
        hint: "Dark grey paper and light text, colours kept. Only how pages look on \
               screen: the file, printing and exports keep their colours.",
        ..BASE
    },
    Action {
        act: Act::PageColours(PageLook::Fixed(PageColours::HighContrast)),
        label: "High contrast",
        enabled: always,
        checked: Some(|c| c.page_look == PageLook::Fixed(PageColours::HighContrast)),
        hint: "White text on black, in greys. Only how pages look on screen.",
        ..BASE
    },
    Action {
        act: Act::PageColours(PageLook::Fixed(PageColours::Sepia)),
        label: "Sepia",
        enabled: always,
        checked: Some(|c| c.page_look == PageLook::Fixed(PageColours::Sepia)),
        hint: "Warm paper and dark brown text. Only how pages look on screen.",
        ..BASE
    },
    Action {
        act: Act::TogglePicturesToo,
        label: "Recolour pictures too",
        enabled: always,
        checked: Some(|c| c.pictures_too),
        hint: "Off leaves photos and other pictures in their own colours. A scanned page \
               is one picture, so turn this on to recolour scans.",
        ..BASE
    },
    Action {
        act: Act::Palette,
        // As the guide calls it.
        label: "Search commands…",
        icon: icon::COMMAND,
        // Ctrl+K inserts a link, as in word processors (ENH-17's Q1).
        keys: &[k(CS, Key::P)],
        enabled: always,
        palette: false,
        ..BASE
    },
    Action {
        act: Act::NextRegion,
        label: "Next region",
        keys: &[k(N, Key::F6)],
        enabled: always,
        palette: false,
        hint: "Move the keyboard to the next part of the window: the top bar, the tabs, the \
               notices, navigation, the page, the inspector or the status bar.",
        ..BASE
    },
    Action {
        act: Act::PrevRegion,
        label: "Previous region",
        keys: &[k(Modifiers::SHIFT, Key::F6)],
        enabled: always,
        palette: false,
        hint: "Move the keyboard to the part of the window before.",
        ..BASE
    },
    // --------------------------------------------------------------- Tools
    Action {
        act: Act::Tool(Tool::Read),
        label: "Read and select text",
        icon: icon::CURSOR_TEXT,
        hint: "Select and copy text, fill in forms and follow links; double-click page text to \
               edit it, and click pictures, shapes and comments to move or resize them.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Select),
        label: "Select, move and resize objects",
        icon: icon::CURSOR,
        hint: "Click an object to select it. Drag to move, drag the handles to resize (Shift \
               keeps proportions); arrow keys nudge.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Text),
        label: "Add text",
        icon: icon::TEXT_T,
        hint: "Click on the page where the text should start, and type.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Image),
        label: "Add image…",
        icon: icon::IMAGE,
        hint: "Choose a picture, then drag a box on the page or click to place it.",
        ..BASE
    },
    // Links (ENH-17): Ctrl+K, as in Word, LibreOffice and Google Docs.
    Action {
        act: Act::Link,
        label: "Link…",
        icon: icon::LINK,
        keys: &[k(C, Key::K)],
        enabled: editable,
        hint: "Link the selected text to a page, a web page or an email address. With no \
               text selected, drag a box on the page for a link, or click a link to change it.",
        ..BASE
    },
    Action {
        act: Act::EditLink,
        label: "Edit link…",
        icon: icon::PENCIL_SIMPLE,
        enabled: |c| c.link && !c.held,
        hint: "Change where the selected link goes, or how it looks.",
        ..BASE
    },
    Action {
        act: Act::OpenLink,
        label: "Open link",
        icon: icon::ARROW_SQUARE_OUT,
        enabled: |c| c.link && c.link_opens,
        hint: "Go where the selected link goes. A web or email address is asked about first.",
        ..BASE
    },
    Action {
        act: Act::CopyLinkAddress,
        label: "Copy link address",
        icon: icon::COPY,
        enabled: |c| c.link && c.link_address,
        hint: "Copy the selected link's web or email address.",
        ..BASE
    },
    Action {
        act: Act::RemoveLink,
        label: "Remove link",
        icon: icon::TRASH,
        enabled: |c| c.link && !c.held,
        hint: "Remove the selected link. The page itself stays as it is.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Redact),
        label: "Mark areas for redaction",
        icon: icon::EYE_SLASH,
        hint: "Drag a box over anything to remove. Nothing is removed until the marks are \
               applied.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Sign),
        label: "Fill and sign",
        icon: icon::SIGNATURE,
        hint: "Put your signature, initials, the date or a tick on the page: click to put it \
               down, or drag a box to size it. Not a digital signature.",
        ..BASE
    },
    Action {
        act: Act::CreateSign(SignRole::Signature),
        label: "Create signature…",
        hint: "Draw, type or pick a picture of your signature, then put it on the page \
               with Fill and sign.",
        ..BASE
    },
    Action {
        act: Act::CreateSign(SignRole::Initials),
        label: "Create initials…",
        hint: "Draw, type or pick a picture of your initials, then put them on the page \
               with Fill and sign.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Note),
        label: "Add a note",
        icon: icon::NOTE,
        hint: "Click on the page to place a note and type its comment.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Attach),
        label: "Attach file",
        icon: icon::PAPERCLIP,
        hint: "Click on the page where the file goes, then choose the file: the document \
               keeps it, shown as an icon there.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::TextBox),
        label: "Add a text box",
        icon: icon::TEXTBOX,
        hint: "Drag a box on the page, or click for a default size, then type.",
        ..BASE
    },
    // Acrobat's Callout tool (#243): the point, then the box.
    Action {
        act: Act::Tool(Tool::Callout),
        label: "Add a callout",
        icon: icon::CHAT_CENTERED_TEXT,
        hint: "Click where the line points, then drag a box, or click for a default size, \
               then type.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Rect),
        label: "Add a rectangle",
        icon: icon::SQUARE,
        hint: "Drag on the page, or click for a default size. Shift keeps squares.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Ellipse),
        label: "Add an ellipse",
        icon: icon::CIRCLE,
        hint: "Drag on the page, or click for a default size. Shift keeps circles.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Polygon),
        label: "Add a polygon",
        icon: icon::POLYGON,
        hint: "Click each corner, then double-click, press Enter or click the first corner. \
               Backspace takes back a corner. Shift keeps 45° steps.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Cloud),
        label: "Add a cloud",
        icon: icon::CLOUD,
        hint: "Drag a box round what changed, or click each corner, then double-click, press \
               Enter or click the first corner.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Line),
        label: "Add a line or arrow",
        icon: icon::LINE_SEGMENT,
        hint: "Drag on the page, or click for a default length. Shift keeps 45° steps.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Polyline),
        label: "Add a polyline",
        icon: icon::LINE_SEGMENTS,
        hint: "Click each point, then double-click or press Enter. Backspace takes back a \
               point. Shift keeps 45° steps.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Pen),
        label: "Draw with the pen",
        icon: icon::SCRIBBLE,
        hint: "Drag to draw. Strokes made close together become one drawing.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Stamp),
        label: "Add a stamp",
        icon: icon::STAMP,
        hint: "Click on the page to put the stamp down, or drag a box to size it.",
        ..BASE
    },
    // ------------------------------------------------------------ Document
    Action {
        act: Act::RotR,
        label: "Rotate clockwise",
        icon: icon::ARROW_CLOCKWISE,
        enabled: editable,
        ..BASE
    },
    Action {
        act: Act::RotL,
        label: "Rotate counter-clockwise",
        icon: icon::ARROW_COUNTER_CLOCKWISE,
        enabled: editable,
        ..BASE
    },
    Action {
        act: Act::Crop,
        label: "Crop pages…",
        icon: icon::CROP,
        hint: "Trim the margins of the selected pages, or all pages.",
        ..BASE
    },
    Action {
        act: Act::Resize,
        label: "Resize pages…",
        icon: icon::RESIZE,
        hint: "Make the selected pages, or all pages, a paper size such as A4 or Letter, \
               their content scaled to fit or kept at its size.",
        ..BASE
    },
    Action {
        act: Act::Delete,
        label: "Delete pages",
        icon: icon::TRASH,
        hint: "The selected pages, or the current page. Undo brings them back.",
        enabled: editable,
        ..BASE
    },
    Action {
        act: Act::RemoveBlank,
        label: "Remove blank pages",
        icon: icon::BROOM,
        hint: "Pages of one even colour, give or take specks or a lone page number. Undo brings them back.",
        enabled: idle,
        ..BASE
    },
    Action {
        act: Act::Extract,
        label: "Extract pages to a new tab",
        icon: icon::ARROW_SQUARE_OUT,
        hint: "The selected pages, or the current page.",
        ..BASE
    },
    Action {
        act: Act::Blank,
        label: "Insert blank page",
        icon: icon::FILE_PLUS,
        hint: "Where the insertion bar is in Organise, else after the selected pages or the \
               current page, at the size of the page before it.",
        enabled: editable,
        ..BASE
    },
    Action {
        act: Act::InsertImages,
        label: "Insert images…",
        icon: icon::IMAGES,
        hint: "Where the insertion bar is in Organise, else after the selected pages or the \
               current page.",
        enabled: editable,
        ..BASE
    },
    Action {
        act: Act::InsertPdf,
        label: "Insert PDF pages…",
        icon: icon::FILE_PDF,
        hint: "The pages of other PDFs, where the insertion bar is in Organise, else after \
               the selected pages or the current page.",
        // Files are read in the background, as for Append PDFs.
        enabled: idle,
        ..BASE
    },
    Action {
        act: Act::MovePages(PageMove::Earlier),
        label: "Earlier",
        keys: &[k(AS, Key::ArrowLeft)],
        enabled: pages_selected,
        hint: "The selected pages, one place earlier.",
        ..BASE
    },
    Action {
        act: Act::MovePages(PageMove::Later),
        label: "Later",
        keys: &[k(AS, Key::ArrowRight)],
        enabled: pages_selected,
        hint: "The selected pages, one place later.",
        ..BASE
    },
    Action {
        act: Act::MovePages(PageMove::Up),
        label: "Up a row",
        keys: &[k(AS, Key::ArrowUp)],
        enabled: pages_selected,
        hint: "The selected pages, a row up in Organise; one place earlier in the thumbnails.",
        ..BASE
    },
    Action {
        act: Act::MovePages(PageMove::Down),
        label: "Down a row",
        keys: &[k(AS, Key::ArrowDown)],
        enabled: pages_selected,
        hint: "The selected pages, a row down in Organise; one place later in the thumbnails.",
        ..BASE
    },
    Action {
        act: Act::MovePages(PageMove::Start),
        label: "To the start",
        keys: &[k(AS, Key::Home)],
        enabled: pages_selected,
        hint: "The selected pages, before the first page.",
        ..BASE
    },
    Action {
        act: Act::MovePages(PageMove::End),
        label: "To the end",
        keys: &[k(AS, Key::End)],
        enabled: pages_selected,
        hint: "The selected pages, after the last page.",
        ..BASE
    },
    Action {
        act: Act::Scans,
        label: "Optimise scanned pages…",
        enabled: idle,
        ..BASE
    },
    Action {
        act: Act::Ocr,
        label: "Recognise text (OCR)…",
        enabled: idle,
        ..BASE
    },
    // The scan notice's button, for every page: greyed as Recognise text is (#466); the
    // OCR section makes the pages chosen editable.
    Action {
        act: Act::OcrToText,
        label: "Make text editable",
        enabled: idle,
        hint: "Recognise the text of every scanned page and write it as text you can edit, in \
               place of the picture of it.",
        palette: false,
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::OcrArea),
        label: "Recognise text in an area",
        icon: icon::SCAN,
        hint: "Drag boxes over text in a picture or a scan to recognise it, even on a page \
               with text of its own.",
        ..BASE
    },
    Action {
        act: Act::Merge,
        label: "Append PDFs…",
        icon: icon::STACK_PLUS,
        // Files are read in the background, one append at a time.
        enabled: idle,
        ..BASE
    },
    Action {
        act: Act::Split,
        label: "Split into files…",
        ..BASE
    },
    Action {
        act: Act::PageLabels,
        label: "Page labels…",
        hint: "Number pages your own way, such as i, ii, iii then 1, 2, 3, from the selected \
               pages or the current one.",
        ..BASE
    },
    Action {
        act: Act::HeaderFooter,
        label: "Headers, footers, Bates…",
        ..BASE
    },
    Action {
        act: Act::Watermark,
        label: "Watermark…",
        ..BASE
    },
    Action {
        act: Act::Props,
        label: "Properties…",
        ..BASE
    },
    Action {
        act: Act::ResetForm,
        label: "Reset form",
        enabled: |c| c.form && !c.held,
        hint: "Put every field back to its default value. Can be undone.",
        ..BASE
    },
    Action {
        act: Act::ImportFormData,
        label: "Import form data…",
        enabled: |c| c.form && !c.held,
        hint: "Fill the form in from a form data file (FDF or XFDF) saved by LimarePDF or \
               another PDF app, or from a row of a spreadsheet (CSV or tab-delimited text). \
               Only its values are taken. Can be undone.",
        ..BASE
    },
    Action {
        act: Act::ExportFormData,
        label: "Export form data…",
        enabled: |c| c.form && !c.busy,
        hint: "Save the form's values as a form data file (FDF or XFDF), to fill in another \
               copy of the form here or in another PDF app, or as a spreadsheet (CSV or \
               tab-delimited text).",
        ..BASE
    },
    Action {
        act: Act::GatherFormData,
        label: "Gather form data…",
        enabled: |c| !c.gathering,
        hint: "Put the values of many filled-in forms (PDFs, or FDF and XFDF files) into one \
               spreadsheet (CSV or tab-delimited text), a row for each.",
        ..BASE
    },
    Action {
        act: Act::FlattenForm,
        label: "Flatten form…",
        enabled: |c| c.form && !c.held,
        hint: "Make the fields part of the pages, as they look now, so they can't be \
               changed. Can be undone.",
        ..BASE
    },
    // Making forms (#231): Forms and sign > Create fields, as Acrobat's Prepare a form.
    Action {
        act: Act::Tool(Tool::Field(NewField::Text)),
        label: "Text field",
        icon: icon::TEXTBOX,
        enabled: fields_made,
        hint: "Drag a box on the page for a field to type in, or click for one of the usual \
               size.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Field(NewField::Checkbox)),
        label: "Checkbox",
        icon: icon::CHECK_SQUARE,
        enabled: fields_made,
        hint: "Click on the page for a box to tick, or drag one.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Field(NewField::Radio)),
        label: "Radio button",
        icon: icon::RADIO_BUTTON,
        enabled: fields_made,
        hint: "Click on the page for a choice of one among several. Buttons put down one \
               after another are one group; Esc starts a new group.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Field(NewField::Dropdown)),
        label: "Drop-down list",
        icon: icon::CARET_CIRCLE_DOWN,
        enabled: fields_made,
        hint: "Drag a box on the page for a list that opens to choose from, or click for one \
               of the usual size.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Field(NewField::List)),
        label: "List box",
        icon: icon::LIST_DASHES,
        enabled: fields_made,
        hint: "Drag a box on the page for a list to choose from, or click for one of the \
               usual size.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Field(NewField::Button)),
        label: "Button",
        icon: icon::CURSOR_CLICK,
        enabled: fields_made,
        hint: "Drag a box on the page for a button that does something when clicked, such \
               as reset the form or go to a page, or click for one of the usual size.",
        ..BASE
    },
    Action {
        act: Act::Tool(Tool::Field(NewField::Signature)),
        label: "Signature field",
        icon: icon::SIGNATURE,
        enabled: fields_made,
        hint: "Drag a box on the page where someone will sign with a digital ID, or click \
               for one of the usual size.",
        ..BASE
    },
    Action {
        act: Act::DetectFields,
        label: "Detect fields…",
        icon: icon::LIST_MAGNIFYING_GLASS,
        // A task: not while another runs.
        enabled: |c| fields_made(c) && !c.busy,
        hint: "Make form fields where the pages draw places to fill in: lines and boxes to \
               write in, tick boxes and rows of character boxes, each named from its label.",
        ..BASE
    },
    Action {
        act: Act::LockField,
        label: "Lock field",
        icon: icon::LOCK,
        enabled: |c| c.field_sel && c.field_changes && !c.held,
        hint: "Keep the selected fields from being moved, changed or deleted until they are \
               unlocked.",
        ..BASE
    },
    Action {
        act: Act::UnlockField,
        label: "Unlock field",
        icon: icon::LOCK_OPEN,
        enabled: |c| c.field_sel && c.field_locked && !c.held,
        hint: "Let the selected fields that are locked be moved, changed or deleted again.",
        ..BASE
    },
    Action {
        act: Act::UseFieldLook,
        label: "Use this look for new fields",
        icon: icon::PALETTE,
        enabled: |c| c.field_look,
        hint: "Give new fields of the selected field's kind its font, size, colours, border \
               and alignment, or its mark.",
        ..BASE
    },
    Action {
        act: Act::FlattenAnnots,
        label: "Flatten annotations…",
        enabled: editable,
        hint: "Make comments, notes, highlights and drawings part of the pages, as they \
               look now, so they are no longer comments. Can be undone.",
        ..BASE
    },
    Action {
        act: Act::ApplyRedactions,
        label: "Apply redactions…",
        icon: icon::EYE_SLASH,
        enabled: marked,
        hint: "Remove the text, pictures and drawings under the redaction marks for good, \
               and fill the areas and write their overlay text as each mark's look says.",
        ..BASE
    },
    Action {
        act: Act::FinishSigning,
        label: "Finish signing…",
        icon: icon::SIGNATURE,
        enabled: signing,
        hint: "Draw the signatures, dates, ticks and other items put down with Fill and \
               sign into the pages, so they can no longer be moved or removed as items.",
        ..BASE
    },
    Action {
        act: Act::RemoveHidden,
        label: "Remove hidden information…",
        icon: icon::BROOM,
        enabled: editable,
        hint: "Remove metadata, scripts, attachments, hidden layers and other information that \
               travels with the file but isn't on its pages.",
        ..BASE
    },
    Action {
        act: Act::Security,
        label: "Password security…",
        ..BASE
    },
    Action {
        act: Act::Signatures,
        label: "Digital signatures",
        icon: icon::SEAL_CHECK,
        hint: "List the document's digital signatures and whether they are valid.",
        ..BASE
    },
    Action {
        act: Act::CheckOnline,
        label: "Check signatures online",
        icon: icon::CLOUD,
        enabled: checkable_online,
        hint: crate::signatures::CHECK_ONLINE,
        ..BASE
    },
    Action {
        act: Act::AddValidation,
        label: "Add long-term validation…",
        icon: icon::CERTIFICATE,
        enabled: validatable,
        hint: crate::signatures::ADD_VALIDATION,
        ..BASE
    },
    Action {
        act: Act::SignDigital,
        label: "Sign with digital ID…",
        icon: icon::SEAL_CHECK,
        enabled: signable,
        hint: "Sign so that others can check who signed and whether anything changed \
               afterwards. The signed document is saved as a new file.",
        ..BASE
    },
    Action {
        act: Act::Certify,
        label: "Certify…",
        icon: icon::CERTIFICATE,
        enabled: signable,
        hint: "Sign as the document's author, choosing what others may change afterwards. \
               Only before anyone has signed it.",
        ..BASE
    },
    Action {
        act: Act::DigitalIds,
        label: "Digital IDs…",
        icon: icon::IDENTIFICATION_CARD,
        enabled: always,
        hint: "Create, import, export or remove the digital IDs you sign documents with.",
        ..BASE
    },
    Action {
        act: Act::TrustedCertificates,
        label: "Trusted certificates…",
        icon: icon::CERTIFICATE,
        enabled: always,
        hint: "The signers and certificate authorities you trust when LimarePDF checks digital \
               signatures.",
        ..BASE
    },
    Action {
        act: Act::Settings,
        label: "Settings…",
        icon: icon::GEAR_SIX,
        // As in Firefox, Chrome, VS Code and macOS apps.
        keys: &[k(C, Key::Comma)],
        enabled: always,
        ..BASE
    },
    // ---------------------------------------------------------------- Help
    Action {
        act: Act::UserGuide,
        label: "User guide",
        icon: icon::BOOK_OPEN_TEXT,
        hint: "Opens LimarePDF's guide in your browser.",
        enabled: always,
        ..BASE
    },
    Action {
        act: Act::ReportProblem,
        label: "Report a problem",
        icon: icon::BUG,
        hint: "Opens LimarePDF's issues page in your browser.",
        enabled: always,
        ..BASE
    },
    Action {
        act: Act::About,
        label: "About",
        enabled: always,
        ..BASE
    },
];

/// The registry entry for `act`.
pub fn get(act: Act) -> &'static Action {
    ACTIONS
        .iter()
        .find(|a| a.act == act)
        .unwrap_or_else(|| panic!("{act:?} is not in ACTIONS"))
}

/// The command's name for messages, without a trailing "…".
pub fn name(act: Act) -> &'static str {
    ACTIONS
        .iter()
        .find(|a| a.act == act)
        .map_or("The command", |a| a.label.trim_end_matches('…'))
}

/// Shortcuts in the order to test them: those with Shift or Alt first, since egui
/// ignores extra Shift and Alt when matching (Ctrl+Shift+S would also match Ctrl+S).
pub fn shortcuts() -> Vec<(&'static Action, KeyboardShortcut)> {
    let mut v: Vec<_> = ACTIONS
        .iter()
        .flat_map(|a| a.keys.iter().map(move |k| (a, *k)))
        .collect();
    v.sort_by_key(|(_, k)| !(k.modifiers.shift || k.modifiers.alt));
    v
}

/// The command's name in the palette for screen readers: its label after its submenu's
/// name, if it has one ("Theme: Dark", "Page colours: Dark"), so commands of the same
/// label tell apart. The palette shows it as "Theme › Dark".
pub fn spoken_title(a: &Action) -> String {
    match menu::submenu(a.act) {
        None => a.label.to_string(),
        Some(sub) => format!("{sub}: {}", a.label),
    }
}

/// Whether every word of `query` appears in the command's label, or the names of the menu
/// and submenu it is in.
pub fn matches(a: &Action, query: &str) -> bool {
    let sub = menu::submenu(a.act).unwrap_or_default();
    let hay = format!("{} {sub} {}", a.label, menu::category(a.act)).to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|w| hay.contains(w))
}

/// The commands the command search lists for `query`, those in it that [`matches`] finds,
/// the closest names first (#392): the command named as typed, then those whose names start
/// with it, then those whose names hold every word, then those found by their menu's name;
/// each kind in the commands' order.
pub fn palette_matches(query: &str) -> Vec<&'static Action> {
    let typed = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let typed = typed.to_lowercase();
    let rank = |a: &Action| {
        let name = a.label.trim_end_matches('…').to_lowercase();
        if name == typed {
            0
        } else if name.starts_with(&typed) {
            1
        } else if typed.split(' ').all(|w| name.contains(w)) {
            2
        } else {
            3
        }
    };
    let mut found: Vec<&'static Action> = (ACTIONS.iter())
        .filter(|a| a.palette && matches(a, query))
        .collect();
    found.sort_by_key(|&a| rank(a));
    found
}

/// What a right-click menu offers, in groups separated by a line, for what is selected
/// after the click (right-clicking selects what is under the pointer first). Edit text is
/// offered for words and lines of page text, not for pictures or shapes alone.
pub fn context_items(sel: &Selection) -> &'static [&'static [Act]] {
    match sel {
        Selection::Words { .. } => &[
            // As a spelling suggestion is, first.
            &[Act::AcceptUncertain],
            &[Act::Cut, Act::Copy, Act::Paste, Act::SelectAllText],
            &[
                Act::EditObjectText,
                Act::Bold,
                Act::Italic,
                Act::Underline,
                Act::Strikethrough,
            ],
            &[Act::Mark(Mark::Highlight)],
            &[Act::Link],
            &[Act::MarkRedact],
            &[Act::PrintSelection, Act::SaveSelection],
        ],
        // A file attachment's Open file and Save file… first, as Acrobat's (#245; only a
        // file attachment's), then its Set Status and check mark (#244).
        Selection::Annot { .. } => &[
            &[Act::OpenAttached, Act::SaveAttached],
            // Only a polygon's or polyline's, where it was right-clicked (#243).
            &[Act::AddPoint, Act::DeletePoint],
            &STATUS,
            &[Act::Tick],
            &[Act::DeleteSelection],
        ],
        // Several: what they do together (#246's Q4 B).
        Selection::Annots { .. } => &[&STATUS, &[Act::Tick], &[Act::DeleteSelection]],
        // As Acrobat's field menu has them; only the one of Lock and Unlock that applies.
        Selection::Fields { .. } => &[
            &[
                Act::Cut,
                Act::Copy,
                Act::Paste,
                Act::Duplicate,
                Act::CopyToPages,
            ],
            &[Act::LockField, Act::UnlockField],
            &[Act::UseFieldLook],
            &FIELD_ALIGNS,
            &[Act::DeleteSelection],
        ],
        // Word's four for a link.
        Selection::Link { .. } => &[
            &[Act::EditLink, Act::OpenLink, Act::CopyLinkAddress],
            &[Act::RemoveLink],
        ],
        Selection::Objects { held, .. }
            if (held.iter()).any(|h| matches!(h.kind, ObjKind::Text | ObjKind::HiddenText)) =>
        {
            &[
                &[Act::Cut, Act::Copy],
                &[
                    Act::EditObjectText,
                    Act::EditParagraph,
                    Act::MoveText,
                    Act::CopyObjectText,
                ],
                &ALIGNS,
                &ORDER,
                &ROTATE,
                &[Act::DeleteObject],
            ]
        }
        // Cut and Copy first, as Word's picture menu has them (#463, #240).
        Selection::Objects { .. } => &[
            &[Act::Cut, Act::Copy],
            &[Act::ReplaceImage, Act::CropImage, Act::SaveImage],
            &ALIGNS,
            &ORDER,
            &ROTATE,
            &[Act::DeleteObject],
        ],
        Selection::None | Selection::Pages(_) => &[
            &[Act::Cut, Act::Copy, Act::Paste],
            &[Act::RotR, Act::RotL, Act::Crop, Act::Resize],
            &MOVES,
            &[
                Act::Blank,
                Act::InsertImages,
                Act::InsertPdf,
                Act::Extract,
                Act::Delete,
            ],
        ],
    }
}

/// The page moves in the band's Move menu and the pages' right-click menu: the row moves
/// are keys (and the Pages menu's), since a row is the grid's.
pub const MOVES: [Act; 4] = [
    Act::MovePages(PageMove::Earlier),
    Act::MovePages(PageMove::Later),
    Act::MovePages(PageMove::Start),
    Act::MovePages(PageMove::End),
];

/// Align and Distribute, in the objects' right-click menu as the submenu Align objects;
/// with Snap to objects, the band's Align objects menu.
pub const ALIGNS: [Act; 8] = [
    Act::Align(Align::Left),
    Act::Align(Align::Centre),
    Act::Align(Align::Right),
    Act::Align(Align::Top),
    Act::Align(Align::Middle),
    Act::Align(Align::Bottom),
    Act::Distribute(Axis::Across),
    Act::Distribute(Axis::Down),
];

/// The form fields' Align objects (#402): [`ALIGNS`], then Same width, height and size.
pub const FIELD_ALIGNS: [Act; 11] = [
    Act::Align(Align::Left),
    Act::Align(Align::Centre),
    Act::Align(Align::Right),
    Act::Align(Align::Top),
    Act::Align(Align::Middle),
    Act::Align(Align::Bottom),
    Act::Distribute(Axis::Across),
    Act::Distribute(Axis::Down),
    Act::SameSize(Extent::Width),
    Act::SameSize(Extent::Height),
    Act::SameSize(Extent::Both),
];

/// Whether `group` is a right-click menu's Align objects: shown as a submenu, and not on
/// the floating bar.
fn aligns(group: &[Act]) -> bool {
    group == ALIGNS || group == FIELD_ALIGNS
}

/// Bring to front, Bring forward, Send backward and Send to back (#237): the objects'
/// right-click menu's submenu Order, as Google Docs has it, and the band's Order menu. The
/// floating bar has the first and last ([`toolbar_items`]).
pub const ORDER: [Act; 4] = [
    Act::Order(Order::Front),
    Act::Order(Order::Forward),
    Act::Order(Order::Backward),
    Act::Order(Order::Back),
];

/// Rotate clockwise 90°, Rotate counter-clockwise 90° (#238), Flip horizontally and Flip
/// vertically (#239): the objects' right-click menu's submenu Rotate, after Order, and the
/// band's Rotate menu, as Google Slides has them. Alt and the arrows' 15° turns are keys.
pub const ROTATE: [Act; 4] = [
    Act::Turn(Turn::Clockwise),
    Act::Turn(Turn::CounterClockwise),
    Act::Flip(Flip::Horizontal),
    Act::Flip(Flip::Vertical),
];

/// A comment's statuses, in Acrobat's order: the comments' right-click menu's submenu Set
/// status (#244).
pub const STATUS: [Act; 5] = [
    Act::SetStatus(ReviewState::None),
    Act::SetStatus(ReviewState::Accepted),
    Act::SetStatus(ReviewState::Cancelled),
    Act::SetStatus(ReviewState::Completed),
    Act::SetStatus(ReviewState::Rejected),
];

/// The text styles, as word processors' menus and bars list them.
const STYLES: &[Act] = &[Act::Bold, Act::Italic, Act::Underline, Act::Strikethrough];

/// The right-click menu of text being typed on the page, as word processors' menu for
/// text: Cut, Copy and Paste, then the styles where they apply.
const TYPING: &[&[Act]] = &[
    &[Act::JoinHyphen, Act::KeepHyphen],
    &[Act::Cut, Act::Copy, Act::Paste],
    STYLES,
    &[Act::EditParagraph],
];

/// The commands of the right-click menu of text being typed.
#[cfg(test)]
pub fn typing_items() -> Vec<Act> {
    TYPING.iter().flat_map(|g| g.iter().copied()).collect()
}

/// Fill the right-click menu of what is selected: only the commands that are available now.
pub fn context_menu(ui: &mut egui::Ui, sel: &Selection, c: &Ctx, acts: &mut Vec<Act>) {
    menu_of(ui, context_items(sel), c, acts);
}

/// Fill the right-click menu of text being typed on the page.
pub fn typing_menu(ui: &mut egui::Ui, c: &Ctx, acts: &mut Vec<Act>) {
    menu_of(ui, TYPING, c, acts);
}

/// A ruler's right-click menu (#242): the units, as Acrobat's, then Hide rulers.
const RULER_MENU: &[&[Act]] = &[
    &[
        Act::Units(crate::units::Unit::In),
        Act::Units(crate::units::Unit::Mm),
        Act::Units(crate::units::Unit::Pt),
    ],
    &[Act::ToggleRulers],
    GUIDE_MENU[0],
];

/// A guide's right-click menu, after its Remove guide (Acrobat's).
const GUIDE_MENU: &[&[Act]] = &[&[Act::ClearPageGuides, Act::ClearGuides]];

/// Fill a ruler's right-click menu.
pub fn ruler_menu(ui: &mut egui::Ui, c: &Ctx, acts: &mut Vec<Act>) {
    menu_of(ui, RULER_MENU, c, acts);
}

/// Fill a guide's right-click menu after its Remove guide.
pub fn guide_menu(ui: &mut egui::Ui, c: &Ctx, acts: &mut Vec<Act>) {
    menu_of(ui, GUIDE_MENU, c, acts);
}

fn menu_of(ui: &mut egui::Ui, groups: &[&[Act]], c: &Ctx, acts: &mut Vec<Act>) {
    let mut first = true;
    for group in groups {
        let items: Vec<&Action> = group
            .iter()
            .map(|&a| get(a))
            .filter(|a| (a.enabled)(c))
            .collect();
        if items.is_empty() {
            continue;
        }
        if !first {
            ui.separator();
        }
        first = false;
        // The moves as one submenu, as in the Pages menu; Align and Distribute as in Edit's.
        if group == &MOVES {
            ui.menu_button("Move pages", |ui| menu_list(ui, items, c, acts));
            continue;
        }
        if aligns(group) {
            ui.menu_button("Align objects", |ui| menu_list(ui, items, c, acts));
            continue;
        }
        if group == &ORDER {
            ui.menu_button("Order", |ui| menu_list(ui, items, c, acts));
            continue;
        }
        if group == &ROTATE {
            ui.menu_button("Rotate", |ui| menu_list(ui, items, c, acts));
            continue;
        }
        if group == &STATUS {
            ui.menu_button("Set status", |ui| menu_list(ui, items, c, acts));
            continue;
        }
        for a in &items {
            menu_item(ui, a, c, acts);
        }
        if items.iter().any(|a| a.act == Act::Mark(Mark::Highlight)) {
            ui.menu_button("Other marks and colours", |ui| markup::menu(ui, c, acts));
        }
    }
}

/// What a greyed command says when nothing else explains it.
const NOT_NOW: &str = "Not available just now.";
/// What a greyed command that acts on words says.
const SELECT_TEXT: &str = "Select some text first.";
const SELECT_LINE: &str = "Select a line of text first.";
const SELECT_PICTURE: &str = "Select a picture first.";
const BUSY: &str = "Waits until the task under way finishes.";
/// What a greyed command that moves or changes form fields says when one selected is
/// locked or signed, or none is.
const FIELDS_FIXED: &str = "Select form fields that aren't locked or signed first.";
/// Why Reduce file size is off for a signed document (ENH-19's plan, Q2).
pub const SIGNED_KEEPS: &str =
    "Signed documents keep exactly what was signed, so they can't be made smaller.";

/// Why command `a` can't be used in `c`, for its greyed button or menu item: the first of
/// the things it may wait for, in the order people meet them, that would let it be used.
pub fn why_not(c: &Ctx, a: &Action) -> &'static str {
    // The one command the interface greys, with or without a document (ENH-45).
    if a.act == Act::ToggleCompact && c.minimal {
        return FULL_ONLY;
    }
    // With or without a document, one at a time (#428).
    if a.act == Act::GatherFormData {
        return "Form data is being gathered: wait for it to finish, or cancel it in the status \
                bar.";
    }
    if !c.doc {
        return "Open a document first.";
    }
    // Asking online waits for the signatures' check, once at a time (#252).
    if a.act == Act::CheckOnline {
        return match c.sig_check {
            SigCheck::None => "This document has no digital signatures.",
            SigCheck::Pending => "Waits until the digital signatures are checked.",
            SigCheck::Failed => "LimarePDF can't check this document's digital signatures.",
            SigCheck::Asking | SigCheck::Ready => "Waits until the servers have answered.",
        };
    }
    // Adding long-term validation waits for it too (#252), then as other commands do.
    if a.act == Act::AddValidation && c.sig_check != SigCheck::Ready {
        return match c.sig_check {
            SigCheck::None => "This document has no digital signatures.",
            SigCheck::Pending => "Waits until the digital signatures are checked.",
            SigCheck::Failed => "LimarePDF can't check this document's digital signatures.",
            SigCheck::Asking | SigCheck::Ready => "Waits until the servers have answered.",
        };
    }
    // Objects that could be flipped but for a line of text among them (#239).
    if matches!(a.act, Act::Flip(_)) && lines_among(c) {
        return "Lines of text can't be flipped.";
    }
    // A comment that turns, which isn't flipped; a text box turned by quarter turns (#247).
    if matches!(a.act, Act::Flip(_)) && c.annot_turns && !c.held {
        return "Comments can't be flipped.";
    }
    // Several comments, which move together but turn one at a time (#246).
    if matches!(a.act, Act::Turn(_)) && c.annots > 1 && !c.held {
        return "Comments turn one at a time: select one to turn it.";
    }
    if matches!(a.act, Act::Flip(_)) && c.annots > 1 && !c.held {
        return "Comments can't be flipped.";
    }
    if matches!(a.act, Act::Turn(_)) && c.annot_turns && !c.annot_steps && !c.held {
        return "A text box turns by quarter turns: Rotate clockwise or counter-clockwise 90°, \
                or its turn handle.";
    }
    // An XFA-only form's fields are out of reach: said as that, not as no fields (#233).
    if matches!(a.act, Act::ImportFormData | Act::ExportFormData) && c.xfa_only {
        return "This form was made for Adobe Reader (an XFA form): only Adobe software can \
                fill it in or export its values. The Form fields view shows its answers, read \
                only.";
    }
    // A button with the keyboard has no value to clear (#401).
    if a.act == Act::ClearField && c.field_button {
        return "A button holds no value to clear.";
    }
    // Where the hyphen commands act.
    if matches!(a.act, Act::JoinHyphen | Act::KeepHyphen) && !c.hyphen {
        return "Click in a word whose hyphen is marked in a paragraph first.";
    }
    // Text the alignments can't act on, or not justify, said as what it is (NEW-15).
    if matches!(a.act, Act::AlignText(_)) && !c.held {
        match c.aligns {
            Aligns::Field => return "A field's alignment is set by its form.",
            Aligns::NewText => return "New text's lines end at Enter: there's nothing to justify.",
            Aligns::TextBox => return "A text box can't keep justified text.",
            Aligns::PageText | Aligns::Nothing => {}
        }
    }
    // What a command may wait for, given, and what it says then.
    type Fix = (fn(&mut Ctx), &'static str);
    let fixes: [Fix; 53] = [
        (|d| d.busy = false, BUSY),
        (|d| d.held = false, BUSY),
        // A picture isn't cropped while the pages' crop is being set (#239).
        (|d| d.cropping = false, "Finish cropping the pages first."),
        (|d| d.signed = false, SIGNED_KEEPS),
        (
            |d| d.xfa_only = false,
            "This form was made for Adobe Reader (an XFA form): only Adobe software can add \
             fields to it.",
        ),
        // A match to type over first: while the search runs, that it waits for it.
        (|d| d.found_match = true, "Find a match to replace first."),
        (
            |d| d.search_waits = false,
            "Waits until the search is done.",
        ),
        (
            |d| d.search_running = false,
            "Waits until the search is done.",
        ),
        (|d| d.saving = false, "Waits until the document is saved."),
        (|d| d.file = true, "Save the document as a file first."),
        (|d| d.docs = 2, "Open another document first."),
        (|d| d.can_undo = true, "Nothing to undo."),
        (|d| d.can_redo = true, "Nothing to redo."),
        // Form fields selected that would do, but for one locked or signed (#402).
        (|d| d.field_changes |= d.field_sel, FIELDS_FIXED),
        // In Organise's grid, where nothing is typed or selected but pages, these first.
        (|d| d.cut |= d.organise, "Cut or copy pages first."),
        (|d| d.pages |= d.organise, "Select pages first."),
        (|d| d.words = true, SELECT_TEXT),
        (
            |d| d.typing = true,
            "Click in text being typed, or where new text goes, first.",
        ),
        (
            |d| d.aligns = Aligns::PageText,
            "Click in a paragraph's text first.",
        ),
        // Indents and line spacing act on a paragraph only, not a line edited alone (#241).
        (
            |d| d.para_open = true,
            "Click in a paragraph's text, with Paragraph on, first.",
        ),
        (|d| d.pages = true, "Select pages first."),
        (
            |d| {
                (d.object, d.obj_kind) = (true, Some(ObjKind::Text));
                (d.obj_text, d.obj_lines, d.obj_only_text) = (true, true, true);
            },
            SELECT_LINE,
        ),
        // A picture in place of a line: no lines among them then (Flip).
        (
            |d| {
                (d.object, d.obj_kind) = (true, Some(ObjKind::Image));
                (d.obj_text, d.obj_lines, d.obj_only_text) = (false, false, false);
            },
            SELECT_PICTURE,
        ),
        (|d| d.object = true, "Select something on the page first."),
        // A comment's status and tick (#244).
        (|d| d.annot = true, "Select a comment first."),
        // A polygon's points, from where it was right-clicked (#243).
        (
            |d| d.point_side = true,
            "Right-click a side of a polygon or polyline first.",
        ),
        (
            |d| d.point_corner = true,
            "Right-click a point of a polygon or polyline first: a polygon keeps three points, \
             a polyline two.",
        ),
        // An attached file (#245): one of a type that opens, then one at all.
        (|d| d.annot_opens = true, OPENS_NOT),
        (
            |d| (d.annot_file, d.annot_opens) = (true, true),
            "Select a file attachment first.",
        ),
        (
            |d| (d.object_moves, d.annot_moves) = (true, true),
            "Select something the tool in use can move first.",
        ),
        (
            |d| d.objects = d.objects.max(3),
            "Select three or more objects first.",
        ),
        // Form fields at all (Duplicate), then ones that can change (Lock), then Same width,
        // height and size's two and Distribute's three (#402).
        (|d| d.field_sel = true, "Select form fields first."),
        (
            |d| (d.field_sel, d.field_changes) = (true, true),
            FIELDS_FIXED,
        ),
        (
            |d| (d.field_sel, d.field_changes, d.fields) = (true, true, d.fields.max(2)),
            "Select two or more form fields first.",
        ),
        (
            |d| {
                if d.field_sel {
                    d.fields = d.fields.max(3);
                }
            },
            "Select three or more form fields first.",
        ),
        // After the fields: a document of one page never has other pages.
        (|d| d.many_pages = true, "This document has only one page."),
        // Guides to clear (#242).
        (|d| d.page_guides = true, "This page has no guides."),
        (|d| d.any_guides = true, "This document has no guides."),
        // A link selected that goes where the command can't, before a link at all.
        (
            |d| d.link_opens = true,
            "LimarePDF doesn't open links to other files, programs or scripts.",
        ),
        (
            |d| d.link_address = true,
            "This link doesn't go to a web or email address.",
        ),
        (
            |d| (d.link, d.link_opens, d.link_address) = (true, true, true),
            "Select a link first.",
        ),
        (|d| d.signing = true, crate::signing::NOTHING_PLACED),
        (|d| d.marked = true, "Mark something for redaction first."),
        (
            |d| d.uncertain_word = true,
            "Right-click a recognised word marked uncertain first.",
        ),
        (|d| d.form = true, "This document has no form fields."),
        (|d| d.field = true, "Click in a form field first."),
        (
            |d| (d.field_sel, d.field_locked) = (true, true),
            "Select a locked form field first.",
        ),
        (
            |d| d.field_look = true,
            "Select a form field other than a push button first.",
        ),
        (
            |d| d.tool = Some(Tool::Select),
            "Choose the Select tool first.",
        ),
        (|d| d.tool = Some(Tool::Read), "Choose the Read tool first."),
        (|d| d.layout = Layout::Facing, "Shown only in facing pages."),
        (|d| d.organise = true, "Choose Organise pages first."),
        (|d| d.organise = false, "Go back to the page view first."),
    ];
    let helps = |fix: fn(&mut Ctx)| {
        let mut d = *c;
        fix(&mut d);
        (a.enabled)(&d)
    };
    // Paste types over words selected too, but where typed text goes is said first; Duplicate
    // copies objects of any kind, not lines or pictures alone (#240).
    let skip = |why: &str| match a.act {
        Act::Paste => why == SELECT_TEXT,
        Act::Duplicate => why == SELECT_LINE || why == SELECT_PICTURE,
        _ => false,
    };
    if let Some((_, why)) = (fixes.iter()).find(|(fix, why)| !skip(why) && helps(*fix)) {
        return why;
    }
    // It waits for several: the one that, with those before it, lets it be used.
    let mut d = *c;
    for (fix, why) in fixes {
        fix(&mut d);
        if (a.enabled)(&d) {
            return why;
        }
    }
    NOT_NOW
}

/// Tooltip for a greyed command in `c` ([`greyed_ui`]): its name and shortcut, why it can't
/// be used, then what it does.
pub fn greyed_tip(ui: &mut egui::Ui, a: &Action, c: &Ctx) {
    greyed_why(ui, a, why_not(c, a));
}

/// [`greyed_tip`] for command `a` greyed for the reason `why`.
pub fn greyed_why(ui: &mut egui::Ui, a: &Action, why: &str) {
    let title = titled(ui.ctx(), a);
    greyed_ui(ui, Some(&title), why, a.hint);
}

/// How a greyed command's reason `why` is said in its tooltip: as not available now, then
/// why, so it reads apart from what the command does; "Not available just now." alone.
pub fn unavailable(why: &str) -> String {
    match why {
        NOT_NOW => NOT_NOW.into(),
        _ => format!("Not available now. {why}"),
    }
}

/// A greyed control's tooltip: `title` (its name, and shortcut) where given, then its reason
/// `why` on a line of its own ([`unavailable`]) after the info icon, both in the caution
/// colour, then `hint`, what it does, as the tooltip of the control in use says it.
pub fn greyed_ui(ui: &mut egui::Ui, title: Option<&str>, why: &str, hint: &str) {
    if let Some(title) = title {
        ui.label(title);
    }
    let caution = theme::tone(ui.visuals().dark_mode, theme::Tone::Caution);
    let paint = |t: egui::RichText| match caution {
        Some(c) => t.color(c),
        None => t,
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(paint(theme::icon(icon::INFO)));
        ui.label(paint(egui::RichText::new(unavailable(why))));
    });
    if !hint.is_empty() {
        ui.label(hint);
    }
}

/// The shortcut a command's menus and tooltips show: its first, but on a Mac one with Cmd
/// before a plain function key, as Mac apps show Find next as ⌘G. A key a command has only on
/// a Mac (Strikethrough's) isn't shown elsewhere.
/// How shortcut `k` is written: as egui writes it, but a punctuation key as its sign, as
/// menus write it ("Ctrl+,", "Ctrl+="), where egui off a Mac writes its name ("Ctrl+Comma").
/// The arrows keep their names, which every font has.
pub fn key_text(ctx: &egui::Context, k: &KeyboardShortcut) -> String {
    let text = ctx.format_shortcut(k);
    let key = k.logical_key;
    let arrow = matches!(
        key,
        Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp
    );
    match text.strip_suffix(key.name()) {
        Some(head) if !arrow => format!("{head}{}", key.symbol_or_name()),
        _ => text,
    }
}

pub fn shown_key(ctx: &egui::Context, a: &Action) -> Option<KeyboardShortcut> {
    let mac = ctx.os() == egui::os::OperatingSystem::Mac;
    let first = a
        .keys
        .first()
        .copied()
        .filter(|k| mac || !k.modifiers.mac_cmd)?;
    let plain_f = first.modifiers.is_none() || first.modifiers == Modifiers::SHIFT;
    let f_key = matches!(first.logical_key, Key::F1 | Key::F2 | Key::F3 | Key::F4);
    let cmd = a.keys.iter().find(|k| k.modifiers.command).copied();
    match mac && plain_f && f_key {
        true => cmd.or(Some(first)),
        false => Some(first),
    }
}

/// A command's label and the shortcut it shows ([`shown_key`]): its tooltip's first line.
fn titled(ctx: &egui::Context, a: &Action) -> String {
    match shown_key(ctx, a) {
        Some(k) => format!("{} ({})", a.label, key_text(ctx, &k)),
        None => a.label.to_string(),
    }
}

/// Tooltip for a command: its label and the shortcut it shows ([`shown_key`]), then its
/// hint on a line of its own.
pub fn tooltip(ctx: &egui::Context, a: &Action) -> String {
    let name = titled(ctx, a);
    if a.hint.is_empty() {
        name
    } else {
        format!("{name}\n{}", a.hint)
    }
}

/// The floating toolbar's buttons: the right-click menu's commands that are available now
/// and have an icon, in groups, but for Align objects. While a line or paragraph is edited
/// on the page, the styles, then Cut, Copy and Paste for what is selected in it, as the keys
/// do there (ENH-20). Centre, as Word's mini toolbar has it, after the styles, or for lines
/// selected with the arrow after their text's commands; not in the right-click menu.
pub fn toolbar_items(sel: &Selection, c: &Ctx) -> Vec<Vec<&'static Action>> {
    const CENTRE: &[Act] = &[Act::AlignText(TextAlign::Centre)];
    const LINE_EDIT: &[&[Act]] = &[STYLES, CENTRE, &[Act::Cut, Act::Copy, Act::Paste]];
    let items = if c.line_edit {
        LINE_EDIT
    } else {
        context_items(sel)
    };
    // Align and Distribute are the menus' only, as word processors' floating bars have it,
    // and so is Rotate (#238), as in PowerPoint's and Google Slides'; of Order, Bring to front
    // and Send to back, as Word's picture bar has them (#237's Q3).
    const FRONT_BACK: &[Act] = &[Act::Order(Order::Front), Act::Order(Order::Back)];
    let mut groups: Vec<&[Act]> = (items.iter().copied())
        .filter(|g| !aligns(g) && *g != ROTATE)
        .map(|g| if g == ORDER { FRONT_BACK } else { g })
        .collect();
    if !c.line_edit {
        let after = |g: &&[Act]| g.contains(&Act::Bold) || g.contains(&Act::EditObjectText);
        if let Some(at) = groups.iter().position(after) {
            groups.insert(at + 1, CENTRE);
        }
    }
    (groups.into_iter())
        .map(|g| {
            // Link stays in the selected words' menu: the bar keeps to styling and markup.
            // Tick is the inspector's and the cards' tick box (#244). Add point and Delete
            // point are where a polygon was right-clicked (#243).
            let menu_only = [Act::Link, Act::Tick, Act::AddPoint, Act::DeletePoint];
            let usable =
                |a: &&Action| (a.enabled)(c) && !a.icon.is_empty() && !menu_only.contains(&a.act);
            g.iter().map(|&a| get(a)).filter(usable).collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect()
}

/// The selection's buttons from [`toolbar_items`], in the ui's direction, groups apart:
/// for the floating bar, the inspector's top and its strip. Highlight has a menu beside
/// it for the other marks and the colours.
pub fn context_buttons(
    ui: &mut egui::Ui,
    groups: &[Vec<&'static Action>],
    c: &Ctx,
    acts: &mut Vec<Act>,
) {
    for (n, group) in groups.iter().enumerate() {
        if n > 0 {
            ui.separator();
        }
        for a in group {
            let glyph = match a.act {
                // A bold B and a slanted I with serifs, as the inspector and word
                // processors show them; the icon is drawn inside some padding.
                Act::Bold => egui::RichText::new("B")
                    .family(crate::theme::semibold())
                    .size(16.0),
                Act::Italic | Act::Underline | Act::Strikethrough => {
                    crate::theme::icon(a.icon).size(19.0)
                }
                _ => crate::theme::icon(a.icon).size(16.0),
            };
            let b = egui::Button::new(glyph)
                .frame_when_inactive(false)
                .min_size(egui::vec2(26.0, 26.0));
            // Centre pressed while the paragraph is centred, as the band's button is, and
            // Crop image while the picture is cropped (#239), said so to a screen reader too;
            // the others have no pressed state here.
            let pressed = (matches!(a.act, Act::AlignText(_) | Act::CropImage))
                .then(|| a.checked.is_some_and(|f| f(c)));
            let b = match pressed {
                Some(on) => b.frame_when_inactive(on).selected(on),
                None => b,
            };
            let r = ui.add(b);
            let name = a.label.trim_end_matches('…');
            r.widget_info(|| match pressed {
                Some(on) => egui::WidgetInfo::selected(egui::Role::Button, true, on, name),
                None => egui::WidgetInfo::labeled(egui::Role::Button, true, name),
            });
            if r.on_hover_text(tooltip(ui.ctx(), a)).clicked() {
                acts.push(a.act);
            }
            if a.act == Act::Mark(Mark::Highlight) {
                let more = egui::Button::new(crate::theme::icon(icon::CARET_DOWN).size(12.0))
                    .frame_when_inactive(false)
                    .min_size(egui::vec2(16.0, 26.0));
                egui::containers::menu::MenuButton::from_button(more)
                    .ui(ui, |ui| markup::menu(ui, c, acts))
                    .0
                    .on_hover_text("Other marks and colours");
            }
        }
    }
}

/// Commands `list` in a menu, with a line where the File menu has one between them
/// ([`menu::line_between`]).
pub fn menu_list<'a>(
    ui: &mut egui::Ui,
    list: impl IntoIterator<Item = &'a Action>,
    c: &Ctx,
    acts: &mut Vec<Act>,
) {
    let mut before = None;
    for a in list {
        if before.is_some_and(|b| menu::line_between(b, a.act)) {
            ui.separator();
        }
        menu_item(ui, a, c, acts);
        before = Some(a.act);
    }
}

/// One of several choices, the one in use marked with a dot in the menus, as word
/// processors mark them (#455): the theme, the accent colour, the pages' colours and their
/// layout. Choosing the one in use there changes nothing.
fn one_of_several(act: Act) -> bool {
    matches!(
        act,
        Act::Theme(_) | Act::Accent(_) | Act::PageColours(_) | Act::Layout(_) | Act::SetStatus(_)
    )
}

/// A menu item's label, then its key at the right, faint, as egui's buttons show their
/// shortcut: for the tick boxes and radio items, which have no shortcut of their own (#455).
fn with_key<'a>(ctx: &egui::Context, a: &'a Action) -> egui::Atoms<'a> {
    let mut atoms = egui::Atoms::new(a.label);
    if let Some(k) = shown_key(ctx, a) {
        atoms.push_right(egui::Atom::grow());
        atoms.push_right(egui::RichText::new(key_text(ctx, &k)).weak());
    }
    atoms
}

/// One menu entry: a tick box for on/off commands, a radio item for one of several, else a
/// button, each with its key. A click queues the command in `acts`.
pub fn menu_item(ui: &mut egui::Ui, a: &Action, c: &Ctx, acts: &mut Vec<Act>) {
    let enabled = (a.enabled)(c);
    // One of a set chosen by a key: the text's alignments, the one it has marked.
    let one_of = matches!(a.act, Act::AlignText(_));
    let chosen = a.checked.is_some_and(|on| on(c)) && one_of_several(a.act);
    let r = match (a.checked, a.act) {
        (Some(on), _) if one_of => {
            let key = shown_key(ui.ctx(), a).map(|k| key_text(ui.ctx(), &k));
            let b = egui::Button::new(a.label)
                .shortcut_text(key.unwrap_or_default())
                .selected(on(c));
            ui.add_enabled(enabled, b)
        }
        (Some(on), act) if one_of_several(act) => {
            let item = egui::RadioButton::new(on(c), with_key(ui.ctx(), a));
            ui.add_enabled(enabled, item)
        }
        (Some(on), _) => {
            let mut v = on(c);
            let item = egui::Checkbox::new(&mut v, with_key(ui.ctx(), a));
            ui.add_enabled(enabled, item)
        }
        // A tool: one of a set, the one in use ticked.
        (None, Act::Tool(t)) => {
            let on = c.tool == Some(t);
            ui.add_enabled(enabled, egui::RadioButton::new(on, a.label))
        }
        (None, _) => {
            let key = shown_key(ui.ctx(), a).map(|k| key_text(ui.ctx(), &k));
            let b = egui::Button::new(a.label).shortcut_text(key.unwrap_or_default());
            ui.add_enabled(enabled, b)
        }
    };
    let r = if a.hint.is_empty() {
        r
    } else {
        r.on_hover_text(a.hint)
    };
    let r = r.on_disabled_hover_ui(|ui| greyed_ui(ui, None, why_not(c, a), a.hint));
    // The choice in use, chosen again, stays: only the band's Facing pages button turns
    // its layout off (`App::act`).
    if r.clicked() && !chosen {
        acts.push(a.act);
        // A comment's status and tick are changes to it, as commands are, not settings
        // to try (#244).
        let change = matches!(a.act, Act::SetStatus(_) | Act::Tick);
        if a.checked.is_none() || one_of || change {
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A greyed command says why on hover: the first thing it waits for, in the order
    /// people meet them, and never only that it can't be used (for the usual states: no
    /// document; one open with each tool and nothing selected; words, a line or a picture
    /// selected; busy; saved).
    #[test]
    fn greyed_commands_say_why() {
        let open = Ctx {
            doc: true,
            tool: Some(Tool::Read),
            ..Ctx::default()
        };
        let why = |a: Act, c: &Ctx| {
            assert!(!(get(a).enabled)(c), "{a:?} can be used");
            why_not(c, get(a))
        };
        assert_eq!(why(Act::Bold, &Ctx::default()), "Open a document first.");
        assert_eq!(why(Act::Bold, &open), "Select some text first.");
        assert_eq!(why(Act::Undo, &open), "Nothing to undo.");
        assert_eq!(why(Act::Redo, &open), "Nothing to redo.");
        assert_eq!(why(Act::Copy, &open), "Select some text first.");
        // In the page view Paste can be used: the system's clipboard may hold a picture
        // (NEW-09's stage 3); in Organise it waits for pages cut or copied.
        assert!((get(Act::Paste).enabled)(&open), "Paste is greyed");
        let organising = Ctx {
            organise: true,
            ..open
        };
        assert_eq!(why(Act::Paste, &organising), "Cut or copy pages first.");
        let busy = Ctx {
            words: true,
            busy: true,
            held: true,
            ..open
        };
        assert_eq!(
            why(Act::Bold, &busy),
            "Waits until the task under way finishes."
        );
        // #252: Check online waits for the signatures' check, then for the servers; a task
        // under way doesn't hold it.
        let no_signatures = "This document has no digital signatures.";
        assert_eq!(why(Act::CheckOnline, &open), no_signatures);
        for (sig_check, said) in [
            (
                SigCheck::Pending,
                "Waits until the digital signatures are checked.",
            ),
            (
                SigCheck::Failed,
                "LimarePDF can't check this document's digital signatures.",
            ),
            (SigCheck::Asking, "Waits until the servers have answered."),
        ] {
            let c = Ctx { sig_check, ..open };
            assert_eq!(why(Act::CheckOnline, &c), said);
        }
        let ready = Ctx {
            sig_check: SigCheck::Ready,
            ..busy
        };
        assert!((get(Act::CheckOnline).enabled)(&ready));
        let line = Ctx {
            object: true,
            obj_kind: Some(ObjKind::Text),
            obj_text: true,
            obj_lines: true,
            obj_only_text: true,
            ..open
        };
        assert_eq!(why(Act::ReplaceImage, &line), "Select a picture first.");
        // Replace: no match yet, or the search running again for the document as it is.
        let match_first = "Find a match to replace first.";
        assert_eq!(why(Act::ReplaceMatch, &open), match_first);
        let waits = Ctx {
            search_waits: true,
            ..open
        };
        let waiting = "Waits until the search is done.";
        assert_eq!(why(Act::ReplaceMatch, &waits), waiting);
        let found = Ctx {
            found_match: true,
            ..open
        };
        assert!((get(Act::ReplaceMatch).enabled)(&found));
        // Replace all, besides, waits for the search to have looked through every page.
        assert_eq!(why(Act::ReplaceAll, &open), match_first);
        let running = Ctx {
            search_running: true,
            ..found
        };
        assert_eq!(why(Act::ReplaceAll, &running), waiting);
        assert!((get(Act::ReplaceMatch).enabled)(&running));
        assert!((get(Act::ReplaceAll).enabled)(&found));
        // Every greyed command in those states has a reason of its own.
        let tools = [Tool::Read, Tool::Select, Tool::Text, Tool::Rect, Tool::Note];
        let mut states: Vec<Ctx> = tools
            .iter()
            .map(|&t| Ctx {
                tool: Some(t),
                ..open
            })
            .collect();
        states.extend([Ctx::default(), busy, line]);
        states.push(Ctx {
            words: true,
            ..open
        });
        states.push(Ctx {
            obj_kind: Some(ObjKind::Image),
            obj_text: false,
            obj_lines: false,
            obj_only_text: false,
            ..line
        });
        for c in &states {
            for a in ACTIONS.iter().filter(|a| !(a.enabled)(c)) {
                let why = why_not(c, a);
                assert!(!why.is_empty() && why != NOT_NOW, "{:?}: {why:?}", a.act);
            }
        }
    }

    /// The commands that leave the document as it is, or change it as typing and drags on
    /// the page do: usable while a task changes it (#444). Copy and the tools are among
    /// them, though some are greyed then for reasons of their own.
    fn leaves_it(a: Act) -> bool {
        matches!(
            a,
            Act::About
                | Act::Open
                | Act::NewBlank
                | Act::NewFromImages
                | Act::Save
                | Act::SaveAs
                | Act::ExportText
                | Act::Extract
                | Act::Split
                | Act::CloseTab
                | Act::ToggleRecovery
                | Act::Quit
                | Act::Copy
                | Act::CopyObjectText
                | Act::CopyLinkAddress
                | Act::OpenLink
                | Act::SelectAllText
                | Act::SelectAllObjects
                | Act::SelectAllPages
                | Act::Extend(_)
                | Act::Escape
                | Act::MoveText
                | Act::UseFieldLook
                | Act::CommentName
                | Act::RedactionCodes
                | Act::MarkPatternsRedact
                | Act::AddPattern
                | Act::Find
                | Act::FindNext
                | Act::FindPrevious
                | Act::Replace
                | Act::ZoomIn
                | Act::ZoomOut
                | Act::FitWidth
                | Act::Actual
                | Act::Organise
                | Act::NextPage
                | Act::PrevPage
                | Act::FirstPage
                | Act::LastPage
                | Act::GoToPage
                | Act::NextDocument
                | Act::PrevDocument
                | Act::PagesView
                | Act::SearchView
                | Act::Bookmarks
                | Act::Comments
                | Act::FormFieldsView
                | Act::Signatures
                | Act::CheckOnline
                | Act::Spelling
                | Act::SpellAsYouType
                | Act::AddDictionary
                | Act::PrevComment
                | Act::NextComment
                | Act::ToggleHidden
                | Act::ToggleFields
                | Act::NextField
                | Act::PrevField
                | Act::Tool(_)
                | Act::CreateSign(_)
                | Act::GatherFormData
                | Act::Layout(_)
                | Act::ToggleCover
                | Act::ToggleSide
                | Act::ToggleInspector
                | Act::ToggleDock
                | Act::TogglePageLabels
                | Act::TogglePlanned
                | Act::ToggleCompact
                | Act::ToggleMinimal
                | Act::ToggleSnap
                | Act::Units(_)
                | Act::ToggleRulers
                | Act::ToggleGrid
                | Act::ToggleSnapGrid
                | Act::ToggleGuides
                | Act::Theme(_)
                | Act::Accent(_)
                | Act::PageColours(_)
                | Act::TogglePicturesToo
                | Act::Palette
                | Act::NextRegion
                | Act::PrevRegion
                | Act::DigitalIds
                | Act::TrustedCertificates
                | Act::Settings
                | Act::UserGuide
                | Act::ReportProblem
                // They open the inspector's sections, greyed while the task runs.
                | Act::Crop
                | Act::Resize
                | Act::PageLabels
                | Act::HeaderFooter
                | Act::Watermark
                | Act::Props
                | Act::Security
        )
    }

    /// #444: while a task changes the document, every command that would change it too,
    /// or start another task, is greyed, saying it waits: in states where each can be used,
    /// every command is walked. Another document's commands wait only to start a task;
    /// text being typed takes Cut and Paste as before.
    #[test]
    fn a_task_holds_its_document_and_no_other() {
        let open = Ctx {
            doc: true,
            docs: 2,
            file: true,
            can_undo: true,
            can_redo: true,
            many_pages: true,
            form: true,
            ocr_ready: true,
            tool: Some(Tool::Read),
            ..Ctx::default()
        };
        let line = Ctx {
            object: true,
            objects: 3,
            object_moves: true,
            obj_kind: Some(ObjKind::Text),
            obj_text: true,
            obj_lines: true,
            obj_only_text: true,
            tool: Some(Tool::Select),
            ..open
        };
        let fields = Ctx {
            field_sel: true,
            fields: 3,
            field_changes: true,
            field_locked: true,
            field_look: true,
            tool: Some(Tool::Select),
            ..open
        };
        let tools = [Tool::Read, Tool::Select, Tool::Text, Tool::Rect, Tool::Note];
        let mut states: Vec<Ctx> = (tools.iter())
            .map(|&t| Ctx {
                tool: Some(t),
                ..open
            })
            .collect();
        states.extend([
            line,
            fields,
            Ctx {
                obj_kind: Some(ObjKind::Image),
                obj_text: false,
                obj_lines: false,
                obj_only_text: false,
                ..line
            },
            Ctx {
                words: true,
                uncertain_word: true,
                found_match: true,
                marked: true,
                signing: true,
                ..open
            },
            Ctx {
                pages: true,
                cut: true,
                ..open
            },
            Ctx {
                pages: true,
                cut: true,
                organise: true,
                ..open
            },
            Ctx {
                field: true,
                ..open
            },
            Ctx {
                link: true,
                link_opens: true,
                link_address: true,
                tool: Some(Tool::Link),
                ..open
            },
            Ctx {
                annot: true,
                annot_moves: true,
                annot_file: true,
                annot_opens: true,
                point_side: true,
                point_corner: true,
                tool: Some(Tool::Select),
                ..open
            },
            Ctx {
                line_edit: true,
                paragraph: true,
                para_open: true,
                hyphen: true,
                aligns: Aligns::PageText,
                ..open
            },
            Ctx {
                page_guides: true,
                any_guides: true,
                ..open
            },
            Ctx {
                sig_check: SigCheck::Ready,
                ..open
            },
        ]);
        let mut walked = std::collections::HashSet::new();
        for s in &states {
            let held = Ctx {
                busy: true,
                held: true,
                ..*s
            };
            let usable = |a: &&Action| (a.enabled)(s) && !leaves_it(a.act);
            for a in ACTIONS.iter().filter(usable) {
                assert!(!(a.enabled)(&held), "{:?} changes a held document", a.act);
                assert_eq!(why_not(&held, a), BUSY, "{:?}", a.act);
                walked.insert(format!("{:?}", a.act));
            }
        }
        // Every command was walked: each leaves the document alone or was usable in a
        // state above.
        for a in ACTIONS.iter().filter(|a| !leaves_it(a.act)) {
            let name = format!("{:?}", a.act);
            assert!(walked.contains(&name), "{name} wasn't walked");
        }
        // Another document's: a task under way elsewhere, its own free.
        let elsewhere = Ctx {
            busy: true,
            words: true,
            found_match: true,
            ..open
        };
        let mark = Act::Mark(Mark::Highlight);
        for a in [Act::Bold, Act::RotR, Act::Delete, Act::Undo, mark] {
            let free = (get(a).enabled)(&elsewhere);
            assert!(free, "{a:?} waits in another document");
        }
        for a in [Act::Ocr, Act::RemoveBlank, Act::ReplaceAll, Act::InsertPdf] {
            assert!(!(get(a).enabled)(&elsewhere), "{a:?} doesn't wait");
        }
        // Text being typed: Cut and Paste are its own.
        let typing = Ctx {
            typing: true,
            busy: true,
            held: true,
            ..open
        };
        for a in [Act::Cut, Act::Paste] {
            assert!((get(a).enabled)(&typing), "{a:?} waits in text being typed");
        }
    }

    /// A greyed command's reason is said as not available now, as its own sentence (a
    /// font's name keeps its capitals); the reason that says so alone isn't said twice.
    #[test]
    fn a_greyed_reason_is_said_as_not_available_now() {
        let pages = unavailable("Select pages first.");
        assert_eq!(pages, "Not available now. Select pages first.");
        let font = unavailable("Times New Roman has no bold.");
        assert_eq!(font, "Not available now. Times New Roman has no bold.");
        assert_eq!(unavailable(NOT_NOW), "Not available just now.");
    }

    #[test]
    fn every_act_is_listed_once() {
        for (i, a) in ACTIONS.iter().enumerate() {
            let dup = ACTIONS[i + 1..].iter().any(|b| b.act == a.act);
            assert!(!dup, "{:?} is listed twice", a.act);
        }
    }

    /// Each shortcut does one thing: two commands share one only when no tool has both
    /// (Ctrl+A selects all text with the read tool, all objects with the arrow).
    #[test]
    fn shortcuts_are_unique() {
        let tools = [Tool::Read, Tool::Select, Tool::Text, Tool::Rect, Tool::Note];
        let both = |a: &Action, b: &Action| {
            tools.iter().any(|&t| {
                [false, true].into_iter().any(|organise| {
                    let c = Ctx {
                        doc: true,
                        tool: Some(t),
                        organise,
                        ..Ctx::default()
                    };
                    (a.enabled)(&c) && (b.enabled)(&c)
                })
            })
        };
        let select_all = [
            Act::SelectAllText,
            Act::SelectAllObjects,
            Act::SelectAllPages,
        ];
        let all = shortcuts();
        for (i, (a, k)) in all.iter().enumerate() {
            for (b, j) in &all[i + 1..] {
                let apart = select_all.contains(&a.act) && select_all.contains(&b.act);
                assert!(
                    k != j || apart,
                    "{:?} and {:?} share a shortcut",
                    a.act,
                    b.act
                );
                if k == j {
                    assert!(!both(a, b), "{:?} and {:?} are on together", a.act, b.act);
                }
            }
        }
    }

    #[test]
    fn shift_shortcuts_are_tried_first() {
        let all = shortcuts();
        let save_as = all.iter().position(|(a, _)| a.act == Act::SaveAs).unwrap();
        let save = all.iter().position(|(a, _)| a.act == Act::Save).unwrap();
        assert!(save_as < save);
    }

    #[test]
    fn context_menus_list_registered_commands() {
        let object = Selection::Objects {
            page: 0,
            held: Vec::new(),
            loose: false,
        };
        let words = Selection::word((0, 0));
        let annot = Selection::Annot {
            page: 0,
            id: (1, 0),
        };
        for sel in [Selection::None, object, words, annot] {
            for group in context_items(&sel) {
                for &a in *group {
                    get(a);
                }
            }
        }
    }

    /// Words' right-click menu and floating bar offer Cut and Edit text (their line, with
    /// them selected); a line of page text's offers both; a picture's offers Cut (#463), and
    /// not Edit text; a shape's, and pictures and lines together, offer Cut and Copy, which
    /// copy objects of any kind (#240; before, a shape couldn't be copied). A line being
    /// edited has Cut and Copy for what is selected in it.
    #[test]
    fn selections_offer_cut_and_edit_text_where_they_apply() {
        let held = |kinds: &[ObjKind]| Selection::Objects {
            page: 0,
            held: (kinds.iter().enumerate())
                .map(|(id, &kind)| crate::selection::Selected {
                    id,
                    kind,
                    bbox: [0.0; 4],
                    text: None,
                })
                .collect(),
            loose: false,
        };
        let has = |sel: &Selection, c: &Ctx, act: Act| {
            let menu = context_items(sel).iter().flat_map(|g| g.iter());
            let in_menu = menu.filter(|&&a| (get(a).enabled)(c)).any(|&a| a == act);
            let bar = toolbar_items(sel, c).into_iter().flatten();
            let in_bar = bar.map(|a| a.act).any(|a| a == act);
            (in_menu, in_bar)
        };
        let base = Ctx {
            doc: true,
            tool: Some(Tool::Read),
            ..Default::default()
        };
        let words = Ctx {
            words: true,
            ..base
        };
        let sel = Selection::word((0, 0));
        assert_eq!(has(&sel, &words, Act::Cut), (true, true), "words: Cut");
        let edit = has(&sel, &words, Act::EditObjectText);
        assert_eq!(edit, (true, true), "words: Edit");
        let line = Ctx {
            object: true,
            obj_kind: Some(ObjKind::Text),
            obj_text: true,
            obj_lines: true,
            obj_only_text: true,
            ..base
        };
        let sel = held(&[ObjKind::Text]);
        assert_eq!(has(&sel, &line, Act::Cut), (true, true), "a line: Cut");
        let edit = has(&sel, &line, Act::EditObjectText);
        assert_eq!(edit, (true, true), "a line: Edit");
        let picture = Ctx {
            object: true,
            obj_kind: Some(ObjKind::Image),
            ..base
        };
        let sel = held(&[ObjKind::Image]);
        let cut = has(&sel, &picture, Act::Cut);
        assert_eq!(cut, (true, true), "a picture: Cut");
        let edit = has(&sel, &picture, Act::EditObjectText);
        assert_eq!(edit, (false, false), "a picture: Edit");
        let both = Ctx {
            object: true,
            obj_text: true,
            obj_lines: true,
            ..base
        };
        let sel = held(&[ObjKind::Text, ObjKind::Image]);
        assert_eq!(has(&sel, &both, Act::Cut), (true, true), "both: Cut");
        assert_eq!(has(&sel, &both, Act::Copy), (true, true), "both: Copy");
        let shape = Ctx {
            object: true,
            obj_kind: Some(ObjKind::Path),
            ..base
        };
        let sel = held(&[ObjKind::Path]);
        assert_eq!(has(&sel, &shape, Act::Cut), (true, true), "a shape: Cut");
        assert_eq!(has(&sel, &shape, Act::Copy), (true, true), "a shape: Copy");
        let editing = Ctx {
            typing: true,
            line_edit: true,
            ..line
        };
        let sel = held(&[ObjKind::Text]);
        let bar: Vec<Act> = (toolbar_items(&sel, &editing).into_iter().flatten())
            .map(|a| a.act)
            .collect();
        let both = bar.contains(&Act::Cut) && bar.contains(&Act::Copy);
        assert!(both, "{bar:?}");
    }

    /// ENH-49: shortcuts with a punctuation key are written with its sign, as menus write
    /// them ("Ctrl+,", "Ctrl+="), not its name, which egui writes off a Mac ("Ctrl+Comma").
    #[test]
    fn punctuation_keys_are_written_as_signs() {
        let ctx = egui::Context::default();
        // On a Mac egui writes the signs (⌘) only in fonts that have them: a frame first.
        crate::theme::install(&ctx);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let text = |act| key_text(&ctx, &get(act).keys[0]);
        ctx.set_os(egui::os::OperatingSystem::Mac);
        assert_eq!(text(Act::Settings), "⌘,");
        assert_eq!(text(Act::ZoomIn), "⌘=");
        ctx.set_os(egui::os::OperatingSystem::Nix);
        assert_eq!(text(Act::Settings), "Ctrl+,");
        assert_eq!(text(Act::ZoomIn), "Ctrl+=");
        assert_eq!(text(Act::Save), "Ctrl+S");
        assert_eq!(text(Act::NextPage), "PageDown");
        // Arrows keep their names, which every font has.
        assert_eq!(text(Act::MovePages(PageMove::Earlier)), "Alt+Shift+Left");
    }

    #[test]
    fn palette_search_matches_every_word() {
        let print = get(Act::Print);
        assert!(matches(print, "print"));
        assert!(matches(print, "FILE pri"));
        assert!(!matches(print, "print watermark"));
    }

    /// BUG-34 (audit A18): a command in a submenu is found by the submenu's name too, so
    /// "theme" finds the theme's commands and "dark theme" only its Dark.
    #[test]
    fn palette_search_matches_the_submenu() {
        let found =
            |query: &str| -> Vec<Act> { palette_matches(query).iter().map(|a| a.act).collect() };
        let themes = [
            ThemePreference::System,
            ThemePreference::Light,
            ThemePreference::Dark,
        ];
        assert_eq!(found("theme"), themes.map(Act::Theme));
        assert_eq!(found("dark theme"), [Act::Theme(ThemePreference::Dark)]);
        let dark = Act::PageColours(PageLook::Fixed(PageColours::Dark));
        assert_eq!(found("page colours dark"), [dark]);
        assert_eq!(found("page colours").len(), 6);
    }

    /// #392: the command search lists the command named as typed first, then those whose
    /// names start with it, then those whose names hold every word, then those found by their
    /// menu's name; each kind in the commands' order. Typed in any case, with nothing
    /// typed, every command is listed in their order.
    #[test]
    fn the_command_search_lists_the_closest_names_first() {
        let found =
            |query: &str| -> Vec<Act> { palette_matches(query).iter().map(|a| a.act).collect() };
        let recognise = [Act::Ocr, Act::Tool(Tool::OcrArea), Act::ToggleHidden];
        assert_eq!(found("Recognise text"), recognise);
        assert_eq!(found("recognised TEXT"), [Act::ToggleHidden]);
        let print = found("print");
        assert_eq!(print[0], Act::Print, "{print:?}");
        let every: Vec<Act> = ACTIONS
            .iter()
            .filter(|a| a.palette)
            .map(|a| a.act)
            .collect();
        assert_eq!(found(""), every);
        // Named alike, in their order: Theme's Dark, then Page colours' Dark.
        let dark = found("dark");
        let colours = Act::PageColours(PageLook::Fixed(PageColours::Dark));
        assert_eq!(
            dark[..2],
            [Act::Theme(ThemePreference::Dark), colours],
            "{dark:?}"
        );
    }

    /// NEW-15's stage 3: new text and text boxes are aligned left, centred or right, but not
    /// justified (new text's lines end at Enter; a PDF text box can't keep it), and a field
    /// not at all, its form aligning it: each greyed alignment says so, and with nothing to
    /// align, where to click.
    #[test]
    fn alignments_say_why_text_can_t_take_them() {
        let all = [
            TextAlign::Left,
            TextAlign::Centre,
            TextAlign::Right,
            TextAlign::Justified,
        ];
        let mut c = Ctx {
            doc: true,
            ..Default::default()
        };
        let justify = get(Act::AlignText(TextAlign::Justified));
        for (kind, why) in [
            (
                Aligns::NewText,
                "New text's lines end at Enter: there's nothing to justify.",
            ),
            (Aligns::TextBox, "A text box can't keep justified text."),
        ] {
            c.aligns = kind;
            for how in &all[..3] {
                assert!((get(Act::AlignText(*how)).enabled)(&c), "{kind:?} {how:?}");
            }
            assert!(!(justify.enabled)(&c), "{kind:?}");
            assert_eq!(why_not(&c, justify), why);
        }
        for (kind, why) in [
            (Aligns::Field, "A field's alignment is set by its form."),
            (Aligns::Nothing, "Click in a paragraph's text first."),
        ] {
            c.aligns = kind;
            for how in all {
                let a = get(Act::AlignText(how));
                assert!(!(a.enabled)(&c), "{kind:?} {how:?}");
                assert_eq!(why_not(&c, a), why, "{how:?}");
            }
        }
        c.aligns = Aligns::PageText;
        for how in all {
            assert!((get(Act::AlignText(how)).enabled)(&c), "{how:?}");
        }
    }

    /// NEW-15: the text's alignments take Word's keys (⌘ on a Mac, as Word for Mac), are
    /// named apart from Align objects' in the menus and the command search, and Centre is on
    /// the floating bar while text is edited, after the styles, as on Word's mini toolbar;
    /// for words selected after the styles too, and for lines selected with the arrow after
    /// their text's commands, but not in their right-click menus.
    #[test]
    fn text_alignments_take_words_keys_and_names_and_centre_is_on_the_bar() {
        let keys = [
            (TextAlign::Left, Key::L),
            (TextAlign::Centre, Key::E),
            (TextAlign::Right, Key::R),
            (TextAlign::Justified, Key::J),
        ];
        for (how, key) in keys {
            assert_eq!(get(Act::AlignText(how)).keys, &[k(C, key)], "{how:?}");
            let same = |s: &KeyboardShortcut| s.logical_key == key && s.modifiers == C;
            let others = (ACTIONS.iter())
                .filter(|a| a.act != Act::AlignText(how))
                .filter(|a| a.keys.iter().any(same));
            assert_eq!(others.count(), 0, "{key:?} taken twice");
        }
        let text = spoken_title(get(Act::AlignText(TextAlign::Left)));
        let objects = spoken_title(get(Act::Align(Align::Left)));
        assert_eq!(text, "Align text: Align left");
        assert_eq!(objects, "Align objects: Align left");
        let bar = |c: &Ctx| -> Vec<Act> {
            let groups = toolbar_items(&Selection::default(), c);
            groups.into_iter().flatten().map(|a| a.act).collect()
        };
        let mut c = Ctx {
            doc: true,
            line_edit: true,
            ..Default::default()
        };
        let centre = Act::AlignText(TextAlign::Centre);
        assert!(!bar(&c).contains(&centre), "nothing to align");
        c.aligns = Aligns::PageText;
        let shown = bar(&c);
        assert!(shown.contains(&centre), "{shown:?}");
        let right = Act::AlignText(TextAlign::Right);
        assert!(!shown.contains(&right), "{shown:?}");
        // Words selected, and a line selected with the arrow.
        c.line_edit = false;
        let words = Selection::Words {
            anchor: (0, 0),
            end: (0, 3),
        };
        let line = crate::selection::Selected {
            id: 0,
            kind: ObjKind::Text,
            bbox: [72.0, 90.0, 300.0, 102.0],
            text: Some("a line".into()),
        };
        let lines = Selection::Objects {
            page: 0,
            held: vec![line],
            loose: false,
        };
        (c.words, c.object, c.obj_text, c.obj_lines) = (true, true, true, true);
        for (sel, after) in [(&words, Act::Strikethrough), (&lines, Act::CopyObjectText)] {
            let groups: Vec<Vec<Act>> = (toolbar_items(sel, &c).into_iter())
                .map(|g| g.into_iter().map(|a| a.act).collect())
                .collect();
            let at = groups.iter().position(|g| g.last() == Some(&after));
            let next = at.and_then(|i| groups.get(i + 1));
            assert_eq!(next, Some(&vec![centre]), "{groups:?}");
            let menu = context_items(sel).iter().flat_map(|g| g.iter());
            assert!(!menu.copied().any(|a| a == centre), "in the menu");
        }
    }

    /// BUG-34: no two commands in the palette look or sound alike: each one's submenu and
    /// label, shown and named for screen readers, are its own.
    #[test]
    fn palette_titles_are_unique() {
        let listed: Vec<_> = ACTIONS.iter().filter(|a| a.palette).collect();
        for (i, a) in listed.iter().enumerate() {
            for b in &listed[i + 1..] {
                let (x, y) = (spoken_title(a), spoken_title(b));
                assert!(x != y, "{:?} and {:?} are both {x}", a.act, b.act);
            }
        }
        assert_eq!(spoken_title(get(Act::Print)), "Print…");
        let dark = get(Act::Theme(ThemePreference::Dark));
        assert_eq!(spoken_title(dark), "Theme: Dark");
    }
}

[User guide](README.md) › Reference

# Command-line reference

`limarepdf-cli` does most of what the desktop app does to a document, for scripts and batches. Editing page content,
adding comments, and Fill and sign are in the app only: from the command line, page objects can be listed
(`objects`), and comments listed, removed and flattened (`annot`). Every command prints its own options with
`limarepdf-cli <command> --help`.

Commands that change a document take the input file first and write the result to `-o out.pdf`; the input is
never changed: an `-o` that names the input, by any path or link to it (a hard link too), is refused with nothing
written, and so are `split`, `render` and `save-images` when one of the files they name in `--out-dir` is the
input, even with `--overwrite`. No other file a command reads is written over either: an output that names its
picture, template, password file, form values, trust list, certificate or digital ID is refused the same way. The
result is written whole or not at all: it goes to a new file that is then put in place in one step, so a name that
is a hard link to another file gets a file of its own, and the other file keeps its bytes. Add `--password` to
open a protected input, or `--document-password-file FILE` to read its password from the first line of a file: a
password given with `--password` can be seen by other users of the computer while the command runs, and stays in
the shell's history. Give one or the other, not both. Every command but `encrypt` writes its output without a
password, so protect it again with `limarepdf-cli encrypt` if it needs one ([Properties and
security](#properties-and-security)), except where it adds to a protected input: `sign`, and any command that
changes a digitally signed one, keep its protection (below). The version `verify --signed-version` saves is the
file as it was signed, so it keeps any password protection it had. A damaged input is repaired to read it, as in
the app, and a note on stderr says so; some of its content may be missing ([details](rendering.md#damaged-files)).
An input other PDF apps may show differently gets a note on stderr too
([details](rendering.md#files-other-apps-may-show-differently)).

Where a command takes a number (a size, a place, an angle, an opacity), it takes one written in digits, with or
without a sign and a decimal point; "NaN", "inf" and "infinity" are refused.

A digitally signed input keeps its signatures: the changes are added after what was signed, and a password-protected
one keeps its protection, opening with the same passwords. When its signatures
don't allow the changes, the command writes nothing unless `--accept-disallowed` is given (the signatures then
report the changes). When the changes can't be added that way (a password set, a damaged file,
redaction), it writes nothing unless `--break-signatures` is given, which writes the whole file and breaks them;
a protected input's whole file is written without its protection, as every command writes one.
`limarepdf-cli sanitise` takes `--break-signatures` too. See
[Saving a signed document](signatures-in-depth.md#saving-a-signed-document-in-detail).

Page lists take numbers and ranges, counted from 1: `1-3,7`, `5-` (5 to the end) or `all`.

A command that fails prints `Error:` and the reason on stderr and exits with status 1 (`verify` has its own
statuses, [below](#digital-signatures)). Options a command doesn't have, and many values and pairs of options it
can't take (a resolution outside `render --dpi`'s range, or `verify --online` with `--signed-version`), are
refused before anything is read or written: the message on stderr starts `error:`, in small letters, and the
status is 2. A malformed file that makes LimarePDF fail internally gives "LimarePDF hit an internal error (...).
The file may be damaged."; run the command again with `RUST_BACKTRACE=1` to see where it happened when
reporting it.

When what a command prints can't be written (a full disk, for example), it stops there with an error and status
1; a command that had already saved its file says so ("the file was saved, but its report couldn't be written").

On Linux and macOS a written file is then confirmed on disk, so a power cut can't undo it. When the system can't
confirm it, the file is in place all the same, and the command stops with status 1 and "*file* was saved, but your
system couldn't confirm it is safely on disk (...). If the computer lost power just now, run the command again."
Windows has no way to confirm this: there a power cut in the moment after a file is put in place can still lose it.
When whatever reads the output stops early, as `limarepdf-cli text file.pdf | head` does, the rest of what the
command prints is left out quietly: it still runs to its end, saving any file it would have saved, and exits with
the status it would have had otherwise.

## Look at a document

| Command | What it does |
| --- | --- |
| `limarepdf-cli info file.pdf` | Page count, the sizes of the first five pages (then `...` when there are more) and document information, with when it was created and modified and its custom properties |
| `limarepdf-cli text in.pdf --pages 1-2` | Print the text of pages |
| `limarepdf-cli search in.pdf "invoice"` | Find text: one line a match, `page 3: …the words around it…`, then the count ("1 match", "12 matches", "No matches"); `--boxes` also prints where each match is on its page (`page 3 [x0 y0 x1 y1]`, points from the top left), a phrase running on to the next page on both. `--match-case`: capital and small letters must be as typed ("Walrus" doesn't find "walrus"); `--whole-words`: whole words only ("walrus" doesn't find "walruses"; [details](reading-and-finding.md#find-words)). Pages that are scans without text are named, as nothing is found on them until their text is recognised with `ocr` ("pages 2-4 are scans without text, so nothing on them is found: …") |
| `limarepdf-cli objects in.pdf --pages 1` | List the editable objects (text lines, images, paths) with their boxes, and how far each turned one is turned ("turned 30°", clockwise; [Rotate objects](content-editing.md#rotate-objects)); a cropped picture is marked "cropped", its box the part that shows ([Crop a picture](content-editing.md#crop-a-picture)); OCR text is marked "(hidden)", with its words marked uncertain named on a line after it (`uncertain: "qnick", "f0x"`; [Checking uncertain words](scanning-and-ocr.md#checking-uncertain-words)), and a line in more than one font, size or colour shows its first part's, marked "mixed" |
| `limarepdf-cli render in.pdf --dpi 150 --out-dir pngs` | Save pages as images, as the app shows them, at 36 to 1152 dpi (150 by default); `--format jpeg --quality 85` for JPEG, quality 1 to 100. A value outside those is refused before anything is read or written (status 2). Images already there aren't replaced, and nothing is written, unless you add `--overwrite`; an image name that is a link to the input is refused even then. Filled form fields are drawn as the app draws them; a warning names any it can't draw, which come out empty, and another says what else the images lack (a picture it can't read, a font that isn't installed), as the app's notice does. A page past 65,280 pixels a side, or 268 million in all, at that resolution refuses the whole run; so does a file LimarePDF can't open ([details](export-and-printing.md#pages-as-images)) |
| `limarepdf-cli annot list in.pdf` | List the annotations (comments, notes, highlights, drawings, file attachments): number, page, type, author, date and comment, and which one a reply answers, with a comment's review status and who set it ("accepted by Sam"), who ticked it, and a file attachment's file ("file budget.xlsx"). `--pages 2-3` for some pages; links and form fields are left out. Statuses and ticks are stored as replies, as Acrobat stores them, and aren't listed as replies. One annotation several pages have is listed once, under the first of them, and `--pages` naming any of them lists it. When the annotations are too many or too long to read (more than 16,777,216 steps), those past that are listed without their author or comment, marked "too large to show" |
| `limarepdf-cli annot list in.pdf --json` | The same as a JSON array, with each annotation's colour, opacity and box on the page (points from the top left), and `"unread": true` for one too large to show. `status`, `status_by` and `status_date` are its newest review status (`"Accepted"`, or `"None"` once taken off; `null` when none was set), `ticked_by` the names that ticked it, and `file` a file attachment's file: its `name` (made safe to save), `size` in bytes (`null` when unknown) and whether the document holds it (`embedded`) |
| `limarepdf-cli form list in.pdf` | List the form fields: name, kind, value, pages, and whether each is required or read-only, with a choice's options. A form made only for Adobe Reader lists its answers instead, read only: name, kind, the answer as the form shows it, and the question it asks, noting an answer the form works out and one Adobe Reader keeps outside the form's data ([Forms made only for Adobe Reader](forms.md#forms-made-only-for-adobe-reader)) |
| `limarepdf-cli form list in.pdf --json` | The fields' values as a JSON object keyed by field name, in the form's order: text as strings, checkboxes as `true`/`false`, a radio group or drop-down's choice as a string (`null` for none), a multi-select list as an array. Push buttons and signatures are left out. A form made only for Adobe Reader gives its answers the same way, a choice by the value the form keeps |

## Forms

| Command | What it does |
| --- | --- |
| `limarepdf-cli form fill in.pdf -o out.pdf --set name=Ann --set agree=on` | Fill in fields. Checkboxes take `on` or `off`; a multi-select list takes its choices separated by `\|`. A field with Acrobat's standard format and checks takes what typing it in the app takes ([Numbers, dates and checked fields](forms.md#numbers-dates-and-checked-fields)): `--set amount=12 dollars` in a number field is refused, saying `"amount" takes a number, such as 1234.56`, and `--set amount=1234,5` in one with a decimal comma is kept as `1234.5` and drawn `1.234,50`. A field that doesn't scroll takes the whole value, as an import does |
| `limarepdf-cli form fill in.pdf -o out.pdf --values values.json` | Fill in fields from a JSON object in the form `limarepdf-cli form list --json` prints, so you can list, edit and fill. A read-only field given the value it holds, as listed, is left as it is, and the report says how many were. A choice can be given by its export value or by the text shown for it. Values from a file are taken as they are, as data is imported, without the fields' checks, so what `form list` printed always fills back in. `--set` can be added: it is applied after the file, and takes the place of the file's value for its field |
| `limarepdf-cli form export in.pdf -o data.fdf` | Export the form's values as form data, which Acrobat and other PDF apps import: every field holding a value, empty ones too, but push buttons, signatures and password fields. The output's ending gives the format, `.fdf` (FDF) or `.xfdf` (XFDF, the same values as XML), or `.json` (the JSON `form list --json` prints, without password fields); `--format fdf`, `--format xfdf` or `--format json` gives it for another name. An FDF or XFDF file names the PDF by its name alone, without its folder. A form made only for Adobe Reader exports its answers as JSON alone |
| `limarepdf-cli form fill in.pdf -o out.pdf --values data.fdf` | Fill in fields from form data, FDF or XFDF, from LimarePDF or another PDF app; `--values` tells it from JSON by what the file holds. Only values are taken: scripts, actions, comments and changes to how fields look or work are left out, and a note says what was. Checkboxes and radio buttons take their states' names or their export values. An encrypted FDF file is refused |
| `limarepdf-cli form fill in.pdf -o out.pdf --values data.xfdf --partial` | Fill in the values that fit, and list the others in a warning |
| `limarepdf-cli form export in.pdf -o data.csv` | Export the form's values as a spreadsheet: the field names in the first row, the values in the second. `.csv` gives CSV and `.txt` tab-delimited text, or `--format csv` and `--format text` for another name. Written as Excel reads it (UTF-8 marked as such); a value a spreadsheet would run as a formula (starting with `=`, `+`, `-` or `@`, not a number such as `-5`) is written with an apostrophe first, which LimarePDF takes off when it reads the file ([Spreadsheets](forms.md#spreadsheets)) |
| `limarepdf-cli form fill in.pdf -o out.pdf --values people.csv --row 3` | Fill in fields from row 3 of a spreadsheet (`.csv` or `.txt`), counted from 1 for the first row under the field names; each column fills in the field it names, and an empty cell empties its field. A sheet of one row of values needs no `--row`; for one of several, `form fill` lists the rows and stops. Values separated by commas, semicolons or tabs, in UTF-8, UTF-16 or Windows' Western encoding, are read. A gathered sheet's File column is passed over |
| `limarepdf-cli form gather a.pdf b.pdf c.xfdf -o answers.csv` | Gather the values of filled-in forms (PDFs, FDF and XFDF files) into one spreadsheet, a row for each, in the order given: its file name in the first column, File, then a column for each field, in the first form's order, with fields only later forms have after them. A file that isn't a form, can't be read or has no fields is left out, with a warning saying why. `--password` opens protected forms, the same password for each; one still not opened (no password, or a wrong one) is left out the same way. `--append` adds the rows under those of the sheet already there, keeping its columns and its delimiter. Nothing is written when no form's values were gathered ([Gather form data](forms.md#gather-form-data)) |
| `limarepdf-cli form reset in.pdf -o out.pdf` | Put every field back to its default value. Refuses a form whose fields are nested more than 32 levels deep, which LimarePDF can't follow to the end |
| `limarepdf-cli form flatten in.pdf -o out.pdf` | Draw the fields into the pages as they look now and remove them, so they can no longer be filled in. `--pages 1-3` flattens only those pages; fields elsewhere stay fillable. Refuses, naming the fields, when a shown value has no drawing and LimarePDF can't draw it (Hebrew, Arabic and other right-to-left or shaped scripts, emoji made of several characters and characters no installed font has), rather than lose it, and refuses a form whose fields are nested more than 32 levels deep, which LimarePDF can't follow to the end |
| `limarepdf-cli form fill in.pdf -o out.pdf --values values.json --flatten` | Fill in, then flatten |

Filling checks every value first: an unknown field name, a read-only field given a value other than its own, text
too long for the field, a line break in a single-line field, an option the field doesn't have, a value for a
signature field, or a `--set` value the field's standard checks refuse stops it before anything is written, and
every one of them is listed. With `--partial` the values that fit are filled in and the others listed in a
warning. LimarePDF draws each filled field itself, in its format, so the values show in every reader; the file
keeps the plain value, as Acrobat does. Field text can be Latin, Greek, Cyrillic, Chinese,
Japanese, Korean or single emoji; Hebrew, Arabic and other right-to-left or shaped scripts, emoji made of several
characters and characters no installed font has are refused rather than written wrongly. When the field's own
font can't show the text, LimarePDF uses the closest standard font (Helvetica, Times or Courier), for characters
those lack its Liberation face, and for Chinese, Japanese, Korean and emoji an installed font that has them, each
embedded in the file; the field keeps naming its own font, which other apps use when they draw it themselves. Password fields are drawn as `*` and their value is
not kept in the file, as the PDF standard asks. Acrobat's standard formats and checks are done without running
them, and so are its calculations: once the values are filled in, the fields the form works out from others, such
as totals, are worked out, as in the app ([Totals and fields worked out](forms.md#totals-and-fields-worked-out)).
A value given to such a field is replaced with what it works out to, and a warning says so
(`warning: the form works out "Total" from other fields, so the value given for it was replaced: it holds "14"`);
a field whose script does more than LimarePDF reads is named in a note, and emptied when it is read-only, so it
shows no value that is out of date. A change that would change a field a signature locks is refused. Other
JavaScript doesn't run.

Flattening keeps each field's look exactly, including checkboxes and borders; hidden fields are removed without
being drawn. Once no fields are left the form itself is removed, so readers no longer offer to fill it in.

Forms made only for Adobe Reader (XFA forms, whose pages say "Please wait..." elsewhere) have no fields LimarePDF can
fill in: `form list` lists their answers, read only, with a note on standard error saying so, and `form export`
writes them as JSON; `form fill` and `form flatten` stop, saying why. Hybrid forms, which carry ordinary fields
alongside the XFA, are filled and exported as usual, and `form list` notes that the form has an XFA part. Filling
one in, or resetting it, writes each value into the XFA part's data too, as in the app ([Forms with a part for
Adobe Reader](forms.md#forms-with-a-part-for-adobe-reader)); when a value can't be written there, the XFA part is
removed and a note says why (`note: the form's XFA part, for Adobe Reader, was removed, as it keeps no value for the field
"form1[0].Page1[0].Note[0]"`). A file saved whole loses the form's Reader usage rights, as when Acrobat saves it.

A form whose fields hold more than LimarePDF reads of a form (their names, values and options taking tens of
megabytes, as no real form's do) is read only that far: `form list` lists the fields read, and `form flatten`,
`form reset`, `sanitise --also form-values` and `redact` stop, changing nothing ("reading the form's fields would
take more than 67108864 steps"), as do `form export` and `form fill` naming a field past those read. `verify` and `sign` stop the
same way, as signatures may be among the fields not read.

## Annotations

| Command | What it does |
| --- | --- |
| `limarepdf-cli annot remove in.pdf -o out.pdf` | Remove every annotation (links and form fields stay) |
| `limarepdf-cli annot remove in.pdf -o out.pdf --type highlight,note --author Sam --pages 1-3` | Remove only those: of these types, by this author (exact match), on these pages (one several pages have goes when `--pages` names any of them). Any of the three can be left out |
| `limarepdf-cli annot flatten in.pdf -o out.pdf` | Draw the annotations into the pages as they look now and remove them, so they are no longer annotations (they become page content). `--pages 1-3` for some pages only. One LimarePDF can't draw is left as it was, with a warning |

The types are `highlight`, `underline`, `strikeout`, `squiggly`, `note`, `textbox`, `square`, `circle`, `line`,
`polygon`, `polyline`, `ink` (freehand drawing), `stamp`, `redact` (a redaction mark) and `attachment` (a file
attachment, also `FileAttachment`); other types can be named as the file does, for example `Caret`. Removing an
annotation also removes the replies to it, and its review statuses and ticks. Locked annotations are removed too.
Removing reads every annotation, to choose by its author and to leave none out, so when they are too many or too
long to read it stops with a message and writes nothing ("the document is too complex: reading the annotations
would take more than 16777216 steps, so nothing was changed").

Flattening draws highlights, notes, text boxes, shapes, lines, drawings, stamps and carets; replies and comment
pop-ups are removed without being drawn, and hidden annotations are removed. Links, form fields, file attachments,
sound and video, and redaction marks are kept. Annotations stored without a drawing get LimarePDF's drawing first (see
[How comments are drawn](comments-and-markup.md#how-comments-are-drawn)), all of a page's, also past the 10,000 the
app shows. One LimarePDF can't draw (its drawing has no size or no place on the page, or it has none and LimarePDF
can't make one) is left as it was, with its pop-up and replies, rather than lost. The output is still written, and a
warning on standard error says how many were left and on which pages:

```
warning: 2 annotation(s) LimarePDF can't draw were left as they were (pages 3, 7)
```

## Pages

| Command | What it does |
| --- | --- |
| `limarepdf-cli extract in.pdf -o out.pdf --pages 1-3,7` | Keep only the listed pages |
| `limarepdf-cli delete in.pdf -o out.pdf --pages 2` | Delete pages |
| `limarepdf-cli remove-blank in.pdf -o out.pdf` | Delete pages that look blank and list them. A page with a picture that can't be read, or text in a font it can't use or a language no installed font has, is kept. `--tolerance` is the percent of a page that may differ from its background: 0.05 by default (specks or a page number), 0 for nothing at all |
| `limarepdf-cli rotate in.pdf -o out.pdf --pages all --degrees 90` | Rotate clockwise by 90, 180 or 270 |
| `limarepdf-cli reorder in.pdf -o out.pdf --order 3,1,2` | Put all pages in a new order |
| `limarepdf-cli insert-blank in.pdf -o out.pdf --after 0` | Insert a blank page after page N (0 = at the start); `--width` and `--height` give its size in points, 612 by 792 (Letter) by default |
| `limarepdf-cli crop in.pdf -o out.pdf --page 1 --rect 50,600,400,780` | Set a page's crop box in points: left, bottom, right, top |
| `limarepdf-cli trim-margins in.pdf -o out.pdf --pages all` | Crop pages to what is drawn on them, with a little room round it, and list them. A blank page, or one with something it can't draw (so where that ends isn't known), is left as it was, and listed |
| `limarepdf-cli resize in.pdf -o out.pdf --paper A4` | Make pages a paper size, their content scaled to fit it, keeping its proportions, and centred ([Resize pages](organising-pages.md#resize-pages)). `--paper` is Letter, Legal, Tabloid, Executive, A3, A4, A5 or B5, in any case, or a width and height with their unit: `8.5x11in`, `210x297mm`, `612x792` (points). `--pages` (default all); `--orientation` auto (as each page is shown, the default), portrait or landscape; `--margins` in points, one number for every side or four, top,right,bottom,left; `--keep-size` keeps the content at its size, centred, and lists the pages whose content passes the paper's edges |
| `limarepdf-cli merge a.pdf b.pdf -o out.pdf` | Join PDFs in the order given. Each file's bookmarks are kept, one file's after another's, and so are the places they name for their links (a name an earlier file used is renamed, `intro-2`). Every file's form fields stay fillable, with their answers: a later file's field named as an earlier file's is renamed (`Name-2`, with the scripts of its own file that name it), and a signed signature field, of the first file as of a later one, is drawn onto its page, as a signature covers only its own file and the result is a new one; both are listed. A form made for Adobe Reader alone (XFA) after the first is refused. `--flatten-forms` draws the form fields of the later files onto their pages with their answers instead (they can no longer be filled in), as the fields of files after a first that is made for Adobe Reader alone must be; there an answer LimarePDF can't draw stops it, naming the field. `--password` opens protected inputs, the same password tried for each |
| `limarepdf-cli split big.pdf --every 50 --out-dir parts` | Split into files of N pages: `parts/big-001.pdf`, … |
| `limarepdf-cli split big.pdf --bookmarks --out-dir parts` | Split where the top-level bookmarks go: `parts/big-002 Introduction.pdf`, … Pages before the first bookmark go in a file of their own. `--bookmarks 2` also splits at the bookmarks one level down |

Pages that `delete` removes, or that `extract` and `split` leave out, leave nothing in the output: bookmarks,
named destinations, links, form fields and tags stop referring to them, and tags with content on them (and the
tags above those) lose their alternative text. A form nested more than 32 deep makes them stop with an error,
and so does a file that still holds something of the pages that go another way (a tagged document's tags
pointing at it, say, or a page that stays with a drawing that can't be read); `split` then writes no file.
`extract` and `split` keep the bookmarks to
the pages they keep; `delete` keeps every bookmark, without a destination when its page went. `split` writes each
file as soon as its part is made (several at once, one per core); if one can't be written, the error says how many
files already were. When a file is already at one of the parts' names, `split` writes nothing and lists those
files; add `--overwrite` to replace them. `render` does the same for its images. `--overwrite` never replaces the
input: a part's name that is a link to the input is refused, with nothing written.

### Page labels

Page labels are the page numbers viewers show, such as i, ii, 1, 2 or A-1. They don't change what is printed on
the pages. Labels stay with their pages when pages are deleted, moved or extracted; inserted and appended pages
carry on the numbering of the page before them.

| Command | What it does |
| --- | --- |
| `limarepdf-cli labels list in.pdf` | List the ranges: their pages and first and last labels |
| `limarepdf-cli labels set in.pdf -o out.pdf --from 5 --style decimal --start 1` | Number from page 5 on, up to the next range after it. Styles: `decimal`, `lower-roman`, `upper-roman`, `lower-letters`, `upper-letters`, `none` (the prefix alone); `--prefix "A-"` puts text before each number. Pages before the first range keep plain numbers |
| `limarepdf-cli labels remove in.pdf -o out.pdf` | Remove all page labels |

### Viewer preferences

How viewers that follow them show a document when it opens: its layout, side panel and opening page.

| Command | What it does |
| --- | --- |
| `limarepdf-cli view-prefs list in.pdf` | Show the layout, side panel and opening page, or "not set" |
| `limarepdf-cli view-prefs set in.pdf -o out.pdf --layout facing-cover --panel bookmarks --page 3` | Set any of them; those not given are kept. Layouts: `continuous`, `facing`, `facing-cover` (first page alone), `single`; panels: `pages`, `bookmarks`; `none` removes one (`--page none` too) |
| `limarepdf-cli view-prefs clear in.pdf -o out.pdf` | Remove all three. An opening action that isn't a page (such as a script) is kept |

### Bookmarks

Bookmarks are numbered from 1 in the order `list` shows them, each followed by the bookmarks inside it.

| Command | What it does |
| --- | --- |
| `limarepdf-cli bookmarks list in.pdf` | List the bookmarks, numbered and indented by level, with the page each goes to (`-` for another file or a web address) |
| `limarepdf-cli bookmarks add in.pdf -o out.pdf --title "Results" --page 12` | Add a bookmark to page 12, last at the top level. `--before N` puts it just before bookmark N and `--after N` just after it (and the bookmarks inside it), at its level; `--under N` puts it last inside bookmark N |
| `limarepdf-cli bookmarks move in.pdf -o out.pdf 5 --under 2` | Move bookmark 5, with the bookmarks inside it, last inside bookmark 2. `--before N` and `--after N` put it beside bookmark N, at its level; with none of the three it goes last at the top level. It still goes to the same place in the document. A bookmark can't go inside itself |
| `limarepdf-cli bookmarks rename in.pdf -o out.pdf 3 --title "Method"` | Rename bookmark 3 |
| `limarepdf-cli bookmarks remove in.pdf -o out.pdf 3` | Remove bookmark 3 and the bookmarks inside it |

## Images and scans

| Command | What it does |
| --- | --- |
| `limarepdf-cli images scan.tif photo.jpg -o out.pdf` | One page per image (PNG, JPEG, TIFF; every page of a TIFF). `--dpi` overrides the resolution stored in the files, and `--fallback-dpi` (150 by default) sizes those stating none, or one outside 10 to 10,000 dpi. Either option outside 10 to 10,000 is refused before anything is read or written (status 2) |
| `limarepdf-cli insert-images in.pdf -o out.pdf --after 2 --images a.png b.jpg` | Insert images as pages after page N; `--dpi` and `--fallback-dpi` as for `images` |
| `limarepdf-cli optimize-scans in.pdf -o out.pdf --mode auto --max-dpi 200 --quality 75` | Shrink and clean up scanned pages; also `--no-deskew`, `--no-despeckle`. `--mode` is `auto` (the default: black and white for text, otherwise greyscale or colour, page by page), or `bw`, `gray` or `color` for every page. `--max-dpi` is 10 to 10,000 and `--quality` 1 to 100; a value outside is refused before anything is read or written (status 2) |
| `limarepdf-cli reduce in.pdf -o out.pdf --quality web` | Make the file smaller, as Word's Compress Pictures does: the parts of pictures that can't show (cut away by their crop, or outside the page or the drawing they are in) deleted, and pictures above the quality's resolution scaled down and saved again (`hd` 330 pixels per inch, `print` 220, the default, `web` 150, `email` 96; `high-fidelity` keeps their quality, only deleting). Says what was made smaller, from how many pictures cropped areas were deleted, what was left and why, and the sizes before and after. `--keep-cropped` keeps the parts that can't show, so a cropped picture can still be shown whole (with `high-fidelity`, the pictures stay as they are). Also `--pages`, `--jpeg-quality`. Refuses a signed document |
| `limarepdf-cli save-images in.pdf --out-dir pictures` | Save every picture the pages show, as `in-page-003-image-2.jpg` and so on: a JPEG shown upright as it is, any other picture, or one turned or flipped, as a PNG as it shows. A picture shown on several pages is saved once. Writes nothing when files of those names are there, unless `--overwrite`, and nothing, even with it, when one of those names is a link to the input |
| `limarepdf-cli ocr in.pdf -o out.pdf --pages all` | Add a searchable text layer to scans and pages without text (by default in languages written in Latin letters, accents included; `--lang` reads another; see [Scans and OCR](scanning-and-ocr.md#recognising-text-ocr)). Pages scanned on their side or upside down are turned upright, and the report says so ("page 3: turned upright (it was upside down), 30 lines, 412 words"). Pages tilted 2° or more are named too ("page 4: tilted 3.3°, 46 lines, 312 words"), with a note on how to straighten them ([Tilted pages](scanning-and-ocr.md#tilted-pages)). Words read unsurely are marked for checking in the app, and counted ("page 5: 30 lines, 412 words, 3 uncertain"; [Checking uncertain words](scanning-and-ocr.md#checking-uncertain-words)). Pages with recognised text are skipped; `--again` reads them again, replacing it |
| `limarepdf-cli ocr in.pdf -o out.pdf --area 2:72,100,300,200` | Recognise the text in an area of page 2, such as a picture of text, even on a page with text of its own: 72 points from the left, 100 from the top, 300 wide and 200 high; repeat `--area` for more. Recognised lines wholly inside the area are replaced. Each area gets its line in the report ("page 2, area 72,100,300,200: 5 lines, 41 words"). Not with `--pages` or `--again` ([Reading an area](scanning-and-ocr.md#reading-an-area)) |
| `limarepdf-cli ocr in.pdf -o out.pdf --lang korean` | Read the pages, or `--area`s, in another language: `chinese`, `japanese`, `korean`, `cyrillic`, `greek` or `arabic` (`latin` is the default). Korean, Cyrillic, Greek and Arabic are read with a language file added first; without it nothing is written, and the message says where to download it. Chinese, Japanese, Korean and Arabic need a font installed that has their characters, for the text layer. `--language-folder DIR` reads the language files in DIR instead of LimarePDF's own |
| `limarepdf-cli ocr-language list` | The languages, each marked built in, added, or not added with where to download its file. `ocr-language add inference.onnx` adds a file downloaded, refused unless it is the one published for one of the languages (by its size and SHA-256); `ocr-language remove korean` removes one. LimarePDF downloads nothing itself. The app uses the same files; `--language-folder DIR` works with another folder ([Adding a language file](scanning-and-ocr.md#adding-a-language-file)) |
| `limarepdf-cli ocr-to-text in.pdf -o out.pdf --pages all` | Make recognised text ordinary text that can be edited: each line is written in the font its print matches closely, regular, bold, italic or bold italic, at the print's size and colour, where it was printed, and its print is taken out of the scan. The font is Helvetica, Times or Courier, or an installed font or one LimarePDF ships, embedded; `--standard-fonts` writes in the three standard fonts only. Pages not read yet are read first (`--lang` and `--language-folder` as for `ocr`). A tilted page is straightened first. The report gives each page's lines and their fonts ("page 1: straightened 2.5°, 28 lines made editable, in Times and Old Standard TT"), a page left tilted with why ("page 1: tilted 2.5°, not straightened: the page has text of its own") and each line left recognised, with why ("page 1: left recognised: \"Total due\": its print isn't on plain paper"), and the words marked uncertain that are written as read ("page 1: 3 uncertain words written as read, not checked") ([Making recognised text editable](scanning-and-ocr.md#making-recognised-text-editable)) |
| `limarepdf-cli ocr-to-text in.pdf -o out.pdf --area 1:72,96,324,144` | Make the recognised text in an area of page 1 editable, such as a picture of text on a page with text of its own, as `ocr-to-text` makes a page's: only the recognised lines wholly inside it are written, and their print taken out of the picture; the page's own text, lines outside it and other pictures are left. An area with no recognised line inside is read first. The area is given as for `ocr --area`, repeated for more; each gets its line in the report ("page 1, area 72,96,324,144: 5 lines made editable"). Not straightened. Not with `--pages` ([A picture or an area](scanning-and-ocr.md#a-picture-or-an-area)) |
| `limarepdf-cli remove-ocr in.pdf -o out.pdf --pages all` | Remove recognised text (an invisible OCR layer) from the pages; they look the same, and their own text stays ([Reading again and removing recognised text](scanning-and-ocr.md#reading-again-and-removing-recognised-text)) |

See [Scans and OCR](scanning-and-ocr.md) for what these do.

## Stamps

| Command | What it does |
| --- | --- |
| `limarepdf-cli stamp in.pdf -o out.pdf --kind approved --date --author "Sam Lee"` | Put an Approved stamp, with a name-and-date line, in the top right corner of page 1; kinds are `approved`, `not-approved`, `draft`, `final`, `confidential`, `for-comment` and `void` |
| `limarepdf-cli stamp in.pdf -o out.pdf --text "Paid in full" --color green` | Put a stamp with your own wording (shown in capitals) in the top right corner of page 1; colours are `green`, `red` (the default) and `blue`; which characters can be written is described below the table; `--date` and `--author` work as with `--kind` |
| `limarepdf-cli stamp in.pdf -o out.pdf --image seal.png --pages all --at 300,700 --scale 50` | Put a picture stamp on every page, centred 300 points from the left and 700 from the top, at half its own size (longer side 160 points) |
| `limarepdf-cli stamp in.pdf -o out.pdf --pages 3 --at 400,650 --signature "Sam Lee" --date` | Sign page 3 with a typed signature in handwriting, centred at that point, with today's date under it; `--style` picks the handwriting (1 Caveat, the default; 2 Cedarville Cursive; 3 Homemade Apple; 4 Zeyada), `--color blue` for blue ink. It fits 150 by 50 points (`--scale` changes that). Latin characters (Caveat has Cyrillic too); a name a style can't show is refused, naming the styles that can. A picture of your signature works with `--image`. This is not a digital signature: see [Fill and sign](fill-and-sign.md) |
| `limarepdf-cli watermark in.pdf -o out.pdf --text CONFIDENTIAL --opacity 0.3` | Add a text watermark across the middle of each page, in 96-point text (`--size`), turned 45° counter-clockwise (`--rotation`) and a quarter opaque (`--opacity 0.25`; 1 is opaque) unless given otherwise; `--pages` for some pages only |
| `limarepdf-cli watermark in.pdf -o out.pdf --image logo.png --scale 40 --background` | Add a picture watermark, fitted inside 40% of the page (50% by default), behind the content; `--rotation`, `--opacity` and `--pages` as for text |
| `limarepdf-cli header-footer in.pdf -o out.pdf --footer-center "Page {page} of {pages}" --header-right "{date}"` | Add headers and footers; tokens `{page}`, `{pages}`, `{date}`, `{bates}`. `--size` is the text's size in points (10 by default) |
| `limarepdf-cli bates in.pdf -o out.pdf --prefix ACME- --digits 6` | Bates-number the pages: `--prefix` and `--suffix` go before and after each number, which is padded with zeros to `--digits` (6 by default) and counted from `--start` (1 by default) |

Watermark, header, footer and Bates text is Helvetica, and stamp wording Helvetica Bold; characters they lack
(Polish, Czech, Vietnamese, Greek, Cyrillic and so on) are written in the matching Liberation face, and Chinese,
Japanese, Korean and single emoji in an installed font that has them, each embedded in the file. Hebrew, Arabic
and other right-to-left or shaped scripts, emoji made of several characters and characters no installed font has
are refused, with nothing written.

## Redaction

| Command | What it does |
| --- | --- |
| `limarepdf-cli redact in.pdf -o out.pdf --text "Sam Lee" --text 555-0142` | Remove every place the text occurs (case is ignored) and fill it black. With a text or a pattern, pages that are scans without text are named, as for `search`: nothing is found on them until their text is recognised with `ocr` |
| `limarepdf-cli redact in.pdf -o out.pdf --area 2:72,100,200,30` | Remove everything in an area of page 2: 72 points from the left, 100 from the top, 200 wide and 30 high; repeat `--area` for more |
| `limarepdf-cli redact in.pdf -o out.pdf --text "Sam Lee" --json` | The same, printing what was removed as JSON |
| `limarepdf-cli redact in.pdf -o out.pdf --pattern phone --pattern email` | Remove every phone number and email address; the kinds are `phone`, `email`, `card` (payment card numbers), `date` and `id` (identity numbers), as [Finding text by its form](redaction.md#finding-text-by-its-form) describes them |
| `limarepdf-cli redact in.pdf -o out.pdf --shape "@@-####" --regex "(?i)case \d{4}"` | Remove text of a shape (`#` a digit, `@` a letter, `?` either) or matching a regular expression; repeat either for more |
| `limarepdf-cli redact in.pdf -o out.pdf --text "Sam Lee" --overlay "(b)(6)"` | Write a redaction code (or other text) over each area once its content is removed |
| `limarepdf-cli redact in.pdf -o marked.pdf --text "Sam Lee" --mark-only` | Only mark the places for redaction (red outlines), so they can be checked in LimarePDF or another app; nothing is removed. The marks keep the look asked for |
| `limarepdf-cli redact marked.pdf -o out.pdf --apply` | Apply the redaction marks in the file (from LimarePDF or another app), each with its look, and any `--text`, `--area` or pattern given too |

How the areas look once applied ([How the areas look](redaction.md#how-the-areas-look)):

| Option | What it sets |
| --- | --- |
| `--fill COLOUR` | The fill: `black` (the default), `white`, `grey`, `red`, `green`, `blue`, `yellow` or `#RRGGBB`; `none` leaves the areas clear |
| `--overlay TEXT` | Text written over each area, up to 200 characters on one line. The options below need it |
| `--font NAME`, `--bold`, `--italic` | Its font: `Helvetica` (the default), `Times`, `Courier` or an installed family, in capitals or not; a family without the face asked for uses its nearest |
| `--size N` | Its size in points, 1 to 144, or `fit` (the default) to make it as large as fits each area |
| `--text-colour COLOUR` | Its colour, as for `--fill`; white to start |
| `--align left\|centre\|right` | Where it sits across each area (centre to start; `center` is taken too) |
| `--repeat` | Write it again and again until each area is full |

The command prints what it removed from each page, then the result of its check: it writes the file only when
nothing readable is left under the areas and nothing removed is still kept another way in the file (the tag tree,
private application data, any other part of it). It warns when removed text is still found elsewhere in the
document, and on each page where a picture redaction changed is still drawn as it was outside the areas (with
`--json`, those pages are `pictures_elsewhere`). See [Redaction](redaction.md) for exactly what is removed.

### Removing hidden information

| Command | What it does |
| --- | --- |
| `limarepdf-cli sanitise in.pdf --list` | List what the document has of each kind of hidden information |
| `limarepdf-cli sanitise in.pdf -o out.pdf` | Remove metadata, scripts, attachments, hidden layers and private data |
| `limarepdf-cli sanitise in.pdf -o out.pdf --keep metadata --also comments,bookmarks` | Keep some of those, or remove more: `comments`, `form-values`, `bookmarks`, `outside-crop` |

See [Removing hidden information](redaction.md#removing-hidden-information).

## Digital signatures

| Command | What it does |
| --- | --- |
| `limarepdf-cli verify in.pdf` | Check every digital signature: whether the signed part is unchanged, who signed by their certificate, when, whether a trusted signer's certificates were withdrawn (from the answers the file holds), and warnings; what changed after each signature and whether the signer allowed it; also lists signature fields not signed yet |
| `limarepdf-cli verify in.pdf --online` | Also ask the servers the certificates name whether any was withdrawn, over plain HTTP, never through a proxy (they are sent which certificates, nothing of the document); nothing is written into the file. See [Revocation](signatures-in-depth.md#revocation). Not with `--signed-version` |
| `limarepdf-cli verify in.pdf --json` | The same as JSON, for scripts |
| `limarepdf-cli verify in.pdf --signed-version 1 -o signed.pdf` | Save the version signature 1 (numbered as `limarepdf-cli verify` lists them) signed: the file as it was when signed, without later changes. Refused for a broken signature, and with `--require-trusted` (status 2, nothing written) |
| `limarepdf-cli verify in.pdf --require-trusted` | Also exit with status 1 unless the file has signatures and every signer, and every timestamp authority a signature carries, is trusted |
| `limarepdf-cli verify in.pdf --trust-file team.txt` | Judge trust by this trust list instead of your own |
| `limarepdf-cli trust list` | The certificates you trust, with their fingerprints (`--json` for scripts) |
| `limarepdf-cli trust add contract.pdf --signature 1` | Trust the signer of signature 1. Compare the SHA-256 fingerprint with them first |
| `limarepdf-cli trust add contract.pdf --signature 1 --authority --pick 2` | Trust a certificate authority from the certificates signature 1 and its embedded timestamp carry; `--pick` chooses when there are several (they are listed) |
| `limarepdf-cli trust add contract.pdf --signature 1 --timestamp` | Trust the authority that timestamped signature 1, so the timestamp's time is used (`limarepdf-cli verify` suggests it). Compare the fingerprint with the timestamp service first |
| `limarepdf-cli trust add jane.cer` | Trust a signer from a certificate file: `.cer`, `.crt`, `.pem` (DER or PEM) or `.p7c` (as Acrobat exports); `--pick N` for a file with several |
| `limarepdf-cli trust add company-ca.cer --authority` | Trust a certificate authority: every signer it issued a certificate to, directly or through authorities it allowed to |
| `limarepdf-cli trust remove 2` | Stop trusting entry 2 of `limarepdf-cli trust list`, or the certificate with this SHA-256 fingerprint |

Exit status 0 means every signature checked as valid (or there are none) and nothing changed after any of them
that its signer didn't allow; 1 means at least one is broken, can't be checked or has changes that aren't allowed,
or the file can't be opened. A signer nobody vouches for doesn't change the exit status unless `--require-trusted`
is given. See [What each result means](signatures-in-depth.md#what-each-result-means).

In `--json`, a signature's `time` is the time its certificates were checked at, and `time_source` says where it
came from: `timestamp` (a timestamp authority you trust), `unconfirmed_timestamp` (a document timestamp whose
authority you don't trust), `signer_clock` or `signature_dictionary` (the signer's own computer, in the signed
data or in the signature's `/M` entry). An embedded timestamp is under `timestamp`, with its own `trust`; its time
is used only when its authority is trusted. See [Signing times](signatures-in-depth.md#signing-times).

A trusted signature, and a trusted embedded timestamp, has `revocation`: the `time` checked, `proven` when a trusted
timestamp gives it, and `certificates`, one for each certificate of the chain but the trusted authority's (none
when the signer's own certificate is trusted). Each has the `certificate`, its `status` (`good`,
`withdrawn_after`, `withdrawn` or `not_checked`), and for an answer its `source` (`ocsp` or `crl`), who it is `by`,
when it was `made` and whether it came `online`; a withdrawal has `withdrawn_on` and the `reason` when the answer
gives one, and `not_checked` says `why`. See [Revocation](signatures-in-depth.md#revocation).

A signature's `digest` is the digest of the document, and `signature_digest` the one its signature value is made
with. They differ only where the document is digested apart from the signature: `adbe.pkcs7.sha1` signatures, and
document timestamps whose authority signed with another digest than the one it stamped. The text names both on
the Algorithm line then (`SHA-1 for the document, SHA-256 for the signature`). An embedded timestamp has its own
`digest` (of the signature it stamps) and `signature_digest`, shown on a `digest:` line under the Timestamp line.

The trust list is `trust.txt` in LimarePDF's settings folder (`~/.config/limarepdf/` on Linux), shared with the app; every
`limarepdf-cli trust` command takes `--trust-file FILE` to work on another one. Trust settings affect LimarePDF only. See
[Trusting signers in depth](signatures-in-depth.md#trusting-signers-in-detail).

### Digital IDs

| Command | What it does |
| --- | --- |
| `limarepdf-cli id create --name "Jane Doe"` | Make a self-signed digital ID (RSA 3072-bit, valid five years) and make it the default. Asks for a password twice (at least 8 characters). `--organisation` and `--email` add to the name signatures show |
| `limarepdf-cli id import work.p12` | Import a digital ID from a `.p12` or `.pfx` file (from Acrobat, Windows, macOS or a certificate authority), asking for its password, which it keeps. `--name` chooses its name in LimarePDF |
| `limarepdf-cli id list` | Your digital IDs: number, name, certificate, key, validity and fingerprint; the default is marked (`--json` for scripts) |
| `limarepdf-cli id export jane-doe -o jane.cer` | Save the ID's certificate (no key), for others to trust your signatures |
| `limarepdf-cli id export jane-doe -o jane.p12` | Save the ID with its key, for another app or as a backup, protected by the ID's password; `--new-password` to choose another |
| `limarepdf-cli id remove 2` | Remove ID 2 of `limarepdf-cli id list` (or by name), after you type `yes`; `--yes` doesn't ask. It can't be undone |

Commands that need a password ask for it without showing it; for scripts, `--password-file FILE` (and
`--new-password-file FILE` for `export`) reads it from the first line of a file instead. Passwords are never taken
on the command line itself. IDs are kept in the `ids` folder of LimarePDF's settings folder; every `limarepdf-cli id` command takes
`--id-folder FOLDER` to work on another one. An ID is chosen by its number in `limarepdf-cli id list`, its name (the file
name, such as `jane-doe`), the name in its certificate, or its SHA-256 fingerprint. See
[Digital IDs in depth](signatures-in-depth.md#digital-ids-in-detail).

### Signing

| Command | What it does |
| --- | --- |
| `limarepdf-cli sign in.pdf -o signed.pdf --page 2 --rect 350,600,200,60` | Sign with your default digital ID in a new box on page 2: X,Y,W,H in points from the page's top left as shown |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Approver` | Sign the empty signature field `Approver` (as `limarepdf-cli verify` lists it) |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Approver --reason "Approved" --location Ottawa` | Add your reason and location, shown with the signature |
| `limarepdf-cli sign in.pdf -o signed.pdf --page 1 --rect 50,700,200,60 --certify forms` | Certify the document as its author: `no-changes`, `forms` (others may fill in and sign) or `comments` (and comment). Only before anyone signs |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Director --lock-document` | Lock the document after signing, as Acrobat's "Lock document after signing": every field locked and no changes allowed after, so nobody can sign it again. Only the last signature: refused while another signature field is empty, and with `--certify` |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Approver --id work` | Sign with another ID than the default |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Approver --timestamp http://timestamp.digicert.com` | Have a timestamp server stamp the signature, vouching for when you signed: its `http://` address (plain HTTP only, asked straight, never through a proxy; it is sent the signature's digest, nothing of the document). When no timestamp comes within 30 seconds, nothing is written and the command fails, saying why ([Timestamps](signatures.md#timestamps)) |
| `limarepdf-cli sign locked.pdf -o signed.pdf --field Approver --document-password-file pw.txt` | Sign a password-protected document, its password read from the first line of `pw.txt` (or given with `--password`); the signed file keeps the protection |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Approver --image signature.png` | Show a picture of your handwritten signature beside the text, instead of your name in handwriting (`--style 1` to `4` picks the handwriting). The paper around the ink is made transparent |
| `limarepdf-cli sign in.pdf -o signed.pdf --field Approver --image sheet.jpg --crop 900,2400,1700,2700` | Use only part of the picture: its left, top, right and bottom edges in the picture's pixels, counted from its top left as it is shown (an image viewer shows them), such as the signature on a photo of a whole sheet |

`limarepdf-cli sign` asks for the ID's password (or reads it with `--password-file FILE`) and takes `--id-folder` like
`limarepdf-cli id`. The signature is added after the file's existing bytes, so earlier signatures stay valid, and the signed
copy is checked before it is written; the ID used becomes the default. It refuses expired IDs, and what the
document's certification or an earlier signer's lock doesn't allow, saying why. A password-protected input is read
with its open password or its permissions password, and the signed copy keeps its protection: the same passwords
open it, with the same permissions. When those permissions don't allow signing as asked (a new box, or
`--certify`, needs changes allowed; an empty field, filling in forms), only the permissions password signs it, and
without it `sign` says so before asking for the ID's password. See
[Signing in depth](signatures-in-depth.md#signing-in-detail).

| Command | What it does |
| --- | --- |
| `limarepdf-cli add-validation in.pdf -o ltv.pdf` | Add long-term validation, so the signatures check offline: the certificates of each trusted signer's and timestamp authority's chain, and the answers saying whether each was withdrawn, from the file and from the servers the certificates name (over plain HTTP, never through a proxy; they are sent which certificates, nothing of the document). Then it says which signatures will check offline, and why not |
| `limarepdf-cli add-validation in.pdf -o ltv.pdf --timestamp http://timestamp.digicert.com` | Add a document timestamp too, which keeps them checkable after the certificates expire (the server is sent a digest, nothing of the document). If no timestamp can be had, nothing is written |
| `limarepdf-cli add-validation locked.pdf -o ltv.pdf --password OPEN --trust-file team.txt` | A password-protected input (the copy keeps its protection), with another trust list than your own |

What is added goes after the file's existing bytes, so every signature stays valid, and the copy is checked before
it is written. It exits with status 1, writing nothing, when no timestamp could be had or there's nothing to add,
and says why for each signature. See [Long-term validation in
depth](signatures-in-depth.md#long-term-validation-in-detail).

## Properties and security

| Command | What it does |
| --- | --- |
| `limarepdf-cli set-info in.pdf -o out.pdf --title "Report" --author "Me"` | Set the document's title, author, subject, keywords, creator and producer (an empty value removes one) |
| `limarepdf-cli metadata list in.pdf` | List the properties, the dates, the custom properties and every other field of the XMP metadata, by group; `--json` for a JSON object |
| `limarepdf-cli metadata set in.pdf -o out.pdf --custom "Project=Alpha" --remove-custom Old` | Add, change or remove custom properties |
| `limarepdf-cli metadata set in.pdf -o out.pdf --field "xmpRights:WebStatement=https://example.com/rights" --remove-field photoshop:AuthorsPosition` | Add, change or remove other XMP fields, named with their prefix; a list's items go between semicolons |
| `limarepdf-cli metadata save-template in.pdf -o firm.xmp` | Save what documents share as a template: the author, subject, keywords, custom properties, copyright and other fields, never the title, dates or IDs |
| `limarepdf-cli metadata apply-template in.pdf -o out.pdf --template firm.xmp` | Put a template's fields on the document, replacing those of the same names |
| `limarepdf-cli encrypt in.pdf -o out.pdf --owner-password OWN --user-password USR --cipher aes256 --no-copy` | Protect with passwords; `--no-…` options withdraw permissions. `--cipher` is `rc4-40`, `rc4-128`, `aes128` or `aes256` (the default) |
| `limarepdf-cli decrypt in.pdf -o out.pdf --password USR` | Remove password protection |

The properties are kept twice, in the document information and in the XMP metadata; `set-info` and `metadata`
write both, so they agree, and show the newer where another program changed only one. A custom property's name
can't be one the document's own properties use (Title and the others). Every PDF the CLI writes says it was
modified at the time of writing, in both, but for a signature added (`sign`) and the version a signature covers,
which `verify --signed-version` saves as it was; `images` also says when it was created. When the XMP metadata can't be read, a note says so, and changes go
to the document information alone. See [Document properties](gui.md#document-properties) and
[Password protection](security.md).

## Printing

| Command | What it does |
| --- | --- |
| `limarepdf-cli printers` | List the printers; the default is marked |
| `limarepdf-cli printers --paper` | Also list each printer's paper sizes, its default marked, and say when the printer doesn't report how near the edges it can print |
| `limarepdf-cli print in.pdf --printer Office --pages 1-3 --copies 2 --sides long-edge` | Print on the printer's default paper, each page at its own size, centred, shrunk when larger than the printable area and turned when wider than it is tall; `--sides` is `one` (the default), or `long-edge` or `short-edge` for both sides, flipped on that edge; `--as-image` sends the pages drawn by LimarePDF. Refuses, naming the fields and sending nothing, when filled fields meant for printing would come out empty (no drawing, and text LimarePDF can't draw); to print such a file without them, open it in the app and choose Print anyway |
| `limarepdf-cli print in.pdf --paper A4 --orientation landscape --scale fit` | Print on A4 (one of the printer's sizes from `printers --paper`, by name), every page turned (`auto`, the default, turns only pages wider than they are tall; `portrait` turns none), each page filling the printable area (`shrink`, the default, shrinks only pages larger than it; `actual`; or a percentage from 1 to 400, such as `150%`). Warns, naming them, when pages reach past the printable area at the scale chosen ([details](export-and-printing.md#paper-orientation-and-scale-on-the-command-line)) |
| `limarepdf-cli print in.pdf --pages-per-sheet 4 --page-order down --borders` | Print four pages on each sheet, each fitted to its place, top to bottom then left to right (`across`, the default, goes left to right then top to bottom; `across-from-right` and `down-from-right` start at the right), with a thin line around each page; 1, 2, 4, 6, 9 or 16 a sheet. `--scale` can't be given with more than one page a sheet, nor `--page-order` or `--borders` with one ([details](export-and-printing.md#paper-orientation-and-scale-on-the-command-line)) |
| `limarepdf-cli print in.pdf --booklet --binding right --booklet-sides fronts` | Print as a booklet: two pages a side, in the order that reads straight through once the sheets are folded in half and stacked, on both sides flipped on the short edge. `--binding` is `left` (the default) or `right`, for a document read right to left; `--booklet-sides` is `both` (the default), or for a printer that prints only one side `fronts`, then `backs` once the printed stack is put back in. `--pages-per-sheet` above 1, `--page-order`, `--borders`, `--scale`, `--orientation` and `--sides` can't be given with `--booklet` ([details](export-and-printing.md#paper-orientation-and-scale-on-the-command-line)) |

See [Export and printing](export-and-printing.md).

---

[← The desktop app](gui.md) · [User guide](README.md) · [Rendering →](rendering.md)

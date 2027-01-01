# Changelog

The latest release and the changes since it. Older releases: [CHANGELOG-history.md](CHANGELOG-history.md).

## [Unreleased]

### Fixed

- A cloud drawn by another app with larger bumps (Acrobat's *Cloudy 2*) can be clicked on the outer part of its
  bumps. Before, a click there went through to what was behind it.
- A blank page inserted as A4 is exactly A4, 210 × 297 mm, as Resize pages makes it. Before, it was a fraction of a
  millimetre off (595 × 842 points).

## [0.17.0] - 2026-12-31

### Highlights

- Digital signatures: sign password-protected documents, with a trusted timestamp; see whether a certificate was
  withdrawn, online when you ask; and add long-term validation, so signatures still check years later (#249, #251,
  #252).
- Redaction: choose how redacted areas look, with codes such as (b)(6), and find phone numbers, email addresses,
  card numbers, dates and identity numbers to redact in one go (#253, #254).
- Comments: a review status and your own tick on each, attached files, polygons, clouds, polylines and callouts,
  turned shapes, and several comments selected at once (#243–#247).
- Objects on the page: put them in front or behind, copy and paste them between documents, turn and flip them,
  crop pictures, and line them up against rulers, a grid and guides (#237–#240, #242).
- Paragraphs take indents, line spacing and space before and after, as in Word (#241).
- Pages resize to another paper size, and Crop trims white margins (#248).
- Custom properties and the rest of a document's XMP metadata, with templates (#255).
- Fixes that make Remove hidden information, redaction and password protection do all they say (see Fixed).
- winget has LimarePDF.

### Added

- Sign password-protected documents with a digital ID, in the app and with `limarepdf-cli sign` (its `--password`
  or `--document-password-file`): the signed file keeps the protection, opening with the same passwords and keeping
  the same permissions, and each save after it adds your changes after what was signed, still protected, as does
  any command changing it on the command line. When the document's permissions don't allow signing it as chosen (a
  new signature box or certifying needs changes allowed; an empty signature field, filling in forms), its
  permissions password is asked for before the signing window opens, and `sign` says so before asking for the ID's
  password. Before, protected documents couldn't be signed at all
  ([Sign a protected document](docs/security.md#sign-a-protected-document)) (#251).
- Timestamps when signing: set a timestamp server in **Settings > Signing** (none is set at first), and the
  signing window offers **Add a timestamp from** it, kept as you leave it; `limarepdf-cli sign --timestamp URL` does
  the same. The server, a timestamp authority, vouches for when you signed, whatever your computer's clock says. It
  is sent only the signature's digest and a random number, over plain HTTP (what it answers is signed), and its
  answer is checked as checking a signature would before it goes in. When no timestamp comes, nothing is signed:
  the app says why and offers to sign without one, and the command line fails, saying why; **Cancel** or Esc while
  it waits stops it, signing nothing. Before, a signature's
  time was always your computer's ([Timestamps](docs/signatures.md#timestamps)) (#249).
- Withdrawn certificates (revocation): for each signer and timestamp authority you trust, Details has a line for
  each certificate of the chain saying whether its authority withdrew it, from the OCSP answers and certificate
  revocation lists the signature and the document hold, each counting only when the authority signed it.
  Withdrawn before the time a trusted timestamp gives, or with no trusted timestamp at all, the signer isn't
  trusted and the signature shows red; withdrawn after it, the signature still counts; with no usable answer, the
  line says why and trust stays as it was. **Check online** in Details, or **Check signatures online** (Forms and
  sign > Digital signature, and the command search), asks the servers the certificates name, over plain HTTP,
  sending only which certificates, nothing of the document, for 2 minutes at most in all, saying which weren't
  reached; the status bar says how many certificates were checked, or why none was. The answers are kept while
  the document is open, and written into it only when you add long-term validation. `limarepdf-cli verify`
  prints the same lines, `--json` gives them, and `--online` asks the servers. Before, revocation wasn't checked
  at all ([Withdrawn certificates](docs/signatures.md#withdrawn-certificates)) (#252).
- Long-term validation: **Add long-term validation…** (Forms and sign > Digital signature, Details and the command
  search) and `limarepdf-cli add-validation` put into a signed document the certificates of each trusted signer's
  and timestamp authority's chain and the answers saying none was withdrawn, from the document and the servers
  the certificates name, so that its signatures check offline, years later too, and with a document timestamp from
  the timestamp server set in Settings (`--timestamp`), after the certificates expire; adding again adds a new
  one. The window names the servers before asking, then says which signatures will check offline and why not;
  what can be had goes in, after the signatures, so they stay valid, and a protected document keeps its
  protection. It stops asking after 2 minutes in all, and **Cancel** or Esc stops it sooner, adding nothing. The
  result is checked before it is saved, and it opens in place of the document. Before, nothing
  could be added for long-term checking
  ([Long-term validation](docs/signatures.md#long-term-validation)) (#252).
- `limarepdf-cli`: `--document-password-file FILE`, with any command, reads a protected input's password from the
  first line of a file. `--password` puts it on the command line, where other users of the computer can see it
  while the command runs and where the shell's history keeps it. No output is written over that file, as over any
  input.
- Put objects in front of others or behind them: **Edit > Order ▾**, beside Align objects, has **Bring to front**,
  **Bring forward**, **Send backward** and **Send to back**, as in Word and PowerPoint, also in ☰ > Edit > Order,
  the right-click menu of selected objects, the command search and PowerPoint's keys (Ctrl+Shift+], Ctrl+], Ctrl+[
  and Ctrl+Shift+[; ⌘ on a Mac); the floating toolbar has Bring to front and Send to back. Send to back stays in
  front of a background or a scanned page. Each is one undo step, the objects staying selected
  ([Put objects in front or behind](docs/content-editing.md#put-objects-in-front-or-behind)) (#237).
- Copy and paste pictures, shapes and lines of text between pages and documents: **Ctrl+C** or **Ctrl+X**, then
  **Ctrl+V** (⌘ on a Mac), or Cut, Copy and Paste in the band, the right-click menu, where they now come first,
  and the floating toolbar. The copies go where the objects were on their page, or on the page you are reading
  when theirs is out of sight, looking as they did, with their fonts, pictures, gradients and layers, selected,
  brought into view, in one undo step; on a page where they were pasted, each paste goes 10 points on, and the
  first after Cut back where they were. **Duplicate** (Ctrl+D) puts a copy beside them. Other apps
  get lines' text, and a picture of anything else as it shows. Before, only a picture could be copied, as pixels,
  and a shape not at all ([Copy and paste objects](docs/content-editing.md#copy-and-paste-objects)) (#240).
- Rotate pictures, shapes and lines of text, as in PowerPoint: drag the round handle above a selected object to
  turn it about its middle (Shift for steps of 15°), or choose **Edit > Rotate ▾**, beside Order, for **Rotate
  clockwise 90°** and **Rotate counter-clockwise 90°**, also in ☰ > Edit > Rotate, the right-click menu and the
  command search. **Alt+→** and **Alt+←** (Option on a Mac) turn by 15°, and the inspector's **Rotation** sets
  the angle, its X, Y, Width and Height being the object's own. Several selected objects turn each about its own
  middle. A turned object keeps its handles and outline on its own sides and is resized along them. Each turn is
  one undo step ([Rotate objects](docs/content-editing.md#rotate-objects)) (#238).
- `limarepdf-cli objects` says how far a turned object is turned ("turned 30°") (#238).
- Flip pictures and shapes: **Flip horizontally** and **Flip vertically**, after the quarter turns in **Edit >
  Rotate ▾**, ☰ > Edit > Rotate, the right-click menu's Rotate and the command search, mirror each selected object
  about its own middle where it is, as in PowerPoint and Google Slides; a turned picture's turn is mirrored too.
  Each flip is one undo step. Lines of text aren't flipped, and with one selected the flips are greyed and say why
  ([Rotate objects](docs/content-editing.md#rotate-objects)) (#239).
- Crop a picture, as in Word: **Crop image**, on a selected picture's floating toolbar, its right-click menu,
  beside Replace image… in the inspector, in ☰ > Edit and the command search, shows the whole picture with what
  the crop leaves out dimmed; drag the white handles to choose what shows, or the picture to move it under the
  crop. A turned picture is cropped along its own sides. Esc, Enter or a click away finishes. Each drag is one
  undo step, and the parts cropped away stay in the file, so the picture can be shown whole again. A cropped
  picture moves, resizes, turns and flips with its crop, and Replace image… puts the new picture in the part that
  showed ([Crop a picture](docs/content-editing.md#crop-a-picture)) (#239).
- **Reduce file size** has **Delete cropped areas of pictures**, ticked at first as in Word: the parts of pictures
  that can't show, cut away by their crop or outside the page or the drawing they are in, are deleted, the
  pictures showing as before. With High fidelity it is all Reduce does, so Reduce is no longer greyed there. On
  the command line, `limarepdf-cli reduce` deletes them too, says from how many pictures, and keeps them with
  `--keep-cropped` ([Reduce file size](docs/gui.md#reduce-file-size)) (#239).
- `limarepdf-cli objects` marks a cropped picture "cropped", its box the part that shows (#239).
- Rulers, a grid and guides, as in Word, PowerPoint and Acrobat: **View > Rulers** shows rulers along the top and
  left of the pages, measuring from the page under the pointer; **View > Grid** draws graph paper over the pages,
  never saved or printed, its spacing and divisions in Settings, and with **Snap to grid** (in Grid ▾ and Align
  objects ▾) what you move or resize snaps to it. Drag from a ruler onto a page for a guide, level from the top,
  upright from the left; drag it to move it, off its page to remove it, or right-click it for Remove guide, Clear
  guides on this page and Clear all guides. Each is one undo step. What you move or resize snaps to the guides
  while they show (**Rulers ▾ > Guides**), and they are kept in the document with each page, which other apps
  don't show ([Rulers, grid and guides](docs/content-editing.md#rulers-grid-and-guides)) (#242).
- Lengths in inches, millimetres or points: right-click a ruler, use **View > Rulers ▾** or Settings' new **Rulers
  and grid** group. They start as your region's, inches in the United States, millimetres in most other places,
  and the inspector's X, Y, Width and Height, a blank page's size, crop margins, the header and footer margin and
  the Paper of an odd size show in them. A box takes a length typed in other units too (`1 in`, `25 mm`, `2.5 cm`,
  `72 pt`). Font sizes and line widths stay in points ([Number boxes](docs/gui.md#number-boxes)) (#242).
- Give a comment a review status, as Acrobat's Set Status: None, Accepted, Cancelled, Completed or Rejected, in the
  inspector's **Status** list, the selected card's **Status ▾**, **Set status** on the right-click menus or ☰ >
  Review > Set status. It is saved under your comment name, the inspector listing who set each status and when.
  **Tick** a comment for your own use (the inspector, each card, the right-click menus): each person sees only
  their own ticks, as in Acrobat. The Comments view's **Filter ▾** shows comments by status, ticked or not. Each is
  one undo step, saved as Acrobat saves them, and Acrobat shows them
  ([Set a comment's status, or tick it](docs/comments-and-markup.md#set-a-comments-status-or-tick-it)) (#244).
- `limarepdf-cli annot list` shows a comment's status, who set it and who ticked it; `--json` has `status`,
  `status_by`, `status_date` and `ticked_by` (#244).
- Attach files to pages: **Review > Attach file**, then click where it goes and choose the file (up to 256 MB).
  The inspector shows the file's name and size and sets its icon (Push pin, Paperclip, Graph, Tag) and
  description. **Open file** (also a double-click on its icon) opens an attached PDF in a tab of its own and any
  other file with your system's app for it, after a warning every time; programs, scripts and files with no type
  are never opened, only saved with **Save file…**, and a double-click on one says why. Files attached in other
  apps open and save the same way
  ([Attach a file](docs/comments-and-markup.md#attach-a-file)) (#245).
- `limarepdf-cli annot list` names a file attachment's file (`--json`: `file`, with its `name`, `size` and
  `embedded`), and `annot remove --type attachment` removes file attachments (#245).
- Draw polygons, clouds and polylines, as in Acrobat: **Review > Draw ▾** has **Polygon**, **Cloud** and
  **Polyline**. Click for each corner, then double-click, press Enter or click the first corner (with too few
  corners, LimarePDF says so); Backspace takes back a corner, Esc drops the shape, and Shift keeps a side at
  45°. For a cloud round something that changed, drag a box, or click its corners. A polyline is open and can end
  in an arrowhead. Select one to drag its corners by their round handles, stretch it by its box's handles or turn
  it by the handle above it; right-click a side for **Add point**, or a corner for **Delete point**. A polygon is
  picked by a click inside it, a polyline near its line. The inspector's **Cloudy border** gives a rectangle,
  ellipse or polygon a cloud's bumps. Each change is one undo step, and other readers show them
  ([Draw shapes, lines and freehand](docs/comments-and-markup.md#draw-shapes-lines-and-freehand)) (#243).
- Add callouts, as in Acrobat: a text box with a line to what it is about. **Review > Text box ▾ > Add a callout**
  (also in ☰ > Review and the command search): click where the line points, then drag the box or click for the
  usual size, and type. The line bends once to the box's nearest side and has an open arrowhead, which the
  inspector's **Arrowhead** takes off or puts back. Drag the box, or its handles, to move or resize it alone, the
  line following; drag the point or the knee by its round handle; drag the line, or use the arrow keys, to move the
  whole callout. Other readers show them, and another app's callouts are changed the same way
  ([Add a note or a text box](docs/comments-and-markup.md#add-a-note-or-a-text-box)) (#243).
- Turn rectangles, ellipses, text boxes and callouts: the round handle above a selected one turns it about its
  middle (Shift for steps of 15°), and **Edit > Rotate ▾** and **Alt+→**, **Alt+←** turn it too, each turn one
  undo step. A text box or callout turns by quarter turns, its handle snapping to them. A turned rectangle or
  ellipse is resized along its own sides; off a quarter turn it is saved as a polygon, which other readers show
  turned, and LimarePDF still treats it as the rectangle or ellipse it is
  ([Change, move or delete a comment](docs/comments-and-markup.md#change-move-or-delete-a-comment)) (#247).
- Select several comments at once: Shift+click them with the read tool or the arrow (Ctrl+Shift+click with
  another tool on), or drag a rectangle round them with the arrow, which takes the comments wholly inside it
  before page objects. They move together, by a drag or the arrow keys, a callout whole, and delete together with
  their replies, each in one undo step; highlights and other marks on text stay on it. The inspector, headed
  "3 comments" say, sets their status, tick, colour and opacity together (their colours side by side and no
  opacity while they differ; a shape with only a fill takes the colour as its fill), and the Comments view shows
  each card selected. A locked comment is left out, LimarePDF saying so, and comments are never selected with
  page objects ([Select several comments](docs/comments-and-markup.md#select-several-comments)) (#246).
- Indent and space a paragraph as in Word, while you edit it with Paragraph on: **Increase indent** and **Decrease
  indent** in **Edit > Paragraph** (Ctrl+M and Ctrl+Shift+M; ⌘ on a Mac) move its left indent by half an inch,
  Ctrl+T and Ctrl+Shift+T give it a hanging indent, and **Line spacing ▾** sets Single, 1.15, 1.5 or Double
  spacing. **Line spacing options…** opens the inspector's **Indents and spacing**, with Word's Left, Right,
  Special (First line or Hanging) and By, the space Before and After, and Line spacing (Exactly or a Multiple
  too). With the rulers shown, the top ruler has Word's indent markers to drag. Indents sit inside the
  paragraph's edges; space after goes between the paragraphs Enter makes, as in Word. The paragraph rewraps at
  once, each change a step of its own undo, and its indents and spacing are kept in the file's note, so it opens
  again the same, after its page is cropped, trimmed or resized too
  ([Indents and spacing](docs/content-editing.md#indents-and-spacing)) (#241).
- Resize pages to another paper size, A4 to Letter for example: **Pages > Resize**, beside Crop (also ☰ > Pages >
  Resize pages…, the pages' right-click menu and the command search), opens the inspector's **Resize pages**. Choose
  the paper (Letter, Legal, Tabloid, Executive, A3, A4, A5 or B5, or a size of your own), which way round it goes,
  and whether the content is scaled to fit inside margins or kept at its size, centred, then **Resize 3 pages**:
  one undo step, said with Undo beside it. Comments, links, form fields, bookmarks and guides move with the
  content, and a turned page keeps its turn. Before, a page couldn't be made another paper size
  ([Resize pages](docs/organising-pages.md#resize-pages)) (#248).
- Crop's **Trim white margins** crops pages to what is drawn on them, with a little room round it, leaving blank
  pages as they are ([Crop pages](docs/organising-pages.md#crop-pages)) (#248).
- `limarepdf-cli resize` and `limarepdf-cli trim-margins` do the same from the command line (#248).
- Choose how redacted areas look: a fill of any colour or none, and text written over the area, such as a
  redaction code or REDACTED, with its font, size or fit, colour and alignment, once or repeated to fill it. New
  marks take the look set in the Redact tool's pane, which the app keeps; selected marks change theirs in the
  inspector's **Once applied**, several at once in one undo step. With the pointer over a mark, the page shows its
  area as it will look. **Codes ▾** picks codes from the U.S. FOIA and Privacy Act and Canada's Access to
  Information Act and Privacy Act, checked against the laws, and from lists of your own made in **Redaction
  codes…**. The look is kept in the mark as other apps keep theirs, so marks keep their look between apps; the
  text is written once the check after applying passes, upright on turned pages too. Before, every area was
  painted black ([How the areas look](docs/redaction.md#how-the-areas-look)) (#253).
- Redact by pattern: **Protect > Mark redaction ▾ > Mark patterns for redaction…**, or **Find: Patterns** in
  Search results, finds phone numbers (of Canada and the U.S., the U.K., France, Germany and Australia, and any
  with a country code), email addresses, card numbers, dates (in figures and in English, French or German words)
  and identity numbers (Canada's SIN, the U.S. SSN, the U.K. NI number, France's NIR, Germany's tax ID and
  Australia's TFN, each checked as its issuer checks it; nine digits in a row count as a SIN or TFN only right
  after its name, as in "SIN: 046454286"), and patterns of your own: a shape such as `@@-####`, or a
  regular expression, added with **Add a pattern…** and kept ([Finding text by its form](docs/redaction.md#finding-text-by-its-form))
  (#254).
- Each match in Search results has a tick for redaction, all ticked to start, with **Untick all** and **Tick
  all**; **Mark 12 for redaction** marks the ticked ones, for words and patterns alike (#254).
- `limarepdf-cli redact` takes `--pattern`, `--shape` and `--regex`, and a look: `--fill`, `--overlay`, `--font`,
  `--bold`, `--italic`, `--size`, `--text-colour`, `--align` and `--repeat`, which `--mark-only` keeps in the
  marks ([Redaction](docs/cli.md#redaction)) (#253, #254).
- Custom properties and the dates in Properties: the inspector's Properties shows when the document was created
  and last modified, and its custom properties, each a name and a value as Acrobat shows them in Document
  Properties > Custom: **Add property**, a value changed as you type, × to remove, one undo step each
  ([Document properties](docs/gui.md#document-properties)) (#255).
- **More metadata…**, in Properties, edits the rest of the document's XMP metadata: the author's title, the
  description's writer, the copyright status, notice and web page, and every other field, by group, changed,
  removed or added by its name (`dc:source`); OK keeps the changes as one undo step, with a field typed in Add a
  field and not yet added. **Save as template…** saves
  what documents share (the author, subject, keywords, custom properties, copyright and other fields, never the
  title, dates or IDs) as an XMP file, and **Apply template…** puts one on a document, LimarePDF's or Acrobat's
  (#255).
- `limarepdf-cli metadata list`, `set` (`--custom`, `--remove-custom`, `--field`, `--remove-field`),
  `save-template` and `apply-template` (which writes no output over its template, as over any input); `set-info`
  takes `--creator` and `--producer`, and `info` shows the dates and custom properties
  ([Properties and security](docs/cli.md#properties-and-security)) (#255).

### Changed

- The document information and the XMP metadata, which hold the same properties and which other apps read one
  or the other of, are kept in step: every change writes both, and where another program changed only one, the
  newer is shown. Before, only the document information was read and written, so apps reading the XMP showed the
  old title (#255).
- Each save of a change in the app, and every file the command line writes, says it was modified at the time of
  saving; a new document, blank or made from images, says when it was created (#255).
- Mark all for redaction is now **Mark search results for redaction**, as it marks the ticked matches (#254).
- The command that shows the Digital signatures view is named **Digital signatures**, as the view is, in View's
  Side panel ▾, Forms and sign > Digital signature and the command search (it was *Signatures in this document*).
  The ☰ menu's submenu holding it is **Digital signature** too, as in the band, so the way there doesn't name
  Digital signatures twice (it was *Digital signatures*).
- What you copied last, in LimarePDF or another app, is what Paste pastes, as in a word processor: text or a
  picture copied in another app after pages, form fields or objects in LimarePDF is pasted as it would be, and
  LimarePDF lets go of them; a Cut or Copy that is refused keeps what was there to paste. Before, pages or fields
  copied in LimarePDF were pasted in place of text copied in another app since, and with the band's Paste in place
  of a picture too (#240).
- Cut takes a picture off the page at once, Paste putting it back as it was; before, it waited for the picture to
  reach the system's clipboard, and was left on the page when the document changed meanwhile (#240).
- A click where objects overlap selects the one in front: what a picture or a filled shape drawn after it covers
  isn't found there, as was so before only for text under a picture. A large picture over a small shape is what a
  click selects, and an object brought to the front is clicked again. A see-through shape or picture, such as a
  highlight flattened into the page, hides nothing (#237).
- With Order and Rotate beside Align objects, Edit's Arrange group shows whole in windows from about 1390 points
  wide, and Edit's Paragraph beside it from about 1620; in narrower ones, the default 1200 among them, Paragraph
  folds to one icon first, then Arrange to the Align objects icon, each with a ▾ that opens it (#237, #238, #241).
- Edit's Alignment group is **Paragraph**, as Word's, its alignments followed by the indents and Line spacing ▾.
  ☰ > Edit keeps **Align text** and adds **Indents and spacing** beside it. Screen readers call Text flow's
  Paragraph button **Edit as paragraph**, its command's name, so it isn't taken for the group (#241).
- A clip or soft mask that shapes only the objects moved, resized or turned goes with them: a picture cut to its
  own box, or shown through a soft mask of its own, keeps its shape where it goes. Before, the clip stayed where
  it was and cut the moved picture off (#238).
- A picture another app cropped to a rectangle along its sides, as LibreOffice does, is read as cropped: its
  outline and handles, and X, Y, Width and Height in the inspector, are the part that shows, and Copy and **Save
  image as…** take that part (a cropped JPEG as a PNG); **Save all images** still saves each picture whole. Before,
  the outline was the whole picture, most of it not showing, and the picture was copied and saved whole (#239).
- The statuses and check marks Acrobat saves as hidden replies show as the comment's status and ticks: they are
  no longer listed as replies, in the Comments view, the inspector, the spelling check and `limarepdf-cli annot
  list`. File attachments are listed as File attachment (`attachment`), not `FileAttachment` (#244, #245).
- winget has LimarePDF: `winget install LimarePDF.LimarePDF` installs it, and each new version arrives a day or so
  after its release, once winget's moderators have checked it; 0.15.0's notes said it wasn't there yet
  ([winget and Scoop](docs/install.md#winget-and-scoop)). 0.14.1 went in as `ClaytonCornell.LimarePDF`: if you
  installed it then, `winget upgrade --all` brings this version, and from then on winget lists it as
  `LimarePDF.LimarePDF`.

### Fixed

- Once a password-protected document is saved, which writes it without its protection, its tab no longer counts it
  as protected: the notice about the protection goes and the inspector's Security line says None. Before, both
  stayed until the file was opened again.
- The questions before saving a signed document (*Break the signatures?* and *Save changes the signers didn't
  allow?*) have a **Save as…** button for the new file their text suggests, and during Save As no longer suggest
  one ([Saving a signed document](docs/signatures.md#saving-a-signed-document)).
- Saving over a document keeps its group and its extended attributes as well as its permissions (Linux and
  macOS). Before, the saved file got the group new files get, so with permissions that let the group read, a
  document shared with one group became readable by another; on Linux its access control list was dropped, and
  on macOS its tags and its download record. Where the group or the access control list can't be kept, the
  saved file gives its group no access. An access control list on macOS still isn't kept.
- Flattening a form that another app filled in and left for the next app to draw (`/NeedAppearances`) no longer
  puts a field's old drawing on the page when LimarePDF can't draw its value (Hebrew or Arabic, or a value longer
  than the field allows). Before, it flattened what the field showed before it was filled, said the field was
  flattened, and the value was gone. Now it stops and names the fields, changing nothing, as it does for a value
  with no drawing; `form flatten` on the command line and Print's question do the same.
- Remove hidden information now removes a script or other action that runs by itself when the file stores the
  action's kind apart from the action, which PDF readers follow, and an action holding a script whatever kind it
  says it is. Before, such scripts, and actions that launch programs, send form data, import data or open
  attached files written so, stayed in the file, though LimarePDF said scripts were removed
  ([Removing hidden information](docs/redaction.md#removing-hidden-information)).
- Remove hidden information now removes the comments and the files attached to a page that LimarePDF can't show
  and doesn't list: those the file gives no place on the page, and those whose kind the file stores apart from
  them, which other PDF readers follow. Before, they stayed in the file with their text and their files, and
  weren't counted ([Removing hidden information](docs/redaction.md#removing-hidden-information)).
- Remove hidden information now removes the files a document holds another way than attached to it or to a
  comment: the file an action opens, starts or imports, or a film a page plays, kept inside the document, files
  that go with such a file, and files associated with a part of the document that isn't an object of its own.
  Before, those files stayed in the saved file, though LimarePDF said attached files were removed. The action or
  film stays, naming its file ([Removing hidden information](docs/redaction.md#removing-hidden-information)).
- A date field whose format has many day, month, hour, minute or second tokens in a row no longer takes longer
  and longer to read what is typed: a form could set a format of a few dozen tokens that took seconds for each
  value, and one of a few more that never finished, each token being read as one digit or as two in every
  combination. The same dates are read as before
  ([Numbers, dates and checked fields](docs/forms.md#numbers-dates-and-checked-fields)).
- A damaged or hostile file can no longer make drawing its pages ask for gigabytes of memory with a picture's
  mask that the file doesn't mark as a picture: a mask of a few bytes that claims a huge size is left out and
  reported as a picture that couldn't be shown. Before, only what the file marked as a picture was checked.
- A damaged or hostile file can no longer ask for gigabytes of memory as its pages are drawn, or get past the size
  a picture may have to be saved, with a picture that states its size twice (a small size under the full names,
  a huge one under the short names) or in numbers with decimals: the picture is checked by the size that drawing
  reads. Before, such a picture with a few bytes of data got past the check
  ([Pictures](docs/export-and-printing.md#pictures)).
- Saving a picture whose mask claims to be far larger than the picture is refused before any memory is set aside
  for it: a mask may have at most 268 million pixels and 65,536 a side, as the picture may, and its data must
  come near filling the size it states. Before, **Save image as…**, **Save all images…**, copying the picture and
  `limarepdf-cli save-images` set aside what the mask's stated width and height asked for, which a few bytes in
  a damaged or hostile file could make gigabytes ([Pictures](docs/export-and-printing.md#pictures)).
- Checking a signature says the file was changed after it was signed when data was added to it in a way PDF
  readers skip (ended by pointing back to the signed version's own index of objects, so it is no revision of the
  document). Before, LimarePDF said the document hadn't changed since it was signed, though the file was no
  longer the one signed; data added other ways was already reported
  ([Digital signatures in depth](docs/signatures-in-depth.md)).
- A document protected without a Permissions password gets a long random one, which LimarePDF neither shows nor
  keeps, so what is unticked under Allow holds for everyone who opens it. Before, an Open password alone was
  written as the Permissions password too, so whoever opened the document was its owner, whom the permissions
  don't bind; and with neither password, or from `limarepdf-cli encrypt --owner-password ""`, the empty password
  was written, which made everyone the owner and also opened a document that had an Open password
  ([Protect a document](docs/security.md#protect-a-document)).
- **Reduce file size**, with Delete cropped areas of pictures, no longer stops with an error on a document whose
  clipped or cropped picture claims a size of more pixels than can be counted (2⁴⁰ a side, say): the picture is
  kept as one whose data can't be read, as other pictures of an impossible size are, and the rest are reduced
  ([Reduce file size](docs/gui.md#reduce-file-size)).
- `limarepdf-cli merge` draws a digitally signed first input's signature onto its page and says so, as it does
  for the later inputs. Before, the first input's signature field was carried into the output, which is a new
  file the signature doesn't cover: nothing was said, and checking the output reported the signature as broken.
- `limarepdf-cli` refuses "NaN", "inf" and "infinity" where a number goes. Before, `insert-blank --width NaN`,
  `crop --rect`, `stamp --at` and `--scale`, `watermark --opacity`, `--rotation` and `--size`, and others took
  them as numbers and wrote them into the file, which other apps then couldn't read: a page with no size, or a
  number they didn't know.
- Ticking a checkbox or choosing a radio button whose "on" name in the file isn't plain text (a name written in
  Latin-1, as some older forms have) writes that name as the file has it. Before, it was written back changed, to
  a name the button doesn't have, so other apps showed the box empty though LimarePDF showed it ticked.
- Filling a form with the values it already has keeps the same button chosen. Before, a ticked checkbox whose
  boxes have different names had its first box ticked in place of the one that was, and of two radio buttons
  showing the same words the first was chosen in place of the second; so giving a form back its own exported
  values moved the choice.
- A form takes back its own values from a data file (`form fill --values`, Import form data) also where a field
  holds a value it wouldn't take now, such as a text longer than the field allows that another app left there.
  Before, the form's own exported data was refused for that field and nothing was filled in. The field is left
  as it is, and the report counts it; another value that doesn't suit the field is still refused.
- Flattening a form no longer leaves a page that other PDF readers stop drawing partway. A field's box or its
  drawing's matrix can hold a number too long to read (46 digits, say), which is read as infinity; before, the
  page's content got "inf" and "NaN" where numbers go, and other readers stop reading the page there. A field with
  such a box is nowhere on the page and isn't drawn; a drawing with such a matrix is drawn anew. Other places a
  rectangle is read from a file take one with such a number as no rectangle, too.
- Redaction removes text whose font is set apart from the text itself: by a graphics state, or by the page or
  drawing that a grouped drawing (a form) is drawn from. Before, such text had no size for LimarePDF, so an area
  drawn over it removed nothing, the check afterwards read it the same way and passed, and the text stayed in the
  file under the fill; marks found by searching refused instead ("a mark has no size"). Reading, searching and the
  text command now find such text where it is drawn, too.
- Redaction removes a shape under an area that is painted and also cuts off what is drawn after it (a clip), and
  what is left of the shape still cuts it off. Before, any shape that was a clip too was left as it was, so one
  painted under an area stayed in the file under the fill. A shape whose line width, dash, colour or graphics
  state is set between its outline and its painting is redacted too; before, it was taken as never painted and
  kept. One broken off by anything else (a transform, a saved state, text) can't be followed, and when it is
  under an area redaction now refuses, changing nothing, instead of leaving it.
- Redaction removes text set in vertical writing: an area over any of a column takes the whole piece of text it
  belongs to, keeping the place of what follows. Before, such text was measured as if it ran across from where
  its column starts, so an area over the column removed little or nothing of it and the check afterwards passed,
  while an area beside it could take letters that weren't there.
- A save keeps a document's XMP metadata uncompressed, as PDF/A asks; before, every save compressed it. And a
  PDF/A-1 document whose metadata gives its PDF/A part with another prefix, or as an element, is saved as PDF 1.4
  allows, without packing objects as PDF 1.5 does (#255).
- After an alignment's keys (Ctrl+L, Ctrl+E, Ctrl+R or Ctrl+J) in a paragraph, a line, a text box or new text
  being typed, a click on another box, such as Search results' search box, finishes the paragraph, line or text
  box as any click away does. Before, it stayed open and took the keyboard back from that box once you left it
  (#241).
- A paragraph's edge squares stay on its frame's edges while its fonts load as it opens; before, they sat for a
  moment as far out as the text drawn in the interface's font, and a press there could miss them and end the
  editing (#436).
- Enter or Shift+Enter typed at the very end of a paragraph being edited, or the paragraph emptied, shows the new
  line where it goes, with the first line's indent for Enter; before, the paragraph was drawn at the page's top
  left until a letter was typed (#436).
- The inspector's Editing row shows its name whole with Paragraph pressed; before, Paragraph's shading covered the
  name's last letter (#241).
- Each tab's Search results keep their own scroll place; before, all tabs shared one, so a tab's list could open
  scrolled where another's was (#436).
- Enter in the font list's search box with nothing typed leaves the font as it is and closes the list; before, it
  changed the font to Helvetica, the first in the list (#436).
- A rectangle or ellipse comment is called a Rectangle or an Ellipse, as the tools name them, in the inspector, the
  Comments view and its filter; before, it was a Square or a Circle, its PDF type's name (#247).
- A screen reader hears which of the floating toolbar's alignment buttons is pressed; before, it heard each as a
  plain button (#239).
- A shape or a line filled with a gradient or a pattern keeps it when moved or resized; before, it showed blank
  there, as a pattern lies on the page, not on what it fills (#240).
- A page whose content stream has a tab or a space before the word that ends it (`endstream`), where the PDF format
  asks for a line end, now shows its content, as other PDF apps show it, and saving keeps it. Before, the page
  showed blank, with a note that other apps may show the file differently, and saving dropped its content, so
  every app then showed it blank (#210).
- A link moved or resized with the Link tool, or a picture's crop dragged, while its page scrolls out of view ends
  when the button is let go, as a move of objects does; before, the drag went on after the button was let go
  (#436).
- Zoomed out, the floating toolbar of a selected note keeps clear of its icon, which shows bigger than the note's
  own box then; before, a toolbar put below the note covered the icon's foot (#246).
- A press held still for a moment with a tool that puts something down (rectangle, ellipse, line, text box,
  picture, stamp, Fill and sign) is a click, putting down the usual size; before, it put down nothing, and the
  Line tool said the line was too short (#436).
- A line's or drawing's colour can't be unticked in the inspector, nor a rectangle's or ellipse's outline and fill
  both: the last one left is greyed, saying a shape needs an outline or a fill. Before, the shape was left with
  nothing to draw and disappeared (#436).
- A polyline's arrowhead, or another ending another app gave it, is drawn where the file has no drawing of its
  own; before, its line was drawn without it (#243).
- An XFDF file with `%FDF-` or `%PDF-` in a field's name or value near its start is read as XFDF by Import form
  data…, Gather form data… and `limarepdf-cli form fill --values`, and Gather form data… reads an FDF file with
  `%PDF-` in a value. Before, they were refused as a damaged FDF file or left out as PDF documents that couldn't
  be opened, even files LimarePDF had exported.
- The D-Bus library LimarePDF reads the desktop's accent colour with is updated (`zbus` 6.12), and so is the older
  one the window's toolkit uses for screen readers (`zbus` 5.19.3, with `zvariant` 5.15.3). They fix flaws that let
  one message stop them reading the bus, crash them or make them use up memory (RUSTSEC-2026-0724,
  RUSTSEC-2026-0740, RUSTSEC-2026-0741): on Linux, a program in your session could stop LimarePDF following the
  accent colour, cut it off from screen readers or make it use gigabytes of memory. They also fix a deadlock that
  could stop a D-Bus service answering (RUSTSEC-2026-0752). It needs a service that adds or removes objects while
  it answers a call, which neither does in LimarePDF, so it wasn't affected.
- `limarepdf-cli merge` and `form gather` take `--password` (or `--document-password-file`), tried for each
  input. Before, `merge` couldn't open a protected input, and `form gather` left every protected form out
  ([Command line](docs/cli.md)).
- The Image tool, **Replace image…** and a picture stamp's **Choose a picture…** take TIFF files, as the other
  picture choosers do. Before, they offered only PNG and JPEG.
- A number box clicked into and left, or given Enter, as it shows changes nothing. Before, it took back the value
  it showed, rounded to two places: in inches a picture's place or size moved by up to a third of a point, with
  an undo step and unsaved changes.
- The Enter that opens Import form data's choice of rows, for a sheet of several, imports nothing; before, it
  imported the first row at once, with no chance to choose another (#459).
- Search, and redaction by words or patterns, say which pages are scans without text, where nothing can be found
  until their text is recognised: Search results say how many (or which one), beside **Recognise text…**, and
  `limarepdf-cli search` and `redact` name them. Before, the results didn't mention them, so a scan's words
  seemed not to be there ([Find words](docs/reading-and-finding.md#find-words)).
- Cut, Copy, Duplicate, Order, Align and Distribute, greyed while comments are selected, say comments can't take
  them (comments are always drawn above the page's own content, so Order doesn't apply); before, they said to
  select some text or something on the page first, as if nothing were selected.
- A paragraph whose edges or alignment you set keeps them when its page is cropped or trimmed. Before, its note no
  longer lined up with it after the crop, so the paragraph opened again with its edges worked out from its lines,
  a centred one narrower.

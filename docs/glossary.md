[User guide](README.md) › Help

# Glossary

The PDF words this guide uses, in plain terms.

**Annotation.** Something added on top of a page rather than into it: a comment, sticky note, highlight, text box,
shape, drawing or stamp. Other apps can show, move or remove annotations. Flattening one makes it part of the page.
See [Comments and markup](comments-and-markup.md).

**Arrow.** The tool for selecting, moving and resizing anything on the page, lines of page text and full-page
scans included, one or several at a time; in Edit > Select (or ☰ > Edit > Select > Select, move and resize
objects). See [Editing text and pictures](content-editing.md#select-several-objects).

**Bates number.** A number stamped on every page of a set of documents, such as `ABC000123`, so that each page can
be referred to exactly. Common in legal work.

**Bookmark.** An entry in a document's table of contents (its outline), shown in the Bookmarks view; clicking one
goes to its page.

**Certificate.** The public part of a digital ID: who it belongs to, who issued it and until when it is valid. It
goes into every signature made with the ID, so others can check the signature.

**Certificate authority.** An organisation that issues certificates and vouches for who holds them. Trusting an
authority trusts every certificate it issued.

**Certify.** To sign a document as its author, saying which changes others may still make (such as filling in the
form). A document can be certified only before anyone else signs it.

**Command band.** The names Edit, Insert, Review, Pages, Forms and sign, Protect and View under the document tabs,
and below them the buttons of the name chosen, in groups. This guide writes a button as name > button, such as
Pages > Split. See [The command band](gui.md#the-command-band).

**Command search.** The list of every command, opened with Ctrl+Shift+P (⌘⇧P on a Mac) or ☰ > Help > Search
commands…: type to find one, Enter to run it.

**Compact commands.** The command band on one row of icons, which name themselves on hover. The small arrow at the
right of the commands row, or View > Show > Compact commands, turns it on and off; windows under 600 points high
show the commands compact by themselves. It belongs to the Full interface and is greyed in the Minimal one.

**Callout.** A text box with a line from it to what it is about, ending in an arrowhead there, as in Acrobat
(see [Add a note or a text box](comments-and-markup.md#add-a-note-or-a-text-box)).

**Crop.** Trimming the margins of a page as it is shown, or the edges of a picture on it (see [Crop a
picture](content-editing.md#crop-a-picture)). What is outside is hidden, not deleted.

**Digital ID.** What you sign digital signatures with: a certificate and the private key that goes with it, kept
in a password-protected file. You can make your own in LimarePDF or import one from an organisation.

**Digital signature.** A signature made with a digital ID, which proves the part of the document it signed hasn't
changed since that ID signed it, and shows any change saved afterwards. Who signed is only as certain as the
signer's certificate: anyone can make an ID with any name, so the name is confirmed only when you trust the
certificate (see Trust list). Different from a picture of your signature (see Fill and sign).

**Embedded font.** A font stored inside the PDF, so the text looks the same on any computer. Text LimarePDF writes in
Helvetica, Times or Courier with only Western European characters uses the PDF standard font of that name, which
every reader has and which isn't embedded. Other text is written in an embedded font, cut down to the characters
used: Liberation (for characters the standard fonts lack), or an installed font: the one it is typed in, or one
that has the characters the chosen font lacks (Chinese, Japanese, Korean and emoji are always in an installed
font).

**Fill and sign.** Putting your signature, initials, the date or a tick on a document as pictures and text, as you
would with a pen on paper. Not a digital signature: it doesn't prove who signed.

**Flatten.** To draw annotations or form fields into the page as they look now. They stop being annotations or
fields: a field can no longer be filled in, and a comment can no longer be changed or removed as a comment, in any
reader. What was drawn is ordinary page content, which content editing can still move, resize or delete as a whole
(see [Move, resize or delete](content-editing.md#move-resize-or-delete)).

**Form field.** A box in a form to fill in: a text field, checkbox, radio button or list.

**Grid.** Lines shown over the pages, as graph paper, at a spacing you choose; with Snap to grid on, what you move
or resize snaps to them. It isn't saved or printed (see [Rulers, grid and
guides](content-editing.md#rulers-grid-and-guides)).

**Guide.** A line across a page, dragged out of a ruler, which what you move or resize snaps to. Guides are kept
with each page in the document, but aren't printed.

**Header and footer.** Text repeated at the top or bottom of every page, such as page numbers or a date.

**Hidden information.** What a document carries that isn't on any page: its properties (metadata), scripts,
attached files, hidden layers, thumbnails and the like. Removing hidden information takes it out before you share
the document. See [Redaction](redaction.md#removing-hidden-information).

**Icon strip.** The icons at the window's left edge: Pages, Search results, Bookmarks, Comments, Form fields,
Spelling and Digital signatures. Each opens that view in the side panel beside it; clicking the view shown again
folds the panel away.

**Insertion bar.** In Organise, the line a click between two cards puts there: pages inserted or pasted go where it
is. See [Add pages](organising-pages.md#add-pages-and-merge-documents).

**Inspector.** The panel on the right of the window, which shows the options for what is selected, or for the
whole document when nothing is. Tools such as Watermark and Crop open in it on their own, with a × to close them.

**Link tool.** The tool for adding and changing links, turned on by Link (Insert > Link or Ctrl+K) with nothing
selected. It outlines the page's links: drag a box to add one, or click one to move, resize, edit or delete it.
See [Links](reading-and-finding.md#add-a-link).

**Long-term validation.** The certificates and the authorities' answers that check a document's signatures,
written into the document so that they can be checked offline, years later too; a document timestamp over them
keeps them checkable after the certificates expire. Also called LTV. See
[Long-term validation](signatures.md#long-term-validation).

**Metadata.** Information about the document stored in it, such as its title, author, the program that made it,
when it was created and modified, and custom properties of your own. A PDF keeps it twice: in its document
information, and as XMP metadata, an XML description that can hold more, such as the copyright; LimarePDF keeps the
two in step. See [Document properties](gui.md#document-properties).

**Minimal interface.** The same editor with one quiet row of commands in place of the commands row and the
command band; Tools, the floating toolbar, the inspector and ☰ hold the rest. The button at the right end of the
tabs switches between it and the Full interface. See [The Minimal interface](gui.md#the-minimal-interface).

**OCR (text recognition).** Reading the text in a scan or photo, so that it can be searched and copied. LimarePDF
adds the recognised text as an invisible layer over the picture.

**Open password.** A password needed to open a document. Also called a user password.

**Organise.** The document's pages as a grid of cards, shown in place of the pages, to select, move, turn, add and
delete pages: Pages > Organise, or Organise pages in the status bar. See
[Organising pages](organising-pages.md#see-every-page-at-once).

**Page labels.** The page numbers a viewer shows, such as i, ii, 1, 2 or A-1. They don't change what is printed on
the pages.

**Permissions password.** A password that limits what others may do with a document (print, copy, change it)
without stopping them from opening it. Also called an owner password.

**Planned.** The mark on a greyed button for a feature not built yet, shown where it will be. It does nothing.
Turning off Show planned features, in the status bar or View > Show, hides them.

**Read tool.** The tool every document opens with (the text cursor): it selects text, follows links, fills in
forms, and selects and moves pictures, shapes and comments on the page (Shift+click for several pictures and
shapes, or several comments). Words it selects can be made a link with Link (Ctrl+K).

**Recovery copy.** A private copy LimarePDF keeps of a document with unsaved changes, so it can offer the document
back if the app stops unexpectedly. It never changes your own file.

**Redaction.** Removing content for good: the text, pictures and drawings under a marked area are taken out of the
file, and the area is filled, black unless you choose otherwise, with a redaction code written over it if you want.
Unlike covering something with a black box, nothing can bring it back.

**Redaction code.** Text written over a redacted area to say why it was removed, usually the part of a law that
allows it, such as (b)(6) under the U.S. Freedom of Information Act or 19(1) under Canada's Access to Information
Act.

**Review status.** What a reviewer says of a comment, as in Acrobat: Accepted, Cancelled, Completed, Rejected or
None, kept under the reviewer's name with the earlier ones (see [Set a comment's status, or tick
it](comments-and-markup.md#set-a-comments-status-or-tick-it)).

**Revocation.** A certificate authority withdrawing a certificate before it runs out, when its key was stolen, say.
The authority says which it withdrew in OCSP answers and certificate revocation lists (CRLs), which a signed
document may carry; LimarePDF checks them, and asks the authority's servers when you choose Check online
([Withdrawn certificates](signatures.md#withdrawn-certificates)) or add long-term validation.

**Signed version.** The document exactly as it was when a signature was made. Changes saved after signing are
added on top of it, so the signed version can always be taken out again.

**Stamp.** A mark such as Approved, Draft or Confidential, or your own wording, put on a page as an annotation.

**Thumbnail.** A small picture of a page, in the Pages view on the left.

**Timestamp.** A time vouched for by a timestamp authority (a timestamp server), signed by it, so that a signature's
time doesn't rest on the signer's clock. LimarePDF can ask one as you sign ([Timestamps](signatures.md#timestamps)).

**Trust list.** The signers and certificate authorities you have told LimarePDF to trust. Only signatures from
them show as trusted.

**Watermark.** Text or a picture shown on every page, such as DRAFT across the middle.

**XFA form.** A kind of form made for Adobe Reader, which only Adobe software can show or fill in; LimarePDF lists
the answers it holds, read only ([Forms made only for Adobe
Reader](forms.md#forms-made-only-for-adobe-reader)). Some forms have
ordinary fields as well as an XFA part, which holds its own copy of the answers: LimarePDF fills in their ordinary
fields and writes the answers into that part too ([Forms with a part for Adobe
Reader](forms.md#forms-with-a-part-for-adobe-reader)).

---

[← Troubleshooting](troubleshooting.md) · [User guide](README.md)

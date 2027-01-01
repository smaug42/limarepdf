[User guide](README.md) › Getting started

# Features

LimarePDF is a complete PDF editor that works entirely on your computer. Open a document and change it the way
you would in a word processor: fix a typo where it stands, fill in a form, sign it, stamp it, black out what
shouldn't be seen, then print it or send it on. There is no account to make, no subscription to pay and nothing
uploaded: LimarePDF works on your documents on your computer, and they leave it only when you print to a network
printer. It runs on Linux, Windows and macOS, and it is free and open
source.

<img src="images/limarepdf.png" width="1000" alt="The LimarePDF window: page thumbnails on the left, a report with a highlight, a note, a tick and an arrow with a text box in the middle, and the inspector on the right">

## What you can do

- **Feel at home:** the commands are labelled and grouped as in a word processor (Edit, Insert, Review, Pages,
  Forms and sign, Protect, View), in your desktop's accent colour, and fold into one row of icons when you want
  more room for the page; or choose the Minimal interface, one quiet row of commands with the rest under Tools.
- **Read comfortably:** open documents in tabs, scroll and zoom smoothly, follow bookmarks and links (and add
  and rearrange bookmarks, add or change links), and switch pages to dark, sepia or high-contrast colours for easier reading.
- **Find and replace:** search a whole document as you type, with every match highlighted on the page, then
  replace words a match at a time or all at once, told first what replacing them all will change.
- **Edit text where it is:** double-click a line to change it, or switch it to Paragraph to edit the whole
  paragraph, its lines rewrapping as you type, and set its indents, line spacing and space before and after as in
  Word; make words bold, italic, underlined, struck through, or another font, size or colour, or just select them
  as you read and press Ctrl+B.
- **Write in many languages:** Latin, Greek and Cyrillic letters, Chinese, Japanese and Korean, in any font: as in
  a word processor, a word your font lacks is written in an installed font that has it.
- **Add and arrange content:** add text, pictures and shapes (or paste a picture or screenshot), and move,
  resize, turn, flip, restyle or delete what is already on the page, one thing or several at once, or crop a
  picture; copy and paste them between
  pages and documents, looking as they did; line things up or space them out evenly, and they snap into line with
  the page and each other as you drag, and to a grid and guides of your own, with rulers in inches, millimetres or
  points; put things in front of others or behind them.
- **Comment and mark up:** highlights, notes, text boxes and callouts, shapes turned to any angle, polygons and
  clouds, arrows, freehand drawing, attached files and replies; set a comment's status (Accepted, Rejected and the like) or tick it, as Acrobat does.
- **Organise pages:** see every page at once, as in a slide sorter, and drag or cut and paste pages into a new
  order, or copy and paste them into another document; rotate, insert, delete and extract them; crop them, trim
  their white margins, or resize them to another paper size, A4 to Letter say; merge files into one, keeping
  their bookmarks and their form fields fillable, or split one into several.
- **Fill in forms:** text fields, checkboxes, radio buttons and lists, ready to save, print or send; import and
  export the values as form data (FDF, XFDF) to fill in another copy, here or in another PDF app. Amounts, dates,
  phone numbers and other fields show in the form's formats and check what you type, and totals and other fields
  worked out from others follow every change, as in Acrobat, without running its scripts. The form's buttons
  work: reset, show and hide, go to a page, open a web address, print,
  save as and import, and a send button says how to send the form.
- **Make forms:** add text fields, checkboxes, radio buttons, lists, buttons and signature fields to any document,
  or let LimarePDF find the lines, boxes and tick boxes a printed form draws, or a scan of one shows, and make
  named fields on them; set
  their names, options, defaults and look, what a button does when clicked (reset the form, go to a page, open
  a web address, print, save as, show or hide fields, import data), a text field's format (a number, a currency,
  a date), what it is worked out from (a sum of fields or a formula) and the range it takes, as Acrobat writes
  them, the order Tab goes through them, then move,
  resize and lock them,
  several at a time; line them up and give them one size; duplicate them, copy them into another document, or
  put the same field on every page.
- **Fill and sign any document:** add your signature (drawn, typed or from a picture), your initials, the date and
  ticks, even where the document has no form fields.
- **Sign digitally:** sign with your own digital ID, with a trusted timestamp if you like, password-protected
  documents too; check the signatures on documents you receive (and whether their certificates were withdrawn);
  add long-term validation so they can still be checked once their certificates have run out; and keep them valid
  when you add to a signed document.
- **Headers, footers, watermarks and stamps:** page numbers, Bates numbers, DRAFT across every page, and stamps
  such as APPROVED.
- **Make scans useful:** turn photos and scans into PDFs, straighten and shrink them, and make their text
  searchable and copyable with built-in text recognition: languages written in Latin letters, accents included,
  Chinese and Japanese, and Korean, Cyrillic, Greek and Arabic with a language file you download. Then make the
  text editable, written in the font it matches.
- **Redact for good:** remove text, pictures and drawings for real, not just cover them up, every phone number,
  email address or card number at once if you like, with a redaction code such as (b)(6) written in its place,
  and strip hidden information such as metadata, scripts and attachments before you share a document.
- **Protect documents:** add a password and choose what others may do with a document, or open a protected one.
- **Document properties:** set a document's title, author, subject and keywords, properties of your own, and the
  rest of its metadata (XMP), such as its copyright.
- **Print and export:** print, save pages as pictures, save the pictures in a document, or save its text.
- **Keep your work safe:** undo and redo your changes, and recovery copies bring back your recent unsaved work
  after a crash.
- **Work from the command line:** `limarepdf-cli` does most of this in scripts and batches.
- **Private by design:** no accounts, no licence checks, no tracking. The network is used only to print, when you
  sign with a [timestamp](signatures.md#timestamps) to ask the timestamp server you set (it is sent a digest,
  nothing of the document), and when you ask to [check signatures online](signatures.md#withdrawn-certificates)
  whether their certificates were withdrawn, or to [add long-term validation](signatures.md#long-term-validation)
  (the servers are sent which certificates, nothing of the document); a
  web link opens in your browser only after asking.

LimarePDF is young and growing quickly. For the details of what works today and what doesn't yet, see
[Features and status](developer/feature-status.md).

---

[← First steps](first-steps.md) · [User guide](README.md) · [Reading and finding →](reading-and-finding.md)

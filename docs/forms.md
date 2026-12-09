[User guide](README.md) › Everyday tasks

# Filling in forms

When a document has a form, a notice above the pages says so, and its fields are highlighted. To add fields to a
document, see [Making forms](making-forms.md).

## Fill in a form

1. Click a field with the read tool (the text cursor). With another tool on, hold Ctrl (⌘ on a Mac) and click.
2. Type, tick or choose.
3. Press Tab for the next field, or Shift+Tab for the one before. Fields go page by page, each page's in the
   form's own order ([The order of the fields](making-forms.md#the-order-of-the-fields)); fields not shown on
   screen are skipped. **Forms and sign > Fill fields** also goes to the next field.
4. Save with Ctrl+S, or use Save As (Ctrl+Shift+S) to keep the empty form as it was.

<img src="images/forms.png" width="630" alt="A Site visit request form being filled in: name, organisation and email typed, a station chosen from a drop-down, the visit date and number of visitors filled in, two of the three checkboxes ticked, and the Notes field outlined with the text cursor after what is being typed">

Each kind of field:

- **Text fields:** a click opens a text box over the field. Enter (in a one-line field), Esc, Tab or clicking
  elsewhere keeps what you typed, and so do saving, printing and other commands, so you can print or save straight
  from the field. While you type, Ctrl+Z and Ctrl+Y undo and redo the typing in that field only; once it is kept,
  Ctrl+Z takes it back. A value LimarePDF can't write (right-to-left text, say) stays in the field, with the
  reason shown, and the command doesn't run. Password fields show dots, and their value isn't kept in the file.
- **Checkboxes and radio buttons:** a click ticks or chooses. With the keyboard, Space ticks.
- **Drop-downs and lists:** a click opens the options (so do Space and Enter). In a list that allows several
  choices, each click adds or removes one at once; a click outside the list, Esc or Enter closes it. A drop-down
  you can type in has a text box at the top; Enter keeps the text.

Each value you change is one undo step. Hovering over a field shows its description.

## Numbers, dates and checked fields

Many forms show a field's value in a format and check what is typed, with the scripts Acrobat writes for them
(from a field's Format and Validate settings). LimarePDF reads those standard ones and does what they do, without
running any script:

- **Numbers** show with the decimals, separators and currency the form gives them: `1234.5` as `$ 1,234.50`, say,
  and a number below zero with a minus, in brackets or in red. A percentage shows `0.125` as `12.5%`. While you
  type, the field takes only digits, its decimal mark (a point, or a comma where the form uses one) and a minus;
  another key is taken back, and a note under the field says what it takes.
- **Dates and times** show in the form's format, such as `2026/12/09` or `9-Dec-2026`. Type a date as the field
  shows it or in another usual way (`2026-12-9`, `Dec 9 2026`); it is checked when you leave the field.
- **ZIP codes, phone numbers, social security numbers** and fields of a pattern (`999-AAA`, say) take only what
  fits them.
- **Ranges:** a field that takes a number between two values, such as a day from 1 to 31, checks it when you leave
  the field.
- **Capitals:** a field in capitals has what you type in capitals.

While you type, a field shows the value as you type it, and after, as its format shows it. The file keeps the plain
value (`1234.5`), as Acrobat does, and the field is drawn formatted, so other readers show it the same.

When a value can't be kept (a date the field can't read, a number out of its range), a note under the field says
why and the field keeps the keyboard, so you can change it; Esc puts back what the field held. Saving, printing
and other commands wait until then.

The inspector shows how the field shows a value (**Shown as**) and what it takes (**Takes**). Other scripts don't
run: ones the form's maker wrote, and those that work out a field's value from others, such as a total; the
inspector names those a field has. Values imported from a form data file aren't checked, as in Acrobat.

## Highlighted fields

Fields are highlighted from the start: a light tint on every field, stronger under the pointer, and a red outline
on required ones. **Forms and sign > Fill fields ▾ > Highlight fields** (or ☰ > Forms and sign > Highlight
fields), or the switch on the form's notice, turns this off or on again for every document, and the choice is
remembered between runs.

A field the document keeps off screen (one marked to be printed only, or never shown) isn't highlighted, and Tab
and clicks pass it by, as in other PDF readers. It still prints if the document says so.

## The field and the form in the inspector

While you fill in a field, the inspector at the right is headed **Form field** and shows that field: its name, its
kind (a text field, a checkbox, a drop-down list and so on), its page, whether it is required and, when it limits
what you type, how many characters it takes, how its format shows a value and what its checks take (see
[Numbers, dates and checked fields](#numbers-dates-and-checked-fields)). Under them are the field's description,
the scripts it has that don't run, and **Clear field** (in **Forms and sign > Fill fields ▾** too), which empties
the field. A cleared list stays empty, also one in a group of fields that has a value of its own.

<img src="images/form-field.png" width="205" alt="The inspector headed Form field while the Notes field is typed in: Name notes, Kind Text field, several lines, Page 1, Required No, then the field's description, Anything we should know, Clear field, and the folded Form section">

When you leave the field, the inspector shows the document again, and says how many form fields it has. Both views
have a folded **Form** section with the commands for the whole form, which are in **Forms and sign > Fill fields ▾**
too:

- **Highlight fields**, the same switch as above.
- **Reset form**, which puts every field back to its default. If one can't be (its default has characters
  LimarePDF can't write, say), none is, and a message says why. A form whose fields are nested more than 32
  levels deep can't be followed to its end, so resetting it stops with a message and nothing is changed.
- **Import form data…** and **Export form data…**, which fill the form in from a form data file or save its values
  as one: see [Import and export form data](#import-and-export-form-data).
- **Flatten form…** (also in ☰ > Forms and sign and the command search), which makes the fields part of the
  pages as they look now, so nobody can change the values, here or in other readers. It asks first, and Undo
  brings the fields back until you close the document. Every field is drawn, also in a form with more than the
  10,000 fields LimarePDF lists. A form whose fields are nested more than 32 levels deep (fields inside fields)
  can't be followed to its end, so flattening it stops with a message and nothing is changed. So does a form
  whose fields hold more than LimarePDF reads of a form (their names, values and options taking tens of
  megabytes, as no real form's do); resetting it and removing its values stop too.

The app shows and lists the first 10,000 fields of a form. In a form with more, the rest can't be clicked or
counted here, but everything else deals with every field: Reset form, importing and exporting form data,
flattening, printing, exporting pages as images, removing form values, signing, redaction's report, and
`limarepdf-cli form fill`, which sets any field by name.

## Import and export form data

A form data file holds a form's values without the document: to fill in another copy of the form, to keep the
answers apart from it, or to pass them to another PDF app. LimarePDF reads and writes the two kinds Acrobat and
other apps use, FDF and XFDF (the same values written as XML).

- **Export form data…** (in **Forms and sign > Fill fields ▾**, the inspector's Form section, ☰ > Forms and sign
  and the command search) saves the value of every field that has one, empty ones too, so that importing the file
  puts the form back as it is now. Push buttons and signature fields hold no value, and a password field's is
  never written. Checkboxes and radio buttons are saved by the names of their "on" states, as other apps read
  them. The file is FDF unless its name ends in `.xfdf`; the next time, the format you last saved in is offered
  first. It names the document by its file name, without its folder, as other apps expect.
- **Import form data…** fills the form in from an FDF or XFDF file, saved by LimarePDF or another app; you can also
  drop a `.fdf` or `.xfdf` file on the window. Each value goes to the field of the same full name, and checkboxes
  and radio buttons take the names of their states or their export values. The values that fit are filled in,
  and a message names each one that didn't and why: no field has its name, it isn't one of the field's choices,
  it is too long, the field is read-only (and keeps its own value), or it is a signature field, which a data file
  never signs. The whole import is one step, which Undo takes back; when nothing fits, nothing changes.

Only values are taken from a data file, as they are: a field's checks don't refuse them, as in Acrobat, and a
number field shows them formatted. Its scripts and actions don't run and aren't added to the form, and its
comments, pages, and changes to how fields look or work (their flags, options or drawings) are left out; the
message says what was. An encrypted FDF file can't be read, and an XFDF file with a document type declaration
(DTD) is refused, as such a file can be made to grow without end while it is read. LimarePDF reads data files of up
to 64 MB, with values for up to 10,000 fields, named up to 32 levels deep.

Both commands are greyed while the document has no form fields, and for forms made only for Adobe Reader (XFA
forms), whose fields only Adobe software reaches. From the command line, `limarepdf-cli form export` and
`limarepdf-cli form fill --values` do the same (see [Forms](cli.md#forms)).

## Signature fields

- Clicking an empty signature field puts your fill-and-sign signature in it (see [Fill and sign](fill-and-sign.md)).
- Clicking a digitally signed one shows its signature's details (see [Digital signatures](signatures.md)).
- To sign a field with a digital ID, see [Signing](signatures.md#signing).

## Buttons

A form's buttons do what they were made to do when you click one, or press Space or Enter on one reached with Tab.
Hovering over a button says what it does, and so does the inspector while the button has the keyboard.

- **Reset** puts back the defaults of every field, or of the fields the button names, as Reset form does.
- **Show** and **hide** buttons show or hide fields and comments, as a form does to show a part only when it is
  needed. What they show and hide is saved with the document.
- **Page** buttons go to a page: the next, the one before, the first, the last or a page they name.
- **Web addresses** ask first, as links do (see [Links](reading-and-finding.md#links)).
- **Print** and **Save As** buttons open those commands' dialogs.
- **Import** buttons fill the form in from a form data file. LimarePDF doesn't open a file a document names by
  itself: it asks first, naming the file, and then you choose the file to import, as with Import form data….
- **Send** buttons (submit buttons) would send the form over the internet, which LimarePDF doesn't do. A click
  says where the form would go and what would be sent (the whole PDF, its values as form data, or its values as a
  web page sends them), and offers to save the form and to copy the address. For an email address, **Save and
  email** saves the form, then opens your email app with a message to that address, and the folder the form is
  saved in, for you to attach it.

Reset, show and hide change the form as one step, which Undo takes back. A button that does several things does
them in order, but only the first that opens a dialog or asks; then a message names what it didn't do. Buttons that
run scripts don't work, as LimarePDF doesn't run form JavaScript, and neither do buttons of forms made for Adobe
Reader that work only through the form's XFA scripts. Hovering over one says so. Tab passes by them, and by
buttons that do nothing.

To make a button or change what one does, see [Making forms](making-forms.md#buttons).

## What can't be filled in

- Read-only fields can't be changed, and buttons that only run scripts don't work (see [Buttons](#buttons)).
  Hovering over one says why.
- Forms made only for Adobe Reader (XFA forms) can't be shown or filled in. A notice says so, and LimarePDF shows
  the placeholder page the file contains, often "Please wait...". Forms with both kinds of field are filled in
  through their ordinary fields.
- Form JavaScript doesn't run. Acrobat's standard formats and checks are done without it (see
  [Numbers, dates and checked fields](#numbers-dates-and-checked-fields)), but fields that work out their value
  from others, such as a total, don't, and neither do checks the form's maker wrote.
- A form made only for Adobe Reader can't take in other fields: inserting or appending a file with form fields
  into one (Insert PDF pages… or Append PDFs…) draws its fields onto its pages with their answers, after asking,
  and they can't be filled in afterwards. Into any other document, the fields of the files added stay fillable,
  one named as the document's renamed `Name-2` (see
  [When the files added have form fields](organising-pages.md#when-the-files-added-have-form-fields)).

## How values are written

LimarePDF draws the filled fields itself, in their formats, so the values show the same in other readers. Text can
be Latin, Greek, Cyrillic, Chinese, Japanese, Korean or single emoji. A value is written in the field's own font
where the file holds its letters, else in the nearest of Helvetica, Times and Courier; letters those lack go in
their Liberation face, and Chinese, Japanese, Korean and emoji in an installed font that has them, a word at a
time, as in [Add text](content-editing.md#add-text). While you type, the field shows the text in those fonts, a
field of several lines wraps where it will be written, and the inspector names the words in another font. Hebrew,
Arabic and other right-to-left or shaped scripts, emoji made of several characters and characters no installed font
has are refused with a message rather than saved wrongly, and stay typed in the field, which gets the keyboard back
once you close the message, so you can change it. Fields that have a value but no drawing of their own, or a
drawing of no size that shows nothing, are drawn when the file opens. A field set to centre or right-align its text
shows it aligned that way while you type, as it will be written.

A value that can't be written changes nothing: the field keeps its value and its drawing, wherever it appears on
the pages. In a digitally signed document, a field written in Helvetica, Times or Courier because its own font
can't be used keeps naming its own font, and only its drawing uses the new one, so filling it in stays a change
the signatures allow (see [Saving a signed document](signatures.md#saving-a-signed-document)).

A value filled in by another app in characters LimarePDF can't write (Hebrew or Arabic, for example) shows only
if that app drew it. If it didn't, LimarePDF can't either: Flatten form… stops and names the fields rather than lose their values, and Print
asks whether to print without them, since they would come out empty on paper.

## From the command line

`limarepdf-cli form` lists a form's fields, fills them in (one by one, from a JSON file or from form data), exports
their values as form data, resets them and flattens them: see [Forms](cli.md#forms).

---

[← Checking spelling](spelling.md) · [User guide](README.md) · [Making forms →](making-forms.md)

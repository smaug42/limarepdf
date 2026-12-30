[User guide](README.md) › Everyday tasks

# Filling in forms

When a document has a form, a notice above the pages says so, and its fields are highlighted. To add fields to a
document, see [Making forms](making-forms.md).

## Fill in a form

1. Click a field with the read tool (the text cursor). With another tool on, hold Ctrl (⌘ on a Mac) and click.
2. Type, tick or choose.
3. Press Tab for the next field, or Shift+Tab for the one before. Fields go page by page, each page's in the
   form's own order ([The order of the fields](making-forms.md#the-order-of-the-fields)); fields not shown on
   screen are skipped. **Forms and sign > Fill fields** also goes to the next field, and **Fill fields ▾ >
   Previous field** to the one before.
4. Save with Ctrl+S, or use Save As (Ctrl+Shift+S) to keep the empty form as it was.

<img src="images/forms.png" width="630" alt="A Site visit request form being filled in: name, organisation and email typed, a station chosen from a drop-down, the visit date and number of visitors filled in, two of the three checkboxes ticked, and the Notes field outlined with the text cursor after what is being typed">

Each kind of field:

- **Text fields:** a click opens a text box over the field. Enter (in a one-line field), Esc, Tab or clicking
  elsewhere keeps what you typed, and so do saving, printing and other commands, so you can print or save straight
  from the field. After Enter, or a click outside the pages (on the commands, a menu or the inspector), the field
  stays outlined, until Esc, a click elsewhere on the pages or a tool chosen (Sign with digital ID, say, which
  then shows what to do in the inspector): Tab and the field commands go on from it, and Space or Enter opens it
  again.
  While you type, Ctrl+Z and Ctrl+Y undo and redo the typing in that field only; once it is kept, Ctrl+Z takes
  it back. A value LimarePDF can't write (right-to-left text, say) stays in the field, with the
  reason shown, and the command doesn't run. Password fields show dots, and their value isn't kept in the file.
  Words spelt wrongly are marked as you type (see [Checking spelling](spelling.md)), unless the form says not to
  check the field. A field made not to scroll takes no more than it shows, as in Acrobat: once it is full, typing
  and pasting stop there, and a note under the field says it is full.
- **Checkboxes and radio buttons:** a click ticks or chooses. With the keyboard, Space ticks.
- **Drop-downs and lists:** a click opens the options (so do Space and Enter). With the keyboard, Up and Down go
  through them from the one chosen (Down goes to the first when none is), Home and End go to the first and the
  last, and a few letters typed together go to the option starting with them. Enter or Space chooses, Tab or
  Shift+Tab chooses and goes on to the next field or the one before, and Esc closes the list as it was. The option
  lit is the one the keys go on from: moving the pointer onto an option lights it instead. A list with no room
  under its field in the window opens above it. In a list
  that allows several choices, each click, or Space, adds or removes one at once; a click outside the list, Esc or
  Enter closes it. A drop-down you can type in has a text box at the top: Down goes from it into the options, and
  Up from the first back to it. Enter, Tab or a click outside the list keeps the text, and so does
  saving or printing with the list still open; Esc closes the list and keeps the value the field had. Its words are
  checked as a text field's are.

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

The inspector shows how the field shows a value (**Shown as**) and what it takes (**Takes**). Other scripts the
form's maker wrote don't run, and the inspector names those a field has. Values imported from a form data file
aren't checked, as in Acrobat. To give a field a format or a check, see [Formats, calculations and
checks](making-forms.md#formats-calculations-and-checks).

## Totals and fields worked out

Many forms work out some fields from others: a total, a tax at a rate, an amount rounded to cents. LimarePDF reads
the ways Acrobat writes them and works them out itself, without running any script:

- the sum, product, average, smallest or largest of fields (Acrobat's **Calculate** tab), a parent's name taking in
  the fields under it;
- a formula in Acrobat's simplified field notation, such as `Line1 + Line2 * 0.05`;
- short scripts of fields' values, numbers, arithmetic, comparisons and rounding, such as
  `event.value = Math.round(rate.value * volume.value * 100) / 100;`.

They are worked out after every change, in the same step: typing in a field, choosing in a list, importing form
data, **Reset form** and a button's reset. One **Undo** takes back the change and everything worked out with it.
Each field is worked out after the fields it reads, so a total of subtotals is right after one change, whatever
order the form lists them in. Numbers are read and written as JavaScript reads and writes them, a decimal comma
read as a point (`1,5` is 1.5); a form's sum, product and the like are rounded to six decimals, as in Acrobat.
To work a field out from others, see [Formats, calculations and
checks](making-forms.md#formats-calculations-and-checks).

A field worked out from others can't be typed in: hovering over it says **Worked out from other fields**. One whose
calculation starts from what you type, such as a field that rounds it, can be, and is worked out as you leave it.

A field whose script does more than this (it works out a date, reads an item of a list, or reads a field the form
doesn't have), or that works itself out through others in a loop, isn't worked out. It is outlined in dashes,
and hovering over it says why, as the inspector does. Once you change a value, such a field is emptied if it can't
be typed in, and so are the fields worked out from it, so that no total shows a value that is out of date; one you
can type in keeps what you typed. In a digitally signed document, a change that would change a field a signature
locks is refused, and a message names the field and the signature.

## Highlighted fields

Fields are highlighted from the start: a light tint on every field, stronger under the pointer, and a red outline
on required ones. **Forms and sign > Fill fields ▾ > Highlight fields** (or ☰ > Forms and sign > Highlight
fields), or the switch on the form's notice, turns this off or on again for every document, and the choice is
remembered between runs.

A field the document keeps off screen (one marked to be printed only, or never shown) isn't highlighted, and Tab
and clicks pass it by, as in other PDF readers. It still prints if the document says so. A field a document
shows only while the pointer is over it stays off screen too: LimarePDF doesn't show it on hover. Such fields
are rare, and Acrobat's field properties don't offer them.

## The field and the form in the inspector

While you fill in a field, the inspector at the right is headed **Form field** and shows that field: its name, its
kind (a text field, a checkbox, a drop-down list and so on), its page, whether it is required and, when it limits
what you type, how many characters it takes, how its format shows a value and what its checks take (see
[Numbers, dates and checked fields](#numbers-dates-and-checked-fields)), and, for a field the form works out, how
(**Worked out**: the sum of the fields named, the formula, or the fields its script reads; see
[Totals and fields worked out](#totals-and-fields-worked-out)). Under them are the field's description, why
LimarePDF can't work it out when it can't, the scripts it has that don't run, and **Clear field** (in
**Forms and sign > Fill fields ▾** too), which empties
the field, what you were typing in it included: Undo gives back what it showed. A cleared list stays empty, also
one in a group of fields that has a value of its own.

<img src="images/form-field.png" width="205" alt="The inspector headed Form field while the Notes field is typed in: Name notes, Kind Text field, several lines, Page 1, Required No, then the field's description, Anything we should know, Clear field, and the folded Form section">

When you leave the field, the inspector shows the document again, and says how many form fields it has and, for a
form with a part for Adobe Reader, whether that part is kept (see
[Forms with a part for Adobe Reader](#forms-with-a-part-for-adobe-reader)); for a form made only for Adobe Reader,
how many answers it holds (see [Forms made only for Adobe Reader](#forms-made-only-for-adobe-reader)). Both views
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
other apps use, FDF and XFDF (the same values written as XML), and spreadsheets: CSV and tab-delimited text (see
[Spreadsheets](#spreadsheets)).

- **Export form data…** (in **Forms and sign > Fill fields ▾**, the inspector's Form section, ☰ > Forms and sign
  and the command search) saves the value of every field that has one, empty ones too, so that importing the file
  puts the form back as it is now. Push buttons and signature fields hold no value, and a password field's is
  never written. Checkboxes and radio buttons are saved by the names of their "on" states, as other apps read
  them. The file is FDF unless its name ends in `.xfdf`, `.csv` or `.txt`; the next time, the format you last
  saved in is offered first. An FDF or XFDF file names the document by its file name, without its folder, as other
  apps expect.
- **Import form data…** fills the form in from an FDF or XFDF file or a spreadsheet, saved by LimarePDF or another
  app; you can also drop a `.fdf`, `.xfdf`, `.csv` or `.txt` file on the window. Each value goes to the field of
  the same full name, and checkboxes
  and radio buttons take the names of their states or their export values. The values that fit are filled in,
  and a message names each one that didn't and why: no field has its name, it isn't one of the field's choices,
  it is too long, the field is read-only (and keeps its own value), or it is a signature field, which a data file
  never signs. A read-only field the form works out, such as a total, is worked out from the values imported
  instead. The whole import is one step, which Undo takes back; when nothing fits, nothing changes.

Only values are taken from a data file, as they are: a field's checks don't refuse them and a field that doesn't
scroll takes them whole, as in Acrobat, and a number field shows them formatted. Its scripts and actions don't run and aren't added to the form, and its
comments, pages, and changes to how fields look or work (their flags, options or drawings) are left out; the
message says what was. An encrypted FDF file can't be read, and an XFDF file with a document type declaration
(DTD) is refused, as such a file can be made to grow without end while it is read. LimarePDF reads data files of up
to 64 MB, with values for up to 10,000 fields, named up to 32 levels deep.

Both commands are greyed while the document has no form fields, and for forms made only for Adobe Reader (XFA
forms), whose fields only Adobe software reaches; their answers are listed in the Form fields view (see
[Forms made only for Adobe Reader](#forms-made-only-for-adobe-reader)). From the command line, `limarepdf-cli form
export` and `limarepdf-cli form fill --values` do the same, and `form export` writes a form's values as JSON too,
those of a form made only for Adobe Reader among them (see [Forms](cli.md#forms)).

### Spreadsheets

A spreadsheet holds forms' values as a table, to open in Excel, LibreOffice Calc or Google Sheets, or to fill
forms in from a list. Its first row names the fields, and each row below it holds one form's values. LimarePDF
writes two kinds, chosen by the file name's ending:

- **CSV** (`.csv`): values separated by commas.
- **Tab-delimited text** (`.txt`): values separated by tabs.

**Export form data…** writes a form's values as one row under the field names. Checkboxes and radio buttons
hold the names of their states (`Yes`, `Off`), and a list's choices are separated by `|`. The file is written as
Excel reads it, accents and all. A value a spreadsheet would run as a formula, one that starts with `=`, `+`,
`-` or `@`, is written with an apostrophe first, so the spreadsheet shows it as text and runs nothing; a number
such as `-5` stays a number. LimarePDF takes the apostrophe off again when it imports the file.

**Import form data…** reads a spreadsheet saved by LimarePDF, a spreadsheet app or another program. Each column
fills in the field it names, and an empty cell empties its field. A column the form has no field for is named in
the message, unless its cells are empty. A sheet of one row of values fills the form in at once. For a sheet of
several rows, LimarePDF lists them, each shown by its values, and asks which one to fill the form in with: click
one or move with the arrow keys, then **Import** or Enter.

LimarePDF reads spreadsheets saved in Unicode (UTF-8 or UTF-16) or in Windows' Western encoding, as older apps
save them. A sheet's values may be separated by commas, semicolons (as Excel saves CSV where the decimal
separator is a comma) or tabs, whatever its name ends in; LimarePDF tells which from the first row. Rows with no
values at the end are left out. It reads sheets of up to 64 MB, with up to 100,000 rows and 10,001 columns.

### Gather form data

**Gather form data…** (in **Forms and sign > Fill fields ▾**, ☰ > Forms and sign and the command search) puts
the values of many filled-in forms into one spreadsheet, a row for each, to count or sort the answers. It works
with no document open.

1. Choose the filled-in forms: PDFs, or FDF and XFDF files.
2. Choose **New sheet…** and name the sheet, CSV (`.csv`) or tab-delimited text (`.txt`); or choose **Add to a
   sheet…** and pick one gathered before, to add the new forms' rows under its own.

The first column, **File**, names each form's file. A column for each field follows, in the order of the first
form's fields; a field another form has besides is added after them, and the rows above it are left empty
there. Push buttons, signature fields and password fields hold no values to gather.

The forms are read in the background: the status bar counts them and has **Cancel**. The sheet is written once
they have all been read, so cancelling writes nothing. A message then counts the forms gathered and the sheet's
rows, with **Show file** to see it in its folder, and names each file that was left out and why: it isn't a PDF or a
form data file, it can't be read, or it has no form fields. A password-protected form is left out too, as no
password is asked for here; `limarepdf-cli form gather --password` opens such forms ([Forms](cli.md#forms)).
When no form's values were gathered, no sheet is written. A sheet changed by another app while the forms are read
isn't written over: gather them again.

Importing a gathered sheet into a form takes no notice of its File column, unless the form has a field named
File.

## Signature fields

- Clicking an empty signature field puts your fill-and-sign signature in it (see [Fill and sign](fill-and-sign.md)).
- Clicking a digitally signed one shows its signature's details (see [Digital signatures](signatures.md)).
- To sign a field with a digital ID, see [Signing](signatures.md#signing).

## Buttons

A form's buttons do what they were made to do when you click one, or press Space or Enter on one reached with Tab.
A button made to act when it gets the keyboard acts when you click or press it, not when Tab reaches it. Hovering
over a button says what it does, and so does the inspector while the button has the keyboard.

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
run scripts don't work, as LimarePDF doesn't run form JavaScript. A form with a part for Adobe Reader is an
exception: its buttons work through that part's scripts, and those that only open a web address, print, save as,
reset the form or go to a page do that in LimarePDF too (see
[Forms with a part for Adobe Reader](#forms-with-a-part-for-adobe-reader)). Hovering over a button that doesn't
work says so. Tab passes by those buttons, and by buttons that do nothing.

To make a button or change what one does, see [Making forms](making-forms.md#buttons).

## What can't be filled in

- Read-only fields can't be changed, and buttons that only run scripts don't work (see [Buttons](#buttons)).
  Hovering over one says why.
- Forms made only for Adobe Reader (XFA forms) can't be shown or filled in. A notice says so, and LimarePDF shows
  the placeholder page the file contains, often "Please wait...", but lists the answers they hold (see
  [Forms made only for Adobe Reader](#forms-made-only-for-adobe-reader)). Forms with both kinds of field are filled in
  through their ordinary fields, and their part for Adobe Reader gets the answers too (see
  [Forms with a part for Adobe Reader](#forms-with-a-part-for-adobe-reader)).
- Form JavaScript doesn't run. Acrobat's standard formats and checks, totals and short formulas are done without
  it (see [Numbers, dates and checked fields](#numbers-dates-and-checked-fields) and
  [Totals and fields worked out](#totals-and-fields-worked-out)), but checks the form's maker wrote aren't, and a
  field worked out by a longer script isn't worked out: it is outlined in dashes.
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
asks whether to print without them, since they would come out empty on paper. The same goes for a form whose
app filled it in and left the drawing to whichever app opens it next: its fields may still be drawn as they were
before they were filled, so a value LimarePDF can't draw there (those characters, or a value longer than the
field allows) stops Flatten form… too, rather than put the old drawing on the page in its place.

## Forms with a part for Adobe Reader

Many forms made with Adobe's tools, government forms among them, hold the form twice: as ordinary fields, which
LimarePDF and other apps fill in, and as a part only Adobe software uses (an XFA part), with its own copy of the
answers. Adobe Reader shows that part when it opens the file.

When you fill in such a form, LimarePDF writes each answer into the XFA part too, so Adobe Reader shows the same
answers as other apps, and keeps the rest of the part as it was. A date or number field with no format of its own
takes the format and checks of the XFA part's pattern for it, such as a date written `yyyy-mm-dd` (see
[Numbers, dates and checked fields](#numbers-dates-and-checked-fields)), and its answer is written into the part the
way the part keeps dates and numbers. Clear field, Reset form, a reset button and importing form data write into it
the same way.

A field the XFA part's own scripts work out, such as a total, is left to Adobe Reader: it is outlined in dashes, and
hovering over it, or the inspector's **Worked out**, says **By Adobe Reader, with the form's XFA scripts**. Once you
change a value, such a field is emptied if it can't be typed in, and Adobe Reader works it out again when it opens
the form.

The form's buttons work through the XFA part's scripts, which LimarePDF doesn't run. A button whose script does one
thing LimarePDF does, such as opening a web address, printing, Save As, resetting the form or going to a page, does
it here too, the same as any other button. One whose script does more, such as asking before it resets the form or
checking the answers before it prints, works only in Adobe Reader, and hovering over it says so. If you change a
button's properties (see [Buttons](making-forms.md#buttons)), what it does becomes the button's own action, which
other apps follow too.

Some answers can't be written into the XFA part: one for a field the part keeps no answer for, different answers
for two fields the part keeps one answer for, or a date the part keeps in a way of its own. LimarePDF then removes
the XFA part, so it can't show answers that are out of date, and Adobe Reader shows the ordinary fields instead,
with every answer. Changing the fields themselves removes it too (making, moving, deleting or pasting them, a show
or hide button, flattening some), and so does removing scripts with Remove hidden information (see
[Removing hidden information](redaction.md#removing-hidden-information)). The inspector,
while it shows the document, says under **XFA part** whether it is **Kept, for Adobe Reader**, or was removed and
why. Undo puts it back. Once the part is removed, its scripts go with it, so a button that worked only through them
does nothing in any app, and hovering over it says so.

Saving the whole file also takes out the form's Reader usage rights, which Adobe adds to some forms so that older
versions of Adobe Reader can save them filled in. They are a signature over the file as it was, so they no longer
hold once it changes, and Adobe Reader would say the document had been changed and turn off what they allowed.
Acrobat does the same when it saves. A digitally signed document's changes, added after what was signed, leave them
in place.

## Forms made only for Adobe Reader

Some forms are made for Adobe Reader alone (XFA forms): Adobe software builds their pages and fields from a part of
the file only it reads, and the file's own pages are a placeholder, often saying "Please wait...". LimarePDF can't
show such a form or fill it in, and a notice says so. The notice's **Show answers** opens the Form fields view
(**Forms and sign > Form fields**) with the answers the form holds, read only:

<img src="images/xfa-answers.png" width="1000" alt="A site visit request made for Adobe Reader alone, its placeholder page saying Please wait, and the notice saying so with Show answers. The Form fields view beside it says the form was made for Adobe Reader and its answers are shown read only, then lists them, each question small above its answer, under their sections: Visitor (Your name, Pat Example; Organisation, Riverside Field Studies Ce... cut short; Email, pat@example.org) and Visit (Station to visit, Station 7 below the weir; Visit date, 2026-11-12; How many people, 3; I have read the site safety notes, Ticked; We need a parking space, Not ticked; and more below). The inspector says Form, For Adobe Reader alone (XFA), and Answers, 16, read only">

- Each answer is under the part of the form it is in, a table's rows numbered from 1. Above it is its question, as a
  screen reader reads it out in Adobe Reader (the form's spoken words for it, its tooltip or its caption; else its
  name), and below it the answer as the form shows it: a choice's words, **Ticked** or **Not ticked** for a
  checkbox, a date or number in the form's format, dots for a password.
- Hovering over an answer shows the whole question and answer, whether the form works it out, and its name, as
  `limarepdf-cli form list` gives it. Right-click it and choose **Copy answer** to copy it (not a password).
- Answers the form keeps outside its data, which Adobe Reader saves with the form, are listed too, and so are those
  in parts of the form that are hidden: which parts show is up to the form's scripts, which only Adobe software
  runs.
- The inspector, while it shows the document, says how many answers there are. Up to 10,000 are listed, and the
  view says when the form holds more.

The answers can't be changed: the Create fields tools, Import form data and Export form data are greyed. From the
command line, `limarepdf-cli form list` lists them and `limarepdf-cli form export` writes them as JSON (see
[Forms](cli.md#forms)).

## From the command line

`limarepdf-cli form` lists a form's fields, fills them in (one by one, from a JSON file or from form data), exports
their values as form data or JSON, gathers many forms' values into one sheet, resets them and flattens them: see
[Forms](cli.md#forms).

---

[← Checking spelling](spelling.md) · [User guide](README.md) · [Making forms →](making-forms.md)

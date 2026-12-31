[User guide](README.md) › Everyday tasks

# Making forms

Add fields to any document to make a form that people can fill in, in LimarePDF or another PDF app, or add fields
to a form you already have.

## Add a field

1. Choose a kind of field in **Forms and sign > Create fields ▾** (also in ☰ > Forms and sign > Create fields and
   the command search): **Text field**, **Checkbox**, **Radio button**, **Drop-down list**, **List box**,
   **Button** or **Signature field**.
2. Drag a box on the page where the field goes. Or click, for a field of the usual size with its top left corner
   where you clicked: a line of text for a text field or drop-down list, a small square for a checkbox or radio
   button, three lines for a list box, an inch by a third of an inch for a button, and room for a signature.
3. Type the field's name (see below), then put the next field down. The tool stays on until you press Esc or
   choose another tool.

<img src="images/making-forms.png" width="848" alt="The site visit request being made: Forms and sign's Create fields menu open, listing Text field, Checkbox, Radio button, Drop-down list, List box, Button and Signature field, then Detect fields…, with Signature field the tool in use, and Form fields beside it; every field on the page outlined, and a new signature field below Notes selected with its handles; the inspector headed Form field, with Name signature, an empty Description, Required, Read only and Locked unticked, Shown On screen and paper, then its look: Font Helvetica, Size 11 pt, a black Text colour and Border unticked">

New fields are named as Acrobat names them, with the first number no field has: Text1, Checkbox1, Group1 (radio
buttons), Dropdown1, List1, Button1 and Signature1. Text fields, lists and signature fields have no border or
background, a checkbox has a thin black square, a radio button a thin black circle and a button a thin black
border on light grey, labelled Button; text is set in Helvetica, its size fitting the field.

While a field tool or the arrow (Edit > Select) is on, every field is outlined, dashed when the document keeps it
off screen, so you can see the form you are making. The outlines are on screen only: they aren't printed or
saved. Hovering over a field shows its name and kind.

## Detect fields

A form made to be printed has places to fill in but no fields. LimarePDF can find the places and make the fields:

1. Choose **Forms and sign > Create fields ▾ > Detect fields…** (also in ☰ > Forms and sign > Create fields and the
   command search).
2. Choose **This page**, **All pages** or a **Page range**, then **Detect**.

It looks at the pages as they are drawn and makes:

- a text field on each line to write on (drawn, or a run of underscores or dots), in each empty box or table cell,
  under or beside a label in a box, and in light shaded areas. A box taller than about two lines gets a field of
  several lines, and so do lines one under another with nothing else on their rows;
- a Character boxes field over a row of small boxes, or ticks along a line, one character in each;
- a checkbox on each tick box, square or round, drawn or typed (☐);
- a signature field where the label says Signature.

Each field is named from its label: the words at the top left of its box, else beside it on its line, else under or
above it. Colons, dots leading to it, periods and an item number in front are taken out, and a long label is cut at
a word near 40 characters. The whole label is the field's Description. A name already used gets the next number,
as Duplicate gives (Date, Date2), and a field without a label is named by its kind (Text1, Checkbox1). Places with
text in them, places a field already covers and places for office use are left alone.

While it runs, the status bar says how many pages are done, with **Cancel**: cancelled, nothing changes. Then the
arrow is on, the Form fields view lists the fields in tab order, and a message says how many of each kind were
made. They are made in one step: Undo takes them all away.

<img src="images/making-forms-detect.png" width="780" alt="The site visit request as printed, without fields, after Detect fields: the Form fields view lists Your name, Organisation, Email, Station, Visit date and Visitors (text fields), the three tick boxes as checkboxes named from their labels, and Notes, a text field of several lines; on the page each new field is outlined on its line or box and numbered in tab order">

Check the fields: a place may be missed, or a field made where none is wanted. On 61 real forms with their fields
taken off, it found 86% of the places their makers had put fields where the page draws a line, a box or shading,
and 81% of the fields it made were where theirs were.

### Scans

A scanned form has no text to name the fields from, so its text is recognised first, as **Recognise text** reads
it, in the language chosen there ([Scans and OCR](scanning-and-ocr.md#recognising-text-ocr)). While it runs the
status bar says how many pages are read, then how many are looked at, and **Cancel** still changes nothing. The
text is added in the same step as the fields, so Undo takes both away, and the message says how many words were
read. A scan whose text is recognised already is read as it is. If the language chosen needs a language file that
isn't added, nothing is detected: a note says why, and the Recognise text (OCR) tool shows, which says how to add
it.

A scan tilted a little is looked at straightened, and each field is made level, on the middle of its place, so on
a tilted page a long field is a little off its line towards its ends. A page tilted 2° or more is named in the
message, with how to straighten it: undo, optimise it with **Straighten tilted pages** on (**Pages > Optimise**),
then detect fields again. Optimise doesn't straighten a page with text on it, so if the scan's text was recognised
before, remove it first (**Remove recognised text** in the Recognise text (OCR) tool).

On the same 61 forms printed as scans, tilted 0.3–1.5° and specked with dust, it found 80% of the drawn places
scanned in greyscale at 200 dpi, and 81% of the fields it made were where their makers' were; in black and white at
300 dpi, 76% and 81%. Black and white loses light shading, and the fields in it.

## Set a field's properties

A new field is selected, and the inspector at the right is headed **Form field**, with its name selected in the
**Name** box, so what you type replaces it. Select any field with the arrow or a field tool to see and change its
properties there:

- **Name**: what the field's value is saved under, and what `limarepdf-cli form fill --set` and other apps use.
  A name with periods, such as `address.city`, puts the field under the one named before the last period
  (`address`), as other PDF apps read such names. A radio button's name is its group's.
- **Description**: what the field asks for, said by screen readers and shown on hover in many apps.
- **Required**, **Read only** (it can't be filled in) and **Locked** ([Lock a field](#lock-a-field)).
- **Shown**: on screen and paper, on screen only, on paper only, or hidden.
- The default, which Reset form puts back: a text field's **Default value**, a checkbox's **Ticked by default**, a
  radio button's **Chosen by default**, or a list's **Default** option.
- **Look**: the font (Helvetica, Times or Courier) or, for a checkbox or radio button, its mark (check, circle,
  cross, diamond, square or star); the size, or **Auto** to fit the field; the text, mark or label colour; a
  **Border**, its colour, width and style (solid, dashed, bevelled, inset or underline); a **Background** colour;
  and the alignment of text (a button's label is always centred).
- What its kind has of its own: a text field's **Several lines**, **Password**, **Check spelling** (words spelt
  wrongly marked as they are typed; never a password's), **Scroll long text** (unticked, the field takes no more
  than it shows), **Character limit** and **Character boxes** (one character in each of as many boxes as the limit,
  for one line that isn't a password); a checkbox's **Value when ticked**; a radio button's **Choice**, the value
  its group takes when it is chosen; a drop-down list's or list box's **Options**, each a text shown and a value
  saved (while they are the same, the value follows the text as you type), added with **Add option** and moved or
  deleted with the buttons beside its value, then **Typing allowed** and **Check spelling** (a drop-down list; what
  is typed in it) or **Several choices** (a list box); a button's **Label** and **Actions**
  ([Buttons](#buttons)); and a signature field's **When signed, lock**, what signing it locks, as Acrobat's Signed
  tab has it: **Nothing**, **Every field**, **Only the fields ticked** or **All but the fields ticked** (the field
  itself isn't among them). A signature field it locks can't be signed after it, which the inspector says. A lock
  set in another app that also limits what may change after signing is kept as you change the fields, and said;
  Nothing takes it away. A new text field or drop-down list checks spelling and a new text field scrolls, as in
  Acrobat.
- A text field's **Format**, **Calculate** and **Check** ([Formats, calculations and
  checks](#formats-calculations-and-checks)).

Under them are the field's kind and page, and Delete.

<img src="images/making-forms-properties.png" width="205" alt="The inspector headed Form field for the site visit request's station drop-down list, scrolled to Shown On screen and paper and Default None, then its look (Font Helvetica, Size 11 pt with Auto unticked, a black Text colour, Border and Background unticked, Alignment Left) and its first options, Station 1 and Station 2 (above the weir): each its text, then its value beside buttons to move it up or down and to delete it">

Each change is one undo step, kept as you finish it: what you type when you press Enter, click elsewhere or use a
command, and a tick, a choice in a list or a colour at once. A change the field can't take, such as a name another
field has or two options with one value, is refused with a message, and the inspector shows the field as it is
again. A font the form names other than those three is shown by its name, and kept unless you choose another.

## Formats, calculations and checks

A text field's inspector ends with what Acrobat's Format, Calculate and Validate settings give it, each a list
with what it takes under it:

- **Format**: **None**; **Number**, with its **Decimals**, its **Separators** (`1,234.56`, `1.234,56` and others),
  a **Currency** placed before or after the number, with a space or without, and numbers below zero in brackets,
  in red or both; **Percentage**, with its decimals, separators and the % sign before the number or after it;
  **Date** or **Time**, in a format chosen (`yyyy-mm-dd`, `d-mmm-yyyy`, `h:MM tt` and others) or typed, such as
  `dd/mm/yyyy`; or **Special**: a ZIP code, ZIP + 4, a phone number or a social security number. An example says
  how the field shows a value, such as **Shown as $ 1,234.50**.
- **Calculate**: **None**; the **Sum**, **Product**, **Average**, **Smallest** or **Largest of fields**, the
  fields ticked in the list under it; or a **Formula** in Acrobat's simplified field notation: fields by name,
  numbers, `+ - * /` and brackets, such as `Line1 + Line2 - Line3` or `(Subtotal - Discount) * 0.13`. In a
  formula, a space, a period or another sign in a field's name is written after a backslash: `Line\ 1`,
  `Text1\.0`. Choosing Formula after ticking fields starts one adding them up. A long formula runs on to as many
  lines as it takes.
- **Check**: **None**, or **A number in a range**: **At least** one number, **At most** another, or both.

Each change is one undo step, kept as you make it, as other properties are. A calculation waits until it can be
kept: until a field is ticked, or until you leave the formula's box, or press Enter in it, with one LimarePDF can
read, naming the form's fields. Until then a note under it says why, such as **There is no field named "Total".**
A range waits until it has an end and its smallest number isn't more than its largest. A field can't be worked out
from itself, nor from fields worked out from it, in a loop: such a calculation is refused with a message.

A field given a calculation is worked out at once, in the same step, and again whenever a field it reads changes
([Totals and fields worked out](forms.md#totals-and-fields-worked-out)); the form's order of calculations is set
so that each field is worked out after those it reads. A format and a check are done as the form is filled in
([Numbers, dates and checked fields](forms.md#numbers-dates-and-checked-fields)).

They are written as Acrobat writes them, with its standard scripts and a formula in its notation, so Acrobat and
other PDF apps show, check and work them out the same, and Acrobat's own Format, Calculate and Validate tabs show
them as chosen. A script of the field's own, which LimarePDF doesn't make, is shown as **Its own script** and kept
as it is until you choose something else.

## Use a field's look for new fields

Right-click a field for **Use this look for new fields**: from then on, new fields of its kind are made with its
font, size, colours, border and alignment (a checkbox's or radio button's mark), until you choose another field of
that kind. The look is kept for the next time you open LimarePDF.

## Radio buttons

Radio buttons put down one after another are one group, in which choosing one clears the others: while a radio
button is selected, the next one joins its group as its next choice (Choice1, Choice2 and so on). Press Esc to let
go of the selected button, then put down the first button of a new group; Esc again leaves the tool.

Naming a group's only button names the group. A button given another group's name joins that group, and a button
of several given a new name starts a group of its own.

## Buttons

A button does something when it is clicked, in LimarePDF and in other PDF apps: reset the form, go to a page,
print and so on. Besides its name and look, the inspector shows the button's **Label**, the text on it, and its
**Actions**, what a click does, in order. **Add action ▾** adds one:

- **Reset the form**: the whole form, only the fields ticked, or all but the fields ticked.
- **Go to a page**: the page chosen (the next one at first).
- **Open a web address**: a web or email address, written in full when you leave the box, as a link's is
  (`example.org` becomes `https://example.org`).
- **Print** and **Save as a new file**: they open those dialogs.
- **Show or hide fields**: hide or show the fields ticked, as a form does to show a part only when it is needed.
- **Fill in from a data file**: the name of a form data file (FDF or XFDF) beside the PDF, or nothing, for the
  file to be asked for when the button is pressed.

The buttons under each action move it up or down or delete it. A click with the arrow or a field tool selects the
button; to press it, fill in the form (see [Buttons](forms.md#buttons)). Its font, size, label colour, border and
background are set in its look, and it looks darker while it is pressed.

<img src="images/making-forms-button.png" width="670" alt="The site visit request with a new button below Notes, selected with its handles: Start over in black on light grey, in a thin black border; the inspector headed Form field, scrolled to the end of the button's look (Border style Solid, Background ticked, light grey), then Label Start over and its Actions: 1. Resets the form, with The whole form chosen, and 2. Goes to page 2, with Page 2, each with buttons to move it up or down and to delete it, then Add action, the button's kind and page, and Delete">

The actions are written as every PDF app reads them. A button from another app keeps what it does: an action
LimarePDF doesn't make, such as a script or sending the form, is listed as it is and can be moved or deleted. A
button showing a picture keeps its picture, look and label, and its actions can still be changed. A button of a form
with a part for Adobe Reader lists what its script there does when LimarePDF does it too (see
[Forms with a part for Adobe Reader](forms.md#forms-with-a-part-for-adobe-reader)); changing the button writes that
as its own action, as changing the form's fields removes that part.

## Move, resize and delete

With the arrow or a field tool on:

- **Click** a field to select it, rather than what is under it on the page. With the arrow, a comment over a field
  is selected first.
- **Drag** a field to move it, or one of its handles to resize it. It snaps to the page's and other objects' and
  fields' edges and middles, as objects do ([Line up objects](content-editing.md#line-up-objects)), and to the grid
  and guides ([Rulers, grid and guides](content-editing.md#rulers-grid-and-guides)); hold **Alt** (Option on a
  Mac) to place it freely.
- **The arrow keys** move it by 1 point, 10 with Shift.
- **Delete** removes it.
- **Esc** lets go of it, keeping what you typed in the inspector.

Each change is one undo step, and Undo after putting a field down takes the field away.

The read tool still fills in fields, as does a Ctrl+click (⌘ on a Mac) with another tool on ([Filling in
forms](forms.md)).

## Select several fields

With the arrow or a field tool on, hold **Shift** and click fields to add them to the selection; Shift+click one
again to take it out. A click without Shift selects one alone. With the arrow you can also drag a rectangle from an
empty part of the page: the fields wholly inside it are selected, or with Shift added to those selected. A
rectangle round fields and other things selects only the fields: fields aren't selected together with the page's
text, pictures and shapes. Fields are selected on one page at a time.

Each selected field is framed, and marked in the Form fields view. The last one you clicked has handles (after a
rectangle, the one nearest its top left), and it alone is resized by them. Drag any of the selected fields, or use
the arrow keys, to move them together; Delete removes them all. Each change is one undo step. Right-click one of
them for the menu for them all: that one then has the handles. The inspector is headed with how many there are,
says what kinds they are, and has Delete.

The inspector also shows what the selected fields share: **Required**, **Read only**, **Locked**, **Check spelling**
(that of the text fields and drop-down lists), **Scroll long text** (the text fields'), **Shown** and their look
(the mark of checkboxes and radio buttons, the font of the fields holding text, the size, the colours, the border,
the background and the alignment). Where they differ it says **Mixed**, and a tick is half ticked. A change
there is made to all of them at once, in one undo step, each field keeping what it doesn't share: choosing a font
changes the text fields, not the checkboxes. A name, a description, a default and what a kind has of its own are
set one field at a time.

<img src="images/making-forms-several.png" width="1000" alt="The site visit request with three fields selected: date clicked in the Form fields view, then visitors and the safety checkbox Shift+clicked on the page; the three are marked in the view and framed on the page, the checkbox with handles; the inspector headed 3 form fields, with Required, Read only and Locked unticked, Check spelling and Scroll long text ticked (the text fields'), Shown On screen and paper, then their look: Mark Check, Font Helvetica, Size with Auto half ticked and Mixed (the text fields are 11 pt, the checkbox sized to fit), a black Text colour, Border and Background unticked and Alignment Left; then Fields 2 text fields, 1 checkbox">

If one of them is locked or digitally signed, none of them moves or is deleted: it shows its lock, and the
inspector says which it is. Its controls are greyed but Locked, which unlocks them all; a signed field greys
them all.

## Line fields up and size them

**Edit > Align objects ▾** lines up the selected fields or spaces them out, as it does objects ([Line up
objects](content-editing.md#line-up-objects)): two or more fields line up with each other, by the box round them
all, and one on its own with the page; **Distribute horizontally** and **Distribute vertically** space out three
or more. For fields the menu also has:

- **Same width**, which makes the selected fields as wide as the one with handles.
- **Same height**, which makes them as tall as it.
- **Same size**, which gives them both its width and its height.

Each field keeps its top left corner. To size them like another of the selected fields, right-click that one: it
then has the handles. These three are for two or more fields: with objects or a single field selected they are
greyed, and say "Select two or more form fields first."

The same commands are in ☰ > Edit > Align objects, in the command search (Ctrl+Shift+P: type "align", "distribute"
or "same") and in an **Align objects** submenu when you right-click the selected fields. Each is one undo step.
While one of the fields is locked or digitally signed they are greyed, and say "Select form fields that aren't
locked or signed first."

## Duplicate and copy fields

**Duplicate** (Ctrl+D, ⌘D on a Mac; also in the fields' right-click menu and ☰ > Edit) puts a copy of each
selected field 10 points right of and below it. **Copy** (Ctrl+C) and **Cut** (Ctrl+X) keep the selected fields
to paste, and **Paste** (Ctrl+V) puts copies on the page in view, or on the page of the fields still selected
while some of it shows, scrolling to them if they are out of sight: on another page, or in another document,
first where they were, then 10 points further right and down each time; on the page they came from, 10 points on
from the first. Fields cut and pasted on their page go back where they were. The copies are selected, and each Cut,
Paste or Duplicate is one undo step.

Each copy is a field of its own, filled in apart from the field copied:

- It is named with the number after its field's: a copy of Text1 is Text2, or the first number no field has.
  "Phone 1" gives "Phone 2", and a name without a number at its end gets 2 ("Email2"). A field cut and pasted
  keeps its name.
- A radio group copied whole is a new group (a copy of Group1 is Group2) with the same choices. One button of a
  group copied on its own joins that group as a new choice.
- It keeps the field's look, properties and scripts, and starts at its default value. It isn't locked, and a copy
  of a digitally signed signature field is empty, ready to sign. A copy of a field the form works out, such as a
  total, is worked out too, from the same fields
  ([Totals and fields worked out](forms.md#totals-and-fields-worked-out)).

The system clipboard gets the fields' names, for other apps, and what you copy next, in LimarePDF or another app,
replaces the fields, as it does pages. Locked and signed fields can be copied and duplicated, but not cut. Fields can't be pasted into a form
made for Adobe Reader (an XFA form).

### Copy fields to other pages

**Copy fields to other pages…** (in the fields' right-click menu, ☰ > Forms and sign and the command search) puts
the selected fields on other pages, each where it is on its own page: as far from the top left. On a smaller page
they move together just enough to stay on it, and on a turned page they stay upright. Choose:

- **All other pages**, or a **Page range** such as `2-5, 8`. The fields' own page is passed over.
- **The same field on each page**: one field, so what is typed or chosen on one page shows on all of them, as a
  name or a date repeated at the top of each page. This is chosen the first time.
- **Separate fields, each filled in on its own**: copies named with the next numbers, as Duplicate names them
  (Date, Date2, Date3…).

<img src="images/making-forms-copy-pages.png" width="492" alt="The Copy fields to other pages window for the site visit request's date field: Pages, with All other pages chosen and Page range; Copies, with The same field on each page chosen and Separate fields, each filled in on its own; then Copy and Cancel">

The choice you made last is chosen the next time. A signature field is copied as separate fields only, as each
signature is made in one place; the window says so. The copies are made in one undo step. A locked or signed field
can't be made the same field on other pages, but separate copies of it can be made.

Select a field that has copies and the inspector says how many there are and on which pages ("Copies: 3, on pages
1, 2 and 5"). Its properties are the whole field's: renaming it renames every copy. **Make this one separate**
makes the copy selected a field of its own, with the next free name, keeping what it shows. A radio button's
copies are the buttons of its group with the same choice; made separate, the button becomes a new choice of its
group.

## Lock a field

Right-click a field for **Cut**, **Copy**, **Paste** and **Duplicate**, **Lock field**, **Use this look for new
fields**, **Align objects** and **Delete the selection**. A locked field is framed with a lock and no handles: it can't be moved, resized, changed or deleted
until you right-click it for **Unlock field** or untick **Locked** in the inspector, where its other properties are
greyed. The lock is kept in the file, for other PDF editors that respect it. A digitally signed signature field
stays put the same way, its properties all greyed, as changing it would break the signature.

## The order of the fields

**Forms and sign > Form fields** (also in ☰ > Forms and sign, the command search and the strip at the left) opens
the Form fields view in the side panel: the form's fields under their pages, each page's in the order Tab goes
through them while the form is filled in. While the view is open, the fields are outlined and numbered on the pages
in that order. For a form made for Adobe Reader alone it lists the form's answers instead, read only ([Forms made
only for Adobe Reader](forms.md#forms-made-only-for-adobe-reader)).

- **Click** a field to select it and bring it into view, scrolling only as far as needed (not at all when it is
  already in view). The fields selected are marked.
- **Drag** a field up or down to change its place in its page's order.
- **Order by rows** puts every page's fields in rows, left to right, the rows top to bottom; **Order by columns**
  in columns, top to bottom, the columns left to right.

<img src="images/making-forms-order.png" width="780" alt="The Form fields view in the side panel beside the site visit request: Order by rows and Order by columns, then Page 1's fields in tab order, each numbered with its name and kind: name, organisation and email (text fields), station (a drop-down list), date and visitors (text fields), the checkboxes safety, parking and samples, and notes (a text field of several lines); on the page each field outlined, its number at its top left corner">

Each change is one undo step, and the order is kept in the file, for other apps too. Until you set one, a form's
order is its own: by rows or columns when it asks for them, else the order its fields were made in.

## What can't be made yet

- A button can't be given a picture, and a button's picture can't be taken away.
- Text is set in Helvetica, Times or Courier: other fonts can't be chosen.
- A format, a calculation and a check are those Acrobat offers: scripts of your own can't be written, and they are
  set for one text field at a time, not for several selected.
- Fields can't be added to forms made for Adobe Reader (XFA forms): the Create fields tools are greyed, and
  hovering over one says why. A form with ordinary fields as well as a part for Adobe Reader (an XFA part) loses
  that part once its fields are changed, as it would no longer match them (see
  [Forms with a part for Adobe Reader](forms.md#forms-with-a-part-for-adobe-reader)).
- Detect fields makes text fields, checkboxes and signature fields: drop-down lists, list boxes, radio buttons and
  buttons are made with their tools. It is made for forms printed by a computer, as they are or scanned: a form
  written by hand, a photo of a form or a faint copy may have places missed or found where there are none, and
  words misread in a scan name their fields wrongly.

---

[← Filling in forms](forms.md) · [User guide](README.md) · [Fill and sign →](fill-and-sign.md)

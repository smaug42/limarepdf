[User guide](README.md) › Everyday tasks

# Making forms

Add fields to any document to make a form that people can fill in, in LimarePDF or another PDF app, or add fields
to a form you already have.

## Add a field

1. Choose a kind of field in **Forms and sign > Create fields ▾** (also in ☰ > Forms and sign > Create fields and
   the command search): **Text field**, **Checkbox**, **Radio button**, **Drop-down list**, **List box** or
   **Signature field**.
2. Drag a box on the page where the field goes. Or click, for a field of the usual size with its top left corner
   where you clicked: a line of text for a text field or drop-down list, a small square for a checkbox or radio
   button, three lines for a list box, and room for a signature.
3. Type the field's name (see below), then put the next field down. The tool stays on until you press Esc or
   choose another tool.

<img src="images/making-forms.png" width="848" alt="The site visit request being made: Forms and sign's Create fields menu open, listing Text field, Checkbox, Radio button, Drop-down list, List box and Signature field, with Signature field the tool in use; every field on the page outlined, and a new signature field below Notes selected with its handles; the inspector headed Form field, with Name signature, Kind Signature field, Page 1 and Delete">

New fields are named as Acrobat names them, with the first number no field has: Text1, Checkbox1, Group1 (radio
buttons), Dropdown1, List1 and Signature1. Text fields, lists and signature fields have no border or background,
a checkbox has a thin black square and a radio button a thin black circle; text is set in Helvetica, its size
fitting the field.

While a field tool or the arrow (Edit > Select) is on, every field is outlined, dashed when the document keeps it
off screen, so you can see the form you are making. The outlines are on screen only: they aren't printed or
saved. Hovering over a field shows its name and kind.

## Name a field

A new field is selected, and the inspector at the right is headed **Form field**, with its name selected in the
**Name** box, so what you type replaces it. Press Enter, click elsewhere or put the next field down to keep the
name; each new name is one undo step. Under the name are the field's kind and page.

The name is what the field's value is saved under, and what `limarepdf-cli form fill --set` and other apps use.
A name another field has is refused, with a message, and the box shows the field's own name again. A name with
periods, such as `address.city`, puts the field under the one named before the last period (`address`), as other
PDF apps read such names.

## Radio buttons

Radio buttons put down one after another are one group, in which choosing one clears the others: while a radio
button is selected, the next one joins its group as its next choice (Choice1, Choice2 and so on). Press Esc to let
go of the selected button, then put down the first button of a new group; Esc again leaves the tool.

Naming a group's only button names the group. A button given another group's name joins that group, and a button
of several given a new name starts a group of its own.

## Move, resize and delete

With the arrow or a field tool on:

- **Click** a field to select it, rather than what is under it on the page. With the arrow, a comment over a field
  is selected first.
- **Drag** a field to move it, or one of its handles to resize it. It snaps to the page's and other objects' and
  fields' edges and middles, as objects do ([Line up objects](content-editing.md#line-up-objects)); hold **Alt**
  (Option on a Mac) to place it freely.
- **The arrow keys** move it by 1 point, 10 with Shift.
- **Delete** removes it.
- **Esc** lets go of it, keeping the name you typed.

Each change is one undo step, and Undo after putting a field down takes the field away.

The read tool still fills in fields, as does a Ctrl+click (⌘ on a Mac) with another tool on ([Filling in
forms](forms.md)).

## Lock a field

Right-click a field for **Lock field** and **Delete the selection**. A locked field is framed with a lock and no
handles: it can't be moved, resized, renamed or deleted until you right-click it for **Unlock field**. The lock is
kept in the file, for other PDF editors that respect it. A digitally signed signature field stays put the same
way, as changing it would break the signature.

## What can't be made yet

- Only a field's name can be set in the app. The other properties (a list's options, required, read-only, the
  default value, the font, colours and border, the description) and the order Tab goes through the fields can't
  be set yet; a new drop-down list or list box has no options.
- Fields can't be added to forms made for Adobe Reader (XFA forms): the Create fields tools are greyed, and
  hovering over one says why.

---

[← Filling in forms](forms.md) · [User guide](README.md) · [Fill and sign →](fill-and-sign.md)

[User guide](README.md) › Everyday tasks

# Comments and markup

Highlight text, add notes, text boxes, shapes and drawings, and answer other people's comments. All of these are
annotations: other PDF readers show them and list them as comments, and they can be changed or removed later, here
or in another app. To make them part of the pages for good, [flatten](#flatten-comments-into-the-pages) them.

## Highlight text

1. Select text with the read tool (the text cursor).
2. Click **Review > Highlight**, or **Highlight** on the small toolbar above it, or right-click > Highlight, or press
   Ctrl+Shift+H.

**Review > Highlight ▾**, the small arrow next to Highlight on the toolbar, or right-click > Other marks and
colours, has:

- Underline comment, Strike-out comment and Squiggly underline.
- The highlight colour (yellow, green, blue, pink, orange) and the line colour (red, blue, green, black). The
  colours chosen are remembered between runs.

Like a highlight, these marks are comments over the text: the text itself isn't changed. To underline the words
themselves or strike through them, see
[Style words you select while reading](content-editing.md#style-words-you-select-while-reading).

A selection across pages gets one highlight on each page, all in one undo step.

## Add a note or a text box

**Review** in the command band holds the commenting tools: **Note**, **Text box** (its ▾ has callouts), **Draw**
(the pen; its ▾ has rectangles, ellipses, polygons, clouds, lines and polylines), **Stamp** and **Attach file**
([Attach a file](#attach-a-file); also in ☰ > Review).

**A note** (a sticky note with a comment):

1. Pick **Review > Note**, and click on the page.
2. Type your comment in the box that opens beside the note.
3. Click on the page outside it, or press Esc or Ctrl+Enter, to keep it. That click doesn't put down another note.

**A text box** (text shown on the page):

1. Pick **Review > Text box**, then drag a box on the page, or click for a default size.
2. Type straight onto the page. Enter starts a new line.
3. Click outside the box, or press Esc or Ctrl+Enter, to finish.

**A callout** (a text box with a line to what it is about, as in Acrobat):

1. Pick **Review > Text box ▾ > Add a callout** (or ☰ > Review > Add a callout), then click where the line points.
2. Drag the box, or click for a default size. A line runs from the point to the box's nearest side, bent once, with
   an open arrowhead at the point.
3. Type, and finish as for a text box.

Esc before the box is down drops the point, and the next click puts down a new one. A box dragged before the point
is down makes nothing, and LimarePDF says to click the point first.

<img src="images/callouts-and-turned-shapes.png" width="815" alt="A report page with a callout whose line, bent once, points with an open arrowhead at the last word of the first paragraph from a box in the margin that says Check these figures, and a yellow rectangle turned 30° below the box, beside the second paragraph; the rectangle is selected, its eight square handles along its own turned sides and the turn handle above it, and the inspector at the right shows its Outline, Fill and Cloudy border">

Before you start, or while you type, the inspector sets the note's colour, or the text box's or callout's text size
and colour, its background (none at first) and its border, and a callout's **Arrowhead**. When you finish, the read
tool comes back with the new note, text box or callout selected, so you can move it straight away.

More about notes and text boxes:

- With nothing typed, no note or text box is added. While you type, Ctrl+Z and Ctrl+Y undo and redo the typing;
  once it is kept, Ctrl+Z takes the whole note or text box back. Finishing by choosing another tool keeps that
  tool.
- While you type a note, the colour in the inspector changes the note's colour: clicks in the inspector and its
  colour picker leave the note open, and Esc, or a click that closes the picker, closes only the picker. While you
  type a new text box, the inspector changes its text size and colour, background and border the same way, the box
  showing the size you pick, and the keyboard comes back to it. The same
  goes for a note or text box already on the page that you double-click to type in: the inspector changes it
  while it stays open, and the keyboard comes back to it. Its text is typed on the page only, so the inspector's
  own Comment or Text box is hidden meanwhile; the inspector's Delete removes it, with what you typed. Only a click
  on the page outside it closes it.
- Leave a note open to change it in the inspector and come back: Ctrl+Z still undoes what you typed in it. A new
  note or text box starts with nothing to undo.
- Notes show at the same size on screen whatever the zoom, in the note's colour and shaped like its icon: one of
  the seven standard ones (Comment, which LimarePDF's notes use, Key, Note, Help, New paragraph, Paragraph and
  Insert), or Note for any other. Printed, they keep their own drawing, or LimarePDF's, 20 points across. Hovering
  over a note shows its comment.
- Text boxes use Helvetica, and for Polish, Czech, Vietnamese, Greek, Cyrillic and other characters it lacks, its
  Liberation Sans face; Chinese, Japanese, Korean and single emoji go in an installed font that has them, a word
  at a time, as in Add text, the inspector naming those words. Each is embedded in the file. Hebrew, Arabic and
  other right-to-left or shaped scripts, emoji made of several characters (flags, skin tones, joined emoji) and
  characters no installed font has can't be typed or pasted, on the page or in the inspector, and a note at the
  caret says so ([details](content-editing.md#add-text)). A note's comment takes any character, emoji included.
- A text box wraps its lines as you type where they are written in the PDF, inside its border and margin. One
  made by another app is typed in where its text is written: inside its own inner margins (a callout's box) and
  cloudy border, at the size its style gives. One whose text runs up or down the page as it is shown is typed in
  upright, over the middle of the box, and turns back with the box when you finish.
- **Edit > Paragraph**'s alignments (or Ctrl+L, Ctrl+E, Ctrl+R) align a text box's lines left, centred or right,
  while you type in it or with it selected, as one change Undo takes back ([Align
  text](content-editing.md#align-text)). A PDF text box can't keep justified text, so Justify is greyed. A new
  text box takes the alignment the last one had, and its lines show aligned as you type, as they are written.
- When you finish a text box, it grows downward to fit its text inside its margins and cloudy border, keeping its
  width. It stops at the bottom of the page, and never shrinks (resize it by dragging its handles).
- The Text box and Callout tools can be kept on to add several in a row (see [Keep tool
  active](gui.md#keep-tool-active)), each callout from a new point. The Note tool can't, so after each note the read
  tool is back to select, move or open notes.

## Draw shapes, lines and freehand

**Review > Draw** turns on the pen, and **Review > Draw ▾** has the rectangle, ellipse, polygon, cloud, line and
polyline tools too.

<img src="images/polygons-and-clouds.png" width="815" alt="A report page with a cloud of bumps drawn round its second paragraph, a yellow triangle outlined in black beside the paragraphs, and a polyline of three sides below them ending in an arrowhead that points at the triangle; the triangle is selected, with a round handle on each corner, the eight square handles of its box, the turn handle above it and its floating toolbar, and the inspector at the right shows its Outline, Fill and Cloudy border">

- **Rectangle, ellipse, line:** drag on the page, or click for a default size. A press held still and let go is a
  click, however long you hold it. Shift keeps to squares, circles, and lines at multiples of 45°. Before you start,
  the inspector sets the outline (or line) colour and width, the fill of rectangles and ellipses (off until you turn
  it on), and an arrowhead at the end of a line.
- **Polygon, polyline:** click for each corner, as in Acrobat; the shape so far shows, with the side to the pointer.
  Double-click to put down the last corner and finish, or press Enter; a click on a polygon's first corner closes
  it too. Backspace takes back the last corner, Esc drops the shape, and Shift keeps a side at a multiple of 45°.
  A polygon needs three corners and a polyline two: with fewer, nothing is made, and LimarePDF says so. A polyline
  is open, its last point not joined to its first, and can have an arrowhead at its end. A shape is drawn on one
  page: while it is under way, clicks on other pages put down nothing.
- **Cloud:** a polygon with a cloudy border, as reviewers draw round something that changed. Drag a box round it
  for a rectangular cloud (Shift keeps a square), or click its corners as for a polygon; once the first corner is
  down, a drag puts a corner where you let go.
- The polygon and cloud tools take the rectangle's options (outline colour and width, fill), the polyline tool the
  line's (colour, width, arrowhead). A shape keeps an outline or a fill: with the fill off, Outline can't be
  unticked, and with Outline off, Fill can't; a line's colour can't be taken away.
- **Pen:** drag to draw; a click makes a dot. Strokes started within 1.5 seconds of the last one, on the same page,
  join the same drawing, so a word, or a circle with a tick, is one annotation. Each stroke is still its own undo
  step. The inspector sets the pen's colour and width. The pen stays on until you press Esc or pick another tool,
  since a drawing takes several strokes; Esc during a stroke drops only that stroke, and the pen stays. Points closer together than about a third of a point to the line drawn
  are dropped, which keeps files small.
- **Draw on page (permanent):** with this switched on in the inspector, the rectangle, ellipse and line tools draw
  into the page content instead, as part of the page rather than as comments. Those shapes are selected with the
  arrow as page objects (see [Editing text and pictures](content-editing.md)). Polygons, clouds and polylines are
  always comments.

Stamps (Approved, Draft, your own wording or a picture) are **Review > Stamp**: see
[Stamps](headers-footers-watermarks.md#stamps).

## Attach a file

**Review > Attach file** (or ☰ > Review > Attach file) attaches a file to a page, as Acrobat's Attach File does:
click where it goes, then choose the file. The document keeps the file, shown on the page as a push pin in the
colour the inspector sets for the tool, with the file's name as its description, and the read tool comes back with
it selected. One step undoes it. A file up to 256 MB can be attached; a larger one is refused before it is read.

With an attachment selected, the inspector shows its file's name and size, and sets its **Icon** (Push pin,
Paperclip, Graph or Tag), colour, opacity and **Description**, each change one step to undo.

**Open file** opens the attached file: in the inspector, on the attachment's right-click menu (on the page or on its
card), in ☰ > Review, or with a double-click on its icon.

- A PDF opens in a tab of its own, as a new document with no file yet: Save asks where to save it.
- Programs and scripts (.exe, .bat, .sh, .js and the like) and files with no type are never opened, as they could
  harm your computer: Open file is greyed, saying why, and a double-click on the icon says it too. Save them
  instead.
- Any other file opens with the app your system has for its type, after a warning, every time: "Files attached to
  a document can harm your computer. Open it only if you trust who sent it." It is written, read-only, into a folder
  of LimarePDF's own in your system's temporary folder, which goes when LimarePDF closes (or at its next start, if
  it stopped without closing). On Windows it is marked as come from the internet, as a download is, so the app
  that opens it takes the same care.

**Save file…** (in the same places) saves the attached file where you choose. Neither changes the document. An
attachment that only names a file elsewhere, without holding it, shows the name and is never opened or saved: the
inspector says the document doesn't hold the file, Open file and Save file… are greyed saying so, and a
double-click on its icon says it.

## Change, move or delete a comment

Click a highlight, note, shape or any other annotation with the read tool to select it. (With another tool on,
Ctrl+click it.) It is outlined, and the inspector shows who made it and when, its
[status and your tick](#set-a-comments-status-or-tick-it), with its colour, opacity and comment, and for a shape
its width, fill, cloudy border and arrowhead, for a text box its text, size, colours, background and border, and for
a callout those and its arrowhead.

- **Change it** in the inspector. Changes are kept as you make them, each one a step to undo; a comment being typed
  is kept when you leave its box.
- **Change its text:** double-click a note or text box, and type on the page as when you added it. (A double-click
  on a file attachment opens its file.)
- **Move it** by dragging it, or with the arrow keys (1 point at a time, or 10 with Shift). **Resize it** by
  dragging a handle.
- **Delete it** with Delete or Backspace. Esc lets it go.

Some things to know:

- Notes keep their size, and highlights and other text markup stay on their text, so neither can be resized, and
  markup can't be moved. Annotations the file locks can't be moved or deleted.
- When a document's comments are too many or too long to read (more than 16,777,216 steps of their text and
  points), those past that say "Too large to show" in the Comments view, the inspector and when you hover over
  them. They can be selected, moved and deleted, but not changed or typed in.
- A drawing, line or shape with more than 100,000 points can't be changed, moved or turned, nor a drawing given
  another stroke past that: LimarePDF says it is too complex and leaves it as it was, rather than keep only part of
  it.
- A drag that starts on a highlight still selects the text under it. Hovering over a mark shows its comment.
- Lines, polylines and drawings are picked by clicking near their strokes, not anywhere in their box. A polygon or
  cloud is picked by a click inside it or near its border.
- A selected line has a round handle on each end instead of a box: drag either end to turn the line, or to point
  an arrow somewhere else (Shift keeps it at a multiple of 45° from the other end). Drag the line itself to move
  it.
- A selected polygon, cloud or polyline has a round handle on each corner: drag one to move that corner alone
  (Shift keeps the side from the corner before it at a multiple of 45°). The eight square handles of its box
  stretch the whole shape; where a corner's handle sits on one of them, the corner's handle is the one dragged.
  Right-click a side and choose **Add point** to put a corner there, or right-click a corner and choose **Delete
  point** to take it out. A polygon or cloud keeps at least three corners, and a polyline two.
- **Cloudy border** in the inspector gives a rectangle, ellipse or polygon a cloud's bumps, or takes them away; a
  polygon with them is a cloud. A polygon's or cloud's inspector has Fill, a polyline's Arrowhead.
- A selected callout has the square handles of its box and a round handle on its point and on its knee (where its
  line bends). Drag the box, or one of its square handles, to move or resize the box alone: the point and the knee
  stay, and the line's end follows the box to its nearest side. Drag the point or the knee by its handle to move it.
  Drag the line itself, or use the arrow keys, to move the whole callout. A callout another app made with a straight
  line, without a knee, keeps it so.
- A selected freehand drawing, polygon, cloud, polyline, rectangle, ellipse, text box or callout has a round rotate
  handle above it; the pointer becomes a circular arrow over it. Drag it around to turn it about its middle. The
  angle shows while you drag, and Shift keeps to steps of 15°. **Edit > Rotate ▾** (also in ☰ > Edit > Rotate and
  the command search) turns the selected comment a quarter turn either way, and Alt+→ and Alt+← (Option on a Mac)
  15°, as for objects ([Rotate objects](content-editing.md#rotate-objects)). Each turn is one undo step, and the
  comment stays selected. Comments can't be flipped: the flips are greyed, saying so, and so are Cut, Copy and
  Duplicate, Order (comments are always drawn above the page's own content), Align and Distribute.
- A text box or callout turns by quarter turns only, as its text is written up, down or across the page: its turn
  handle snaps to them, and Alt+→ and Alt+← are greyed for it, saying why. A callout's line turns with its box. Typed
  in, it shows upright while you type and turns back when you finish, as one another app turned does.
- A turned rectangle or ellipse keeps its handles on its own sides, so dragging one resizes it along them, and it
  moves turned. A click in the corners of the space it covers, outside it, doesn't pick it.
- A rectangle or ellipse turned off a quarter turn is saved as a polygon, as PDF keeps rectangles and ellipses
  upright: four corners, or an ellipse's outline in points within a quarter point of it. LimarePDF keeps a note of
  what it is in the file, so here it is still listed, drawn and changed as a rectangle or ellipse; other apps show
  it as it looks, and list it as a polygon. Once another app moves one of its corners, it is a polygon here too.
  Turned back to a quarter turn, it is saved as a rectangle or ellipse again.

## Select several comments

Hold **Shift** and click comments with the read tool or the arrow to select several on one page, and Shift+click one
again to take it out. (With another tool on, Ctrl+Shift+click them. With the read tool and words selected,
Shift+click extends the words instead.) With the arrow you can also drag a rectangle round them: it selects the
comments wholly inside it, and with Shift adds them to those selected. A rectangle round comments and pictures or
shapes of the page selects the comments, and form fields come before both. Comments are never selected with
pictures, shapes or text of the page: Shift+click one of those and it takes their place.

<img src="images/several-comments.png" width="1000" alt="The Comments view at the left, beside the report's first page, where three notes in the margin are selected together: each note is framed, a dashed box goes round all three, and their floating toolbar sits under them; in the Comments view the cards of Pat Example's note and Sam Lee's note are marked as selected, and the inspector at the right, headed 3 comments, shows Page 1, a Status list (None), the Tick box, Colour, Opacity and Delete">

- Each is outlined, with a dashed box round them all, and the inspector says how many, such as **3 comments**.
- **Move them** by dragging any one of them, or with the arrow keys: they all move as far, in one undo step, and
  stay selected. A callout moves whole. Highlights and other marks on text stay on their text, and LimarePDF says
  so.
- **Delete them** with Delete or Backspace, or Delete on the inspector, the floating toolbar or the right-click menu
  (right-click one of them: the others stay selected). They go with their replies, in one undo step, and LimarePDF
  says how many it deleted.
- **Status and tick:** the inspector's **Status** and **Tick**, and **Set status** and **Tick** on the right-click
  menu, set them on each, in one step. Status shows **Mixed** while they don't share one, and the tick comes off
  only when each has it.
- **Colour and opacity:** the inspector's **Colour** and **Opacity** change them for all, in one step. Colour shows
  while each has a colour of its own: not with a text box, callout or stamp among them, whose colours are set with
  their text or are part of their drawing. While their colours differ, Colour shows them side by side and its
  picker offers each, to make them all that colour; while their opacities differ, Opacity's box is empty. A shape
  with a fill and no outline takes the colour as its fill, without an outline. Their comments and other looks
  change with each one selected alone.
- They have no handles: resize and turn them one at a time. **Rotate** is greyed while several are selected,
  saying so.
- A locked comment is left out of them, and LimarePDF says so ("1 locked comment left out: it can't be moved or
  deleted"). Clicked alone, it is still selected, to reply to it or set its status.
- The Comments view shows each one's card selected, and clicking a card selects that comment alone. Esc, or a click
  on nothing, lets them go.

## See every comment, and reply

The **Comments** view shows the document's annotations as cards under the name of their page, with replies
indented under the comment they answer: click its icon on the left or **Review > Comments**, or choose ☰ > Review >
Comments. Each card shows who made it, what it is and when, its status, a file attachment's file name, and the
first lines of its comment, with your tick box at the right; a highlight or other text markup with no comment shows
the words it marks. Hover over a card for the whole comment. A PDF can put
one annotation on several pages: each of them shows it, and it has one card, under the first of them.

<img src="images/comments.png" width="1000" alt="The Comments view at the left, with cards under the name of their page: Alex Kim's highlight is selected, with its Reply and Status buttons and Sam Lee's reply indented under it, each card with a tick box at its top right, and a card further down says Draft reply; the highlighted words are selected on the page, and the inspector at the right shows the highlight's status (None) and Tick box, its colour, opacity and comment box, Sam Lee's reply, and the Reply box with Add reply">

- **Click a card** to select its annotation and show it on the page, scrolling only as far as needed when its page
  is on screen. Selecting an annotation on the page selects its card too, and brings it into view; with
  [several selected](#select-several-comments), each one's card is selected, and the last one is brought into view.
- **Previous and Next:** **Review > Previous** and **Review > Next** (or ☰ > Review > Previous comment, Next comment)
  select the comment before or after the one selected, in the order the Comments view shows them, and show it on
  the page. With nothing selected, Next starts from the page you are reading.
- **Search** with the box at the top: the cards whose comment, replies or marked words hold what you type stay.
- **Filter ▾** shows only some types (Note, Highlight and so on), some authors, some statuses (None, Accepted,
  Cancelled, Completed, Rejected), those you ticked or not, or the page you are reading (with any annotation on it
  that an earlier page has too). **Clear filters** shows them all again. The count above the
  cards says how many show, such as "4 of 12 comments". The filter and the search belong to the document's tab, and
  nothing about them is saved in the file.
- **With the keyboard:** click a card, or Tab to the list, then Up and Down go to the card before or after, Home
  and End to the first and last, each selected and shown on the page. Enter puts you in the reply box, Delete deletes
  the comment, and Esc goes back to the page, leaving the comment selected.
- Right-click a card to reply, set its status, tick it, open or save a file attachment's file, or delete it,
  along with any replies. Undo brings it back.

**Reply:** the selected card's **Reply** button (or Reply… on its right-click menu, or Enter in the list) puts you in
the Reply box at the bottom of the inspector, which lists the replies the comment already has. **Add reply** or
Ctrl+Enter adds it. A reply you leave unfinished, by selecting another comment or another document, stays with its
comment as a draft, as in Word and Google Docs: its card says **Draft reply**, and it is back in the box when you
select that comment again. Saving, printing, copying or cutting pages and the other commands that change or use the
document add every draft first, leaving what you selected as it was, and closing asks about them, as for any text
still being typed; Undo and Redo leave drafts as they are.
Replies are saved as standard reply comments, which aren't shown on the page or printed, and carry your name.

## Set a comment's status, or tick it

As in Acrobat, a comment can have a review status, and your own tick:

- **Status:** None, Accepted, Cancelled, Completed or Rejected. Set it with the inspector's **Status** list, the
  selected card's **Status ▾** beside Reply, **Set status** on the comment's right-click menu (on the page or on its
  card), or ☰ > Review > Set status. It is saved under [your name](#your-name-on-comments), and each status set is
  kept: the inspector lists who set which and when, the newest first. The card shows the status in use. Other
  readers, Acrobat among them, show it too.
- **Tick:** the **Tick** box in the inspector and on each card, the right-click menus' Tick, or ☰ > Review > Tick,
  marks a comment for your own use, such as done or read. A tick is saved under your name, and each person sees
  only their own ticks, as in Acrobat: someone else's tick on a comment doesn't show for you.

Each change is one step to undo; choosing the status a comment already has changes nothing.
Statuses and ticks are saved as Acrobat saves them, as hidden replies to the comment, so they go with it when it is
deleted, and they aren't listed as replies.

## Your name on comments

New comments are saved with your name, which is the computer's user name until you set it with **Review >
Comments ▾ > Your name for comments…** (or ☰ > Review > Your name for comments…, or ☰ > Settings…). Leave it
empty to save no name.

## Flatten comments into the pages

**Review > Flatten…** (or ☰ > Review > Flatten annotations…) draws all the annotations into the pages as they look
now and removes them, so they are no longer comments in any reader: they can't be changed or removed as comments.
Their comment text is dropped. What was drawn is page content, so content editing can still move, resize or delete
each as a whole ([Move, resize or delete](content-editing.md#move-resize-or-delete)). Links and form fields stay,
and so do file attachments. An annotation LimarePDF can't draw is left as it was, with its pop-up and replies,
rather than lost: one whose drawing has no size or no place on the page, or one without a drawing that LimarePDF
can't make one for (freehand drawing without its strokes, for example). The notice afterwards says how many were
left and on which pages. Undo brings them back until you close the document.

## How comments are drawn

Some files store annotations without a drawing of their own, leaving each reader to draw them. LimarePDF draws
highlights, underlines, strike-outs, squiggly underlines, notes, text boxes, rectangles, ellipses, lines, polygons,
polylines, freehand drawings, stamps, carets and file attachment icons itself, on screen and when printing,
including cloudy borders, text box callout lines, line leader lines and the arrowheads and other endings of lines
and polylines. The file isn't changed by this; flattening saves LimarePDF's
drawing into it (file attachments stay as they are). Text boxes are drawn in Helvetica, ignoring any rich-text
styling, with words Helvetica lacks in other fonts as LimarePDF writes them; a stamp shows its name in a coloured
frame. A text box with characters LimarePDF can't write (Hebrew, Arabic and so on, or ones no installed font has)
shows them as `?` when LimarePDF draws it, so flattening refuses one without a drawing of its own, naming its
page, and a text box with its own drawing keeps it: a new colour, style, size or text for it is refused ([Troubleshooting](troubleshooting.md#limarepdf-cant-draw-this-text-box-again)). [Rendering](rendering.md#known-to-be-wrong) lists what isn't
reproduced.

The app shows up to 10,000 annotations on a page, with a notice on a page that has more. Flattening and printing
draw all of them.

## From the command line

`limarepdf-cli annot` lists, removes and flattens annotations: see [Annotations](cli.md#annotations).

---

[← Organising pages](organising-pages.md) · [User guide](README.md) · [Editing text and pictures →](content-editing.md)

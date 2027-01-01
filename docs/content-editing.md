[User guide](README.md) › Everyday tasks

# Editing text and pictures

Change the text already on a page, add new text and pictures, and move, resize, line up, turn, flip, crop, restyle
or delete what is there. A double-click edits a line; turn on **Paragraph** to edit whole paragraphs instead, their lines rewrapping
as you type (see [Edit a paragraph](#edit-a-paragraph)). Shortcuts are written with Ctrl; on a Mac, use ⌘
(Command) instead.

## Edit a line of text

1. Double-click the line with the read tool (the text cursor). The word you double-clicked is selected, so typing
   replaces it. Or choose **Edit > Edit text**, then click the line: the caret goes where you click. With words
   selected, **Edit > Edit text** edits their line with them selected (see
   [Type over, delete or cut words](#type-over-delete-or-cut-words)).
2. Type your change.
3. Press Enter, Esc or Tab, or click elsewhere, to keep it. **Edit > Edit text**, shown pressed while you edit
   text or use the Text tool, also keeps it when you click it again, and goes back to the read tool.

While you type:

- The line is drawn as it will be written, with an outline around it (the accent colour with a white or black line
  inside, so it shows on any page) and the old line hidden underneath by the page as it is without it, so a photo,
  shading or coloured box behind it still shows (for a moment as you start, the colour around it). The status bar says
  **Editing one line**: what you type changes this line only. A line with words in other fonts, sizes or colours
  (a bold word, a superscript) is edited whole, each word in its own style. Each keeps its own font, embedded in
  the PDF or not, letter by letter: letters you leave as they are keep their exact spacing, and new letters are
  written in the font when it holds them, drawn in its own letters as you type. A word with a letter the font
  lacks is written in the installed font it came from (when LimarePDF can embed it), or in the Helvetica, Times or
  Courier that replaces it, and switches as you type that letter; the rest of the line keeps its font. A word that
  font lacks too (Chinese in Helvetica, say) goes on to an installed font that has it, as new text does (see
  [Add text](#add-text)). The inspector names those words and the font they use ("Not in this PDF's font:
  größe Maße. Those words use Helvetica."), or says that the font can't take new text at all (a Type 3 font, one
  not in the PDF, vertical writing), why when you point at it.
- When what you type runs past the edge of the page, or into text, a picture or a shape the line wasn't already
  over, the outline turns the caution colour and a tag just below the line, where it happens, says **Past the page
  edge**, **Over other text**, **Over a picture** or **Over a shape**. It is only a warning: what you type is kept
  as it is.
- What you type takes the style of the character before it (at the start of the line, the one after it).
- The caret, Delete and Backspace go by the character as you see it: a letter with its accent, a Korean syllable
  or an emoji is one step. Backspace after a letter typed with a separate accent takes off only the accent, so you
  can type another. Ctrl with the arrow keys and a double-click go by words as Unicode defines them, in which each
  Chinese or Japanese character is a word of its own.
- An input method (for Chinese, Japanese or Korean, say) types in the line as it does in other apps: what you are
  composing shows in the line, and is checked when you commit it. Clicking away or choosing another tool while
  composing keeps what was composed, as Windows and macOS do; a character in it that can't be written is left out,
  and a message says "Left out "…"" and why.
- Ctrl+Z and Ctrl+Y, or Undo and Redo in the commands row, undo and redo typing and style changes in the line, in
  order. Once the change is kept, Undo takes the whole edit back. Typing into the same line again within a few
  seconds, with nothing else changed in between, joins the same undo step.
- **Edit > Font** in the band shows the font, size and colour of what is selected, or of the character before the
  caret. The inspector shows the font and size too, the font the PDF names (**PDF font**) and whether it is kept
  (**Source font**, see [Change size, font and colour](#change-size-font-and-colour)). Esc in the size box (or
  another box there) drops what you typed in it and goes back to the line.
- The floating toolbar has **B**, ***I***, **U** and **S** (Bold, Italic, Underline and Strikethrough), Cut, Copy
  and Paste for what is selected in the line. It sits above, below or beside the line, clear of other text where
  there is room, never over the line; clicking it leaves the line open.
- Right-click what is selected in the line for Cut, Copy and Paste, then Bold, Italic, Underline and
  Strikethrough: the selection stays as it was. New text, a note and a text box being typed have it too, with the
  styles where the text takes them.
- Going to another tab and back leaves the line open, ready to go on typing.

A line reading down, back along or up the page (turned a quarter turn, half a turn or three quarters) is edited
along its line in the same way: its text, caret, selection, spelling marks and underlines are drawn turned with
it, and a click or drag goes by its letters. A tag saying it runs past the page edge or over other text reads
upright beside it. A tilted line, at any other angle, is edited in a box over the line instead, showing its fonts,
sizes and colours; tilted invisible recognised (OCR) text is edited in a plain box. The caret goes by the
character you clicked along the line, and a double-click selects the word you clicked, whichever way the line
runs. Recognised text is corrected where it is shown, while **Show recognised text** is on
([Scans and OCR](scanning-and-ocr.md#seeing-and-correcting-recognised-text)).

On a scan, whose words are print in a picture, the same double-click or Edit text click first offers to make the
page's text editable, then opens the line clicked; on a picture of text whose text isn't recognised, the picture's
([Editing a scan's text where it is](scanning-and-ocr.md#editing-a-scans-text-where-it-is)).

## Edit a paragraph

To edit whole paragraphs, their lines rewrapping as you type, as in a word processor, turn on **Paragraph** in
**Edit > Text flow** in the band. It shows pressed while it is on. It is also **Edit as paragraph** in the
right-click menu and the command search (Ctrl+Shift+P), and **Paragraph** in the inspector's **Editing** row while text
is selected. Then:

1. Double-click a line of the paragraph with the read tool, or click it with the Text tool (or choose **Edit >
   Edit text** with it selected).
2. Type your change. Press Esc or Tab, or click elsewhere, to keep it.

**Paragraph** stays on, in every document and the next time you start LimarePDF, until you turn it off. Turned on
or off while you edit a line or a paragraph, it switches what you are editing: what you typed is kept first, and
the line or paragraph where the caret is opens. **One line** in the inspector turns it off too.

Off, a double-click edits a line: LimarePDF finds paragraphs from where their lines sit on the page, but it
doesn't yet find every one reliably enough to open them as paragraphs by itself. With **Paragraph** on, a line on
its own, text in a table and turned text are still edited a line at a time: the inspector's **Paragraph** is
greyed for them, and says why when you point at it.

While you type:

- The paragraph is drawn on the lines it will be written on, in the fonts it will be written in, with an outline
  round its frame and its old lines hidden underneath by the page as it is without them, as a line's are. The
  status bar says **Editing a paragraph**.
- Lines break where Word and Google Docs would break them, inside the paragraph's own edges and alignment (left,
  centred, right or justified, a justified line's spaces stretched to its edge). Lines before the change, and
  after the point where the line breaks fall where they did, stay exactly as they were: a typo fixed usually
  rewrites only its own line.
- To make the paragraph narrower or wider, drag the small square on the left or right edge of its outline: the
  lines rewrap as you drag, as a text box does in a word processor when you resize it. Or click the square (or
  press Tab from the text to reach the left edge, then the right) and use the Left and Right arrow keys to move
  that edge a point at a time, ten with Shift; click in the text to type again. The edges stay on the page, and
  the paragraph can't be narrower than its longest word. Lines whose words and place stay the same are left as
  they were.
- To align the paragraph, use **Edit > Paragraph** in the band or press Ctrl+L, Ctrl+E, Ctrl+R or Ctrl+J, as in
  Word ([Align text](#align-text)): the lines move across between the paragraph's edges at once, keeping their
  words, and the editing stays open. Ctrl+Z inside takes the change back.
- To indent it or space its lines, use **Edit > Paragraph**'s indents and **Line spacing**, Ctrl+M or Ctrl+T, the
  inspector's **Indents and spacing** or the top ruler's markers, as in Word ([Indents and
  spacing](#indents-and-spacing)).
- Once you move a paragraph's edges, change its alignment, indents or spacing, or split it with Enter, LimarePDF
  keeps a small note of its edges, indents and spacing in the file (in the page's private data, which other apps
  don't show), so the paragraph opens again the same, after saving too, and after its page is cropped, trimmed
  or resized. Without it, a centred paragraph would open narrower, as its lines no longer reach its edges. If
  another app moves the paragraph's lines, its edges are worked out from the lines again.
- **Enter** starts a new paragraph within the frame, with the first line's indent if it has one, its space after
  and before between them; **Shift+Enter** starts a new line. As in Word, each new paragraph keeps the frame:
  opened again, even with a single line, it is a paragraph between the same edges, with the same indents and
  spacing, and can be aligned there.
- Each word keeps its own style, and letters keep their font, as in a line (see
  [Edit a line of text](#edit-a-line-of-text)). Ctrl+B, Ctrl+I, Ctrl+U, **Edit > Font**, the floating toolbar and
  the right-click menu act on what is selected in the paragraph. The inspector shows its font and size, the PDF's
  font and how what you type is written, and names the words that go to another font.
- A hyphen that ended a line: LimarePDF reads from the rest of the document whether it belongs to its word
  ("well-known") or was only put in to break it ("exam-ple"). One put in to break a word goes when the word moves
  inside a line, and comes back if it ends a line again. One it can't tell is kept as a hyphen and, once a rewrap
  brings it inside a line, marked with a dotted line under it: right-click the word for **Join the hyphenated
  word** or **Keep the line-end hyphen**, or choose **Join all** in the inspector.
- When the paragraph grows past the page's edge, or over text, a picture or a shape it wasn't already over, the
  outline turns the caution colour and a tag just below the line where it happens says **Past the page edge**,
  **Over other text**, **Over a picture** or **Over a shape**. Nothing else on the page moves: a longer paragraph
  is written over what follows it, so make room, shorten it or widen it.
- While a link or a comment is over the paragraph, the inspector says **Links and comments over this paragraph
  stay in place**: they keep their place on the page, and don't move with the words under them.
- Ctrl+Z and Ctrl+Y (and **Undo** and **Redo** in the band) undo and redo your typing inside the paragraph, each
  move of its edges (a drag, or a run of arrow keys), with a frame edge's square selected too, and each change of
  its alignment, indents or spacing. Once kept, the whole change is one undo step. Opening a paragraph and leaving it as it was changes nothing.

Words you select with the read tool in one paragraph (with **Paragraph** on; with it off, across the lines of one
LimarePDF is sure is a paragraph) are typed over, deleted and cut in the paragraph, which rewraps; see
[Type over, delete or cut words](#type-over-delete-or-cut-words).

## Align text

Text is aligned as in a word processor: use **Align left**, **Centre**, **Align right** or **Justify** in **Edit >
Paragraph** in the band, or press Ctrl+L, Ctrl+E, Ctrl+R or Ctrl+J (⌘L, ⌘E, ⌘R or ⌘J on a Mac). They act on:

- **A paragraph you are editing** (with **Paragraph** on): its lines move across between its edges at once, and
  the editing stays open. Ctrl+Z inside takes the change back.
- **A line you are editing on its own** (with **Paragraph** off): its paragraph opens for editing, aligned, the
  caret where it was. What you typed in the line is kept first. **Paragraph** stays off, so the next double-click
  edits a line again.
- **Words you select with the read tool**: every paragraph they touch is aligned, as one change that one Undo
  takes back, and the words stay selected.
- **Lines you select with the arrow**: their paragraphs are aligned the same way, and the lines stay selected.
- **New text you are typing** ([Add text](#add-text)): its lines line up with each other. The longest line starts
  where you clicked; the others start there too, are centred under it, or end where it ends. Each line ends where
  you press Enter, so there is nothing to justify: **Justify** is greyed. The next new text you add starts aligned
  the same way.
- **A text box**, while you type in it or when it is selected ([Add a note or a text box](comments-and-markup.md#add-a-note-or-a-text-box)):
  its lines are aligned left, centred or right inside it, and other PDF readers show it the same way. A PDF text
  box can't keep justified text, so **Justify** is greyed. A new text box takes the alignment the last one had.

A form field's alignment is set by its form, so the alignments are greyed while you type in one; its text shows
where the form puts it as you type.

The alignment the text has shows pressed (none, when the paragraphs selected are aligned differently). As in Word,
Centre, Align right or Justify pressed on text already aligned that way puts it back to the left. Each line keeps
its words; justified, every line but the last reaches both edges. Centred and right-aligned lines take no
first-line indent; aligned left or justified again, the paragraph has its own back.

A paragraph is aligned between its own edges, not the page's margins: open it with **Paragraph** on and drag an
edge first to give it more room. **Centre** is on the floating toolbar too, and all four are in ☰ > Edit > Align
text and the command search (Ctrl+Shift+P: type "align" or "centre").

A line on its own (a heading, say) has no paragraph to align it in, and text in a table or form, turned text,
invisible recognised text and vertical writing aren't aligned either: a notice says what was left as it was.

## Indents and spacing

A paragraph you are editing (with **Paragraph** on) is indented and spaced as in Word. Its indents sit inside
its own edges, as text sits inside a text box in Acrobat: the outline stays where it is and the lines move in.

<img src="images/indents-and-spacing.png" width="840" alt="A report's second paragraph being edited, indented half an inch and spaced 1.5 lines: its outline stays at its edges while its lines start half an inch in. The top ruler, in inches, has the paragraph's indent markers: the first line's and hanging indent's triangles over the left indent's box at 1.5 inches, and the right indent's triangle at its right edge. The inspector's Indents and spacing shows Left 0.5 in, Right 0 in, Special None, Before 0 pt, After 0 pt and Line spacing 1.5 lines.">

- **Increase indent** and **Decrease indent** in **Edit > Paragraph** in the band, or Ctrl+M and Ctrl+Shift+M
  (⌘M and ⇧⌘M on a Mac), move its left indent in to the next half inch or back to the one before, the first line
  with it.
- **Hanging indent** and **Reduce hanging indent** (in ☰ > Edit > Indents and spacing, or Ctrl+T and Ctrl+Shift+T)
  move the lines after the first in half an inch, or back, the first line staying where it starts: a hanging
  indent.
- **Line spacing** in **Edit > Paragraph** spaces its lines **Single spacing**, **1.15 lines**, **1.5 lines** or
  **Double spacing**, multiples of its font's own line height as in Word; the spacing it has is ticked. **Line
  spacing options…**, at its foot, opens the inspector's **Indents and spacing**.
- The inspector's **Indents and spacing**, while a paragraph is open, sets them all as Word's Paragraph settings
  do: **Left** and **Right** (in the units the rulers show; Left is where the lines after the first start),
  **Special** (None, First line or Hanging) and **By** how much, the space **Before** and **After** in points, and
  **Line spacing**: Single, 1.5 lines, Double, Exactly a number of points, or a Multiple of single, **At** how much.
- With the rulers shown (View > Rulers), the top ruler has Word's markers for the paragraph: the first line's
  indent (the triangle at the top), the hanging indent (the triangle below), the left indent (the small box, which
  moves both) and the right indent. Drag one to move it, a step of the ruler's units at a time (hold Alt for
  none).

Each change rewraps the paragraph at once and the editing stays open, the keyboard in the text; Ctrl+Z inside
takes it back, a marker's whole drag at once. Indents that would leave the paragraph's longest word no room
between them aren't taken, and the status bar says so.

Space before moves the paragraph down from where it is, over what follows it as a longer paragraph is. Space
after goes between the paragraphs Enter makes in it: as in Word, the space after one and the space before the
next. A new line spacing moves the lines up or down, each keeping its words.

A paragraph opened as the page has it has no indents (but its first line's) and the line spacing its lines have:
Single, 1.15, 1.5 or Double when they are that far apart, else Exactly. Indents and spacing you set are kept in
the file's note beside its edges and are there when it opens again. **Increase indent**, **Decrease indent** and
the line spacings are in ☰ > Edit > Indents and spacing and the command search too, greyed until a paragraph is
open.

## Style words in a line

1. Double-click the line, then select the words: drag over them, or hold Shift and use the arrow keys. A
   double-click selects one word.
2. Press Ctrl+B for Bold, Ctrl+I for Italic or Ctrl+U for Underline, use **B**, ***I***, **U** and **S** on the
   floating toolbar, or use **Edit > Font** in the band: the font list, size, Bold, Italic, Underline,
   Strikethrough and text colour.
3. Press Enter, Esc or Tab, or click elsewhere, to keep it.

As in a word processor:

- With nothing selected, the caret inside a word changes that word. Between words, or at either end of a word,
  the change applies to what you type next there.
- Bold over words that are partly bold makes them all bold; over words that are all bold, it takes the bold off.
  Italic, Underline and Strikethrough work the same way. Words in a family without a bold or italic face stay as
  they are: **B** or ***I*** is greyed, and says why when you point at it, and Ctrl+B or Ctrl+I says so at the
  caret.
- Strikethrough has no key on Windows and Linux, as in Word: use **S**, the right-click menu or the command search
  (Ctrl+Shift+P). On a Mac it is ⌘⇧X, as in Word for Mac.
- An underline or strike-through shows as you type where it will be written: at the font's own place and
  thickness for it, in the words' colour. Spaces inside an underlined stretch are underlined; spaces at either end
  of the line are not.
- Where the selection mixes fonts, sizes or colours, **Edit > Font** shows that one blank: the font list with no
  name, the size box empty, the colour button (an **A** over a bar of the text's colour) with the colours side by
  side in its bar. A colour picked then makes the
  selection all that colour, even the one the picker starts from (the first); the picker also offers the colours
  in the text (**In the text**), to make it all one of them in a click. Opening and closing the picker changes
  nothing. Bold, Italic, Underline and Strikethrough show on only when all
  of it has that style. Picking a value there sets all of it.
- A change in **Edit > Font** shows on the line at once, the line stays in editing, and the keyboard comes back to
  it; the change is kept with the typing.

Finishing (Esc, Enter, Tab or clicking elsewhere) leaves nothing selected, as in a word processor. A line selected
as a whole with the arrow takes the font, size, colour and styles in **Edit > Font**, and Ctrl+B, Ctrl+I and
Ctrl+U, as a whole, with the same blanks for what it mixes; to change its words, double-click it or choose
**Edit > Edit text**, and it is edited on the page here too. With the arrow, the line stays selected when you
finish.

## Style words you select while reading

You don't need to open a line to style its words. Select them with the read tool, as you would to copy them (drag
over them, across lines and pages if you like), then:

- press Ctrl+B for Bold, Ctrl+I for Italic or Ctrl+U for Underline, or use Bold, Italic, Underline and
  Strikethrough on the floating toolbar or in the right-click menu;
- or pick a font, size or colour in **Edit > Font** in the band. The inspector, headed **Selected text**, shows
  their font and size.

The words stay selected, so you can go on changing them. Bold, Italic, Underline and Strikethrough work over the
whole selection as they do in a line, and **Edit > Font** shows a value blank where the selection mixes it. Each
change is one undo step, however many lines and pages it covers.

The words around the ones you change are left exactly as they were, in their own font, even one LimarePDF can't
write new text in. Words whose size or colour is all you change keep their font too; Bold, Italic or another font
writes them in that font. Underline and Strikethrough never write the words again: they add a thin line under or
through them in their colour, so they work in any font. Invisible recognised (OCR) text, text inside a block of
page content reused as a whole, and vertical writing keep their look; a short notice says when part of the
selection was left that way.

Underlines and strike-throughs another app drew under or through a line's words are read as the words' own where
LimarePDF is sure of them (see [Limits](#limits)): they go with the words when you edit, move or delete the line,
Underline or Strikethrough in **Edit > Font** shows on for them, and Ctrl+U takes them off. An underline you add
next to one of these, on the same line and in the same colour, carries on in its look, as one line. A double
underline stays double. Clicking one with the arrow selects its line, as an underline is part of its words.

## Type over, delete or cut words

Words you select with the read tool can be changed as in a word processor, without opening their line first:

- **Type** to replace them. Their line opens for editing with what you typed in their place, and you go on typing
  there; press Enter, Esc or Tab, or click elsewhere, to keep it. **Ctrl+V**, or **Paste** (in **Edit** in the
  band, the right-click menu or the floating toolbar), pastes over them the same way. Over words of one paragraph
  (with **Paragraph** on; with it off, on several lines of one LimarePDF is sure is a paragraph), the paragraph opens
  with what you typed in their place (see [Edit a paragraph](#edit-a-paragraph)). Over words in different
  paragraphs nothing is typed, and a note says "Type over words within one paragraph." With no words selected and
  nothing being typed, Ctrl+V says where to click to paste text, puts a picture on the page
  ([Add a picture](#add-a-picture)), and pastes objects you copied
  ([Copy and paste objects](#copy-and-paste-objects)). An input method types over them too: the line opens
  with what you compose in their place.
- **Delete** or **Backspace** removes them, across lines and pages, in one step that Undo takes back. As in Word,
  a space beside them goes too when two would be left together, or one at the start or end of a line. In one
  paragraph (as for typing), they are taken out of the paragraph, which rewraps and stays open with the caret where
  they were. Elsewhere a line left empty is gone, and the lines around it stay where they are, as lines aren't
  joined together.
- **Cut** (Ctrl+X, in **Edit** in the band, the right-click menu or the floating toolbar) copies them, then removes
  them as Delete does.
- **Edit > Edit text** (also in the right-click menu and the floating toolbar) opens their line with them selected,
  to type over them or style them. Over more than one line of one paragraph, it opens the paragraph with them
  selected; over lines of different paragraphs, the line where the selection ends.

To select them from the keyboard, hold **Shift** and use the arrow keys: Left and Right add or take off a word, Up
and Down go to the line above or below, and Home and End to the start or end of the line, across pages; the view
follows. Invisible recognised (OCR) text, text inside a block of page content reused as a whole, and vertical
writing are left as they are, and a short notice says so; when none of the selection can be changed, Cut only
copies it.

## Add text

1. Pick **Insert > Text** (the Add text tool), or **Edit > Edit text** with nothing selected.
2. Click where the text starts, and type. The line sits on the point you clicked; Enter starts a new line.
3. Press Esc, click elsewhere on the page, or choose another tool, to finish. To stop adding text, click
   **Text** again (or **Edit text**, if you chose it there) or press Esc again.

With the tool on, a click on a form field fills the field in rather than adding text over it.

The text appears as you type, in the font, size and colour it will have, with an outline around it that turns the
caution colour if the text runs off the page or into text, a picture or a shape, with a tag just below the line
where it happens saying which (**Past the page edge**, **Over other text**, **Over a picture**, **Over a shape**).
A picture or coloured box the first line starts on doesn't count, so you can put a label on one. Every line is
added as one undo step, and nothing typed adds nothing. Each line becomes its own line of page text, so
afterwards it moves and is edited line by line.

While you type, Ctrl+B, Ctrl+I, Ctrl+U and **Edit > Font** style what is selected, or what you type next, as when
[styling words in a line](#style-words-in-a-line) (the keyboard comes back to the text afterwards), and Ctrl+L,
Ctrl+E and Ctrl+R or **Edit > Paragraph**'s alignments line its lines up with each other ([Align text](#align-text)).
Ctrl+Z and Ctrl+Y undo and redo typing, styles and alignment, and dragging the outline moves the text (Esc during the drag
puts it back where it was). The next text you add
starts in the style and alignment this one ended in; before you click, **Edit > Font** sets its style. A line with larger text in it
sits further below the one before, as in a word processor. With this tool, a click on text already on the page
edits that line instead, with the caret where you clicked (Edit > Font and the inspector then show that line's
look), and a drag selects text, as with the read tool.

**Fonts:** the font list in **Edit > Font** has Helvetica, Times and Courier first, then the fonts installed on the
computer whose licence allows embedding them and three that come with LimarePDF (Old Standard TT, Crimson Pro and
Archivo Narrow), each name drawn in its own font. Type in its search field to narrow it; Enter picks the first. Bold and Italic are off for a family that has no such face.

Some fonts are installed under code names, such as the URW fonts many Linux systems have. The list shows these by
the typeface they stand in for, with the font's own name after it: "Palatino (P052)", "New Century Schoolbook
(C059)", "Helvetica (Nimbus Sans)". Searching finds either name. They are made to the same letter widths as those
typefaces but aren't the typefaces themselves; point at one to see this. Unlike the standard Helvetica, Times and
Courier at the top of the list, they are embedded in the file, so the text looks the same everywhere.

**Characters:** Latin (Vietnamese included), Greek, Cyrillic, Chinese, Japanese and Korean characters, and single
emoji, can be added in any font. As in a word processor, a word the font lacks is written whole in a font that has
it, embedded in the file (cut down to the characters used):

- letters Helvetica, Times or Courier lack (Polish, Czech, Greek, Cyrillic and so on) in that font's Liberation
  face;
- letters an installed font lacks in Noto Sans or DejaVu Sans (their serif or monospaced kind for a serif or
  monospaced font), else in the font's Liberation look-alike;
- Chinese, Japanese and Korean, a character at a time, in an installed font for the language, such as Noto Sans
  CJK or Source Han Sans (their serif kind for a serif font): the document's language says which, else the characters do
  (kana are Japanese, Hangul Korean), else your computer's language;
- an emoji in an installed font that draws it in outline, such as Noto Emoji, Symbola or DejaVu Sans (colour
  emoji fonts can't be written into a PDF);
- anything else in the first installed font that has it.

The text is drawn in those fonts as you type, and the inspector names the words and the fonts they use ("Not in
Calibri: 漢字. Those characters use Noto Sans CJK JP."), which word uses which when you point at it. Characters no
installed font has, Hebrew, Arabic and the other scripts written right to left or with joined letters
(Devanagari, Thai and so on), and emoji made of several characters (flags, skin tones, keycaps, joined emoji such
as families) can't be typed or pasted, and a note at the caret says why: "No font on this computer has this
character", or that LimarePDF can't add that script or emoji yet. The same goes for editing a line, text boxes and
the inspector's text field (see [What doesn't work yet](developer/feature-status.md#what-doesnt-work-yet)).

New text is set as the font sets it: kerned (the space between pairs such as AV and To closed up), with the
font's ligatures (fi) and accents placed by the font, in installed fonts and Liberation. Helvetica, Times and
Courier are kerned with their Liberation face's pairs, and have no ligatures.

To put the same text on every page, such as page numbers or DRAFT, use
[headers, footers and watermarks](headers-footers-watermarks.md).

## Add a picture

1. Pick **Insert > Image**, and choose a PNG, JPEG or TIFF file.
2. Drag a box on the page where it goes, or click to place it 200 points wide.

The picture keeps its proportions, as in Word: it is as large as fits in the box you drag, from the corner where
you started, and the box shows its shape as you drag. Hold **Alt** (Option on a Mac) while you drag to stretch it
to fill the box instead. A photo shows upright, the way it was taken, even when the camera or phone was turned.

To paste a picture or a screenshot copied in another app, press **Ctrl+V** (⌘V on a Mac), or choose **Paste**
in **Edit** in the band, with nothing being typed. As in Word and PowerPoint, it goes in the middle of the page in
view, at its own size (shrunk to fit the page), and is selected, ready to move or resize; Undo takes it back. A
picture can't be pasted into text being typed: press Esc first.

A picture you add or paste over text is in front of it, as in Word: clicking or double-clicking the picture selects
it, not the text it hides ([Put objects in front or behind](#put-objects-in-front-or-behind) changes which is in
front). Over a form, the fields' answers still show on top of the picture, as they do in every
PDF reader (form fields and comments are always drawn above the page), and a note says so.

To copy a picture on a page, select it and press **Ctrl+C**, or choose **Copy** from its right-click menu or its
floating toolbar, and paste it on any page, in this document or another; other apps get it as it shows on the
page, turned or flipped as the page shows it ([Copy and paste objects](#copy-and-paste-objects)).

To save a picture on a page as a file, select it and choose **Save image as…** from its right-click menu or its
floating toolbar ([details](export-and-printing.md#pictures)). To show only part of a picture, see [Crop a
picture](#crop-a-picture).

## Move, resize or delete

With the read tool:

- **Pictures and shapes:** click one to select it, and Shift+click more to [select several](#select-several-objects).
  Drag it to move it, and drag a handle to resize it (Shift keeps the proportions). Arrow keys move it by 1 point,
  or 10 with Shift. Delete or Backspace deletes it.
- **Page text:** double-click the line, then choose **Move or resize text** on its toolbar. The line gets handles:
  drag it or them, or use the arrow keys, until you click away or select something else. Text you have just added
  can be moved straight away in the same way.

A picture or shape covering most of the page, such as a scanned page or a background, isn't selected by a click,
so that clicking a scan doesn't pick it up. A drag that starts anywhere else still selects text.

**The arrow** (**Edit > Select > Select, move and resize objects**, or ☰ > Edit > Select > Select, move and
resize objects) selects any object, page text and full-page pictures included: click to select, drag to move,
drag a handle to resize (Shift keeps the proportions), and arrow keys to nudge.

Pictures, shapes and lines of text snap into line with the page and other objects as you drag them, a pink line
showing where; hold **Alt** (Option on a Mac) to place them freely (see [Line up objects](#line-up-objects)). The
round handle above a selected object turns it ([Rotate objects](#rotate-objects)).

## Select several objects

Hold **Shift** and click pictures and shapes to add them to the selection. Shift+click one again to take it out. A
click without Shift selects that one alone. This works with the read tool, which a document opens with, and with
the arrow, which selects lines of page text this way too.

With the arrow you can also:

- Drag a rectangle from an empty part of the page: everything wholly inside it is selected, nothing it only
  touches. Hold Shift to add what it holds to the selection. A drag that starts on a background or a scanned page
  that isn't selected draws a rectangle too, so it isn't moved by accident.
- Press **Ctrl+A**, or choose **Edit > Select > Select all on the page**, to select everything on the page.

Each selected object is outlined, with a dashed box round them all. Drag any one of them, or use the arrow keys, to
move them together; Delete or Backspace deletes them all. The inspector says how many there are and what they are.
**Edit > Font** changes the lines of text among them, each line as a whole, and the inspector's Fill, Outline and
width change the shapes; a value they don't share shows blank or mixed. X and Y under **Position** move
them all. Right-click one of them for Cut and Copy ([Copy and paste objects](#copy-and-paste-objects)), Copy the
selected text lines (in reading order), **Align objects** (to line them up or space them out), **Order** (to put
them in front of the others or behind them), **Rotate** (to turn or flip each about its own middle) and Delete.
Each change is one undo step.

Several objects are selected on one page at a time. They move, restyle and delete together, and line up or space
out evenly with **Align objects** (see [Line up objects](#line-up-objects)), but are resized one at a time.
Comments and markup are selected several at a time too, but only with each other: they move and delete together
([Select several comments](comments-and-markup.md#select-several-comments)). So are form fields
([Select several fields](making-forms.md#select-several-fields)).

## Line up objects

**Align objects ▾**, in the **Arrange** group of **Edit** in the band, lines up the selected objects or spaces
them out evenly, as Word's Align does. Its menu has **Align left**, **Align centre**, **Align right**, **Align
top**, **Align middle** and **Align bottom**, then **Distribute horizontally** and **Distribute vertically**, then
**Same width**, **Same height** and **Same size**, which are for form fields ([Line fields up and size
them](making-forms.md#line-fields-up-and-size-them)), then **Snap to objects**. The same commands are in ☰ > Edit >
Align objects and in the command search (Ctrl+Shift+P: type "align", "distribute" or "snap"). Right-click selected
objects for an **Align objects** submenu of the Align and Distribute commands that apply just then. It moves
pictures, shapes and lines of text on the page, and form fields; it doesn't line text up inside a paragraph.

1. Select the objects: Shift+click them, or drag a rectangle round them with the arrow (see
   [Select several objects](#select-several-objects)).
2. Choose **Edit > Align objects**, then how to line them up.

Two or more objects line up with each other, by the box round them all:

- **Align left** puts every left edge at the leftmost one, and **Align right** every right edge at the rightmost
  one.
- **Align top** puts every top at the highest one, and **Align bottom** every bottom at the lowest one.
- **Align centre** puts each object's middle at the middle of the box round them all, across the page; **Align
  middle** does the same down the page.

One object on its own lines up with the page instead: **Align left** and **Align right** put it at the page's left
or right edge, **Align top** and **Align bottom** at its top or foot, **Align centre** centres it across the page,
and **Align middle** puts it halfway down. Objects keep their size.

**Distribute horizontally** and **Distribute vertically** space out three or more objects: the first and last (the
leftmost and rightmost, or the top and bottom ones, judged by their middles) stay where they are, and those
between move so that the gaps between neighbours are equal. With fewer than three selected they are greyed, and
say "Select three or more objects first."

Align and Distribute act on what the tool in use can move. With the arrow (**Edit > Select > Select, move and
resize objects**), that is any object, page text included. With the read tool, it is pictures and shapes, and page
text only after **Move or resize text** (see [Move, resize or delete](#move-resize-or-delete)) or text you have
just added. Otherwise they are greyed, and say "Select something the tool in use can move first." Each Align or
Distribute is one undo step; objects already lined up are left as they are, with nothing added to undo.

Objects also snap into line as you drag them. While you drag a picture, a shape or a line of text to move it, or
one of its handles to resize it, its edges and middle snap to the page's edges and middle, and to the edges and
middles of the other objects on that page, when they come within a few pixels of them on screen. A dashed pink
line shows along the line it snapped to and the objects that line up there. A resize snaps only the edges you are
dragging; with Shift on a corner, keeping the proportions, the nearer edge snaps and the other follows. They also
snap to the grid with **Snap to grid** on, and to the page's guides while they show ([Rulers, grid and
guides](#rulers-grid-and-guides)); the nearest line of any of them wins.

Hold **Alt** (Option on a Mac) while you drag to move or resize freely, without snapping, as in Word. **Edit >
Align objects > Snap to objects** turns snapping to the page and objects off, or back on: it is on at first,
ticked while it is on, and remembered the next time you start LimarePDF. **Snap to grid**, under it, is off at
first. The arrow keys still move selected objects by 1 point (10 with Shift), and never snap.

Comments and markup don't snap and can't be aligned, even several selected together. Objects are lined up on one
page at a time.

## Rulers, grid and guides

**View > Rulers** shows rulers along the top and left of the pages, as Word's and Acrobat's do. They measure from
the top-left corner of the page under the pointer (else the page you are reading), its length light and beyond it
grey, and mark where the pointer is. Right-click a ruler to change the units, **Inches**, **Millimetres** or
**Points**, or to hide the rulers; **View > Rulers ▾** has the same. The units are your region's at first (inches
in the United States, Liberia and Myanmar, millimetres elsewhere), and every place, size and margin LimarePDF
shows is in them: the inspector's X, Y, Width and Height, a paper without a name, a blank page's size, crop
margins, the header and footer margin and the grid's spacing. Font sizes and line widths stay in points, as in Word. A box takes a length
typed in other units too, such as `1 in`, `25 mm`, `2.5 cm` or `72 pt` ([Number boxes](gui.md#number-boxes)).

<img src="images/rulers-grid-guides.png" width="480" alt="A report page with rulers in millimetres along its top and left and a grid over it, a line every 10 mm and fainter ones every 5 mm. An upright guide runs down the left margin, where the heading, the text and a pictured gauge log start, and a level guide runs along the gauge log's top.">

**View > Grid** draws a grid over each page, as graph paper, from its top-left corner: a line every inch with
fainter lines every quarter inch between (every 10 mm with 5 mm between in millimetres, every 72 points with 18
between in points). Zoomed out, the fainter lines that would crowd each other are left out. **Grid spacing** and
**Divisions** in [Settings](gui.md#settings) change them. With **Snap to grid** on (in **View > Grid ▾** and
**Edit > Align objects ▾**), what you move or resize snaps to the grid's lines that show, while the grid shows.
The grid isn't saved with the document or printed.

**Guides** are lines of your own to line things up against, as in Acrobat and PowerPoint. Drag from the top ruler
onto a page for a level guide, or from the left ruler for an upright one: it goes on the page under the pointer
where you let go, its place shown in the units as you drag. With the read tool or the arrow:

- **Drag** a guide to move it along its page. A selected object's handles come before a guide, and a guide before
  the objects under it.
- **Drag it off its page or onto a ruler**, or right-click it and choose **Remove guide**, to remove it.
- **Clear guides on this page** and **Clear all guides** are in its right-click menu, a ruler's and **View >
  Rulers ▾**.

Each guide added, moved or removed is one undo step. While guides show, what you move or resize snaps to them too.
**View > Rulers ▾ > Guides** hides them, and they don't snap then; a guide dragged from a ruler shows them again.

Guides are kept in the document with each page (in its private data, which other apps don't show), so they are
there when you open it again, and go with a page extracted or inserted into another document. They stay on the
same spot of the paper when the page is turned or cropped. They aren't printed, and [Remove hidden
data](redaction.md#removing-hidden-information) takes them away with **Thumbnails and private application data**.
A signed document keeps exactly what was signed, so its guides last only while it is open.

## Put objects in front or behind

Where objects overlap, the one drawn later is in front. **Order ▾**, beside Align objects in the **Arrange** group
of **Edit** in the band, changes that for the selected objects, as Word's and PowerPoint's Bring Forward and Send
Backward do:

- **Bring to front** (Ctrl+Shift+]) puts them in front of everything else on the page.
- **Bring forward** (Ctrl+]) puts them one step forward: in front of the next object that overlaps them, and of
  what they don't overlap on the way.
- **Send backward** (Ctrl+[) puts them one step back: behind the next object under them that they overlap.
- **Send to back** (Ctrl+Shift+[) puts them behind everything else, but in front of a picture or shape covering
  most of the page, such as a scanned page or a background, so that they don't disappear behind it.

On a Mac, use ⌘ instead of Ctrl. The same commands are in ☰ > Edit > Order and in the command search
(Ctrl+Shift+P: type "front", "forward", "backward" or "back"). Right-click selected objects for an **Order**
submenu of all four, and the floating toolbar over them has **Bring to front** and **Send to back**.

Several objects selected keep their order among themselves. Each change is one undo step, and the objects stay
selected. When they are already where the command puts them, nothing changes and nothing is added to undo; a note
says so, such as "Already in front of what it overlaps". A line's underline or strike-through goes with the line,
and so does its tag for screen readers when the tag holds that line alone.

Order acts on what the tool in use can move, as Align objects does: with the arrow, any object, page text
included; with the read tool, pictures and shapes, and page text only after **Move or resize text** or text you
have just added. Otherwise it is greyed, and says "Select something the tool in use can move first."

## Rotate objects

Pictures, shapes and lines of text turn as they do in PowerPoint or Google Slides:

- **The turn handle:** a selected object has a round handle above the middle of its top, as a drawing has. Drag
  it round: the object turns about its middle, its outline following and the angle showing by the pointer. Hold
  **Shift** to turn in steps of 15° (to 0°, 15°, 30° and so on, from whatever angle it had).
- **Rotate ▾**, after Order ▾ in the **Arrange** group of **Edit** in the band, has **Rotate clockwise 90°** and
  **Rotate counter-clockwise 90°**, then **Flip horizontally** and **Flip vertically**. The same are in ☰ > Edit >
  Rotate, in the command search (Ctrl+Shift+P: type "rotate" or "flip"), and in a **Rotate** submenu when you
  right-click selected objects.
- **Alt+→** and **Alt+←** (Option on a Mac) turn the selected objects 15° clockwise or counter-clockwise.
- **Rotation**, under **Position and size** in the inspector, sets the angle in degrees, clockwise: type from −360
  to 360 (−90 is 270), and it shows from 0 to 359.

Several objects selected each turn about their own middle, staying where they are, as in Word and PowerPoint. Each
turn is one undo step, and the objects stay selected.

**Flip horizontally** mirrors each selected picture or shape left to right, and **Flip vertically** top to bottom,
each about its own middle and staying where it is, as in PowerPoint and Google Slides. A turned picture's turn is
mirrored too, so one turned 30° flipped horizontally is turned 330°. Each flip is one undo step, and flipping again
puts it back. The flips have no keys and aren't on the floating toolbar, as in PowerPoint. A line of text can't be
flipped, as mirrored text couldn't be read or edited: with one among the objects selected, the flips are greyed
and say "Lines of text can't be flipped."

A turned object has its outline and handles on its own turned sides. Drag a handle to make it longer or wider
along its sides: the opposite side or corner stays where it is, and Shift on a corner keeps the proportions. A
click in the empty corners of the upright box around it goes to what is behind. In the inspector, X, Y, Width and
Height are where it is and its size as if it weren't turned, as Word and PowerPoint show them, so turning it
doesn't change them. It moves and snaps by the upright box around it. Resizing it doesn't snap, unless it is
turned a whole quarter or half turn.

Many apps cut a picture to its own box when they draw it. A picture cut like that turns, moves and resizes whole,
with its cut, and so does a picture with a soft mask that shows only it. A turned line of text stays page text:
double-click it to edit it ([Limits](#limits)).

Rotate acts on what the tool in use can move, as Order does: with the arrow, any object; with the read tool,
pictures and shapes, and page text only after **Move or resize text** or text you have just added. Otherwise it is
greyed, and says "Select something the tool in use can move first."

## Crop a picture

Crop a picture to the part you want to show, as in Word:

1. Select the picture, with the read tool or the arrow.
2. Choose **Crop image**: on its floating toolbar, in its right-click menu, beside **Replace image…** in the
   inspector, in ☰ > Edit, or in the command search (Ctrl+Shift+P: type "crop"). The button shows pressed, and the
   status bar says "Cropping a picture: click away or press Esc to finish".
3. The whole picture shows, with the part the crop leaves out dimmed. Drag the white handles on the crop's edges and
   corners to choose what shows, or drag the picture to move it under the crop, which stays where it is.
4. Press **Esc** or **Enter**, click away from the picture or beside the pages, or choose **Crop image** again.
   Choosing another tool or selecting something else finishes cropping too.

<img src="images/picture-crop.png" width="430" alt="A picture of a typed gauge log being cropped, Crop image pressed on its floating toolbar: the whole picture shows, its last line and right edge outside the crop dimmed, and the crop outlined with white square handles on its edges and corners">

Each drag is one undo step. The handles stop at the picture's edges and leave at least 4 points of it. A turned
picture is cropped along its own sides, its handles turned with it.

A cropped picture moves, resizes, turns and flips with its crop: its outline and handles, and X, Y, Width and Height
in the inspector, are those of the part that shows, as in Word. A picture another app cropped to a rectangle along
its sides is cropped the same way, and dragging its handles out to its edges shows it whole again. **Copy** and
**Save image as…** take the part that shows.

The parts cropped away stay in the file, so that the picture can be shown whole again; **Reduce file size** deletes
them ([Reduce file size](gui.md#reduce-file-size)). **Replace image…** on a cropped picture puts the new picture in
the part that showed, not cropped.

## Copy and paste objects

Pictures, shapes and lines of page text are copied and pasted as in Word or PowerPoint:

1. Select them, with the read tool or the arrow; Shift+click to [select several](#select-several-objects).
2. Press **Ctrl+C** to copy them or **Ctrl+X** to cut them (⌘C and ⌘X on a Mac), or choose **Copy** or **Cut**
   from the right-click menu, the floating toolbar or **Edit** in the band.
3. Go to the page they go on, in this document or another open in LimarePDF, and press **Ctrl+V**, or choose
   **Paste**.

They go where they were on their page, looking as they did, and are selected, ready to move or resize; the page
scrolls to them if they are out of sight. On a smaller page they move in only as far as keeps them on it. They go
on the page in view, or on the page of the objects still selected while some of it shows. Each paste on a page
goes 10 points right of and below the last one there, so one copy doesn't hide another; on the page they came
from the first one does too, so the copy doesn't hide them, and the first paste after Cut puts them back where
they were. Cut takes them off the page at once. Each cut and paste is one undo step. A line keeps its font, size and colour, and its underline or
strike-through comes with it. In Organise, go back to the page view to paste them.

**Duplicate** (Ctrl+D, ⌘D on a Mac; also in ☰ > Edit and the command search) puts a copy of each selected object
10 points right of and below it, and leaves what you copied to paste.

Other apps get them too: lines of text alone as their text, anything else as a picture of them as they show (one
picture alone as its own pixels). The clipboard holds one thing, as in a word processor: what you copied last, in
LimarePDF or another app, is what Paste pastes. Text or a picture copied in another app after the objects is
pasted as it would be, and LimarePDF lets go of the objects.

A copy brings what it needs, so it looks the same in another document: its fonts, pictures, colours, gradients and
patterns, and layers, a layer hidden where it came from staying hidden. Pasted again in the same document, the
copies add only their drawing to the file. Objects from a password-protected document are treated as its pages
are: LimarePDF keeps no recovery copies of the document you paste them into (it doesn't get the password).

A click where objects overlap selects the one in front. An object is hidden where a picture or a filled shape
drawn after it covers it, so a click there doesn't find it; once you bring it to the front, it is what a click
there selects. Among the objects a click can find, it takes the smallest, so that a small object on a larger one
can be clicked. An outline hides nothing, and nor does a shape or picture that lets what is under it show
through, such as a highlight flattened into the page; a picture or shape covering most of the page doesn't hide
what is on it either.

## Change size, font and colour

For text, **Edit > Font** in the band has the font list, then size, Bold, Italic, Underline (an underlined **U**),
Strikethrough (a struck-through **S**) and colour (the words themselves are changed on the page). Pointing at the
font list shows the names of the fonts the selected text uses in the PDF.

The inspector is headed by what is selected (Selected text, Image, Shape). For text it shows what is being edited
(One line, Selected words or New text), its font and size (Mixed where they differ) and, for a line being edited,
two more rows. **PDF font** names the fonts of what is selected in the line (or of all of it) as the PDF does,
without the six-letter tag a font cut down to the characters used has. **Source font** says how what you typed
will be written, and changes as you type:

- **Preserved**: in the line's own font.
- **Installed family**: in the installed family its font comes from.
- **Nearest standard**: in the nearest of Helvetica, Times and Courier; when the line's own font can't be kept, a
  note under it says "Non-standard font: edits use the nearest standard one."
- **Partly preserved**: some of the line in its own font, the rest not (the words you changed in a font LimarePDF
  can't keep, say).
- **Mixed**: some of it in an installed family, the rest in a standard font.
- **Font chosen**: all of it in a font you picked in **Edit > Font**.

(See [How it works](#how-it-works).) For shapes it shows the fill, outline and width; for pictures,
**Replace image…**, **Crop image** ([Crop a picture](#crop-a-picture)), **Recognise text**, which reads the text
in the picture ([Reading an area](scanning-and-ocr.md#reading-an-area)), and **Make text editable**, which writes
it as text that can be edited ([A picture or an area](scanning-and-ocr.md#a-picture-or-an-area)). Below these,
**Position and size** opens to show the object's X, Y, width and height; it stays open or closed as you left it. Changes in the band and the inspector
are kept as you make them, without an Apply button: typed text when you press Enter or leave the box, a number
when you press Enter, leave its box or step it with its ▲ and ▼ ([number boxes](gui.md#number-boxes)), a colour
when its picker closes. Each is one undo step.

The font size box shows the exact size, which isn't rounded to a listed one (10.126 shows as 10.126). Type any
size, with a decimal point or comma (10.5 or 10,5), or pick one from the list beside it. Going into the box and
out again without typing changes nothing. Text that isn't a size leaves the size as it was, and a size larger
or smaller than the box takes is brought to the nearest it does; a note under the box says so, as the
[number boxes](gui.md#number-boxes) do.

## After you put something down

Add text and Add image put one thing down and then give way to the read tool, with the new item selected so you
can adjust it: new text of several lines is selected as one, so it moves together. To add several in a row, pin the tool (see [Keep tool active](gui.md#keep-tool-active)). Everything
can be undone with Ctrl+Z, up to 100 steps back ([Undo](gui.md#undo)).

## How it works

LimarePDF splits a page's content into objects, one per line of text, drawn shape or picture, and edits them in
the page itself.

- **Moving, resizing, turning or flipping** places the object anew, leaving its drawing as it is. A clip or soft
  mask that shapes only what is moved, all by the same amount, goes with it; the page is read back before the
  change is kept, and one that would look different is refused, changing nothing.
- **Cropping** a picture clips it to one rectangle in its own space, in place of the rectangles along its sides
  that cropped it before (another app's too), so all of the picture stays in the file. **Reduce file size** cuts
  away the pixels that can't show, and draws what is left where the whole picture's part was.
- **A line of text** is one object whatever its styles: a bold word or a superscript in it is a part of the line,
  not an object of its own.
- **Editing text** keeps each part's own font when it can: a part left as it was is written exactly as it was, so
  are whole words left as they were beside words you changed, and a changed part in a plain standard font keeps it
  for plain text. Otherwise that part is written again in its
  size and colour, in the font you chose, else in the installed family its font comes from, else in the nearest of
  Helvetica, Times and Courier, the line staying in place. While you edit a line it is drawn in the fonts it will
  have, and the old line underneath is hidden in the colour around it.
- **Editing a paragraph** finds the paragraph's lines and its frame (its edges, line spacing, alignment and first
  line's indent), and sets the edited text in that frame. Each rewritten line goes where its old line was in the
  page's content, so what draws over what and the text's tags for screen readers stay; lines that don't change are
  left exactly as they were. Each written line is read back before the change is kept, and one that would read as
  other words is written in the similar font instead, with a notice; if it still wouldn't, nothing is changed and a
  message says so.
- **Adding** text, shapes or pictures draws them over the page. Each typed line becomes its own line of page text,
  1.2 times the size below the one before (as Acrobat does); with sizes that differ, 1.2 times a quarter of the
  line above's largest size and three quarters of its own. Text in Helvetica, Times or Courier with characters
  those fonts lack (Polish, Czech, Vietnamese, Greek, Cyrillic and so on) is written in the bundled Liberation
  face of that font, which has the same widths, embedded in the file and cut down to the characters used; a word
  that face lacks too goes to an installed font that has it (see [Add text](#add-text)).
- **Every kind of new text** (text added or edited, text boxes, form values, headers, footers, watermarks, stamps,
  fill-and-sign text) is set the same way: each word in the first font that has it, kerned, and broken into lines,
  where a box wraps, at the places Unicode's line-breaking rule allows (spaces, after hyphens, between Chinese or
  Japanese characters, never before closing punctuation). While you type, it is drawn in the fonts and on the
  lines it will be written in.
- **Installed fonts** (the font list in **Edit > Font**, after the three standard ones) are the families whose
  licence allows embedding, with up to four styles each, and the three that come with LimarePDF. Text in one is
  always embedded in the file, cut down to the characters used, so it looks the same on any computer.
- **Recognised (OCR) text** stays invisible and in place when edited, and text after a changed line stays where
  it was.

Every edit is checked before it is applied, and one that fails leaves the document unchanged. The technical
detail is in [How it is built](developer/architecture.md#content-editing).

## Limits

- Text objects are lines recovered from the content stream by heuristics. Paragraphs are found from where those
  lines sit, and open as paragraphs only with **Paragraph** turned on: LimarePDF's check of how well it finds them
  isn't passed yet, so it starts off and a double-click edits a line. Outside a paragraph, typing over words selected in
  different paragraphs types nothing, and deleting words leaves each line where it was, an emptied one blank. Text
  boxes are estimated from font metrics, so they can be slightly off for unusual fonts. A line the page draws twice
  (as maps draw a label over a halo of its own) is changed where you click it; the copy under it keeps the old
  words.
- A paragraph grows and shrinks downwards in its frame; nothing else on the page moves, and text doesn't flow on
  to the next column or page. Links and comments stay where they are, so a paragraph rewrapped or made narrower
  can move its words out from under them. While you type in a line or a paragraph, the page's comments and form
  fields still show, including a comment another app saved without a look of its own, which LimarePDF draws for
  it. A typed word takes the style of the character before it, so typed
  right after a symbol (a bullet, say) it is in the symbol's font. A letter TeX draws as its accent over its letter (an older way of writing
  "ü") reads as the accent, then the letter ("Pr¨ufung"), in the paragraph you type in too; it is written back as
  it was drawn, so other readers still read it as one letter.
- A changed line keeps its font only for letters the font verifiably holds: one that is cut down to the letters
  the file uses (a subset) can't take others, and a Type 3 font, a font not held in the PDF (beyond plain English
  letters in a standard one), vertical writing and fonts whose codes LimarePDF can't read take none. A word with
  such a letter is written in the installed family the font is from when LimarePDF can embed it, else in
  Helvetica, Times or Courier (or their Liberation face, as new text is), and the inspector says so; the words
  left as they were keep their font. Letters a font draws joined (a ligature such as "fi") keep it only together
  and unchanged. Where the changed line would read as other words (when it runs into the text after it, say, or a
  space it had as a small gap after a raised or lowered part no longer reads as a space), it is written in the
  similar font instead, and a notice says so. Text written anew is limited to Latin, Greek, Cyrillic, Chinese,
  Japanese, Korean and single emoji, each in a font that has it: the app doesn't let others be typed, and a line
  that already has them (Hebrew in a line written anew, say) can't be written anew; the change is refused with a
  message naming them. Right-to-left and shaped scripts (Hebrew, Arabic, Devanagari, Thai and the rest) are
  refused in every font, as they would come out wrong without reordering and shaping, even in a line's own font.
- A word written in another font because its font lacks a letter can look a little different in size and weight
  beside its neighbours, as in a word processor; the inspector names it.
- Installed fonts whose licence restricts embedding aren't offered or used. Those with no Latin letters aren't
  offered, but are used for the characters they have. A family's missing bold or italic isn't made up. The list
  is read once, when the app starts (on another thread), with the fonts for emoji, and for Chinese, Japanese and
  Korean when your computer's language is one of them: fonts installed while it runs are used after a restart.
- While a line that keeps its font is edited, its character and word spacing, horizontal scaling (`Tc`, `Tw`,
  `Tz`) and the fine spacing between its letters aren't drawn, a font not held in the PDF is drawn in the Liberation
  look-alike of the Helvetica, Times or Courier LimarePDF's pages show it in (Chinese, Japanese and Korean in the
  installed font they show it in), and the letters of a ligature in the Liberation look-alike, so the line can look
  slightly different until you finish. A part raised high above the line (a large
  superscript) is drawn lower while you type, within the line, and is written where it was. Tilted lines are
  edited in a box over the line, and tilted invisible text in a plain box.
- A word written in another font (a letter its font lacks, or another font chosen) loses its own character and
  word spacing and horizontal scaling, and words moved by cut and paste lose the fine spacing between their
  letters; letters left as they were keep theirs.
- Some files attach text to letters for other apps to read in their place (a whole word for an abbreviation, say);
  LimarePDF reads the letters as drawn. Letters you change or delete lose the text attached to them, so other apps
  read what you typed; letters left as they were keep theirs. A change that leaves such letters as they were but
  has to write them anew with their line (invisible text, a line set in another font, a paragraph's rows rewrapped,
  or a word broken over two lines) is refused with a message, changing nothing.
- Underline and Strikethrough are one plain line in the text's colour: there are no double, dotted, dashed or wavy
  ones, and no colour of their own. They aren't offered in text boxes (comments), form fields, headers and
  footers, watermarks and stamps, where they are greyed, nor on the command line (nor are Bold and Italic). An
  underline or strike-through another app drew that LimarePDF can't be sure of (in another colour than its text,
  under one character alone, dotted, dashed or wavy, touching other drawings such as a table's rules or a box, or
  one of three or more evenly spaced lines such as a music staff's) is left a drawing, and stays where it is when
  its line changes.
- Styling words doesn't rewrap: bold or larger words make their line longer and the rest of it moves along, and
  highlights, links and redaction marks over them stay where they were.
- Alignment (Align left, Centre, Align right, Justify) works on the page's paragraphs, new text and text boxes. New
  text and text boxes can't be justified, and a form field takes its form's alignment, which can't be changed in
  LimarePDF. New text's lines are aligned with each other once kept, but each stays a line of its own, so
  afterwards they move and are edited line by line, not as a paragraph. A paragraph is aligned between its own
  edges. Aligning the paragraphs of a long selection takes a moment: about two seconds for 300 pages.
- Indents and spacing are set on a paragraph you are editing, one at a time, not on words selected across
  several. Its indents sit inside its edges; there are no page margins or tab stops, and a line on its own, new
  text and text boxes have no indents or spacing to set. Space before and after is between a paragraph's own
  parts, the ones Enter makes; nothing else on the page moves for it. Another app sees only the lines where they
  are written, not the indents and spacing they came from.
- Editing a line does not change its width, and a paragraph keeps its frame's width unless you drag its edges:
  longer text can overlap its neighbours. The outline warns of it, a tag where it happens, but nothing is moved
  out of the way.
- Where the text after a changed line starts is worked out from the font's character widths. Where a file doesn't
  give them for a font that isn't one of the standard 14, or a CID font's characters can't be told apart, they are
  estimated, so that text can move a little. In vertical writing the text after a changed line still moves with
  the change: LimarePDF measures vertical text as if it ran across, so it doesn't know where such a line ends.
- A clip region set before an object goes with it only when it shapes nothing else (a picture cut to its own box,
  say) or only other objects moved with it by the same amount. A clip around other things too stays where it was,
  so a moved, enlarged or turned object can be cut off by it. A path that is itself used as a clip (`W n`) cannot
  be selected.
- Recognised (OCR) text over a picture stays where it is when the picture is moved, turned, deleted, copied or put
  in front or behind.
- Shading and pattern fills can be selected, but their colour cannot be changed in the inspector (it may apply a flat
  colour instead). Colours in colour spaces other than RGB, grey and CMYK are shown approximately.
- Inline images can be moved, resized, cropped and deleted, but not replaced. Pages whose inline images cannot be
  located safely are refused rather than risk losing them.
- Replacing an image fits the new picture inside the old box (a cropped one's part that showed), centred, upright as
  a photo's own orientation asks.
- Grouping is not implemented, so several objects turn and flip each about its own middle, never together about the
  box around them all.
- Lines of text aren't flipped, and only pictures are cropped: a shape or a line of text has no Crop image. A crop
  is a rectangle along the picture's sides; a clip of another shape another app set round a picture (a circle, say)
  stays as it is, under the crop. The parts cropped away stay in the file until **Reduce file size** deletes them.
- **Copy** refuses, with a message saying why: text that clips what is drawn after it, what is drawn inside such
  a clip, and inline images. A copy loses its tag for screen readers, so apps that read a tagged PDF in its tags'
  order skip it, and links over copied text stay with the original.
- **Order** moves objects among the others on their page. It refuses, with a message saying why and changing
  nothing: a line of text that shares its tag for screen readers with other text (in a tagged PDF), or that is
  marked in part together with the text before or after it; text that clips what is drawn after it, and what is
  drawn inside such a clip; inline images; and anything it couldn't draw again looking as it did. A tagged
  object keeps its place in what screen readers read; in a PDF without tags, apps that read text in the order the
  page draws it read a line you move in its new place.
- Comments and markup don't snap, to objects, the grid or guides, and can't be aligned, even several selected
  together. Objects are lined up on one page at a time.
- Guides are placed, moved and removed with the pointer only: the keyboard doesn't reach them, though a screen
  reader names each. The grid is drawn on every page from its own corner, not across facing pages.
- Moving an object does not move links or annotations over it.
- Text inside a form XObject (a reusable block of page content) is searched and selected like other text, but it is
  not a separate object: the form moves, resizes and deletes as a whole, and its text cannot be edited.

---

[← Comments and markup](comments-and-markup.md) · [User guide](README.md) · [Checking spelling →](spelling.md)

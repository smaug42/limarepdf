[User guide](README.md) › Everyday tasks

# Scans and OCR

LimarePDF turns scans and photos into PDFs, shrinks and straightens scanned pages, and adds a searchable text layer
with built-in text recognition (OCR). It doesn't drive scanners: scan with your system's own scanning app, and open
the pictures in LimarePDF.

## Turn scans into a searchable PDF

1. Scan the pages with your system's scanning app, or take photos of them, as PNG, JPEG or TIFF files.
2. Choose **Make a PDF from images…** on the start screen (or **Insert > From images**, or ☰ > Make a PDF from
   images…) and pick the files. They open as a new document, one page per picture.
3. Optional: choose **Pages > Optimise**, which opens **Optimise scanned pages** in the inspector, and press
   **Optimise**, to make the file smaller and straighten tilted pages. See
   [Getting good results](#getting-good-results) for tilted pages, small print and faxes.
4. Choose **Pages > Recognise text**, which opens **Recognise text (OCR)** in the inspector, and press
   **Recognise**. The pages look the same, but their text can now be searched, selected and copied.
5. Close the tool with the × at the top of the inspector, and save.

A PDF that is already a scan works the same way: start at step 3. When a document's pages are scans without text,
a notice above the pages says so, with **Recognise text** and **Make text editable** buttons
([Making recognised text editable](#making-recognised-text-editable)). It goes once no page is a scan without text,
and comes back when an undo or Remove recognised text leaves scans without text again, unless you dismissed it.

To straighten tilted pages, optimise before recognising text: pages with text over them, such as recognised text,
aren't straightened. To straighten a page that was recognised already, remove its recognised text, optimise it,
then recognise it again ([Reading again and removing recognised text](#reading-again-and-removing-recognised-text)).
Recognising text doesn't need straight pages: a tilted page is read as well as a straight one
([Tilted pages](#tilted-pages)). Making its text editable straightens it.

## Importing images

- **Formats:** PNG, JPEG and TIFF, including multi-page, 1-bit and CCITT G4 TIFFs.
- **Page size:** from the image's resolution, or 150 dpi when the file has none.
- **Orientation:** pages are turned upright from the EXIF or TIFF orientation.
- **Quality:** JPEGs are embedded as they are, without recompression.
- **How many at once:** a picture file may take up to 2 GB once opened (a 300 dpi colour letter
  page takes about 25 MB; a JPEG counts as its file's size). Past that, nothing is added, and the
  message says so. The app counts each file on its own; the command line counts the pictures added
  together, so there, add fewer at a time.

Where: **Insert > From images** or ☰ > Make a PDF from images… (also on the start screen); Insert images in
**Pages > Insert pages**, the inspector, the right-click menu or ☰ > Pages; or drop images on the window. On the
command line: `limarepdf-cli images` and `limarepdf-cli insert-images`.

## Optimising scanned pages

Works on pages that are one image covering the page.

- **Storage:** black and white is stored as CCITT G4; greyscale and colour as JPEG, downsampled to 200 dpi by
  default. The resolution is kept in both directions: the scan is made smaller only until it reaches that resolution
  in whichever direction it has fewest pixels for its size on the page. "Automatic" chooses per page: black and
  white for text, else greyscale or colour. Text with letters too small for black and white, under 14 pixels tall
  (a fax, small print), stays greyscale, and keeps its resolution, at a JPEG quality of 90 or more.
- **Clean-up:** straightens tilts of up to 5° and removes specks. A page on its side is straightened by its lines,
  which run down it, and stays on its side. A tilt that moves a line less than 3 pixels from one end of it to the
  other is left: straightening blurs the page a little, which would cost more words than it saves.
- **Supported images:** raw or Flate greyscale and RGB, greyscale and RGB JPEG, and CCITT G4, including those with a
  colour profile or a calibration (CalGray, CalRGB). CMYK images, JBIG2, JPEG 2000, masked images and pages with
  other content are skipped, with the reason given.
- **Colours:** a scan with a colour profile or a calibration keeps it when it stays colour or stays grey, so its
  colours don't change. Made grey or black and white, it is made from its colours as they show.
- An image is replaced only when the result is smaller, or was straightened or cleaned.
- Pages with text, such as an OCR layer, are not straightened, so optimise before recognising text, or remove the
  recognised text first.
- Only the pages chosen change. A picture they share with other pages (or other parts of the document) stays as it
  was there, so the file then holds both; the report says when. A picture shared by several chosen pages is
  optimised once, as carefully as the most demanding of them needs: at the lowest resolution any of them shows it
  at, in either direction, and not straightened if any of them has text over it. The report lists the other pages as optimised with
  the first.

Where: **Pages > Optimise**, which opens the Optimise scanned pages tool in the inspector, for the selected pages
or all. It runs in the background and can be undone. On the command line: `limarepdf-cli optimize-scans`.

## Recognising text (OCR)

OCR adds an invisible text layer to scans and other pages without text, so they can be searched, selected and
copied. The page looks the same.

- **Which pages:** pages without text, and scans with a little text of their own, such as a page number, a Bates
  number or a stamp: a page with text is read when a picture covers at least half of it. Words read where the page's
  own text is are left out, so nothing is doubled, and searching, selecting and copying take in both. Other pages
  with text are skipped, and so are pages with recognised text unless they are read again. The report gives each
  skipped page's reason. On any page, a picture of text or another part of it can be read as an area
  ([Reading an area](#reading-an-area)).
- **Recognised text:** invisible text, as OCR adds it: LimarePDF's own, and other apps' such as OCRmyPDF's, also
  in a group (a form XObject), of its own or with the rest of a page, as an app arranging pages, such as one
  printing two to a sheet, puts a whole page in one. A line counts when all of it is invisible. Invisible text that
  cuts out a shape for what is drawn after it (clipping) is the page's own.
- **Languages:** one at a time, chosen in the tool's **Language** list (on the command line, `--lang`).
  LimarePDF remembers it, and reading an area uses it too.
  - **Latin letters**, the default: English, French, Spanish, German, Polish, Czech, Hungarian and others written
    in them, accents included, with signs such as €, £, °, © and ¿. A few come out as something like them: curly
    quotes and « » as straight quotes, … as three dots, and ť and ď, which fonts often draw with a mark like an
    apostrophe, as t and d'. ¡ isn't read. Vietnamese isn't read: most of its letters with two marks aren't among the
    model's.
  - **Chinese** (simplified and traditional) and **Japanese**, written without spaces, as they are. Old forms of
    some traditional characters come out as the forms used today: 爲 as 為, 靑 as 青, 吿 as 告.
  - **Korean**, written with spaces between words; **Cyrillic**: Russian, Ukrainian, Belarusian, Bulgarian,
    Serbian, Macedonian and others written in it; **Greek**, modern (monotonic); **Arabic**, read right to left,
    with its vowel signs (harakat) and its numbers in Western or Eastern Arabic digits (١٢٣), which read left to
    right, as Latin words among it do. Each is read with a language file you download and add once
    ([Adding a language file](#adding-a-language-file)). Greek's file has no long dashes (– and —), and Arabic's
    reads no full stops: they are left out.

  Each also reads Latin letters and digits among its own, as in names, codes and amounts, and Chinese and Japanese
  read numbers in circles, ① to ⑳, as lists and laws number their items. Korean reads many of them as plain
  numbers: ① as 1. A page in two scripts, such as Greek with Cyrillic, is read in the one chosen: the other comes
  out wrong. Not read: other scripts, such as Hebrew ([#337](https://github.com/smaug42/limarepdf/issues/337)),
  Thai or Devanagari, Chinese and Japanese written in columns (vertical text), and Greek with the accents of
  polytonic (older) writing.
- **How:** LimarePDF's own image processing finds the words, and PaddleOCR's recognition models read them: PP-OCRv6
  small, built into LimarePDF, for Latin letters, Chinese and Japanese, and its PP-OCRv5 models in the language
  files. A local (Sauvola) threshold decides black and white, so shadows and uneven lighting in phone photos are
  handled.
- **Text layer:** Helvetica for Western European text; a page with other letters (Polish, Czech, Hungarian, Greek
  or Cyrillic ones, for example) gets Liberation Sans, embedded. Chinese, Japanese, Korean and Arabic are written in
  a font installed on your computer that has their characters, such as Noto Sans CJK, Microsoft YaHei or Noto Sans
  Arabic, embedded: when none has them, LimarePDF says so before reading a page. Arabic is written as it shows, left
  to right, its letters unjoined, as no one sees them; search, copying and other apps read it right to left
  ([How text is read](reading-and-finding.md#how-text-is-read)).
- **Sizes:** lines printed at one size are written at one size, and a heading, fine print or a table's cells at
  their own, so apps that read text with Poppler keep a page's lines in order. Before, each line was written at a
  size from its own height, smaller without letters below the line, and those apps took lines of two columns out of
  order. A file recognised by an earlier version keeps the text it was given: read it again (**Read recognised
  pages again**, or `limarepdf-cli ocr --again`) to write it as now.
- **Turned pages:** a page scanned on its side or upside down is turned upright, as **Pages > Rotate** turns it,
  and read. The report says which pages were turned; the turn and the text are one undo step. A page with only a
  few words is left as it is: they don't show which way up it is. Only lines read surely one way or the other tell
  which way up a page is, so an ornate border or a pattern doesn't turn it.
- **Tilted pages:** a page scanned tilted by up to 5° is read as it is, as well as a straight one, and stays
  tilted. From 2°, the report says so; see [Tilted pages](#tilted-pages).
- **Grey fine print:** tiny grey text repeated in rows under the whole page, as on some security-printed forms, is
  painted out before the page is read, so a sharp scan's fine print isn't read as lines of its own. Print as small
  and as pale as it goes with it; larger grey print, such as a heading or a caption, stays. A band of fine print
  under only part of the text is read with it, as rows of words that aren't the page's text; blurred a little, as in
  a phone scan, neither is read.
- **Boxes and tables:** a line in a box whose border runs close round it, as on forms, and the cells of a ruled
  table are read as on open paper: the borders and rules are left out of what is read, so they are neither read
  with the words nor as lines of their own. Before, a border 2 to 4 points from a line was read as part of it
  ("the meeting starts t ine sharp"), a taller one as a garbled line of its own, and a table's grid as a word. A
  heavy border, a box round only a letter or two, and a box or table most of the page wide are read as before.
- **Light letters on a dark band,** as a heading, a table's header or a notice printed white on navy or black,
  are read as dark letters on paper are, in their place among the page's lines, on a band level or tilted, as
  wide as the page or only as tall as its lines. A band is taken for one when it is a flat, dark block holding
  three letters or more much lighter than it, its letters a third of it at most. Light letters on a photo or a
  shaded fill, only a little lighter than their band, or filling more of it, as heavy letters on a band barely
  taller than them, aren't read.
- **Lines whose letters touch:** two lines set so close that one's letters below the line meet the next one's
  above it, as in closely set italic, are read as two lines. Slanted print set closer still, 12-point lines 10
  points apart, can have two of its lines read as one ([#363](https://github.com/smaug42/limarepdf/issues/363)).
- **Small print beside larger text:** a line well under the page's size, such as a 6-point footer under 12-point
  text or a fax's notice, is read at its own size, in Latin letters, Cyrillic and Greek: on pages rendered at
  300 dpi, lines of 4 to 7 points under 12-point text were read whole. In other scripts it is left out or read as a
  few letters. A page all in small print is read at 5 points.
- **Not handled:** handwriting, vertical text. Text in a picture on a page with text of its own is read only as
  an area.
- **Reading order:** a table with wide gaps, or a form whose fields are far apart, can come out column by column, so
  copied text may not keep its rows together. Each word is still where it shows, so searching and selecting work.
  A page in two columns is read a column at a time, also with a gutter only two or three spaces wide, and so do
  apps that read text with Poppler, such as Evince, Okular and `pdftotext`. A gutter no wider than the spaces
  between words isn't told from them: such columns are read a row at a time.

Where: **Pages > Recognise text**, which opens the Recognise text (OCR) tool in the inspector, for the selected
pages or all. It runs in the background and can be undone. On the command line: `limarepdf-cli ocr`.

### Adding a language file

Korean, Cyrillic, Greek and Arabic are each read with a language file, PaddleOCR's recognition model for them (8 to
13 MB), which you download yourself: LimarePDF never connects to the internet.

1. In the Recognise text (OCR) tool, choose the language in the **Language** list. Until its file is added, a note
   gives the file's size, and **Recognise** and **Recognise an area** are greyed; a picture's **Recognise text**,
   and **Make text editable** wherever it is chosen, open this tool instead.
2. Choose **Download**: your browser downloads the file from Hugging Face, as `inference.onnx`.
3. Choose **Add language file…** and pick the file downloaded. LimarePDF checks it is the file published for one of
   the languages, by its size and SHA-256, and keeps a copy: the download can then be deleted.

The copy is kept in the `ocr-languages` folder of LimarePDF's settings folder (`~/.config/limarepdf/` on Linux,
`~/Library/Application Support/limarepdf/` on macOS, `%APPDATA%\limarepdf\` on Windows), and checked again each time
it is read: a file changed since it was added isn't read, and the message says to add it again. **Remove language
file**, shown once a file is added, deletes the copy.

On the command line, `limarepdf-cli ocr-language list` shows each language with where to download its file,
`limarepdf-cli ocr-language add inference.onnx` adds one, and `limarepdf-cli ocr-language remove korean` removes
one. The app and the command line share the folder.

### Tilted pages

A page scanned a little crooked, tilted by up to 5°, is read line by line as it is, as well as a straight page. The
page itself isn't straightened: it still shows as it was scanned, until its text is made editable, which
straightens it ([Making recognised text editable](#making-recognised-text-editable)).

- **Its text is written level.** Each line's recognised text runs straight across the page, at the height where
  the printed line crosses the middle of the page's text. The lines keep their order and spacing, as on a straight
  page, so apps read them in order and a table row by row. Text written sloping with the print, as some other OCR
  programs write it, is read out of order and with words in pieces by apps that read text with Poppler, such as
  Evince, Okular and `pdftotext`.
- **Highlights near the sides of the page sit a little off the print.** Over a sloping line, level text is on the
  print in the middle of the page, a little above it towards one side and a little below it towards the other.
  Searching and selecting highlight a word where its text is, so a word near the left or right of the page is
  highlighted a little above or below it. Tilted 2°, the words at the sides of text 16.5 cm (6.5 inches) wide, as
  on a letter or A4 page, are about 3 mm (8 points) off, most of the height of ordinary print; tilted 1°, about
  1.5 mm.
- **The report says so from 2°**, where that shows. In the app, the report after recognising text names each such
  page ("Page 4: tilted 3.3°.") and says how to straighten it; on the command line, the page's line says
  "page 4: tilted 3.3°, 46 lines, 312 words", and a note says how to straighten it.
- **To straighten a page,** remove its recognised text (**Remove recognised text** in the Recognise text (OCR)
  tool), optimise it with **Straighten tilted pages** on (**Pages > Optimise**), then recognise it again. On the
  command line: `remove-ocr`, `optimize-scans`, then `ocr`. Optimising before recognising text does the same in
  one go. The page and its text are then level, and highlights sit on the words. Making its text editable
  straightens it too, its recognised text moved with it. Straightening hardly changes how well the text is
  read: the test sheet tilted 1–5° read with 0.1–0.2% character errors as it was and optimised first, and
  scanned on a flatbed tilted about 3°, with 0.1–0.7% and 0.1–0.4% ([Accuracy and speed](#accuracy-and-speed)).

### Reading again and removing recognised text

- **Read recognised pages again,** a checkbox in the Recognise text (OCR) tool, reads pages with recognised text
  anew, for example after a poor read, and replaces their recognised text with the new read. A page keeps its old
  text when the new read finds none.
- **Remove recognised text,** a button in the same tool, takes the recognised text off the chosen pages. They look
  the same, and their own text stays.
- **In a group:** a group (a form XObject) holding recognised text and more is drawn as a copy without the text.
  The group itself stays for anything else drawing it, such as another page, and goes when the file is saved if
  nothing does. A group holding only recognised text goes.
- **To straighten a recognised page:** remove its recognised text, optimise it, then recognise it; or make its text
  editable, which straightens it.
- **Left as it is,** with the reason given: a page whose recognised text would be rewritten with a picture written
  inside its content (an inline image), which would be lost.

Each runs in the background and is one undo step. On the command line: `limarepdf-cli ocr --again` and
`limarepdf-cli remove-ocr`.

### Reading an area

Part of a page can be read on its own, such as a picture of text or a scanned table in an ordinary document,
whether the page has text of its own or not.

- **What is read:** the text inside the area, as the page shows it, at the same resolution as a whole page. Draw
  the area round whole lines: a word its edge cuts through is read in part, or not at all. Words read where the
  page's own text is are left out, as on a whole page.
- **Recognised text in the area:** recognised lines wholly inside it are replaced with the new read, or kept when
  the new read finds nothing. A recognised line crossing its edge is kept, and isn't read again. Lines in a group (a
  form XObject) are replaced too, the group drawn as a copy without them where the area is, as
  [removing](#reading-again-and-removing-recognised-text) does.
- **Several areas** given on the command line are read in one go and are one undo step. Where they overlap on a
  page, the lines they share are read once. In the app, each box is read on its own, one undo step each.
- **Turned and tilted text:** text in the area on its side or upside down isn't read, and the report says so:
  turn the page so the text reads upright (**Pages > Rotate**), read the area, then turn the page back if wanted.
  Tilted text is read as on a tilted page, and isn't reported.
- **Left as it is,** with the reason given: an area off the page, a page with text whose place LimarePDF can't
  tell, and a page with a picture written inside its content (an inline image) when the area holds recognised text
  to replace.

Where: **Pages > Recognise text ▾ > Recognise text in an area** (also in ☰ > Pages), or **Recognise an area** in
the Recognise text (OCR) tool, turns on a tool: drag a box over the text, and it is read in the background.
A note says how many words were read, with Undo and **Make text editable**, which makes the area's recognised
lines ordinary text ([A picture or an area](#a-picture-or-an-area)); when none were, a message says why. The tool
stays on for more boxes, until Esc, **Recognise an area** again or another tool. An area chosen while another task
runs isn't read: try again once that ends. For a picture, select it and choose **Recognise text** in the
inspector, which reads the picture's area. A drag with the read tool over a picture or a scan whose text isn't
recognised selects none of it: a note by the pointer says "Its text can't be selected until it is recognised.",
with **Recognise text**, which reads the picture. On the command line: `limarepdf-cli ocr --area PAGE:X,Y,W,H`,
in points from the page's top left as shown, repeated for more areas.

### Seeing and correcting recognised text

**View > Show > Show recognised text** (or ☰ > View > Show > Show recognised text) draws each recognised line's
text in blue over the print it was read from, the print faded under it. The text is drawn in the font it is
written in, Helvetica, stretched along the line as it is written, so a word read wrongly shows where it is.

<img src="images/recognised-text.png" width="460" alt="Scanned field notes with Show recognised text on: each line's recognised text in blue over the faded print. The first line, read as “Visited on 1” where the print says “Visited on 12”, is opened for correction in a box along it, its “1” selected and the printed 2 showing beside it, with the text toolbar above. “footbridge.”, a word the OCR was unsure of, is orange with a wavy line under it">

- **To correct a line,** double-click it. It opens where it is shown, drawn as it will be written, with the caret
  where you clicked and the word selected. With the arrow tool, selecting a line and choosing **Edit > Edit text**
  opens it too, the caret at its end.
- **↓ and ↑** keep the line and open the recognised line below or above, the caret where it was along the line.
- **Enter, Esc, Tab or clicking away** keeps it, one undo step a line. The line stays invisible and in place,
  stretched over its print as before, and searching finds the new text at once. Clearing a line removes it.
- **A line on its side or upside down** is corrected along it in the same way, drawn turned as it is written; ↓
  and ↑ go on to the lines below and above it as it reads. **A tilted line,** as some other OCR programs write it
  over a tilted scan, opens in a box over the line instead.
- **A line of Arabic** shows and opens in the order it is written, left to right, so its words read reversed, in a
  font installed on your computer that has Arabic letters, and Arabic can't be typed yet: a line read wrongly can be
  cleared, not corrected
  ([#342](https://github.com/smaug42/limarepdf/issues/342)).

With Show recognised text off, recognised text isn't drawn, and a double-click on a word offers to make the page's
text editable ([Editing a scan's text where it is](#editing-a-scans-text-where-it-is)); after **Not now** it
selects the word, as on any page. `limarepdf-cli objects` lists these lines as "(hidden)".

### Checking uncertain words

Recognising marks the words the OCR was unsure of, so you can check them rather than read every line against its
print. With Show recognised text on, they show in orange, with a wavy line under them as a word spelt wrongly has.
The Recognise report counts them, and the Recognise text (OCR) tool says how many are left. The marks are kept in
the file but never seen in it: other apps pass over them, and the text reads, searches and copies as it would
without them.

- **Pages > Recognise text ▾ > Check uncertain words** (also in the Pages menu, command search, and a button in
  the Recognise text (OCR) tool) goes through them from the page in front, each page as it reads: down the page, a
  table by its rows and columns of text each whole, as [selecting and copying](reading-and-finding.md#how-text-is-read)
  read it. It turns Show recognised text on and opens each word's line with the word selected. Type the correction,
  or leave the word as it is, and press **Enter**: the word counts as checked, its mark goes, and the next one
  opens, on through the pages and round to the first. **Esc**, or clicking away,
  stops; a word you didn't change keeps its mark. Each word checked is one undo step, with what you typed in its
  line.
- **Right-click a marked word** and choose **Accept word as read** to clear its mark alone.
- **A word corrected otherwise,** by double-clicking its line, loses its mark; the line's other words keep theirs.
  Deleting, redacting, removing or reading the text again takes the marks with their words, and
  [Remove hidden information](redaction.md#removing-hidden-information) with **Thumbnails and private application
  data** ticked removes them all.
- **Which words:** a word is marked when the model was less than 70% sure of one of its letters; Chinese and
  Japanese characters, which run together without spaces, are marked one by one. On the measure (below), this
  marked over half of the words read wrong (55%) and about 3 in 100 of those read right: about every other mark
  is a misread word. Clean print gets few marks (fewer than 2 words in 100), a poor fax many (30 in 100, as about
  that many of its words are misread). Ukrainian, Serbian, Arabic and Korean print gets more marks on words read
  right (13 to 18 in 100), as their models are less sure; Greek 8 in 100, Russian 3.

[Make text editable](#making-recognised-text-editable) writes marked words as they were read, without their marks,
and its report counts the ones not checked first; keeping the marks there is
[#375](https://github.com/smaug42/limarepdf/issues/375). `limarepdf-cli ocr` adds the count to each page's line
("…, 3 uncertain"), and `objects` names a recognised line's uncertain words on a line after it.

### Making recognised text editable

**Make text editable**, beside **Recognise** in the Recognise text (OCR) tool, turns a scan's recognised lines
into ordinary text, seen and edited as any page's, and takes their print out of the scan. Pages not recognised yet
are read first. Correct misread words before or after: before with
[Show recognised text](#seeing-and-correcting-recognised-text) and
[Check uncertain words](#checking-uncertain-words), after as any text.

<img src="images/editable-text.png" width="757" alt="Scanned field notes made editable: the heading in Helvetica bold and the lines in Times, ordinary text over the paper. The third line is opened for editing, “gauge” selected, with the text toolbar below it; the font box shows Times at 12 points, and the inspector shows Selected text, editing one line, font Times, PDF font Times-Roman">

- **The font:** each line is written in the font its print matches most closely, regular, bold, italic or bold
  italic, at the print's size and colour, each word where it was printed, and a word or run of words printed in
  another weight or slant of it in that one. Helvetica, Times and Courier come first, kept when they match about
  as closely as any other, as new text is written in them ([Add text](content-editing.md#add-text)): letters
  they lack in their Liberation face, embedded. Arial, Times New Roman and Courier New are as wide. Otherwise a
  line is written in an installed font, or in one of three LimarePDF has for old print: Old Standard and Crimson
  Pro for the serifs of old books, Archivo Narrow for the narrow sans print of faxes and forms. It is embedded
  cut down to the characters used, as an installed font chosen for new text is; a font whose licence forbids
  embedding is never used. The lines of a paragraph get one size, so it can be edited as a paragraph
  ([Edit a paragraph](content-editing.md#edit-a-paragraph)).
- **Standard fonts only:** **Use fonts besides the standard ones**, in the Recognise text (OCR) tool, is on to
  begin with and holds for every document. Off, lines are written in Helvetica, Times and Courier only, embedding
  none but their Liberation faces, and print in another typeface in the nearest of the three, or left
  recognised, as lines of Chinese, Japanese and Korean are. On the command line:
  `limarepdf-cli ocr-to-text --standard-fonts`.
- **Print in Helvetica, Times or Courier,** or in Arial, Times New Roman or Courier New, matches closely: on a
  test page of 48 lines in the three, scanned clean at 300 or 150 dpi, all 48 were made editable, 46 to 48 in
  their own weight and slant, and all 48 of a printed notice scanned at 300 dpi.
- **Print in other fonts** is written in the font that matches it best, in its own weight and slant, at a size
  that takes the line's width, or is left recognised when none comes close enough. On a test page of 48 lines in
  DejaVu Sans, Noto Serif and DejaVu Sans Mono, scanned clean at 300 or 150 dpi or tilted 1°, all 48 were
  written in their own weight and slant with those fonts installed; with only the three LimarePDF has, 44 to 46,
  40 to 45 in their own weight and slant; with the standard fonts only, 44 to 46, 40 to 44. Old book type
  varies: from more than half of a page's lines written, in a book of 1884, to all of them, in a magazine of
  1849; with the standard fonts only, from a quarter of that book's lines.
- **Bold and regular in one line,** as forms, invoices and letters print a bold label before its value, are
  written so: a word or run of words in the weight or slant of the line's font that its print matches clearly
  better than the line's. On a test page of seven such lines in 11-point Liberation Sans, on white and on a light
  blue band, scanned at 300 dpi, every word was written in its own weight, where each line was written in one.
  A figure or a word of one or two letters alone keeps its line's weight and slant: there is too little print to
  tell. Lines printed in one style are written as before: on the test pages above, with every font installed,
  every word in the same face. With only the three LimarePDF has, or the standard fonts only, 8 and 11 of their
  962 lines, of print in a font not installed and written in a weight or slant not its own, have some words in
  their own now; so have 5 lines of 35 real pages, old book type among them.
- **Print in Chinese, Japanese or Korean** is written in the installed font that has its characters and matches
  it best, regular or bold, each character where it was printed, or left recognised when none comes close
  enough; LimarePDF has no such font of its own. Noto Sans CJK and Noto Serif CJK match the common gothic and Ming
  print. On a test page in each language in Noto Sans CJK, scanned clean at 300 or 150 dpi, tilted 2.5° or
  photocopied, 311 of the 312 lines were written with it installed. The same pages in Noto Serif CJK with it
  installed: 152 of 159 clean, 78 of 79 tilted, and photocopied, their thin strokes broken, 20 of 85. Print in
  other typefaces, such as Kai and FangSong, matches neither closely, and so did most of 17 real notices, laws and
  leaflets: 32 of their 471 lines were written. With no font installed that has the language's characters, pages
  still to be read aren't read, and the message names one to install.
- **The scan:** each written word's print is filled with the colour of the paper round it, and the picture is
  stored again as it was (JPEG as JPEG, black and white as CCITT G4), or JBIG2 as CCITT G4 and JPEG 2000 as JPEG.
  The rest of the page stays as it was scanned: pictures, signatures, stamps, rules, and the lines left. A
  picture that another page shows too is kept as it was there. A JPEG is stored a little above its own quality,
  so a page with most of its lines left can grow, by up to a fifth; the pages measured otherwise shrank, by up
  to nine tenths.
- **Lines on a tint,** a shaded band, light or dark, or a highlight over some of their words, are written as on
  white paper: each word's print is filled with the tint round it, so the band and the highlight stay, and a box's
  border round a line stays too, as does a table's ruling. Light letters on a dark band are written in their own
  colour, such as white on navy, and their print is filled with the band's. On a test page of 37 lines on bands,
  highlights, boxes and a ruled table, in grey and in colour, all 37 were written at 300 or 150 dpi, where 23 were
  before, and 31 photocopied, where 27 were; on one with bands only as tall as their lines, all 34, where 26 were.
- **A tilted page is straightened first,** as Optimise straightens one: turned about its middle by the slope of
  its lines, when that moves a line 3 pixels or more from one end to the other. The picture is turned and its
  print taken out at once, so a JPEG is stored again only once; the corners the turn uncovers are filled with the
  colour of the paper, where Optimise fills them white. The recognised text turns with the print: a line left
  recognised stays on its print, a correction made to it is kept, and nothing is read again. The report says by
  how much: "Page 3: straightened 2.5°." in the app, "page 3: straightened 2.5°, 46 lines made editable" on the
  command line. A page is left tilted, its lines written level as before, when its picture doesn't cover it or
  can't be changed, when it has text of its own, such as a Bates number, which would no longer be where it
  shows, or when its recognised text is in a group (a form XObject); the report gives its tilt and why
  ("tilted 2.5°, not straightened: the page has text of its own"). Recognising text doesn't straighten a page.
- **Lines left recognised** stay invisible over their print, searchable as before. The report gives each with its
  reason: printed on a photo or a pattern, such as a dot screen ("its print isn't on plain paper"), in a
  typeface no font matches ("its print doesn't match a font closely enough"), its print not found under its
  recognised text, most often on a page left tilted ("its print wasn't found under its recognised text"), too
  small to match, running into other marks, running down the page or not straight across it, in a script written
  right to left or with joined letters, such as Arabic, with characters Liberation's fonts don't have, in Chinese,
  Japanese or Korean with no installed font that has its characters ("no font on this computer has …, such as
  Noto Sans CJK SC"), or printed in a picture LimarePDF can't change, such as one inside a group (a form XObject).
- **Tilted pages,** straightened first, have their lines written as a straight page's: of the test page's 48,
  46 to 48 tilted 1° or 2.5°, and 47 or 48 photocopied (tilted a little and blurred). A page left tilted leaves
  more, towards its sides ([Tilted pages](#tilted-pages)).
- **Faxes** leave more lines: written were from 17 of a fax's 50 lines to 48 of 69 (with the standard fonts only,
  from 4 of 29 to 37 of 69). Straightened, a fax's coarse print matches a font a little less closely: the one
  with 69 lines, tilted 0.3°, left 1 to 4 more of them recognised.
- **Look the pages over afterwards:** a word written where its print was misread, or in the nearest font, shows
  now. The report counts the words marked uncertain that weren't checked before
  ([Checking uncertain words](#checking-uncertain-words)). The whole change is one undo step.

It runs in the background, for the selected pages or all, about 2 seconds a page on a 6-core machine, 4 for a page
still to be read, and 1 to 2 seconds more for a page straightened. Trying other fonts takes about an eighth longer,
a third with many installed. Chinese, Japanese
and Korean take about 2 seconds a page too, 4 to 5 for a page still to be read. On the command line:
`limarepdf-cli ocr-to-text`.

#### A picture or an area

A picture of text in an ordinary document, such as a pasted cutting or a photographed table, or any part of a
page, can be made editable on its own, whether the page has text of its own or not. Select the picture and choose
**Make text editable** in the inspector, or choose **Make text editable** in the note after recognising a picture
or an area ([Reading an area](#reading-an-area)).

<img src="images/picture-text.png" width="765" alt="A report page with a picture of a typed gauge log under its own text, the picture selected; the inspector, headed Image, shows Replace image…, Recognise text and Make text editable">

- **What is written:** the recognised lines wholly inside the picture or the area, as on a whole page, their print
  taken out of the picture under them. The page's own text, recognised lines outside the area and other pictures
  are left as they were.
- **Not recognised yet:** an area with no recognised line inside it is read first, as Recognise text reads it.
- **Tilted text** isn't straightened: its lines are written level where they were printed, as on a page left
  tilted.
- **A note** says how many lines were made editable, in which fonts, and why any were left as they were, with
  Undo: reading and writing are one undo step. When none was made editable, it says why ("no text found besides
  the page's own").
- **A picture written inside the page's content** (an inline image) can't be changed, and has no Make text
  editable.

On the command line: `limarepdf-cli ocr-to-text --area PAGE:X,Y,W,H`, as for `ocr --area`, repeated for more
areas.

#### Editing a scan's text where it is

A double-click on a scan's print, or **Edit > Edit text** and a click on it, makes that page's text editable as
above, and opens the line clicked: after a double-click with its word selected, after Edit text with the caret
where you clicked. On a page whose text was recognised, a click on a recognised line does this; on a page with no
text, a click anywhere on it. On a page with text of its own, such as a scan with a stamped number or a report
with a picture of text in it, a click on a picture whose text isn't recognised makes that picture's text editable,
as [A picture or an area](#a-picture-or-an-area) does, the page's own text left as it is.

- **The first time in a document,** a question by the click asks first ("Make this picture's text editable?" on a
  picture). **Make editable** makes the page's or picture's text editable, and from then on each one's text is
  made editable at once as editing starts on it. **Not now** changes nothing, and isn't asked again in that
  document, for pages or pictures: a double-click selects a word, and Edit text adds new text, as on any page. Esc
  or a click elsewhere puts the question away, to be asked next time.
- **A note** says how many lines were made editable, in which fonts, and why any were left as scanned, with Undo:
  each page's change is one undo step. When no line could be made editable, the note says why and no line opens.
  The scan notice above the pages updates, or goes once no page is a scan without text.
- **Insert > Text** still adds new text on a scan, and with
  [Show recognised text](#seeing-and-correcting-recognised-text) on, a double-click still corrects the recognised
  text instead.
- **The scan notice** has a **Make text editable** button too, for every page of the document at once.

### Getting good results

- **Tilted pages:** optimising first isn't needed: a tilted page is read as well as a straight one, other apps read
  its text in order too, and making its text editable straightens it. To keep a page as an image with
  searchable text, straight and its highlights exactly on the words, optimise it first with Straighten tilted
  pages on, worth it from about 2°, where the report says a page is tilted ([Tilted pages](#tilted-pages)).
- **Small print:** scan at 300 dpi, and optimise with **Store as** Automatic: it keeps letters too small for black
  and white greyscale at their resolution. A page all in 5-point print read 99.3% of its words optimised, against
  99.6% as it was. Stored as Greyscale, a page is made smaller to the **Image resolution**, 200 dpi by default: for
  small print, set it to 300 dpi (`--max-dpi 300` on the command line).
- **Faxes and other scans under 150 dpi:** optimise them with **Store as** Automatic or Greyscale, not Black and
  white: Automatic keeps their pages greyscale, their letters too small for black and white. Made black and white,
  they lost about a third of the words read, and up to nearly half.
- **Ordinary print:** 150 dpi is enough. A clean page read as well at 100 and 150 dpi as at 300.
- **Forms on patterned backgrounds:** recognise them without optimising first. Optimised, twelve of fourteen such
  forms read the same, but the two from one phone's scanning app lost one and four points of words found.
- **Forms to fill in:** **Detect fields** recognises a scanned form's text itself, to name the fields it makes
  ([Detect fields](making-forms.md#scans)). Optimise a tilted form first, with Straighten tilted pages on, for
  its fields to sit squarely on its lines and boxes.

### Accuracy and speed

Two measures are used. Character errors are the share of the true text's characters misread, missed or added:
lower is better. A straight quote counts as the curly quote or « » it stands for, and three dots as …, as LimarePDF
writes them. Words found is the share of the true words read, in any order: higher is better. Tesseract 5.5, a
widely used open-source OCR program, read the same pages with its model for each page's language, for comparison.

**A clean test sheet:** the two-page notice in `tools/ocr-sheet/`, rendered at 300 dpi, and printed on a laser
printer and scanned with a phone's scanning app (at 244 dpi).

| Page | Character errors | Scanned | Tesseract, rendered |
| --- | --- | --- | --- |
| English: a letter with a table, a receipt, an email and a web address | 1.7% | 1.6% | 0.7% |
| French, Spanish, German, Polish, Czech and Hungarian, and signs such as € and ° | 0.4% | 0.4% | 1.8% |

On each page, 99% of the words were found. On the English page, most of the character errors are the receipt's
total read before the rest of its row. The rest are small slips: a space added in "45.00", a letter left out of a
word, the word "a" left out. On the other page, ¡ was missed and ť and ď were read as t and d'.

**Old books:** ten scanned pages from Wikisource, against their proofread text.

| Pages | Character errors | Tesseract |
| --- | --- | --- |
| Three pages of an 1884 French book | 0.5–1.1% | 0.6–1.1% |
| A page of an 1849 French magazine | 0.4% | 0.5% |
| Three pages of two old Spanish books | 0.3–1.3% | 0.2–1.6% |
| Three pages of an 1895 German journal | 0.6–1.9% | 0.5–0.8% |

Optimising first changed them by a point at most, either way. Most of the German journal's errors are its footnote
numbers, small raised digits, read as ¹, an apostrophe or another digit, or left out.

**Faxes:** five faxed forms from the FUNSD dataset, greyscale at about 90 dpi, with their fax headers.

| | Words found |
| --- | --- |
| Recognised as they are | 57–79% |
| Optimised first, Automatic | 57–79% |
| Optimised first, Greyscale | 57–79% |
| Optimised first, Black and white | 35–56% |
| Tesseract | 56–76% |

On average, 70% of the words were found as they are, and 69% optimised first, Tesseract 64%. Four of the faxes read
as well as Tesseract or better; on the fifth, 57% against 64%, most of the words missed are its logo's and the
small print of its address and services.

**Scanners and phones:** letters, bills and forms scanned by their owner. Their true text isn't known, so they were
scored against Tesseract's reading: the share of its words LimarePDF found too. That says how closely the two agree,
not how right either is.

| Scans | Words found |
| --- | --- |
| Office scanners at 150 dpi | 84–98% |
| Office scanners at 200–300 dpi | 74–93% |
| A flatbed scanner at 300 dpi | 59–99% |
| A flatbed scanner, greyscale at 150 dpi | 37–46% |
| A phone's scanning app, a plain printed page | 90% |
| An office copier, forms on patterned security backgrounds | 69–92% |
| Flatbed scanners, forms on patterned security backgrounds | 39–68% |
| Phones' scanning apps, forms on patterned security backgrounds | 15–98% |

Patterned backgrounds read worst: of fourteen such forms, half agreed on 58% of the words or more. Tesseract, the
yardstick here, reads such backgrounds no better (below). One phone scan of a photocopied card with textured bands
was tried earlier: all its body text and headings were read, plus a few short junk lines from the texture.

**Patterned backgrounds:** both pages of the test sheet printed over made-up security backgrounds
(`tools/ocr-sheet/patterns.py`): crossing waves, light, dense and dark; a guilloche rosette; a dot screen with VOID
in larger dots; waves over a colour gradient; microprint, text under a point high; and grey fine print, 3-point text
over the whole page, light and darker, and in a band across part of it. Each was rendered at 300 dpi, made to look
like a phone scan (a little blur, uneven light, noise and JPEG), and given a phone app's document look (its contrast
pushed), and recognised as it was.

| Background | Rendered | Phone scan | Document look | Tesseract, rendered |
| --- | --- | --- | --- | --- |
| None, to compare | 99% | 99% | 99–100% | 87–95% |
| Light or dense waves, waves over a gradient, the rosette, the dot screen, microprint | 99–100% | 99–100% | 99–100% | 87–95% |
| Dark waves | 98–99% | 99% | 99–100% | 0% |
| Grey fine print | 99% | 99–100% | 99% | 87–95% |
| Darker grey fine print | 99–100% | 99% | 99% | 22–25% |
| A band of grey fine print | 85–90% | 99% | 99–100% | 86–95% |

Optimised first, the dark waves read 98–99% as phone scans and with the document look. Words read that aren't on
the page stayed at two in a hundred or fewer, one on the plain page, except with the band of fine print: rendered
sharp, it is read as text, one and a half to three times as many words again as the page has, optimised first or
not. Blurred a little, as in a phone scan, it isn't. Fine print under the whole page is painted out
before the page is read ([#335](https://github.com/smaug42/limarepdf/issues/335)).

**Engraved certificates:** three stock certificates of 1918 and 1921 from Wikimedia Commons, pictures at 200 and
300 dpi with guilloche borders, underprints and small italic script, against their text typed out from the
pictures: 18–32% of the words found, Tesseract 7–12%.

**Tilted and turned pages:** the English page of the test sheet, rendered at 300 dpi and tilted, or turned on its
side or upside down. Its text was read back by LimarePDF, and by Poppler's `pdftotext` as the tables above were,
and scored in character errors. Poppler reads the upright page's text with 1.7%, most of them the receipt's total
out of place, where LimarePDF reads it with 0.2%.

| Page | Read by LimarePDF | Read by Poppler | Optimised first, read by Poppler |
| --- | --- | --- | --- |
| Tilted 0.5° or −0.5° | 0.1–0.3% | 1.5–3.4% | 0.0–3.3% |
| Tilted 1° | 0.1% | 1.6% | 0.1% |
| Tilted −1° | 0.2% | 5.0% | 3.3% |
| Tilted 2.5° | 0.1% | 1.8% | 3.3% |
| Tilted 4° | 0.2% | 1.8% | 1.6% |
| Tilted 5° | 0.2% | 1.8% | 1.7% |
| On its side or upside down | 0.2% | 1.7% | 1.6% |
| On its side or upside down, and tilted 2.5° | 0.1% | 1.6–1.8% | 1.6–3.3% |

Each way, 99% of the words or more were found. Tilted −1°, Poppler reads the receipt and the line under it a
column at a time.

**Flatbed scans of the test sheet:** both pages printed on a laser printer and scanned on a flatbed scanner at
300 dpi in greyscale, with the scanner's own straightening and turning off, scored as above.

| Scan | Read by LimarePDF | Read by Poppler | Optimised first, read by Poppler |
| --- | --- | --- | --- |
| English page, straight | 0.2% | 1.6% | 1.6% |
| English page, tilted 0.6° | 0.1% | 3.2% | 1.7% |
| English page, tilted 3.3° or −3.5° | 0.1% | 1.5–1.6% | 1.6–1.8% |
| English page, on its side or upside down | 0.1–0.2% | 1.5–3.2% | 1.6–1.7% |
| English page, upside down and tilted 2.9° | 0.1% | 1.5% | 1.7% |
| Other page, straight or upside down | 0.6% | 0.6% | 0.3–0.4% |
| Other page, tilted 2.7° | 0.7% | 0.7% | 0.4% |

Each way, 98% of the words or more were found. Tilted 0.6°, and on one of its sides, Poppler reads the receipt and
the line under it a column at a time.

The old book pages and the faxes, turned on their side either way or upside down, were turned upright and read as
they were upright: as they were scanned, the book pages within 0.2 points of their character errors and the faxes
within 0.9 points of their words found. Optimised first, the book pages were within 1.1 points, and the faxes read as
they did upright or better: one, straightened 0.35°, found 69% of its words upright and 70–72% turned.

**Other languages, a test page:** a page of a story, a constitution or a law in each language, set in a Noto font at
12 pt, rendered at 300 and 150 dpi, tilted 2.5°, and made to look like a photocopy (tilted a little, blurred, with
grain and specks).

| Language | 300 dpi | 150 dpi | Tilted 2.5° | Photocopy | Tesseract, 300 dpi |
| --- | --- | --- | --- | --- | --- |
| Russian | 0.3% | 0.1% | 0.2% | 0.2% | 0.6% |
| Ukrainian | 0.4% | 0.3% | 0.3% | 0.1% | 1.4% |
| Greek | 0.1% | 0.1% | 0.1% | 0.1% | 1.4% |
| Chinese, simplified | 0.2% | 0.2% | 0.0% | 0.2% | 3.9% |
| Chinese, traditional | 1.2% | 1.2% | 1.2% | 1.2% | 9.0% |
| Japanese | 0.7% | 0.7% | 0.7% | 0.5% | 1.3% |
| Korean | 1.3% | 1.2% | 1.2% | 3.0% | 64% |
| Arabic | 3.5% | 3.5% | 3.5% | 3.9% | 16.5% |

98–100% of the words were found, Korean's 87–96% and Arabic's 97–99%. Optimising first changed them by 0.4 points
at most, Korean's 1.2, either way. Traditional Chinese's errors include old forms read as today's (爲 as 為).
Tesseract's Korean model wrote a space between every syllable and read some as Chinese characters, so its figure
says little. Arabic's errors are nearly all its full stops, which aren't read, and its commas, which Poppler puts at
the start of the word after them ([How text is read](reading-and-finding.md#how-text-is-read)): its letters were
read all but a few vowel signs.

**Other languages, real scans:** pages from Wikisource and other public archives, against their proofread or
published text. Text was read back by Poppler, as above.

| Pages | Character errors | Tesseract |
| --- | --- | --- |
| Russian: eight pages of four books of 1922–1927 | 0.7–8.9% | 1.3–19.6% |
| Ukrainian: seven pages of three books of 1923–1929 and a 1930 magazine | 0.7–8.6% | 1.1–12.5% |
| Serbian: two pages of two old books | 2.2–4.2% | 3.8–4.1% |
| Greek: four pages of the Government Gazette, 1987–1999, in two columns | 1.0–8.8% | 4.6–35.0% |
| Greek, polytonic: two pages of books of 1881 and 1924 | 13.1–15.2% | 6.4–7.8% |
| Chinese, simplified: five government documents of 1977–2019 | 0.7–3.1% | 6.1–22.2% |
| Chinese, traditional: a page of a 1990 law and of a 1992 court judgement | 2.3–21.6% | 31.3–99.1% |
| Japanese: five city notices of 2008–2024 | 10.9–32.1% | 18.4–81.6% |
| Korean: five pages of a 1990s leaflet, a 2001 booklet and a 2024 decree | 2.9–26.0% | 63.3–100.2% |
| Arabic: eight pages of five books of 1908–1926 | 5.2–25.9% | 10.9–51.3% |

- **The Japanese notices'** published text gives their digits full-width (１２３), where they were read as
  ordinary ones (123), which counts here as an error: with that set aside, 2.9–18.2%, Tesseract 4.4–75.3%.
- **Polytonic Greek** isn't supported: its letters are read, but not its accents. With accents set aside, 3.9–5.4%,
  Tesseract 5.4–6.1%; only 24–33% of the words were found with their accents.
- **The Greek Gazette's two columns** are read a column at a time, by LimarePDF and by Poppler alike. Three of the
  pages have 1–2% character errors; the fourth, from 1987, whose gutter is only two or three spaces wide, 8.8%, most
  of them letters of its worn print read as others. Before, Poppler took lines of the columns out of order
  (1.2–43.9%), and the 1987 page's lines were run across its gutter (about 70% in either reader).
- **The Arabic pages'** full stops and commas count against them as on the test page, but most of their errors are
  letters of the old type read as others or left out: 37–83% of the words were found, Tesseract 26–64%. A page of
  the 1926 history of Kuwait is a small picture, about 160 dpi, which optimising keeps greyscale: 15.6% optimised,
  against 16.3% as it was. Before, optimising made it black and white, which wore away its strokes: 46.6%.
- **The worst pages:** a poorly printed 2001 Korean booklet (20.4–26.0%), many of its words read with spaces between
  their syllables; another page of the history of Kuwait (25.9%), its lines curved; the Taipei judgement (21.6%),
  whose margin line numbers aren't in its published text. The judgement is tilted 0.2°, and Poppler reads its lines
  a little out of order beside those numbers: read back by LimarePDF, 15.3%, with the same words found.
- **A 1929 Ukrainian textbook's** italic block, whose lines touch, is read line by line: 1.9–3.7%, where it was read
  as one line (13.5–15.8%). Its letter-spaced words are read as words, but many of their letters are left out.
- **The 2024 Korean decree** is a small picture, 606 × 710 pixels, which optimising keeps greyscale: 10.4%
  optimised, against 14.6% as it was. Before, optimising made it black and white, which wore away the letters'
  thin strokes: 50.6%.

Pages in these languages took 1.7–6.0 seconds each, the Greek Gazette's large pages of small print 8.6–9.9, start-up
and loading the language file included.

On pages made with ImageMagick, an earlier measure found 0.4–1.7% character errors on clean 300 dpi text, 4–14% on
blurred and noisy pages and 0–1.2% under strong shadows. Real scans read worse than those made-up pages.

Speed: about 2.5 seconds a page, from 1.0 to 3.6, on a 6-core machine, start-up included, and 4 seconds for a
large magazine page. A page upside down, or on its side with its top to the right, takes about 0.7 seconds more: it
is read a second time, turned round. A phone scan of a patterned form takes about 2.8 seconds, the pattern taken off
first, and a sharp page under grey fine print about 2.7, the fine print painted out first; with a band of it, up to
9 seconds, the band read too. Pages run in parallel.

## How this was tested

Importing, optimising and OCR have automated tests. OCR was measured with `tools/ocr-accuracy.py` on the test
sheet, also tilted and turned, rendered, scanned on a flatbed and printed over made-up patterned backgrounds, public
scans with known text (old French, Spanish and German books and faxes, also turned, and engraved certificates), real
office, flatbed and phone scans, and, for the other languages, a test page in each and public scans with known text
(Russian, Ukrainian, Serbian, Greek, Chinese, Japanese, Korean and Arabic), as above. Where uncertain words are
marked was chosen on the same pages, each word read lined up with the true text. The app's inspector tools for
these weren't clicked through. The full record is in [Testing](developer/testing.md#scanning-and-ocr).

## Licence of the OCR model

The recognition model (`crates/limarepdf-core/models/text-recognition.onnx`, with its list of characters) is
PaddleOCR's PP-OCRv6 small by PaddlePaddle, licensed [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0) and
included unmodified. The language files for Korean, Cyrillic, Greek and Arabic are PaddleOCR's PP-OCRv5 mobile
recognition models for them, also Apache 2.0: LimarePDF includes their lists of characters, unmodified, but not
the models, which you download. See `crates/limarepdf-core/models/README.md`, shipped as `OCR-MODEL.md` in release
archives. With its inference code, OCR adds about 25 MB to each binary.

---

[← Headers, footers, watermarks and stamps](headers-footers-watermarks.md) · [User guide](README.md) · [Export and printing →](export-and-printing.md)

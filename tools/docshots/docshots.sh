#!/bin/bash
# The user guide's screenshots (docs/images), taken from the release app on a virtual X display.
#
#   tools/docshots/docshots.sh OUT [NAME...]          the pictures NAME (default: all) into OUT/NAME.png
#   tools/docshots/docshots.sh OUT try FILE STEP...   one run, to find click points: OUT/try.png
#
# Build first (`cargo build --release`); B and C name other app and command-line binaries. Needs Xvfb,
# xrandr, xdotool, ImageMagick 7 and the DejaVu Sans Bold (the window tour's numbers), DejaVu Serif,
# Liberation Serif and Liberation Sans fonts. The made-up report and form (mkreport.py; the form also as
# printed, without fields, for Detect fields, and as made for Adobe Reader alone, filled in; the survey's
# contacts, with phone numbers, email addresses and dates, for Redaction by pattern), the field notes
# scanned for the Recognised text and Editable text pictures, the report page with a gauge log pictured in
# it for the Picture text and Picture crop ones, two photos for Reduce file size, and the report with custom
# properties and its copyright for Document properties and More metadata go into OUT/fix.
# Each run starts its own display, and the app with settings and recovery folders of its own (OUT/cfg-*,
# removed after): the light theme, LimarePDF's teal, "Pat Example" as the name for comments, and Sam Lee's
# typed signatures and initials saved. The app's output goes to OUT/app-NAME.log. Only the Digital signatures
# picture has digital IDs (made-up ones, in OUT/signed-cfg); only the Rulers, grid and guides one shows
# the rulers and the grid, in millimetres (OUT/rulers-cfg), only the Indents and spacing one the rulers
# in inches with Paragraph on (OUT/para-cfg), and the Resize pages one has its lengths in millimetres
# whatever the region (OUT/resize-cfg). The window is 1000 x 660 points at scale 2
# (2000 x 1320 pixels); the guide shows each picture at half its width, so it displays at scale 1's size.
#
# Look at each picture before copying it into docs/images: when a control moves, so does its click point
# (find the new one with `try` and s: steps). The dates the app writes are the computer's.
#
# Steps (window pixels; the window is at 0,0):
#   k:KEYS     keys, as xdotool names them     t:TEXT     type TEXT
#   c:X,Y      click                           m:MOD,X,Y  click with MOD held (shift, ctrl)
#   2:X,Y      double-click                    r:X,Y      right-click
#   h:X,Y      move the pointer only
#   d:X1,Y1,X2,Y2  drag
#   w:X,Y,N    wheel down N notches            u:X,Y,N    wheel up N notches
#   p:SECONDS  wait                            s:NAME     a picture now, OUT/try-NAME.png (try only)
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
B=${B:-$ROOT/target/release/limarepdf}
C=${C:-$ROOT/target/release/limarepdf-cli}
[ $# -ge 1 ] || { sed -n 3,4p "$0" | cut -c3-; exit 2; }
[ -x "$B" ] || { echo "docshots.sh: no app at $B (build it, or set B)" >&2; exit 1; }
[ -x "$C" ] || { echo "docshots.sh: no command-line app at $C (build it, or set C)" >&2; exit 1; }
mkdir -p "$1"
OUT=$(cd "$1" && pwd)
shift
W=2000 H=1320 SCREEN=2400x1600

# ---- Fixtures (all made up) ----
mkdir -p "$OUT/fix" "$OUT/raw" "$OUT/cfg/limarepdf"
python3 -I "$HERE/mkreport.py" "$OUT/fix/field-report.pdf"
python3 -I "$HERE/mkreport.py" "$OUT/fix/plain.pdf" --plain
python3 -I "$HERE/mkreport.py" "$OUT/fix/review.pdf" --review
python3 -I "$HERE/mkreport.py" "$OUT/fix/form.pdf" --form
python3 -I "$HERE/mkreport.py" "$OUT/fix/form-flat.pdf" --flat
python3 -I "$HERE/mkreport.py" "$OUT/fix/form-xfa.pdf" --xfa
python3 -I "$HERE/mkreport.py" "$OUT/fix/contacts.pdf" --contacts
# organise.pdf: 12 pages, the plain report, the one with comments, then the plain one twice. form-filled.pdf:
# the site visit request filled in but for Notes. form-pages.pdf: the site visit request with a blank page after
# it, for Copy fields to other pages.
"$C" merge "$OUT/fix/plain.pdf" "$OUT/fix/field-report.pdf" "$OUT/fix/plain.pdf" "$OUT/fix/plain.pdf" \
  -o "$OUT/fix/organise.pdf" >/dev/null
"$C" insert-blank "$OUT/fix/form.pdf" -o "$OUT/fix/form-pages.pdf" --after 1 >/dev/null
"$C" form fill "$OUT/fix/form.pdf" -o "$OUT/fix/form-filled.pdf" --set "name=Pat Example" \
  --set "organisation=Riverside Field Studies Centre" --set "email=pat@example.org" \
  --set "station=Station 7 (below the weir)" --set date=2026-11-12 --set visitors=4 --set safety=on \
  --set samples=on >/dev/null
printf 'theme = light\naccent_colour = limarepdf\ncomment_name = Pat Example\n' > "$OUT/cfg/limarepdf/settings.txt"
printf 'signature = type 1 Sam Lee\nsignature = type 4 Sam Lee\ninitials = type 1 SL\n' \
  > "$OUT/cfg/limarepdf/signatures.txt"

# signed: the plain report signed on page 3 by Pat Example and then Sam Lee, with made-up digital IDs
# (password made-up-pass-1) that OUT/signed-cfg's settings trust, as OUT/fix/field-report-signed.pdf.
signed() {
  local cfg=$OUT/signed-cfg
  rm -rf "$cfg" "$OUT/fix/signed-1.pdf" "$OUT/fix/field-report-signed.pdf"
  cp -r "$OUT/cfg" "$cfg"
  printf 'made-up-pass-1\n' > "$OUT/fix/pw"
  (
    export XDG_CONFIG_HOME=$cfg
    for who in "Pat Example" "Sam Lee"; do
      "$C" id create --name "$who" --organisation "Northern Water Survey" --password-file "$OUT/fix/pw"
    done
    "$C" sign "$OUT/fix/plain.pdf" -o "$OUT/fix/signed-1.pdf" --id "Pat Example" --page 3 \
      --rect 72,680,200,46 --reason Reviewed --password-file "$OUT/fix/pw"
    "$C" sign "$OUT/fix/signed-1.pdf" -o "$OUT/fix/field-report-signed.pdf" --id "Sam Lee" --page 3 \
      --rect 340,680,200,46 --reason Approved --style 2 --password-file "$OUT/fix/pw"
    "$C" trust add "$OUT/fix/field-report-signed.pdf" --signature 1
    "$C" trust add "$OUT/fix/field-report-signed.pdf" --signature 2
  ) >/dev/null
}

# scanned: made-up typed field notes drawn as a soft 150 dpi scan (its specks seeded, so it comes out the
# same each time), made a PDF and recognised, as OUT/fix/field-notes.pdf. The OCR reads the date's "12" as
# "1".
scanned() {
  local lines=(
    "Visited on 12 November 2026 with four visitors from the"
    "Riverside Field Studies Centre. The river was high and"
    "brown after two days of rain, and the gauge read 1.42 m."
    "Samples were taken at the bank and from the footbridge."
    "Turbidity was well above the autumn average; nitrate"
    "was close to last month's reading. The new fence by the"
    "outfall is finished, and the path is open again."
    ""
    "Next visit: 26 November, weather permitting."
  )
  local args=(-font DejaVu-Serif-Bold -pointsize 20 -annotate +150+240 "Northern Water Survey"
    -font DejaVu-Serif -pointsize 13 -annotate +150+300 "Field notes, Station 7 (below the weir)" -pointsize 12)
  local l y=800
  for l in "${lines[@]}"; do
    [ -z "$l" ] || args+=(-annotate +150+$((y / 2)) "$l")
    y=$((y + 75))
  done
  magick -seed 2 -size 1275x1650 -units PixelsPerInch -density 150 xc:gray95 -fill gray20 "${args[@]}" \
    -blur 0x1.4 -attenuate 0.5 +noise Gaussian -colorspace Gray -depth 8 "$OUT/fix/field-notes.png"
  "$C" images "$OUT/fix/field-notes.png" -o "$OUT/fix/field-notes-scan.pdf" >/dev/null
  "$C" ocr "$OUT/fix/field-notes-scan.pdf" -o "$OUT/fix/field-notes.pdf" >/dev/null
}

# printed: the field notes printed in Liberation Serif, their heading in Liberation Sans Bold, drawn as a
# 300 dpi scan (its specks seeded), made a PDF and made editable, as OUT/fix/field-notes-editable.pdf.
printed() {
  local lines=(
    "Visited on 12 November 2026 with four visitors from the"
    "Riverside Field Studies Centre. The river was high and"
    "brown after two days of rain, and the gauge read 1.42 m."
    "Samples were taken at the bank and from the footbridge."
  )
  local args=(-font Liberation-Sans-Bold -pointsize 16 -annotate +300+480 "Northern Water Survey"
    -font Liberation-Serif -pointsize 12 -annotate +300+600 "Field notes, Station 7 (below the weir)")
  local l y=760
  for l in "${lines[@]}"; do
    args+=(-annotate +300+$y "$l")
    y=$((y + 70))
  done
  magick -seed 2 -size 2550x3300 -units PixelsPerInch -density 300 xc:gray96 -fill gray15 "${args[@]}" \
    -blur 0x0.8 -attenuate 0.3 +noise Gaussian -alpha off -colorspace Gray -depth 8 "$OUT/fix/field-notes-printed.png"
  "$C" images "$OUT/fix/field-notes-printed.png" -o "$OUT/fix/field-notes-printed.pdf" >/dev/null
  "$C" ocr-to-text "$OUT/fix/field-notes-printed.pdf" -o "$OUT/fix/field-notes-editable.pdf" --pages all \
    >/dev/null
}

# pictured: page 1 of the report with a typed gauge log in its chart's place, the log drawn as a 300 dpi
# scan (its specks seeded) in Liberation Serif under a Liberation Sans Bold heading, as
# OUT/fix/gauge-log.pdf.
pictured() {
  local lines=(
    "12 November: 1.42 m, brown and fast after rain."
    "19 November: 1.18 m, clearing; nitrate as before."
    "26 November: 0.97 m, clear. The new fence is done."
    "3 December: 0.88 m, clear; samples taken at the bank."
  )
  local args=(-font Liberation-Sans-Bold -pointsize 13 -annotate +60+110 "Gauge log, Station 7 (below the weir)"
    -font Liberation-Serif -pointsize 12)
  local l y=230
  for l in "${lines[@]}"; do
    args+=(-annotate +60+$y "$l")
    y=$((y + 80))
  done
  magick -seed 3 -size 1350x600 -units PixelsPerInch -density 300 xc:gray96 -fill gray15 "${args[@]}" \
    -blur 0x0.8 -attenuate 0.3 +noise Gaussian -alpha off -colorspace Gray -depth 8 "gray:$OUT/fix/gauge-log.gray"
  python3 -I "$HERE/mkreport.py" "$OUT/fix/gauge-log.pdf" --picture "$OUT/fix/gauge-log.gray"
}

# photos: two made-up photos, 2400 x 1600 at 300 dpi (soft seeded plasma, saved as JPEG), a page each, as
# OUT/fix/photos.pdf.
photos() {
  local n
  for n in 1 2; do
    magick -seed $((n + 4)) -size 2400x1600 plasma:fractal -blur 0x6 -units PixelsPerInch -density 300 \
      -quality 92 "$OUT/fix/photo-$n.jpg"
  done
  "$C" images "$OUT/fix/photo-1.jpg" "$OUT/fix/photo-2.jpg" -o "$OUT/fix/photos.pdf" >/dev/null
}

# properties: the plain report with a subject and keywords, three custom properties, its copyright and two other
# XMP fields, as OUT/fix/properties.pdf.
properties() {
  "$C" set-info "$OUT/fix/plain.pdf" -o "$OUT/fix/properties-1.pdf" \
    --subject "Water levels and samples, autumn 2026" --keywords "river; gauge; samples" >/dev/null
  "$C" metadata set "$OUT/fix/properties-1.pdf" -o "$OUT/fix/properties.pdf" --custom "Project=Weir survey" \
    --custom "Station=7" --custom "Reviewed by=Sam Lee" --field "photoshop:AuthorsPosition=Field officer" \
    --field "xmpRights:Marked=True" --field "dc:rights=© 2026 Northern Water Survey" \
    --field "xmpRights:WebStatement=https://example.org/rights" --field "dc:source=Gauge log, Station 7" \
    --field "dc:contributor=Sam Lee; Alex Kim" >/dev/null
  rm -f "$OUT/fix/properties-1.pdf"
}

# shot PICTURE FILE STEP...: runs the app on FILE, takes the steps, and saves the window as PICTURE. The
# app's settings are a copy of SETTINGS (default OUT/cfg).
shot() {
  local picture=$1 file=$2
  shift 2
  local cfg steps display xvfb name status=0
  cfg=$(mktemp -d "$OUT/cfg-XXXX")
  cp -r "${SETTINGS:-$OUT/cfg}/." "$cfg/"
  steps=$(mktemp "$OUT/steps-XXXX")
  printf '%s\n' "$@" > "$steps"
  # PICTURE is a path (OUT/raw/NAME.png), so NAME is its file's name.
  name=$(basename "$picture" .png)
  # A display of its own: Xvfb takes the first free number itself and gives it (-displayfd) once it
  # listens; its output goes to OUT/xvfb-NAME.log. -noreset: an X server resets when its last client
  # leaves, and while the app started, each xdotool looking for its window was the last; an app
  # connecting during a reset found no display ("the app showed no window": 6 starts of 120 with the
  # polling, none of 120 with -noreset; docs/developer/testing.md).
  display=$(mktemp "$OUT/display-XXXX")
  Xvfb -displayfd 3 -noreset -screen 0 "${SCREEN}x24" -nolisten tcp 3>"$display" >"$OUT/xvfb-$name.log" 2>&1 &
  xvfb=$!
  for _ in $(seq 100); do
    [ -s "$display" ] && break
    kill -0 $xvfb 2>/dev/null || break
    sleep 0.1
  done
  if [ ! -s "$display" ]; then
    echo "docshots.sh: the virtual display didn't start; its output ($OUT/xvfb-$name.log):" >&2
    tail -n 20 "$OUT/xvfb-$name.log" >&2
    kill $xvfb 2>/dev/null || true
    rm -rf "$cfg" "$steps" "$display"
    return 1
  fi
  # The desktop's bus at a socket that isn't there: the app can't read the desktop's accent or settings.
  # The app's output goes to OUT/app-NAME.log, kept to tell why when it shows no window (#395).
  DISPLAY=":$(head -n 1 "$display")" B=$B FILE=$file CFG=$cfg STEPS=$steps PICTURE=$picture W=$W H=$H \
    SCREEN=$SCREEN NOBUS="unix:path=$cfg/no-such-bus" LOG="$OUT/app-$name.log" HERE=$HERE bash -c '
    set -u
    . "$HERE/steps.sh"
    full_monitor "$SCREEN"
    env -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=$NOBUS WINIT_X11_SCALE_FACTOR=2 \
      XDG_CONFIG_HOME=$CFG XDG_STATE_HOME=$CFG/state "$B" "$FILE" >"$LOG" 2>&1 &
    app=$!
    win=
    for _ in $(seq 300); do
      win=$(xdotool search --name LimarePDF 2>/dev/null | head -1) && [ -n "$win" ] && break
      kill -0 $app 2>/dev/null || break
      sleep 0.1
    done
    [ -n "$win" ] || {
      echo "docshots.sh: the app showed no window; the end of its output ($LOG):" >&2
      tail -n 20 "$LOG" >&2
      kill $app 2>/dev/null
      exit 1
    }
    sleep 1.5
    xdotool windowmove $win 0 0 windowsize $win $W $H
    sleep 1
    xdotool windowfocus --sync $win
    xdotool mousemove $((W / 2)) $((H - 12)) click 1
    sleep 0.5
    steps "$STEPS" "${PICTURE%.png}"
    sleep 0.8
    grab "$PICTURE"
    kill $app
  ' || status=$?
  # Gone before the next picture's display starts.
  kill $xvfb 2>/dev/null || true
  wait $xvfb 2>/dev/null || true
  rm -rf "$cfg" "$steps" "$display"
  return $status
}

# crop NAME GEOMETRY: OUT/raw/NAME.png cut to GEOMETRY (W x H + X + Y) as OUT/NAME.png.
crop() {
  magick "$OUT/raw/$1.png" -crop "$2" +repage -strip -define png:compression-level=9 "$OUT/$1.png"
}

# markers NAME X,Y...: OUT/NAME.png numbered, 1 at the first point and so on: white DejaVu Sans Bold digits
# on #D9480F discs 46 pixels across, ringed in white.
markers() {
  local name=$1 n=0 p x y args=()
  shift
  for p in "$@"; do
    n=$((n + 1))
    IFS=, read x y <<< "$p"
    magick -size 60x60 xc:none -fill white -draw "circle 30,30 30,58" -fill '#D9480F' -draw "circle 30,30 30,53" \
      \( -background none -fill white -font DejaVu-Sans-Bold -pointsize 30 label:$n -trim +repage \) \
      -gravity center -composite "$OUT/marker-$n.png"
    args+=("$OUT/marker-$n.png" -geometry +$((x - 30))+$((y - 30)) -composite)
  done
  magick "$OUT/$name.png" "${args[@]}" -strip -define png:compression-level=9 "$OUT/$name.png"
  rm -f "$OUT"/marker-*.png
}

if [ "${1:-}" = try ]; then
  [ $# -ge 2 ] || { echo "docshots.sh: try needs a file" >&2; exit 2; }
  file=$2
  shift 2
  shot "$OUT/try.png" "$file" "$@"
  exit
fi

# ---- The pictures ----
take() {
  case "$1" in
    # Comments view; Alex Kim's note selected on the page and a reply typed into its Reply box (left as a
    # draft); its card clicked, End, then Up four times to Alex Kim's highlight (which has Sam Lee's reply),
    # so the list scrolls with that card at the top; the card clicked; the page scrolled back up two notches.
    comments)
      shot "$OUT/raw/comments.png" "$OUT/fix/review.pdf" p:1.5 c:34,520 p:1 c:1399,940 p:1 c:1745,865 p:0.5 \
        "t:Done: it now says Results." p:0.5 c:270,1120 p:0.5 k:End p:0.5 k:Up p:0.4 k:Up p:0.4 k:Up p:0.4 \
        k:Up p:0.6 c:270,520 p:0.5 u:1000,800,2 p:0.5 h:1000,40 p:0.5
      crop comments 2000x966+0+282 ;;
    # The field notes printed and made editable, zoomed in twice and scrolled a notch; a double-click on the
    # third line's "gauge", which opens the line in Times with the word selected.
    editable-text)
      printed
      shot "$OUT/raw/editable-text.png" "$OUT/fix/field-notes-editable.pdf" p:2 c:1803,1290 p:0.8 c:1803,1290 \
        p:2 w:960,700,1 p:1.5 2:1090,708 p:1 h:1000,40 p:0.6
      crop editable-text 1514x690+486+150 ;;
    # The report with its properties, custom properties and copyright (properties()); the document's inspector
    # with Properties opened and scrolled three notches, to the dates, the custom properties and the buttons;
    # the inspector alone.
    document-properties)
      properties
      shot "$OUT/raw/document-properties.png" "$OUT/fix/properties.pdf" p:2 c:1698,577 p:1.5 h:1000,40 \
        p:0.6 w:1790,900,3 p:1 h:1000,40 p:0.6
      crop document-properties 410x976+1590+282 ;;
    # Forms and sign > Fill and sign, the tool pinned, the first saved signature put down, then Date and
    # Tick from the Fill and sign menu (the notice above the page pushes the page down after the first
    # item), then the compact ribbon so the pane shows down to Marks.
    fill-and-sign)
      shot "$OUT/raw/fill-and-sign.png" "$OUT/fix/plain.pdf" p:1.5 c:1056,126 p:0.5 c:396,224 p:1 c:1866,333 \
        p:0.5 c:720,960 p:0.8 c:536,224 p:0.6 c:556,418 p:0.5 c:1030,1135 p:0.8 c:536,224 p:0.6 c:590,606 \
        p:0.5 c:1000,846 p:0.8 c:1950,124 p:0.8 h:1000,40 p:0.5
      crop fill-and-sign 1670x1004+330+228 ;;
    # The site visit request filled in but for Notes, as in forms; the inspector alone, headed Form field.
    form-field)
      shot "$OUT/raw/form-field.png" "$OUT/fix/form-filled.pdf" p:2 c:1503,342 p:1 c:1060,1187 p:0.8 \
        "t:We will arrive by minibus at about 10:00" p:0.5 h:1000,40 p:0.5 k:period
      crop form-field 410x520+1590+282 ;;
    # The site visit request filled in but for Notes; the form notice closed, Notes clicked and typed into.
    # The full stop is typed last: the text cursor blinks from the last change, so the picture, about 1.2
    # seconds later, catches it on.
    forms)
      shot "$OUT/raw/forms.png" "$OUT/fix/form-filled.pdf" p:2 c:1503,342 p:1 c:1060,1187 p:0.8 \
        "t:We will arrive by minibus at about 10:00" p:0.5 h:1000,40 p:0.5 k:period
      crop forms 1260x968+330+282 ;;
    # The plain report, the rulers shown in inches and Paragraph on (settings of their own, OUT/para-cfg);
    # a double-click on the second paragraph's "two", which opens the paragraph with the word selected,
    # Ctrl+M for a half-inch indent, then "1.5 lines" from the command search; End, and the pointer left on
    # the paragraph under the indent markers (with the pointer off it, the first line gets a second, thin
    # outline, as the line in editable-text has: #436). The ruler's markers and the inspector's Indents and
    # spacing.
    indents-and-spacing)
      rm -rf "$OUT/para-cfg"
      cp -r "$OUT/cfg" "$OUT/para-cfg"
      printf 'text_editing = paragraphs\nrulers = shown\nunits = inches\n' >> "$OUT/para-cfg/limarepdf/settings.txt"
      SETTINGS=$OUT/para-cfg shot "$OUT/raw/indents-and-spacing.png" "$OUT/fix/plain.pdf" p:1.5 2:745,806 \
        p:1.2 k:ctrl+m p:0.8 k:ctrl+shift+p p:0.8 "t:1.5 lines" p:0.8 k:Return p:1 k:End p:0.5 h:598,850 p:0.5
      crop indents-and-spacing 1680x912+320+282 ;;
    # The report's "Peak after the August storms" text box selected, its options in the inspector.
    inspector)
      shot "$OUT/raw/inspector.png" "$OUT/fix/field-report.pdf" p:1.5 c:1232,976 p:0.5
      crop inspector 1000x880+1000+282 ;;
    # The report as it opens, the whole window.
    limarepdf)
      shot "$OUT/raw/limarepdf.png" "$OUT/fix/field-report.pdf" p:1.5 h:1000,40 p:0.5
      crop limarepdf 2000x1320+0+0 ;;
    # The site visit request being made: the form notice closed, Forms and sign > Create fields > Signature
    # field, the page scrolled two notches, a click below Notes for a signature field of the usual size, named
    # "signature" (Enter), then Create fields open again over the outlined fields.
    making-forms)
      shot "$OUT/raw/making-forms.png" "$OUT/fix/form.pdf" p:2.5 c:1503,342 p:1 c:1056,126 p:1 c:1105,216 \
        p:0.8 c:1110,614 p:0.8 w:960,800,2 p:1 c:713,962 p:1 t:signature p:0.5 k:Return p:0.8 c:1105,216 \
        p:0.8 h:1000,40 p:0.6
      crop making-forms 1696x940+304+160 ;;
    # The site visit request with a blank page after it; the form notice closed, Forms and sign > Create
    # fields > Button, the page scrolled two notches, a click below Notes for a button of the usual size, named
    # "start over" (Enter); the inspector scrolled down, its Label typed over with "Start over" (Enter), then
    # Add action > Reset the form and Add action > Go to a page (the next page), the inspector scrolled to its
    # foot each time; the page's right side and the inspector.
    making-forms-button)
      shot "$OUT/raw/making-forms-button.png" "$OUT/fix/form-pages.pdf" p:2.5 c:1503,342 p:1 c:1056,126 p:1 \
        c:1105,216 p:0.8 c:1110,558 p:0.8 w:960,800,2 p:1 c:1100,962 p:1 "t:start over" p:0.5 k:Return p:0.8 \
        w:1790,900,10 p:1 c:1795,851 p:0.5 k:ctrl+a "t:Start over" k:Return p:0.8 c:1740,1047 p:0.8 \
        c:1730,652 p:0.8 w:1790,900,10 p:1 c:1740,1047 p:0.8 c:1730,708 p:0.8 w:1790,900,10 p:1 h:1000,40 p:0.6
      crop making-forms-button 1340x974+660+282 ;;
    # The site visit request with a blank page after it; the form notice closed, Forms and sign > Form fields,
    # date clicked in the view (on screen, so the page stays where it is: #460), then date right-clicked on the
    # page and Copy fields to other pages…; the window as it opens, with what it chooses the first time.
    making-forms-copy-pages)
      shot "$OUT/raw/making-forms-copy-pages.png" "$OUT/fix/form-pages.pdf" p:2.5 c:1503,342 p:1 c:1056,126 \
        p:1 c:1354,216 p:1.2 c:168,736 p:1 r:960,778 p:1 c:1160,440 p:1 h:1000,40 p:0.6
      crop making-forms-copy-pages 984x720+508+300 ;;
    # The site visit request as printed, without fields; Forms and sign > Create fields > Detect fields…,
    # Detect (All pages), then OK to the message: the fields made, listed in the Form fields view and numbered
    # on the page.
    making-forms-detect)
      shot "$OUT/raw/making-forms-detect.png" "$OUT/fix/form-flat.pdf" p:2.5 c:1056,126 p:1 c:1105,216 p:1 \
        c:1080,690 p:1 c:1165,931 p:3 c:1165,812 p:1 h:1000,40 p:0.6
      crop making-forms-detect 1560x974+0+282 ;;
    # The site visit request; the form notice closed, Forms and sign > Form fields: the fields listed in tab
    # order beside the page, each numbered on it.
    making-forms-order)
      shot "$OUT/raw/making-forms-order.png" "$OUT/fix/form.pdf" p:2.5 c:1503,342 p:1 c:1056,126 p:1 \
        c:1354,216 p:1.2 h:1000,40 p:0.6
      crop making-forms-order 1560x974+0+282 ;;
    # As making-forms-order, then station clicked in the view (the drop-down list selected with the arrow) and
    # the inspector scrolled two notches, to its look and first options; the inspector alone.
    making-forms-properties)
      shot "$OUT/raw/making-forms-properties.png" "$OUT/fix/form.pdf" p:2.5 c:1503,342 p:1 c:1056,126 p:1 \
        c:1354,216 p:1.2 c:168,684 p:1 w:1790,900,2 p:1 h:1000,40 p:0.6
      crop making-forms-properties 410x974+1590+282 ;;
    # As making-forms-order, then date clicked in the view (on screen, so the page stays where it is: #460),
    # and visitors and the safety checkbox Shift+clicked on the page: the inspector for the three, their size
    # Mixed.
    making-forms-several)
      shot "$OUT/raw/making-forms-several.png" "$OUT/fix/form.pdf" p:2.5 c:1503,342 p:1 c:1056,126 p:1 \
        c:1354,216 p:1.2 c:168,736 p:1 m:shift,1250,778 p:0.8 m:shift,856,858 p:1 h:1000,40 p:0.6
      crop making-forms-several 2000x950+0+282 ;;
    # Minimal from the window's top right, then Tools; the window's top right corner.
    minimal)
      shot "$OUT/raw/minimal.png" "$OUT/fix/field-report.pdf" p:1.5 c:1890,46 p:1 c:1690,116 p:0.8 \
        h:1000,40 p:0.5
      crop minimal 880x1120+1120+0 ;;
    # As document-properties, then More metadata…: the copyright and description, the other fields of the
    # Description group, Add a field and the templates; the dialog alone.
    more-metadata)
      properties
      shot "$OUT/raw/more-metadata.png" "$OUT/fix/properties.pdf" p:2 c:1698,577 p:1.5 h:1000,40 p:0.6 \
        w:1790,900,3 p:1 c:1768,1133 p:1.5 h:1000,40 p:0.6
      crop more-metadata 1208x1184+396+72 ;;
    # Organise pages from the status bar on the 12-page document, the cards a step smaller (four to a row),
    # and pages 2 and 4 ticked.
    organise)
      shot "$OUT/raw/organise.png" "$OUT/fix/organise.pdf" p:2 c:1450,1290 p:1.5 k:ctrl+minus p:1 c:477,794 \
        p:0.5 c:1173,794 p:0.5 h:1000,40 p:0.5
      crop organise 1532x970+58+280 ;;
    # Page 1 of the report with a typed gauge log pictured in it; a click on the picture, away from its
    # text, selects it, its options in the inspector.
    picture-text)
      pictured
      shot "$OUT/raw/picture-text.png" "$OUT/fix/gauge-log.pdf" p:2 c:1060,1170 p:1 h:1000,40 p:0.6
      crop picture-text 1620x915+380+300 ;;
    # As picture-text, then the floating bar's Crop image, the crop's bottom handle dragged up past the last
    # line and its right handle (now at the part's middle) in: the picture and its bar.
    picture-crop)
      pictured
      shot "$OUT/raw/picture-crop.png" "$OUT/fix/gauge-log.pdf" p:2 c:1060,1170 p:1 c:709,803 p:1 \
        d:817,1191,817,1104 p:0.8 d:1128,1010,1045,1010 p:0.8 h:1000,40 p:0.6
      crop picture-crop 860x450+390+760 ;;
    # The plain report; from the command search (Ctrl+Shift+P), Add a polygon with Fill ticked and three
    # corners clicked, the last double-clicked; Add a cloud with Fill unticked, a box dragged round the
    # second paragraph; Add a polyline with Arrowhead ticked, four points, the last double-clicked; then a
    # click inside the triangle: its round corner handles, box handles and turn handle, and the inspector's
    # Outline, Fill and Cloudy border. The page's zoom follows the inspector's width, so the corners are
    # clicked at 68 % and the rest at 61 %.
    polygons-and-clouds)
      shot "$OUT/raw/polygons-and-clouds.png" "$OUT/fix/plain.pdf" p:1.5 k:ctrl+shift+p p:0.8 \
        t:"add a polygon" p:0.8 k:Return p:1 c:1565,390 p:0.6 c:1080,640 p:0.5 c:1340,640 p:0.5 \
        2:1210,830 p:1 k:ctrl+shift+p p:0.8 t:"add a cloud" p:0.8 k:Return p:1 c:1459,390 p:0.6 \
        d:470,688,905,762 p:1 k:ctrl+shift+p p:0.8 t:"add a polyline" p:0.8 k:Return p:1 c:1459,448 \
        p:0.6 c:540,900 p:0.5 c:740,850 p:0.5 c:900,920 p:0.5 2:1040,800 p:1 c:1127,650 p:1 h:1000,40 p:0.6
      crop polygons-and-clouds 1630x680+370+282 ;;
    # The plain report; from the command search, Add a callout: a click on "targets" at the end of the first
    # paragraph for its point, a click in the margin for its box, "Check these figures" typed, Esc; then Add
    # a rectangle with Fill ticked, dragged beside the second paragraph and turned 30° by Alt+→ twice: its
    # handles along its own sides, the turn handle, and the inspector's Outline, Fill and Cloudy border. The
    # callout is placed at 71 % and the rest at 61 %, the zoom following the inspector's width.
    callouts-and-turned-shapes)
      shot "$OUT/raw/callouts-and-turned-shapes.png" "$OUT/fix/plain.pdf" p:1.5 k:ctrl+shift+p p:0.8 \
        t:"add a callout" p:0.8 k:Return p:1 c:930,712 p:0.6 c:1120,560 p:0.8 t:"Check these figures" \
        p:0.6 k:Escape p:1 k:ctrl+shift+p p:0.8 t:"add a rectangle" p:0.8 k:Return p:1 c:1459,390 p:0.6 \
        d:1020,720,1240,830 p:1 k:alt+Right p:0.6 k:alt+Right p:1 h:1000,40 p:0.6
      crop callouts-and-turned-shapes 1630x680+370+282 ;;
    # Two photos; Select > Select, move and resize objects, the first photo clicked, the inspector's Crop
    # image, its right handle dragged in to under half, Esc, then Reduce file size from the command search
    # (Ctrl+Shift+P): its window, at Print, worked out. The window is 840 points high, so the dialog shows
    # whole.
    reduce-file-size)
      photos
      H=1680 SCREEN=2400x1800 shot "$OUT/raw/reduce-file-size.png" "$OUT/fix/photos.pdf" p:2 c:1672,214 p:1 \
        c:1520,334 p:0.8 c:960,800 p:1 c:1730,456 p:1 d:1534,794,1200,794 p:0.8 k:Escape p:0.5 \
        k:ctrl+shift+p p:0.8 t:reduce p:0.8 k:Return p:4 h:1000,40 p:0.6
      crop reduce-file-size 944x1530+528+134 ;;
    # The scanned field notes; View > Appearance > Show > Show recognised text, then a double-click on the
    # date's misread "1", which opens its line with the "1" selected.
    recognised-text)
      scanned
      shot "$OUT/raw/recognised-text.png" "$OUT/fix/field-notes.pdf" p:2 c:1392,118 p:0.6 c:1790,216 p:0.6 \
        c:1750,282 p:0.6 c:1370,278 p:0.8 2:645,642 p:0.8 h:1000,40 p:0.6
      crop recognised-text 920x550+330+430 ;;
    # Protect; "twelve monitoring stations" selected and Mark redaction > Mark for redaction; then Mark
    # redaction and a box dragged over the header's "Northern Water Survey" (left selected); the toast
    # left to go.
    redaction)
      shot "$OUT/raw/redaction.png" "$OUT/fix/plain.pdf" p:1.5 c:1258,126 p:0.5 d:504,665,749,665 p:0.5 \
        c:332,224 p:0.6 c:444,341 p:0.8 c:172,224 p:0.6 d:1122,505,1302,538 p:0.8 h:1000,40 p:4
      crop redaction 1670x780+330+282 ;;
    # The survey's contacts, in a taller window so all 7 matches show; Mark patterns for redaction from the
    # command search: Search results with Find: Patterns and the kinds ticked, the phone numbers, addresses
    # and dates found, ticked; the two dates unticked, to be kept, so the button marks 5.
    redaction-patterns)
      H=1680 SCREEN=2400x1800 shot "$OUT/raw/redaction-patterns.png" "$OUT/fix/contacts.pdf" p:1.5 \
        k:ctrl+shift+p p:0.8 t:"mark patterns" p:0.8 k:Return p:2 c:101,1410 p:0.5 c:101,1493 p:0.6 \
        h:1000,40 p:0.6
      crop redaction-patterns 1590x1270+0+282 ;;
    # The plain report, Pages > Page setup ▾ (folded at this width) > Resize; A4 chosen from the Paper list,
    # and 15 mm typed in each margin (in millimetres whatever the region, settings of their own,
    # OUT/resize-cfg): the inspector's Resize pages.
    resize-pages)
      rm -rf "$OUT/resize-cfg"
      cp -r "$OUT/cfg" "$OUT/resize-cfg"
      printf 'units = millimetres\n' >> "$OUT/resize-cfg/limarepdf/settings.txt"
      SETTINGS=$OUT/resize-cfg shot "$OUT/raw/resize-pages.png" "$OUT/fix/plain.pdf" p:2 c:859,119 p:1 \
        c:1585,216 p:1 c:1680,282 p:1.2 c:1635,449 p:0.8 c:1580,797 p:0.8 c:1555,785 k:ctrl+a t:15 \
        k:Return p:0.5 c:1555,847 k:ctrl+a t:15 k:Return p:0.5 c:1555,909 k:ctrl+a t:15 k:Return p:0.5 \
        c:1555,971 k:ctrl+a t:15 k:Return p:0.5 h:1000,40 p:0.6
      crop resize-pages 660x790+1340+282 ;;
    # The report page with the gauge log pictured in it, the rulers and the grid shown in millimetres
    # (settings of their own, OUT/rulers-cfg); an upright guide dragged from the left ruler to the left
    # margin and a level one from the top ruler to the gauge log's top, the pointer then past the rulers'
    # ends: the rulers' corner and the page's top left.
    rulers-grid-guides)
      pictured
      rm -rf "$OUT/rulers-cfg"
      cp -r "$OUT/cfg" "$OUT/rulers-cfg"
      printf 'rulers = shown\ngrid = shown\nunits = millimetres\n' >> "$OUT/rulers-cfg/limarepdf/settings.txt"
      SETTINGS=$OUT/rulers-cfg shot "$OUT/raw/rulers-grid-guides.png" "$OUT/fix/gauge-log.pdf" p:2 \
        d:340,700,544,700 p:0.8 d:1000,300,1000,929 p:0.8 h:1700,40 p:0.5
      crop rulers-grid-guides 960x960+320+282 ;;
    # Comments view; Alex Kim's note clicked on the page (the inspector opens, so the page zooms to fit the
    # narrower view and the notes move), then Sam Lee's and Pat Example's with Shift: the three framed
    # together, their cards marked, the inspector headed 3 comments.
    several-comments)
      shot "$OUT/raw/several-comments.png" "$OUT/fix/review.pdf" p:1.5 c:34,520 p:1 c:1399,940 p:0.8 \
        m:shift,1252,453 p:0.6 m:shift,1176,555 p:0.8 h:1000,40 p:0.5
      crop several-comments 2000x966+0+282 ;;
    # The signed copy; Signatures in the banner, for the Digital signatures view.
    signatures-panel)
      signed
      SETTINGS=$OUT/signed-cfg shot "$OUT/raw/signatures-panel.png" "$OUT/fix/field-report-signed.pdf" p:2 \
        c:1368,348 p:1
      crop signatures-panel 1480x840+0+282 ;;
    # The site visit request made for Adobe Reader alone, filled in; the notice's Show answers: the Form
    # fields view listing its answers by section, beside the placeholder page, the inspector counting them.
    xfa-answers)
      shot "$OUT/raw/xfa-answers.png" "$OUT/fix/form-xfa.pdf" p:2.5 c:1345,343 p:1.2 h:1000,40 p:0.6
      crop xfa-answers 2000x974+0+282 ;;
    # The report as it opens, numbered: the commands, the thumbnails, the page, the inspector, the bottom bar.
    window-tour)
      shot "$OUT/raw/window-tour.png" "$OUT/fix/field-report.pdf" p:1.5 h:1000,40 p:0.5
      crop window-tour 2000x1320+0+0
      markers window-tour 1600,118 344,598 1120,880 1750,1181 760,1287 ;;
    *) echo "docshots.sh: no picture called $1" >&2; return 1 ;;
  esac
}

ALL="callouts-and-turned-shapes comments document-properties editable-text fill-and-sign form-field forms
  indents-and-spacing inspector limarepdf making-forms making-forms-button making-forms-copy-pages
  making-forms-detect making-forms-order making-forms-properties making-forms-several minimal more-metadata
  organise picture-crop picture-text polygons-and-clouds
  recognised-text redaction redaction-patterns reduce-file-size resize-pages rulers-grid-guides several-comments
  signatures-panel window-tour
  xfa-answers"
for name in ${@:-$ALL}; do
  take "$name"
  echo "$OUT/$name.png"
done

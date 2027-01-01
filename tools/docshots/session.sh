#!/bin/bash
# One LimarePDF window kept running on a virtual X display, to use the release app as someone would, a step at a
# time, looking between steps: a click-through such as #355's.
#
#   tools/docshots/session.sh DIR start FILE   the app on FILE (give it a copy: saving writes to it)
#   tools/docshots/session.sh DIR do STEP...   docshots.sh's steps, then the screen as DIR/now.png (half size)
#   tools/docshots/session.sh DIR shot NAME    the screen as DIR/NAME.png (full size)
#   tools/docshots/session.sh DIR open FILE    the app closed and started again on FILE, its settings kept
#   tools/docshots/session.sh DIR stop         the app, its bus and the display closed
#
# B names another app binary (default target/release/limarepdf). The window is 1000 x 660 points at scale 2, at
# 0,0 on a 2400 x 1600 screen; step coordinates are screen pixels (twice now.png's). s:NAME saves DIR/shot-NAME.png.
#
# The app never reaches the desktop: it runs with a clean environment on its own display, with settings, state,
# data, cache and runtime folders of its own under DIR (emptied by start), and a message bus of its own, where the
# GTK desktop portal answers, so a file chooser opens on the virtual display. A link the app opens goes to
# DIR/opened.txt instead of a browser. The app's output goes to DIR/app.log.
#
# A click on the very pixel the pointer was on when a file chooser opened is lost once the chooser has closed:
# winit (X11) sends no move back to where it last had the pointer, so the app takes the click where the pointer
# came back in. A mouse never lands on that pixel again first; here, click elsewhere first, or a pixel off.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
B=${B:-$ROOT/target/release/limarepdf}
[ $# -ge 2 ] || { sed -n 4,8p "$0" | cut -c3-; exit 2; }
mkdir -p "$1"
DIR=$(cd "$1" && pwd)
cmd=$2
shift 2
W=2000 H=1320 SCREEN=2400x1600
STATE=$DIR/session.env

die() { echo "session.sh: $*" >&2; exit 1; }

# run CMD...: CMD in the session's clean environment, on its display and bus.
run() {
  env -i HOME="$HOME" USER="${USER:-}" LANG="${LANG:-C.UTF-8}" PATH="$DIR/bin:/usr/local/bin:/usr/bin:/bin" \
    DISPLAY="$DISPLAY" XAUTHORITY="$DIR/xauth" DBUS_SESSION_BUS_ADDRESS="unix:path=$DIR/run/bus" \
    XDG_RUNTIME_DIR="$DIR/run" XDG_CONFIG_HOME="$DIR/cfg" XDG_STATE_HOME="$DIR/state" XDG_DATA_HOME="$DIR/data" \
    XDG_CACHE_HOME="$DIR/cache" XDG_CURRENT_DESKTOP=GNOME BROWSER="$DIR/bin/opened" NO_AT_BRIDGE=1 \
    WINIT_X11_SCALE_FACTOR=2 "$@"
}

# app FILE: the app started on FILE, its window found, moved to 0,0, sized and focused.
app() {
  local file=$1 win=
  rm -f "$DIR/app.pid"
  run setsid bash -c 'echo $$ > "$0/app.pid"; exec "$@" >>"$0/app.log" 2>&1' "$DIR" "$B" "$file" &
  for _ in $(seq 300); do
    [ -s "$DIR/app.pid" ] && break
    sleep 0.1
  done
  APP=$(cat "$DIR/app.pid")
  for _ in $(seq 300); do
    win=$(xdotool search --name LimarePDF 2>/dev/null | head -1) && [ -n "$win" ] && break
    kill -0 "$APP" 2>/dev/null || break
    sleep 0.1
  done
  [ -n "$win" ] || die "the app showed no window (DIR/app.log)"
  sleep 1.5
  xdotool windowmove "$win" 0 0 windowsize "$win" $W $H
  sleep 1
  xdotool windowfocus --sync "$win"
  xdotool mousemove $((W / 2)) $((H - 12)) click 1
  sleep 0.5
  printf 'DISPLAY=%s\nXAUTHORITY=%s\nXVFB=%s\nBUS=%s\nAPP=%s\nWIN=%s\n' "$DISPLAY" "$DIR/xauth" "$XVFB" "$BUS" \
    "$APP" "$win" > "$STATE"
}

# refocus: the keys to a file chooser while one shows, else back to the app's window when they go nowhere, as
# after a chooser closes: with no window manager, nothing gives the focus to either. Another window of the app's
# own, which has a name, keeps it.
refocus() {
  local f
  f=$(xdotool search --onlyvisible --class Xdg-desktop-portal-gtk 2>/dev/null | head -1) || f=
  if [ -n "$f" ]; then
    xdotool windowfocus "$f" 2>/dev/null || true
    return
  fi
  f=$(xdotool getwindowfocus 2>/dev/null) || f=
  if [ -z "$f" ] || [ -z "$(xdotool getwindowname "$f" 2>/dev/null)" ]; then
    xdotool windowfocus "$WIN" 2>/dev/null || true
  fi
}

# load: the running session's display and processes.
load() {
  [ -f "$STATE" ] || die "no session in $DIR (start one)"
  . "$STATE"
  export DISPLAY XAUTHORITY
}

# alive: fails, with the end of the app's output, when the app has closed.
alive() {
  kill -0 "$APP" 2>/dev/null && return
  echo "session.sh: the app has closed; the end of DIR/app.log:" >&2
  tail -20 "$DIR/app.log" >&2
  exit 1
}

screen() { import -window root "$1"; }

case "$cmd" in
  start)
    [ $# -eq 1 ] || die "start needs a file"
    [ -f "$1" ] || die "no file $1"
    file=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
    [ ! -f "$STATE" ] || die "a session is already running in $DIR (stop it first)"
    for p in Xvfb xrandr xdotool import magick dbus-daemon mcookie xauth; do
      command -v $p >/dev/null || die "needs Xvfb, xrandr, xdotool, ImageMagick 7, dbus-daemon, mcookie and xauth"
    done
    rm -rf "$DIR/cfg" "$DIR/state" "$DIR/data" "$DIR/cache" "$DIR/run" "$DIR/bin" "$DIR/xauth" "$DIR/app.log"
    mkdir -p "$DIR/cfg/xdg-desktop-portal" "$DIR/state" "$DIR/data" "$DIR/cache" "$DIR/run" "$DIR/bin"
    chmod 700 "$DIR/run"
    printf '[preferred]\ndefault=gtk\n' > "$DIR/cfg/xdg-desktop-portal/portals.conf"
    # The stand-in browser, and stand-ins for the programs that would open one.
    printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> "%s/opened.txt"\n' "$DIR" > "$DIR/bin/opened"
    chmod +x "$DIR/bin/opened"
    for b in xdg-open gio kde-open kde-open5 firefox chromium google-chrome; do
      ln -s opened "$DIR/bin/$b"
    done
    n=90
    while [ -e "/tmp/.X$n-lock" ] || [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
    DISPLAY=:$n
    xauth -q -f "$DIR/xauth" add "$DISPLAY" . "$(mcookie)"
    # -noreset: the server doesn't reset as its last client leaves, so the app never connects during
    # a reset (docshots.sh has the detail).
    setsid Xvfb "$DISPLAY" -noreset -screen 0 ${SCREEN}x24 -nolisten tcp -auth "$DIR/xauth" >"$DIR/xvfb.log" 2>&1 &
    XVFB=$!
    for _ in $(seq 100); do [ -e "/tmp/.X11-unix/X$n" ] && break; sleep 0.1; done
    [ -e "/tmp/.X11-unix/X$n" ] || die "the virtual display didn't start (DIR/xvfb.log)"
    export DISPLAY XAUTHORITY=$DIR/xauth
    . "$HERE/steps.sh"
    full_monitor "$SCREEN"
    run setsid dbus-daemon --session --nofork --address="unix:path=$DIR/run/bus" >"$DIR/bus.log" 2>&1 &
    BUS=$!
    for _ in $(seq 100); do [ -S "$DIR/run/bus" ] && break; sleep 0.1; done
    [ -S "$DIR/run/bus" ] || die "the bus didn't start (DIR/bus.log)"
    app "$file"
    screen "$DIR/full.png"
    magick "$DIR/full.png" -resize 50% "$DIR/now.png"
    echo "session on $DISPLAY: $DIR/now.png" ;;
  do)
    load
    alive
    refocus
    steps=$(mktemp "$DIR/steps-XXXX")
    printf '%s\n' "$@" > "$steps"
    . "$HERE/steps.sh"
    grab() { screen "$1"; }
    steps "$steps" "$DIR/shot"
    rm -f "$steps"
    sleep 0.8
    screen "$DIR/full.png"
    magick "$DIR/full.png" -resize 50% "$DIR/now.png"
    alive ;;
  shot)
    [ $# -eq 1 ] || die "shot needs a name"
    load
    screen "$DIR/$1.png" ;;
  open)
    [ $# -eq 1 ] || die "open needs a file"
    file=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
    load
    kill "$APP" 2>/dev/null || true
    for _ in $(seq 50); do kill -0 "$APP" 2>/dev/null || break; sleep 0.1; done
    app "$file"
    screen "$DIR/full.png"
    magick "$DIR/full.png" -resize 50% "$DIR/now.png" ;;
  stop)
    load
    kill "$APP" "$BUS" "$XVFB" 2>/dev/null || true
    sleep 1
    # Anything the bus started, such as the desktop portal, by the runtime folder in its environment.
    for p in /proc/[0-9]*; do
      grep -qsz "^XDG_RUNTIME_DIR=$DIR/run\$" "$p/environ" && kill "${p#/proc/}" 2>/dev/null || true
    done
    rm -f "$STATE" "$DIR/xauth"
    echo "session stopped" ;;
  *) die "unknown command $cmd" ;;
esac

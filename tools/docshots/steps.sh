# The steps docshots.sh and session.sh take in the app's window on $DISPLAY, one a line (docshots.sh's
# header lists them). Sourced by both; W and H are the window's size, the window at 0,0.

# grab PNG: the window now.
grab() { import -window root -crop "${W}x${H}+0+0" "$1"; }

# full_monitor WxH: the display's one monitor (its RandR output, "screen") made the screen's size, before the
# app starts. Xvfb 26.1 makes it 1280 x 1024 whatever the screen's size, and with the app's 2000 x 1320 window
# past its edge, the app took the pointer as somewhere else: clicks at the right missed or hit other controls
# (2026-12-31, the pictures for 0.17.0).
full_monitor() {
  local w=${1%x*} h=${1#*x}
  xrandr --newmode full 0 "$w" "$w" "$w" "$w" "$h" "$h" "$h" "$h" >/dev/null 2>&1 || true
  xrandr --addmode screen full && xrandr --output screen --mode full
}

# steps FILE PICTURE: the steps in FILE; s:NAME saves the window as PICTURE-NAME.png (PICTURE without .png).
steps() {
  local step x y n mod x1 y1 x2 y2
  while IFS= read -r step; do
    case "$step" in
      k:*) xdotool key --clearmodifiers "${step#k:}"; sleep 0.4 ;;
      t:*) xdotool type --delay 30 "${step#t:}"; sleep 0.4 ;;
      c:*) IFS=, read x y <<< "${step#c:}"; xdotool mousemove $x $y; sleep 0.2; xdotool click 1; sleep 0.5 ;;
      r:*) IFS=, read x y <<< "${step#r:}"; xdotool mousemove $x $y; sleep 0.2; xdotool click 3; sleep 0.5 ;;
      2:*) IFS=, read x y <<< "${step#2:}"; xdotool mousemove $x $y; sleep 0.2
           xdotool click --repeat 2 --delay 80 1; sleep 0.5 ;;
      m:*) IFS=, read mod x y <<< "${step#m:}"; xdotool mousemove $x $y; sleep 0.2; xdotool keydown $mod
           sleep 0.2; xdotool click 1; sleep 0.2; xdotool keyup $mod; sleep 0.5 ;;
      d:*) IFS=, read x1 y1 x2 y2 <<< "${step#d:}"; xdotool mousemove $x1 $y1; sleep 0.2; xdotool mousedown 1
           sleep 0.2; xdotool mousemove $(((x1 + x2) / 2)) $(((y1 + y2) / 2)); sleep 0.2
           xdotool mousemove $x2 $y2; sleep 0.2; xdotool mouseup 1; sleep 0.5 ;;
      h:*) IFS=, read x y <<< "${step#h:}"; xdotool mousemove $x $y; sleep 0.4 ;;
      w:*) IFS=, read x y n <<< "${step#w:}"; xdotool mousemove $x $y; sleep 0.2
           xdotool click --repeat $n --delay 50 5; sleep 0.5 ;;
      u:*) IFS=, read x y n <<< "${step#u:}"; xdotool mousemove $x $y; sleep 0.2
           xdotool click --repeat $n --delay 50 4; sleep 0.5 ;;
      p:*) sleep "${step#p:}" ;;
      s:*) sleep 0.6; grab "$2-${step#s:}.png" ;;
      *) echo "unknown step: $step" >&2 ;;
    esac
  done < "$1"
}

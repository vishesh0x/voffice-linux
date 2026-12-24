#!/bin/bash
# Opens one file of each type with the installed program on a screen in memory. Fails when the program stops or complains.
set -uo pipefail
cd "$(dirname "$0")/.."
export GSK_RENDERER=cairo GDK_BACKEND=x11 GTK_A11Y=none XDG_STATE_HOME XDG_CONFIG_HOME
XDG_STATE_HOME=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)
f=core/rust/core/tests/fixtures
bad=0
for file in "$@" ${1:-$f/form.pdf $f/*.docx $f/*.xlsx $f/*.pptx}; do
  [ -f "$file" ] || continue
  log=$(mktemp)
  timeout 6 xvfb-run -a -s "-screen 0 1400x960x24" dbus-run-session -- "${VOFFICE:-voffice}" "$file" > "$log" 2>&1
  # 124: it still ran when the time was over, as it should.
  if [ $? != 124 ] || grep -E "panicked|CRITICAL|Gtk-WARNING|Adwaita-WARNING" "$log"; then
    echo "FAILED: $file"; cat "$log"; bad=1
  else
    echo "ok: $file"
  fi
done
exit $bad

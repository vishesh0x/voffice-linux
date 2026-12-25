#!/bin/bash
# Opens one file of each type with the installed program on a screen in memory. Fails when the program stops or complains.
# VOFFICE is the command, "voffice" without it; it can have arguments.
set -uo pipefail
cd "$(dirname "$0")/.."
export GSK_RENDERER=cairo GDK_BACKEND=x11 GTK_A11Y=none XDG_STATE_HOME XDG_CONFIG_HOME
XDG_STATE_HOME=$(mktemp -d) XDG_CONFIG_HOME=$(mktemp -d)
f=core/rust/core/tests/fixtures
read -ra program <<< "${VOFFICE:-voffice}"
bad=0
c=$f/corpus
[ $# -gt 0 ] || set -- $c/report.docx $c/report.odt $c/sales.xlsx $c/sales.ods $c/launch.pptx $c/launch.odp $f/form.pdf
for file in "$@"; do
  [ -f "$file" ] || { echo "FAILED: $file is not there"; bad=1; continue; }
  log=$(mktemp)
  timeout 6 xvfb-run -a -s "-screen 0 1400x960x24" dbus-run-session -- "${program[@]}" "$PWD/$file" > "$log" 2>&1
  # 124: it still ran when the time was over, as it should.
  if [ $? != 124 ] || grep -E "panicked|CRITICAL|Gtk-WARNING|Adwaita-WARNING" "$log"; then
    echo "FAILED: $file"; cat "$log"; bad=1
  else
    echo "ok: $file"
  fi
done
exit $bad

#!/usr/bin/env python3
"""Says which interface strings have no translation, and which files are out of date.

  po/check.py          for a release: every string in every language
  po/check.py --files  for each push: only that po/update-pot.py was run, and that a translation keeps the {} of its text
"""

import importlib.util
import pathlib
import sys

here = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("pot", here / "update-pot.py")
pot = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pot)

found = set(pot.collect())
bad = 0
if set(pot.entries((here / "voffice.pot").read_text())) != found:
    print("OPEN: po/voffice.pot is out of date: run po/update-pot.py", file=sys.stderr)
    bad = 1
for path in sorted(here.glob("*.po")):
    has = pot.entries(path.read_text())
    if set(has) != found:
        print(f"OPEN: po/{path.name} is out of date: run po/update-pot.py", file=sys.stderr)
        bad = 1
    for text, own in has.items():
        if own and text.count("{}") != own.count("{}"):
            print(f"OPEN: po/{path.name}: another number of {{}} in {own!r}", file=sys.stderr)
            bad = 1
    empty = [t for t in found if not has.get(t)]
    if empty:
        print(f"po/{path.name}: {len(empty)} of {len(found)} strings have no translation", file=sys.stderr)
        bad = bad or int("--files" not in sys.argv)
sys.exit(bad)

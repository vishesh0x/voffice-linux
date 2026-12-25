#!/usr/bin/env python3
"""Regenerate po/voffice.pot and po/POTFILES.in from the sources of the app.

There is no xgettext step in the cargo build, so this script does the
extraction. It finds, in order of importance:

  t("...")                    explicit marks (crates/app/src/i18n.rs)
  ui::name(&w, "...")         accessible names, translated inside name()
  Canvas::new(role, "...")    canvas labels, translated inside Canvas::new
  .head("...")                library headings, translated inside head()
  ("Label", "win.x"/"app.x")  menu items, translated inside ui::menu()
  TEMPLATES names and words   translated where the tiles are drawn
  KEYS titles                 shortcut names, translated in settings.rs
  sidebar labels              translated where the sidebar is built

Run it after adding or changing interface strings. It also puts the new
entries into each po/<lang>.po, empty, and takes out those that no source
has any more; translate the empty ones. The .po files are embedded in the
binary; see docs/i18n.md. `po/check.py` lists what is missing.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
POTFILES = ROOT / "po" / "POTFILES.in"
POT = ROOT / "po" / "voffice.pot"

def project_version():
    cargo = (ROOT / "Cargo.toml").read_text()
    m = re.search(r'(?ms)^\[workspace\.package\].*?^version = "([^"]+)"', cargo)
    return m.group(1) if m else "0"

HEADER = '''# Voffice interface strings.
# Copyright (C) 2026 Vishesh Raghuvanshi
# This file is distributed under the same licence as Voffice.
msgid ""
msgstr ""
"Project-Id-Version: voffice {version}\\n"
"Report-Msgid-Bugs-To: https://github.com/vishesh0x/voffice-linux/issues\\n"
"POT-Creation-Date: 2026-12-25 00:00+0000\\n"
"PO-Revision-Date: YEAR-MO-DA HO:MI+ZONE\\n"
"Last-Translator: FULL NAME <EMAIL@ADDRESS>\\n"
"Language-Team: LANGUAGE <LL@li.org>\\n"
"Language: \\n"
"MIME-Version: 1.0\\n"
"Content-Type: text/plain; charset=UTF-8\\n"
"Content-Transfer-Encoding: 8bit\\n"
'''


def unescape(s):
    return s.replace('\\"', '"').replace("\\\\", "\\")


def sources():
    return sorted(str(p.relative_to(ROOT)) for p in (ROOT / "crates/app/src").rglob("*.rs"))


def collect():
    found = {}  # msgid -> set of source files

    def add(text, where):
        text = unescape(text)
        if text and any(c.isalpha() for c in text) and not text.startswith("<"):
            found.setdefault(text, set()).add(where)

    files = sources()
    for rel in files:
        text = (ROOT / rel).read_text()
        for m in re.finditer(r'\bt\("((?:[^"\\]|\\.)*)"\)', text):
            add(m.group(1), rel)
        for m in re.finditer(r'(?:ui::)?name\(&[^,]+,\s*"((?:[^"\\]|\\.)*)"\)', text):
            add(m.group(1), rel)
        for m in re.finditer(r'Canvas::new\(gtk::AccessibleRole::\w+,\s*"([^"]+)"\)', text):
            add(m.group(1), rel)
        for m in re.finditer(r'\.head\("([^"]+)"\)', text):
            add(m.group(1), rel)
        for m in re.finditer(r'\("([^"]+)",\s*"(?:win|app|ed)\.', text):
            add(m.group(1), rel)
        if rel.endswith("library.rs"):
            for m in re.finditer(r'\("[^"]+", Family::\w+, "([^"]+)", "([^"]+)"\)', text):
                add(m.group(1), rel)
                add(m.group(2), rel)
            for m in re.finditer(r'\("[\w-]+-symbolic", "([^"]+)"\)', text):
                add(m.group(1), rel)
        if rel.endswith("settings.rs") and "const KEYS" in text:
            keys = text[text.index("const KEYS"):text.index("pub fn shortcuts")]
            for m in re.finditer(r'"([^"]+)"', keys):
                v = m.group(1)
                if not v.startswith("<") and not re.fullmatch(r"(Shift\+)?F\d+", v) \
                        and v not in ("Left", "Return"):
                    add(v, rel)
    return found


def quote(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def entries(text):
    """msgid -> msgstr of a .po file, without the header."""
    out, key, value, now = {}, None, None, None

    def close():
        if key:
            out[key] = value or ""

    for line in text.splitlines():
        if line.startswith("msgid "):
            close()
            key, value, now = unquote(line[6:]), "", "id"
        elif line.startswith("msgstr "):
            value, now = unquote(line[7:]), "str"
        elif line.startswith('"') and now == "id":
            key += unquote(line)
        elif line.startswith('"') and now == "str":
            value += unquote(line)
    close()
    return out


def unquote(s):
    s = s.strip()[1:-1]
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), s)


def merge(path, found):
    text = path.read_text()
    old = entries(text)
    # The header goes to the first empty line after its msgstr.
    head = text[: text.index("\n\n", text.index("msgstr")) + 1]
    head = re.sub(r"Project-Id-Version: voffice [^\\]*", f"Project-Id-Version: voffice {project_version()}", head)
    out = [head]
    for msgid in sorted(found, key=str.casefold):
        out += [f"#: {where}" for where in sorted(found[msgid])]
        out += [f"msgid {quote(msgid)}", f"msgstr {quote(old.get(msgid, ''))}", ""]
    path.write_text("\n".join(out))
    return sum(1 for m in found if not old.get(m))


def main():
    found = collect()
    out = [HEADER.format(version=project_version())]
    for msgid in sorted(found, key=str.casefold):
        for where in sorted(found[msgid]):
            out.append(f"#: {where}")
        out.append(f"msgid {quote(msgid)}")
        out.append('msgstr ""')
        out.append("")
    POT.write_text("\n".join(out))
    POTFILES.write_text("# Sources with translatable strings, written by po/update-pot.py.\n" + "\n".join(sources()) + "\n")
    print(f"{POT.relative_to(ROOT)}: {len(found)} strings")
    for po in sorted((ROOT / "po").glob("*.po")):
        print(f"{po.relative_to(ROOT)}: {merge(po, found)} to translate")
    return 0


if __name__ == "__main__":
    sys.exit(main())

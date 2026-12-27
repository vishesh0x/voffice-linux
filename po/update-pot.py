#!/usr/bin/env python3
"""Regenerate po/voffice.pot and po/POTFILES.in from the sources of the app.

There is no xgettext step in the cargo build, so this script does the
extraction. It takes each text in the sources that looks like words. The
app gives each one to `t()`: most calls go through a helper in ui.rs that
does it. What is a name, or never shows, is in NAMES and NEVER below.

A tip such as "Bold (Ctrl+B)" goes in without its keys; `t()` knows that,
and it translates the names of the keys one by one.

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
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), s)


def sources():
    app = [p for p in (ROOT / "crates/app/src").rglob("*.rs") if p.name != "i18n.rs"]
    return sorted(str(p.relative_to(ROOT)) for p in [*app, *(ROOT / "crates/files/src" / n for n in ("disk.rs", "devices.rs"))])


# Texts that look like words but are names, or never show.
NAMES = set("""Voffice|Paper Mono|Helvetica|Calibri|Arial|Vishesh Raghuvanshi|Paper Mono 600 19|Atkinson Hyperlegible Next|Aa|“ab”|Deutsch|Español|Français
Português|Português (Brasil)|Bahasa Indonesia|Italiano|Nederlands|Polski|Svenska|Dansk|Norsk bokmål|Norsk nynorsk|Suomi|Čeština|Slovenčina|Magyar|Română|Türkçe
Tiếng Việt|Català|Hrvatski|StrikeOut|FreeText|FreeTextCallout|PolyLine|Widget|Popup|Creator|Return|Left|Escape|Multi_key|VofficeCanvas|SIL Open Font License 1.1|GIF
© The Paper Mono Project Authors|© Braille Institute of America, Inc.|{PAGE}|{PAGES}|a display|the resources are part of the program|unknown command|sane-utils|{name}, part {i}|ƒx|“ab”|pt_BR|C
Pages.pdf|Picture.{ext}|ab, cd|English (US)|Color|C.UTF-8""".replace("\n", "|").split("|"))
NEVER = re.compile(
    r"^[<=\\@.#]|^--|^\.\./|^/|^ed\.|^\^|\.pdf$|\.(ttf|po|rs|jpeg|png)\b|https?://|mailto:|:: |;\s*}|^msg(id|str) |viewBox|^(app|win)\.|^x\.\{|VofficeCustom|^voffice[: ]|^\{\w*\}\.\w+$"
    r"|^[A-Z][A-Z0-9]*_[A-Z0-9_]+$|^_[A-Z]{2}$|^(PATH|HOME|LANG|LANGUAGE|POSIX|DICPATH)$|^[a-z]+[A-Z]\w*$|^in\.vishesh|^%"
)
KEYS = re.compile(r"^(.+?) \(((?:(?:Ctrl|Shift|Alt)\+)*(?:F\d+|Esc|Escape|Enter|\S)(?:, or [^()]+)?)\)$")


def wanted(text):
    plain = re.sub(r"\{\w*\}", "", text)
    if text in NAMES or NEVER.search(text) or not re.search(r"[A-Za-z]{2}|[A-Z]$", plain):
        return False
    # Names of actions, icons and fields: small letters, with no space.
    return not re.fullmatch(r"[a-z0-9_:./@%{}?#*+=,;|^~$-]+", text) or " " in text


def collect():
    found = {}  # msgid -> set of source files

    def add(text, where):
        m = KEYS.match(text)
        found.setdefault(m.group(1) if m else text, set()).add(where)

    for key in ("Ctrl", "Shift", "Alt", "Esc", "Enter"):
        add(key, "crates/app/src/i18n.rs")
    for rel in sources():
        text = (ROOT / rel).read_text()
        # The tests stand at the end of a file.
        text = re.split(r"(?m)^#\[cfg\(test\)\]\n(?:pub )?mod ", text)[0]
        # What one marks with t() is always a text of the interface.
        for m in re.finditer(r'\b(?:t|tf!|words)\(\s*"((?:[^"\\]|\\.)*)"', text):
            if re.search(r"[^\W\d_]", m.group(1)) and unescape(m.group(1)) not in NAMES and "%" not in m.group(1)[:1]:
                add(unescape(m.group(1)), rel)
        for line in text.splitlines():
            if line.lstrip().startswith(("//", "#[")) or "eprintln!" in line or "/* no words */" in line:
                continue
            line = re.sub(r'\s//[ /][^"]*$', "", line)
            for m in re.finditer(r"'(?:\\.|[^'\\])'|\"((?:[^\"\\]|\\.)*)\"", line):
                s = unescape(m.group(1) or "")
                if wanted(s):
                    add(s, rel)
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

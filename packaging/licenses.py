"""Prints the name, version, licence and licence texts of every Rust library in the program."""
import json
import pathlib
import subprocess

meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", "x86_64-unknown-linux-gnu"], check=True, capture_output=True, text=True).stdout)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
todo = [p["id"] for p in meta["packages"] if p["name"] == "voffice"]
used = set()
while todo:
    i = todo.pop()
    if i in used:
        continue
    used.add(i)
    # Build and test tools are not in the program.
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
texts = {}
print("Rust libraries in Voffice\n")
for p in sorted((p for p in meta["packages"] if p["id"] in used and p["source"]), key=lambda p: p["name"]):
    print(f"{p['name']} {p['version']}: {p['license'] or 'see its licence file'}" + (f" ({p['repository']})" if p["repository"] else ""))
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")):
            texts.setdefault(f.read_text(errors="replace").strip(), []).append(f"{p['name']} {p['version']}")
for t, who in texts.items():
    print("\n" + "=" * 78 + "\n" + ", ".join(who) + "\n\n" + t)

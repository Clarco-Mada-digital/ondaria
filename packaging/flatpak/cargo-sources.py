#!/usr/bin/env python3
"""Refait cargo-sources.json (composants Rust du Flatpak) d'après Cargo.lock.
À relancer dès que Cargo.lock change : python3 packaging/flatpak/cargo-sources.py"""
import json, pathlib, tomllib

here = pathlib.Path(__file__).parent
lock = tomllib.loads((here / "../../Cargo.lock").read_text())
out = []
for p in lock["package"]:
    if "source" not in p:
        continue  # Ondaria elle-même
    if not p["source"].startswith("registry+"):
        raise SystemExit(f"composant hors crates.io non géré : {p['name']}")
    name, dest = f"{p['name']}-{p['version']}", f"cargo/vendor/{p['name']}-{p['version']}"
    out.append({"type": "archive", "archive-type": "tar-gzip", "url": f"https://static.crates.io/crates/{p['name']}/{name}.crate", "sha256": p["checksum"], "dest": dest})
    out.append({"type": "inline", "contents": json.dumps({"package": p["checksum"], "files": {}}), "dest": dest, "dest-filename": ".cargo-checksum.json"})
old = json.loads((here / "cargo-sources.json").read_text())
out.append(old[-1])  # réglage de cargo : prendre les composants du dossier « vendor »
(here / "cargo-sources.json").write_text(json.dumps(out, indent=4))
print(f"{len(out) // 2} composants")

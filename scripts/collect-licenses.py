#!/usr/bin/env python3
"""Collect license notices for a locked Cargo dependency graph.

Reads cargo metadata JSON from stdin; copies only package license/notice files.
No network access or execution of dependency content.
"""
import hashlib
import json
from pathlib import Path
import sys

metadata=json.load(sys.stdin)
dest=Path(sys.argv[1])
dest.mkdir(parents=True,exist_ok=True)
texts=dest/"texts";texts.mkdir(exist_ok=True)
resolved={n["id"] for n in (metadata.get("resolve") or {}).get("nodes",[])}
packages=[p for p in metadata["packages"] if p["source"] and (not resolved or p["id"] in resolved)]
lines=["Third-party Cargo package license notices","Generated from the selected target's locked dependency metadata.","The list can include build-only dependencies; FFmpeg/browser/models are not bundled.",""]
for p in sorted(packages,key=lambda p:(p["name"],p["version"])):
    root=Path(p["manifest_path"]).parent.resolve()
    candidates=[]
    if p.get("license_file"):candidates.append(root/p["license_file"])
    candidates.extend(f for f in root.iterdir() if f.is_file() and f.name.upper().startswith(("LICENSE","LICENCE","COPYING","NOTICE","COPYRIGHT")))
    refs=[]
    for f in sorted(set(candidates)):
        try:
            real=f.resolve(strict=True)
            if not real.is_relative_to(root) or not real.is_file() or real.stat().st_size>2_000_000:continue
            raw=real.read_bytes()
        except OSError:continue
        digest=hashlib.sha256(raw).hexdigest()
        key=digest[:20]+"-"+f.name
        if not (texts/key).exists():(texts/key).write_bytes(raw)
        refs.append("texts/"+key)
    lines.append(f"{p['name']} {p['version']} | {p.get('license') or 'See package license file'}")
    lines.extend("  "+r for r in refs)
    if not refs:lines.append("  No separate license file located in crate root; see package source for notices.")
    lines.append("")
(dest/"CARGO-NOTICES.txt").write_text("\n".join(lines)+"\n")
print(f"Collected notices for {len(packages)} resolved packages")

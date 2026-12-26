#!/usr/bin/env python3
"""Write third-party notices for TapeCraft's default native build, offline."""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8")


def main():
    host = re.search(r"^host: (.+)$", run("rustc", "-vV"), re.M)[1]
    flags = ("--locked", "--offline")
    metadata = json.loads(run("cargo", "metadata", *flags, "--format-version", "1",
                              "--filter-platform", host))
    tree = run("cargo", "tree", *flags, "--target", host, "--edges", "normal,build",
               "--prefix", "none", "--format", "{p}")
    active = set(re.findall(r"^([\w-]+) v(\S+)", tree, re.M))
    crates = {(p["name"], p["version"]): p for p in metadata["packages"]}
    if not active or active - crates.keys():
        sys.exit("Cargo tree and metadata disagree. Check the native build.")

    texts = {}
    missing = []
    rows = [f"TapeCraft third-party notices ({host})",
            "Normal and build dependencies. Identical texts appear once below.", ""]
    for key in sorted(active):
        crate = crates[key]
        if crate["id"] in metadata["workspace_members"]:
            continue
        name, version = key
        label = f"{name} {version}"
        root = Path(crate["manifest_path"]).parent
        license_id = crate["license"] or "See license file"
        rows.append(f"{label}  |  {license_id}")
        files = {}
        for path in sorted(root.rglob("*")):
            if not path.is_file() or path.is_symlink() or path.suffix == ".rs":
                continue
            relative = path.relative_to(root).as_posix()
            if (path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE",
                                              "COPYRIGHT", "UNLICENSE"))
                    or relative == crate["license_file"]
                    or (name == "epaint_default_fonts" and relative.startswith("fonts/")
                        and path.suffix == ".txt")):
                files[relative] = path.read_text(encoding="utf-8-sig").rstrip()

        # Some workspace crates omit the repository's license from the tarball.
        if not any("/" not in file for file in files):
            missing.append(label)
            authors = [author.split("<")[0].strip() for author in crate["authors"]]
            if authors:
                rows.append("  Authors: " + ", ".join(authors))
            if "Apache-2.0" in license_id and (" AND " not in license_id
                                              or name == "epaint_default_fonts"):
                files["Apache-2.0 (shared terms)"] = (ROOT / "LICENSE").read_text("utf-8").rstrip()
            elif license_id == "MIT":
                # Serde's LICENSE-MIT contains only the standard permission and warranty.
                serde = next(p for (n, _), p in crates.items() if n == "serde")
                mit = Path(serde["manifest_path"]).with_name("LICENSE-MIT").read_text("utf-8").strip()
                if not mit.startswith("Permission is hereby granted"):
                    sys.exit("Review the shared MIT text before packaging.")
                if crate["repository"] == "https://github.com/madsmtm/objc2":
                    # github.com/madsmtm/objc2/blob/4fc083f1c6d6784577e38b0ee8dbd344481e2fd2/LICENSE.txt
                    rows.append("  Legacy objc2 notice: Copyright (c) Steven Sheldon")
                files["MIT (shared terms)"] = mit
            else:
                sys.exit(f"Missing license text for {label}. Review before packaging.")
        for filename, text in files.items():
            number = texts.setdefault(text, len(texts) + 1)
            rows.append(f"  [{number}] {filename}")
    for text, number in texts.items():
        rows.extend(("", f"[{number}] " + "-" * 66, text))
    if missing:
        print("No top-level license file, using shared terms for: " + ", ".join(missing),
              file=sys.stderr)
    sys.stdout.buffer.write(("\n".join(rows) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()

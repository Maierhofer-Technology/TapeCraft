#!/usr/bin/env python3
"""Check the LTFS coverage ledger offline. No devices, GitHub or test execution."""

import ast
import collections
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
MATRIX = ROOT / "docs" / "LTFS-CONFORMANCE.md"
REPO = "https://github.com/Maierhofer-Technology/TapeCraft"
ISSUES = {10, 13, 14, 15, 16, 17, 18, 19}
SPEC = ("https://www.snia.org/sites/default/files/technical-work/ltfs/"
        "release/SNIA-LTFS-Format-2-5-1-Standard.pdf")

# Keep this acceptance inventory independent of row order, wording and status.
# Every clause and facet below requires a separate positive and negative case.
FACETS = """
5 pair
6 mapping
10 scope interrupt
2.1 version
2.2 compat consistent baseline actions ordinary physical weekly exchange virtual
5.1 mapping
5.2 objects
5.2.1 label
5.2.2 data
5.2.3 index
5.3 tail mixed
5.4 chain append
5.4.1 number equal
5.4.2 self
5.4.3 data index delta
6.1 fields bounds order legacy
6.2.1 full
6.2.2 short
6.2.3 middle
6.3.1 simple
6.3.2 blocks
6.3.3 holes
6.3.4 shared
7.1 boolean
7.2 creator
7.3 value
7.4 name escape literal host
7.5 pattern
7.6 string
7.7 time
7.8 uuid
8.1 prefix
8.1.1 vol
8.1.2 xml roles blocks compression
8.1.3 immutable future
9.1 frame
9.2 type xml edits
9.2.1 full
9.2.2 incremental
9.2.3 header version uid policy
9.2.4 comment full delta options
9.2.5 tree
9.2.6 root folder times readonly
9.2.7 dirattrs
9.2.8 file times readonly
9.2.9 extent open link fileattrs
9.2.10 attrs reserved
9.2.11 new modify lists delete move
9.2.12 example
9.2.13 process interval future
9.2.14 criteria
9.2.15 active
9.2.16 mutable
9.2.17 fixed
9.2.18 placement match
9.2.19 lock
10.1 change sentinel
10.2 record
10.3 client refresh select
10.4 host
10.4.1 vendor
10.4.2 application
10.4.3 release
10.4.4 charset
10.4.5 text
10.4.6 barcode
10.4.7 pool
10.4.8 format
10.4.9 medium
10.4.10 poolid
10.4.11 example
10.5 initial authority error
A label
B.1 full
B.2 incremental
C namespace
C.1 software
C.2 encryption dump
C.3 object location
C.4 commit sync index pointers label policy identity protection
C.5 capacity usage bytes health errors
F.1 span
F.1.1 naming
F.1.2 path
F.1.3 neighbors
F.1.4 offset
F.1.5 operations
F.1.6 examples
F.2 permissions
F.2.1 unix
F.2.2 posix
F.2.3 nfs
F.2.4 ntfs
F.3 scope
F.3.1 types
F.3.2 hex
F.4 identity
F.4.1 root
F.4.1.1 mirror extra
D volume
E full
G charset
H.1 purpose
H.2 legacy
H.3 walk
H.4 ancestors
H.5 replay
H.6 misc
I sources
"""
KEYS = {f"{clause}.{name}" for clause, *names in
        (line.split() for line in FACETS.strip().splitlines()) for name in names}
COLUMNS = ("Key", "Rule", "Read target", "Write target", "Positive fixture",
           "Counterexample", "OS", "R/W", "Evidence", "Issue")


def check(text):
    errors = []
    links, evidence = {}, {}
    for key, target in re.findall(r"^\[([^]]+)\]: (\S+)$", text, re.M):
        if key in links:
            errors.append(f"duplicate link {key}")
        links[key] = target
    if links.get("spec") != SPEC:
        errors.append("missing or changed SNIA edition link")
    for number in ISSUES:
        if links.get(f"#{number}") != f"{REPO}/issues/{number}":
            errors.append(f"invalid issue URL for #{number}")

    for key, symbol in re.findall(r"^- \[([a-z0-9-]+)\] `(\w+)`$", text, re.M):
        if key in evidence:
            errors.append(f"duplicate evidence definition {key}")
        source = (MATRIX.parent / links.get(key, "")).resolve()
        reference = source == ROOT / "scripts" / "check-reference.py"
        if (ROOT / "crates" not in source.parents and not reference) or not source.is_file():
            errors.append(f"{key} needs a local source link")
            continue
        code = source.read_text(encoding="utf-8")
        if reference:
            if not any(isinstance(node, ast.FunctionDef) and node.name == symbol
                       for node in ast.parse(code).body):
                errors.append(f"{key} missing reference test {symbol}")
            evidence[key] = "reference"
            continue
        if source.suffix == ".rs":
            pattern = rf"^\s*#\[test\]\s*(?:#\[[^\n]+\]\s*)*fn {symbol}\s*\("
            kind = "test"
        elif source.suffix == ".c":
            pattern = rf"^static [\w *]+\b{symbol}\s*\([^;]*?\)\s*\{{"
            kind = "source"
        else:
            errors.append(f"unknown source kind for {key}")
            continue
        if not re.search(pattern, code, re.M):
            errors.append(f"{key} missing {kind} {symbol} in {source.name}")
        evidence[key] = kind

    counts = collections.Counter()
    seen, used, issues = set(), set(), set()
    for line, raw in enumerate(text.splitlines(), 1):
        if not raw.startswith("|"):
            continue
        cells = tuple(x.strip() for x in raw.strip("|").split("|"))
        if not raw.endswith("|") or len(cells) != len(COLUMNS) or not all(cells):
            errors.append(f"line {line} needs {len(COLUMNS)} populated cells")
            continue
        if cells == COLUMNS or set(cells) == {"---"}:
            continue
        key, rule, read, write, positive, negative, os, status, refs, issue = cells
        if key in seen or key not in KEYS:
            errors.append(f"line {line} duplicate or unregistered fixture {key}")
        seen.add(key)
        if rule not in {"M", "C", "O", "R", "I", "T"} or os not in {"All", "Mac", "Lab", "Linux"}:
            errors.append(f"{key} invalid rule or OS target")
        if any(len(x) < 4 or x.lower() in {"todo", "none", "pending"}
               for x in (read, write, positive, negative)) or positive == negative:
            errors.append(f"{key} needs explicit targets and distinct fixture cases")
        if not re.fullmatch(r"[PSGU-]/[PSGU-]", status):
            errors.append(f"{key} unknown read/write status {status}")
        counts[status] += 1
        if issue not in {f"[#{n}]" for n in ISSUES}:
            errors.append(f"{key} unregistered issue {issue}")
        issues.add(issue)
        names = re.findall(r"\[([a-z0-9-]+)\]", refs)
        if refs != "-" and (not names or refs != " ".join(f"[{n}]" for n in names)):
            errors.append(f"{key} malformed evidence list")
        for name in names:
            if name not in evidence:
                errors.append(f"{key} missing evidence {name}")
        used.update(names)
        if key == "2.2.virtual" and (os != "Linux" or not all(
                evidence.get(n) == "reference" and n in names for n in ("exchange", "floor", "corrupt"))):
            errors.append("virtual interchange requires both directions and negative checks")
        if "P" in status and not any(evidence.get(n) in ("test", "reference") for n in names):
            errors.append(f"{key} partial coverage needs a linked test")
        if "S" in status and not any(evidence.get(n) == "source" for n in names):
            errors.append(f"{key} source-only coverage needs a code pointer")
        if (os == "Lab") != ("U" in status):
            errors.append(f"{key} separate physical trials from synthetic coverage")

    for key in sorted(KEYS - seen):
        errors.append(f"missing fixture {key}")
    for key in sorted(evidence.keys() - used):
        errors.append(f"unused evidence {key}")
    for issue in sorted({f"[#{n}]" for n in ISSUES} - issues):
        errors.append(f"no cases assigned to {issue}")
    return errors, counts


if __name__ == "__main__":
    problems, totals = check(MATRIX.read_text(encoding="utf-8"))
    if problems:
        print("\n".join(problems), file=sys.stderr)
        sys.exit(1)
    print(f"{len(KEYS)} LTFS fixture plans checked. Read/write coverage {dict(totals)}")

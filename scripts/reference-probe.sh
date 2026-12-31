#!/usr/bin/env bash
set -euo pipefail
test "$GITHUB_ACTIONS" = true
cd "$(mktemp -d "$RUNNER_TEMP/ltfs-test.XXXXXX")"
mkdir cartridge mount work
ltfs -V
mkltfs -e file -d "$PWD/cartridge" -s SYN001 -n Synthetic
ltfs -f -o tape_backend=file -o devname="$PWD/cartridge" -o work_directory="$PWD/work" "$PWD/mount" &
pid=$!
for _ in {1..100}; do
  mountpoint -q mount && break
  kill -0 "$pid"
  sleep .2
done
mountpoint -q mount
mkdir mount/Empty
printf 'fixture' >mount/sample
fusermount -u mount
wait "$pid"
python3 - <<'PY'
from pathlib import Path
import xml.etree.ElementTree as ET
for p in sorted(Path("cartridge").glob("*-*-?")):
    data = p.read_bytes()
    print(p.name, len(data))
    if data.startswith(b"<?xml"):
        doc = ET.fromstring(data)
        print(doc.tag, doc.get("version"), [(e.tag, e.text if e.tag in ("generationnumber","blocksize","partition","startblock","fileuid","highestfileuid") else "") for e in doc.iter()])
PY

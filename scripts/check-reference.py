#!/usr/bin/env python3
"""Synthetic LTFS interchange on Linux. No device or input path arguments."""
import base64
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
import time
import unicodedata
import xml.etree.ElementTree as ET

APP = Path(__file__).resolve().parents[1] / "target/debug/tapecraft"
PARTITIONS = ("index.tap", "data.tap")
WORD = struct.Struct("<I")
MAX = 0xffffff
LIMIT = 128  # small synthetic fixture only
BLOCKS = {"small": 16384, "quarter": 262144, "large": 1048576, "defaults": 524288}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def records(path):
    """SIMH standard framing. None is one filemark. No payload interpretation."""
    result = []
    with path.open("rb") as stream:
        while tag := stream.read(4):
            size, = WORD.unpack(tag)
            if size == 0xffffffff:
                require(not stream.read(1), "data past EOM")
                break
            require(size <= MAX and len(result) < LIMIT, "record limit")
            if size:
                payload = stream.read(size)
                stream.read(size % 2)
                require(len(payload) == size and stream.read(4) == tag, "bad record")
                result.append(payload)
            else:
                result.append(None)
    require(result, "empty partition")
    return result


def backend(cart, side):
    objects = {}
    for entry in cart.glob(f"{side}_*_*"):
        match = re.fullmatch(r"[01]_(\d+)_([RFE])", entry.name)
        require(match and entry.is_file() and not entry.is_symlink(), "invalid object")
        block, kind = int(match[1]), match[2]
        require(block not in objects and block <= LIMIT, "repeated or excessive block")
        objects[block] = (kind, entry)
    result = []
    for pos in range(len(objects)):
        require(pos in objects, "missing block")
        kind, path = objects[pos]
        size = path.stat().st_size
        if kind == "E":
            require(result and not size and pos + 1 == len(objects), "unexpected EOD")
            return result
        require(0 < size <= MAX if kind == "R" else not size, "bad record size")
        result.append(path.read_bytes() if kind == "R" else None)
    raise ValueError("missing EOD")


def to_cart(pair, cart):
    cart.mkdir()
    for side, name in enumerate(PARTITIONS):
        items = records(pair / name)
        for pos, data in enumerate(items):
            kind = "F" if data is None else "R"
            (cart / f"{side}_{pos}_{kind}").write_bytes(data or b"")
        (cart / f"{side}_{len(items)}_E").touch()
        require(items == backend(cart, side), "file backend objects changed")


def to_pair(cart, pair):
    pair.mkdir()
    for side, name in enumerate(PARTITIONS):
        items = backend(cart, side)
        with (pair / name).open("xb") as stream:
            for data in items:
                if data is None:
                    stream.write(WORD.pack(0))
                else:
                    tag = WORD.pack(len(data))
                    stream.write(tag + data + b"\0" * (len(data) % 2) + tag)
        require(items == records(pair / name), "SIMH objects changed")


def run(operation, *, rejection=None, **fields):
    result = subprocess.run([APP, "run", operation, json.dumps(fields, default=str)],
                            capture_output=True, text=True, timeout=30)
    if rejection:
        require(result.returncode > 0 and rejection in result.stderr,
                f"expected {rejection} from {operation}, got {result.stderr[-500:]}")
        return
    require(result.returncode == 0, f"{operation}: {result.stderr[-500:]} {result.stdout[:300]}")
    return json.loads(result.stdout)["details"]


def mcp_browse(pair):
    with tempfile.TemporaryDirectory() as scratch:
        return mcp_call(pair.parent, scratch, "browse_ltfs", image=pair,
                        generation="", query="", page=1)


def mcp_call(root, scratch, operation, **fields):
    rpc = {"jsonrpc": "2.0"}
    requests = [
        {**rpc, "id": 0, "method": "initialize",
         "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                    "clientInfo": {"name": "reference-check", "version": "1"}}},
        {**rpc, "method": "notifications/initialized"},
        {**rpc, "id": 1, "method": "tools/call",
         "params": {"name": operation, "arguments": fields}},
    ]
    output = subprocess.run([APP, "mcp", "--automation-read-root", root,
                             "--automation-write-root", scratch],
                            input="".join(json.dumps(m, default=str) + "\n" for m in requests),
                            text=True, capture_output=True, timeout=30, check=True)
    reply = json.loads(output.stdout.splitlines()[-1])
    require(reply["id"] == 1 and not reply["result"]["isError"], "MCP failed")
    return reply["result"]["structuredContent"]["details"]


class InterruptedTail(Exception):
    """Pinned peer rejected an unconfirmed Incremental Index at EOD."""


@contextlib.contextmanager
def mounted(cart, writable):
    # Every mount uses a new process, empty cache and a private mount point.
    root = Path(tempfile.mkdtemp(dir=cart.parent))
    mount = root / "tree"
    work = root / "work"
    mount.mkdir()
    work.mkdir()
    args = ["ltfs", "-f", "-o", "tape_backend=file", "-o", f"devname={cart}",
            "-o", f"work_directory={work}"]
    if not writable:
        args += ["-o", "ro"]
    with (root / "log").open("w+") as log:
        proc = subprocess.Popen([*args, mount], cwd=root, stdout=log, stderr=log)
        try:
            for _ in range(300):
                if mount.is_mount() or proc.poll() is not None:
                    break
                time.sleep(.1)
            if not mount.is_mount() and proc.poll() not in (0, None):
                log.seek(0)
                report = log.read()
                if all(code in report for code in (
                        "LTFS17017E", "ltfsincrementalindex", "LTFS11220E", "LTFS11027E")):
                    raise InterruptedTail
            require(mount.is_mount() and proc.poll() is None, "no live FUSE mount")
            yield mount
            subprocess.run(["fusermount", "-u", mount], check=True, timeout=30)
            require(proc.wait(timeout=45) == 0, "ltfs failed during close")
        except InterruptedTail:
            raise
        except BaseException:
            if mount.is_mount():
                subprocess.run(["fusermount", "-u", mount], timeout=30)
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            log.seek(0)
            print(log.read()[-2800:], file=sys.stderr)
            raise


def snapshot(root, links=False):
    entries = {}
    remaining = 8 * 1024 * 1024
    for path in root.rglob("*"):
        key = unicodedata.normalize("NFC", path.relative_to(root).as_posix())
        require(key not in entries and len(entries) < LIMIT, "duplicate path or unexpected tree")
        if path.is_symlink():
            require(links, "unexpected link")
            entries[key] = {"target": os.readlink(path)}
            continue
        require(path.is_dir() or path.is_file(), "unexpected type")
        if path.is_dir():
            entries[key] = None
        else:
            remaining -= path.stat().st_size
            require(remaining >= 0, "oversized fixture")
            entries[key] = hashlib.sha256(path.read_bytes()).hexdigest()
    return entries


def verify(tree, expected):
    actual = snapshot(tree)
    require(actual == expected, f"path or SHA-256 mismatch: {actual} vs {expected}")
    print(f"Matched {len(actual)} paths and all file digests")


def fixture(root, sparse=False):
    (root / "nested/empty").mkdir(parents=True)
    (root / "nested/Grüße & 茶.txt").write_bytes("TapeCraft → LTFS\n".encode())
    (root / "zero").touch()
    (root / "blocks.bin").write_bytes(bytes(range(256)) * 4096 + b"odd")
    if sparse:
        with (root / "ranges").open("xb") as writer:
            writer.write(b"abc")
            writer.seek(524300)
            writer.write(b"xyz")


def variant_fixture(root, variant):
    if variant == "small":
        root.mkdir(exist_ok=True)
        for i in range(42):
            (root / str(i)).write_bytes(f"tiny{i}".encode())
    else:
        fixture(root, sparse=variant == "create")


def restore(pair, generation, expected, version="2.4.0"):
    info = run("browse_ltfs", image=pair, generation="", query="", page=1)
    require(mcp_browse(pair) == info, "CLI and MCP disagree on the same pair")
    print("TapeCraft", info["version"], info["volume_id"], info["volume_name"],
          info["generations"], info["consistent"])
    require(info["consistent"] and info["generation"] == generation, "unexpected generation")
    require(info["generations"] == list(range(1, generation + 1)), "lost history")
    require(info["version"] == info["ltfs"]["ltfs.labelVersion"] == version, "wrong XML version")
    require(info["volume_id"] == "SYN001" and info["volume_name"] == "Synthetic", "wrong label")
    out = pair.with_suffix(".restore")
    run("restore_ltfs", image=pair, generation="", item_path="", destination=out)
    verify(out, expected)
    return info


def append(pair, source, copy):
    fields = dict(change="append", source=source, image=pair, item_path="week", new_path="")
    plan = run("plan_ltfs", **fields)
    return run("apply_ltfs", **fields, plan_id=plan["plan_id"], destination=copy)


def configure(cart):
    # Explicitly require actual records. A blank directory alone produced only
    # filemarks and EOD on the tested release. No MAM, labels or XML indexes here.
    (cart / "filedebug_tc_conf.xml").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        "<filedebug_cartridge_config><dummy_io>false</dummy_io>"
        "<emulate_readonly>false</emulate_readonly><capacity_mb>3072</capacity_mb>"
        "<cart_type>L5</cart_type><density_code>58</density_code>"
        "</filedebug_cartridge_config>", encoding="ascii")


def readable(cart):
    for entry in cart.glob("*_*_R"):
        require(entry.is_file() and not entry.is_symlink(), "invalid record")
        entry.chmod(0o600)  # backend may create owner-write-only files


def pack(pair):
    return [base64.b64encode((pair / name).read_bytes()).decode() for name in PARTITIONS]


def unpack(pair, payload):
    require(len(payload) == 2, "expected exactly two partitions")
    pair.mkdir()
    for name, value in zip(PARTITIONS, payload):
        require(len(value) < 16 * 1024 * 1024, "fixture too large")
        (pair / name).write_bytes(base64.b64decode(value, validate=True))
        records(pair / name)


def worker(root, operation, payload):
    require(sys.platform == "linux" and os.getuid(), "use an unprivileged Linux user")
    cart = root / "cart"
    if operation == "create" or operation in BLOCKS:
        cart.mkdir()
        configure(cart)
        args = ["mkltfs", "-e", "file", "-d", cart]
        if operation != "defaults":
            args += ["-s", "SYN001", "-n", "Synthetic", "-c"]
            if operation in BLOCKS:
                args += ["-b", str(BLOCKS[operation]), "--no-override"]
        out = subprocess.run(args, timeout=60, cwd=root,
                             capture_output=True, text=True)
        require(not out.returncode, out.stderr[-900:])
        readable(cart)
        with mounted(cart, True) as tree:
            variant_fixture(tree, operation)
            if operation == "create":
                os.setxattr(tree / "ranges", "user.fixture", b"metadata")
    else:
        require(operation in ("read", "segment", "append", "interrupted", "history", "edit"), "unknown reference operation")
        unpack(root / "pair", payload)
        to_cart(root / "pair", cart)
        configure(cart)
        if operation == "history":
            for generation in range(1, 7):
                result = subprocess.run(["ltfsck", "-e", "file", "-n", "-g", str(generation), cart],
                                        capture_output=True, text=True, timeout=60, cwd=root)
                log = result.stderr + result.stdout
                require(not result.returncode, f"ltfsck {generation}: {log[-1200:]}")
                require(re.search(rf"^\s*{generation}: \d{{4}}-\d{{2}}-\d{{2}} ", log, re.M),
                        f"ltfsck did not identify generation {generation}: {log[-900:]}")
                if generation == 5:
                    require("Three weeks – geprüft" in log, "ltfsck did not recover commit text")
            for i, name in enumerate(PARTITIONS):
                require(backend(cart, i) == records(root / "pair" / name), "ltfsck changed records")
            print("ltfsck -n verified generations 1 through 6 including the UTF-8 commit",
                  file=sys.stderr)
        if operation == "edit":
            with mounted(cart, True) as tree:
                (tree / "added.txt").rename(tree / "renamed.txt")
                (tree / "W02/report.txt").unlink()
                (tree / "W02").rmdir()
                (tree / "peer").mkdir()
                (tree / "peer/restored.txt").write_bytes(b"from peer")
        if operation == "append":
            with mounted(cart, True) as tree:
                with (tree / "added.txt").open("xb") as writer:
                    writer.write(b"reference")
    readable(cart)
    if operation == "interrupted":
        try:
            with mounted(cart, False):
                raise ValueError("peer accepted the interrupted volume, review its behavior")
        except InterruptedTail:
            return {"rejected_incremental_tail": True}
    with mounted(cart, False) as tree:
        files = snapshot(tree, links=operation == "segment")
        if "ranges" in files:
            require(os.getxattr(tree / "ranges", "user.fixture") == b"metadata",
                    "lost reference extended attribute")
    if operation in ("read", "segment", "history"):
        return {"files": files}
    to_pair(cart, root / "output")
    return {"files": files, "pair": pack(root / "output")}


def reference(operation, expected, pair=None, dest=None):
    payload = pack(pair) if pair else []
    if sys.argv[1:] == ["--docker"]:
        # No host mounts or network. Exchange only the two synthetic byte streams.
        args = ["docker", "run", "--rm", "--network=none", "--device=/dev/fuse",
                "--cap-add=SYS_ADMIN", "-i", "tapecraft-ltfs-reference:local", operation]
        proc = subprocess.run(args, input=json.dumps(payload), text=True, timeout=180,
                              stdout=subprocess.PIPE, check=True)
        reply = json.loads(proc.stdout)
    else:
        with tempfile.TemporaryDirectory(dir="/tmp") as name:
            reply = worker(Path(name), operation, payload)
    if operation == "interrupted":
        require(reply == {"rejected_incremental_tail": True}, "unexpected mount result")
        print("Peer rejected unclosed incremental tail (LTFS17017E, LTFS11220E, LTFS11027E)")
        return
    require(reply["files"] == expected, f"reference paths or hashes differ: {reply['files']}")
    print(f"Reference {operation} verified {len(expected)} paths after remount")
    if dest:
        unpack(dest, reply["pair"])


def full_index(pair):
    # Independent assertions on the last Full Index. Never rewrite any XML.
    frames = records(pair / "index.tap")
    require(frames[-1] is None and frames[-2] is not None, "missing final index")
    start = len(frames) - 2
    while start > 0 and frames[start - 1] is not None:
        start -= 1
    return ET.fromstring(b"".join(frames[start:-1]))


def version_boundary(root, source, expected):
    pair, mixed = root / "newer", root / "lower"
    run("create_ltfs", source=source, volume_id="SYN001", volume_name="Synthetic",
        xml_version="2.5.0", destination=pair)
    restore(pair, 1, expected, "2.5.0")
    reference("read", expected, pair)
    reference("append", {**expected, "added.txt": hashlib.sha256(b"reference").hexdigest()},
              pair, mixed)
    head = full_index(mixed)
    require(head.get("version") == "2.4.0"
            and ET.fromstring(records(mixed / "index.tap")[2]).get("version") == "2.5.0",
            "peer version behavior changed, reassess compatibility")
    run("browse_ltfs", image=mixed, generation="", query="", page=1, rejection="below label")
    print("Confirmed rejection of a peer 2.4.0 update below a 2.5.0 label")


def check_damage(root, copy):
    bad = root / "damaged"
    unpack(bad, pack(copy))
    path = bad / "data.tap"
    image = bytearray(path.read_bytes())
    offset = image.rindex(bytes(range(256)) * 2)
    image[offset] ^= 1
    path.write_bytes(image)
    out = root / "incomplete"
    run("restore_ltfs", image=bad, generation="", item_path="", destination=out,
        rejection="SHA-256 mismatch")
    require(not out.exists(), "corrupt destination published")
    print("Corrupt payload rejected without publishing a destination")


def interchange(root, first):
    source, pair = root / "source", root / "pair"
    fixture(source, sparse=first == "reference")
    expected = snapshot(source)
    if first == "reference":
        reference("create", expected, dest=pair)
        generation = 2
    else:
        run("create_ltfs", source=source, volume_id="SYN001", volume_name="Synthetic",
            destination=pair)
        reference("read", expected, pair)
        generation = 1

    info = restore(pair, generation, expected)
    historical = {generation: expected.copy()}
    if first == "reference":
        entry = next(e for e in info["preview"] if e["path"] == "ranges")
        require(entry["extents"] == 2 and entry["attributes"] > 0, f"missing ranges: {entry}")
        extents = full_index(pair).findall(".//file[name='ranges']/extentinfo/extent")
        require([(int(e.findtext("fileoffset")), int(e.findtext("bytecount")))
                 for e in extents] == [(0, 3), (524300, 3)], "missing hole")
        print("Two disjoint extents, a hole and an extended attribute verified")
    if first == "tapecraft":
        version_boundary(root, source, expected)
        expected["added.txt"] = hashlib.sha256(b"reference").hexdigest()
        reference("append", expected, pair, root / "mixed")
        pair = root / "mixed"
        generation += 1
        next_info = restore(pair, generation, expected)
        require(next_info["volume_uuid"] == info["volume_uuid"], "UUID changed")
        historical[generation] = expected.copy()
    copy = root / "copy"
    append(pair, source, copy)
    expected.update({f"week/{k}": v for k, v in snapshot(source).items()})
    expected["week"] = None
    final = restore(copy, generation + 1, expected)
    require(final["volume_uuid"] == info["volume_uuid"], "volume identity changed")
    reference("read", expected, copy)
    if first == "reference":
        historical[generation + 1] = expected.copy()
        expected["added.txt"] = hashlib.sha256(b"reference").hexdigest()
        fourth = root / "fourth"
        reference("append", expected, copy, fourth)
        recent = restore(fourth, 4, expected)
        require(recent["volume_uuid"] == info["volume_uuid"], "fourth generation changed UUID")
        copy = fourth
    for number, old in historical.items():
        dest = root / f"past-{number}"
        run("restore_ltfs", image=copy, generation=str(number), item_path="", destination=dest)
        verify(dest, old)
    check_damage(root, copy)


def alternate_blocks(root, variant):
    source, pair, copy = root / "source", root / "pair", root / "copy"
    variant_fixture(source, variant)
    expected = snapshot(source)
    reference(variant, expected, dest=pair)
    before = mcp_browse(pair)
    append(pair, source, copy)
    after = mcp_browse(copy)
    require(before["generation"] == 2 and after["generation"] == 3, "lost generation")
    require(before["volume_uuid"] == after["volume_uuid"], "UUID changed")
    for folder, info in [(pair, before), (copy, after)]:
        require(info["consistent"] and info["block_bytes"] == BLOCKS[variant],
                "block size or coherence changed")
        if variant == "defaults":
            require(info["volume_id"] == " " * 6 and info["volume_name"] == ""
                    and info["compression"], "default label changed")
        else:
            require(info["ltfs"]["ltfs.policyAllowUpdate"] is False, "lost policy freeze")
        if variant == "small":
            require(records(folder / "index.tap")[-3] is not None, "expected multi-block index")
    expected.update({f"week/{k}": v for k, v in snapshot(source).items()})
    expected["week"] = None
    out = root / "restored"
    run("restore_ltfs", image=copy, generation="", item_path="", destination=out)
    verify(out, expected)
    reference("read", expected, copy)
    print(f"Verified {BLOCKS[variant]} byte records ({variant})")


def checkpoints(root):
    # This producer uses the public Rust codec to exercise Annex H.2.
    # It does not depend on, or modify, anything from the peer.
    subprocess.run(["cargo", "test", "--quiet", "--offline", "--locked",
                    "-p", "tapecraft-image", "--lib", "--", "--ignored",
                    "reference_checkpoints"], cwd=APP.parents[2],
                   env={**os.environ, "TAPECRAFT_FIXTURE_ROOT": str(root)}, check=True)
    closed, interrupted = root / "closed", root / "interrupted"
    expected = {"first": hashlib.sha256(b"first payload").hexdigest()}
    restore(closed, 3, expected, "2.5.0")
    reference("read", expected, closed)
    result = run("browse_ltfs", image=interrupted, generation="", query="", page=1)
    require(not result["consistent"] and result["generations"] == [1],
            "interruption promoted an unconfirmed change")
    original = pack(interrupted)
    reference("interrupted", None, interrupted)
    recovered = root / "recovered"
    fields = dict(change="recover", image=interrupted, source="", item_path="", new_path="")
    plan = run("plan_ltfs", **fields)
    require(plan["generation"] == 1 and plan["excluded_bytes"] > 0, "unexpected recovery plan")
    run("apply_ltfs", **fields, plan_id=plan["plan_id"], destination=recovered)
    require(original == pack(interrupted), "recovery changed original bytes")
    expected["empty"] = None
    restore(recovered, 1, expected, "2.5.0")
    reference("read", expected, recovered)
    print("Confirmed peer read after recovery to a separate earlier checkpoint")


def update(pair, dest, kind, source="", item="", new_path="", **options):
    fields = dict(change=kind, source=source, image=pair, item_path=item, new_path=new_path, **options)
    plan = run("plan_ltfs", **fields)
    with tempfile.TemporaryDirectory() as scratch:
        remote = mcp_call(pair.parent, scratch, "plan_ltfs", **fields)
        require(remote == plan, f"CLI and MCP disagree about {kind}")
    if kind in ("append", "rename"):
        # A fresh process consumes the CLI approval under this case's private temp root.
        result = mcp_call(pair.parent, dest.parent, "apply_ltfs", **fields,
                          plan_id=plan["plan_id"], destination=dest)
    else:
        result = run("apply_ltfs", **fields, plan_id=plan["plan_id"], destination=dest)
    require(result["readback_verified"] and plan["generation"] == result["generation"],
            f"unexpected {kind} checkpoint")
    require(plan["required_bytes"] == sum((dest / name).stat().st_size for name in PARTITIONS),
            "incorrect size plan")
    return result


def production_checkpoints(root):
    source, pair, copy = root / "files", root / "initial", root / "updated"
    fixture(source)
    expected = snapshot(source)
    run("create_ltfs", source=source, volume_id="SYN001", volume_name="Synthetic",
        destination=pair, xml_version="2.5.0")
    result = update(pair, copy, "append", source, "week", incremental_interval=2,
                    comment="Friday & 茶")
    require(result["incremental_count"] == 3 and result["generation"] == 6, "checkpoint interval")
    expected.update({f"week/{k}": v for k, v in snapshot(source).items()})
    expected["week"] = None
    info = restore(copy, 6, expected, "2.5.0")
    require(info["ltfs"]["ltfs.commitMessage"] == "Friday & 茶", "commit message")
    chain = [ET.fromstring(b) for b in records(copy / "data.tap")
             if b and b.startswith(b"<?xml") and b"generationnumber" in b]
    require([x.tag for x in chain] == ["ltfsindex", "ltfsincrementalindex", "ltfsincrementalindex",
                                      "ltfsindex", "ltfsincrementalindex", "ltfsindex"],
            "unexpected DP streak")
    reference("read", expected, copy)
    print("Production incremental writer, bounded streaks and final Full Index verified")


def weekly_copies(root):
    source, pair = root / "tree", root / "base"
    fixture(source)
    expected = snapshot(source)
    run("create_ltfs", source=source, volume_id="SYN001", volume_name="Synthetic", destination=pair)
    folder = root / "incoming"
    folder.mkdir()
    for week in range(1, 4):
        (folder / "report.txt").write_bytes(f"Report {week}".encode())
        name = f"W{week:02}"
        copy = root / name
        placement = "index" if week == 1 else "data"
        update(pair, copy, "append", folder, name, placement=placement)
        expected.update({name: None, name + "/report.txt": snapshot(folder)["report.txt"]})
        if week == 1:
            extent = full_index(copy).find(".//file[name='report.txt']/extentinfo/extent")
            require(extent.findtext("partition") == "a", "missing IP extent")
        reference("read", expected, copy)
        pair = copy
    note, sync = root / "commit", root / "sync"
    update(pair, note, "commit", comment="Three weeks – geprüft")
    update(note, sync, "sync")
    require(pack(note) == pack(sync), "sync copy must be byte-identical")
    info = restore(sync, 5, expected)
    require(info["ltfs"]["ltfs.commitMessage"] == "Three weeks – geprüft", "message-only commit")
    reference("read", expected, sync)
    locked = root / "locked"
    update(sync, locked, "lock")
    reference("read", expected, locked)
    unlocked = root / "unlocked"
    update(locked, unlocked, "unlock")
    reference("history", expected, unlocked)
    permanent = root / "permanent"
    update(unlocked, permanent, "permlock")
    reference("read", expected, permanent)
    expected["added.txt"] = hashlib.sha256(b"reference").hexdigest()
    reference("append", expected, unlocked, root / "mixed")
    restore(root / "mixed", 8, expected)
    print("Three weekly appends, IP payload, commit, sync, XML locks and peer append verified")
    edited = root / "edited"
    expected["renamed.txt"] = expected.pop("added.txt")
    del expected["W02/report.txt"], expected["W02"]
    expected["peer"] = None
    expected["peer/restored.txt"] = hashlib.sha256(b"from peer").hexdigest()
    reference("edit", expected, root / "mixed", edited)
    restore(edited, 9, expected)
    moved, replacement, cleaned = root / "move", root / "replace", root / "delete"
    update(edited, moved, "rename", item="peer", new_path="archive")
    update(moved, replacement, "replace", source=folder / "report.txt", item="renamed.txt")
    update(replacement, cleaned, "delete", item="W01")
    expected["archive/restored.txt"] = expected.pop("peer/restored.txt")
    expected["archive"] = expected.pop("peer")
    expected["renamed.txt"] = snapshot(folder)["report.txt"]
    del expected["W01/report.txt"], expected["W01"]
    restore(cleaned, 12, expected)
    reference("read", expected, cleaned)
    print("Peer and TapeCraft renames, replacement and logical deletion verified")


def spanned_exchange(root):
    source, volumes, output = root / "source", root / "set", root / "restore"
    data = bytes(range(251)) * 5000
    source.write_bytes(data)
    logical = "calendar/report"
    size = 524289
    info = run("create_spanned_ltfs", source=source, item_path=logical, volume_id="SYN001",
               volume_name="Synthetic", segment_bytes=size, destination=volumes)
    require(info["segment_count"] == 3, "missing segments")
    for n in (3, 2, 1):
        segment = f"{logical}-LTFSseg{n}"
        chunk = data[(n - 1) * size:n * size]
        expected = {"calendar": None, segment: hashlib.sha256(chunk).hexdigest()}
        for neighbor in (n - 1, n + 1):
            if 1 <= neighbor <= 3:
                path = f"{logical}-LTFSseg{neighbor}"
                expected[path] = {"target": f"/SYN{neighbor:03}/{path}"}
        reference("segment", expected, volumes / f"SYN{n:03}")
    run("restore_spanned_ltfs", image=volumes, item_path=logical, destination=output)
    require((output / Path(logical).name).read_bytes() == data, "reassembled bytes differ")
    print("Three separate mounts, segment hashes, neighboring link text and reassembly verified")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--worker":
        with tempfile.TemporaryDirectory(dir="/tmp") as name:
            print(json.dumps(worker(Path(name), sys.argv[2], json.load(sys.stdin))))
        return
    require(sys.argv[1:] in ([], ["--docker"]), "expected only optional --docker")
    if not sys.argv[1:]:
        subprocess.run(["ltfs", "-V"], check=True, timeout=10)
    failures = []
    for case in (production_checkpoints, weekly_copies, spanned_exchange):
        with tempfile.TemporaryDirectory() as directory:
            case(Path(directory).resolve())
    for producer in ("reference", "tapecraft"):
        print("First writer:", producer)
        with tempfile.TemporaryDirectory() as directory:
            try:
                interchange(Path(directory).resolve(), producer)
            except Exception as error:
                print(producer, "failed:", error)
                failures.append(producer)
    require(not failures, f"Failed interchanges: {failures}")
    with tempfile.TemporaryDirectory() as directory:
        checkpoints(Path(directory).resolve())
    for variant in BLOCKS:
        with tempfile.TemporaryDirectory() as directory:
            alternate_blocks(Path(directory).resolve(), variant)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Synthetic LTFS interchange on Linux. No device or input path arguments."""
import base64
import contextlib
import unicodedata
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

APP = Path(__file__).resolve().parents[1] / "target/debug/tapecraft"
PARTITIONS = ("index.tap", "data.tap")
WORD = struct.Struct("<I")
MAX = 0xffffff
LIMIT = 128  # small synthetic fixture only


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


def run(operation, **fields):
    result = subprocess.run([APP, "run", operation, json.dumps(fields, default=str)],
                            capture_output=True, text=True, timeout=30)
    require(result.returncode == 0, f"{operation}: {result.stderr[-500:]} {result.stdout[:300]}")
    return json.loads(result.stdout)["details"]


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
            require(mount.is_mount() and proc.poll() is None, "no live FUSE mount")
            yield mount
            subprocess.run(["fusermount", "-u", mount], check=True, timeout=30)
            require(proc.wait(timeout=45) == 0, "ltfs failed during close")
        except BaseException:
            if mount.is_mount():
                subprocess.run(["fusermount", "-u", mount], timeout=30)
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
            log.seek(0)
            print(log.read()[-2800:], file=sys.stderr)
            raise


def snapshot(root):
    entries = {}
    for path in root.rglob("*"):
        require(not path.is_symlink(), "unexpected link")
        entries[unicodedata.normalize("NFC", path.relative_to(root).as_posix())] = (
            None if path.is_dir() else hashlib.sha256(path.read_bytes()).hexdigest())
    return entries


def verify(tree, expected):
    actual = snapshot(tree)
    require(actual == expected, f"path or SHA-256 mismatch: {actual} vs {expected}")
    print(f"Matched {len(actual)} paths and all file digests")


def fixture(root):
    (root / "nested/empty").mkdir(parents=True)
    (root / "nested/Grüße & 茶.txt").write_bytes("TapeCraft → LTFS\n".encode())
    (root / "zero").touch()
    (root / "blocks.bin").write_bytes(bytes(range(256)) * 4096 + b"odd")


def restore(pair, generation, expected):
    info = run("browse_ltfs", image=pair, generation="", query="", page=1)
    print("TapeCraft", info["version"], info["volume_id"], info["volume_name"],
          info["generations"], info["consistent"])
    require(info["consistent"] and info["generation"] == generation, "unexpected generation")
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
    if operation == "create":
        cart.mkdir()
        configure(cart)
        out = subprocess.run(["mkltfs", "-e", "file", "-d", cart, "-s", "SYN001",
                              "-n", "Synthetic", "-c"], timeout=60, cwd=root,
                             capture_output=True, text=True)
        require(not out.returncode, out.stderr[-900:])
        readable(cart)
        with mounted(cart, True) as tree:
            fixture(tree)
    else:
        require(operation in ("read", "append"), "unknown reference operation")
        unpack(root / "pair", payload)
        to_cart(root / "pair", cart)
        configure(cart)
        if operation == "append":
            with mounted(cart, True) as tree:
                (tree / "added.txt").write_bytes(b"reference")
    readable(cart)
    with mounted(cart, False) as tree:
        files = snapshot(tree)
    if operation == "read":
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
    require(reply["files"] == expected, f"reference paths or hashes differ: {reply['files']}")
    print(f"Reference {operation} verified {len(expected)} paths after remount")
    if dest:
        unpack(dest, reply["pair"])


def interchange(root, first):
    source, pair = root / "source", root / "pair"
    fixture(source)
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
    if first == "tapecraft":
        expected["added.txt"] = hashlib.sha256(b"reference").hexdigest()
        reference("append", expected, pair, root / "mixed")
        pair = root / "mixed"
        generation += 1
        next_info = restore(pair, generation, expected)
        require(next_info["volume_uuid"] == info["volume_uuid"], "UUID changed")
    copy = root / "copy"
    append(pair, source, copy)
    expected.update({f"week/{k}": v for k, v in snapshot(source).items()})
    expected["week"] = None
    final = restore(copy, generation + 1, expected)
    require(final["volume_uuid"] == info["volume_uuid"], "volume identity changed")
    reference("read", expected, copy)


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--worker":
        with tempfile.TemporaryDirectory(dir="/tmp") as name:
            print(json.dumps(worker(Path(name), sys.argv[2], json.load(sys.stdin))))
        return
    require(sys.argv[1:] in ([], ["--docker"]), "expected only optional --docker")
    if not sys.argv[1:]:
        subprocess.run(["ltfs", "-V"], check=True, timeout=10)
    failures = []
    for producer in ("reference", "tapecraft"):
        print("First writer:", producer)
        with tempfile.TemporaryDirectory() as directory:
            try:
                interchange(Path(directory).resolve(), producer)
            except Exception as error:
                print(producer, "failed:", error)
                failures.append(producer)
    require(not failures, f"Failed first writers: {failures}")


if __name__ == "__main__":
    main()

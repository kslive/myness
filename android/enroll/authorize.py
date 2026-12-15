#!/usr/bin/env python3
"""Enroll an authenticated installation's PUBLIC key on the owner's selected Bridge.

Run locally on that Mac under its signed-in account after inspecting the private
invitation request. No listener, private identity file or macOS permissions.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import tempfile


def verify(value):
    if not value:
        raise ValueError("Bridge configuration does not match the selected host")


def identifier(public):
    verify(re.fullmatch("[a-f0-9]{64}", public) and public != "0" * 64)
    return hashlib.sha256(public.encode("ascii")).hexdigest()[:20]


def own(path, check_dir=False):
    st = path.lstat()
    verify(st.st_uid == os.geteuid() and st.st_mode & 0o077 == 0)
    verify(stat.S_ISDIR(st.st_mode) if check_dir else
           stat.S_ISREG(st.st_mode) and st.st_nlink == 1 and st.st_size < 1_048_576)


def register(directory, host, device=None):
    own(directory, True)
    beacon = directory / "bonjour-id"
    own(beacon)
    verify(re.fullmatch("[0-9a-f]{20}", host))
    verify(beacon.read_text().strip() == host)
    path = directory / "machines.json"
    own(path)
    original = path.read_bytes()
    peers = json.loads(original)
    verify(isinstance(peers, list) and 0 < len(peers) < 1024)
    for peer in peers:
        verify(isinstance(peer, dict))
        identifier(peer["key"])
    if device is None:
        return "verified"
    tag = identifier(device)
    verify(host != tag)
    if any(row["key"] == device for row in peers):
        return "already trusted"
    verify(all(row.get("id") != tag for row in peers))
    added = {"id": tag, "label": "Android · " + tag[:4].upper(),
             "key": device, "kind": "android"}
    replacement = peers + [added]
    temporary = None
    try:
        with tempfile.NamedTemporaryFile("wb", prefix=".enroll-", dir=directory, delete=False) as out:
            temporary = Path(out.name)
            out.write(json.dumps(replacement, ensure_ascii=False, indent=2).encode("utf-8"))
            out.flush()
            os.fsync(out.fileno())
        own(temporary)
        own(path)
        # Never overwrite concurrent changes made in the Bridge menu.
        verify(beacon.read_text().strip() == host and path.read_bytes() == original)
        os.replace(temporary, path)
        temporary = None
        own(path)
        verify(json.loads(path.read_bytes()) == replacement)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)
    return "registered"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", required=True, help="Expected Bridge Bonjour fingerprint")
    parser.add_argument("--device", help="Authenticated public key from a local private invitation")
    args = parser.parse_args()
    print(register(Path.home() / "Library/Application Support/Myness Bridge", args.host, args.device))

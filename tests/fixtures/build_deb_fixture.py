#!/usr/bin/env python3
"""Build synthetic .deb fixtures for black-box packaging verifier tests."""

from __future__ import annotations

import gzip
import io
import json
import sys
import tarfile
from pathlib import Path


def tar_entry(name: str, data: bytes, spec: dict) -> tarfile.TarInfo:
    info = tarfile.TarInfo(name)
    info.size = len(data)
    info.mode = int(spec.get("mode", 0o644))
    info.uid = int(spec.get("uid", 0))
    info.gid = int(spec.get("gid", 0))
    info.mtime = 0
    return info


def dir_entry(name: str, spec: dict) -> tarfile.TarInfo:
    info = tarfile.TarInfo(name)
    info.type = tarfile.DIRTYPE
    info.mode = int(spec.get("mode", 0o755))
    info.uid = int(spec.get("uid", 0))
    info.gid = int(spec.get("gid", 0))
    info.mtime = 0
    return info


def file_bytes(spec: dict) -> bytes:
    if "path" in spec:
        return Path(spec["path"]).read_bytes()
    if "hex" in spec:
        return bytes.fromhex(spec["hex"])
    content = spec.get("content", "")
    data = content.encode() if isinstance(content, str) else bytes(content)
    if spec.get("gzip"):
        data = gzip.compress(data, mtime=0)
    return data


def build_tar_gz(files: dict[str, dict], directories: dict[str, dict]) -> bytes:
    buf = io.BytesIO()
    auto_dirs: set[str] = set()
    for name in files:
        parts = name.strip("/").split("/")[:-1]
        for index in range(1, len(parts) + 1):
            auto_dirs.add("/".join(parts[:index]))

    with tarfile.open(fileobj=buf, mode="w:gz") as archive:
        for directory in sorted(auto_dirs | set(directories)):
            spec = directories.get(directory, {})
            archive.addfile(dir_entry("./" + directory, spec))
        for name, spec in files.items():
            data = file_bytes(spec)
            info = tar_entry("./" + name.lstrip("/"), data, spec)
            archive.addfile(info, io.BytesIO(data))
    return buf.getvalue()


def ar_member(name: str, data: bytes) -> bytes:
    header = f"{name + '/':<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n".encode("ascii")
    assert len(header) == 60
    padding = b"\n" if len(data) % 2 else b""
    return header + data + padding


def main(argv: list[str]) -> int:
    output = Path(argv[0])
    spec = json.loads(Path(argv[1]).read_text(encoding="utf-8"))

    control_lines = [f"{key}: {value}" for key, value in spec["control"].items()]
    control_file = "\n".join(control_lines) + "\n"
    control_files = {"control": {"content": control_file, "mode": 0o644}}
    control_files.update(spec.get("control_files", {}))

    control_tar = build_tar_gz(control_files, {})
    data_tar = build_tar_gz(spec["files"], spec.get("directories", {}))

    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(
        b"!<arch>\n"
        + ar_member("debian-binary", b"2.0\n")
        + ar_member("control.tar.gz", control_tar)
        + ar_member("data.tar.gz", data_tar)
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

#!/usr/bin/env python3
"""Black-box verifier for a built Racktui .deb artifact.

Exit codes:
  0  package passed metadata, contents, permissions, and installed-binary checks
  1  package failed verification or could not be read
  2  usage or infrastructure error
"""

from __future__ import annotations

import argparse
import gzip
import io
import lzma
import os
import platform
import re
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path


EXIT_OK = 0
EXIT_INVALID = 1
EXIT_USAGE = 2
REQUIRED_CONTROL_FIELDS = [
    "Package",
    "Version",
    "Architecture",
    "Maintainer",
    "Section",
    "Priority",
    "Description",
    "Depends",
]
REQUIRED_FILES = {
    "usr/bin/racktui": 0o755,
    "usr/share/man/man1/racktui.1.gz": 0o644,
    "usr/share/doc/racktui/copyright": 0o644,
}
OPTIONAL_FILES = {"usr/share/doc/racktui/changelog.Debian.gz"}
ALLOWED_CONTROL_FILES = {"control", "md5sums"}
FORBIDDEN_DEP_PREFIXES = (
    "libssl",
    "openssl",
    "cargo",
    "rustc",
    "wl-clipboard",
    "xclip",
    "xsel",
)
HOST_ARCH = {"x86_64": "amd64", "aarch64": "arm64"}.get(platform.machine())


class DebError(Exception):
    """The artifact is structurally invalid or cannot be inspected."""


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Verify a built Racktui .deb artifact.")
    parser.add_argument("deb", help="path to the .deb file")
    parser.add_argument(
        "--manifest",
        default=str(Path(__file__).resolve().parent.parent / "Cargo.toml"),
        help="Cargo.toml used for expected version and maintainer",
    )
    parser.add_argument(
        "--no-exec",
        action="store_true",
        help="skip running the extracted binary (for foreign-architecture inspection)",
    )
    return parser.parse_args(argv)


def parse_ar(blob: bytes) -> dict[str, bytes]:
    if not blob.startswith(b"!<arch>\n"):
        raise DebError("not a Debian ar archive")
    position = 8
    members: dict[str, bytes] = {}
    while position < len(blob):
        if position + 60 > len(blob):
            raise DebError("truncated ar header")
        header = blob[position : position + 60]
        if header[58:60] != b"`\n":
            raise DebError("invalid ar member header")
        name = header[:16].decode("ascii").strip()
        if name.endswith("/"):
            name = name[:-1]
        try:
            size = int(header[48:58].decode("ascii").strip())
        except ValueError as exc:
            raise DebError(f"invalid ar member size for {name}") from exc
        position += 60
        end = position + size
        if end > len(blob):
            raise DebError(f"truncated ar member {name}")
        if name:
            members[name] = blob[position:end]
        position = end + (size % 2)
    return members


def normalize_member(name: str) -> str:
    while name.startswith("./"):
        name = name[2:]
    if name.startswith("/"):
        raise DebError(f"absolute path in archive: {name}")
    parts = [part for part in name.split("/") if part not in ("", ".")]
    if any(part == ".." for part in parts):
        raise DebError(f"path traversal in archive: {name}")
    return "/".join(parts)


def open_tar_member(members: dict[str, bytes], kind: str) -> dict[str, tuple[tarfile.TarInfo, bytes | None]]:
    for suffix in (".tar", ".tar.gz", ".tar.xz"):
        name = f"{kind}{suffix}"
        if name not in members:
            continue
        raw = members[name]
        try:
            if suffix == ".tar.gz":
                raw = gzip.decompress(raw)
            elif suffix == ".tar.xz":
                raw = lzma.decompress(raw)
        except (OSError, lzma.LZMAError) as exc:
            raise DebError(f"cannot decompress {name}: {exc}") from exc
        try:
            with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
                entries: dict[str, tuple[tarfile.TarInfo, bytes | None]] = {}
                for info in archive.getmembers():
                    path = normalize_member(info.name)
                    if not path:
                        continue
                    content = None
                    if info.isfile():
                        handle = archive.extractfile(info)
                        content = handle.read() if handle is not None else b""
                    entries[path] = (info, content)
                return entries
        except tarfile.TarError as exc:
            raise DebError(f"invalid tar archive {name}: {exc}") from exc
    raise DebError(f"missing {kind} archive (supported: .tar, .tar.gz, .tar.xz)")


def parse_control(text: str) -> dict[str, str]:
    fields: dict[str, str] = {}
    current: str | None = None
    for line in text.splitlines():
        if not line.strip():
            continue
        if line[0] in " \t":
            if current is None:
                raise DebError("control continuation line without a field")
            fields[current] += "\n" + line.strip()
            continue
        if ":" not in line:
            raise DebError(f"malformed control line: {line}")
        key, value = line.split(":", 1)
        current = key.strip()
        fields[current] = value.strip()
    return fields


def allowed_directories() -> set[str]:
    paths = set(REQUIRED_FILES) | OPTIONAL_FILES
    dirs: set[str] = set()
    for path in paths:
        parts = path.split("/")[:-1]
        for index in range(1, len(parts) + 1):
            dirs.add("/".join(parts[:index]))
    return dirs


def dependency_names(depends: str) -> list[str]:
    names: list[str] = []
    for item in depends.split(","):
        token = item.strip().split(" ", 1)[0]
        if token:
            names.append(token.lower())
    return names


def check_metadata(control: dict[str, str], expected_version: str, expected_maintainer: str) -> list[str]:
    errors: list[str] = []
    for field in REQUIRED_CONTROL_FIELDS:
        if not control.get(field, "").strip():
            errors.append(f"control missing required field {field}")

    if control.get("Package") != "racktui":
        errors.append(f"Package must be racktui, got {control.get('Package')!r}")
    if control.get("Version") != expected_version:
        errors.append(f"Version must be {expected_version}, got {control.get('Version')!r}")
    if control.get("Architecture") not in {"amd64", "arm64"}:
        errors.append(f"Architecture must be amd64 or arm64, got {control.get('Architecture')!r}")
    maintainer = control.get("Maintainer", "")
    if maintainer != expected_maintainer:
        errors.append(f"Maintainer must be {expected_maintainer!r}, got {maintainer!r}")
    if not re.match(r"^.+ <[^<>@\s]+@[^<>\s]+>$", maintainer):
        errors.append(f"Maintainer must be 'Name <email>', got {maintainer!r}")
    if control.get("Section") != "utils":
        errors.append(f"Section must be utils, got {control.get('Section')!r}")
    if control.get("Priority") != "optional":
        errors.append(f"Priority must be optional, got {control.get('Priority')!r}")

    description = control.get("Description", "")
    short, _, extended = description.partition("\n")
    short_lower = short.lower()
    if "terminal" not in short_lower or "vault" not in short_lower:
        errors.append("Description short text must mention terminal server management and Vault")
    if not extended.strip() or "vault" not in extended.lower():
        errors.append("Description must include an extended description mentioning Vault")

    depends = control.get("Depends", "")
    if not depends.strip():
        errors.append("Depends field is empty")
    else:
        dep_names = dependency_names(depends)
        if not any(name == "libc6" for name in dep_names):
            errors.append(f"Depends must include libc6, got {depends!r}")
        if not any(name == "libgcc-s1" for name in dep_names):
            errors.append(f"Depends must include libgcc-s1, got {depends!r}")
        forbidden = [name for name in dep_names if name.startswith(FORBIDDEN_DEP_PREFIXES)]
        if forbidden:
            errors.append(f"Depends must not include build/OpenSSL/Rust packages: {forbidden}")
    return errors


def check_control_archive(entries: dict[str, tuple[tarfile.TarInfo, bytes | None]]) -> tuple[dict[str, str], list[str]]:
    errors: list[str] = []
    unexpected = [path for path in entries if path not in ALLOWED_CONTROL_FILES]
    if unexpected:
        errors.append(f"unexpected control archive members (no scripts/services): {sorted(unexpected)}")
    control_entry = entries.get("control")
    if control_entry is None or control_entry[1] is None:
        raise DebError("control archive is missing control file")
    control = parse_control(control_entry[1].decode("utf-8"))
    return control, errors


def check_data_archive(entries: dict[str, tuple[tarfile.TarInfo, bytes | None]]) -> list[str]:
    errors: list[str] = []
    allowed_dirs = allowed_directories()
    allowed_files = set(REQUIRED_FILES) | OPTIONAL_FILES
    seen_dirs: set[str] = set()

    for path, (info, content) in entries.items():
        mode = info.mode & 0o7777
        if info.isdir():
            if path not in allowed_dirs:
                errors.append(f"unexpected directory in package: {path}")
                continue
            seen_dirs.add(path)
            if mode & 0o6000:
                errors.append(f"setuid/setgid bit present on directory {path} (mode {mode:o})")
            if mode != 0o755:
                errors.append(f"directory {path} mode must be 755, got {mode:o}")
            if info.uid != 0 or info.gid != 0:
                errors.append(f"directory {path} must be root-owned, got {info.uid}:{info.gid}")
            continue
        if not info.isfile():
            errors.append(f"unexpected non-regular entry in package: {path}")
            continue
        if path not in allowed_files:
            errors.append(f"unexpected file in package: {path}")
            continue
        if mode & 0o6000:
            errors.append(f"setuid/setgid bit present on {path} (mode {mode:o})")
        if info.uid != 0 or info.gid != 0:
            errors.append(f"{path} must be root-owned, got {info.uid}:{info.gid}")
        if path in REQUIRED_FILES and mode != REQUIRED_FILES[path]:
            errors.append(f"{path} mode must be {REQUIRED_FILES[path]:o}, got {mode:o}")
        if content is None:
            errors.append(f"missing content for {path}")

    for directory in sorted(allowed_dirs - seen_dirs):
        errors.append(f"missing required directory {directory}")
    for path in REQUIRED_FILES:
        if path not in entries:
            errors.append(f"missing required file {path}")

    man_entry = entries.get("usr/share/man/man1/racktui.1.gz")
    if man_entry is not None and man_entry[1] is not None:
        try:
            man = gzip.decompress(man_entry[1]).decode("utf-8")
        except (OSError, UnicodeDecodeError) as exc:
            errors.append(f"man page is not valid gzip roff text: {exc}")
        else:
            if not re.search(r"(?mi)^\.TH\s+RACKTUI\s+1(?:\s|$)", man):
                errors.append("man page missing .TH RACKTUI 1 header")
            rendered = man.replace("\\-", "-")
            for expected in ("--version", "--help", "~/.config/racktui/config.toml", "~/.local/share/racktui/vault"):
                if expected not in rendered:
                    errors.append(f"man page missing {expected}")

    copyright_entry = entries.get("usr/share/doc/racktui/copyright")
    if copyright_entry is not None and copyright_entry[1] is not None:
        try:
            copyright_text = copyright_entry[1].decode("utf-8")
        except UnicodeDecodeError as exc:
            errors.append(f"copyright is not UTF-8 text: {exc}")
        else:
            for expected in ("Format:", "Upstream-Name: racktui", "License: Apache-2.0", "TERMS AND CONDITIONS"):
                if expected not in copyright_text:
                    errors.append(f"copyright missing {expected}")
    return errors


def elf_needed(data: bytes) -> list[str] | None:
    if len(data) < 16 or data[:4] != b"\x7fELF":
        return None
    ei_class = data[4]
    ei_data = data[5]
    if ei_class not in (1, 2):
        raise DebError("unsupported ELF class")
    if ei_data not in (1, 2):
        raise DebError("unsupported ELF byte order")
    endian = "<" if ei_data == 1 else ">"
    if ei_class == 2:
        if len(data) < 64:
            raise DebError("truncated ELF header")
        e_phoff = struct.unpack_from(endian + "Q", data, 32)[0]
        e_phentsize = struct.unpack_from(endian + "H", data, 54)[0]
        e_phnum = struct.unpack_from(endian + "H", data, 56)[0]
        minimum_phentsize = 56
    else:
        if len(data) < 52:
            raise DebError("truncated ELF header")
        e_phoff = struct.unpack_from(endian + "I", data, 28)[0]
        e_phentsize = struct.unpack_from(endian + "H", data, 42)[0]
        e_phnum = struct.unpack_from(endian + "H", data, 44)[0]
        minimum_phentsize = 32
    if e_phentsize < minimum_phentsize:
        raise DebError("invalid ELF program header size")

    loads: list[tuple[int, int, int]] = []
    dynamic: tuple[int, int] | None = None
    for index in range(e_phnum):
        offset = e_phoff + index * e_phentsize
        if offset + e_phentsize > len(data):
            raise DebError("truncated ELF program header")
        if ei_class == 2:
            (
                p_type,
                _p_flags,
                p_offset,
                p_vaddr,
                _p_paddr,
                p_filesz,
                _p_memsz,
                _p_align,
            ) = struct.unpack_from(endian + "IIQQQQQQ", data, offset)
        else:
            (
                p_type,
                p_offset,
                p_vaddr,
                _p_paddr,
                p_filesz,
                _p_memsz,
                _p_flags,
                _p_align,
            ) = struct.unpack_from(endian + "IIIIIIII", data, offset)
        if p_type == 1:
            loads.append((p_vaddr, p_offset, p_filesz))
        elif p_type == 2:
            dynamic = (p_offset, p_filesz)

    if dynamic is None:
        return []
    entry_format = endian + ("qQ" if ei_class == 2 else "iI")
    entry_size = 16 if ei_class == 2 else 8
    position, dynamic_size = dynamic
    end = min(len(data), position + dynamic_size)
    if position > len(data):
        raise DebError("ELF dynamic segment out of range")
    string_table = None
    needed_offsets: list[int] = []
    while position + entry_size <= end:
        tag, value = struct.unpack_from(entry_format, data, position)
        position += entry_size
        if tag == 0:
            break
        if tag == 1:
            needed_offsets.append(value)
        elif tag == 5:
            string_table = value
    if not needed_offsets:
        return []
    if string_table is None:
        raise DebError("ELF dynamic string table missing")

    string_file_offset = None
    for vaddr, file_offset, filesz in loads:
        if vaddr <= string_table < vaddr + filesz:
            string_file_offset = file_offset + (string_table - vaddr)
            break
    if string_file_offset is None:
        raise DebError("ELF dynamic string table not mapped")
    needed: list[str] = []
    for string_offset in needed_offsets:
        start = string_file_offset + string_offset
        if start >= len(data):
            raise DebError("ELF NEEDED string out of range")
        end_index = data.find(b"\x00", start)
        if end_index == -1:
            raise DebError("unterminated ELF NEEDED string")
        needed.append(data[start:end_index].decode("utf-8", "replace"))
    return needed


def library_debian_package(library: str) -> tuple[str | None, bool]:
    lower = library.lower()
    if lower.startswith(("libssl", "libcrypto", "openssl")):
        return None, True
    if lower in {
        "libc.so.6",
        "libm.so.6",
        "libdl.so.2",
        "libpthread.so.0",
        "librt.so.1",
        "libutil.so.1",
        "libresolv.so.2",
        "libanl.so.1",
    } or lower.startswith("ld-linux"):
        return "libc6", False
    if lower.startswith("libgcc_s.so"):
        return "libgcc-s1", False
    return None, False


def check_needed_libraries(binary_content: bytes, depends: str, errors: list[str]) -> None:
    needed = elf_needed(binary_content)
    if needed is None:
        return
    declared = set(dependency_names(depends))
    for library in needed:
        package, forbidden = library_debian_package(library)
        if forbidden:
            errors.append(f"binary NEEDED forbidden library {library}")
        elif package is None:
            errors.append(f"binary NEEDED unrecognized library {library}")
        elif package not in declared:
            errors.append(f"Depends missing {package} for NEEDED library {library}")


def check_runtime(
    binary_content: bytes,
    binary_mode: int,
    cargo_version: str,
    deb_arch: str,
) -> list[str]:
    errors: list[str] = []
    if HOST_ARCH is not None and deb_arch != HOST_ARCH:
        raise DebError(
            f"cannot execute {deb_arch} binary on {HOST_ARCH} host; use --no-exec for inspection"
        )
    with tempfile.TemporaryDirectory(prefix="racktui-verify-deb-") as tmp:
        root = Path(tmp)
        binary = root / "usr/bin/racktui"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(binary_content)
        binary.chmod(binary_mode)
        base = root / "run"
        home = base / "home"
        home.mkdir(parents=True)
        xdg_config = base / "xdg-config"
        xdg_data = base / "xdg-data"
        xdg_cache = base / "xdg-cache"
        xdg_state = base / "xdg-state"
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(xdg_config),
            "XDG_DATA_HOME": str(xdg_data),
            "XDG_CACHE_HOME": str(xdg_cache),
            "XDG_STATE_HOME": str(xdg_state),
        }

        def run(*args: str) -> subprocess.CompletedProcess[str]:
            return subprocess.run(
                [str(binary), *args],
                env=env,
                cwd=home,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=5,
            )

        expected_version = f"racktui {cargo_version}\n"
        for flag in ("--version", "-V"):
            result = run(flag)
            if result.returncode != 0:
                errors.append(f"racktui {flag} exited {result.returncode}: {result.stderr.strip()}")
            if result.stdout != expected_version:
                errors.append(
                    f"racktui {flag} printed {result.stdout!r}, expected {expected_version!r}"
                )
            if result.stderr:
                errors.append(f"racktui {flag} wrote stderr: {result.stderr.strip()}")

        for flag in ("--help", "-h"):
            result = run(flag)
            if result.returncode != 0:
                errors.append(f"racktui {flag} exited {result.returncode}: {result.stderr.strip()}")
            if result.stderr:
                errors.append(f"racktui {flag} wrote stderr: {result.stderr.strip()}")
            for expected in (
                "Usage:",
                "--version",
                "--help",
                "~/.config/racktui/config.toml",
                "~/.local/share/racktui/vault",
            ):
                if expected not in result.stdout:
                    errors.append(f"racktui {flag} output missing {expected!r}")

        result = run("--definitely-invalid")
        if result.returncode == 0:
            errors.append("racktui invalid argument must exit non-zero")
        if "Usage" not in result.stderr:
            errors.append("racktui invalid argument must print usage to stderr")

        for path in (
            xdg_config,
            xdg_data,
            xdg_cache,
            xdg_state,
            home / ".config",
            home / ".local",
        ):
            if path.exists():
                errors.append(f"CLI flags created or touched XDG state at {path}")
    return errors


def verify(deb_path: Path, manifest_path: Path, execute: bool) -> list[str]:
    manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    package = manifest["package"]
    cargo_version = package["version"]
    deb_meta = package.get("metadata", {}).get("deb", {})
    revision = deb_meta.get("revision", "1")
    expected_version = (
        f"{cargo_version}-{revision}" if revision and revision != "0" else cargo_version
    )
    expected_maintainer = deb_meta.get("maintainer") or package["authors"][0]

    blob = deb_path.read_bytes()
    members = parse_ar(blob)
    if members.get("debian-binary") != b"2.0\n":
        raise DebError("debian-binary must contain '2.0\\n'")
    if "data.tar.zst" in members or "control.tar.zst" in members:
        raise DebError("zstd-compressed .deb archives are not supported by this verifier")
    control_entries = open_tar_member(members, "control")
    data_entries = open_tar_member(members, "data")

    control, errors = check_control_archive(control_entries)
    errors.extend(check_metadata(control, expected_version, expected_maintainer))
    expected_filename = f"racktui_{expected_version}_{control.get('Architecture', '')}.deb"
    if deb_path.name != expected_filename:
        errors.append(
            f"artifact filename must be {expected_filename}, got {deb_path.name}"
        )
    errors.extend(check_data_archive(data_entries))
    binary_entry = data_entries.get("usr/bin/racktui")
    if binary_entry is not None and binary_entry[1] is not None:
        check_needed_libraries(binary_entry[1], control.get("Depends", ""), errors)

    if execute and not errors:
        binary_entry = data_entries["usr/bin/racktui"]
        assert binary_entry[1] is not None
        errors.extend(
            check_runtime(
                binary_entry[1],
                REQUIRED_FILES["usr/bin/racktui"],
                cargo_version,
                control["Architecture"],
            )
        )
    return errors


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    deb_path = Path(args.deb)
    manifest_path = Path(args.manifest)
    try:
        if not deb_path.is_file():
            raise DebError(f"no such .deb file: {deb_path}")
        errors = verify(deb_path, manifest_path, not args.no_exec)
    except (DebError, OSError, KeyError, tomllib.TOMLDecodeError) as exc:
        print(f"verify_deb: error: {exc}", file=sys.stderr)
        return EXIT_INVALID
    if errors:
        for error in errors:
            print(f"verify_deb: error: {error}", file=sys.stderr)
        return EXIT_INVALID
    print(f"verified {deb_path}")
    return EXIT_OK


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

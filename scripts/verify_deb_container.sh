#!/bin/sh
# Verify a built Racktui .deb by running the Rust specs on Debian 12 and then
# installing/removing the package in clean Debian containers.
# Usage: scripts/verify_deb_container.sh <racktui_*.deb> [image...]
# Requires docker or podman, host dpkg-deb, python3 (3.11+), and network access.
set -eu

if [ "$#" -lt 1 ]; then
    echo "usage: $0 <racktui_*.deb> [debian-image...]" >&2
    exit 2
fi

deb=$1
shift
if [ ! -f "$deb" ]; then
    echo "error: no such .deb: $deb" >&2
    exit 2
fi
if [ "$#" -eq 0 ]; then
    set -- debian:bookworm debian:trixie
fi

if [ -n "${CONTAINER:-}" ]; then
    engine=$CONTAINER
elif command -v docker >/dev/null 2>&1; then
    engine=docker
elif command -v podman >/dev/null 2>&1; then
    engine=podman
else
    echo "error: docker or podman is required for container verification" >&2
    exit 2
fi

if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "error: dpkg-deb is required to inspect $deb" >&2
    exit 2
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "error: python3 (3.11+) is required to verify $deb" >&2
    exit 2
fi

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/.." && pwd)
manifest=${MANIFEST:-"$repo_root/Cargo.toml"}
if [ ! -f "$manifest" ]; then
    echo "error: manifest not found: $manifest" >&2
    exit 2
fi

expected_values=$(python3 - "$manifest" <<'PY'
import sys
import tomllib
from pathlib import Path

try:
    manifest = tomllib.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    package = manifest["package"]
    deb_meta = package.get("metadata", {}).get("deb", {})
    cargo_version = str(package["version"])
    revision = str(deb_meta.get("revision", "1"))
    deb_version = (
        f"{cargo_version}-{revision}"
        if revision and revision != "0"
        else cargo_version
    )
    maintainer = deb_meta.get("maintainer") or package["authors"][0]
except Exception as exc:
    print(f"error: cannot derive expectations from {sys.argv[1]}: {exc}", file=sys.stderr)
    raise SystemExit(1)
print(cargo_version)
print(deb_version)
print(maintainer)
PY
) || exit 2
expected_cargo_version=$(printf '%s\n' "$expected_values" | sed -n '1p')
expected_deb_version=$(printf '%s\n' "$expected_values" | sed -n '2p')
expected_maintainer=$(printf '%s\n' "$expected_values" | sed -n '3p')
if [ -z "$expected_cargo_version" ] || [ -z "$expected_deb_version" ] || [ -z "$expected_maintainer" ]; then
    echo "error: manifest $manifest is missing version or maintainer metadata" >&2
    exit 2
fi

if [ -n "${EXPECTED_ARCH:-}" ]; then
    expected_arch=$EXPECTED_ARCH
elif command -v dpkg >/dev/null 2>&1; then
    expected_arch=$(dpkg --print-architecture)
else
    case "$(uname -m)" in
        x86_64) expected_arch=amd64 ;;
        aarch64|arm64) expected_arch=arm64 ;;
        *) echo "error: cannot determine expected Debian architecture; set EXPECTED_ARCH" >&2; exit 2 ;;
    esac
fi

deb_dir=$(CDPATH= cd -- "$(dirname -- "$deb")" && pwd)
deb_name=$(basename -- "$deb")
deb_path="$deb_dir/$deb_name"
expected_name="racktui_${expected_deb_version}_${expected_arch}.deb"
if [ "$deb_name" != "$expected_name" ]; then
    echo "error: artifact filename must be $expected_name (got $deb_name)" >&2
    exit 2
fi

actual_version=$(dpkg-deb -f "$deb_path" Version)
actual_arch=$(dpkg-deb -f "$deb_path" Architecture)
actual_maintainer=$(dpkg-deb -f "$deb_path" Maintainer)
if [ "$actual_version" != "$expected_deb_version" ]; then
    echo "error: package Version $actual_version does not match manifest $expected_deb_version" >&2
    exit 2
fi
if [ "$actual_arch" != "$expected_arch" ]; then
    echo "error: package Architecture $actual_arch does not match expected $expected_arch" >&2
    exit 2
fi
if [ "$actual_maintainer" != "$expected_maintainer" ]; then
    echo "error: package Maintainer $actual_maintainer does not match manifest $expected_maintainer" >&2
    exit 2
fi

# Deep artifact contract (metadata, contents, permissions, ELF NEEDED) against
# the manifest; containers below verify real install/remove/purge and runtime.
python3 "$repo_root/scripts/verify_deb.py" --no-exec --manifest "$manifest" "$deb_path"

RUST_TEST_IMAGE=${RUST_TEST_IMAGE:-rust:1.89.0-bookworm}
echo "== running Rust tests on Debian 12 baseline ($RUST_TEST_IMAGE) =="
# shellcheck disable=SC2086
$engine run --rm \
    -v "$repo_root:/src:ro" \
    -w /src \
    -e CARGO_HOME=/tmp/cargo-home \
    -e CARGO_TARGET_DIR=/tmp/target \
    "$RUST_TEST_IMAGE" sh -euc 'cargo test --locked --all-targets'

for image in "$@"; do
    echo "== verifying $deb_name on $image =="
    # shellcheck disable=SC2086
    $engine run --rm -i \
        -v "$deb_path:/tmp/pkg/$deb_name:ro" \
        -e DEB_NAME="$deb_name" \
        -e EXPECTED_DEB_VERSION="$expected_deb_version" \
        -e EXPECTED_ARCH="$expected_arch" \
        -e EXPECTED_MAINTAINER="$expected_maintainer" \
        -e EXPECTED_CARGO_VERSION="$expected_cargo_version" \
        "$image" sh -s <<'CONTAINER_CHECK'
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
cd /tmp/pkg
apt-get install -y --no-install-recommends "./$DEB_NAME"

# Installed control metadata against independent manifest expectations.
test "$(dpkg-query -W -f='${Package}' racktui)" = "racktui"
test "$(dpkg-query -W -f='${Version}' racktui)" = "$EXPECTED_DEB_VERSION"
arch=$(dpkg-query -W -f='${Architecture}' racktui)
test "$arch" = "$EXPECTED_ARCH"
test "$arch" = "$(dpkg --print-architecture)"
test "$(dpkg-query -W -f='${Maintainer}' racktui)" = "$EXPECTED_MAINTAINER"
test "$(dpkg-query -W -f='${Section}' racktui)" = "utils"
test "$(dpkg-query -W -f='${Priority}' racktui)" = "optional"

# Installed package contents, permissions, ownership, and absence of setuid/state/services.
test -x /usr/bin/racktui
test -f /usr/share/man/man1/racktui.1.gz
test -f /usr/share/doc/racktui/copyright
gzip -t /usr/share/man/man1/racktui.1.gz
for entry in \
    "/usr/bin/racktui:755" \
    "/usr/share/man/man1/racktui.1.gz:644" \
    "/usr/share/doc/racktui/copyright:644"
do
    path=${entry%:*}
    mode=${entry##*:}
    test "$(stat -c '%a' "$path")" = "$mode"
    test "$(stat -c '%u:%g' "$path")" = "0:0"
done
for path in $(dpkg -L racktui); do
    if [ -f "$path" ]; then
        mode=$(stat -c '%a' "$path")
        test $((0$mode & 06000)) -eq 0
    fi
done
if dpkg -L racktui | grep -Eq '^/etc/racktui|/config\.toml$|/vault$|/vault\.bak-|systemd|\.service$'; then
    echo "error: package contains config, Vault, or service files" >&2
    exit 1
fi
for forbidden in preinst postinst prerm postrm conffiles triggers; do
    test ! -e "/var/lib/dpkg/info/racktui.$forbidden"
done

# Pre-existing real XDG user state must survive CLI flags, TUI smoke, remove, and purge.
tmp=$(mktemp -d)
preserve=$(mktemp -d)
preserve_home="$preserve/home"
mkdir -p "$preserve_home/.config/racktui" "$preserve_home/.local/share/racktui"
config_file="$preserve_home/.config/racktui/config.toml"
vault_file="$preserve_home/.local/share/racktui/vault"
sentinel_file="$preserve_home/.local/share/racktui/sentinel"
printf 'auto_lock_secs = 0\n' > "$config_file"
printf 'pre-existing encrypted vault sentinel\n' > "$vault_file"
printf 'keep-me\n' > "$sentinel_file"
find "$preserve_home" -type f -print | sort > "$preserve/files.before"
preserved_intact() {
    find "$preserve_home" -type f -print | sort > "$preserve/files.current"
    cmp "$preserve/files.before" "$preserve/files.current"
    test "$(cat "$config_file")" = "auto_lock_secs = 0"
    test "$(cat "$vault_file")" = "pre-existing encrypted vault sentinel"
    test "$(cat "$sentinel_file")" = "keep-me"
}

# Installed binary CLI behavior, without a TTY, using real XDG paths under HOME.
clean_env() {
    env -i \
        PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
        HOME="$preserve_home" \
        "$@"
}
test "$(clean_env /usr/bin/racktui --version)" = "racktui $EXPECTED_CARGO_VERSION"
test "$(clean_env /usr/bin/racktui -V)" = "racktui $EXPECTED_CARGO_VERSION"
for flag in --help -h; do
    help_out=$(clean_env /usr/bin/racktui "$flag")
    printf '%s\n' "$help_out" | grep -q 'Usage:'
    printf '%s\n' "$help_out" | grep -q -- '--version'
    printf '%s\n' "$help_out" | grep -q -- '--help'
    printf '%s\n' "$help_out" | grep -q '~/.config/racktui/config.toml'
    printf '%s\n' "$help_out" | grep -q '~/.local/share/racktui/vault'
done
if clean_env /usr/bin/racktui --definitely-invalid >"$tmp/out" 2>"$tmp/err"; then
    echo "error: invalid argument must fail" >&2
    exit 1
fi
test ! -s "$tmp/out"
grep -q 'Usage' "$tmp/err"
test ! -e "$preserve_home/.cache/racktui"
test ! -e "$preserve_home/.local/state/racktui"
preserved_intact

# PTY smoke run starts the TUI and shows the first-run vault setup screen in a clean env.
mkdir -p "$tmp/pty-home"
pty_out="$tmp/pty.out"
if timeout 3 env -i \
    PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    HOME="$tmp/pty-home" \
    XDG_CONFIG_HOME="$tmp/pty-config" \
    XDG_DATA_HOME="$tmp/pty-data" \
    TERM=xterm-256color \
    script -qec 'stty rows 24 cols 100; exec /usr/bin/racktui' /dev/null >"$pty_out" 2>&1
then
    :
else
    rc=$?
    if [ "$rc" -ne 124 ]; then
        cat "$pty_out" >&2
        exit 1
    fi
fi
grep -q 'Create your vault' "$pty_out"
preserved_intact

# Both remove and purge must leave pre-existing XDG data intact.
apt-get remove -y racktui >/dev/null
test ! -e /usr/bin/racktui
test ! -e /usr/share/man/man1/racktui.1.gz
test ! -e /usr/share/doc/racktui/copyright
preserved_intact
apt-get install -y --no-install-recommends "./$DEB_NAME" >/dev/null
test -x /usr/bin/racktui
apt-get purge -y racktui >/dev/null
test ! -e /usr/bin/racktui
test ! -e /usr/share/man/man1/racktui.1.gz
test ! -e /usr/share/doc/racktui/copyright
preserved_intact
rm -rf "$tmp" "$preserve"
echo "verified racktui in container"
CONTAINER_CHECK
done

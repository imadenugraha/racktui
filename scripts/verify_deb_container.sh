#!/bin/sh
# Verify a built Racktui .deb by installing it in clean Debian containers.
# Usage: scripts/verify_deb_container.sh <racktui_*.deb> [image...]
# Requires docker or podman and network access for apt repositories.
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

deb_dir=$(CDPATH= cd -- "$(dirname -- "$deb")" && pwd)
deb_name=$(basename -- "$deb")
deb_path="$deb_dir/$deb_name"
deb_version=$(dpkg-deb -f "$deb_path" Version)
deb_arch=$(dpkg-deb -f "$deb_path" Architecture)
deb_maintainer=$(dpkg-deb -f "$deb_path" Maintainer)
cargo_version=${deb_version%-*}

for image in "$@"; do
    echo "== verifying $deb_name on $image =="
    # shellcheck disable=SC2086
    $engine run --rm -i \
        -v "$deb_path:/tmp/pkg/$deb_name:ro" \
        -e DEB_NAME="$deb_name" \
        -e EXPECTED_DEB_VERSION="$deb_version" \
        -e EXPECTED_ARCH="$deb_arch" \
        -e EXPECTED_MAINTAINER="$deb_maintainer" \
        -e EXPECTED_CARGO_VERSION="$cargo_version" \
        "$image" sh -s <<'CONTAINER_CHECK'
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
cd /tmp/pkg
apt-get install -y --no-install-recommends "./$DEB_NAME"

# Control metadata.
test "$(dpkg-query -W -f='${Package}' racktui)" = "racktui"
test "$(dpkg-query -W -f='${Version}' racktui)" = "$EXPECTED_DEB_VERSION"
arch=$(dpkg-query -W -f='${Architecture}' racktui)
test "$arch" = "$EXPECTED_ARCH"
test "$arch" = "$(dpkg --print-architecture)"
test "$(dpkg-query -W -f='${Maintainer}' racktui)" = "$EXPECTED_MAINTAINER"
test "$(dpkg-query -W -f='${Section}' racktui)" = "utils"
test "$(dpkg-query -W -f='${Priority}' racktui)" = "optional"
description=$(dpkg-query -W -f='${Description}' racktui)
printf '%s\n' "$description" | grep -qi 'vault'
printf '%s\n' "$description" | grep -qi 'terminal'
depends=$(dpkg-query -W -f='${Depends}' racktui)
printf '%s\n' "$depends" | grep -q 'libc6'
if printf '%s\n' "$depends" | tr 'A-Z' 'a-z' | grep -Eq 'libssl|openssl|rustc|cargo'; then
    echo "error: unexpected build/OpenSSL/Rust dependency: $depends" >&2
    exit 1
fi

# Package contents, permissions, ownership, and absence of setuid/state/services.
test -x /usr/bin/racktui
test -f /usr/share/man/man1/racktui.1.gz
test -f /usr/share/doc/racktui/copyright
gzip -t /usr/share/man/man1/racktui.1.gz
grep -q 'Apache-2.0' /usr/share/doc/racktui/copyright
grep -q 'TERMS AND CONDITIONS' /usr/share/doc/racktui/copyright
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

# Installed binary CLI behavior, without a TTY and without creating XDG state.
tmp=$(mktemp -d)
mkdir -p "$tmp/home"
clean_env() {
    env -i \
        PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
        HOME="$tmp/home" \
        XDG_CONFIG_HOME="$tmp/xdg-config" \
        XDG_DATA_HOME="$tmp/xdg-data" \
        XDG_CACHE_HOME="$tmp/xdg-cache" \
        XDG_STATE_HOME="$tmp/xdg-state" \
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
for path in \
    "$tmp/xdg-config" "$tmp/xdg-data" "$tmp/xdg-cache" "$tmp/xdg-state" \
    "$tmp/home/.config" "$tmp/home/.local"
do
    test ! -e "$path"
done

# PTY smoke run starts the TUI and shows the first-run vault setup screen.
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

# Removing/purging the package must leave pre-existing user XDG data untouched.
preserve=$(mktemp -d)
mkdir -p "$preserve/xdg-config/racktui" "$preserve/xdg-data/racktui"
printf 'existing config\n' > "$preserve/xdg-config/racktui/config.toml"
printf 'existing vault\n' > "$preserve/xdg-data/racktui/vault"
apt-get purge -y racktui >/dev/null
test ! -e /usr/bin/racktui
test ! -e /usr/share/man/man1/racktui.1.gz
test ! -e /usr/share/doc/racktui/copyright
test "$(cat "$preserve/xdg-config/racktui/config.toml")" = "existing config"
test "$(cat "$preserve/xdg-data/racktui/vault")" = "existing vault"
rm -rf "$tmp" "$preserve"
echo "verified racktui in container"
CONTAINER_CHECK
done

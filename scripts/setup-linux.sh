#!/usr/bin/env bash
# Bootstrap from a checkout. System packages are opt-in for disposable runners.
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

if (( $# > 1 )) || [[ $# == 1 && $1 != --system ]]; then
    echo "Usage: $0 [--system]" >&2
    exit 2
fi
if [[ $(uname -s) != Linux ]]; then
    echo "Folio currently requires Linux." >&2
    exit 1
fi

if [[ ${1:-} == --system ]]; then
    elevate=()
    if (( EUID != 0 )); then
        elevate=(sudo -n)
    fi
    "${elevate[@]}" apt-get update
    "${elevate[@]}" env DEBIAN_FRONTEND=noninteractive apt-get install -y \
        ca-certificates curl git build-essential pkg-config \
        libfontconfig1 fonts-dejavu-core fonts-noto-core libxkbcommon-dev xkb-data weston \
        at-spi2-core dbus-daemon gir1.2-atspi-2.0 gir1.2-gtk-3.0 python3-gi \
        libreoffice-calc libreoffice-gtk3 python3-uno
fi

export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v rustup >/dev/null; then
    # Pin the installer independently of the compiler in rust-toolchain.toml.
    arch=$(uname -m)
    case "$arch" in
        x86_64) sha=4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10 ;;
        aarch64) sha=9732d6c5e2a098d3521fca8145d826ae0aaa067ef2385ead08e6feac88fa5792 ;;
        *) echo "Install rustup for $arch and retry." >&2; exit 1 ;;
    esac
    tmp=$(mktemp -d)
    trap 'rm -f -- "$tmp/rustup-init" && rmdir -- "$tmp"' EXIT
    curl --proto '=https' -fsSL --retry 3 \
        "https://static.rust-lang.org/rustup/archive/1.29.0/$arch-unknown-linux-gnu/rustup-init" \
        -o "$tmp/rustup-init"
    printf '%s  %s\n' "$sha" "$tmp/rustup-init" | sha256sum --check
    chmod +x "$tmp/rustup-init"
    "$tmp/rustup-init" -y --no-modify-path --default-toolchain none
fi

# rustup reads the profile and components from rust-toolchain.toml. An
# environment or directory override can take precedence over that file.
rustup show active-toolchain
channel=$(awk -F '"' '/^channel *=/ {print $2}' rust-toolchain.toml)
if [[ $(rustc --version) != "rustc $channel "* ]]; then
    echo "Remove the toolchain override. Folio requires Rust $channel." >&2
    exit 1
fi
rustc --version
cargo fmt --version
cargo clippy --version
host=$(rustc -vV | sed -n 's/^host: //p')
cargo fetch --locked --target "$host"
echo "For cargo commands, include ${CARGO_HOME:-$HOME/.cargo}/bin in PATH."

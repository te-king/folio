#!/bin/sh
# Build Folio and install it for the current user, or below $PREFIX.
set -eu
cd "$(dirname "$0")/.."
prefix=${PREFIX:-$HOME/.local}
id=io.github.te_king.Folio
cargo build --release --locked -p folio-desktop
target=${CARGO_TARGET_DIR:-target}
install -D "$target/release/folio" "$prefix/bin/folio"
install -Dm644 "packaging/$id.desktop" "$prefix/share/applications/$id.desktop"
install -Dm644 "packaging/$id.svg" "$prefix/share/icons/hicolor/scalable/apps/$id.svg"
echo "Installed $prefix/bin/folio"

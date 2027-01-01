#!/bin/sh
# Check normal dependencies only. Integration tests may use a real renderer.
set -eu

# check PACKAGE FORBIDDEN: fail if a matching crate is in the dependency tree.
check() {
    tree=$(cargo tree --locked --edges normal --prefix none -p "$1")
    if printf '%s\n' "$tree" | grep -v "^$1 " | grep -E "^($2) "; then
        echo "Unexpected dependency in $1" >&2
        exit 1
    fi
}

graphical='folio-(desktop|wayland|renderer)|smithay|blitz-[^ ]+|winit|wayland-[^ ]+|vello|wgpu'
for package in folio-app folio-assistant folio-calendar folio-eval folio-files folio-html \
    folio-interaction folio-layout folio-notes folio-ollama folio-panels folio-plugin-sdk \
    folio-plugins folio-runtime folio-ui; do
    check "$package" "$graphical"
done

# Window policy must not know about any other part of Folio either.
check folio-shell "folio-[^ ]+|$graphical"

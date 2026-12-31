#!/bin/sh
# Check normal dependencies only. Integration tests may use a real renderer.
set -eu
for package in folio-notes folio-plugin-sdk folio-ui folio-panels folio-app folio-runtime folio-calendar folio-files folio-layout folio-plugins folio-interaction folio-assistant; do
    tree=$(cargo tree --locked --edges normal --prefix none -p "$package")
    if printf '%s\n' "$tree" | grep -E '^(folio-(desktop|wayland|renderer)|smithay|blitz-[^ ]+|winit|vello|wgpu) '; then
        echo "Unexpected graphical dependency in $package" >&2
        exit 1
    fi
done

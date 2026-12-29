#!/bin/sh
# Call from the root of the Rust workspace after a release build.
set -eu
bin=target/release/folio-calendar
out=target/render-check
mkdir -p "$out"
render() {
    file=$1
    shift
    "$bin" --date 2026-05-13 --snapshot "$out/$file.png" "$@"
}
render calendar
render focus --focus
render compact --focus --compact
render agenda --agenda
render narrow --focus --size 390x844
cat apps/calendar/fis/0*.fis | render restored --stdin
cmp "$out/calendar.png" "$out/restored.png"
if cmp -s "$out/focus.png" "$out/calendar.png" || cmp -s "$out/focus.png" "$out/compact.png"; then
    echo "Expected distinct focus and compact states" >&2
    exit 1
fi
echo "FIS round trip restored the base render exactly."

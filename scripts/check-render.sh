#!/bin/sh
# Run from the workspace root. A display and a GPU are optional.
set -eu
bin=${FOLIO_BIN:-target/debug/folio}
out=${FOLIO_OUT:-target/render-check}
mkdir -p "$out"
render() {
    name=$1
    shift
    "$bin" --snapshot "$out/$name.png" --html "$out/$name.html" "$@"
    test -s "$out/$name.png"
    grep -q '<folio-surface' "$out/$name.html"
    grep -q '<folio-mark' "$out/$name.html"
}
render desktop
render floating --cascade
render snapped --layout examples/side-by-side.json
if cmp -s "$out/floating.png" "$out/snapped.png" || cmp -s "$out/desktop.png" "$out/snapped.png"; then
    echo 'The saved split layout did not restore' >&2
    exit 1
fi
if cmp -s "$out/desktop.png" "$out/floating.png"; then
    echo 'Cascading windows did not change the desktop' >&2
    exit 1
fi
render notes --app notes
grep -q "Write your first note" "$out/notes.html"
render notes-narrow --app notes --size 390x844
render calendar --app calendar
render focus --app calendar --panel examples/focus.html
render narrow --app calendar --panel examples/focus.html --size 390x844
render files --app files
render files-images --app files --panel examples/images.html
render files-narrow --app files --size 390x844
render search --app files --panel examples/search.html --size 390x844
render draft --app calendar --panel examples/plan.html
render tickets --app calendar --panel examples/tickets.html
render rename --app files --panel examples/rename.html
render collection --app files --panel examples/collection.html
render popup --app files --panel examples/rename.html --panel-placement popup
render popup-mobile --app files --panel examples/rename.html --panel-placement popup --size 390x844
render detached --app calendar --panel examples/tickets.html --panel-placement window
grep -q "tool-calendar" "$out/detached.html"
"$bin" --panel examples/tickets.html --panel-placement window --size 800x620 --snapshot "$out/standalone.png" --html "$out/standalone.html"
grep -q "tool-local" "$out/standalone.html"
test -s "$out/standalone.png"
render cleared --app calendar --panel examples/dismiss.html
cmp "$out/calendar.png" "$out/cleared.png"
if cmp -s "$out/calendar.png" "$out/focus.png" || cmp -s "$out/files.png" "$out/files-images.png"; then
    echo 'A panel failed to change its application' >&2
    exit 1
fi
if "$bin" --app calendar --panel examples/images.html --snapshot "$out/invalid.png" 2>/dev/null; then
    echo 'Calendar accepted a Files panel' >&2
    exit 1
fi

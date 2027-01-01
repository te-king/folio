#!/bin/sh
# Run from the workspace root. A display and a GPU are optional.
set -eu
bin=${FOLIO_BIN:-target/debug/folio}
out=${FOLIO_OUT:-target/render-check}
root=examples/launch
mkdir -p "$out"
render() {
    name=$1
    shift
    "$bin" --root "$root" --snapshot "$out/$name.png" --html "$out/$name.html" "$@"
    test -s "$out/$name.png"
    grep -q '<folio-surface' "$out/$name.html"
    grep -q '<folio-mark' "$out/$name.html"
}
# Compare exports without the clock, which can change between renders.
same() {
    for name in "$1" "$2"; do
        sed 's|<time>[^<]*</time>||' "$out/$name.html" > "$out/$name.cmp"
    done
    cmp -s "$out/$1.cmp" "$out/$2.cmp"
}
render desktop
render two --layout examples/side-by-side.json
render floating --cascade
if same two desktop || same floating desktop; then
    echo 'The layout options did not change the desktop' >&2
    exit 1
fi
render narrow --size 390x844
render images --panel examples/images.html
render search --panel examples/search.html --size 390x844
render tickets --panel examples/tickets.html
render rename --panel examples/rename.html
render collection --panel examples/collection.html
render popup --panel examples/rename.html --panel-placement popup
render popup-mobile --panel examples/rename.html --panel-placement popup --size 390x844
render detached --files --panel examples/tickets.html --panel-placement window
grep -q "tool-files" "$out/detached.html"
"$bin" --root "$root" --panel examples/tickets.html --panel-placement window --size 800x620 --snapshot "$out/standalone.png" --html "$out/standalone.html"
grep -q "tool-local" "$out/standalone.html"
test -s "$out/standalone.png"
render cleared --panel examples/dismiss.html
if ! same desktop cleared; then
    echo 'Dismissing a panel changed the desktop' >&2
    exit 1
fi
if same desktop images; then
    echo 'A panel failed to change its application' >&2
    exit 1
fi
if "$bin" --root "$root" --panel examples/proof.html --snapshot "$out/invalid.png" 2>/dev/null; then
    echo 'Files accepted a panel without its grants' >&2
    exit 1
fi

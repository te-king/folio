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
render panel --panel examples/panel.html
render panel-mobile --panel examples/panel.html --size 390x844
render popup --panel examples/panel.html --panel-placement popup
render popup-mobile --panel examples/panel.html --panel-placement popup --size 390x844
render detached --panel examples/panel.html --panel-placement window
grep -q "tool-files" "$out/detached.html"
if same desktop panel; then
    echo 'A panel did not change the desktop' >&2
    exit 1
fi
if "$bin" --root "$root" --panel examples/proof.html --snapshot "$out/invalid.png" 2>/dev/null; then
    echo 'A panel was accepted without its grants' >&2
    exit 1
fi

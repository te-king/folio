#!/bin/sh
# Call from the workspace root after a release build of the workspace.
set -eu
# Multiple software rasterizer workers can vary edge coverage by a few
# pixels. Use a single Mesa worker for byte comparisons unless overridden.
export LP_NUM_THREADS="${LP_NUM_THREADS:-1}"
out=target/render-check
mkdir -p "$out"
render() {
    file=$1
    shift
    "$bin" --snapshot "$out/$file.png" "$@"
}
distinct() {
    if cmp -s "$out/$1.png" "$out/$2.png"; then
        echo "Expected different images for $1 and $2" >&2
        exit 1
    fi
}
calendar() {
    name=$1
    shift
    render "$name" --date 2026-05-13 "$@"
}
check_forms() {
    app=$1
    shift
    render "$app-search" "$@" --patch examples/search.fis
    render "$app-search-compact" "$@" --patch examples/search.fis --patch examples/compact-search.fis
    distinct "$app" "$app-search"
    distinct "$app-search" "$app-search-compact"
    printf '@drop concise;' | render "$app-search-restored" "$@" --patch examples/search.fis --patch examples/compact-search.fis --stdin
    cmp "$out/$app-search.png" "$out/$app-search-restored.png"
    printf '@drop concise; @drop find;' | render "$app-base-restored" "$@" --patch examples/search.fis --patch examples/compact-search.fis --stdin
    cmp "$out/$app.png" "$out/$app-base-restored.png"
    render "$app-responsive-narrow" "$@" --patch examples/responsive.fis --size 360x844
    render "$app-responsive-wide" "$@" --patch examples/responsive.fis --size 640x844
    sizing='@layer stacked { #results { basis: 500; } }'
    printf '%s' "$sizing" | render "$app-responsive-stacked" "$@" --patch examples/responsive.fis --size 640x844 --stdin
    distinct "$app-responsive-wide" "$app-responsive-stacked"
    printf '%s @drop stacked;' "$sizing" | render "$app-responsive-restored" "$@" --patch examples/responsive.fis --size 640x844 --stdin
    cmp "$out/$app-responsive-wide.png" "$out/$app-responsive-restored.png"
}
bin=target/release/folio-calendar
calendar calendar
calendar calendar-window --window
calendar calendar-system --window --system-decorations
distinct calendar calendar-window
distinct calendar-window calendar-system
calendar focus --focus
calendar compact --focus --compact
# A preset may be dropped, re-applied and edited by file patches.
calendar ordered --focus --patch apps/calendar/fis/04-dismiss.fis --focus --patch apps/calendar/fis/02-compact.fis
cmp "$out/compact.png" "$out/ordered.png"
calendar agenda --agenda
calendar narrow --focus --size 390x844
calendar calendar-plan --form
calendar calendar-plan-narrow --form --size 390x844
distinct calendar calendar-plan
check_forms calendar --date 2026-05-13
calendar calendar-quick --patch examples/quick-look.fis
cat apps/calendar/fis/0*.fis | calendar restored --stdin
cmp "$out/calendar.png" "$out/restored.png"
distinct calendar focus
distinct focus compact
distinct calendar agenda
distinct calendar calendar-quick
echo "Calendar restored the base render exactly."

bin=target/release/folio-files
render files
render files-window --window
distinct files files-window
render files-images --images
render files-refine --form
render files-refine-narrow --form --size 390x844
distinct files files-refine
check_forms files
render files-quick --patch examples/quick-look.fis
render files-compact --images --compact
render files-list --list --largest
render files-narrow --size 390x844
render files-disk --root apps/files/assets
render files-empty --root apps/files/assets --query no-match
cat apps/files/fis/0*.fis | render files-restored --stdin
cmp "$out/files.png" "$out/files-restored.png"
distinct files files-images
distinct files-images files-compact
distinct files files-list
distinct files files-quick
distinct files-disk files-empty
echo "Files restored the base render exactly."

bin=target/release/folio-preview
render desktop
render desktop-files --active files
render desktop-narrow --size 390x844
render desktop-files-narrow --active files --size 390x844
distinct desktop desktop-files
distinct desktop-narrow desktop-files-narrow
echo "The shared dock renders both focus states at both widths."

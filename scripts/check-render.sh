#!/bin/sh
# Call from the workspace root after a release build of both apps.
set -eu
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
bin=target/release/folio-calendar
calendar calendar
calendar focus --focus
calendar compact --focus --compact
calendar agenda --agenda
calendar narrow --focus --size 390x844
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
render files-images --images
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

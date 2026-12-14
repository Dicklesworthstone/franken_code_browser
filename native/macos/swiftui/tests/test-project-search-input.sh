#!/bin/sh
# Production project-search admission and native composition regressions.
# Run on a physical Mac through strict RCH at the reviewed source revision.
set -eu
if [ "$(uname -s)" != Darwin ]; then
    printf '%s\n' 'Project search input tests require native AppKit on a physical Mac.' >&2
    exit 2
fi
src=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=$(mktemp -d "${TMPDIR:-/tmp}/fcb-project-search-input.XXXXXX")
swiftc -swift-version 6 -warnings-as-errors -parse-as-library \
    "$src/AtlasProjectSearchInput.swift" "$src/tests/AtlasProjectSearchInputTests.swift" \
    -o "$out/project-search-input-tests"
"$out/project-search-input-tests" >"$out/input.log" 2>&1
cat "$out/input.log"
swiftc -swift-version 6 -warnings-as-errors -parse-as-library \
    "$src/AtlasProjectSearchField.swift" "$src/tests/AtlasProjectSearchFieldTests.swift" \
    -o "$out/project-search-field-tests"
"$out/project-search-field-tests" >"$out/positive.log" 2>&1
cat "$out/positive.log"
if "$out/project-search-field-tests" --negative-control >"$out/negative-control.log" 2>&1; then
    printf '%s\n' 'Project search field negative control unexpectedly passed.' >&2
    exit 1
fi
if ! grep -q 'FAIL AtlasProjectSearchField: native edits belong only to their owning window' "$out/negative-control.log"; then
    cat "$out/negative-control.log" >&2
    printf '%s\n' 'Negative control failed before reaching the input ownership oracle.' >&2
    exit 1
fi
printf 'Retained native test artifacts: %s\n' "$out"

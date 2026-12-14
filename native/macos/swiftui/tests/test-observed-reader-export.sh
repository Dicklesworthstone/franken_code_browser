#!/bin/sh
# Fresh observed-range export receipts, source/destination lifetime and C ABI.
# Run through the independent strict-RCH verifier at the reviewed revision.
# Injected transports do not qualify filesystem effects or physical Mac UI.
set -eu
src=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=$(mktemp -d "${TMPDIR:-/tmp}/fcb-observed-export.XXXXXX")
set --
if [ "$(uname -s)" = Linux ]; then set -- -static-stdlib; fi
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" \
    "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" "$src/AtlasObservedReaderExport.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderExportTests.swift" -o "$out/model"
"$out/model"
clang -std=gnu11 -Wall -Wextra -Werror -c "$src/tests/AtlasObservedReaderExportBridgeFixtures.c" -o "$out/fixture.o"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" \
    "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" "$src/AtlasObservedReaderExport.swift" \
    "$src/AtlasObservedReaderExportBridge.swift" "$src/tests/AtlasObservedReaderExportBridgeTests.swift" "$out/fixture.o" -o "$out/bridge"
"$out/bridge"
printf 'Retained test artifacts: %s\n' "$out"

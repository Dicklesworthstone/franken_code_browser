#!/bin/sh
# Production observed-range wire/model and ABI adapters with injected receipts.
# Run only through the independent strict-RCH verifier at the exact revision.
# These tests do not qualify filesystem policy, native shaping or physical Mac UI.
set -eu
src=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=$(mktemp -d "${TMPDIR:-/tmp}/fcb-observed-reader.XXXXXX")
set --
if [ "$(uname -s)" = Linux ]; then set -- -static-stdlib; fi
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderTests.swift" "$src/tests/AtlasObservedReaderByteWindowTests.swift" -o "$out/model"
"$out/model"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderSearchTests.swift" "$src/tests/AtlasObservedReaderRawSearchTests.swift" -o "$out/search"
"$out/search"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderExpressionTests.swift" -o "$out/expression"
"$out/expression"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderRegexTests.swift" -o "$out/regex"
"$out/regex"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderSelectionTests.swift" -o "$out/selection"
"$out/selection"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" \
    "$src/AtlasPinnedReaders.swift" "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderPinTests.swift" -o "$out/pins"
"$out/pins"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" \
    "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderModel.swift" "$src/AtlasObservedReaderComparisonModel.swift" \
    "$src/tests/AtlasObservedReaderFixture.swift" "$src/tests/AtlasObservedReaderComparisonTests.swift" -o "$out/comparison"
"$out/comparison"
clang -std=gnu11 -Wall -Wextra -Werror -c "$src/tests/AtlasObservedReaderBridgeFixtures.c" -o "$out/fixture.o"
swiftc "$@" -swift-version 6 -warnings-as-errors \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCoordinator.swift" \
    "$src/AtlasSource.swift" "$src/AtlasByteWindow.swift" "$src/AtlasObservedReader.swift" "$src/AtlasObservedReaderComparison.swift" "$src/AtlasObservedReaderSearch.swift" "$src/AtlasObservedReaderBridge.swift" \
    "$src/tests/AtlasObservedReaderBridgeTests.swift" "$out/fixture.o" -o "$out/bridge"
"$out/bridge"
printf 'Retained test artifacts: %s\n' "$out"

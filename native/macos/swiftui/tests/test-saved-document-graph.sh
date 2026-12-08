#!/bin/sh
# Production saved documentation graph/path decoding, accepted pages and exact
# independent readers. Run later through the strict-RCH verifier; this injected
# transport does not qualify extraction, the native ABI or physical Mac UI.
set -eu
src=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
out=$(mktemp -d "${TMPDIR:-/tmp}/fcb-saved-document-graph.XXXXXX")
set --
if [ "$(uname -s)" = Linux ]; then set -- -static-stdlib; fi
swiftc "$@" -swift-version 6 -warnings-as-errors -D FCB_SAVED_SEARCH_TESTS \
    "$src/AtlasSearch.swift" "$src/AtlasSearchExpression.swift" "$src/AtlasSearchCapture.swift" \
    "$src/AtlasSearchCoordinator.swift" "$src/AtlasProjectIO.swift" \
    "$src/AtlasByteWindow.swift" "$src/AtlasReader.swift" "$src/AtlasReaderSearch.swift" "$src/AtlasReaderComparison.swift" \
    "$src/AtlasReaderOutline.swift" "$src/AtlasReaderReferences.swift" "$src/AtlasReaderDocument.swift" "$src/AtlasDocumentDisplay.swift" \
    "$src/AtlasReaderTextSelection.swift" "$src/AtlasReaderCoordinator.swift" "$src/AtlasCapturedReader.swift" "$src/AtlasSuppliedReader.swift" \
    "$src/AtlasNavigationHistory.swift" "$src/AtlasSource.swift" "$src/AtlasDocumentPreviewModel.swift" "$src/AtlasPagedReaderModel.swift" \
    "$src/AtlasSavedRepository.swift" "$src/AtlasSavedRepositoryTrails.swift" "$src/AtlasSavedTrailAuthoring.swift" \
    "$src/AtlasSavedRepositoryIndexBuild.swift" "$src/AtlasSavedRepositoryCatalog.swift" "$src/AtlasSavedRepositoryImports.swift" \
    "$src/AtlasSavedRepositoryPaths.swift" "$src/AtlasSavedRepositorySearch.swift" "$src/AtlasSavedRepositoryReader.swift" \
    "$src/AtlasSavedRepositoryModel.swift" "$src/tests/AtlasSavedRepositoryTests.swift" \
    "$src/tests/AtlasSavedDocumentGraphTests.swift" -o "$out/saved-document-graph-tests"
"$out/saved-document-graph-tests"
printf 'Retained test artifacts: %s\n' "$out"

#!/bin/sh
# Builds FrankenCodeBrowser.app: SwiftUI shell + Rust engine (staticlib).
# Requires: libfcb_bridge.a built from this workspace and Xcode swiftc.
set -eu
cd "$(dirname "$0")/.."
case "$(uname -m)" in
    arm64) HOST_TARGET=aarch64-apple-darwin ;;
    x86_64) HOST_TARGET=x86_64-apple-darwin ;;
    *) echo 'unsupported macOS architecture' >&2; exit 2 ;;
esac
BRIDGE="${FCB_BRIDGE_LIB:-../../target/$HOST_TARGET/release/libfcb_bridge.a}"
APP="${FCB_APP_OUTPUT:-target/FrankenCodeBrowser.app}"
SWIFT_TARGET="${FCB_SWIFT_TARGET:-$(uname -m)-apple-macosx14.0}"
[ -f "$BRIDGE" ] || { echo "missing fcb-bridge archive: $BRIDGE" >&2; exit 2; }
[ ! -e "$APP" ] && [ ! -L "$APP" ] || { echo "app output already exists: $APP" >&2; exit 2; }
# An explicitly supplied CLI must be usable before creating any destination.
# App Store builds deliberately omit the unsandboxed command-line executable.
CLI=${FCB_CLI_BIN:-}
if [ "${FCB_APP_STORE:-0}" = 1 ]; then CLI=''; fi
if [ -n "$CLI" ]; then
    case "$CLI" in /*) ;; *) echo 'FCB_CLI_BIN must be an absolute executable path' >&2; exit 2 ;; esac
    [ -f "$CLI" ] && [ -x "$CLI" ] || { echo "missing executable fcb CLI: $CLI" >&2; exit 2; }
fi
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp swiftui/Resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
set -- -O -target "$SWIFT_TARGET" -parse-as-library
if [ "${FCB_APP_STORE:-0}" = 1 ]; then
    set -- "$@" -D FCB_APP_STORE
fi
xcrun swiftc "$@" swiftui/AtlasCamera.swift swiftui/AtlasCity.swift swiftui/AtlasCityModel.swift swiftui/AtlasCityMetalView.swift swiftui/AtlasCityView.swift swiftui/AtlasNavigationHistory.swift swiftui/AtlasFolderNavigation.swift swiftui/AtlasFolderPersistence.swift swiftui/AtlasReaderArrangementRestoration.swift swiftui/AtlasDocumentLinkHistory.swift swiftui/AtlasWorkspaceReaderHistory.swift swiftui/AtlasReaderAtlasNavigation.swift swiftui/AtlasSource.swift swiftui/AtlasSourceReader.swift swiftui/AtlasByteWindow.swift swiftui/AtlasReader.swift swiftui/AtlasObservedReader.swift swiftui/AtlasObservedReaderComparison.swift swiftui/AtlasObservedReaderComparisonModel.swift swiftui/AtlasObservedReaderComparisonView.swift swiftui/AtlasObservedReaderSearch.swift swiftui/AtlasObservedReaderBridge.swift swiftui/AtlasObservedReaderModel.swift swiftui/AtlasObservedReaderExport.swift swiftui/AtlasObservedReaderExportBridge.swift swiftui/AtlasObservedReaderExportView.swift swiftui/AtlasHexReaderView.swift swiftui/AtlasObservedReaderView.swift swiftui/AtlasReaderDocument.swift swiftui/AtlasDocumentDisplay.swift swiftui/AtlasDocumentDisplayView.swift swiftui/AtlasReaderDocumentBridge.swift swiftui/AtlasReaderTextSelection.swift swiftui/AtlasReaderCoordinator.swift swiftui/AtlasReaderTextSelectionBridge.swift swiftui/AtlasReaderBridge.swift swiftui/AtlasReaderComparison.swift swiftui/AtlasReaderComparisonModel.swift swiftui/AtlasReaderComparisonView.swift swiftui/AtlasReaderSearch.swift swiftui/AtlasReaderSearchBridge.swift swiftui/AtlasReaderOutline.swift swiftui/AtlasReaderOutlineBridge.swift swiftui/AtlasOutlineBrowser.swift swiftui/AtlasReaderReferences.swift swiftui/AtlasReaderReferencesBridge.swift swiftui/AtlasReferenceBrowser.swift swiftui/AtlasDocumentPreviewModel.swift swiftui/AtlasDocumentPreviewView.swift swiftui/AtlasPagedReaderModel.swift swiftui/AtlasEditorHandoff.swift swiftui/AtlasEditorActionView.swift swiftui/AtlasReaderSelectionClipboard.swift swiftui/AtlasReaderExport.swift swiftui/AtlasReaderExportBridge.swift swiftui/AtlasReaderExportView.swift swiftui/AtlasPagedSourceView.swift swiftui/AtlasPinnedReaders.swift swiftui/AtlasPinnedReadersView.swift swiftui/AtlasPinnedObservedReadersView.swift swiftui/AtlasReadingDesk.swift swiftui/AtlasReadingDeskBridge.swift swiftui/AtlasDeskRecovery.swift swiftui/AtlasReadingDeskModel.swift swiftui/AtlasDeskCloseProtection.swift swiftui/AtlasDeskNoteDraft.swift swiftui/AtlasDeskNoteEditor.swift swiftui/AtlasDeskObservedReader.swift swiftui/AtlasDeskStreamExcerpt.swift swiftui/AtlasDeskObservedNoteDraft.swift swiftui/AtlasDeskObservedPassageView.swift swiftui/AtlasReadingDeskReader.swift swiftui/AtlasDeskReaderView.swift swiftui/AtlasReadingDeskView.swift swiftui/AtlasSavedRepository.swift swiftui/AtlasSavedRepositoryTrails.swift swiftui/AtlasSavedTrailAuthoring.swift swiftui/AtlasSavedTrailAuthoringView.swift swiftui/AtlasSavedRepositoryTrailBridge.swift swiftui/AtlasSavedRepositoryIndexBuild.swift swiftui/AtlasSavedRepositoryCatalog.swift swiftui/AtlasSavedRepositoryImports.swift swiftui/AtlasSavedRepositoryPaths.swift swiftui/AtlasSavedRepositorySearch.swift swiftui/AtlasSavedRepositoryBridge.swift swiftui/AtlasSavedRepositoryReader.swift swiftui/AtlasSavedRepositoryModel.swift swiftui/AtlasSavedRepositoryView.swift swiftui/AtlasSnapshotExport.swift swiftui/AtlasSnapshotExportBridge.swift swiftui/AtlasSnapshotExportModel.swift swiftui/AtlasSnapshotComparison.swift swiftui/AtlasSnapshotComparisonBridge.swift swiftui/AtlasSnapshotComparisonReader.swift swiftui/AtlasSnapshotComparisonModel.swift swiftui/AtlasSnapshotComparisonView.swift swiftui/AtlasProjectSearchInput.swift swiftui/AtlasProjectSearchField.swift swiftui/AtlasSearch.swift swiftui/AtlasSearchExpression.swift swiftui/AtlasVisibleSearchScope.swift swiftui/AtlasSearchCapture.swift swiftui/AtlasCapturedReader.swift swiftui/AtlasSuppliedReader.swift swiftui/AtlasSearchCoordinator.swift swiftui/AtlasSearchWorker.swift swiftui/AtlasIndexedSearchWire.swift swiftui/AtlasIndexedSource.swift swiftui/AtlasIndexedSearch.swift swiftui/AtlasIndexedSearchBridge.swift swiftui/AtlasProjectLinks.swift swiftui/AtlasProjectLinksGeometry.swift swiftui/AtlasProjectLinksBridge.swift swiftui/AtlasProjectLinksReader.swift swiftui/AtlasProjectLinksModel.swift swiftui/AtlasProjectLinksMapView.swift swiftui/AtlasProjectLinksView.swift swiftui/AtlasWorkspaceSearch.swift swiftui/AtlasWorkspaceStream.swift swiftui/AtlasWorkspaceStreamModel.swift swiftui/AtlasWorkspaceStreamBridge.swift swiftui/AtlasWorkspaceCatalogBridge.swift swiftui/AtlasWorkspaceStreamView.swift swiftui/AtlasWorkspaceStructure.swift swiftui/AtlasWorkspaceStructureBridge.swift swiftui/AtlasWorkspaceRegexBridge.swift swiftui/AtlasWorkspaceStructureModel.swift swiftui/AtlasWorkspaceStructureView.swift swiftui/AtlasProjectIO.swift swiftui/AtlasRootAccessLoader.swift swiftui/AtlasNativeOpen.swift swiftui/AtlasNativeOpenView.swift swiftui/AtlasProjectCatalog.swift swiftui/AtlasProjectBrowser.swift swiftui/AtlasProjectBrowserObservedSource.swift swiftui/AtlasProjectBrowserBridge.swift swiftui/AtlasProjectBrowserView.swift swiftui/AtlasProjectOpening.swift swiftui/AtlasProjectRefresh.swift swiftui/AtlasRefreshLayout.swift swiftui/AtlasRepositoryPolicy.swift swiftui/AtlasProjectChanges.swift swiftui/AtlasProjectChangesNative.swift swiftui/AtlasProjectCatalogView.swift swiftui/AtlasProjectWorker.swift swiftui/AtlasParcelMarkdownRetirement.swift swiftui/AtlasParcelMarkdownWorker.swift swiftui/AtlasParcelMarkdownBridge.swift swiftui/AtlasParcelDocumentDisplay.swift swiftui/AtlasViewportWorker.swift swiftui/AtlasViewportResidency.swift swiftui/AtlasMatch.swift swiftui/AtlasAppearance.swift swiftui/AtlasDocument.swift swiftui/AtlasPreparedText.swift swiftui/AtlasProjectCache.swift swiftui/AppStoreRootAccess.swift swiftui/AtlasMetalRasterRenderer.swift swiftui/AtlasMetalGlyphRenderer.swift swiftui/AtlasMetalPresentation.swift swiftui/AtlasRetainedView.swift swiftui/AtlasParcelLayout.swift swiftui/AtlasFileFinder.swift swiftui/AtlasFileFinderBridge.swift swiftui/AtlasQuickOpenModel.swift swiftui/AtlasQuickOpenView.swift swiftui/AtlasProgressiveFileFinder.swift swiftui/AtlasProgressiveFileFinderBridge.swift swiftui/AtlasProgressiveQuickOpenView.swift swiftui/App.swift "$BRIDGE" \
    -framework SwiftUI -framework AppKit -framework CoreServices \
    -o "$APP/Contents/MacOS/FrankenCodeBrowser"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>FrankenCodeBrowser</string>
    <key>CFBundleDisplayName</key><string>FrankenCodeBrowser</string>
    <key>CFBundleIdentifier</key><string>dev.frankencode.browser</string>
    <key>CFBundleExecutable</key><string>FrankenCodeBrowser</string>
    <key>CFBundleIconFile</key><string>AppIcon.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>CFBundleVersion</key><string>2</string>
    <key>NSHumanReadableCopyright</key><string>Copyright © 2026 Jeffrey Emanuel</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>ITSAppUsesNonExemptEncryption</key><false/>
    <key>NSHighResolutionCapable</key><true/>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>NSPrincipalClass</key><string>NSApplication</string>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Source and Text Files</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array><string>public.text</string><string>public.source-code</string></array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Project Folder</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array><string>public.folder</string></array>
        </dict>
    </array>
</dict>
</plist>
PLIST
# Copy and sign nested executable code before sealing the enclosing bundle.
# Never install a wrapper which depends on the checkout or an ambient PATH tool.
if [ -n "$CLI" ]; then
    cp "$CLI" "$APP/Contents/MacOS/fcb"
    chmod 755 "$APP/Contents/MacOS/fcb"
    codesign --force --sign - "$APP/Contents/MacOS/fcb"
fi
# Versioned launcher contract. A sandboxed app deliberately does not promise to
# turn a CLI path into a root grant. Markers are zero-byte regular files, included
# in the resource seal, and consumed by the binary-only native launcher.
if [ "${FCB_APP_STORE:-0}" = 1 ]; then
    : > "$APP/Contents/Resources/fcb-launch-picker-v1"
    : > "$APP/Contents/Resources/fcb-launch-document-v1"
else
    : > "$APP/Contents/Resources/fcb-launch-project-v1"
    : > "$APP/Contents/Resources/fcb-launch-file-v1"
    : > "$APP/Contents/Resources/fcb-launch-line-v1"
    : > "$APP/Contents/Resources/fcb-launch-relative-file-v1"
    : > "$APP/Contents/Resources/fcb-launch-column-v1"
    : > "$APP/Contents/Resources/fcb-launch-offset-v1"
fi
if [ "${FCB_APP_STORE:-0}" = 1 ]; then
    app_store_build_number=${FCB_APP_STORE_BUILD_NUMBER:-4}
    case "$app_store_build_number" in
        ''|*[!0-9]*|0) echo 'FCB_APP_STORE_BUILD_NUMBER must be a positive integer' >&2; exit 2 ;;
    esac
    /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $app_store_build_number" "$APP/Contents/Info.plist"
    codesign --force --sign - --entitlements swiftui/AppStore.entitlements "$APP"
else
    codesign --force --sign - "$APP"
fi
echo "bundle ready: $APP"
echo "launch with:  open $APP"

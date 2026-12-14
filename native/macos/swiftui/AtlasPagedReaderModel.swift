import Foundation
import Observation

enum AtlasReaderCurrentComparisonScope: Equatable, Sendable {
    case wholeFile, currentPage

    var title: String { self == .wholeFile ? "Compare with current file" : "Compare current page" }
    var captureLimit: UInt64 {
        self == .wholeFile ? AtlasReaderLimits.comparisonBytes : AtlasReaderLimits.captureBytes
    }
    var explanation: String {
        switch self {
        case .wholeFile:
            return "Before is the source you were reading. After is one explicit observation of its current file. Both sides keep their captured bytes; your original reader and history are unchanged."
        case .currentPage:
            return "Before is the page you were reading. After starts at the same original byte offset in one new capture, with text boundaries adjusted by the reader. If that offset is at or past the current file's end, its passage is empty. These are bounded passages, not a whole-file comparison or an inferred matching location. Your original reader and history are unchanged."
        }
    }
    var preparationExplanation: String {
        switch self {
        case .wholeFile:
            return "The current file is read only for this action. Both complete captures must fit within 4 MiB."
        case .currentPage:
            return "The current file is captured once, up to 32 MiB. Only the retained page and a bounded current passage at the same byte offset are compared, at most 1 MiB per side. If that offset is past the current file's end, its passage is empty."
        }
    }
    @MainActor func isAvailable(from source: AtlasPagedReaderModel) -> Bool {
        self == .wholeFile ? source.canCompareCurrentFile : source.canCompareCurrentPage
    }
}

/// Presentation state for one independently opened retained capture. It never
/// treats workspace coordinates as native positions or promotes a page into
/// atlas capture evidence. Only committed navigation changes the current page/history.
@Observable @MainActor final class AtlasPagedReaderModel {
    let documentPreview: AtlasDocumentPreviewModel
    private(set) var page: AtlasReaderPage?
    /// Presentation-only UTF-8 of this logical window, not original file bytes.
    /// Never inserted into the atlas/source capture tables or searched as a file.
    private(set) var source: AtlasSource?
    private(set) var navigation = UUID()
    /// Accepted continuous paging only; explicit targets retain their own reveal.
    private(set) var pageArrival: AtlasSourcePageTurn?
    private(set) var busy = false
    private(set) var isRefreshing = false
    private(set) var refreshedFromDisk = false
    private(set) var pinning = false
    private(set) var notice = ""
    var offsetInput = "0"
    var lineInput = "1" {
        didSet { if positionWork && !oldValue.utf8.elementsEqual(lineInput.utf8) { cancel() } }
    }
    var columnInput = "1" {
        didSet { if positionWork && !oldValue.utf8.elementsEqual(columnInput.utf8) { cancel() } }
    }
    var columnKind: AtlasReaderColumnKind = .unicodeScalar {
        didSet { if positionWork && oldValue != columnKind { cancel() } }
    }
    var fileQuery = "" {
        didSet {
            // Revoke synchronously with the edit, not in a later SwiftUI
            // onChange that could cancel a newly submitted Return/Find action.
            if !oldValue.utf8.elementsEqual(fileQuery.utf8) { clearFileSearch() }
        }
    }
    var findOptions = AtlasReaderFindOptions() {
        didSet { if oldValue != findOptions { clearFileSearch() } }
    }
    private(set) var findReport: AtlasReaderFindReport?
    private(set) var selectedHitIndex: Int?
    /// A complete count stays valid while paging this same immutable query.
    private var knownFindMatchCount: UInt64?
    private var selectedRange: NSRange?
    private(set) var comparisonSelection: AtlasReaderComparisonSelection?
    private var bracketSelection: AtlasReaderComparisonSelection?
    private(set) var textSelection: AtlasReaderTextSelection?
    private(set) var byteSelection: AtlasReaderByteSelection?
    private(set) var resolvingTextSelection = false
    private(set) var hasTextSelectionIntent = false
    private(set) var textSelectionNotice = ""
    private struct TextSelectionIntent {
        let id: UUID
        let source: AtlasSource
        let navigation: UUID
        let page: AtlasReaderPage
        let range: NSRange
    }
    @ObservationIgnored private var textSelectionIntent: TextSelectionIntent?
    @ObservationIgnored private var pendingTextSelection: TextSelectionIntent?
    @ObservationIgnored private var textSelectionTask: Task<Void, Never>?
    @ObservationIgnored private var textSelectionLoop: UUID?
    @ObservationIgnored private var queryWork = false
    @ObservationIgnored private var outlineWork = false
    @ObservationIgnored private var referenceWork = false
    @ObservationIgnored private var positionWork = false
    @ObservationIgnored private var delimiterWork = false
    @ObservationIgnored private var identifierWork = false
    private struct CaretIntent {
        let id = UUID()
        let source: AtlasSource
        let navigation: UUID
        let page: AtlasReaderPage
        let location: Int
    }
    private var caretIntent: CaretIntent?
    private(set) var outlinePage: AtlasOutlinePage?
    private(set) var hasOutline = false
    private(set) var outlineRowsAuthorized = false
    private var outlineHistory: [AtlasOutlinePageRequest] = []
    var outlineNeedle = "" {
        didSet { if !oldValue.utf8.elementsEqual(outlineNeedle.utf8) { clearOutlineFilter() } }
    }
    var outlineMode: AtlasOutlineNameMode = .contains {
        didSet { if oldValue != outlineMode { clearOutlineFilter() } }
    }
    var outlineLanguage: AtlasOutlineLanguage = .automatic {
        didSet { if oldValue != outlineLanguage { clearOutlineFilter(reset: true) } }
    }
    var referenceName = "" {
        didSet {
            if !oldValue.utf8.elementsEqual(referenceName.utf8) { clearReferenceSearch() }
        }
    }
    var referenceCaseSensitive = true {
        didSet { if oldValue != referenceCaseSensitive { clearReferenceSearch() } }
    }
    private(set) var referencePage: AtlasReferencePage?
    private(set) var referenceRowsAuthorized = false
    private var referenceHistory: [AtlasReferencePageRequest] = []
    private typealias SourceHistory = AtlasNavigationHistory<AtlasReaderRequest>
    private struct RestoredByteSelection {
        let identity: AtlasReaderIdentity
        let selection: AtlasReaderByteSelection?
    }
    private var history = SourceHistory()
    @ObservationIgnored private let capturedTarget: AtlasSearchCapturedHit?
    @ObservationIgnored private let suppliedSource: AtlasSuppliedReaderSource?
    @ObservationIgnored private let liveTransport: AtlasReaderTransport
    @ObservationIgnored private let searchTransport: AtlasReaderSearchTransport?
    @ObservationIgnored private let outlineTransport: AtlasReaderOutlineTransport?
    @ObservationIgnored private let documentTransport: AtlasReaderDocumentTransport?
    @ObservationIgnored private var refreshInput: AtlasReaderInput?
    @ObservationIgnored private var refreshImageSource: AtlasDocumentImageSource?
    @ObservationIgnored private var refreshAccessLease: AnyObject?
    @ObservationIgnored private let coordinator: AtlasReaderCoordinator
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var operation = UUID()
    @ObservationIgnored private var pinOperation: UUID?
    @ObservationIgnored private var pendingPin: AtlasPagedReaderModel?
    private var forkedCapture = false
    private var retainedOnly = false
    private var previewSourceFollowing = false

    init(transport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
         outline: AtlasReaderOutlineTransport? = nil,
         document: AtlasReaderDocumentTransport? = nil,
         captured: AtlasSearchCapturedHit? = nil,
         supplied: AtlasSuppliedReaderSource? = nil) {
        capturedTarget = captured
        suppliedSource = supplied
        liveTransport = transport
        searchTransport = search
        outlineTransport = outline
        documentTransport = document
        let initialTransport = captured.map { transport.importing($0) }
            ?? supplied.map { transport.importing($0) } ?? transport
        let coordinator = AtlasReaderCoordinator(transport: initialTransport, search: search,
            outline: outline, document: document)
        self.coordinator = coordinator
        documentPreview = AtlasDocumentPreviewModel(supported: document != nil,
            richSupported: document?.prepareDisplay != nil && document?.displayPage != nil
                && document?.displayFont != nil && document?.displayFromSource != nil,
            findSupported: document?.find != nil,
            execute: { try await coordinator.document($0) },
            cancel: { coordinator.cancel() }, revoke: { coordinator.revokeDocument() })
        documentPreview.didBecomeIdle = { [weak self] in self?.resumeDeferredReaderWork() }
    }
    deinit { task?.cancel(); textSelectionTask?.cancel() }

    var canGoBack: Bool { history.canBack && !busy }
    var canGoForward: Bool { history.canForward && !busy }
    var canGoPrevious: Bool { page?.previousWindow != nil && !busy }
    var canGoNext: Bool { page?.nextOffset != nil && !busy }
    private var canContinuePaging: Bool {
        !busy && !pinning && !documentPreview.busy && !resolvingTextSelection
            && textSelectionTask == nil && page != nil && source != nil
    }
    var canContinuePrevious: Bool { canContinuePaging && page?.previousWindow != nil }
    var canContinueNext: Bool { canContinuePaging && page?.nextOffset != nil }
    /// Raw paging uses the pre-decoder window, including BOMs and partial units.
    var canPreviousBytePage: Bool { !busy && (page?.byteWindow?.start ?? 0) > 0 }
    var canNextBytePage: Bool { !busy && page?.byteWindow?.nextOffset != nil }
    /// The visible split pane opts in. Binding an accepted source page only
    /// queues its latest anchor; automatic preview work never preempts a source
    /// navigation, pin, or a canceled selection call that is still draining.
    func setPreviewSourceFollowing(_ enabled: Bool) {
        previewSourceFollowing = enabled
        documentPreview.setSourceFollowing(enabled)
        resumeDeferredReaderWork()
    }
    private func resumeDeferredReaderWork() {
        startTextSelectionWork()
        guard !busy, !pinning, !resolvingTextSelection, textSelectionTask == nil,
              !documentPreview.busy else { return }
        documentPreview.followSourceIfNeeded()
    }
    var canRefresh: Bool { page != nil && refreshInput != nil && !busy && !documentPreview.busy }
    var canCompareCurrentFile: Bool {
        canPin && canCompare && refreshInput != nil
            && liveTransport.comparison?.domain == retainedRegistryDomain
    }
    var canCompareCurrentPage: Bool {
        canPin && canCompareRanges && refreshInput != nil
            && liveTransport.comparison?.domain == retainedRegistryDomain
            && liveTransport.comparison?.compareRanges != nil
    }
    /// An explicitly admitted current-file capability, never the page's label.
    /// Forks carry this lease independently; retained-only imports have none.
    func currentFileForExternalEditor() -> (input: AtlasReaderInput, lease: AnyObject?, identity: AtlasReaderIdentity)? {
        guard canRefresh, let refreshInput, let page else { return nil }
        return (refreshInput, refreshAccessLease, page.identity)
    }
    var canPin: Bool {
        guard let page, !busy, !pinning, !documentPreview.busy,
              !resolvingTextSelection, coordinator.canFork else { return false }
        if let selected = selectedOriginalRange,
           selected.start < page.start || selected.end > page.end {
            // A legacy fork receipt without a digest proves only the shown
            // page. Off-page selection transfer needs whole-capture evidence.
            return retainedCaptureSHA256 != nil
        }
        return true
    }
    var canKeep: Bool {
        guard canPin, let page, !hasTextSelectionIntent || textSelection != nil else { return false }
        // Explicit original-byte selections retain their byte interpretation at
        // every source size. Point and wider ranges can still update a saved
        // pane's location, but do not create bounded original-byte passages.
        if let selected = currentByteSelection {
            return selected.start < selected.end && selected.end <= page.identity.capturedBytes
                && selected.end - selected.start <= AtlasReaderLimits.maximumPageBytes
        }
        if page.identity.capturedBytes <= AtlasReaderLimits.transferBytes { return true }
        guard let selected = rangeForReadingDesk else { return false }
        return selected.start < selected.end && selected.end <= page.identity.capturedBytes
            && selected.end - selected.start <= AtlasReaderLimits.maximumPageBytes
    }
    /// First-time Keep and Desk location updates share one exact range. Pending
    /// native intent never falls back to a page or an older search highlight.
    var rangeForReadingDesk: (start: UInt64, end: UInt64)? {
        if let selected = selectedOriginalRange { return selected }
        guard !hasTextSelectionIntent, let page else { return nil }
        return (page.start, page.end)
    }

    /// Only an accepted selection names a passage. A visible page by itself
    /// cannot provide either input to a selection comparison.
    var selectedOriginalRange: (start: UInt64, end: UInt64)? {
        guard let page else { return nil }
        if let selected = currentByteSelection { return (selected.start, selected.end) }
        if hasTextSelectionIntent {
            guard !resolvingTextSelection, let selected = textSelection,
                  selected.identity.matches(page.identity),
                  selected.pageStart == page.start, selected.pageEnd == page.end else { return nil }
            return (selected.originalStart, selected.originalEnd)
        }
        if let selected = currentComparisonSelection {
            return (selected.range.start, selected.range.end)
        }
        if findIsCurrent, let hit = page.selection, matchHex != nil {
            return (hit.target.start, hit.target.end)
        }
        if outlineIsCurrent, let symbol = page.symbolSelection, symbolHex != nil {
            let selected = symbol.target.symbol.selectedRange
            return (selected.start, selected.end)
        }
        if referencesAreCurrent, let occurrence = page.referenceSelection, referenceHex != nil {
            let selected = occurrence.target.occurrence.range
            return (selected.start, selected.end)
        }
        return nil
    }
    var canSelectOriginalBytes: Bool {
        page != nil && !busy && !pinning && !documentPreview.busy
    }
    var currentByteSelection: AtlasReaderByteSelection? {
        guard let selected = byteSelection, page?.identity.matches(selected.identity) == true else { return nil }
        return selected
    }

    /// Admission is metadata-only, including Select All. Invalid input keeps
    /// the prior selection. A byte selection never fabricates native text
    /// coordinates or reads a live path to resolve an off-page endpoint.
    @discardableResult func selectOriginalBytes(start: UInt64, end: UInt64) -> Bool {
        guard canSelectOriginalBytes, let page,
              let selected = try? AtlasReaderByteSelection(identity: page.identity, start: start, end: end) else { return false }
        installByteSelection(selected)
        return true
    }

    private func installByteSelection(_ selected: AtlasReaderByteSelection) {
        clearTextSelection()
        caretIntent = nil
        comparisonSelection = nil
        bracketSelection = nil
        byteSelection = selected
    }

    /// A Hex-grid callback belongs to one accepted page presentation. It must
    /// not select an old address in a replacement capture or a newer page.
    @discardableResult func selectOriginalBytes(start: UInt64, end: UInt64,
        navigation: UUID, identity: AtlasReaderIdentity) -> Bool {
        guard self.navigation == navigation, let page, page.identity.matches(identity),
              let window = page.byteWindow, start < end,
              start >= window.start, end <= window.end else { return false }
        return selectOriginalBytes(start: start, end: end)
    }

    @discardableResult func selectAllOriginalBytes() -> Bool {
        guard let page else { return false }
        return selectOriginalBytes(start: 0, end: page.identity.capturedBytes)
    }

    func clearOriginalByteSelection() {
        guard !busy else { return }
        byteSelection = nil
    }

    /// Returning to a saved location is one transaction: no range changes
    /// until the requested page is accepted. Failed/canceled reads keep the
    /// current page, native selection intent and original-byte range.
    @discardableResult func restoreOriginalLocation(identity: AtlasReaderIdentity, offset: UInt64,
        selection: (start: UInt64, end: UInt64)?) -> Bool {
        guard canSelectOriginalBytes, page?.identity.matches(identity) == true else { return false }
        let request = AtlasReaderRequest.window(offset: offset, bytes: AtlasReaderLimits.pageBytes)
        do {
            try request.validate(capturedBytes: identity.capturedBytes)
            let selected: AtlasReaderByteSelection?
            if let selection {
                selected = try AtlasReaderByteSelection(identity: identity, start: selection.start, end: selection.end)
            } else { selected = nil }
            navigate(request, restoring: RestoredByteSelection(identity: identity, selection: selected))
            return true
        } catch { return false }
    }
    var canCompare: Bool { page != nil && !busy && !pinning && !documentPreview.busy && !resolvingTextSelection && coordinator.supportsComparison }
    var canCompareRanges: Bool { page != nil && !busy && !pinning && !documentPreview.busy && !resolvingTextSelection && coordinator.supportsRangeComparison }
    var comparisonPageRange: AtlasReaderComparisonReport.Range? {
        guard canCompareRanges, let page else { return nil }
        return .init(start: page.start, end: page.end)
    }
    var retainedRegistryDomain: UUID? { coordinator.retainedRegistryDomain }
    var retainedCaptureSHA256: String? { coordinator.retainedCaptureSHA256 }
    var openedSearchTargetID: UUID? { refreshedFromDisk ? nil : capturedTarget?.id }
    /// Only a ready, currently displayed capture can authorize an export.
    /// The returned lifetime keeps its immutable source alive off this view.
    func retainedExportSource(matching identity: AtlasReaderIdentity, registryDomain: UUID)
        -> AtlasReaderRetainedExportSource? {
        guard !busy, !pinning, !documentPreview.busy, !resolvingTextSelection,
              page?.identity.matches(identity) == true else { return nil }
        return coordinator.retainedExportSource(matching: identity, registryDomain: registryDomain)
    }
    var canFind: Bool {
        guard page != nil, coordinator.supportsFind else { return false }
        switch findOptions.mode {
        case .literal: return true
        case .expression: return coordinator.supportsFindExpression
        case .hexBytes: return coordinator.supportsFindBytes
        case .regex: return coordinator.supportsFindRegex
        }
    }
    var canFindExpression: Bool { coordinator.supportsFindExpression }
    var canFindBytes: Bool { coordinator.supportsFindBytes }
    var canFindRegex: Bool { coordinator.supportsFindRegex }
    var canConfigureFind: Bool {
        switch findOptions.mode {
        case .literal: coordinator.supportsFindOptions
        case .expression: coordinator.supportsFindExpression
        case .hexBytes: coordinator.supportsFindBytes
        case .regex: coordinator.supportsFindRegex
        }
    }
    var canGoToPosition: Bool { page != nil && coordinator.supportsPosition }
    var findIsCurrent: Bool {
        guard let report = findReport, report.options == findOptions.effective,
              let needle = try? AtlasReaderFindReport.canonicalNeedle(fileQuery, mode: findOptions.mode) else { return false }
        return report.needle.utf8.elementsEqual(needle.utf8)
    }
    var canMoveHit: Bool { findIsCurrent && findReport?.hits.isEmpty == false && !busy }
    var findPositionLabel: String? {
        guard findIsCurrent, let report = findReport, let index = selectedHitIndex,
              report.hits.indices.contains(index) else { return nil }
        let ordinal = report.hits[index].occurrence
        if let total = knownFindMatchCount { return "Match \(ordinal) of \(total)" }
        return "Match \(ordinal) of at least \(report.matchesSeen)"
    }
    var nativeSelectionRange: NSRange? {
        // Arbitrary original bytes have no implied UTF-16 selection. The view
        // clears a previous local text highlight without moving the viewport.
        if currentByteSelection != nil { return nil }
        if let bracketSelection, let page, bracketSelection.matches(page) { return bracketSelection.nativeRange }
        if let selection = currentComparisonSelection { return selection.nativeRange }
        if let position = page?.position { return position.nativeCaretRange }
        if findIsCurrent, page?.selection?.target.generation == findReport?.generation,
           page?.selection != nil { return selectedRange }
        if outlineIsCurrent, let selection = page?.symbolSelection,
           selection.target.pageID == outlinePage?.id { return selectedRange }
        if referencesAreCurrent, let selection = page?.referenceSelection,
           selection.target.pageID == referencePage?.id { return selectedRange }
        return nil
    }
    var currentComparisonSelection: AtlasReaderComparisonSelection? {
        guard let selection = comparisonSelection, let page, selection.matches(page) else { return nil }
        return selection
    }

    /// Recheck a retained menu action against the currently displayed range.
    /// Copying a clipped range is explicitly limited to its shown intersection.
    func comparisonCopy(_ format: AtlasReaderComparisonSelection.CopyFormat, selectionID: UUID) -> String? {
        guard !busy, let selection = currentComparisonSelection, selection.id == selectionID else { return nil }
        switch format {
        case .shownText: return selection.shownText
        case .shownHex: return selection.shownHex
        case .location:
            let witness = retainedCaptureSHA256.map { "\nCapture SHA-256: \($0)" } ?? ""
            return "\(selection.identity.displayPath)\nOriginal bytes \(selection.range.start)..<\(selection.range.end)"
                + witness
        }
    }
    var matchHex: String? {
        guard findIsCurrent, let target = page?.rawSelection ?? page?.selection?.target,
              target.generation == findReport?.generation,
              target.mode == findReport?.options.mode else { return nil }
        return target.originalHex
    }
    /// An accepted captured byte selection survives a later failed/canceled
    /// query. This witness labels those bytes, never the replacement query.
    var rawHitEvidence: AtlasReaderHitTarget? {
        guard let target = page?.rawSelection, let selected = currentByteSelection,
              selected.start == target.start, selected.end == target.end else { return nil }
        return target
    }

    var canBuildOutline: Bool { page != nil && coordinator.supportsOutline }
    var outlineIsCurrent: Bool {
        guard outlineRowsAuthorized, let outlinePage else { return false }
        return outlinePage.request.needle.utf8.elementsEqual(outlineNeedle.utf8)
            && (outlineNeedle.isEmpty || outlinePage.request.mode == outlineMode)
    }
    var canOutlineBack: Bool { !outlineHistory.isEmpty && !busy }
    var symbolHex: String? {
        guard outlineIsCurrent, let selection = page?.symbolSelection,
              selection.target.pageID == outlinePage?.id else { return nil }
        return selection.originalHex
    }
    var symbolSelectionLabel: String? {
        guard symbolHex != nil, let symbol = page?.symbolSelection?.target.symbol else { return nil }
        return symbol.nameRange == nil ? "Declaration evidence (no exact name span)" : "Exact identifier span"
    }
    var canFindReferences: Bool {
        guard let page else { return false }
        return coordinator.supportsReferences && page.identity.capturedBytes <= AtlasReferencePage.sourceLimit
            && (referenceCaseSensitive || coordinator.supportsReferenceMatching)
    }
    var supportsReferenceWindows: Bool { coordinator.supportsReferenceWindows }
    var supportsReferenceMatching: Bool { coordinator.supportsReferenceMatching }
    var referencesAreCurrent: Bool {
        guard referenceRowsAuthorized, let referencePage else { return false }
        return referencePage.inventory.name.utf8.elementsEqual(referenceName.utf8)
            && referencePage.inventory.caseSensitive == referenceCaseSensitive
            && page?.identity.matches(referencePage.inventory.identity) == true
    }
    var canReferenceBack: Bool { referencesAreCurrent && !referenceHistory.isEmpty && !busy }
    var canReferenceWindowBack: Bool {
        referencesAreCurrent && !busy && (referencePage?.inventory.window?.request.offset ?? 0) > 0
    }
    var canReferenceWindowNext: Bool {
        referencesAreCurrent && !busy && referencePage?.inventory.window?.nextOffset != nil
    }
    var referenceHex: String? {
        guard referencesAreCurrent, let selection = page?.referenceSelection,
              selection.target.pageID == referencePage?.id else { return nil }
        return selection.originalHex
    }
    var referenceSelectionLabel: String? {
        guard referenceHex != nil, let target = page?.referenceSelection?.target else { return nil }
        return "Identifier occurrence \(target.occurrence.ordinal) · LF line \(target.occurrence.line)"
    }

    /// A retained menu action must still name the displayed selection receipt.
    /// No selected string is reconstructed from native offsets or a live path.
    var searchableSelection: AtlasReaderTextSelection? {
        guard !busy, !pinning, !documentPreview.busy, !resolvingTextSelection,
              let selection = textSelection, let intent = textSelectionIntent, let page,
              source === intent.source, navigation == intent.navigation,
              page.identity.matches(selection.identity), page.identity.matches(intent.page.identity),
              page.start == selection.pageStart, page.end == selection.pageEnd,
              page.start == intent.page.start, page.end == intent.page.end,
              selection.nativeRange == intent.range else { return nil }
        return selection
    }
    var canFindSelectedText: Bool {
        page != nil && coordinator.supportsFind
            && searchableSelection?.searchText(maximumUTF8Bytes: AtlasReaderFindReport.maximumNeedleBytes) != nil
    }
    var canGoToMatchingBracket: Bool {
        coordinator.supportsMatchingDelimiter && textSelectionTask == nil
            && searchableSelection?.matchingBracket != nil
    }

    var enclosingSelectionID: UUID? {
        guard canSelectOriginalBytes, coordinator.supportsEnclosingBlock, textSelectionTask == nil else { return nil }
        if let selected = currentByteSelection { return selected.id }
        guard let selected = searchableSelection, !selected.containsReplacements else { return nil }
        return selected.id
    }

    var enclosingCaretID: UUID? {
        guard canSelectOriginalBytes, !hasTextSelectionIntent, textSelectionTask == nil,
              coordinator.supportsTextSelection, coordinator.supportsEnclosingBlock else { return nil }
        return caretIntent?.id
    }

    /// A point, text selection or cross-page range may seed the first expansion.
    /// Later actions use the actual installed range and climb one level at a time.
    @discardableResult func selectEnclosingBlock(id: UUID) -> Bool {
        guard let source, let page else { return false }
        let displayed = navigation
        let selected: AtlasReaderByteSelection?
        let caret: CaretIntent?
        if enclosingSelectionID == id {
            caret = nil
            if let bytes = currentByteSelection { selected = bytes }
            else if let text = searchableSelection {
                selected = try? AtlasReaderByteSelection(identity: text.identity,
                    start: text.originalStart, end: text.originalEnd)
            } else { return false }
            guard selected != nil else { return false }
        } else if enclosingCaretID == id {
            selected = nil
            caret = caretIntent
        } else { return false }
        let ticket = begin(delimiter: true)
        notice = "Finding the smallest enclosing bracketed block…"
        task = Task {
            do {
                let seed: AtlasReaderByteSelection
                if let selected { seed = selected }
                else if let caret {
                    seed = try await coordinator.originalBookmark(page: page, location: caret.location)
                    guard operation == ticket, !Task.isCancelled, caretIntent?.id == id else {
                        throw AtlasReaderError.canceled
                    }
                } else { throw AtlasReaderError.invalidInput }
                let result = try await coordinator.enclosingBlock(seed)
                guard operation == ticket, !Task.isCancelled, busy, delimiterWork,
                      self.source === source, navigation == displayed,
                      self.page?.identity.matches(seed.identity) == true,
                      textSelection?.id == id || currentByteSelection?.id == id || caretIntent?.id == id else {
                    throw AtlasReaderError.canceled
                }
                if let block = result.selection { installByteSelection(block) }
                notice = result.notice
                finish(ticket)
            } catch AtlasReaderError.engine("DELIMITER_INVALID_SELECTION") {
                guard operation == ticket, !Task.isCancelled else { return }
                notice = "Select complete characters or place a bookmark between characters to expand a block."
                finish(ticket)
            } catch { fail(error, ticket: ticket) }
        }
        return true
    }

    enum MatchingBracketAction { case jump, selectBlock }

    private enum BracketOrigin {
        case selected(AtlasReaderTextSelection, TextSelectionIntent)
        case caret(CaretIntent)
    }

    var bracketCaretID: UUID? {
        guard !busy, !pinning, !documentPreview.busy, !hasTextSelectionIntent,
              textSelectionTask == nil, coordinator.supportsTextSelection,
              coordinator.supportsMatchingDelimiter else { return nil }
        return caretIntent?.id
    }

    @discardableResult func useMatchingBracket(_ action: MatchingBracketAction, caretID: UUID) -> Bool {
        guard bracketCaretID == caretID, let caret = caretIntent else { return false }
        return useMatchingBracket(action, from: .caret(caret))
    }

    @discardableResult func goToMatchingBracket(selectionID: UUID) -> Bool {
        useMatchingBracket(.jump, selectionID: selectionID)
    }

    /// Both actions require the retained lexical receipt and an independent
    /// read that verifies the matching character in its original encoding.
    @discardableResult func useMatchingBracket(_ action: MatchingBracketAction, selectionID: UUID) -> Bool {
        guard canGoToMatchingBracket, let selection = searchableSelection,
              selection.id == selectionID, let intent = textSelectionIntent else { return false }
        return useMatchingBracket(action, from: .selected(selection, intent))
    }

    private func useMatchingBracket(_ action: MatchingBracketAction, from origin: BracketOrigin) -> Bool {
        let ticket = begin(delimiter: true)
        notice = "Finding the matching bracket in retained source…"
        task = Task {
            do {
                let selection: AtlasReaderTextSelection
                switch origin {
                case .selected(let selected, _): selection = selected
                case .caret(let caret):
                    let candidate = try await coordinator.bracketAtCaret(page: caret.page, location: caret.location)
                    guard acceptsDelimiter(ticket: ticket, origin: origin) else { throw AtlasReaderError.canceled }
                    guard let candidate, candidate.matchingBracket != nil else {
                        notice = "Place the cursor immediately before or after a bracket on this page."
                        finish(ticket)
                        return
                    }
                    selection = candidate
                }
                let result = try await coordinator.matchingDelimiter(selection: selection)
                guard acceptsDelimiter(ticket: ticket, origin: origin),
                      result.selectionID == selection.id else { throw AtlasReaderError.canceled }
                guard let range = result.matchingRange else {
                    notice = result.notice
                    finish(ticket)
                    return
                }
                let request = AtlasReaderRequest.window(offset: range.start - min(range.start, 256),
                    bytes: AtlasReaderLimits.pageBytes)
                let next = try await coordinator.read(request)
                guard acceptsDelimiter(ticket: ticket, origin: origin),
                      next.identity.matches(selection.identity) else { throw AtlasReaderError.canceled }
                let mapping = Task.detached(priority: .userInitiated) {
                    try Task.checkCancellation()
                    return try result.selection(in: next)
                }
                let destination = try await withTaskCancellationHandler(operation: { try await mapping.value },
                    onCancel: { mapping.cancel() })
                guard acceptsDelimiter(ticket: ticket, origin: origin),
                      let nativeRange = destination.nativeRange else { throw AtlasReaderError.canceled }

                switch action {
                case .jump:
                    guard install(next, request: request, moving: history.visit(request)) else {
                        throw AtlasReaderError.canceled
                    }
                    bracketSelection = destination
                    delimiterWork = false
                    notice = result.notice
                    // Programmatic navigation must resolve the mate's original
                    // bytes again before copying or starting another action.
                    if let source { updateTextSelection(source: source, navigation: navigation, range: nativeRange) }
                case .selectBlock:
                    let block = try AtlasReaderByteSelection(identity: selection.identity,
                        start: min(selection.originalStart, range.start), end: max(selection.originalEnd, range.end))
                    installByteSelection(block)
                    notice = "Selected matched block including both brackets. " + result.notice
                }
                finish(ticket)
            } catch { fail(error, ticket: ticket) }
        }
        return true
    }

    private func cancelDelimiterForSelectionChange() {
        guard delimiterWork else { return }
        operation = UUID()
        task?.cancel(); task = nil
        coordinator.cancel()
        busy = false; delimiterWork = false
        notice = "Bracket navigation canceled because the selection changed."
    }

    private func acceptsDelimiter(ticket: UUID, origin: BracketOrigin) -> Bool {
        guard !Task.isCancelled, busy, delimiterWork, operation == ticket, let page else { return false }
        switch origin {
        case .selected(let selection, let intent):
            return textSelection?.id == selection.id && textSelectionIntent?.id == intent.id
                && source === intent.source && navigation == intent.navigation
                && page.identity.matches(selection.identity)
                && page.start == selection.pageStart && page.end == selection.pageEnd
        case .caret(let caret):
            return caretIntent?.id == caret.id && !hasTextSelectionIntent
                && source === caret.source && navigation == caret.navigation
                && page.identity.matches(caret.page.identity)
                && page.start == caret.page.start && page.end == caret.page.end
        }
    }
    var canFindSelectedDeclarations: Bool {
        canBuildOutline && searchableSelection?.searchText(maximumUTF8Bytes: 256) != nil
    }
    var canFindSelectedOccurrences: Bool {
        canFindReferences && searchableSelection?.searchText(maximumUTF8Bytes: AtlasReferencePage.nameBytes) != nil
    }
    var canQueryIdentifierAtCaret: Bool {
        caretIntent != nil && page != nil && !busy && !pinning && !documentPreview.busy
            && !hasTextSelectionIntent && coordinator.supportsIdentifierAtCaret
    }

    /// Store display coordinates only. Tokenization and source mapping begin
    /// with an explicit action on the reader's existing bounded worker lane.
    func updateCaret(source: AtlasSource, navigation: UUID, location: Int?) {
        guard self.source === source, self.navigation == navigation, let page else { return }
        if let old = caretIntent, old.source === source, old.navigation == navigation,
           old.location == location { return }
        if identifierWork { cancel() }
        if caretIntent != nil { cancelDelimiterForSelectionChange() }
        caretIntent = location.flatMap { at in
            guard at >= 0, at != NSNotFound else { return nil }
            return CaretIntent(source: source, navigation: navigation, page: page, location: at)
        }
    }

    func queryIdentifierAtCaret(_ mode: AtlasSearchMode,
        deliver: @escaping @MainActor (AtlasReaderSelectionQuery) -> Void) {
        guard canQueryIdentifierAtCaret, let intent = caretIntent,
              mode == .symbols || mode == .occurrences else { return }
        let ticket = begin()
        identifierWork = true
        notice = "Resolving the identifier at the cursor…"
        task = Task {
            do {
                let identifier = try await coordinator.identifierAtCaret(page: intent.page, location: intent.location)
                guard operation == ticket, !Task.isCancelled, caretIntent?.id == intent.id,
                      source === intent.source, navigation == intent.navigation,
                      page?.identity.matches(intent.page.identity) == true else { return }
                let query = try AtlasReaderSelectionQuery(identifier: identifier, mode: mode)
                finish(ticket)
                notice = "Searching for \(String(reflecting: identifier.text))."
                deliver(query)
            } catch {
                fail(error, ticket: ticket)
            }
        }
    }

    func selectionQuery(_ mode: AtlasSearchMode, selectionID: UUID) -> AtlasReaderSelectionQuery? {
        guard let selection = searchableSelection, selection.id == selectionID else { return nil }
        return try? AtlasReaderSelectionQuery(selection: selection, mode: mode)
    }
    @discardableResult func findSelectedText(selectionID: UUID) -> Bool {
        guard canFindSelectedText, let selection = searchableSelection, selection.id == selectionID,
              let text = selection.searchText(maximumUTF8Bytes: AtlasReaderFindReport.maximumNeedleBytes) else { return false }
        fileQuery = text
        findOptions.mode = .literal
        findOptions.caseSensitive = true
        find()
        return true
    }
    @discardableResult func findSelectedDeclarations(selectionID: UUID) -> Bool {
        guard canBuildOutline, let selection = searchableSelection, selection.id == selectionID,
              let text = selection.searchText(maximumUTF8Bytes: 256) else { return false }
        outlineNeedle = text
        outlineMode = .exact
        if hasOutline { filterOutline() } else { buildOutline() }
        return true
    }
    @discardableResult func findSelectedOccurrences(selectionID: UUID) -> Bool {
        guard canFindReferences, let selection = searchableSelection, selection.id == selectionID,
              let text = selection.searchText(maximumUTF8Bytes: AtlasReferencePage.nameBytes) else { return false }
        // The shared engine validates the identifier grammar. Native code only
        // enforces transport bounds and never substitutes its own token rules.
        referenceName = text
        findReferences()
        return true
    }

    /// Only the displayed immutable source and navigation may report native
    /// coordinates. Selection notifications retain a small descriptor; one
    /// draining task and one newest descriptor bound work during a drag.
    func updateTextSelection(source: AtlasSource, navigation: UUID, range: NSRange?) {
        guard self.source === source, self.navigation == navigation, let page else { return }
        if range != nil { updateCaret(source: source, navigation: navigation, location: nil) }
        comparisonSelection = nil
        if range != bracketSelection?.nativeRange { bracketSelection = nil }
        guard let range, range.length != 0 else {
            cancelDelimiterForSelectionChange()
            clearTextSelection()
            resumeDeferredReaderWork()
            return
        }
        // Mounting or resetting native text selection does not revoke a raw
        // selection. Only a new nonempty text intent replaces it.
        byteSelection = nil
        if let intent = textSelectionIntent, intent.source === source,
           intent.navigation == navigation, intent.range == range,
           textSelection != nil || resolvingTextSelection { return }
        cancelDelimiterForSelectionChange()
        let intent = TextSelectionIntent(id: UUID(), source: source, navigation: navigation,
            page: page, range: range)
        textSelectionIntent = intent
        hasTextSelectionIntent = true
        textSelection = nil
        coordinator.cancelTextSelection()
        guard coordinator.supportsTextSelection, !pinning, !documentPreview.busy else {
            pendingTextSelection = nil
            resolvingTextSelection = false
            textSelectionNotice = coordinator.supportsTextSelection
                ? "Select again after the reader finishes its current operation."
                : "Exact selected-source actions are unavailable for this reader."
            return
        }
        pendingTextSelection = intent
        resolvingTextSelection = true
        textSelectionNotice = "Resolving the selection against retained source bytes…"
        startTextSelectionWork()
    }

    /// Retry the still-displayed descriptor without depending on another
    /// AppKit notification or reopening a live path.
    func retryTextSelection() {
        guard let intent = textSelectionIntent, self.source === intent.source,
              navigation == intent.navigation, !busy, !pinning, !documentPreview.busy else { return }
        textSelectionIntent = nil
        updateTextSelection(source: intent.source, navigation: intent.navigation, range: intent.range)
    }

    /// A failed navigation or canceled query can leave the same native text
    /// selected. Preserve that intent while revoking its receipt, then resolve
    /// it again when the reader lane becomes available. Never turn it into an
    /// implicit page-wide Keep.
    private func suspendTextSelection() {
        guard let intent = textSelectionIntent else { return }
        textSelection = nil
        pendingTextSelection = intent
        resolvingTextSelection = true
        textSelectionNotice = "Resolving the displayed selection after the reader operation…"
        coordinator.cancelTextSelection()
        textSelectionTask?.cancel()
    }

    /// Revocation is synchronous even while the prior foreign call drains.
    /// Refused or pending text never becomes a page-wide Keep by implication.
    private func clearTextSelection() {
        textSelectionIntent = nil
        pendingTextSelection = nil
        textSelection = nil
        hasTextSelectionIntent = false
        resolvingTextSelection = false
        textSelectionNotice = ""
        coordinator.cancelTextSelection()
        textSelectionTask?.cancel()
    }

    private func startTextSelectionWork() {
        guard textSelectionTask == nil, pendingTextSelection != nil,
              !busy, !pinning, !documentPreview.busy else { return }
        let loop = UUID()
        textSelectionLoop = loop
        textSelectionTask = Task {
            defer {
                if textSelectionLoop == loop {
                    textSelectionLoop = nil
                    textSelectionTask = nil
                    resumeDeferredReaderWork()
                }
            }
            while !Task.isCancelled, let intent = pendingTextSelection {
                pendingTextSelection = nil
                guard self.source === intent.source, navigation == intent.navigation else { continue }
                guard !busy, !pinning, !documentPreview.busy else {
                    if textSelectionIntent?.id == intent.id {
                        resolvingTextSelection = false
                        textSelectionNotice = "Select again after the reader finishes its current operation."
                    }
                    continue
                }
                do {
                    let resolved = try await coordinator.resolveTextSelection(page: intent.page, range: intent.range)
                    guard !Task.isCancelled, textSelectionIntent?.id == intent.id,
                          self.source === intent.source, navigation == intent.navigation,
                          page?.identity.matches(intent.page.identity) == true,
                          page?.start == intent.page.start, page?.end == intent.page.end else { continue }
                    guard !busy, !pinning, !documentPreview.busy else {
                        resolvingTextSelection = false
                        textSelectionNotice = "The reader changed operations before selection delivery. Retry the displayed selection."
                        continue
                    }
                    textSelection = resolved
                    resolvingTextSelection = false
                    textSelectionNotice = resolved.summary
                } catch {
                    guard !Task.isCancelled, textSelectionIntent?.id == intent.id,
                          self.source === intent.source, navigation == intent.navigation else { continue }
                    textSelection = nil
                    resolvingTextSelection = false
                    textSelectionNotice = "The selected range could not be resolved exactly. Select a complete character range again. "
                        + ((error as? AtlasReaderError)?.message ?? AtlasReaderError.unavailable.message)
                }
            }
        }
    }

    var coverage: String {
        guard let page else { return "Retained capture limit: \(AtlasReaderLimits.captureBytes / 1024 / 1024) MiB. Oversized sources are refused, not truncated." }
        var messages = ["Logical page; layout is local to this window."]
        if page.identity.capturedBytes > AtlasReaderLimits.transferBytes {
            messages.append("Keep saves a selected passage or page up to 256 KiB with its original offsets. Comparison and complete-source desk transfer are limited to 4 MiB per source. Paging, Find and pinning use this retained capture.")
        }
        if let highlight = page.highlight { messages.append(highlight.summary) }
        if refreshedFromDisk {
            messages.append("Explicitly refreshed disk capture; older search, outline and preview targets were retired. File observation is not an atomic filesystem snapshot.")
        } else if forkedCapture {
            messages.append("Pinned exact retained bytes; no live-file reread. Search, outline, preview and navigation belong to this reader independently.")
        } else if capturedTarget != nil {
            messages.append("Source imported from the retained workspace search; no live-file reread.")
        } else if suppliedSource != nil {
            messages.append("Source imported from the complete text already displayed; no live-file reread. Refresh from disk explicitly opens current bytes.")
        } else if retainedOnly {
            messages.append("Exact retained source from the reading desk. Its saved label grants no disk access; navigation, Find, Outline and Markdown use this independent capture.")
        }
        if let label = symbolSelectionLabel { messages.append("\(label); heuristic candidate, not semantic resolution.") }
        if referenceHex != nil { messages.append("Whole-token text occurrence; comments and literals are included. No compiler reference resolution is claimed.") }
        if matchHex != nil { messages.append("Selection belongs to this retained file query, not a workspace search capture.") }
        if !page.requestedRangeComplete {
            messages.append("Requested lines exceed this page. Their remaining extent has not been scanned; Next continues through the retained bytes.")
        } else if page.rangeLimited {
            messages.append("Requested lines exceed the page byte limit. Next continues through the retained bytes.")
        }
        if page.boundariesAdjusted { messages.append("Page boundaries adjusted to complete source scalars or CRLF.") }
        if page.hasReplacements { messages.append("Display contains replacement characters. Original hex preserves the captured bytes.") }
        if let limitation = page.position?.caretLimitation { messages.append(limitation.message) }
        return messages.joined(separator: " ")
    }

    /// Pin the accepted source window into an independently owned reader. This
    /// does not navigate, cancel a query, or replace any state in the parent.
    /// The returned model is ready to display: its host must not call open()
    /// again. No parent hit/outline/document IDs cross to the fresh reader.
    func fork() async throws -> AtlasPagedReaderModel {
        try Task.checkCancellation()
        guard canPin, let original = page else { throw AtlasReaderError.unavailable }
        let ticket = UUID()
        let sourceNavigation = navigation
        let selected = selectedOriginalRange
        let byteSelectionID = currentByteSelection?.id
        let textIntentID = textSelectionIntent?.id
        let allowedRefresh = refreshInput
        let allowedImages = refreshImageSource
        let accessLease = refreshAccessLease
        let child = AtlasPagedReaderModel(transport: liveTransport, search: searchTransport,
            outline: outlineTransport, document: documentTransport)
        pinOperation = ticket
        pendingPin = child
        pinning = true
        defer {
            if pinOperation == ticket {
                pendingPin = nil
                pinOperation = nil
                pinning = false
                resumeDeferredReaderWork()
            }
        }
        do {
            let copied = try await child.coordinator.fork(from: coordinator, page: original)
            try Task.checkCancellation()
            let currentSelection = selectedOriginalRange
            guard pinOperation == ticket, navigation == sourceNavigation,
                  page?.identity.matches(original.identity) == true,
                  currentByteSelection?.id == byteSelectionID, textSelectionIntent?.id == textIntentID,
                  currentSelection?.start == selected?.start, currentSelection?.end == selected?.end else {
                throw AtlasReaderError.canceled
            }
            child.refreshInput = allowedRefresh
            child.refreshImageSource = allowedImages
            child.refreshAccessLease = accessLease
            child.forkedCapture = true
            child.retainedOnly = retainedOnly
            child.install(copied, request: copied.position?.request ?? .window(offset: copied.start,
                bytes: max(4, min(AtlasReaderLimits.maximumPageBytes, copied.end - copied.start))))
            if let selected {
                // The fork attests the whole digest when supplied, otherwise
                // only the common original-byte extent of these two pages.
                guard retainedCaptureSHA256 != nil || (selected.start >= copied.start && selected.end <= copied.end),
                      child.selectOriginalBytes(start: selected.start, end: selected.end) else {
                    throw AtlasReaderError.invalidResponse
                }
            }
            child.notice = copied.position == nil
                ? "Pinned the exact captured source at this byte window. Find, Outline and Markdown use independent selections."
                : "Pinned the exact captured source at this logical position. Find, Outline and Markdown use independent selections."
            if let selected { child.notice += " Selected original bytes \(selected.start)..<\(selected.end)." }
            return child
        } catch {
            child.close()
            if error is CancellationError { throw AtlasReaderError.canceled }
            throw error
        }
    }

    /// Preserve the original reader while explicitly observing its authorized
    /// current file. Both returned readers own immutable captures and have no
    /// refresh capability. Paths displayed by saved or supplied-only sources
    /// cannot grant this operation; only the existing refresh input and lease do.
    func captureCurrentComparison(scope: AtlasReaderCurrentComparisonScope = .wholeFile) async throws
        -> (before: AtlasPagedReaderModel, after: AtlasPagedReaderModel, input: AtlasReaderComparisonInput?) {
        try Task.checkCancellation()
        guard scope.isAvailable(from: self), let input = refreshInput, let original = page else {
            throw AtlasReaderError.unavailable
        }
        let sourceOperation = operation, sourceNavigation = navigation
        let accessLease = refreshAccessLease
        let before = try await fork()
        let after = AtlasPagedReaderModel(transport: liveTransport, search: searchTransport,
            outline: outlineTransport, document: documentTransport)
        do {
            try Task.checkCancellation()
            guard operation == sourceOperation, navigation == sourceNavigation,
                  page?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            let replacement = try await after.coordinator.stageOpen(input: input,
                accessLease: accessLease, maximumCaptureBytes: scope.captureLimit)
            try Task.checkCancellation()
            guard operation == sourceOperation, navigation == sourceNavigation,
                  page?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            let current = try after.coordinator.commitOpen(replacement)
            after.retainedOnly = true
            let comparisonInput: AtlasReaderComparisonInput?
            if scope == .currentPage {
                // The original page was frozen before any suspension. A fork
                // may add decoding context, which must not enlarge its range.
                // New bytes come from this one complete current capture, never
                // from a second path observation or a guessed semantic match.
                let offset = min(original.start, current.identity.capturedBytes)
                let length = original.end - original.start
                let bytes = length == 0 ? AtlasReaderLimits.pageBytes
                    : max(4, min(AtlasReaderLimits.maximumPageBytes, length))
                let request = AtlasReaderRequest.window(offset: offset, bytes: bytes)
                let currentPage: AtlasReaderPage
                if request == .firstPage { currentPage = current }
                else { currentPage = try await after.coordinator.read(request) }
                try Task.checkCancellation()
                guard operation == sourceOperation, navigation == sourceNavigation,
                      page?.identity.matches(original.identity) == true,
                      let beforeIdentity = before.page?.identity else { throw AtlasReaderError.canceled }
                after.install(currentPage, request: request)
                let currentRange = offset == current.identity.capturedBytes
                    ? AtlasReaderComparisonReport.Range(start: offset, end: offset)
                    : .init(start: currentPage.start, end: currentPage.end)
                let ranges = AtlasReaderComparisonRanges(
                    before: .init(start: original.start, end: original.end), after: currentRange)
                guard ranges.isValid(before: beforeIdentity, after: currentPage.identity),
                      before.canCompareRanges, after.canCompareRanges else { throw AtlasReaderError.unavailable }
                comparisonInput = .init(before: beforeIdentity, after: currentPage.identity, ranges: ranges)
            } else {
                after.install(current, request: .firstPage)
                guard before.canCompare, after.canCompare else { throw AtlasReaderError.unavailable }
                comparisonInput = nil
            }
            guard before.retainedRegistryDomain == after.retainedRegistryDomain else {
                throw AtlasReaderError.unavailable
            }
            // The comparison owns two observations, not permission to reopen
            // either side or silently turn their labels into current paths.
            before.refreshInput = nil
            before.refreshImageSource = nil
            before.refreshAccessLease = nil
            before.retainedOnly = true
            before.notice = "Retained source before the explicit current-file capture."
            after.notice = comparisonInput?.ranges.after.length == 0
                ? "The current file ends at or before the retained page's starting byte. Its compared passage is empty. The complete current capture remains available."
                : "Current file captured for this comparison. Later edits do not change these bytes."
            return (before, after, comparisonInput)
        } catch {
            before.close(); after.close()
            if error is CancellationError { throw AtlasReaderError.canceled }
            throw error
        }
    }

    func open(root: String, path: String, accessLease: AnyObject?, initialLine: UInt64? = nil, initialColumn: UInt64 = 1) {
        do {
            let request = try beginOpen(root: root, path: path, accessLease: accessLease, initialLine: initialLine, initialColumn: initialColumn)
            task = Task {
                do { try await completeOpen(request) }
                catch { /* completeOpen reports failure and retires an unpublished capture. */ }
            }
        } catch {
            notice = (error as? AtlasReaderError)?.message ?? AtlasReaderError.invalidInput.message
        }
    }

    /// Prepare a new, independent reader before a workspace history accepts it.
    /// The caller owns publication and closes this model if it is superseded.
    /// Cancellation waits for entered native work to drain before returning.
    func prepareOpen(root: String, path: String, accessLease: AnyObject?, initialLine: UInt64? = nil, initialColumn: UInt64 = 1) async throws {
        try Task.checkCancellation()
        guard page == nil, !busy else { throw AtlasReaderError.unavailable }
        let request = try beginOpen(root: root, path: path, accessLease: accessLease, initialLine: initialLine, initialColumn: initialColumn)
        try await completeOpen(request)
    }

    private struct PreparedOpen {
        let input: AtlasReaderInput
        let accessLease: AnyObject?
        let imageSource: AtlasDocumentImageSource?
        let initialLine: UInt64?
        let initialColumn: UInt64
        let ticket: UUID
    }

    /// Set up the operation before assigning the view-owned Task: begin()
    /// cancels earlier work and must never cancel the task being initialized.
    private func beginOpen(root: String, path: String, accessLease: AnyObject?,
                           initialLine: UInt64?, initialColumn: UInt64) throws -> PreparedOpen {
        close()
        let input: AtlasReaderInput
        guard capturedTarget == nil || suppliedSource == nil else { throw AtlasReaderError.invalidInput }
        guard initialColumn > 0, initialLine != nil || initialColumn == 1 else { throw AtlasReaderError.invalidInput }
        if let initialLine {
            guard initialLine > 0, capturedTarget == nil else { throw AtlasReaderError.invalidInput }
        }
        let livePath: String?
        if let capturedTarget { livePath = capturedTarget.livePath }
        else { livePath = path }
        let liveInput = try livePath.map { try AtlasReaderInput(root: root, path: $0) }
        if let target = capturedTarget {
            guard target.root.utf8.elementsEqual(root.utf8), target.path.utf8.elementsEqual(path.utf8),
                  !target.mode.isTextual || coordinator.supportsFind,
                  target.mode != .regex || coordinator.supportsFindRegex,
                  target.mode != .occurrences || (coordinator.supportsReferences
                      && (target.caseSensitive || coordinator.supportsReferenceMatching)) else {
                throw AtlasReaderError.invalidInput
            }
            input = try AtlasReaderInput(captured: target)
            findOptions = .init(mode: target.mode == .regex ? .regex : .literal)
            if target.mode == .regex {
                guard let pattern = target.regexQuery, AtlasSearchRegex.validPattern(pattern), target.regex != nil else {
                    throw AtlasReaderError.invalidInput
                }
                fileQuery = pattern
            } else { fileQuery = target.mode.isTextual ? target.needle : "" }
            referenceName = target.mode == .occurrences ? (target.occurrenceQuery ?? target.needle) : ""
            referenceCaseSensitive = target.mode != .occurrences || target.caseSensitive
        } else if let supplied = suppliedSource {
            guard supplied.matches(root: root, path: path) else { throw AtlasReaderError.invalidInput }
            guard liveTransport.openBytes != nil else { throw AtlasReaderError.unavailable }
            input = supplied.input
        } else {
            guard let liveInput else { throw AtlasReaderError.invalidInput }
            input = liveInput
        }
        // Remember only the explicitly opened project/path and its current
        // lease. Captured metadata alone never grants a refresh destination.
        refreshInput = liveInput
        refreshImageSource = livePath.flatMap { try? AtlasDocumentImageSource(root: root, relativePath: $0) }
        refreshAccessLease = accessLease
        let imageSource = refreshImageSource
        if let initialLine {
            lineInput = String(initialLine)
            columnInput = String(initialColumn)
        }
        let ticket = begin(query: capturedTarget?.mode.isTextual == true,
            references: capturedTarget?.mode == .occurrences, position: initialLine != nil)
        notice = capturedTarget != nil ? "Opening the exact retained search capture…"
            : suppliedSource != nil ? "Opening the complete source already displayed…"
            : "Capturing source for bounded page navigation…"
        return PreparedOpen(input: input, accessLease: accessLease, imageSource: imageSource,
            initialLine: initialLine, initialColumn: initialColumn, ticket: ticket)
    }

    private func completeOpen(_ request: PreparedOpen) async throws {
        let input = request.input, accessLease = request.accessLease, imageSource = request.imageSource
        let initialLine = request.initialLine, ticket = request.ticket
        do {
            let opened = try await coordinator.open(input: input, accessLease: accessLease, imageSource: imageSource)
            guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
            if let target = capturedTarget {
                if target.mode == .regex {
                    let selected = try await AtlasCapturedReader.activateRegex(target, identity: opened.identity,
                        findPage: { pattern, cursor in
                            // Only this selected witness is required. Asking
                            // for unrelated later hits could encounter a large
                            // match outside the project window's admission.
                            try await self.coordinator.find(pattern, options: .init(mode: .regex),
                                startAfter: cursor, maxMatches: 1)
                        }, read: { try await coordinator.read(.hit($0)) },
                        isCurrent: {
                            operation == ticket && target.regexQuery?.utf8.elementsEqual(fileQuery.utf8) == true
                                && findOptions.effective == AtlasReaderFindOptions(mode: .regex).effective
                        })
                    guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
                    findReport = selected.report
                    knownFindMatchCount = selected.report.matchesSeen
                    selectedHitIndex = selected.index
                    install(selected.page, request: .hit(selected.target))
                } else if target.mode.isTextual {
                    // Literal hits and expression anchor terms receive
                    // this reader's own exact-spelling query IDs.
                    let selected = try await AtlasCapturedReader.activate(target, identity: opened.identity,
                        find: { try await coordinator.find($0) },
                        nextPage: { needle, cursor in
                            try await self.coordinator.find(needle, startAfter: cursor)
                        }, read: { try await coordinator.read(.hit($0)) },
                        isCurrent: {
                            operation == ticket && fileQuery.utf8.elementsEqual(target.needle.utf8)
                                && findOptions == .init()
                        })
                    guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
                    findReport = selected.report
                    knownFindMatchCount = selected.report.complete ? selected.report.matchesSeen : nil
                    selectedHitIndex = selected.index
                    install(selected.page, request: .hit(selected.target))
                } else if target.mode == .occurrences {
                    let prepareWindow: (@MainActor (String, UInt64) async throws -> AtlasReferencePage)?
                    if coordinator.supportsReferenceWindows {
                        prepareWindow = { name, offset in
                            try await self.coordinator.prepareReferences(name, caseSensitive: target.caseSensitive,
                                window: AtlasReferenceWindowRequest(offset: offset, countAllMatches: true))
                        }
                    } else {
                        prepareWindow = nil
                    }
                    let selected = try await AtlasCapturedReader.activateOccurrence(target,
                        identity: opened.identity,
                        prepare: { try await coordinator.prepareReferences($0, caseSensitive: target.caseSensitive) },
                        nextPage: { try await coordinator.referencePage($0) },
                        prepareWindow: prepareWindow,
                        read: { try await coordinator.read(.reference($0)) },
                        isCurrent: {
                            operation == ticket && referenceName.utf8.elementsEqual((target.occurrenceQuery ?? target.needle).utf8)
                                && referenceCaseSensitive == target.caseSensitive
                        })
                    guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
                    guard let witness = selected.page.referenceSelection,
                          selected.page.text.utf8.dropFirst(Int(witness.utf8Start))
                            .prefix(Int(witness.utf8End - witness.utf8Start)).elementsEqual(target.needle.utf8) else {
                        throw AtlasReaderError.invalidResponse
                    }
                    referencePage = selected.referencePage
                    referenceRowsAuthorized = true
                    referenceHistory = selected.history
                    install(selected.page, request: .reference(selected.target))
                } else {
                    let request = try AtlasCapturedReader.structuralRequest(target, identity: opened.identity)
                    let selected = try await coordinator.read(request)
                    guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
                    install(selected, request: request)
                }
                finish(ticket)
                if target.mode == .occurrences {
                    notice = "Opened the exact whole-token occurrence in the retained search capture. Comments and literals are included; compiler resolution is not claimed. No live-file reread."
                } else {
                    notice = target.mode.isTextual ? "Opened the exact search capture without rereading the live file."
                        : "Opened retained \(target.mode == .headings ? "heading" : "declaration") evidence at original bytes \(target.start)–\(target.end). No live-file reread."
                }
            } else if let initialLine {
                let location = "line \(initialLine), column \(request.initialColumn)"
                let position = AtlasReaderRequest.position(line: initialLine, column: request.initialColumn,
                    kind: .unicodeScalar, bytes: AtlasReaderLimits.pageBytes)
                do {
                    // Resolve against the just-opened immutable capture.
                    // No native offset guess, second open or live reread.
                    let located = try await coordinator.read(position)
                    guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
                    install(located, request: position)
                    finish(ticket)
                    notice = "Opened requested \(location) in the retained source."
                } catch {
                    guard operation == ticket, !Task.isCancelled else { throw AtlasReaderError.canceled }
                    // Keep a useful readable capture when the requested
                    // line is absent or cannot be mapped, and report it.
                    install(opened, request: .firstPage)
                    finish(ticket)
                    notice = "Could not open requested \(location). Showing the first page. "
                        + ((error as? AtlasReaderError)?.message ?? AtlasReaderError.unavailable.message)
                }
            } else {
                install(opened, request: .firstPage)
                finish(ticket)
                if suppliedSource != nil {
                    notice = "Opened the exact displayed source without rereading the live file."
                }
            }
        } catch {
            // Failed initial activation has no publishable page. Retire
            // its independently imported reader rather than retaining a
            // hidden capture or falling back to current disk contents.
            if operation == ticket, page == nil {
                coordinator.close()
                refreshInput = nil; refreshImageSource = nil; refreshAccessLease = nil
            }
            fail(error, ticket: ticket)
            if operation == ticket, Task.isCancelled { finish(ticket) }
            throw error
        }
    }

    /// Open one explicitly authorized file without creating parent-directory
    /// authority. This initializer is transactional for its host: only a new,
    /// empty model may use it and the host publishes it after successful return.
    /// Refresh and forks retain this exact path/lease, with no local image root.
    func openSelectedFile(input: AtlasReaderInput, accessLease: AnyObject?) async throws {
        try Task.checkCancellation()
        guard page == nil, !busy, capturedTarget == nil, suppliedSource == nil else {
            throw AtlasReaderError.unavailable
        }
        let ticket = begin()
        notice = "Capturing the selected file for bounded page navigation…"
        do {
            let replacement = try await coordinator.stageOpen(input: input, accessLease: accessLease)
            try Task.checkCancellation()
            guard operation == ticket else { throw AtlasReaderError.canceled }
            let opened = try coordinator.commitOpen(replacement)
            refreshInput = input
            refreshImageSource = nil
            refreshAccessLease = accessLease
            install(opened, request: .firstPage)
            finish(ticket)
            notice = "Opened the selected file. Reading nearby files requires a separate project-folder choice."
        } catch {
            if operation == ticket {
                coordinator.close()
                refreshInput = nil; refreshImageSource = nil; refreshAccessLease = nil
                fail(error, ticket: ticket)
            }
            throw error
        }
    }

    /// Initialize a new model from retained service data without creating a
    /// live-path refresh capability. The host owns the ready model on success;
    /// ordinary view appearance must not call open(root:path:) afterward.
    func openRetained(label: String, offset: UInt64, registryDomain: UUID,
        initialize: @escaping @Sendable (UInt64) throws -> String?) async throws {
        guard label.utf8.count <= 16_384 else { throw AtlasReaderError.invalidInput }
        try await openRetained(pathBytes: Array(label.utf8), offset: offset,
            registryDomain: registryDomain, initialize: initialize)
    }
    func openRetained(pathBytes: [UInt8], offset: UInt64, registryDomain: UUID,
        initialize: @escaping @Sendable (UInt64) throws -> String?) async throws {
        guard !pathBytes.isEmpty, pathBytes.count <= 16_384, !pathBytes.contains(0) else {
            throw AtlasReaderError.invalidInput
        }
        try await openRetained(offset: offset, registryDomain: registryDomain) { handle in
            try AtlasReaderInfo.decodeRetainedInitialization(initialize(handle), handle: handle, pathBytes: pathBytes)
        }
    }
    /// Adopt source identity returned by a separately authorized shared service.
    /// This permits logical link resolution without opening a caller-made path.
    func openRetained(offset: UInt64, registryDomain: UUID,
        initialize: @escaping @Sendable (UInt64) throws -> AtlasReaderInfo) async throws {
        try Task.checkCancellation()
        guard offset <= AtlasReaderLimits.captureBytes else { throw AtlasReaderError.unavailable }
        try await openRetained(registryDomain: registryDomain) { handle in
            AtlasReaderRetainedInitialization(info: try initialize(handle), initialOriginalOffset: offset)
        }
    }
    func openRetained(registryDomain: UUID, accessLease: AnyObject? = nil,
        initialize: @escaping @Sendable (UInt64) throws -> AtlasReaderRetainedInitialization) async throws {
        guard page == nil, !busy, capturedTarget == nil, suppliedSource == nil else {
            throw AtlasReaderError.unavailable
        }
        let ticket = begin()
        notice = "Opening the exact retained capture…"
        do {
            let opened = try await coordinator.openRetained(registryDomain: registryDomain,
                accessLease: accessLease, initialize: initialize)
            try Task.checkCancellation()
            guard operation == ticket else { throw AtlasReaderError.canceled }
            retainedOnly = true
            install(opened.page, request: opened.request)
            finish(ticket)
            notice = "Opened the exact retained source at its saved byte location. Keep a page in the desk explicitly to update its saved position."
        } catch {
            if operation == ticket {
                coordinator.close()
                fail(error, ticket: ticket)
            }
            throw error
        }
    }

    /// Explicit user intent to observe the current disk file. Keep the accepted
    /// page, query, outline, preview and history until a candidate's first page
    /// validates. Changed bytes begin a fresh history rather than silently
    /// resolving any old exact anchor against a different capture.
    func refreshFromDisk() {
        guard canRefresh, let input = refreshInput else { return }
        let accessLease = refreshAccessLease
        let imageSource = refreshImageSource
        let ticket = begin()
        isRefreshing = true
        notice = "Capturing current disk bytes… The retained source remains unchanged until refresh succeeds."
        task = Task {
            do {
                let replacement = try await coordinator.stageOpen(input: input,
                    accessLease: accessLease, imageSource: imageSource, using: liveTransport)
                guard operation == ticket, !Task.isCancelled else { return }
                // No await between session commit and presentation install.
                // Source navigation, cancellation and close all revoke both
                // operation tickets before a suspended refresh can return.
                let next = try coordinator.commitOpen(replacement)
                clearFileSearch()
                clearOutlineFilter(reset: true)
                clearReferenceSearch()
                documentPreview.close()
                lineInput = "1"
                columnInput = "1"
                install(next, request: .firstPage)
                refreshedFromDisk = true
                finish(ticket)
                notice = "Refreshed from disk at the first page. Previous exact targets and navigation history were cleared; rerun Find, Outline or Markdown for this capture."
            } catch {
                guard operation == ticket, !Task.isCancelled else { return }
                fail(error, ticket: ticket)
                notice = "Refresh failed. The previous retained source is unchanged. " + notice
            }
        }
    }

    func previousBytePage() {
        guard canPreviousBytePage, let start = page?.byteWindow?.start else { return }
        offsetInput = String(start > AtlasReaderLimits.pageBytes ? start - AtlasReaderLimits.pageBytes : 0)
        goToByte()
    }
    func nextBytePage() {
        guard canNextBytePage, let offset = page?.byteWindow?.nextOffset else { return }
        offsetInput = String(offset)
        goToByte()
    }

    func previousPage() {
        guard !busy, let previous = page?.previousWindow else { return }
        navigate(previous)
    }
    func next() {
        guard let offset = page?.nextOffset else { return }
        navigate(.window(offset: offset, bytes: AtlasReaderLimits.pageBytes))
    }
    /// Native edge gestures carry the exact installed source/navigation. They
    /// cannot cancel a Find, pin, preview, selection, or a newer page request.
    /// Continuous reading updates the current history location; explicit page
    /// buttons and Go/Find actions continue to create normal navigation steps.
    @discardableResult
    func turnPage(_ direction: AtlasSourcePageTurn, source: AtlasSource, navigation: UUID) -> Bool {
        guard canContinuePaging, self.source === source, self.navigation == navigation,
              let page else { return false }
        let request: AtlasReaderRequest
        switch direction {
        case .previous:
            guard let previous = page.previousWindow else { return false }
            request = previous
        case .next:
            guard let offset = page.nextOffset else { return false }
            request = .window(offset: offset, bytes: AtlasReaderLimits.pageBytes)
        }
        navigate(request, pageTurn: direction)
        return true
    }
    func back() {
        guard canGoBack, let move = history.back() else { return }
        navigate(move.target, historyMove: move)
    }
    func forward() {
        guard canGoForward, let move = history.forward() else { return }
        navigate(move.target, historyMove: move)
    }
    /// Validate and position a freshly captured candidate before publication.
    func restoreReadingPlace(digest: String, offset: UInt64) async throws {
        try Task.checkCancellation()
        guard !busy, let first = page else { throw AtlasReaderError.unavailable }
        guard retainedCaptureSHA256 == digest else { throw AtlasReaderError.engine("SAVED_READER_CHANGED") }
        let request = AtlasReaderRequest.window(offset: offset, bytes: AtlasReaderLimits.pageBytes)
        try request.validate(capturedBytes: first.identity.capturedBytes)
        if offset != first.start {
            let ticket = begin()
            do {
                let next = try await coordinator.read(request)
                try Task.checkCancellation()
                guard operation == ticket, first.identity.matches(next.identity) else { throw AtlasReaderError.canceled }
                install(next, request: request)
                finish(ticket)
            } catch { if operation == ticket { finish(ticket) }; throw error }
        }
        notice = "Restored the saved page after verifying the current capture."
    }

    func goToByte() {
        guard let offset = Self.number(offsetInput) else { notice = AtlasReaderError.invalidInput.message; return }
        navigate(.window(offset: offset, bytes: AtlasReaderLimits.pageBytes))
    }
    func goToLine() {
        guard let line = Self.number(lineInput), line > 0 else { notice = AtlasReaderError.invalidInput.message; return }
        navigate(.lines(first: line, count: 64, bytes: AtlasReaderLimits.pageBytes))
    }
    func goToPosition() {
        guard canGoToPosition else { notice = AtlasReaderError.unavailable.message; return }
        guard let line = Self.number(lineInput), line > 0,
              let column = Self.number(columnInput), column > 0 else {
            notice = AtlasReaderError.invalidInput.message
            return
        }
        navigate(.position(line: line, column: column, kind: columnKind, bytes: AtlasReaderLimits.pageBytes))
    }

    /// Keep the accepted source/grant alive while another explicit native
    /// service imports it. The receiving service owns any committed effects;
    /// this helper only qualifies which exact retained source was supplied.
    func withRetainedReader<Value: Sendable>(_ work: @escaping @Sendable (UInt64) throws -> Value) async throws -> Value {
        guard !busy, !pinning, !documentPreview.busy, let original = page else { throw AtlasReaderError.unavailable }
        let result = try await coordinator.withRetainedReader(work)
        try Task.checkCancellation()
        guard page?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
        return result
    }

    func compare(with other: AtlasPagedReaderModel,
                 limits: AtlasReaderComparisonLimits = .init(),
                 ranges: AtlasReaderComparisonRanges? = nil) async throws -> AtlasReaderComparisonReport {
        guard (ranges == nil ? canCompare : canCompareRanges),
              (ranges == nil ? other.canCompare : other.canCompareRanges),
              self !== other, let before = page, let after = other.page else {
            throw AtlasReaderError.unavailable
        }
        let report = try await coordinator.compare(with: other.coordinator, limits: limits, ranges: ranges)
        try Task.checkCancellation()
        guard report.matches(before: page?.identity, after: other.page?.identity),
              page?.identity.matches(before.identity) == true,
              other.page?.identity.matches(after.identity) == true else { throw AtlasReaderError.canceled }
        return report
    }

    /// Reserve an independently owned reader without publishing a half-opened
    /// pair. The complete byte target survives a clipped presentation window.
    func beginComparedRange(_ range: AtlasReaderComparisonReport.Range,
                           identity: AtlasReaderIdentity, atEnd: Bool = false) throws -> AtlasReaderComparisonNavigation {
        guard !busy, !pinning, !documentPreview.busy, !resolvingTextSelection,
              let page, page.identity.matches(identity), range.start <= range.end,
              range.end <= identity.capturedBytes else { throw AtlasReaderError.invalidInput }
        let context: UInt64 = 256
        let offset = atEnd
            ? range.end - min(range.end, AtlasReaderLimits.pageBytes - context)
            : range.start - min(range.start, context)
        let request = AtlasReaderRequest.window(offset: offset, bytes: AtlasReaderLimits.pageBytes)
        try request.validate(capturedBytes: identity.capturedBytes)
        let previousNavigation = navigation
        let ticket = begin()
        notice = "Opening the compared byte range…"
        return .init(operation: ticket, previousNavigation: previousNavigation,
            identity: identity, range: range, request: request)
    }

    private func acceptsComparedRange(_ target: AtlasReaderComparisonNavigation) -> Bool {
        busy && operation == target.operation && navigation == target.previousNavigation
            && page?.identity.matches(target.identity) == true
    }

    func prepareComparedRange(_ target: AtlasReaderComparisonNavigation) async throws -> AtlasReaderComparisonPage {
        try Task.checkCancellation()
        guard acceptsComparedRange(target) else { throw AtlasReaderError.canceled }
        let next = try await coordinator.read(target.request)
        try Task.checkCancellation()
        guard acceptsComparedRange(target), next.identity.matches(target.identity) else { throw AtlasReaderError.canceled }
        // Only this admitted window is mapped, off the main actor. Canceling
        // the navigation also revokes a worker that has not started mapping.
        let mapping = Task.detached(priority: .userInitiated) {
            try Task.checkCancellation()
            return try AtlasReaderComparisonSelection.make(range: target.range, identity: target.identity, page: next)
        }
        let selection = try await withTaskCancellationHandler(operation: { try await mapping.value },
            onCancel: { mapping.cancel() })
        try Task.checkCancellation()
        guard acceptsComparedRange(target) else { throw AtlasReaderError.canceled }
        return .init(navigation: target, page: next, selection: selection)
    }

    func canCommitComparedRange(_ candidate: AtlasReaderComparisonPage) -> Bool {
        acceptsComparedRange(candidate.navigation) && candidate.selection.matches(candidate.page)
            && candidate.selection.range == candidate.navigation.range
            && candidate.page.identity.matches(candidate.navigation.identity)
    }

    /// The comparison host checks BOTH candidates, then commits both in the
    /// same MainActor turn, with no suspension between these installations.
    @discardableResult func commitComparedRange(_ candidate: AtlasReaderComparisonPage) -> Bool {
        guard canCommitComparedRange(candidate) else { return false }
        let request = candidate.navigation.request
        guard install(candidate.page, request: request, moving: history.visit(request)) else { return false }
        byteSelection = nil
        comparisonSelection = candidate.selection
        finish(candidate.navigation.operation)
        return true
    }

    func cancelComparedRange(_ target: AtlasReaderComparisonNavigation) {
        guard operation == target.operation else { return }
        cancel()
    }

    @discardableResult func goToComparedRange(_ range: AtlasReaderComparisonReport.Range,
                                              identity: AtlasReaderIdentity, atEnd: Bool = false) -> Bool {
        guard let target = try? beginComparedRange(range, identity: identity, atEnd: atEnd) else { return false }
        task = Task {
            do {
                let candidate = try await prepareComparedRange(target)
                guard commitComparedRange(candidate) else { throw AtlasReaderError.canceled }
            } catch { fail(error, ticket: target.operation) }
        }
        return true
    }

    func find() {
        guard canFind else { return }
        let needle = fileQuery
        let options = findOptions
        do { try AtlasReaderFindReport.validateNeedle(needle, mode: options.mode) }
        catch {
            switch options.mode {
            case .expression: notice = "Enter an expression of up to 1024 UTF-8 bytes, without NUL characters."
            case .hexBytes: notice = "Enter complete hexadecimal byte pairs, for example FF 00 7A; up to 4096 bytes. Spaces between pairs are optional."
            case .regex: notice = "Enter a regular expression of up to 1024 UTF-8 bytes, without literal NUL characters. Use \\0 to match NUL."
            case .literal: notice = AtlasReaderError.invalidInput.message
            }
            return
        }
        clearFileSearch()
        let ticket = begin(query: true)
        notice = options.mode == .expression
            ? "Checking expression terms across the retained file…"
            : (options.mode == .regex ? "Finding and counting regex matches in the retained file…"
                : "Searching the retained file…")
        task = Task {
            do {
                let report = try await coordinator.find(needle, options: options)
                guard operation == ticket, !Task.isCancelled, fileQuery.utf8.elementsEqual(needle.utf8),
                      findOptions == options else { return }
                findReport = report
                knownFindMatchCount = report.complete ? report.matchesSeen : nil
                finish(ticket)
                notice = report.summary
                if !report.hits.isEmpty { moveHit(backwards: false) }
            } catch { fail(error, ticket: ticket) }
        }
    }
    func clearFileSearch() {
        if queryWork { cancel() }
        findReport = nil; selectedHitIndex = nil; knownFindMatchCount = nil
        if page?.selection != nil { selectedRange = nil }
        coordinator.clearFind()
    }
    private enum FindDestination {
        case hit(Int)
        case page(startAfter: UInt64, occurrence: UInt64)
    }

    private func findDestination(_ text: String) -> FindDestination? {
        guard !busy, findIsCurrent, let report = findReport,
              page?.identity.matches(report.identity) == true, text.utf8.prefix(21).count <= 20,
              let number = UInt64(text), number > 0, String(number) == text,
              number <= report.identity.capturedBytes,
              knownFindMatchCount.map({ number <= $0 }) != false else { return nil }
        if let index = report.hits.firstIndex(where: { $0.occurrence == number }) { return .hit(index) }
        guard let current = report.pageStartAfter, report.retainedLimit > 0,
              coordinator.supportsFindPages(for: report.options.mode) else { return nil }
        // Regex pages vary with their per-match witness sizes. Ask for the
        // occurrence itself instead of inferring a stable page width.
        let start = report.options.mode == .regex ? number - 1
            : ((number - 1) / report.retainedLimit) * report.retainedLimit
        guard start != current else { return nil }
        return .page(startAfter: start, occurrence: number)
    }

    func canGoToFindOccurrence(_ text: String) -> Bool { findDestination(text) != nil }

    func goToFindOccurrence(_ text: String) {
        guard let destination = findDestination(text), let report = findReport else { return }
        switch destination {
        case .hit(let index):
            selectHit(at: index, in: report)
        case .page(let start, let number):
            loadFindPage(startAfter: start, select: .occurrence(number))
        }
    }

    func moveHit(backwards: Bool) {
        guard canMoveHit, let report = findReport else { return }
        let count = report.hits.count
        let index: Int
        if let selected = selectedHitIndex {
            if let start = report.pageStartAfter, coordinator.supportsFindPages(for: report.options.mode) {
                if backwards && selected == 0 {
                    if start > 0 {
                        if report.options.mode == .regex {
                            loadFindPage(startAfter: start - 1, select: .first)
                        } else {
                            loadFindPage(startAfter: start > report.retainedLimit ? start - report.retainedLimit : 0,
                                         select: .last)
                        }
                        return
                    }
                    if let total = knownFindMatchCount, total > UInt64(count) {
                        if report.options.mode == .regex {
                            loadFindPage(startAfter: total - 1, select: .first)
                        } else {
                            let lastPage = ((total - 1) / report.retainedLimit) * report.retainedLimit
                            loadFindPage(startAfter: lastPage, select: .last)
                        }
                        return
                    }
                    // Until EOF establishes the total, wrapping would silently
                    // treat this bounded page as the complete result set.
                    if report.hasMoreMatches || !report.complete {
                        notice = "At the first match. Continue forward to reach later matches."
                        return
                    }
                } else if !backwards && selected == count - 1 {
                    if report.hasMoreMatches, let last = report.hits.last {
                        loadFindPage(startAfter: last.occurrence, select: .first)
                        return
                    }
                    guard report.complete else {
                        notice = report.summary
                        return
                    }
                    if start > 0 {
                        loadFindPage(startAfter: 0, select: .first)
                        return
                    }
                }
            }
            index = backwards ? (selected == 0 ? count - 1 : selected - 1) : (selected == count - 1 ? 0 : selected + 1)
        } else { index = backwards ? count - 1 : 0 }
        selectHit(at: index, in: report)
    }

    private func selectHit(at index: Int, in report: AtlasReaderFindReport) {
        guard let target = report.target(at: index) else { return }
        navigate(.hit(target), hitIndex: index)
    }

    private enum FindPageSelection { case first, last, occurrence(UInt64) }

    /// One retained result page at a time. Replaying the prefix spends the
    /// normal scan budget and uses a fresh generation; source bytes stay fixed.
    private func loadFindPage(startAfter: UInt64, select: FindPageSelection) {
        guard !busy, findIsCurrent, coordinator.supportsFindPages(for: findOptions.mode) else { return }
        let needle = fileQuery
        let options = findOptions
        // A host may accept a new generation before Swift rejects its receipt.
        // Revoke old rows now, including on cancellation or decode failure.
        findReport = nil; selectedHitIndex = nil; selectedRange = nil
        coordinator.clearFind()
        let ticket = begin(query: true)
        notice = "Loading more matches from the retained file…"
        task = Task {
            do {
                let report = try await coordinator.find(needle, options: options, startAfter: startAfter)
                guard operation == ticket, !Task.isCancelled, fileQuery.utf8.elementsEqual(needle.utf8),
                      findOptions == options else { return }
                if let known = knownFindMatchCount,
                   report.matchesSeen > known || (report.complete && report.matchesSeen != known) {
                    throw AtlasReaderError.invalidResponse
                }
                findReport = report
                if report.complete { knownFindMatchCount = report.matchesSeen }
                finish(ticket)
                notice = report.summary
                let index: Int?
                switch select {
                case .first: index = report.hits.indices.first
                case .last: index = report.hits.indices.last
                case .occurrence(let number):
                    index = report.hits.firstIndex(where: { $0.occurrence == number })
                    if index == nil { notice = "The scan did not return match \(number). " + report.summary }
                }
                if let index { selectHit(at: index, in: report) }
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Extract once, independently of literal search. Unsupported or oversized
    /// source stays readable; engine diagnostics remain visible in the browser.
    func buildOutline() {
        guard canBuildOutline else { return }
        clearOutlineFilter(reset: true)
        let language = outlineLanguage
        let ticket = begin(outline: true)
        notice = "Extracting source outline…"
        task = Task {
            do {
                let page = try await coordinator.prepareOutline(language: language)
                guard operation == ticket, !Task.isCancelled, outlineLanguage == language else { return }
                outlinePage = page
                hasOutline = true
                outlineRowsAuthorized = true
                finish(ticket)
                notice = page.summary
                if !outlineNeedle.isEmpty { filterOutline() }
            } catch { fail(error, ticket: ticket) }
        }
    }

    func filterOutline() {
        guard hasOutline else { return }
        loadOutlinePage(AtlasOutlinePageRequest(needle: outlineNeedle, mode: outlineMode, start: 0, limit: 128), filtering: true)
    }
    func nextOutlinePage() {
        guard let page = outlinePage, let next = page.nextOffset else { return }
        loadOutlinePage(AtlasOutlinePageRequest(needle: page.request.needle,
            mode: page.request.mode, start: next, limit: 128))
    }
    func previousOutlinePage() {
        guard let request = outlineHistory.last else { return }
        loadOutlinePage(request, goingBack: true)
    }
    func openSymbol(_ target: AtlasOutlineTarget) {
        guard outlineIsCurrent, outlinePage?.target(id: target.symbol.id) == target else { return }
        navigate(.symbol(target))
    }

    /// An outline candidate supplies a name, never inferred binding authority.
    /// Validate its original page token before starting an independent query.
    func findReferences(for target: AtlasOutlineTarget) {
        guard outlineIsCurrent, outlinePage?.target(id: target.symbol.id) == target,
              canFindReferences else { return }
        referenceName = target.symbol.name
        findReferences()
    }
    func findReferences() {
        guard canFindReferences else { return }
        let name = referenceName
        do { try AtlasReferencePage.validateName(name) }
        catch { notice = "Enter one identifier, up to 1,024 UTF-8 bytes."; return }
        let window = supportsReferenceWindows
            ? AtlasReferenceWindowRequest(offset: 0, countAllMatches: true) : nil
        loadReferenceWindow(name: name, caseSensitive: referenceCaseSensitive, request: window)
    }
    func nextReferenceWindow() {
        guard canReferenceWindowNext, let inventory = referencePage?.inventory,
              let window = inventory.window, let offset = window.nextOffset else { return }
        loadReferenceWindow(name: inventory.name, caseSensitive: inventory.caseSensitive,
            request: .init(offset: offset, countAllMatches: window.request.countAllMatches))
    }
    func previousReferenceWindow() {
        guard canReferenceWindowBack, let inventory = referencePage?.inventory,
              let window = inventory.window else { return }
        let offset = window.request.offset > inventory.maxItems ? window.request.offset - inventory.maxItems : 0
        loadReferenceWindow(name: inventory.name, caseSensitive: inventory.caseSensitive,
            request: .init(offset: offset, countAllMatches: window.request.countAllMatches))
    }
    private func loadReferenceWindow(name: String, caseSensitive: Bool, request: AtlasReferenceWindowRequest?) {
        // Preserve the displayed source and prior rows while replacing the
        // inventory. A response lost after foreign acceptance cannot safely
        // restore the old generation's activation authority.
        referenceRowsAuthorized = false
        let ticket = begin(references: true)
        notice = "Finding whole-identifier text occurrences in this capture…"
        task = Task {
            do {
                let result = try await coordinator.prepareReferences(name, caseSensitive: caseSensitive, window: request)
                guard operation == ticket, !Task.isCancelled,
                      referenceName.utf8.elementsEqual(name.utf8),
                      referenceCaseSensitive == caseSensitive else { return }
                referencePage = result
                referenceHistory = []
                referenceRowsAuthorized = true
                finish(ticket)
                notice = result.summary
            } catch { fail(error, ticket: ticket) }
        }
    }
    func clearReferenceSearch() {
        if referenceWork { cancel() }
        referenceRowsAuthorized = false
        referencePage = nil
        referenceHistory = []
        if page?.referenceSelection != nil { selectedRange = nil }
        coordinator.resetReferences()
    }
    func nextReferencePage() {
        guard referencesAreCurrent, let page = referencePage, let next = page.nextOffset else { return }
        loadReferencePage(.init(start: next, limit: 128))
    }
    func previousReferencePage() {
        guard referencesAreCurrent, let request = referenceHistory.last else { return }
        loadReferencePage(request, goingBack: true)
    }
    func openReference(_ target: AtlasReferenceTarget) {
        guard referencesAreCurrent, referencePage?.target(id: target.occurrence.id) == target else { return }
        navigate(.reference(target))
    }
    private func loadReferencePage(_ request: AtlasReferencePageRequest, goingBack: Bool = false) {
        do { try request.validate() }
        catch { notice = AtlasReaderError.invalidInput.message; return }
        let previous = referencePage?.request
        referenceRowsAuthorized = false
        let ticket = begin(references: true)
        notice = "Loading retained occurrence page…"
        task = Task {
            do {
                let result = try await coordinator.referencePage(request)
                guard operation == ticket, !Task.isCancelled else { return }
                if goingBack { _ = referenceHistory.popLast() }
                else if let previous, previous != request {
                    referenceHistory.append(previous)
                    if referenceHistory.count > 64 { referenceHistory.removeFirst() }
                }
                referencePage = result
                referenceRowsAuthorized = true
                finish(ticket)
                notice = result.summary
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Query edits invalidate the UI rows before a new asynchronous filter can
    /// return. They never remove a literal hit's independent activation/copy.
    private func clearOutlineFilter(reset: Bool = false) {
        if outlineWork { cancel() }
        outlinePage = nil
        outlineHistory = []
        outlineRowsAuthorized = false
        if page?.symbolSelection != nil { selectedRange = nil }
        if reset { coordinator.resetOutline(); hasOutline = false }
        else { coordinator.revokeOutlinePage() }
    }
    private func loadOutlinePage(_ request: AtlasOutlinePageRequest,
        goingBack: Bool = false, filtering: Bool = false) {
        do { try request.validate() }
        catch { notice = AtlasReaderError.invalidInput.message; return }
        let previous = outlinePage?.request
        let ticket = begin(outline: true)
        outlineRowsAuthorized = false
        notice = "Filtering retained outline…"
        task = Task {
            do {
                let result = try await coordinator.outlineSymbols(request)
                guard operation == ticket, !Task.isCancelled else { return }
                if goingBack { _ = outlineHistory.popLast() }
                else if filtering { outlineHistory = [] }
                else if let previous, previous != request {
                    outlineHistory.append(previous)
                    if outlineHistory.count > 64 { outlineHistory.removeFirst() }
                }
                outlinePage = result
                outlineRowsAuthorized = true
                finish(ticket)
                notice = result.summary
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Explicit cancellation keeps a successfully installed page. Cancellation
    /// during initial capture instead releases its handle after work drains.
    func cancel() {
        if !delimiterWork { suspendTextSelection() }
        cancelPin()
        let wasRefreshing = isRefreshing
        documentPreview.cancel(silent: true)
        operation = UUID()
        task?.cancel(); task = nil
        coordinator.cancel()
        if page == nil {
            coordinator.close()
            refreshInput = nil; refreshImageSource = nil; refreshAccessLease = nil
        }
        busy = false; isRefreshing = false
        queryWork = false
        outlineWork = false
        referenceWork = false
        positionWork = false
        delimiterWork = false
        identifierWork = false
        notice = wasRefreshing ? "Refresh canceled. The previous retained source is unchanged."
            : (page == nil ? "Source opening canceled." : "Navigation canceled. The current retained page is unchanged.")
        resumeDeferredReaderWork()
    }
    func close() {
        previewSourceFollowing = false
        clearTextSelection()
        caretIntent = nil
        cancelPin()
        documentPreview.close()
        operation = UUID()
        task?.cancel(); task = nil
        coordinator.close()
        refreshInput = nil; refreshImageSource = nil; refreshAccessLease = nil
        isRefreshing = false; refreshedFromDisk = false; forkedCapture = false
        retainedOnly = false
        page = nil; source = nil; pageArrival = nil; history.reset(); comparisonSelection = nil; bracketSelection = nil; byteSelection = nil
        findReport = nil; selectedHitIndex = nil; selectedRange = nil; knownFindMatchCount = nil
        queryWork = false; outlineWork = false; referenceWork = false; positionWork = false; delimiterWork = false; identifierWork = false
        fileQuery = ""
        outlinePage = nil; hasOutline = false; outlineRowsAuthorized = false
        outlineHistory = []; outlineNeedle = ""; outlineMode = .contains; outlineLanguage = .automatic
        referencePage = nil; referenceRowsAuthorized = false; referenceHistory = []; referenceName = ""
        referenceCaseSensitive = true
        busy = false; notice = ""
        offsetInput = "0"; lineInput = "1"; columnInput = "1"; columnKind = .unicodeScalar
        navigation = UUID()
    }

    private func cancelPin() {
        pinOperation = nil
        let child = pendingPin
        pendingPin = nil
        pinning = false
        child?.close()
    }

    private func navigate(_ request: AtlasReaderRequest, historyMove: SourceHistory.Move? = nil,
                          hitIndex: Int? = nil, restoring: RestoredByteSelection? = nil,
                          pageTurn: AtlasSourcePageTurn? = nil) {
        guard let previous = page else { return }
        do { try request.validate(capturedBytes: previous.identity.capturedBytes) }
        catch { notice = AtlasReaderError.invalidInput.message; return }
        let move = historyMove ?? history.visit(request)
        let isSymbol: Bool
        if case .symbol = request { isSymbol = true } else { isSymbol = false }
        let isPosition: Bool
        if case .position = request { isPosition = true } else { isPosition = false }
        let isReference: Bool
        if case .reference = request { isReference = true } else { isReference = false }
        let ticket = begin(query: hitIndex != nil, outline: isSymbol, references: isReference, position: isPosition)
        notice = "Reading retained source…"
        task = Task {
            do {
                let next = try await coordinator.read(request)
                guard operation == ticket, !Task.isCancelled else { return }
                if let restoring, !next.identity.matches(restoring.identity) { throw AtlasReaderError.invalidResponse }
                if pageTurn != nil, !next.identity.matches(previous.identity) { throw AtlasReaderError.invalidResponse }
                guard install(next, request: request, moving: move, pageTurn: pageTurn) else { throw AtlasReaderError.invalidResponse }
                if let restoring { byteSelection = restoring.selection }
                if let hitIndex { selectedHitIndex = hitIndex }
                finish(ticket)
            } catch { fail(error, ticket: ticket) }
        }
    }
    private func begin(query: Bool = false, outline: Bool = false, references: Bool = false,
                       position: Bool = false, delimiter: Bool = false) -> UUID {
        if !delimiter { suspendTextSelection() }
        cancelPin()
        documentPreview.cancel(silent: true)
        task?.cancel()
        coordinator.cancel()
        operation = UUID()
        busy = true
        isRefreshing = false
        queryWork = query
        outlineWork = outline
        referenceWork = references
        positionWork = position
        delimiterWork = delimiter
        identifierWork = false
        return operation
    }
    @discardableResult private func install(_ page: AtlasReaderPage, request: AtlasReaderRequest,
                                           moving: SourceHistory.Move? = nil,
                                           pageTurn: AtlasSourcePageTurn? = nil) -> Bool {
        // Both directions restore plain source pages, never an old query's hit
        // outline or occurrence target. Exact selection/copy authority must be re-earned.
        let position: AtlasReaderRequest
        switch request {
        case .hit, .symbol, .reference:
            position = .window(offset: page.start, bytes: max(4, min(AtlasReaderLimits.maximumPageBytes, page.end - page.start)))
        default: position = request
        }
        if pageTurn != nil {
            // Commit only after the bounded read and generation checks succeed.
            // Scrolling keeps Back/Forward meaningful instead of adding every
            // materialized chunk to the navigation history.
            history.replaceCurrent(position)
        } else if let moving {
            guard history.commit(moving, resolved: position) else { return false }
        } else {
            history.reset(to: position)
        }
        // Input updates below describe this accepted navigation; they must not
        // revoke it as though the user edited a still-pending location request.
        positionWork = false
        caretIntent = nil
        clearTextSelection()
        // Plain page/line/history navigation preserves an explicit range in
        // this capture. Activating another exact hit replaces that intent;
        // refreshing a capture never reattaches it to newly read bytes.
        if byteSelection?.identity.matches(page.identity) != true { byteSelection = nil }
        switch request {
        case .hit, .symbol, .reference: byteSelection = nil
        default: break
        }
        if let raw = page.rawSelection {
            byteSelection = try? AtlasReaderByteSelection(identity: page.identity, start: raw.start, end: raw.end)
        }
        comparisonSelection = nil
        bracketSelection = nil
        self.page = page
        // Search/outline/occurrence windows include context before their exact
        // target. Follow that verified original anchor, not the context start
        // and never the native UTF-16 selection or a rendered-flow coordinate.
        let previewAnchor = page.position?.originalOffset ?? page.rawSelection?.start ?? page.selection?.target.start
            ?? page.symbolSelection?.target.symbol.selectedRange.start
            ?? page.referenceSelection?.target.occurrence.range.start ?? page.start
        documentPreview.bind(identity: page.identity, sourceOffset: previewAnchor)
        documentPreview.setSourceFollowing(previewSourceFollowing)
        let source = AtlasSource(path: page.identity.displayPath, text: page.text)
        self.source = source
        selectedRange = page.selection.flatMap { source.utf16Range(byteStart: $0.utf8Start, byteEnd: $0.utf8End) }
            ?? page.symbolSelection.flatMap { source.utf16Range(byteStart: $0.utf8Start, byteEnd: $0.utf8End) }
            ?? page.referenceSelection.flatMap { source.utf16Range(byteStart: $0.utf8Start, byteEnd: $0.utf8End) }
        navigation = UUID()
        pageArrival = pageTurn
        offsetInput = String(page.start)
        if let position = page.position {
            lineInput = String(position.line)
            columnInput = String(position.column)
            columnKind = position.kind
        } else if let line = page.firstPhysicalLine { lineInput = String(line) }
        notice = ""
        return true
    }
    private func finish(_ ticket: UUID) {
        guard operation == ticket else { return }
        busy = false; isRefreshing = false; task = nil; queryWork = false; outlineWork = false; referenceWork = false; positionWork = false; delimiterWork = false; identifierWork = false
        resumeDeferredReaderWork()
    }
    private func fail(_ error: Error, ticket: UUID) {
        guard operation == ticket, !Task.isCancelled else { return }
        notice = (error as? AtlasReaderError)?.message ?? AtlasReaderError.unavailable.message
        finish(ticket)
    }
    private static func number(_ text: String) -> UInt64? {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let number = UInt64(value), String(number) == value else { return nil }
        return number
    }
}

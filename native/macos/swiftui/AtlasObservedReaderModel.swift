import Foundation
import Observation
import Dispatch

struct AtlasObservedReaderSourceIdentity: Equatable, Sendable {
    let input: AtlasObservedReaderInput
    // Host authorization epoch. A standalone selected file gets an independent
    // choice UUID; its input route remains distinct from a project capability.
    let project: UUID
    let grant: ObjectIdentifier?
}

/// A cheap intent to make a NEW observation of an opened file range. The
/// visible page may seed offsets, but its retained bytes never authorize this
/// later read or stand in for an immutable whole-file capture.
struct AtlasObservedReaderExportTarget: Identifiable, Sendable {
    enum Origin: Equatable, Sendable { case range, byteSelection(UUID), textSelection(UUID) }
    static let maximumBytes: UInt64 = 4 * 1024 * 1024 * 1024
    let id = UUID()
    let identity: AtlasObservedReaderIdentity
    let authority: AtlasObservedReaderSourceIdentity
    let navigation: UUID
    let origin: Origin
    let start, end, observedLengthHint: UInt64
    var byteCount: UInt64 { end - start }

    init(identity: AtlasObservedReaderIdentity, authority: AtlasObservedReaderSourceIdentity,
         navigation: UUID, origin: Origin, start: UInt64, end: UInt64, observedLengthHint: UInt64) throws {
        guard identity.owner > 0, identity.file > 0, identity.path == authority.input.absolutePath,
              start <= end, end - start <= Self.maximumBytes else { throw AtlasObservedReaderError.invalidInput }
        self.identity = identity; self.authority = authority; self.navigation = navigation
        self.origin = origin; self.start = start; self.end = end; self.observedLengthHint = observedLengthHint
    }
    func replacingRange(start: UInt64, end: UInt64) throws -> Self {
        try Self(identity: identity, authority: authority, navigation: navigation,
            origin: start == self.start && end == self.end ? origin : .range,
            start: start, end: end, observedLengthHint: observedLengthHint)
    }
}

/// The dedicated writer owns this session lifetime until its terminal receipt
/// drains. Finishing releases only the matching native export operation.
@MainActor struct AtlasObservedReaderExportSource {
    let handle: UInt64
    let registryDomain: UUID
    let lifetime: AnyObject
    let finish: @MainActor () -> Void
}

extension AtlasObservedReaderSelection {
    /// Match the complete reader's selection-query policy: exact spelling,
    /// no trimming or normalization, and no query from replacement decoding.
    func searchText(maximumUTF8Bytes: Int) -> String? {
        guard !containsReplacements, !text.isEmpty,
              text.utf8.count <= maximumUTF8Bytes, !text.utf8.contains(0) else { return nil }
        return text
    }
}

/// The observed counterpart of AtlasReaderSelectionQuery. This seeds a new
/// project query from verified text; its extent provenance never becomes a
/// complete source revision or a grant to search a different project.
struct AtlasObservedReaderSelectionQuery: Sendable {
    let selectionID: UUID
    let authority: AtlasObservedReaderSourceIdentity
    let observation: AtlasObservedReaderObservation
    let originalRange: AtlasObservedByteRange
    let text: String
    let mode: AtlasSearchMode

    init(selection: AtlasObservedReaderSelection, authority: AtlasObservedReaderSourceIdentity,
         mode: AtlasSearchMode) throws {
        guard authority.input.route == .project,
              authority.input.absolutePath == selection.observation.identity.path,
              mode == .text || mode == .symbols || mode == .occurrences,
              let text = selection.searchText(maximumUTF8Bytes: 1024) else {
            throw AtlasObservedReaderError.invalidInput
        }
        selectionID = selection.id; self.authority = authority
        observation = selection.observation; originalRange = selection.originalRange
        self.text = text; self.mode = mode
    }
}

/// A bounded byte selection names one retained observation and presentation.
/// It never becomes a complete-capture anchor or a decoded text selection.
struct AtlasObservedReaderByteSelection: Equatable, Identifiable, Sendable {
    let id = UUID()
    let navigation: UUID
    let observation: AtlasObservedReaderObservation
    let start, end: UInt64
    var summary: String { "Original bytes \(start)..<\(end) in observation \(observation.id)" }
}

/// Created by a current-project or exact-file UI action, never by a saved label
/// or an old exact search anchor. Authority is retained until close/drain.
@MainActor struct AtlasObservedReaderSource: Identifiable {
    let id = UUID()
    let identity: AtlasObservedReaderSourceIdentity
    let access: AnyObject?
    let currentMatch: AtlasObservedReaderExternalMatch?
    var input: AtlasObservedReaderInput { identity.input }
    init(input: AtlasObservedReaderInput, project: UUID, access: AnyObject?,
         currentMatch: AtlasObservedReaderExternalMatch? = nil) {
        identity = .init(input: input, project: project, grant: access.map(ObjectIdentifier.init))
        self.access = access
        self.currentMatch = currentMatch
    }
    init(selectedFile input: AtlasObservedReaderInput, access: AnyObject?) throws {
        guard input.route == .selectedFile else { throw AtlasObservedReaderError.invalidInput }
        identity = .init(input: input, project: UUID(), grant: access.map(ObjectIdentifier.init))
        self.access = access
        currentMatch = nil
    }
}

/// The host can revoke an open sheet synchronously when project authority
/// changes; it does not wait for a dismissal animation or onDisappear callback.
@MainActor final class AtlasObservedReaderPresentation: Identifiable {
    let source: AtlasObservedReaderSource
    let model: AtlasObservedReaderModel
    let id: UUID
    let initialOffset: UInt64?
    private let initialLocation: (line: UInt64, column: UInt64)?
    private var started = false
    private var retired = false
    private(set) var isWorkspacePinned = false
    init(source: AtlasObservedReaderSource, transport: AtlasObservedReaderTransport,
         initialLocation: (line: UInt64, column: UInt64)? = nil, initialOffset: UInt64? = nil) {
        self.initialOffset = initialOffset
        self.initialLocation = initialLocation
        self.source = source; id = source.id; model = AtlasObservedReaderModel(transport: transport)
    }
    func start() {
        guard !started, !retired else { return }
        started = true; model.open(source, at: initialLocation, offset: initialOffset)
    }
    /// File intake publishes this presentation only after the first bounded
    /// observation succeeds. Ordinary view appearance must not open it again.
    func prepareSelectedFile() async throws {
        guard !started, !retired else { throw AtlasObservedReaderError.unavailable }
        started = true
        do { try await model.openSelectedFile(source) }
        catch { close(); throw error }
    }
    var canPinToWorkspace: Bool {
        started && !retired && !isWorkspacePinned && source.input.route == .project
            && model.canTransferPresentation
    }

    /// The workspace admits this exact owner before the sheet relinquishes it.
    /// No descriptor, payload, observation ID or grant is replaced. Rejected
    /// admission leaves the sheet responsible for the same usable reader.
    @discardableResult
    func pinToWorkspace(admit: @MainActor (AtlasObservedReaderPresentation) -> Bool) -> Bool {
        guard canPinToWorkspace, admit(self) else { return false }
        isWorkspacePinned = true
        return true
    }

    /// A tab switch or the old sheet's delayed disappearance must not retire
    /// a workspace-owned reader. Explicit close/revocation always can.
    func dismiss() { if !isWorkspacePinned { close() } }
    func close() { retired = true; model.close() }
}

/// Native access objects are retained only for lifetime, never invoked by the
/// worker. Registry retirement releases the descriptor off the interaction thread.
private final class AtlasObservedReaderLease: @unchecked Sendable {
    let access: AnyObject?
    init(_ access: AnyObject?) { self.access = access }
}

/// Admission survives failed retirement, so the quarantine is bounded even
/// when every close is refused. A fifth native owner is never created here.
private final class AtlasObservedReaderPermit: @unchecked Sendable {
    private static let state = State()
    private var acquired = false
    private final class State: @unchecked Sendable {
        let lock = NSLock()
        var count = 0
    }
    init?() {
        Self.state.lock.lock(); defer { Self.state.lock.unlock() }
        guard Self.state.count < 4 else { return nil }
        Self.state.count += 1
        acquired = true
    }
    deinit {
        guard acquired else { return }
        Self.state.lock.lock(); defer { Self.state.lock.unlock() }
        Self.state.count -= 1
    }
}

private final class AtlasObservedReaderRetirement: @unchecked Sendable {
    static let shared = AtlasObservedReaderRetirement()
    private let queue = DispatchQueue(label: "dev.frankencode.browser.observed-reader-retirement", qos: .utility)
    private let retryLock = NSLock()
    private var retryScheduled = false // Protected by retryLock, including while the pass runs.
    private var quarantine: [Record] = [] // Accessed only on queue; at most four permits.
    final class Record: @unchecked Sendable {
        let handle: UInt64
        let transport: AtlasObservedReaderTransport
        let lease: AtlasObservedReaderLease
        let permit: AtlasObservedReaderPermit
        init(handle: UInt64, transport: AtlasObservedReaderTransport,
             lease: AtlasObservedReaderLease, permit: AtlasObservedReaderPermit) {
            self.handle = handle; self.transport = transport; self.lease = lease; self.permit = permit
        }
        func close() -> Bool {
            withExtendedLifetime(lease) {
                for attempt in 0..<8 {
                    if transport.close(handle) { return true }
                    if attempt < 7 { Thread.sleep(forTimeInterval: 0.001) }
                }
                transport.retirementFailed()
                return false
            }
        }
    }
    func retire(_ record: Record) {
        queue.async { [self, record] in
            drain()
            if !record.close() { quarantine.append(record) }
        }
    }
    /// One bounded retry pass in response to explicit opening/reopening or
    /// another retirement. No timer, polling loop or grant release on failure.
    func retry() {
        retryLock.lock()
        guard !retryScheduled else { retryLock.unlock(); return }
        retryScheduled = true
        retryLock.unlock()
        queue.async { [self] in
            drain()
            retryLock.lock(); retryScheduled = false; retryLock.unlock()
        }
    }
    private func drain() {
        let pending = quarantine
        quarantine = []
        for record in pending where !record.close() { quarantine.append(record) }
    }
}

private final class AtlasObservedReaderSession: @unchecked Sendable {
    let handle: UInt64
    let transport: AtlasObservedReaderTransport
    private let lease: AtlasObservedReaderLease
    private let permit: AtlasObservedReaderPermit
    init(transport: AtlasObservedReaderTransport, access: AnyObject?) throws {
        AtlasObservedReaderRetirement.shared.retry()
        guard let permit = AtlasObservedReaderPermit() else { throw AtlasObservedReaderError.unavailable }
        let handle = transport.create()
        guard handle > 0 else { throw AtlasObservedReaderError.unavailable }
        self.handle = handle; self.transport = transport; lease = AtlasObservedReaderLease(access)
        self.permit = permit
    }
    func cancel() { _ = transport.cancel(handle) }
    deinit {
        AtlasObservedReaderRetirement.shared.retire(.init(handle: handle, transport: transport,
            lease: lease, permit: permit))
    }
}

@Observable @MainActor final class AtlasObservedReaderModel {
    private(set) var info: AtlasObservedReaderInfo?
    private(set) var page: AtlasObservedReaderPage?
    private(set) var source: AtlasSource?
    private(set) var navigation = UUID()
    private(set) var pageArrival: AtlasSourcePageTurn?
    private(set) var busy = false
    private(set) var exporting = false
    private(set) var comparing = false
    private(set) var closed = false
    private(set) var notice = "Choose an original-byte offset to observe a bounded range of the opened file."
    private(set) var searchReport: AtlasObservedReaderSearchReport?
    private(set) var selectedSearchWitness: AtlasObservedReaderSearchWitness?
    private(set) var searchContext: AtlasObservedReaderSearchContext?
    private(set) var externalContext: AtlasObservedReaderSearchContext?
    private(set) var searchSelection: NSRange?
    private(set) var textSelection: AtlasObservedReaderSelection?
    private var byteSelection: AtlasObservedReaderByteSelection?
    private(set) var resolvingTextSelection = false
    // The task itself is not observed. Publish its drain so edge paging can
    // resume even when the user already cleared the displayed selection.
    private var textSelectionWorkerActive = false
    private(set) var hasTextSelectionIntent = false
    private(set) var textSelectionNotice = ""
    private struct TextSelectionIntent {
        let id: UUID
        let source: AtlasSource
        let navigation: UUID
        let page: AtlasObservedReaderPage
        let range: NSRange
    }
    @ObservationIgnored private var textSelectionIntent: TextSelectionIntent?
    @ObservationIgnored private var pendingTextSelection: TextSelectionIntent?
    @ObservationIgnored private var textSelectionTask: Task<Void, Never>?
    @ObservationIgnored private var textSelectionFlag: AtlasSearchCancellation?
    private(set) var searching = false
    private(set) var searchAuthorized = false
    var searchMode: AtlasObservedReaderSearchMode = .text {
        didSet { if oldValue != searchMode { revokeSearch() } }
    }
    var searchText = "" {
        didSet { if !oldValue.utf8.elementsEqual(searchText.utf8) { revokeSearch() } }
    }
    var searchScanBytes: UInt64 = AtlasObservedReaderSearchLimits.scanBytes {
        didSet { if oldValue != searchScanBytes { revokeSearch() } }
    }
    var searchRegexWork: UInt64 = 64 * 1024 * 1024 {
        didSet { if oldValue != searchRegexWork { revokeSearch() } }
    }
    var countAllSearchMatches = false {
        didSet { if oldValue != countAllSearchMatches { revokeSearch() } }
    }
    var searchCaseSensitive = true {
        didSet { if oldValue != searchCaseSensitive { revokeSearch() } }
    }
    var offsetInput = "0"
    var lineInput = "1" {
        didSet { if oldValue != lineInput { revokeLineRequest() } }
    }
    var columnInput = "1" {
        didSet { if oldValue != columnInput { revokeLineRequest() } }
    }
    var columnKind: AtlasObservedReaderColumnKind = .unicodeScalar {
        didSet { if oldValue != columnKind { revokeLineRequest() } }
    }
    var lineCountInput = "20" {
        didSet { if oldValue != lineCountInput { revokeLineRequest() } }
    }
    var lineScanBytes: UInt64 = AtlasObservedReaderLimits.lineScanBytes {
        didSet { if oldValue != lineScanBytes { revokeLineRequest() } }
    }
    var encoding: AtlasObservedReaderEncoding = .utf8 {
        didSet { if oldValue != encoding { revokeSearch(); revokeLineRequest() } }
    }
    var pageBytes: UInt64 = AtlasObservedReaderLimits.pageBytes {
        didSet { if oldValue != pageBytes { revokeLineRequest() } }
    }
    @ObservationIgnored private let transport: AtlasObservedReaderTransport
    @ObservationIgnored private let io = AtlasProjectIO()
    @ObservationIgnored private var authority: AtlasObservedReaderSource?
    @ObservationIgnored private var session: AtlasObservedReaderSession?
    @ObservationIgnored private var pendingSession: AtlasObservedReaderSession?
    @ObservationIgnored private var flag: AtlasSearchCancellation?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var operation = UUID()
    @ObservationIgnored private var searchOperation = false
    @ObservationIgnored private var lineOperation = false
    @ObservationIgnored private var exportOperation: UUID?
    @ObservationIgnored private var exportCancellation: AtlasSearchCancellation?
    @ObservationIgnored private var lastSearchGeneration: UInt64 = 0
    // Generations belong to this owner, not a sheet. A new comparison sheet
    // cannot replay generation one against a previously attempted request.
    @ObservationIgnored private var lastComparisonGeneration: UInt64 = 0
    @ObservationIgnored private var comparisonOperation: UUID?
    @ObservationIgnored private var comparisonCancellation: AtlasSearchCancellation?
    @ObservationIgnored private var latestObservation: UInt64 = 0
    private var history: [AtlasObservedReaderPage] = []
    private var historyIndex = 0

    init(transport: AtlasObservedReaderTransport) { self.transport = transport }
    deinit { task?.cancel(); textSelectionTask?.cancel() }

    static func retryRetirements() { AtlasObservedReaderRetirement.shared.retry() }

    var canBack: Bool { !busy && !exporting && !comparing && historyIndex > 0 }
    var canForward: Bool { !busy && !exporting && !comparing && historyIndex + 1 < history.count }
    var canPrevious: Bool { !busy && !exporting && !comparing && (page?.visibleRange.start ?? 0) > 0 }
    var canNext: Bool {
        guard !busy, !exporting && !comparing, let page, let next = page.nextOffset else { return false }
        return next > page.observation.request.offset
    }
    private var canContinuePaging: Bool {
        canObserve && !busy && !resolvingTextSelection && !textSelectionWorkerActive
            && pendingTextSelection == nil && source != nil
    }
    var canContinuePrevious: Bool { pageTurnRequest(.previous) != nil }
    var canContinueNext: Bool { pageTurnRequest(.next) != nil }
    var canObserve: Bool { !closed && !exporting && !comparing && session != nil }
    /// The decoded range may omit a BOM or adjust a partial scalar. These
    /// controls instead follow the exact bounded original-byte receipt.
    var canPreviousBytePage: Bool { canObserve && !busy && (page?.byteWindow?.start ?? 0) > 0 }
    var canNextBytePage: Bool {
        guard canObserve, !busy, let window = page?.byteWindow, let next = window.nextOffset else { return false }
        return next > window.start
    }
    var canReadTail: Bool { canObserve && !busy && transport.tail != nil }
    var canReadLines: Bool { canObserve && transport.lines != nil && (try? lineRequest()) != nil }
    var supportsPosition: Bool { transport.position != nil }
    var canReadPosition: Bool { canObserve && supportsPosition && (try? positionRequest()) != nil }
    var canReopen: Bool { !closed && !exporting && !comparing && authority != nil }
    /// Current path authority belongs to the accepted opened file, independently
    /// of which bounded observation is visible. A pending reopen cannot replace
    /// that capability until its first range validates.
    func currentFileForExternalEditor() -> (input: AtlasObservedReaderInput, lease: AnyObject?,
        authority: AtlasObservedReaderSourceIdentity, identity: AtlasObservedReaderIdentity)? {
        guard !closed, let authority, let session, let info, let page,
              info.identity.owner == session.handle,
              page.observation.identity == info.identity,
              info.identity.path == authority.input.absolutePath else { return nil }
        return (authority.input, authority.access, authority.identity, info.identity)
    }
    var canCopy: Bool { !busy && !exporting && !comparing && page != nil && session != nil && !closed }
    var canTransferPresentation: Bool {
        canCopy && !textSelectionWorkerActive && !resolvingTextSelection && pendingTextSelection == nil
            && (!hasTextSelectionIntent || canCopySelection)
    }


    var canCompareObservedPassages: Bool {
        canTransferPresentation && transport.compareRanges != nil && transport.domain != nil
            && lastComparisonGeneration < UInt64.max
    }

    /// The invocation freezes original intervals and the admitted page values.
    /// Byte windows include boundary fragments which decoded text may omit.
    func comparisonSource(selection: Bool) -> AtlasObservedReaderComparisonInput.Source? {
        guard canCompareObservedPassages, let authority, let page else { return nil }
        let range: AtlasObservedByteRange
        if selection {
            if let bytes = byteSelectionForRetention {
                guard let selected = try? AtlasObservedByteRange(start: bytes.start, end: bytes.end) else { return nil }
                range = selected
            } else if let text = selectionForRetention { range = text.originalRange }
            else { return nil }
        } else if let bytes = page.byteWindow {
            guard let visible = try? AtlasObservedByteRange(start: bytes.start, end: bytes.end) else { return nil }
            range = visible
        } else {
            let first = max(page.visibleRange.start, max(page.observation.requestedVisible.start,
                page.observation.capturedRange.start))
            let last = min(page.visibleRange.end, min(page.observation.requestedVisible.end,
                page.observation.capturedRange.end))
            guard let visible = try? AtlasObservedByteRange(start: first, end: last) else { return nil }
            range = visible
        }
        return try? .init(input: authority.input, page: page, range: range)
    }

    func canCompareFrozen(_ source: AtlasObservedReaderComparisonInput.Source, domain: UUID) -> Bool {
        guard canCompareObservedPassages, transport.domain == domain,
              let session, let authority, let info else { return false }
        return session.handle == source.observation.identity.owner
            && info.identity == source.observation.identity && authority.input == source.input
    }

    /// Reserve both owners without clearing their accepted Find, selection or
    /// navigation state. The original sessions and grants survive cancellation
    /// and close until the pair operation has drained. Refinement may use an
    /// older retained observation; the host explicitly refuses an evicted one.
    func compareObservedPassages(_ input: AtlasObservedReaderComparisonInput,
        with after: AtlasObservedReaderModel, limits: AtlasObservedReaderComparisonLimits) async throws
        -> AtlasObservedReaderComparisonReport {
        try Task.checkCancellation()
        try limits.validate()
        guard self !== after, canCompareFrozen(input.before, domain: input.domain),
              after.canCompareFrozen(input.after, domain: input.domain),
              let original = session, let other = after.session,
              let compare = transport.compareRanges else { throw AtlasObservedReaderError.unavailable }
        lastComparisonGeneration += 1
        let request = AtlasObservedReaderComparisonRequest(input: input,
            generation: lastComparisonGeneration, limits: limits)
        let ticket = UUID(), cancellation = AtlasSearchCancellation()
        comparisonOperation = ticket; comparisonCancellation = cancellation; comparing = true
        after.comparisonOperation = ticket; after.comparisonCancellation = cancellation; after.comparing = true
        defer {
            finishObservedComparison(ticket)
            after.finishObservedComparison(ticket)
        }
        let result = try await withTaskCancellationHandler(operation: {
            try await io.perform(cancellation: cancellation, keepingAlive: [original, other]) {
                try AtlasObservedReaderComparisonReport.decode(compare(request), request: request)
            }
        }, onCancel: { cancellation.cancel(); original.cancel(); other.cancel() })
        guard !Task.isCancelled, !cancellation.isCanceled, !closed, !after.closed,
              session === original, after.session === other,
              comparisonOperation == ticket, after.comparisonOperation == ticket else {
            throw AtlasObservedReaderError.canceled
        }
        return result
    }

    private func finishObservedComparison(_ ticket: UUID) {
        guard comparisonOperation == ticket else { return }
        comparisonOperation = nil; comparisonCancellation = nil; comparing = false
        if !closed { startTextSelectionWork() }
    }

    func freshExportTarget() -> AtlasObservedReaderExportTarget? {
        guard !busy, !exporting && !comparing, !closed, !resolvingTextSelection,
              let authority, let session, let info, let page,
              info.identity.owner == session.handle, page.observation.identity == info.identity,
              transport.domain != nil else { return nil }
        let start, end: UInt64
        let origin: AtlasObservedReaderExportTarget.Origin
        if let selected = currentByteSelection {
            start = selected.start; end = selected.end; origin = .byteSelection(selected.id)
        } else if let selected = selectionForRetention {
            start = selected.originalRange.start; end = selected.originalRange.end
            origin = .textSelection(selected.id)
        } else {
            guard !hasTextSelectionIntent else { return nil }
            start = page.byteWindow?.start ?? page.visibleRange.start
            end = page.byteWindow?.end ?? page.visibleRange.end
            origin = .range
        }
        return try? .init(identity: info.identity, authority: authority.identity, navigation: navigation,
            origin: origin, start: start, end: end,
            observedLengthHint: page.observation.finalObservedLength ?? page.observation.observedLength)
    }

    func acceptsFreshExport(_ target: AtlasObservedReaderExportTarget) -> Bool {
        guard !busy, !exporting && !comparing, !closed, !resolvingTextSelection,
              let session, let authority, let info, let page,
              target.navigation == navigation, target.identity == info.identity,
              target.identity.owner == session.handle, target.authority == authority.identity,
              page.observation.identity == target.identity, transport.domain != nil else { return false }
        switch target.origin {
        case .range: return true
        case .byteSelection(let id):
            guard let selected = currentByteSelection else { return false }
            return selected.id == id && selected.start == target.start && selected.end == target.end
        case .textSelection(let id):
            guard let selected = selectionForRetention else { return false }
            return selected.id == id && selected.originalRange.start == target.start
                && selected.originalRange.end == target.end
        }
    }

    func beginFreshExport(_ target: AtlasObservedReaderExportTarget, registryDomain: UUID,
                          cancellation: AtlasSearchCancellation) -> AtlasObservedReaderExportSource? {
        guard acceptsFreshExport(target), transport.domain == registryDomain, let session else { return nil }
        cancelWork()
        let ticket = UUID()
        exportOperation = ticket; exportCancellation = cancellation; exporting = true
        notice = "Exporting a new observation of original bytes. Reader navigation resumes when the writer finishes."
        return .init(handle: session.handle, registryDomain: registryDomain, lifetime: session,
            finish: { [weak self] in
                guard let self, self.exportOperation == ticket else { return }
                self.exportOperation = nil; self.exportCancellation = nil; self.exporting = false
                if !self.closed {
                    self.notice = "Export finished. Its separate receipt describes the bytes written; the displayed observation is unchanged."
                    self.startTextSelectionWork()
                }
            })
    }
    var currentByteSelection: AtlasObservedReaderByteSelection? {
        guard let selected = byteSelection, let page, let window = page.byteWindow,
              selected.navigation == navigation, selected.observation == page.observation,
              selected.start < selected.end, selected.start >= window.start,
              selected.end <= window.end else { return nil }
        return selected
    }

    /// Selection and copying use only the admitted byte witness. Delayed
    /// callbacks cannot borrow a later observation at the same byte offsets.
    @discardableResult func selectOriginalBytes(start: UInt64, end: UInt64,
        navigation: UUID, observation: AtlasObservedReaderObservation) -> Bool {
        guard canCopy, self.navigation == navigation, let page,
              page.observation == observation, let window = page.byteWindow,
              start < end, start >= window.start, end <= window.end else { return false }
        clearTextSelection()
        byteSelection = .init(navigation: navigation, observation: observation, start: start, end: end)
        return true
    }
    func clearOriginalByteSelection() {
        guard !busy, !exporting && !comparing else { return }
        byteSelection = nil
    }
    func selectedOriginalHex(selectionID: UUID) -> String? {
        guard canCopy, let selected = currentByteSelection, selected.id == selectionID,
              let window = page?.byteWindow else { return nil }
        return window.sliceHex(start: selected.start, end: selected.end)
    }

    var canCopySelection: Bool {
        guard !closed, !busy, !exporting && !comparing, let selection = textSelection, let page,
              let intent = textSelectionIntent else { return false }
        return source === intent.source && navigation == intent.navigation
            && page.observation == selection.observation && page.visibleRange == selection.visibleRange
            && intent.range == selection.nativeRange
    }
    /// Menu actions carry the resolved selection ID, so a delayed click cannot
    /// borrow a new observation, a newer drag selection or a replacement owner.
    private var searchableSelection: AtlasObservedReaderSelection? {
        guard canCopySelection, !resolvingTextSelection,
              let selection = textSelection, let intent = textSelectionIntent,
              let page, let session, let authority,
              page.observation == intent.page.observation,
              page.visibleRange == intent.page.visibleRange,
              selection.observation.identity.owner == session.handle,
              selection.observation.identity.path == authority.input.absolutePath else { return nil }
        return selection
    }
    var retentionDomain: UUID? { transport.domain }
    var selectionForRetention: AtlasObservedReaderSelection? { searchableSelection }
    /// Raw retention has its own authority. It may include bytes omitted by
    /// decoding, so it must never borrow a native text-selection receipt.
    var byteSelectionForRetention: AtlasObservedReaderByteSelection? {
        guard canCopy, let selected = currentByteSelection, let page, let session, let authority,
              selected.end - selected.start <= AtlasByteWindow.maximumBytes,
              selected.observation.identity.owner == session.handle,
              selected.observation.identity.path == authority.input.absolutePath,
              page.observation == selected.observation else { return nil }
        return selected
    }

    /// Transfer one already resolved observation through its original worker.
    /// The descriptor and file grant survive close/cancel until the foreign
    /// call drains. A receiver with effects must reconcile a lost delivery.
    func withRetainedObservation<Value: Sendable>(selectionID: UUID,
        observation: AtlasObservedReaderObservation, originalBytes: Bool = false,
        _ work: @escaping @Sendable (UInt64) throws -> Value) async throws -> Value {
        if originalBytes {
            return try await withRetainedByteObservation(selectionID: selectionID, observation: observation, work)
        }
        try Task.checkCancellation()
        guard let selected = searchableSelection, selected.id == selectionID,
              selected.observation == observation, let original = session else {
            throw AtlasObservedReaderError.unavailable
        }
        let (ticket, cancellation) = begin("Keeping the selected observed passage…")
        do {
            let value = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: cancellation, keepingAlive: [original]) {
                    try work(original.handle)
                }
            }, onCancel: { cancellation.cancel(); original.cancel() })
            guard accepts(ticket, cancellation), session === original,
                  page?.observation == observation else { throw AtlasObservedReaderError.canceled }
            finish(ticket)
            notice = "The reading desk is checking the retained passage. The rest of this file remains unobserved."
            return value
        } catch {
            fail(error, ticket: ticket)
            throw error
        }
    }

    /// Lease the exact raw selection's original owner across a foreign import.
    /// The receiver may have committed even when navigation or cancellation
    /// suppresses delivery, so its attempt must be reconciled before retry.
    func withRetainedByteObservation<Value: Sendable>(selectionID: UUID,
        observation: AtlasObservedReaderObservation,
        _ work: @escaping @Sendable (UInt64) throws -> Value) async throws -> Value {
        try Task.checkCancellation()
        guard let selected = byteSelectionForRetention, selected.id == selectionID,
              selected.observation == observation, let original = session else {
            throw AtlasObservedReaderError.unavailable
        }
        let (ticket, cancellation) = begin("Keeping the selected original bytes…")
        do {
            let value = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: cancellation, keepingAlive: [original]) {
                    try work(original.handle)
                }
            }, onCancel: { cancellation.cancel(); original.cancel() })
            guard accepts(ticket, cancellation), session === original,
                  currentByteSelection == selected, navigation == selected.navigation,
                  page?.observation == observation else { throw AtlasObservedReaderError.canceled }
            finish(ticket)
            notice = "The reading desk is checking the retained original bytes. Other ranges remain unknown."
            return value
        } catch {
            fail(error, ticket: ticket)
            throw error
        }
    }
    private func selectedFindRequest(_ mode: AtlasObservedReaderSearchMode,
        selectionID: UUID? = nil) -> AtlasObservedReaderSearchRequest? {
        if mode == .hexBytes {
            guard canCopy, supportsRawByteSearch, lastSearchGeneration < UInt64.max,
                  let selected = currentByteSelection, selectionID == nil || selected.id == selectionID,
                  selected.end - selected.start <= UInt64(AtlasObservedReaderSearchLimits.rawNeedleBytes),
                  let hex = selectedOriginalHex(selectionID: selected.id) else { return nil }
            return try? .init(generation: lastSearchGeneration + 1, needle: hex,
                encoding: selected.observation.request.encoding, maximumScanBytes: searchScanBytes,
                countAllMatches: countAllSearchMatches, caseSensitive: true, mode: .hexBytes)
        }
        guard mode == .text || mode == .occurrences, transport.search != nil,
              lastSearchGeneration < UInt64.max, let selection = searchableSelection,
              selectionID == nil || selection.id == selectionID,
              let text = selection.searchText(maximumUTF8Bytes: mode == .occurrences
                ? 1024 : AtlasObservedReaderSearchLimits.needleBytes) else { return nil }
        // Search the opened object using the decoding that established this
        // spelling, even if the encoding control was edited after observation.
        return try? .init(generation: lastSearchGeneration + 1, needle: text,
            encoding: selection.observation.request.encoding, maximumScanBytes: searchScanBytes,
            countAllMatches: countAllSearchMatches, caseSensitive: true, mode: mode)
    }
    var canFindSelectedBytes: Bool { selectedFindRequest(.hexBytes) != nil }
    @discardableResult func findSelectedBytes(selectionID: UUID) -> Bool {
        findSelection(.hexBytes, selectionID: selectionID)
    }
    var canFindSelectedText: Bool { selectedFindRequest(.text) != nil }
    var canFindSelectedOccurrences: Bool { selectedFindRequest(.occurrences) != nil }

    func selectionQuery(_ mode: AtlasSearchMode, selectionID: UUID) -> AtlasObservedReaderSelectionQuery? {
        guard let selection = searchableSelection, selection.id == selectionID,
              let authority else { return nil }
        return try? .init(selection: selection, authority: authority.identity, mode: mode)
    }
    @discardableResult func findSelectedText(selectionID: UUID) -> Bool {
        findSelection(.text, selectionID: selectionID)
    }
    @discardableResult func findSelectedOccurrences(selectionID: UUID) -> Bool {
        findSelection(.occurrences, selectionID: selectionID)
    }
    private func findSelection(_ mode: AtlasObservedReaderSearchMode, selectionID: UUID) -> Bool {
        guard let request = selectedFindRequest(mode, selectionID: selectionID) else { return false }
        // Freeze the verified spelling before changing controls, which may
        // revoke prior Find and selection receipts. Identifier grammar stays
        // with the shared search engine, exactly as in the complete reader.
        searchMode = request.mode
        searchCaseSensitive = true
        encoding = request.encoding
        searchText = request.needle
        find()
        return true
    }

    var effectiveSearchCaseSensitive: Bool { searchMode == .hexBytes || searchMode == .regex || searchCaseSensitive }
    var supportsRawByteSearch: Bool { transport.search?.findBytesPage != nil }
    var supportsRegexSearch: Bool { transport.search?.findRegexPage != nil }
    var effectiveSearchCountAllMatches: Bool { searchMode == .expression || countAllSearchMatches }
    var canSearch: Bool {
        !closed && !exporting && !comparing && session != nil && transport.search != nil && lastSearchGeneration < UInt64.max
            && (searchMode != .hexBytes || supportsRawByteSearch)
            && (searchMode != .regex || supportsRegexSearch)
            && (try? AtlasObservedReaderSearchRequest(generation: 1, needle: searchText,
                encoding: encoding, maximumScanBytes: searchScanBytes,
                countAllMatches: effectiveSearchCountAllMatches, caseSensitive: effectiveSearchCaseSensitive, mode: searchMode,
                maximumRegexWork: searchRegexWork)) != nil
    }
    var canSelectSearchHit: Bool {
        searchAuthorized && !closed && !busy && !exporting && !comparing && session != nil && !(searchReport?.hits.isEmpty ?? true)
    }
    private var selectedSearchIndex: UInt64? {
        guard let report = searchReport, let witness = selectedSearchWitness,
              report.admits(witness.target) else { return nil }
        return witness.target.hit.index
    }
    var canNextSearchHit: Bool {
        guard canSelectSearchHit, let report = searchReport else { return false }
        return report.containsCompleteMatchInventory
            || (selectedSearchIndex.map { $0 + 1 < UInt64(report.hits.count) } ?? true)
            || canNextSearchPage
    }
    var canPreviousSearchHit: Bool {
        guard let report = searchReport else { return false }
        if canSelectSearchHit,
           report.containsCompleteMatchInventory || (selectedSearchIndex.map { $0 > 0 } ?? true) { return true }
        return report.matchesSeen > 0 && canPreviousSearchPage
    }
    var supportsSearchPages: Bool {
        switch searchMode {
        case .hexBytes: supportsRawByteSearch
        case .regex: supportsRegexSearch
        default: transport.search?.findPage != nil
        }
    }
    var canPreviousSearchPage: Bool {
        canSearch && searchAuthorized && !busy && supportsSearchPages && (searchReport?.request.pageStartAfter ?? 0) > 0
    }
    var canNextSearchPage: Bool {
        guard canSearch, searchAuthorized, !busy, supportsSearchPages,
              let report = searchReport, report.pageHasMoreMatches, !report.hits.isEmpty else { return false }
        return !report.request.pageStartAfter.addingReportingOverflow(UInt64(report.hits.count)).overflow
    }
    var canReadSearchContext: Bool { canSelectSearchHit && selectedSearchWitness != nil }
    var canGoToVerifiedMatch: Bool { canReadSearchContext && transport.search?.observeHit != nil }
    var canOpenSearchExcerpt: Bool {
        guard canCopySearchWitness, let witness = selectedSearchWitness, let context = witness.context,
              transport.search?.openExcerpt != nil else { return false }
        return witness.mode == .hexBytes || context.textRange != nil
    }
    var canCopySearchWitness: Bool { canSelectSearchHit && selectedSearchIndex != nil }
    func retainedSearchContextCopy(hex: Bool) -> String? {
        guard canCopySearchWitness, let context = selectedSearchWitness?.context else { return nil }
        return hex ? context.originalHex : context.displayText
    }
    var searchCoverage: String? {
        guard let searchReport else { return nil }
        return (searchAuthorized ? "" : "Previous Find results are read-only. Run Find again before navigating them. ") + searchReport.coverage
    }
    var verifiedPageNotice: String? {
        guard let hit = page?.findHit else { return nil }
        if hit.isCapturedExcerpt {
            return "Captured excerpt from Find observation \(hit.searchObservation), occurrence \(hit.occurrence). The match and surrounding bytes belong to that search; no current file bytes were read."
        }
        let predicateNotice = hit.regex != nil
            ? " Only the matched bytes were verified in this page. Regex anchors and surrounding conditions belong to the original search observation; run Find again to evaluate the pattern on current bytes."
            : hit.expression == nil ? ""
            : " Only primary literal bytes were verified in this page. Other expression predicates belong to the original search observation."
        let retainedLabel = hit.regex == nil ? "Verified match retained" : "Verified match bytes retained"
        guard let report = searchReport, hit.generation == report.request.generation,
              hit.searchObservation == report.observation else {
            return retainedLabel + " from an earlier Find." + predicateNotice
        }
        guard selectedSearchWitness?.target.hit.index == hit.index else {
            return retainedLabel + " from another result of this Find." + predicateNotice
        }
        return predicateNotice.isEmpty ? nil : predicateNotice
    }

    var coverage: String {
        var message = "Each range is a separate observation of the opened file object, not an immutable whole-file snapshot. Other bytes remain unknown."
        if let page {
            let observation = page.observation
            if let captured = observation.retainedSearchContext {
                message += " This page copies bytes retained by Find observation \(captured.searchObservation). Its new page identity does not represent a new source read."
            } else if page.lineNavigation == nil && observation.consistency != "unchanged-metadata-not-atomic" {
                message += " The file changed, ended early, or its final metadata was unavailable during this observation (\(observation.consistency))."
            }
            if page.hasReplacements { message += " Decoded text contains replacements; original hex preserves the observed bytes." }
            if page.boundariesAdjusted { message += " Visible boundaries were adjusted for source scalars or CRLF." }
        }
        if page?.isByteOnly == true {
            message += " This byte-only page grants exact original-byte selection without Unicode or physical-line coordinates."
        } else if page?.lineNavigation != nil {
            message += " Physical line labels and retained bytes came from the same bounded prefix scan. Matching before/after metadata does not make the scan atomic."
        } else { message += " Layout and line labels are local to this range." }
        return message + " Back/Forward and original-byte copy use retained observations without rereading. Reopen current file explicitly follows pathname replacement."
    }

    /// Dragging retains only a small native descriptor. One draining task and
    /// one newest descriptor share the reader's bounded worker; selection never
    /// starts filesystem work or cancels a foreground navigation.
    func updateTextSelection(source: AtlasSource, navigation: UUID, range: NSRange?) {
        guard !exporting && !comparing else { return }
        guard self.source === source, self.navigation == navigation, let page else { return }
        guard let range, range.length != 0 else { clearTextSelection(); return }
        byteSelection = nil
        if let intent = textSelectionIntent, intent.source === source,
           intent.navigation == navigation, intent.range == range,
           textSelection != nil || resolvingTextSelection { return }
        let intent = TextSelectionIntent(id: UUID(), source: source, navigation: navigation,
            page: page, range: range)
        textSelectionIntent = intent; hasTextSelectionIntent = true; textSelection = nil
        textSelectionFlag?.cancel()
        guard transport.resolveSelection != nil else {
            pendingTextSelection = nil; resolvingTextSelection = false
            textSelectionNotice = "Exact selected-source actions are unavailable for this connection."
            return
        }
        pendingTextSelection = intent; resolvingTextSelection = true
        textSelectionNotice = busy ? "Selection waits for the reader operation to finish."
            : "Resolving the selection against retained observed bytes…"
        startTextSelectionWork()
    }

    func retryTextSelection() {
        guard let intent = textSelectionIntent, self.source === intent.source,
              navigation == intent.navigation, !busy, !closed, !exporting && !comparing else { return }
        textSelectionIntent = nil
        updateTextSelection(source: intent.source, navigation: intent.navigation, range: intent.range)
    }

    private func suspendTextSelection() {
        guard let intent = textSelectionIntent else { return }
        textSelection = nil; pendingTextSelection = intent; resolvingTextSelection = true
        textSelectionNotice = "Resolving the displayed selection after the reader operation…"
        textSelectionFlag?.cancel(); textSelectionTask?.cancel()
    }

    private func clearTextSelection() {
        textSelectionIntent = nil; pendingTextSelection = nil; textSelection = nil
        hasTextSelectionIntent = false; resolvingTextSelection = false; textSelectionNotice = ""
        textSelectionFlag?.cancel(); textSelectionTask?.cancel()
    }

    private func startTextSelectionWork() {
        guard textSelectionTask == nil, pendingTextSelection != nil, !busy, !closed, !exporting && !comparing else { return }
        textSelectionWorkerActive = true
        textSelectionTask = Task {
            defer {
                textSelectionTask = nil; textSelectionFlag = nil
                textSelectionWorkerActive = false
                startTextSelectionWork()
            }
            while !Task.isCancelled, !busy, !closed, !exporting && !comparing, let intent = pendingTextSelection {
                pendingTextSelection = nil
                guard textSelectionIntent?.id == intent.id, self.source === intent.source,
                      navigation == intent.navigation, let session, let input = authority?.input,
                      let resolve = session.transport.resolveSelection else { continue }
                let cancellation = AtlasSearchCancellation(); textSelectionFlag = cancellation
                let selectedPage = intent.page, nativeRange = intent.range
                do {
                    let resolved = try await io.perform(cancellation: cancellation, keepingAlive: [session]) {
                        let request = try AtlasObservedReaderSelectionRequest(page: selectedPage, nativeRange: nativeRange)
                        guard !cancellation.isCanceled else { throw AtlasObservedReaderError.canceled }
                        return try AtlasObservedReaderSelection.decode(
                            resolve(session.handle, selectedPage.observation.id, request.utf8Start, request.utf8End),
                            input: input, request: request)
                    }
                    guard !Task.isCancelled, !cancellation.isCanceled, !busy, !closed, !exporting && !comparing,
                          textSelectionIntent?.id == intent.id, self.session === session,
                          self.source === intent.source, navigation == intent.navigation,
                          page?.observation == intent.page.observation,
                          page?.visibleRange == intent.page.visibleRange else { continue }
                    textSelection = resolved; resolvingTextSelection = false
                    textSelectionNotice = resolved.summary
                } catch {
                    guard !Task.isCancelled, !busy, !closed, !exporting && !comparing, textSelectionIntent?.id == intent.id,
                          self.source === intent.source, navigation == intent.navigation else { continue }
                    textSelection = nil; resolvingTextSelection = false
                    textSelectionNotice = "The selected range could not be resolved exactly. Retry a complete character range. "
                        + message(error)
                }
            }
        }
    }

    func open(_ source: AtlasObservedReaderSource, at location: (line: UInt64, column: UInt64)? = nil, offset: UInt64? = nil) {
        guard !exporting && !comparing else { return }
        close()
        authority = source; closed = false
        if let location {
            lineInput = String(location.line); columnInput = String(location.column)
            columnKind = .unicodeScalar
        }
        startOpen(seeking: location == nil ? nil : (try? positionRequest()), offset: offset ?? 0)
    }

    /// Initialize a fresh file-only range reader transactionally for native
    /// intake. It cannot replace an accepted model or borrow a project scope.
    func openSelectedFile(_ source: AtlasObservedReaderSource) async throws {
        try Task.checkCancellation()
        guard source.input.route == .selectedFile, authority == nil,
              session == nil, pendingSession == nil, page == nil, !busy, !exporting && !comparing else {
            throw AtlasObservedReaderError.invalidInput
        }
        authority = source; closed = false
        do { try await performOpen(prepareOpen()) }
        catch { close(); throw error }
    }

    private struct Opening {
        let candidate: AtlasObservedReaderSession
        let input: AtlasObservedReaderInput
        let request: AtlasObservedReaderRequest
        let currentMatch: AtlasObservedReaderExternalMatch?
        let ticket: UUID
        let flag: AtlasSearchCancellation
    }

    /// Opening a new descriptor is an explicit action. Keep the old descriptor,
    /// observation and history until the candidate's first range validates.
    func reopenCurrentFile() { startOpen(seeking: nil) }

    private func startOpen(seeking position: AtlasObservedReaderPositionRequest?, offset: UInt64 = 0) {
        guard canReopen else { return }
        let opening: Opening
        do { opening = try prepareOpen(offset: offset) }
        catch { notice = message(error); return }
        task = Task {
            do {
                try await performOpen(opening)
                // Keep the first range available while resolving Quick Open's
                // location. A failed scan can be retried on the same descriptor.
                guard let position, session === opening.candidate,
                      operation == opening.ticket, (try? positionRequest()) == position else { return }
                guard supportsPosition else {
                    notice = "Opened the first range. This reader cannot navigate to the requested location."
                    return
                }
                if let page, page.visibleRange.start == 0 {
                    if page.originalHex.hasPrefix("fffe") { encoding = .utf16le }
                    else if page.originalHex.hasPrefix("feff") { encoding = .utf16be }
                }
                observePositionInput()
            } catch {} // performOpen preserves the accepted reader and reports failure.
        }
    }

    private func prepareOpen(offset: UInt64 = 0) throws -> Opening {
        guard canReopen, let authority else { throw AtlasObservedReaderError.unavailable }
        revokeSearch()
        let request: AtlasObservedReaderRequest
        if let match = authority.currentMatch {
            guard match.input == authority.input else { throw AtlasObservedReaderError.invalidInput }
            request = try match.request(); encoding = match.encoding
        } else { request = try AtlasObservedReaderRequest(offset: offset, bytes: pageBytes, encoding: encoding) }
        let candidate = try AtlasObservedReaderSession(transport: transport, access: authority.access)
        let (ticket, flag) = begin("Opening the current pathname and observing bytes from offset \(request.offset)…")
        pendingSession = candidate
        return Opening(candidate: candidate, input: authority.input, request: request,
            currentMatch: authority.currentMatch, ticket: ticket, flag: flag)
    }

    private func performOpen(_ opening: Opening) async throws {
        let candidate = opening.candidate, input = opening.input, request = opening.request
        let currentMatch = opening.currentMatch, ticket = opening.ticket, flag = opening.flag
        do {
            let accepted = try await io.perform(cancellation: flag, keepingAlive: [candidate]) {
                let info = try AtlasObservedReaderInfo.decode(
                    candidate.transport.open(candidate.handle, input, flag), handle: candidate.handle, input: input, initial: true)
                guard !flag.isCanceled else { throw AtlasObservedReaderError.canceled }
                let page = try AtlasObservedReaderPage.decode(
                    candidate.transport.window(candidate.handle, request, flag), handle: candidate.handle,
                    input: input, request: request)
                return (info, page, currentMatch?.verify(context: page))
            }
            guard accepts(ticket, flag), pendingSession === candidate else { throw AtlasObservedReaderError.canceled }
            session = candidate; pendingSession = nil; info = accepted.0
            history = []; historyIndex = 0; latestObservation = 0
            install(accepted.1, append: true)
            externalContext = accepted.2
            if let verification = accepted.2 { searchSelection = verification.selection }
            finish(ticket)
            notice = accepted.2.map { "Opened the current pathname as a new observation. " + $0.message }
                ?? "Opened a new file descriptor and retained observation \(accepted.1.observation.id). No whole-file capture was created."
        } catch {
            fail(error, ticket: ticket)
            throw error
        }
    }

    func observeInput() {
        guard let offset = UInt64(offsetInput), String(offset) == offsetInput else {
            notice = AtlasObservedReaderError.invalidInput.message; return
        }
        observe(offset: offset)
    }
    func previousBytePage() {
        guard canPreviousBytePage, let start = page?.byteWindow?.start else { return }
        offsetInput = String(start > pageBytes ? start - pageBytes : 0)
        observeInput()
    }
    func nextBytePage() {
        guard canNextBytePage, let offset = page?.byteWindow?.nextOffset else { return }
        offsetInput = String(offset)
        observeInput()
    }

    func previousRange() {
        guard canPrevious, let page else { return }
        observe(offset: page.visibleRange.start > pageBytes ? page.visibleRange.start - pageBytes : 0)
    }
    func nextRange() {
        guard canNext, let next = page?.nextOffset else { return }
        observe(offset: next)
    }
    private func pageTurnRequest(_ direction: AtlasSourcePageTurn) -> AtlasObservedReaderRequest? {
        guard canContinuePaging, let page else { return nil }
        let offset: UInt64
        switch direction {
        case .previous:
            // A decoded page can start after a BOM or a partial scalar. Only
            // its original request establishes that an earlier page exists.
            let start = page.observation.request.offset
            guard start > 0 else { return nil }
            offset = start > pageBytes ? start - pageBytes : 0
        case .next:
            guard let next = page.nextOffset, next > page.observation.request.offset else { return nil }
            offset = next
        }
        return try? .init(offset: offset, bytes: pageBytes, encoding: encoding)
    }

    /// An accepted edge gesture makes one new observation on this opened file.
    /// It cannot interrupt Find, export, selection resolution or a newer page.
    /// Back/Forward retain each observation's own bytes and provenance.
    @discardableResult
    func turnPage(_ direction: AtlasSourcePageTurn, source: AtlasSource, navigation: UUID) -> Bool {
        guard self.source === source, self.navigation == navigation,
              let request = pageTurnRequest(direction) else { return false }
        observe(request, pageTurn: direction)
        return true
    }
    func observeAgain() {
        guard let page else { return }
        if page.isTail {
            pageBytes = page.observation.request.bytes; encoding = page.observation.request.encoding
            observeTail()
        } else if let position = page.positionNavigation {
            lineInput = String(position.line); columnInput = String(position.column); columnKind = position.kind
            lineScanBytes = position.maximumScanBytes; pageBytes = position.maximumSelectedBytes
            encoding = page.observation.request.encoding
            observePositionInput()
        } else if let lines = page.lineNavigation {
            lineInput = String(lines.requestedFirstLine); lineCountInput = String(lines.requestedLines)
            lineScanBytes = lines.maximumScanBytes; pageBytes = lines.maximumSelectedBytes
            encoding = page.observation.request.encoding
            observeLineInput()
        } else { observe(offset: page.observation.request.offset) }
    }

    private func lineRequest() throws -> AtlasObservedReaderLineRequest {
        guard let first = UInt64(lineInput), String(first) == lineInput,
              let count = UInt64(lineCountInput), String(count) == lineCountInput else {
            throw AtlasObservedReaderError.invalidInput
        }
        return try .init(firstLine: first, lines: count, maximumSelectedBytes: pageBytes,
            maximumScanBytes: lineScanBytes, encoding: encoding)
    }

    private func positionRequest() throws -> AtlasObservedReaderPositionRequest {
        guard let line = UInt64(lineInput), String(line) == lineInput,
              let column = UInt64(columnInput), String(column) == columnInput else {
            throw AtlasObservedReaderError.invalidInput
        }
        return try .init(line: line, column: column, kind: columnKind, maximumSelectedBytes: pageBytes,
            maximumScanBytes: lineScanBytes, encoding: encoding)
    }

    /// A point can be reached inside a line larger than the retained window.
    /// The scan retains its own context; it never resolves against one read
    /// and opens a different current range to pretend they share provenance.
    func observePositionInput() {
        guard canObserve, let session, let input = authority?.input,
              let readPosition = session.transport.position else { return }
        let request: AtlasObservedReaderPositionRequest
        do { request = try positionRequest() }
        catch { notice = "Enter a one-based line and column, with a valid range and scan allowance."; return }
        let (ticket, flag) = begin("Finding line \(request.line), column \(request.column) within a \(request.maximumScanBytes)-byte scan of the opened file…")
        lineOperation = true
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderPage.decode(readPosition(session.handle, request, flag),
                        handle: session.handle, input: input, position: request)
                }
                guard accepts(ticket, flag), self.session === session,
                      (try? self.positionRequest()) == request else { return }
                guard page.observation.id > latestObservation, let position = page.positionNavigation else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                install(page, append: true); finish(ticket)
                notice = "Retained line \(position.line), column \(position.column) (\(position.kind.label)) at original byte \(position.originalOffset). The same scan read \(position.payloadBytesRead) bytes."
                if page.positionSelection == nil {
                    notice += " The exact logical point is retained; a native caret is unavailable inside a composed character or replacement-decoded text."
                }
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Resolve and retain complete physical lines from one forward scan of the
    /// existing descriptor. The host does not reread the discovered byte range.
    /// Every request field is frozen and rechecked before native publication.
    func observeLineInput() {
        guard canObserve, let session, let input = authority?.input,
              let readLines = session.transport.lines else { return }
        let request: AtlasObservedReaderLineRequest
        do { request = try lineRequest() }
        catch { notice = "Enter a one-based line and 1–4096 lines, with a valid range and scan allowance."; return }
        let (ticket, flag) = begin("Finding line \(request.firstLine) within a \(request.maximumScanBytes)-byte scan of the opened file…")
        lineOperation = true
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderPage.decode(readLines(session.handle, request, flag),
                        handle: session.handle, input: input, lines: request)
                }
                guard accepts(ticket, flag), self.session === session,
                      (try? self.lineRequest()) == request else { return }
                guard page.observation.id > latestObservation, let lines = page.lineNavigation else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                install(page, append: true); finish(ticket)
                notice = "Retained physical lines \(lines.firstLine)–\(lines.lastLine) in observation \(page.observation.id). The same scan read \(lines.payloadBytesRead) bytes; earlier observations keep their original bytes."
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Latest requested window wins; one active operation and one waiting
    /// request are bounded by AtlasProjectIO. Failed/canceled reads never clear
    /// a valid page or automatically repeat I/O under an old observation ID.
    func observe(offset: UInt64) {
        let request: AtlasObservedReaderRequest
        do { request = try AtlasObservedReaderRequest(offset: offset, bytes: pageBytes, encoding: encoding) }
        catch { notice = AtlasObservedReaderError.invalidInput.message; return }
        observe(request)
    }

    private func observe(_ request: AtlasObservedReaderRequest, pageTurn: AtlasSourcePageTurn? = nil) {
        readWindow("Reading a new bounded observation at byte \(request.offset)…", pageTurn: pageTurn) { session, input, flag in
            try AtlasObservedReaderPage.decode(session.transport.window(session.handle, request, flag),
                handle: session.handle, input: input, request: request)
        }
    }

    func observeTail() {
        guard canReadTail, let tail = transport.tail else { return }
        let request: AtlasObservedReaderTailRequest
        do { request = try AtlasObservedReaderTailRequest(bytes: pageBytes, encoding: encoding) }
        catch { notice = AtlasObservedReaderError.invalidInput.message; return }
        readWindow("Reading the end of the opened file…") { session, input, flag in
            try AtlasObservedReaderPage.decode(tail(session.handle, request, flag),
                handle: session.handle, input: input, tail: request)
        }
    }

    private func readWindow(_ progress: String, pageTurn: AtlasSourcePageTurn? = nil, load: @escaping @Sendable
        (AtlasObservedReaderSession, AtlasObservedReaderInput, AtlasSearchCancellation) throws -> AtlasObservedReaderPage) {
        guard canObserve, let session, let input = authority?.input else { return }
        let previous = page, previousSource = source, previousNavigation = navigation
        let (ticket, flag) = begin(progress)
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try load(session, input, flag)
                }
                guard accepts(ticket, flag), self.session === session else { return }
                // Spent/canceled IDs may leave gaps, but an accepted new read
                // cannot impersonate an earlier observation in this handle.
                guard page.observation.id > latestObservation else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                if pageTurn != nil {
                    guard let previous, self.page?.observation == previous.observation,
                          self.source === previousSource, navigation == previousNavigation,
                          page.observation.identity == previous.observation.identity else {
                        throw AtlasObservedReaderError.invalidResponse
                    }
                }
                install(page, append: true, pageTurn: pageTurn); finish(ticket)
                notice = "Retained observation \(page.observation.id) from the opened file. Earlier observations keep their original bytes."
            } catch { fail(error, ticket: ticket) }
        }
    }

    func back() { if canBack { restore(historyIndex - 1) } }
    func forward() { if canForward { restore(historyIndex + 1) } }
    private func restore(_ index: Int) {
        guard !exporting && !comparing, history.indices.contains(index), let session, let input = authority?.input else { return }
        let expected = history[index]
        let (ticket, flag) = begin("Restoring the retained observation without reading the file…")
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderPage.decode(session.transport.retained(session.handle, expected.observation.id),
                        handle: session.handle, input: input, retained: expected)
                }
                guard accepts(ticket, flag), self.session === session else { return }
                historyIndex = index; install(page, append: false); finish(ticket)
                notice = "Restored observation \(page.observation.id) without reading any source bytes."
            } catch { fail(error, ticket: ticket) }
        }
    }

    func copyOriginalHex() async -> String? {
        guard canCopy, let session, let input = authority?.input, let page else { return nil }
        if page.isByteOnly { return page.byteWindow?.originalHex }
        let (ticket, flag) = begin("Copying original bytes from this retained observation…")
        do {
            let copied = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                try AtlasObservedReaderCopy.decode(session.transport.copy(session.handle, page.observation.id,
                    page.visibleRange.start, page.visibleRange.end), handle: session.handle, input: input, page: page)
            }
            guard accepts(ticket, flag), self.session === session,
                  self.page?.observation == page.observation else { return nil }
            finish(ticket)
            notice = "Original bytes verified against retained observation \(page.observation.id); no source reread."
            return copied.originalHex
        } catch { fail(error, ticket: ticket); return nil }
    }

    /// Find shares the same owner, grant and one-active/one-pending queue as
    /// range reads. A failed same-query replacement preserves its old receipt;
    /// editing any query input revokes the receipt before another call begins.
    func find() { runSearch(pageStartAfter: 0, rescan: false) }

    /// Result pages are explicit fresh scans of the current opened object.
    /// Nothing from the old scan is merged or relabeled as retained continuity.
    private enum PageDirection { case previous, next }
    private enum PageSelection { case first, last, occurrence(UInt64) }
    func nextSearchPage() { turnSearchPage(.next, selectMatch: false) }
    func previousSearchPage() { turnSearchPage(.previous, selectMatch: false) }
    private func turnSearchPage(_ direction: PageDirection, selectMatch: Bool) {
        guard let report = searchReport else { return }
        let start = report.request.pageStartAfter, offset: UInt64
        switch direction {
        case .next:
            guard canNextSearchPage else { return }
            offset = start + UInt64(report.hits.count) // Overflow checked by canNextSearchPage.
        case .previous:
            guard canPreviousSearchPage else { return }
            offset = start - min(start, report.request.maximumMatches)
        }
        let selection: PageSelection? = selectMatch ? (direction == .next ? .first : .last) : nil
        runSearch(pageStartAfter: offset, rescan: true, select: selection)
    }

    private enum OccurrenceDestination { case retained(AtlasObservedReaderSearchTarget), rescan(start: UInt64, number: UInt64) }
    private func occurrenceDestination(_ text: String) -> OccurrenceDestination? {
        guard searchAuthorized, !busy, !closed, let report = searchReport, text.utf8.prefix(21).count <= 20,
              let number = UInt64(text), number > 0, String(number) == text,
              number <= report.request.maximumScanBytes,
              !report.matchCountComplete || number <= report.matchesSeen else { return nil }
        if let hit = report.hits.first(where: { $0.occurrence == number }) {
            return .retained(report.target(for: hit))
        }
        let start = ((number - 1) / report.request.maximumMatches) * report.request.maximumMatches
        guard supportsSearchPages, canSearch, start != report.request.pageStartAfter else { return nil }
        return .rescan(start: start, number: number)
    }

    func canGoToSearchOccurrence(_ text: String) -> Bool { occurrenceDestination(text) != nil }
    func goToSearchOccurrence(_ text: String) {
        guard let destination = occurrenceDestination(text) else { return }
        switch destination {
        case .retained(let target): selectSearchHit(target)
        case .rescan(let start, let number):
            runSearch(pageStartAfter: start, rescan: true, select: .occurrence(number))
        }
    }

    private func runSearch(pageStartAfter: UInt64, rescan: Bool, select: PageSelection? = nil) {
        guard canSearch, let session, let input = authority?.input,
              let search = session.transport.search else { return }
        let execute: @Sendable (UInt64, AtlasObservedReaderSearchRequest, AtlasSearchCancellation) throws -> String?
        if searchMode == .hexBytes {
            guard let findBytesPage = search.findBytesPage else { return }
            execute = findBytesPage
        } else if searchMode == .regex {
            guard let findRegexPage = search.findRegexPage else { return }
            execute = findRegexPage
        } else if rescan {
            guard let findPage = search.findPage else { return }
            execute = findPage
        } else { execute = search.find }
        let request: AtlasObservedReaderSearchRequest
        do {
            request = try .init(generation: lastSearchGeneration + 1, needle: searchText,
                encoding: encoding, maximumScanBytes: searchScanBytes,
                countAllMatches: effectiveSearchCountAllMatches, caseSensitive: effectiveSearchCaseSensitive, mode: searchMode,
                pageStartAfter: pageStartAfter, maximumRegexWork: searchRegexWork)
        } catch {
            notice = searchMode == .hexBytes
                ? "Enter 1–1024 hexadecimal byte pairs, with optional whitespace between whole pairs, and choose a bounded scan limit."
                : searchMode == .occurrences
                ? "Enter one identifier of at most 1024 UTF-8 bytes, and choose a bounded scan limit."
                : searchMode == .expression
                ? "Enter an expression of at most 1024 UTF-8 bytes and choose a bounded scan limit. Path and language filters are unavailable in a single opened file."
                : searchMode == .regex
                ? "Enter a case-sensitive Regex pattern of 1–1024 UTF-8 bytes with a finite maximum match width, and choose bounded scan and work limits."
                : "Enter text of 1–4096 UTF-8 bytes without NUL, and choose a bounded scan limit."
            return
        }
        lastSearchGeneration = request.generation
        // A replacement can commit in Rust before its reply is canceled or
        // rejected. Old literal bytes stay readable, but their query cannot
        // lend authority to more hit actions without an accepted new receipt.
        searchAuthorized = false
        let message = rescan
            ? "Rescanning current bytes from the beginning, skipping up to \(pageStartAfter) matches in a new observation…"
            : "Searching up to \(request.maximumScanBytes) bytes of the opened file…"
        let (ticket, flag) = begin(message)
        searchOperation = true; searching = true
        task = Task {
            do {
                let report = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderSearchReport.decode(execute(session.handle, request, flag),
                        handle: session.handle, input: input, request: request)
                }
                guard accepts(ticket, flag), self.session === session,
                      searchText.utf8.elementsEqual(request.needle.utf8), encoding == request.encoding,
                      searchScanBytes == request.maximumScanBytes,
                      request.mode != .regex || searchRegexWork == request.maximumRegexWork,
                      effectiveSearchCountAllMatches == request.countAllMatches,
                      effectiveSearchCaseSensitive == request.caseSensitive, searchMode == request.mode else { return }
                guard report.observation > latestObservation else { throw AtlasObservedReaderError.invalidResponse }
                latestObservation = report.observation
                searchReport = report; searchAuthorized = true; selectedSearchWitness = nil; clearSearchContext()
                finish(ticket); notice = report.countLabel + ". " + report.coverage
                if let select {
                    let hit: AtlasObservedReaderSearchHit?
                    switch select {
                    case .first: hit = report.hits.first
                    case .last: hit = report.hits.last
                    case .occurrence(let number):
                        hit = report.hits.first { $0.occurrence == number }
                        if hit == nil {
                            notice = (report.matchCountComplete
                                ? "This observation contains \(report.matchesSeen) matches. "
                                : "Occurrence \(number) was not reached within this scan. ") + report.coverage
                        }
                    }
                    if let hit { selectSearchHit(report.target(for: hit), afterRescan: true) }
                }
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Selection fetches the retained matching literal only, with zero source
    /// reads. It never invents the surrounding page at search time.
    func selectSearchHit(_ target: AtlasObservedReaderSearchTarget, afterRescan: Bool = false) {
        guard canSelectSearchHit, let report = searchReport, report.admits(target),
              let session, let input = authority?.input, let search = session.transport.search else { return }
        let (ticket, flag) = begin("Verifying the retained literal for occurrence \(target.hit.occurrence)…")
        // Keep the accepted occurrence and its context visible while the
        // replacement is checked. A failed or canceled read-only lookup cannot
        // revoke them or move the next command back to the first result.
        searchOperation = true
        task = Task {
            do {
                let witness = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderSearchWitness.decode(search.hit(session.handle, target.generation, target.hit.index),
                        handle: session.handle, input: input, report: report, target: target)
                }
                guard accepts(ticket, flag), self.session === session, searchAuthorized,
                      searchReport?.admits(target) == true else { return }
                clearSearchContext(); selectedSearchWitness = witness; finish(ticket)
                notice = afterRescan
                    ? "Rescanned the current file. Selected occurrence \(target.hit.occurrence) from Find observation \(target.observation)."
                    : "Retained literal verified for original bytes \(target.hit.range.start)..<\(target.hit.range.end). No source bytes were reread."
            } catch { fail(error, ticket: ticket) }
        }
    }

    func nextSearchHit() {
        guard canNextSearchHit, let report = searchReport else { return }
        if let index = selectedSearchIndex, index + 1 == UInt64(report.hits.count), canNextSearchPage {
            turnSearchPage(.next, selectMatch: true)
            return
        }
        let index = selectedSearchIndex.map { ($0 + 1) % UInt64(report.hits.count) } ?? 0
        selectSearchHit(report.target(for: report.hits[Int(index)]))
    }
    func previousSearchHit() {
        guard canPreviousSearchHit, let report = searchReport else { return }
        if (selectedSearchIndex == 0 || report.hits.isEmpty) && canPreviousSearchPage {
            turnSearchPage(.previous, selectMatch: true)
            return
        }
        let count = UInt64(report.hits.count)
        let index = selectedSearchIndex.map { ($0 + count - 1) % count }
            ?? (report.containsCompleteMatchInventory ? count - 1 : 0)
        selectSearchHit(report.target(for: report.hits[Int(index)]))
    }

    /// This action deliberately reads new bytes and labels them as new context.
    /// A changed, shortened or undecodable context cannot borrow an old match's
    /// highlight. The verified literal stays separately available either way.
    func readSearchContext() {
        guard canReadSearchContext, let witness = selectedSearchWitness,
              searchReport?.admits(witness.target) == true,
              let session, let input = authority?.input else { return }
        let range = witness.target.hit.range
        let before = min(range.start, 1024)
        let request: AtlasObservedReaderRequest
        do {
            request = try .init(offset: range.start - before,
                bytes: max(pageBytes, before + range.count + AtlasObservedReaderLimits.contextBytes),
                encoding: witness.encoding)
        } catch { notice = AtlasObservedReaderError.invalidInput.message; return }
        let (ticket, flag) = begin("Reading new context for the selected retained literal…")
        clearSearchContext(); searchOperation = true
        task = Task {
            do {
                let accepted = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    let page = try AtlasObservedReaderPage.decode(session.transport.window(session.handle, request, flag),
                        handle: session.handle, input: input, request: request)
                    return (page, witness.verify(context: page))
                }
                guard accepts(ticket, flag), self.session === session,
                      selectedSearchWitness?.target == witness.target,
                      searchReport?.admits(witness.target) == true else { return }
                guard accepted.0.observation.id > max(latestObservation, witness.target.observation) else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                install(accepted.0, append: true)
                searchContext = accepted.1; searchSelection = accepted.1.selection
                if witness.mode == .hexBytes, accepted.1 == .verifiedBytes {
                    byteSelection = .init(navigation: navigation, observation: accepted.0.observation,
                        start: witness.target.hit.range.start, end: witness.target.hit.range.end)
                }
                finish(ticket); notice = accepted.1.message
            } catch { fail(error, ticket: ticket) }
        }
    }

    func openSearchExcerpt() {
        guard canOpenSearchExcerpt, let witness = selectedSearchWitness,
              searchReport?.admits(witness.target) == true, let session, let input = authority?.input,
              let openExcerpt = session.transport.search?.openExcerpt else { return }
        let (ticket, flag) = begin("Opening the original captured excerpt…")
        searchOperation = true
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderPage.decode(openExcerpt(session.handle, witness, flag),
                        handle: session.handle, input: input, capturedHit: witness)
                }
                guard accepts(ticket, flag), self.session === session, searchAuthorized,
                      selectedSearchWitness?.target == witness.target,
                      searchReport?.admits(witness.target) == true else { return }
                guard page.observation.id > max(latestObservation, witness.target.observation) else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                install(page, append: true)
                finish(ticket)
                notice = "Opened captured excerpt from Find observation \(witness.target.observation), without reading the file. Back/Forward preserves this page and its exact match."
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// Only the shared engine may publish this new context after verifying
    /// the old literal and its exact decoded range. A changed hit leaves the
    /// accepted page/history untouched; ordinary current-context reading is
    /// still available as its separate explicit action above.
    func goToVerifiedMatch() {
        guard canGoToVerifiedMatch, let witness = selectedSearchWitness,
              searchReport?.admits(witness.target) == true,
              let session, let input = authority?.input,
              let observeHit = session.transport.search?.observeHit else { return }
        let range = witness.target.hit.range, before = min(witness.target.hit.range.start, 1024)
        let request: AtlasObservedReaderRequest
        do {
            request = try .init(offset: range.start - before,
                bytes: max(pageBytes, before + range.count + (witness.mode == .occurrences ? 24 : AtlasObservedReaderLimits.contextBytes)),
                encoding: witness.encoding)
        } catch { notice = AtlasObservedReaderError.invalidInput.message; return }
        let (ticket, flag) = begin("Reading fresh context and verifying the selected match…")
        searchOperation = true
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try AtlasObservedReaderPage.decode(observeHit(session.handle, witness, request, flag),
                        handle: session.handle, input: input, request: request, hit: witness)
                }
                guard accepts(ticket, flag), self.session === session, searchAuthorized,
                      selectedSearchWitness?.target == witness.target,
                      searchReport?.admits(witness.target) == true else { return }
                guard page.observation.id > max(latestObservation, witness.target.observation) else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                install(page, append: true)
                finish(ticket)
                let matchLabel = witness.mode == .regex ? "Match bytes verified" : "Match verified"
                notice = "\(matchLabel) in new observation \(page.observation.id). Its exact selection is retained with this page; Back restores earlier bytes."
                    + (witness.mode == .expression ? " Only the primary literal was rechecked; other expression predicates retain their original search observation." : "")
                    + (witness.mode == .regex ? " Regex anchors and surrounding conditions retain their original search observation. Run Find again to evaluate the pattern on current bytes." : "")
            } catch { fail(error, ticket: ticket) }
        }
    }

    private func clearSearchContext() {
        // A verified-hit page owns its selection independently of the current
        // query. Revoking query/external context cannot invalidate that retained
        // page receipt or make its exact highlight disappear during a failed
        // replacement operation.
        let retainedSelection = page?.positionSelection ?? page?.verifiedSearchSelection
        if searchSelection != retainedSelection {
            clearTextSelection(); navigation = UUID(); pageArrival = nil
        }
        searchSelection = retainedSelection; searchContext = nil; externalContext = nil
    }
    private func revokeSearch() {
        if searchOperation { cancelWork() }
        searchReport = nil; searchAuthorized = false; selectedSearchWitness = nil; clearSearchContext()
        startTextSelectionWork()
    }
    private func revokeLineRequest() {
        guard lineOperation else { return }
        cancelWork()
        notice = "Location request changed. The accepted observation is unchanged; the earlier scan may still be draining."
        startTextSelectionWork()
    }

    func cancel() {
        if comparing {
            comparisonCancellation?.cancel(); session?.cancel()
            return
        }
        if exporting {
            exportCancellation?.cancel(); session?.cancel()
            notice = "Export cancellation requested. Waiting for the writer's receipt; the destination may already contain bytes."
            return
        }
        cancelWork()
        notice = "Operation canceled. Accepted observations and retained search literals are unchanged; entered work may still be draining."
        startTextSelectionWork()
    }
    func close() {
        cancelWork(); clearTextSelection(); byteSelection = nil; closed = true
        session = nil; pendingSession = nil; authority = nil
        info = nil; page = nil; source = nil; pageArrival = nil; history = []; historyIndex = 0
        latestObservation = 0
        searchReport = nil; searchAuthorized = false; selectedSearchWitness = nil; searchContext = nil; searchSelection = nil; externalContext = nil
        navigation = UUID()
    }
    private func begin(_ notice: String) -> (UUID, AtlasSearchCancellation) {
        cancelWork()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; self.flag = flag; busy = true; self.notice = notice
        return (ticket, flag)
    }
    private func cancelWork() {
        exportCancellation?.cancel()
        comparisonCancellation?.cancel()
        suspendTextSelection()
        operation = UUID(); flag?.cancel(); task?.cancel(); io.cancel()
        session?.cancel(); pendingSession?.cancel()
        task = nil; flag = nil; pendingSession = nil; busy = false; searching = false; searchOperation = false; lineOperation = false
    }
    private func accepts(_ ticket: UUID, _ flag: AtlasSearchCancellation) -> Bool {
        !closed && operation == ticket && !flag.isCanceled && !Task.isCancelled
    }
    private func finish(_ ticket: UUID) {
        guard operation == ticket else { return }
        busy = false; flag = nil; task = nil; pendingSession = nil; searching = false; searchOperation = false; lineOperation = false
        startTextSelectionWork()
    }
    private func fail(_ error: Error, ticket: UUID) {
        guard operation == ticket else { return }
        finish(ticket); notice = message(error)
    }
    private func message(_ error: Error) -> String {
        if error is CancellationError { return AtlasObservedReaderError.canceled.message }
        if let error = error as? AtlasObservedReaderError {
            if case .engine(let code) = error {
                switch code {
                case "OBSERVED_READER_EXPRESSION_SCOPE_UNSUPPORTED":
                    return "This search already names one opened file. Use content terms and phrases; path, language and type filters require project search. The accepted range is unchanged."
                case "QUERY_NEEDLE_TOO_LONG":
                    return "The expression exceeds its 1024 UTF-8 byte limit. Shorten the query; the accepted range is unchanged."
                case "QUERY_EMPTY":
                    return "Enter at least one positive text term or quoted phrase. Excluded terms alone cannot identify a primary match."
                case "QUERY_REGEX_UNQUALIFIED":
                    return "Choose Regex mode for a regular expression. Expression mode accepts required literal terms, quoted phrases and -excluded terms."
                case "REGEX_UNBOUNDED_MATCH":
                    return "Continuous Regex requires a finite maximum match width. Replace an unbounded repetition such as + or * with an upper bound such as {1,80}."
                case let code where code.hasPrefix("REGEX_"):
                    return AtlasSearchError.query(code).message
                case "QUERY_LIMIT_EXCEEDED", "QUERY_SYNTAX_ERROR":
                    return "The expression syntax was refused (\(code)). Use required terms, quoted phrases and -excluded terms, within 64 tokens. The accepted range is unchanged."
                case "STREAM_READ_INVALID_IDENTIFIER":
                    return "Enter one identifier without spaces or ASCII punctuation other than _ and $. An identifier cannot start with an ASCII digit."
                case "OBSERVED_READER_SEARCH_HIT_CHANGED":
                    return "The selected match or its token boundaries changed. The accepted page is unchanged. Run Find again, or read current context explicitly."
                case "OBSERVED_READER_SEARCH_CONTEXT_UNAVAILABLE":
                    return "The captured excerpt does not contain enough complete source characters to open a reader page. Its retained match and captured hex remain available."
                case "OBSERVED_READER_LINE_MISSING":
                    return "The scan reached the end of the opened file before the requested line. The accepted page is unchanged."
                case "OBSERVED_READER_COLUMN_MISSING":
                    return "The requested column is beyond this line's content. Columns are one-based and exclude the source BOM and line terminator. The accepted page is unchanged."
                case "OBSERVED_READER_POSITION_SCAN_BYTE_LIMIT":
                    return "The scan allowance ended before the line, column and bounded context were resolved. Increase Scan up to and try again; the location is not known to be missing. The accepted page is unchanged."
                case "OBSERVED_READER_POSITION_READ_CALL_LIMIT":
                    return "The scan reached its read-call limit before resolving this location. The location is not known to be missing. The accepted page is unchanged."
                case "OBSERVED_READER_INVALID_RANGE":
                    return "The location is outside the allowed range or splits a source scalar. Choose a Unicode-scalar column, or a complete UTF-16 or decoded UTF-8 boundary."
                case "OBSERVED_READER_LINE_SCAN_BYTE_LIMIT":
                    return "The scan allowance ended before the requested lines and decoding context were resolved. Increase Scan up to and try again; the line is not known to be missing. The accepted page is unchanged."
                case "OBSERVED_READER_LINE_OUTPUT_BYTE_LIMIT":
                    return "The requested complete lines exceed the selected Range allowance. Request fewer lines, a larger Range, or use Go to location to reach a column inside a giant line. The accepted page is unchanged."
                case "OBSERVED_READER_LINE_READ_CALL_LIMIT":
                    return "The scan reached its read-call limit before resolving the requested lines. The line is not known to be missing. The accepted page is unchanged."
                default: break
                }
            }
            return error.message
        }
        if let error = error as? AtlasProjectIOError, case .canceled = error { return AtlasObservedReaderError.canceled.message }
        return AtlasObservedReaderError.invalidResponse.message
    }
    private func install(_ page: AtlasObservedReaderPage, append: Bool, pageTurn: AtlasSourcePageTurn? = nil) {
        clearTextSelection()
        byteSelection = nil
        clearSearchContext()
        // Updating controls to an accepted historical request must not revoke
        // the operation that is installing that exact immutable receipt.
        lineOperation = false
        if append {
            if historyIndex + 1 < history.count { history.removeSubrange((historyIndex + 1)..<history.count) }
            history.append(page)
            if history.count > AtlasObservedReaderLimits.retainedObservations { history.removeFirst() }
            historyIndex = history.count - 1
        }
        self.page = page
        latestObservation = max(latestObservation, page.observation.id)
        source = page.isByteOnly ? nil : AtlasSource(path: page.observation.identity.displayPath, text: page.text)
        searchSelection = page.positionSelection ?? page.verifiedSearchSelection
        if let hit = page.findHit, let witness = selectedSearchWitness,
           page.observation.identity == witness.target.identity,
           searchReport?.admits(witness.target) == true,
           hit.generation == witness.target.generation, hit.searchObservation == witness.target.observation,
           hit.index == witness.target.hit.index, hit.occurrence == witness.target.hit.occurrence,
           hit.originalRange == witness.target.hit.range {
            if page.isByteOnly {
                searchContext = hit.isCapturedExcerpt ? .capturedBytes : .verifiedBytes
            } else {
                searchContext = hit.isCapturedExcerpt ? .captured(selection: searchSelection)
                    : hit.regex != nil ? .regexMatchVerified(selection: searchSelection)
                    : hit.expression == nil ? .verified(selection: searchSelection)
                    : .expressionPrimaryVerified(selection: searchSelection)
            }
        }
        offsetInput = String(page.observation.request.offset)
        if let position = page.positionNavigation {
            lineInput = String(position.line); columnInput = String(position.column); columnKind = position.kind
            lineScanBytes = position.maximumScanBytes; pageBytes = position.maximumSelectedBytes
            encoding = page.observation.request.encoding
        } else if let lines = page.lineNavigation {
            lineInput = String(lines.requestedFirstLine); lineCountInput = String(lines.requestedLines)
            lineScanBytes = lines.maximumScanBytes
        }
        navigation = UUID()
        pageArrival = pageTurn
        if page.isByteOnly, let hit = page.findHit, let window = page.byteWindow,
           window.start <= hit.originalRange.start, hit.originalRange.end <= window.end {
            byteSelection = .init(navigation: navigation, observation: page.observation,
                start: hit.originalRange.start, end: hit.originalRange.end)
        }
    }
}

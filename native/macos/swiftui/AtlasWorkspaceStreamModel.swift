import Foundation
import Observation
import Dispatch

struct AtlasWorkspaceStreamSourceIdentity: Equatable, Sendable {
    let root: String
    let project: UUID
    let browserOwner: UInt64
    let grant: ObjectIdentifier?
    let fileScope: AtlasSearchFileScope
    let pathScope: AtlasSearchPathScope
    static func == (a: Self, b: Self) -> Bool {
        a.project == b.project && a.browserOwner == b.browserOwner && a.grant == b.grant
            && a.root.utf8.elementsEqual(b.root.utf8)
            && a.fileScope == b.fileScope && a.pathScope == b.pathScope
    }
}

@MainActor struct AtlasWorkspaceStreamSource {
    let identity: AtlasWorkspaceStreamSourceIdentity
    let access: AnyObject?
    var root: String { identity.root }
    var fileScope: AtlasSearchFileScope { identity.fileScope }
    var pathScope: AtlasSearchPathScope { identity.pathScope }
    init(root: String, project: UUID, browserOwner: UInt64, access: AnyObject?,
         fileScope: AtlasSearchFileScope = .all, pathScope: AtlasSearchPathScope = .workspace) {
        identity = .init(root: root, project: project, browserOwner: browserOwner,
            grant: access.map(ObjectIdentifier.init), fileScope: fileScope, pathScope: pathScope)
        self.access = access
    }
    var scopeDescription: String {
        let location: String
        switch pathScope.kind {
        case .workspace: location = "Workspace"
        case .directory: location = "Folder: \(String(reflecting: pathScope.path))"
        case .file: location = "File: \(String(reflecting: pathScope.path))"
        case .visible: location = "Frozen atlas view (\(pathScope.visibleCount ?? 0) files)"
        }
        if fileScope.isAll { return location + " · all file types" }
        let extensions = (fileScope.extensions ?? "").split(separator: ",").map { "." + $0 }
        let names = (fileScope.filenames ?? "").split(separator: ",").map(String.init)
        let keys = extensions + names
        return location + " · " + (keys.isEmpty ? "no file types selected" : keys.joined(separator: ", "))
    }
}

/// The project owner can revoke this surface and its child context synchronously,
/// before a sheet animation or onDisappear releases the visible view.
@MainActor final class AtlasWorkspaceStreamPresentation: Identifiable {
    let id = UUID()
    let source: AtlasWorkspaceStreamSource
    let model: AtlasWorkspaceStreamModel
    private var started = false
    private var retired = false
    init(source: AtlasWorkspaceStreamSource, query: String, caseSensitive: Bool = true,
         countAllMatches: Bool = false, mode: AtlasWorkspaceStreamMode = .text,
         transport: AtlasWorkspaceStreamTransport) {
        self.source = source
        model = .init(transport: transport, query: query, caseSensitive: caseSensitive,
            countAllMatches: countAllMatches, mode: mode)
    }
    func start() {
        guard !started, !retired else { return }
        started = true; model.open(source)
    }
    func close() { retired = true; model.close() }
}

private final class AtlasWorkspaceStreamLease: @unchecked Sendable {
    let access: AnyObject?
    init(_ access: AnyObject?) { self.access = access }
}

/// Admission includes quarantined failed retirements. At most four local
/// owners and grants can survive; a failed close never releases live authority.
private final class AtlasWorkspaceStreamPermit: @unchecked Sendable {
    private final class State: @unchecked Sendable { let lock = NSLock(); var count = 0 }
    private static let state = State()
    private var acquired = false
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

private final class AtlasWorkspaceStreamRetirement: @unchecked Sendable {
    static let shared = AtlasWorkspaceStreamRetirement()
    private let queue = DispatchQueue(label: "dev.frankencode.browser.workspace-stream-retirement", qos: .utility)
    private let lock = NSLock()
    private var retryScheduled = false
    private var quarantine: [Record] = [] // Queue only; bounded by admission permits.
    final class Record: @unchecked Sendable {
        let handle: UInt64
        let transport: AtlasWorkspaceStreamTransport
        let lease: AtlasWorkspaceStreamLease
        let permit: AtlasWorkspaceStreamPermit
        init(handle: UInt64, transport: AtlasWorkspaceStreamTransport,
             lease: AtlasWorkspaceStreamLease, permit: AtlasWorkspaceStreamPermit) {
            self.handle = handle; self.transport = transport; self.lease = lease; self.permit = permit
        }
        func close() -> Bool {
            withExtendedLifetime(lease) {
                for attempt in 0..<8 {
                    if transport.close(handle) { return true }
                    if attempt < 7 { Thread.sleep(forTimeInterval: 0.001) }
                }
                transport.retirementFailed(); return false
            }
        }
    }
    func retire(_ record: Record) {
        queue.async { [self, record] in
            drain()
            if !record.close() { quarantine.append(record) }
        }
    }
    func retry() {
        lock.lock()
        guard !retryScheduled else { lock.unlock(); return }
        retryScheduled = true; lock.unlock()
        queue.async { [self] in
            drain(); lock.lock(); retryScheduled = false; lock.unlock()
        }
    }
    private func drain() {
        let pending = quarantine; quarantine = []
        for record in pending where !record.close() { quarantine.append(record) }
    }
}

private final class AtlasWorkspaceStreamSession: @unchecked Sendable {
    let handle: UInt64
    let transport: AtlasWorkspaceStreamTransport
    private let lease: AtlasWorkspaceStreamLease
    private let permit: AtlasWorkspaceStreamPermit
    init(transport: AtlasWorkspaceStreamTransport, access: AnyObject?) throws {
        AtlasWorkspaceStreamRetirement.shared.retry()
        guard let permit = AtlasWorkspaceStreamPermit() else { throw AtlasWorkspaceStreamError.unavailable }
        let handle = transport.create()
        guard handle > 0 else { throw AtlasWorkspaceStreamError.unavailable }
        self.handle = handle; self.transport = transport
        self.permit = permit; lease = .init(access)
    }
    func cancel() { _ = transport.cancel(handle) }
    deinit {
        AtlasWorkspaceStreamRetirement.shared.retire(.init(handle: handle, transport: transport,
            lease: lease, permit: permit))
    }
}

/// Decode on the existing worker, retain only the latest typed preview, and
/// queue at most one main-actor delivery. A terminal seal closes this channel
/// before paging or publishing the accepted retained inventory.
private final class AtlasWorkspaceStreamProgressMailbox: @unchecked Sendable {
    private let lock = NSLock()
    private let catalog: AtlasWorkspaceStreamCatalog
    private let request: AtlasWorkspaceStreamRequest
    private let minimumGeneration: UInt64
    private let cancellation: AtlasSearchCancellation
    private let deliver: @MainActor (AtlasWorkspaceStreamProgress) -> Void
    private var last: AtlasWorkspaceStreamProgress?
    private var latest: AtlasWorkspaceStreamProgress?
    private var scheduled = false
    private var closed = false
    private var faulted = false

    init(catalog: AtlasWorkspaceStreamCatalog, request: AtlasWorkspaceStreamRequest,
        minimumGeneration: UInt64, cancellation: AtlasSearchCancellation,
        deliver: @escaping @MainActor (AtlasWorkspaceStreamProgress) -> Void) {
        self.catalog = catalog; self.request = request; self.minimumGeneration = minimumGeneration
        self.cancellation = cancellation; self.deliver = deliver
    }
    var hasFault: Bool { lock.lock(); defer { lock.unlock() }; return faulted }
    func offer(_ json: String) {
        lock.lock(); let accepts = !closed && !faulted; lock.unlock()
        guard accepts, !cancellation.isCanceled else { return }
        let progress: AtlasWorkspaceStreamProgress
        do { progress = try .decode(json, catalog: catalog, request: request) }
        catch { reject(); return }
        lock.lock()
        guard !closed, !faulted else { lock.unlock(); return }
        do {
            guard progress.summary.identity.generation > minimumGeneration else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            if let last { try progress.validate(after: last) }
        } catch {
            faulted = true; latest = nil; lock.unlock(); cancellation.cancel(); return
        }
        last = progress; latest = progress
        let enqueue = !scheduled
        scheduled = true; lock.unlock()
        if enqueue { DispatchQueue.main.async { self.drain() } }
    }
    func seal(validating terminal: AtlasWorkspaceStreamPage) throws {
        lock.lock(); defer { lock.unlock() }
        closed = true; latest = nil
        guard !faulted, terminal.summary.identity.generation > minimumGeneration else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        if let last { try last.validateTerminal(terminal) }
    }
    func close() {
        lock.lock(); closed = true; latest = nil; lock.unlock()
    }
    private func reject() {
        lock.lock()
        guard !closed else { lock.unlock(); return }
        faulted = true; latest = nil; lock.unlock()
        cancellation.cancel()
    }
    @MainActor private func drain() {
        lock.lock()
        let value = closed || faulted ? nil : latest
        latest = nil; scheduled = false; lock.unlock()
        if let value { deliver(value) }
    }
}

@Observable @MainActor final class AtlasWorkspaceStreamModel {
    private(set) var catalog: AtlasWorkspaceStreamCatalog?
    private(set) var report: AtlasWorkspaceStreamReport?
    private(set) var progress: AtlasWorkspaceStreamProgress?
    private(set) var previewTarget: AtlasWorkspaceStreamTarget?
    private var previewWitness: AtlasWorkspaceStreamWitness?
    private(set) var searching = false
    private(set) var pausing = false
    private(set) var stopping = false
    private(set) var witness: AtlasWorkspaceStreamWitness?
    private(set) var currentContext: AtlasObservedReaderPresentation?
    private(set) var busy = false
    private(set) var opening = false
    private(set) var closed = false
    private(set) var reportAuthorized = false
    private(set) var notice = "Open the project catalog, then search the selected location and file types."
    var queryText: String {
        didSet { if !oldValue.utf8.elementsEqual(queryText.utf8) { revokeQuery(keepingEvidence: keepsRegexEvidence) } }
    }
    var scanBytes: UInt64 = AtlasWorkspaceStreamLimits.scanBytes {
        didSet { if oldValue != scanBytes { revokeQuery(keepingEvidence: keepsRegexEvidence) } }
    }
    var regexWork: UInt64 = AtlasWorkspaceStreamLimits.regexWork {
        didSet { if oldValue != regexWork { revokeQuery(keepingEvidence: true) } }
    }
    var countAllMatches = false {
        didSet { if oldValue != countAllMatches { revokeQuery(keepingEvidence: keepsRegexEvidence) } }
    }
    var caseSensitive = true {
        didSet { if oldValue != caseSensitive { revokeQuery(keepingEvidence: keepsRegexEvidence) } }
    }
    var mode: AtlasWorkspaceStreamMode = .text {
        didSet { if oldValue != mode { revokeQuery(keepingEvidence: keepsRegexEvidence || oldValue == .regex) } }
    }
    var encoding: AtlasWorkspaceStreamEncoding = .automatic {
        didSet { if oldValue != encoding { revokeQuery(keepingEvidence: true) } }
    }
    var discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules {
        didSet { if oldValue != discoveryPolicy { revokeQuery(keepingEvidence: true) } }
    }
    @ObservationIgnored private let transport: AtlasWorkspaceStreamTransport
    @ObservationIgnored private let io = AtlasProjectIO()
    @ObservationIgnored private var authority: AtlasWorkspaceStreamSource?
    @ObservationIgnored private var session: AtlasWorkspaceStreamSession?
    @ObservationIgnored private var pendingSession: AtlasWorkspaceStreamSession?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var flag: AtlasSearchCancellation?
    @ObservationIgnored private var operation = UUID()
    @ObservationIgnored private var lastGeneration: UInt64 = 0
    @ObservationIgnored private var stopFlag: AtlasWorkspaceStreamStop?
    @ObservationIgnored private var progressMailbox: AtlasWorkspaceStreamProgressMailbox?

    init(transport: AtlasWorkspaceStreamTransport, query: String = "",
         caseSensitive: Bool = true, countAllMatches: Bool = false,
         mode: AtlasWorkspaceStreamMode = .text) {
        self.transport = transport; queryText = query
        self.caseSensitive = caseSensitive; self.countAllMatches = countAllMatches; self.mode = mode
        if transport.retainedCatalogScope != nil { self.discoveryPolicy = transport.retainedDiscoveryPolicy }
    }
    deinit { task?.cancel() }
    static func retryRetirements() { AtlasWorkspaceStreamRetirement.shared.retry() }

    var effectiveCountAllMatches: Bool { mode == .expression || countAllMatches }
    private var keepsRegexEvidence: Bool { mode == .regex || report?.summary.request.mode == .regex }
    var supportsExplicitEncoding: Bool { transport.supportsExplicitEncoding && transport.catalogSearch != nil }
    var supportsDiscoveryPolicy: Bool {
        transport.supportsDiscoveryPolicy && transport.catalogSearch != nil && authority?.pathScope.isVisible == false
    }
    var canSearch: Bool {
        !closed && !opening && session != nil && catalog != nil && lastGeneration < UInt64.max
            && (try? currentRequest()) != nil
    }
    private func currentRequest(startAfter: UInt64 = 0) throws -> AtlasWorkspaceStreamRequest {
        guard let authority else { throw AtlasWorkspaceStreamError.unavailable }
        guard mode == .hexBytes || encoding == .automatic || supportsExplicitEncoding else {
            throw AtlasWorkspaceStreamError.invalidInput
        }
        if let catalogScope = transport.retainedCatalogScope {
            guard discoveryPolicy == transport.retainedDiscoveryPolicy,
                  authority.pathScope.isContained(in: catalogScope) else {
                throw AtlasWorkspaceStreamError.unavailable
            }
        } else if discoveryPolicy != .repositoryRules && !supportsDiscoveryPolicy {
            throw AtlasWorkspaceStreamError.unavailable
        }
        return try .init(needle: queryText, maximumScanBytes: scanBytes,
            fileScope: authority.fileScope, pathScope: authority.pathScope,
            countAllMatches: effectiveCountAllMatches, caseSensitive: caseSensitive,
            mode: mode, pageStartAfter: startAfter, discoveryPolicy: discoveryPolicy,
            catalogScope: transport.retainedCatalogScope,
            encoding: mode == .hexBytes ? .automatic : encoding, maximumRegexWork: regexWork)
    }
    var canRefresh: Bool { !closed && authority != nil }
    var canPause: Bool {
        !closed && busy && searching && !pausing && !stopping && transport.catalogSearch?.incremental != nil
    }
    var canContinue: Bool {
        canSelect && report?.summary.terminal == false && transport.catalogSearch?.incremental != nil
    }
    var canStopAndKeep: Bool {
        !closed && !stopping && ((busy && searching && (stopFlag != nil || transport.catalogSearch?.incremental != nil))
            || canContinue)
    }
    var canSelect: Bool { !closed && !busy && reportAuthorized && session != nil && report != nil }
    var canScanLater: Bool { canSelect && report?.summary.terminal == true && report?.summary.nextStartAfter != nil }
    var canScanEarlier: Bool { canSelect && report?.summary.terminal == true && (report?.summary.request.pageStartAfter ?? 0) > 0 }

    var retentionDomain: UUID? { transport.domain }
    var witnessForRetention: AtlasWorkspaceStreamWitness? {
        guard canSelect, let report, let witness, report.admits(witness.target) else { return nil }
        return witness
    }

    /// Uses the same retained query and worker as selection. A canceled or stale
    /// delivery can follow an accepted receiver mutation; the receiver reconciles.
    func withRetainedWitness<Value: Sendable>(target: AtlasWorkspaceStreamTarget, revision: UInt64?,
        _ work: @escaping @Sendable (UInt64) throws -> Value) async throws -> Value {
        try Task.checkCancellation()
        guard witnessForRetention?.target == target, report?.summary.revision == revision,
              let original = session else { throw AtlasWorkspaceStreamError.unavailable }
        // canSelect excludes pending work. Do not cancel an idle stream merely
        // to transfer its accepted evidence to another registry.
        let ticket = UUID(), cancellation = AtlasSearchCancellation()
        operation = ticket; flag = cancellation; busy = true
        notice = "Keeping the captured search excerpt…"
        do {
            let value = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: cancellation, keepingAlive: [original]) {
                    try work(original.handle)
                }
            }, onCancel: { cancellation.cancel(); original.cancel() })
            guard accepts(ticket, cancellation), session === original, reportAuthorized,
                  report?.admits(target) == true, report?.summary.revision == revision,
                  witness?.target == target else { throw AtlasWorkspaceStreamError.canceled }
            finish(ticket)
            notice = "The reading desk is checking the captured excerpt. No source file was reread."
            return value
        } catch {
            fail(error, ticket: ticket)
            throw error
        }
    }

    var canReadCurrentContext: Bool {
        if searching { return previewWitness != nil }
        return canSelect && displayedWitness != nil
    }
    var displayedWitness: AtlasWorkspaceStreamWitness? {
        if searching { return previewWitness }
        guard let report, let witness, report.admits(witness.target) else { return nil }
        return witness
    }
    var coverage: String? {
        if let progress { return progress.coverage }
        guard let report else { return nil }
        return (reportAuthorized ? "" : "Previous results are read-only. Search again before selecting or opening a result. ")
            + (reportAuthorized && !report.summary.terminal
                ? "Paused. Continue resumes the same observation and unfinished file without rereading earlier input. " : "")
            + report.summary.coverage
    }

    func open(_ source: AtlasWorkspaceStreamSource) {
        close(); authority = source; closed = false
        refreshCatalog()
    }

    /// Metadata discovery is explicitly refreshed. A failed replacement keeps
    /// the prior accepted catalog; it never turns prior hits into new targets.
    func refreshCatalog() {
        guard canRefresh, let authority else { return }
        cancelWork(); revokeTargets(clearEvidence: true)
        guard authority.identity.browserOwner > 0, authority.root.utf8.first == 47,
              authority.root.utf8.count <= AtlasObservedReaderLimits.maximumPathBytes,
              !authority.root.utf8.contains(0),
              transport.retainedCatalogScope.map({ authority.pathScope.isContained(in: $0) }) != false else {
            notice = AtlasWorkspaceStreamError.invalidInput.message; return
        }
        let candidate: AtlasWorkspaceStreamSession
        do { candidate = try .init(transport: transport, access: authority.access) }
        catch { notice = message(error); return }
        if transport.catalogSearch != nil {
            do {
                catalog = try .ready(owner: candidate.handle, root: authority.root)
                session = candidate; lastGeneration = 0
                notice = "Ready to discover and search project files. Each search traverses beyond the atlas file limit within the selected byte budget."
            } catch { notice = message(error) }
            return
        }
        let preparing = transport.retainedCatalogScope?.kind == .file
            ? "Checking the selected file's metadata…"
            : "Discovering a fresh catalog of at most 20,000 files in the selected scope…"
        let (ticket, flag) = begin(preparing)
        opening = true; pendingSession = candidate
        let root = authority.root
        task = Task {
            do {
                let accepted = try await io.perform(cancellation: flag, keepingAlive: [candidate]) {
                    try AtlasWorkspaceStreamCatalog.decode(candidate.transport.open(candidate.handle, root, flag),
                        owner: candidate.handle,
                        catalogScope: candidate.transport.retainedCatalogScope,
                        discoveryPolicy: candidate.transport.retainedDiscoveryPolicy)
                }
                guard accepts(ticket, flag), pendingSession === candidate else { return }
                session = candidate; pendingSession = nil; catalog = accepted; lastGeneration = 0
                finish(ticket)
                notice = "Catalogued \(accepted.files) files. Press Search to read file contents within the selected total byte budget."
                if !accepted.discoveryComplete { notice += " Discovery is incomplete within this catalog's scope." }
                if accepted.files == 0, accepted.discoveryReceipt?.scope.kind == .file,
                   let explanation = accepted.discoveryReceipt?.discoveryCoverage?.fileExplanation(
                        policy: accepted.requestedDiscoveryPolicy) {
                    notice += " " + explanation
                }
            } catch { fail(error, ticket: ticket) }
        }
    }

    func search() { search(startAfter: 0) }

    /// Each window is a new live scan, with new query/source identities.
    /// Preserve prior evidence as read-only until the replacement is accepted.
    func scanLater() {
        guard canScanLater, let next = report?.summary.nextStartAfter else { return }
        search(startAfter: next)
    }
    func scanEarlier() {
        guard canScanEarlier, let request = report?.summary.request else { return }
        search(startAfter: request.pageStartAfter - min(request.pageStartAfter, request.maximumMatches))
    }
    private func search(startAfter: UInt64) {
        guard canSearch, let previousSession = session, let previousCatalog = catalog else { return }
        let request: AtlasWorkspaceStreamRequest
        do { request = try currentRequest(startAfter: startAfter) }
        catch { notice = message(error); return }
        if transport.catalogSearch?.incremental != nil {
            startIncremental(request)
            return
        }
        let session: AtlasWorkspaceStreamSession, catalog: AtlasWorkspaceStreamCatalog
        if transport.catalogSearch != nil {
            guard let authority else { return }
            do {
                session = try .init(transport: transport, access: authority.access)
                catalog = try .ready(owner: session.handle, root: authority.root)
            } catch { notice = message(error); return }
        } else { session = previousSession; catalog = previousCatalog }
        // A foreign call can replace the query before its reply is lost or
        // rejected. Preserve old bytes for reading, but revoke their actions.
        revokeTargets(clearEvidence: false)
        let (ticket, flag) = begin(startAfter == 0
            ? "Searching the selected location and file types, including large files…"
            : "Scanning current files again, skipping the first \(startAfter) matches… Earlier results remain a separate observation.")
        self.session = session; self.catalog = catalog
        searching = true
        let progressive = session.transport.progressiveSearch
        let catalogSearch = session.transport.catalogSearch
        let hasProgress = progressive != nil || catalogSearch != nil
        let stop = hasProgress ? AtlasWorkspaceStreamStop() : nil
        let requestedGeneration = lastGeneration + 1
        stopFlag = stop
        let mailbox: AtlasWorkspaceStreamProgressMailbox?
        if hasProgress {
            mailbox = .init(catalog: catalog, request: request, minimumGeneration: lastGeneration,
                cancellation: flag) { [weak self, weak session] progress in
                guard let self, let session, self.busy, self.searching,
                      self.accepts(ticket, flag), self.session === session, self.catalog == catalog,
                      request == (try? self.currentRequest(startAfter: request.pageStartAfter)) else { return }
                self.progress = progress
                if !self.stopping { self.notice = progress.countLabel }
            }
        } else { mailbox = nil }
        progressMailbox = mailbox
        task = Task {
            do {
                let accepted = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    defer { mailbox?.close() }
                    let response: String?
                    if let catalogSearch, let stop, let mailbox {
                        response = try catalogSearch.search(session.handle, catalog.root, requestedGeneration,
                            request, flag, stop) { mailbox.offer($0) }
                    } else if let progressive, let stop, let mailbox {
                        response = try progressive(session.handle, request, flag, stop) { mailbox.offer($0) }
                    } else { response = try session.transport.search(session.handle, request, flag) }
                    var page = try AtlasWorkspaceStreamPage.decode(response, catalog: catalog,
                        root: catalog.root, request: request, requireTerminal: hasProgress)
                    if catalogSearch != nil && page.summary.identity.generation != requestedGeneration {
                        throw AtlasWorkspaceStreamError.invalidResponse
                    }
                    try mailbox?.seal(validating: page)
                    let summary = page.summary
                    var hits = page.hits
                    while let next = page.next {
                        guard !flag.isCanceled else { throw AtlasWorkspaceStreamError.canceled }
                        let response: String?
                        if let catalogSearch, let revision = summary.revision {
                            response = try catalogSearch.page(session.handle, summary.identity.generation,
                                revision, next, AtlasWorkspaceStreamLimits.page)
                        } else {
                            response = try session.transport.page(session.handle, summary.identity.generation,
                                next, AtlasWorkspaceStreamLimits.page)
                        }
                        page = try AtlasWorkspaceStreamPage.decode(response,
                            catalog: catalog, root: catalog.root, request: request, previous: summary,
                            offset: next, requireTerminal: hasProgress)
                        hits.append(contentsOf: page.hits)
                    }
                    return try AtlasWorkspaceStreamReport(summary: summary, hits: hits)
                }
                guard accepts(ticket, flag), self.session === session, self.catalog == catalog,
                      request == (try? currentRequest(startAfter: request.pageStartAfter)) else { return }
                guard accepted.summary.identity.generation > lastGeneration else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
                lastGeneration = accepted.summary.identity.generation
                if catalog.progressive {
                    guard let canonicalRoot = String(bytes: accepted.summary.identity.root, encoding: .utf8) else {
                        throw AtlasWorkspaceStreamError.invalidResponse
                    }
                    self.catalog = try .ready(owner: session.handle, root: canonicalRoot)
                }
                let selected = previewTarget
                report = accepted; witness = nil; reportAuthorized = true
                finish(ticket)
                notice = accepted.summary.stop == "user-stopped"
                    ? "Stopped and kept \(accepted.summary.retainedHits) proved matches. Remaining input was not searched."
                    : accepted.summary.countLabel
                if let selected, accepted.admits(selected) {
                    fetchRetainedWitness(selected, preservingContext: true)
                }
            } catch {
                // Project I/O correctly gives cancellation precedence. Keep an
                // invalid callback's cause visible after using that flag to
                // abort the foreign scan; no provisional rows gain authority.
                if mailbox?.hasFault == true { fail(AtlasWorkspaceStreamError.invalidResponse, ticket: ticket) }
                else { fail(error, ticket: ticket) }
            }
        }
    }

    /// Stop preserves the current operation/generation. It neither cancels the
    /// task nor revokes the ticket, and waits for the verified retained result.
    func stopAndKeep() {
        guard canStopAndKeep else { return }
        if canContinue { resume(stopping: true); return }
        pausing = false; stopping = true; stopFlag?.requestStop()
        notice = "Stopping and keeping proved matches… Remaining input will stay unsearched, and unconfirmed matches will be omitted."
    }

    func pause() {
        guard canPause else { return }
        pausing = true
        notice = "Pausing after this bounded read batch… The unfinished file and query will remain available to Continue."
    }

    func resume() { resume(stopping: false) }

    func select(_ target: AtlasWorkspaceStreamTarget) {
        if searching {
            // The worker still owns the active search. Its finalized page already
            // carries excerpt bytes; the retained hit call waits for terminal acceptance.
            guard !closed, let progress,
                  target.belongs(to: progress.summary.identity, rows: progress.page.hits) else { return }
            if previewTarget != target { closeContext() }
            previewTarget = target
            previewWitness = .fromExcerpt(target, summary: progress.summary)
            return
        }
        fetchRetainedWitness(target, preservingContext: false)
    }

    private func fetchRetainedWitness(_ target: AtlasWorkspaceStreamTarget, preservingContext: Bool) {
        guard canSelect, let session, let report, let catalog, report.admits(target) else { return }
        if !preservingContext { closeContext() }
        witness = nil
        let (ticket, flag) = begin(target.hit.context == nil
            ? "Reading the retained literal without reopening its source file…"
            : "Reading the retained search excerpt without reopening its source file…")
        task = Task {
            do {
                let accepted = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    let response: String?
                    if let catalogSearch = session.transport.catalogSearch, let revision = report.summary.revision {
                        response = try catalogSearch.hit(session.handle, target.identity.generation, revision, target.hit.index)
                    } else {
                        response = try session.transport.hit(session.handle, target.identity.generation, target.hit.index)
                    }
                    return try AtlasWorkspaceStreamWitness.decode(response, report: report, root: catalog.root, target: target)
                }
                guard accepts(ticket, flag), self.session === session, reportAuthorized,
                      self.report?.admits(target) == true else { return }
                witness = accepted; finish(ticket)
                notice = accepted.context == nil
                    ? "Retained literal selected. Its original bytes were copied with no new file read."
                    : "Retained search excerpt selected. The match and surrounding bytes come from the same file observation; no new file read was made."
            } catch { fail(error, ticket: ticket) }
        }
    }

    /// This is an explicit new open under the current native root grant. Only
    /// matching original bytes can earn a highlight in the new observed page.
    /// Regex assertions retain their original observation; they are not replayed.
    func readCurrentContext(transport: AtlasObservedReaderTransport) {
        guard canReadCurrentContext, let witness = displayedWitness, let authority,
              let root = String(bytes: witness.target.identity.root, encoding: .utf8) else { return }
        do {
            let input = try AtlasObservedReaderInput(root: root, relativePath: witness.target.hit.path)
            let match: AtlasObservedReaderExternalMatch
            if let encoding = witness.target.hit.encoding {
                match = try AtlasObservedReaderExternalMatch(input: input, range: witness.target.hit.range,
                    encoding: encoding, text: witness.text, originalHex: witness.originalHex,
                    regexWitness: (progress?.summary ?? report?.summary)?.request.mode == .regex)
            } else {
                match = try AtlasObservedReaderExternalMatch(input: input, range: witness.target.hit.range,
                    originalHex: witness.originalHex)
            }
            closeContext()
            let source = AtlasObservedReaderSource(input: input, project: authority.identity.project,
                access: authority.access, currentMatch: match)
            currentContext = .init(source: source, transport: transport)
        } catch { notice = "The exact current pathname or match range could not be represented. No context was opened." }
    }
    func closeContext() { currentContext?.close(); currentContext = nil }

    func clear() {
        revokeTargets(clearEvidence: true)
        if transport.catalogSearch != nil {
            refreshCatalog()
            return
        }
        guard !closed, let session, let catalog else { return }
        let (ticket, flag) = begin("Releasing retained search literals…")
        task = Task {
            do {
                let generation = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    let wire = try AtlasWorkspaceStreamWire.read(session.transport.clear(session.handle), owner: session.handle)
                    try wire.header(schema: "fcb.atlas-stream-search/1", command: "clear", owner: session.handle)
                    let identity = try wire.streamIdentity(owner: session.handle, root: catalog.root, caseSensitive: true)
                    guard identity.manifest == catalog.manifest, identity.layout == catalog.layout,
                          try wire.number("retained_hits") == 0, try wire.number("retained_witness_bytes") == 0 else {
                        throw AtlasWorkspaceStreamError.invalidResponse
                    }
                    return identity.generation
                }
                guard accepts(ticket, flag), self.session === session else { return }
                guard generation > lastGeneration else { throw AtlasWorkspaceStreamError.invalidResponse }
                lastGeneration = generation; finish(ticket); notice = "Retained search literals cleared. The file catalog is unchanged."
            } catch { fail(error, ticket: ticket) }
        }
    }

    func cancel() {
        cancelWork()
        if transport.catalogSearch != nil { revokeTargets(clearEvidence: false) }
        notice = "Operation canceled. Accepted evidence remains readable; entered file work may still be draining."
    }
    func close() {
        cancelWork(); revokeTargets(clearEvidence: true)
        closed = true; authority = nil; session = nil; pendingSession = nil; catalog = nil; lastGeneration = 0
    }
    private func revokeQuery(keepingEvidence: Bool = false) {
        if !opening { cancelWork() }
        revokeTargets(clearEvidence: !keepingEvidence)
    }
    private func revokeTargets(clearEvidence: Bool) {
        closeContext(); reportAuthorized = false
        if clearEvidence { report = nil; witness = nil }
    }
    private func begin(_ notice: String) -> (UUID, AtlasSearchCancellation) {
        cancelWork()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; self.flag = flag; busy = true; self.notice = notice
        return (ticket, flag)
    }
    private func cancelWork() {
        let cancelCatalogSession = busy || opening
        if previewTarget != nil { closeContext() }
        previewTarget = nil; previewWitness = nil
        progressMailbox?.close(); progressMailbox = nil; progress = nil
        stopFlag = nil; searching = false; pausing = false; stopping = false
        operation = UUID(); flag?.cancel(); task?.cancel(); io.cancel()
        // Catalog queries are immutable and hard cancellation retires their
        // authority. Idle paging/selection must not cancel an accepted query.
        if transport.catalogSearch == nil || cancelCatalogSession { session?.cancel() }
        pendingSession?.cancel()
        task = nil; flag = nil; pendingSession = nil; busy = false; opening = false
    }
    private func accepts(_ ticket: UUID, _ flag: AtlasSearchCancellation) -> Bool {
        !closed && operation == ticket && !flag.isCanceled && !Task.isCancelled
    }
    private func finish(_ ticket: UUID) {
        guard operation == ticket else { return }
        previewTarget = nil; previewWitness = nil
        progressMailbox?.close(); progressMailbox = nil; progress = nil
        stopFlag = nil; searching = false; pausing = false; stopping = false
        task = nil; flag = nil; pendingSession = nil; busy = false; opening = false
    }
    private func fail(_ error: Error, ticket: UUID) {
        guard operation == ticket else { return }
        if previewTarget != nil { closeContext() }
        finish(ticket); notice = message(error)
    }
    private func message(_ error: Error) -> String {
        if error is CancellationError { return AtlasWorkspaceStreamError.canceled.message }
        if let error = error as? AtlasWorkspaceStreamError { return error.message }
        if let error = error as? AtlasProjectIOError, case .canceled = error { return AtlasWorkspaceStreamError.canceled.message }
        return AtlasWorkspaceStreamError.invalidResponse.message
    }
}

extension AtlasWorkspaceStreamModel {
    /// Each foreign call is bounded by the engine's step budget. Pausing only
    /// stops scheduling; it does not call stop/cancel or replace source identity.
    private func startIncremental(_ request: AtlasWorkspaceStreamRequest) {
        guard let authority, let incremental = transport.catalogSearch?.incremental,
              lastGeneration < UInt64.max else { return }
        let candidate: AtlasWorkspaceStreamSession
        let catalog: AtlasWorkspaceStreamCatalog
        do {
            candidate = try .init(transport: transport, access: authority.access)
            catalog = try .ready(owner: candidate.handle, root: authority.root)
        } catch { notice = message(error); return }
        revokeTargets(clearEvidence: false)
        let (ticket, flag) = begin("Discovering and searching current project files…")
        session = candidate; self.catalog = catalog; searching = true
        let generation = lastGeneration + 1
        task = Task {
            do {
                let page = try await io.perform(cancellation: flag, keepingAlive: [candidate]) {
                    let page = try AtlasWorkspaceStreamPage.decodeCatalogStep(
                        incremental.open(candidate.handle, catalog.root, generation, request),
                        command: "info", catalog: catalog, request: request)
                    guard page.summary.identity.generation == generation, page.summary.revision == 1,
                          page.summary.retainedHits == 0, page.summary.payloadBytes == 0, page.summary.readCalls == 0 else {
                        throw AtlasWorkspaceStreamError.invalidResponse
                    }
                    return page
                }
                guard accepts(ticket, flag), session === candidate else { return }
                try await scanIncrementally(candidate, catalog: catalog, starting: page, ticket: ticket, flag: flag)
            } catch { fail(error, ticket: ticket) }
        }
    }

    private func resume(stopping: Bool) {
        guard canContinue, let session, let catalog, let report else { return }
        let summary = report.summary
        let selected = witness?.target
        let prefix = Array(report.hits.prefix(Int(AtlasWorkspaceStreamLimits.page)))
        let page = AtlasWorkspaceStreamPage(summary: summary, offset: 0,
            next: UInt64(prefix.count) < summary.retainedHits ? UInt64(prefix.count) : nil, hits: prefix)
        let (ticket, flag) = begin(stopping ? "Stopping and keeping proved matches…"
            : "Continuing the same project observation…")
        searching = true; self.stopping = stopping; reportAuthorized = false
        previewTarget = selected
        if let selected { previewWitness = .fromExcerpt(selected, summary: summary) }
        task = Task {
            do { try await scanIncrementally(session, catalog: catalog, starting: page,
                retained: report, ticket: ticket, flag: flag) }
            catch { fail(error, ticket: ticket) }
        }
    }

    private func scanIncrementally(_ session: AtlasWorkspaceStreamSession,
        catalog: AtlasWorkspaceStreamCatalog, starting: AtlasWorkspaceStreamPage,
        retained: AtlasWorkspaceStreamReport? = nil,
        ticket: UUID, flag: AtlasSearchCancellation) async throws {
        guard let controls = session.transport.catalogSearch,
              let incremental = controls.incremental else { throw AtlasWorkspaceStreamError.unavailable }
        var accepted = starting
        while true {
            guard accepts(ticket, flag), self.session === session else { throw AtlasWorkspaceStreamError.canceled }
            if !accepted.summary.terminal {
                guard let sequence = accepted.summary.revision else { throw AtlasWorkspaceStreamError.invalidResponse }
                progress = .init(sequence: sequence, page: accepted)
                if !pausing && !stopping { notice = progress?.countLabel ?? accepted.summary.countLabel }
            }
            if accepted.summary.terminal || (pausing && !stopping) { break }
            let previous = accepted, stop = stopping
            accepted = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                guard let revision = previous.summary.revision else { throw AtlasWorkspaceStreamError.invalidResponse }
                let response = try stop
                    ? incremental.stop(session.handle, previous.summary.identity.generation)
                    : incremental.advance(session.handle, previous.summary.identity.generation, revision, 16)
                let page = try AtlasWorkspaceStreamPage.decodeCatalogStep(response,
                    command: stop ? "stop" : "advance", catalog: catalog, request: previous.summary.request)
                try AtlasWorkspaceStreamProgress.validateAdvance(from: previous, to: page)
                guard !stop || page.summary.terminal else { throw AtlasWorkspaceStreamError.invalidResponse }
                return page
            }
        }

        // No advance runs while this immutable revision's remaining pages are
        // loaded. At most 256 rows become actionable, independently of file count.
        let first = accepted
        let report = try await io.perform(cancellation: flag, keepingAlive: [session]) {
            let summary = first.summary
            guard let revision = summary.revision else { throw AtlasWorkspaceStreamError.invalidResponse }
            var page = first, hits = first.hits
            while let next = page.next {
                guard !flag.isCanceled else { throw AtlasWorkspaceStreamError.canceled }
                page = try AtlasWorkspaceStreamPage.decode(
                    controls.page(session.handle, summary.identity.generation, revision, next, AtlasWorkspaceStreamLimits.page),
                    catalog: catalog, root: catalog.root, request: summary.request, previous: summary,
                    offset: next, requireTerminal: summary.terminal, allowPaused: !summary.terminal)
                hits.append(contentsOf: page.hits)
            }
            return try AtlasWorkspaceStreamReport(summary: summary, hits: hits)
        }
        guard accepts(ticket, flag), self.session === session,
              report.summary.request == (try? currentRequest(startAfter: report.summary.request.pageStartAfter)),
              report.summary.identity.generation >= lastGeneration,
              let root = String(bytes: report.summary.identity.root, encoding: .utf8) else {
            throw AtlasWorkspaceStreamError.canceled
        }
        // The preview checks only the first page. A resumed observation must
        // preserve every previously admitted row, including rows 33–256 that
        // were selectable while paused, before granting new retained authority.
        if let retained {
            guard report.summary.identity == retained.summary.identity,
                  report.summary.request == retained.summary.request,
                  report.hits.count >= retained.hits.count,
                  Array(report.hits.prefix(retained.hits.count)) == retained.hits else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        // Stop can arrive while the paused revision's remaining pages are
        // loading. Honor it before publishing idle state; the next iteration
        // performs exactly one stop, whose validated reply must be terminal.
        if stopping && !report.summary.terminal {
            try await scanIncrementally(session, catalog: catalog, starting: first,
                retained: retained, ticket: ticket, flag: flag)
            return
        }
        let selected = previewTarget
        self.catalog = try .ready(owner: session.handle, root: root)
        self.report = report; witness = nil; reportAuthorized = true
        lastGeneration = report.summary.identity.generation
        finish(ticket)
        notice = report.summary.terminal
            ? report.summary.countLabel
            : "Paused. All \(report.summary.retainedHits) finalized matches are available to select or keep. Continue resumes the same observation."
        if let selected, report.admits(selected) { fetchRetainedWitness(selected, preservingContext: true) }
    }
}

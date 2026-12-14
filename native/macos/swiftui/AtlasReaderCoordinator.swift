import Foundation
import Dispatch

/// Injected only at the C-marshaling boundary. The production implementation
/// invokes the retained Rust reader; tests exercise this coordinator and the
/// production bounded I/O queue without linking Apple frameworks or Rust.
struct AtlasReaderTransport: Sendable {
    /// The native boundary hashes the same immutable buffer it submits to Rust.
    /// The response's independently computed capture digest must match before
    /// the supplied reader may publish a page. No live-file fallback exists.
    struct SuppliedResponse: Sendable {
        let json: String?
        let sha256: String
    }
    let create: @Sendable () -> UInt64
    var open: @Sendable (UInt64, String, UInt64) -> String?
    let window: @Sendable (UInt64, UInt64, UInt64) -> String?
    let lines: @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?
    let position: (@Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?)?
    let cancel: @Sendable (UInt64) -> Bool
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    /// Optional retained-byte transfer. It initializes an empty destination;
    /// it never opens a pathname or grants source/query authority by itself.
    let fork: (@Sendable (UInt64, UInt64) -> String?)?
    let openBytes: (@Sendable (UInt64, String, Data) -> SuppliedResponse?)?
    let comparison: AtlasReaderComparisonTransport?
    /// Optional whole-token occurrence service over the same retained source.
    /// Independent of outline extraction, literal Find and native presentation.
    let references: AtlasReaderReferencesTransport?
    /// Resolves native page coordinates using the retained source decoder.
    let textSelection: AtlasReaderTextSelectionTransport?
    /// Bounded lexical bracket navigation over this exact retained capture.
    let matchingDelimiter: (@Sendable (UInt64, UInt64, UInt64) -> String?)?
    let enclosingBlock: (@Sendable (UInt64, UInt64, UInt64) -> String?)?

    init(create: @escaping @Sendable () -> UInt64,
         open: @escaping @Sendable (UInt64, String, UInt64) -> String?,
         window: @escaping @Sendable (UInt64, UInt64, UInt64) -> String?,
         lines: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?,
         position: (@Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?)? = nil,
         cancel: @escaping @Sendable (UInt64) -> Bool,
         close: @escaping @Sendable (UInt64) -> Bool,
         retirementFailed: @escaping @Sendable () -> Void,
         fork: (@Sendable (UInt64, UInt64) -> String?)? = nil,
         openBytes: (@Sendable (UInt64, String, Data) -> SuppliedResponse?)? = nil,
         comparison: AtlasReaderComparisonTransport? = nil,
         references: AtlasReaderReferencesTransport? = nil,
         textSelection: AtlasReaderTextSelectionTransport? = nil,
         matchingDelimiter: (@Sendable (UInt64, UInt64, UInt64) -> String?)? = nil,
         enclosingBlock: (@Sendable (UInt64, UInt64, UInt64) -> String?)? = nil) {
        self.create = create; self.open = open; self.window = window; self.lines = lines
        self.cancel = cancel; self.close = close; self.retirementFailed = retirementFailed
        self.fork = fork
        self.openBytes = openBytes
        self.comparison = comparison
        self.references = references
        self.textSelection = textSelection
        self.matchingDelimiter = matchingDelimiter
        self.enclosingBlock = enclosingBlock
        self.position = position
    }
}

/// An owner-local, single-use proposal, not a source page or a granted handle.
/// Only commitOpen can publish its validated capture. Cancellation, another
/// operation, or closing the coordinator revokes it synchronously.
struct AtlasReaderReplacement: Sendable {
    fileprivate let id: UUID
}

/// Explicit lifetime handoff for an irreversible export. Constructed only by
/// the current coordinator, this holds its retained session and native grant
/// while an independent bounded writer drains. It grants no live-file access.
@MainActor struct AtlasReaderRetainedExportSource {
    let handle: UInt64
    let registryDomain: UUID
    let identity: AtlasReaderIdentity
    let captureSHA256: String
    let lifetime: AnyObject
}

/// A separately authorized service may resolve both the captured file and its
/// initial source position. Neither value is derived from a display label.
struct AtlasReaderRetainedInitialization: Sendable {
    let info: AtlasReaderInfo
    let initialOriginalOffset: UInt64
    /// Only an explicitly authorized current-project handoff may provide this.
    /// Default saved/desk transfers supply neither image authority nor a lease.
    var imageSource: AtlasDocumentImageSource? = nil
}

/// Keep the validated request with its page so initial navigation history uses
/// the selected position even when decoding adjusts visible byte boundaries.
struct AtlasReaderRetainedPage: Sendable {
    let page: AtlasReaderPage
    let request: AtlasReaderRequest
}

/// This reference is retained, never operated on, by background work. It may
/// hold the native security-scoped root grant for the entire capture lifetime.
private final class AtlasReaderAccessLease: @unchecked Sendable {
    let reference: AnyObject?
    init(_ reference: AnyObject?) { self.reference = reference }
}

/// A refused native close still owns its handle and access grant. Keep that
/// ownership charged even if an injected transport does not enforce the native
/// registry's eight-reader limit. Admission never waits for retirement.
private final class AtlasReaderPermit: @unchecked Sendable {
    private static let state = State()
    private var acquired = false
    private final class State: @unchecked Sendable {
        let lock = NSLock()
        var count = 0
    }
    init?() {
        Self.state.lock.lock(); defer { Self.state.lock.unlock() }
        guard Self.state.count < 8 else { return nil }
        Self.state.count += 1
        acquired = true
    }
    deinit {
        guard acquired else { return }
        Self.state.lock.lock(); defer { Self.state.lock.unlock() }
        Self.state.count -= 1
    }
}

/// Retain unsuccessful retirements for a later explicit opening/retirement
/// attempt. There is no timer or unbounded retry loop, and grants are released
/// only after the native owner confirms that the handle was closed.
private final class AtlasReaderRetirement: @unchecked Sendable {
    static let shared = AtlasReaderRetirement()
    private let queue = DispatchQueue(label: "dev.frankencode.browser.reader-retirement", qos: .utility)
    private let retryLock = NSLock()
    private var retryScheduled = false // One queued pass, in addition to any running pass.
    private var quarantine: [Record] = [] // Queue-owned; at most eight permits.

    final class Record: @unchecked Sendable {
        let handle: UInt64
        let transport: AtlasReaderTransport
        let access: AtlasReaderAccessLease
        let permit: AtlasReaderPermit
        init(handle: UInt64, transport: AtlasReaderTransport,
             access: AtlasReaderAccessLease, permit: AtlasReaderPermit) {
            self.handle = handle; self.transport = transport
            self.access = access; self.permit = permit
        }
        func close() -> Bool {
            withExtendedLifetime(access) {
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

    func retry() {
        retryLock.lock()
        guard !retryScheduled else { retryLock.unlock(); return }
        retryScheduled = true
        retryLock.unlock()
        queue.async { [self] in
            // An explicit retry arriving during this pass may need to revisit
            // a record already refused by it. Coalesce into ONE queued follow-
            // up, rather than lose that request against the running pass.
            retryLock.lock(); retryScheduled = false; retryLock.unlock()
            drain()
        }
    }

    private func drain() {
        let pending = quarantine
        quarantine = []
        for record in pending where !record.close() { quarantine.append(record) }
    }
}

/// All fields are immutable; mutable Rust state is protected by its registry.
/// Foreign calls retain this object until return. Its last Swift owner queues
/// retirement rather than deallocating a large Rust capture on the main actor.
private final class AtlasReaderSession: @unchecked Sendable {
    let handle: UInt64
    let transport: AtlasReaderTransport
    private let access: AtlasReaderAccessLease
    private let permit: AtlasReaderPermit

    init(transport: AtlasReaderTransport, accessLease: AnyObject?) throws {
        AtlasReaderRetirement.shared.retry()
        guard let permit = AtlasReaderPermit() else { throw AtlasReaderError.unavailable }
        let handle = transport.create()
        guard handle != 0 else { throw AtlasReaderError.unavailable }
        self.handle = handle
        self.transport = transport
        access = AtlasReaderAccessLease(accessLease)
        self.permit = permit
    }

    /// Share the native grant lifetime, not the source reader or mutable state.
    /// Rust shares immutable source backing and its reservation; each fork
    /// admits and retires its private reader state independently.
    init(transport: AtlasReaderTransport, sharingAccessFrom source: AtlasReaderSession) throws {
        AtlasReaderRetirement.shared.retry()
        guard let permit = AtlasReaderPermit() else { throw AtlasReaderError.unavailable }
        let handle = transport.create()
        guard handle != 0 else { throw AtlasReaderError.unavailable }
        self.handle = handle
        self.transport = transport
        access = source.access
        self.permit = permit
    }

    func cancel() { _ = transport.cancel(handle) }

    deinit {
        AtlasReaderRetirement.shared.retire(.init(handle: handle, transport: transport,
            access: access, permit: permit))
    }
}

/// One accepted capture plus at most one newest replacement proposal in the
/// existing one-active/one-newest I/O lane. In-flight foreign calls retain their
/// own handles/grants through drain; the Rust registry bounds total admission.
@MainActor final class AtlasReaderCoordinator {
    private let transport: AtlasReaderTransport
    private let searchTransport: AtlasReaderSearchTransport?
    private let outlineTransport: AtlasReaderOutlineTransport?
    private let documentTransport: AtlasReaderDocumentTransport?
    private let documentState = AtlasReaderDocumentState()
    private var activeDocumentJob: AtlasReaderDocumentJob?
    private var outlineInventory: AtlasOutlineInventory?
    private var acceptedOutline: AtlasOutlinePage?
    private var lastOutlineGeneration: UInt64 = 0
    private var referenceInventory: AtlasReferenceInventory?
    private var acceptedReferences: AtlasReferencePage?
    private var lastReferenceGeneration: UInt64 = 0
    private var acceptedFind: AtlasReaderFindReport?
    private var lastFindGeneration: UInt64 = 0
    private var lastComparisonGeneration: UInt64 = 0
    private let io = AtlasProjectIO()
    private var session: AtlasReaderSession?
    private var info: AtlasReaderInfo?
    private var pendingSession: AtlasReaderSession?
    private var stagedCapture: (id: UUID, info: AtlasReaderInfo, page: AtlasReaderPage,
                                imageSource: AtlasDocumentImageSource?)?
    private var documentImageSource: AtlasDocumentImageSource?
    private var cancellation: AtlasSearchCancellation?
    private var operation = UUID()
    private var activeTextSelection: UUID?

    init(transport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
         outline: AtlasReaderOutlineTransport? = nil,
         document: AtlasReaderDocumentTransport? = nil) {
        self.transport = transport
        self.searchTransport = search
        self.outlineTransport = outline
        self.documentTransport = document
    }
    var supportsFind: Bool { searchTransport != nil }
    var supportsFindOptions: Bool { searchTransport?.findWithOptions != nil || supportsFindPages }
    var supportsFindPages: Bool { searchTransport?.findPage != nil }
    var supportsFindExpression: Bool { searchTransport?.findExpressionPage != nil }
    var supportsFindBytes: Bool { searchTransport?.findBytesPage != nil }
    var supportsFindRegex: Bool { searchTransport?.findRegexPage != nil }
    func supportsFindPages(for mode: AtlasReaderFindMode) -> Bool {
        searchTransport?.supportsPages(for: mode) == true
    }
    var supportsOutline: Bool { outlineTransport != nil }
    var supportsReferences: Bool { (session?.transport ?? transport).references != nil }
    var supportsReferenceWindows: Bool {
        let references = (session?.transport ?? transport).references
        return references?.prepareWindow != nil || references?.prepareMatchingWindow != nil
    }
    var supportsReferenceMatching: Bool { (session?.transport ?? transport).references?.prepareMatchingWindow != nil }
    var supportsDocument: Bool { documentTransport != nil }
    var supportsPosition: Bool { (session?.transport ?? transport).position != nil }
    var supportsTextSelection: Bool { (session?.transport ?? transport).textSelection != nil }
    var supportsIdentifierAtCaret: Bool { (session?.transport ?? transport).textSelection?.identifier != nil }
    var supportsMatchingDelimiter: Bool { (session?.transport ?? transport).matchingDelimiter != nil }
    var supportsEnclosingBlock: Bool { (session?.transport ?? transport).enclosingBlock != nil }
    var canFork: Bool { session?.transport.fork != nil && info != nil }
    var supportsComparison: Bool {
        guard let info else { return false }
        return session?.transport.comparison != nil && info.captureSHA256 != nil
            && info.identity.capturedBytes <= AtlasReaderLimits.comparisonBytes
    }
    var supportsRangeComparison: Bool {
        guard let info else { return false }
        return session?.transport.comparison?.compareRanges != nil && info.captureSHA256 != nil
            && info.identity.capturedBytes <= AtlasReaderLimits.captureBytes
    }
    var retainedRegistryDomain: UUID? { session?.transport.comparison?.domain }
    var retainedCaptureSHA256: String? { info?.captureSHA256 }

    /// Freeze one exact accepted session for a caller's explicit file export.
    /// This is a lifetime transfer, not an I/O operation: the export worker must
    /// preserve its writer's receipt even after cancellation or reader closure.
    func retainedExportSource(matching identity: AtlasReaderIdentity, registryDomain: UUID)
        -> AtlasReaderRetainedExportSource? {
        guard let source = session, let info, info.identity.matches(identity),
              source.transport.comparison?.domain == registryDomain,
              let digest = info.captureSHA256 else { return nil }
        return AtlasReaderRetainedExportSource(handle: source.handle, registryDomain: registryDomain,
            identity: info.identity, captureSHA256: digest, lifetime: source)
    }

    /// Open a caller-authorized retained capture into an EMPTY destination in
    /// the same native registry. The initializer runs in the existing reader
    /// worker lane; it never invokes transport.open.
    /// Its closure retains the exporting service until the foreign call drains.
    /// The typed overload can additionally accept an explicit current-project
    /// image capability plus its lease; ordinary retained transfers stay inert.
    func openRetained(label: String, offset: UInt64, registryDomain: UUID,
        initialize: @escaping @Sendable (UInt64) throws -> String?) async throws -> AtlasReaderPage {
        guard label.utf8.count <= 16_384 else { throw AtlasReaderError.invalidInput }
        return try await openRetained(pathBytes: Array(label.utf8), offset: offset,
            registryDomain: registryDomain, initialize: initialize)
    }
    func openRetained(pathBytes: [UInt8], offset: UInt64, registryDomain: UUID,
        initialize: @escaping @Sendable (UInt64) throws -> String?) async throws -> AtlasReaderPage {
        guard !pathBytes.isEmpty, pathBytes.count <= 16_384, !pathBytes.contains(0) else {
            throw AtlasReaderError.unavailable
        }
        return try await openRetained(offset: offset, registryDomain: registryDomain) { handle in
            try AtlasReaderInfo.decodeRetainedInitialization(initialize(handle), handle: handle, pathBytes: pathBytes)
        }
    }
    /// The exporting service may resolve the target path during the same
    /// atomic transfer that opens it. Its typed initializer must validate the
    /// complete receipt before returning source identity, never a display label.
    func openRetained(offset: UInt64, registryDomain: UUID,
        initialize: @escaping @Sendable (UInt64) throws -> AtlasReaderInfo) async throws -> AtlasReaderPage {
        try Task.checkCancellation()
        guard offset <= AtlasReaderLimits.captureBytes else { throw AtlasReaderError.unavailable }
        let opened = try await openRetained(registryDomain: registryDomain) { handle in
            AtlasReaderRetainedInitialization(info: try initialize(handle), initialOriginalOffset: offset)
        }
        return opened.page
    }
    func openRetained(registryDomain: UUID, accessLease: AnyObject? = nil,
        initialize: @escaping @Sendable (UInt64) throws -> AtlasReaderRetainedInitialization) async throws -> AtlasReaderRetainedPage {
        try Task.checkCancellation()
        guard session == nil, pendingSession == nil, info == nil,
              transport.comparison?.domain == registryDomain else { throw AtlasReaderError.unavailable }
        let hasImageAccess = accessLease != nil
        let next = try AtlasReaderSession(transport: transport, accessLease: accessLease)
        cancel()
        pendingSession = next
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [next]) {
                    let initialization = try initialize(next.handle)
                    let info = initialization.info, offset = initialization.initialOriginalOffset
                    guard info.identity.owner == next.handle, info.origin == "host-supplied",
                          info.captureSHA256 != nil, !info.identity.pathBytes.isEmpty,
                          info.identity.pathBytes.count <= 16_384, !info.identity.pathBytes.contains(0),
                          info.identity.capturedBytes <= AtlasReaderLimits.captureBytes,
                          offset <= info.identity.capturedBytes else {
                        throw AtlasReaderError.invalidResponse
                    }
                    if let source = initialization.imageSource {
                        guard hasImageAccess,
                              source.relativePath.utf8.elementsEqual(info.identity.pathBytes) else {
                            throw AtlasReaderError.invalidResponse
                        }
                    }
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    let request = AtlasReaderRequest.window(offset: offset, bytes: AtlasReaderLimits.pageBytes)
                    try request.validate(capturedBytes: info.identity.capturedBytes)
                    let page = try AtlasReaderPage.decode(
                        next.transport.window(next.handle, offset, request.byteLimit), info: info, request: request)
                    return (info, AtlasReaderRetainedPage(page: page, request: request), initialization.imageSource)
                }
            }, onCancel: { flag.cancel(); next.cancel() })
            try Task.checkCancellation()
            guard pendingSession === next, operation == ticket, !flag.isCanceled else {
                throw AtlasReaderError.canceled
            }
            session = next; info = result.0; documentImageSource = result.2
            pendingSession = nil; cancellation = nil; operation = UUID()
            return result.1
        } catch {
            if pendingSession === next, operation == ticket {
                next.cancel(); pendingSession = nil; cancellation = nil; operation = UUID()
            }
            // A separately authorized exporter can report a precise failure
            // (for example, a local target outside retained project metadata).
            // Preserve that result instead of relabeling it as reader capacity.
            if Task.isCancelled || flag.isCanceled { throw AtlasReaderError.canceled }
            throw error
        }
    }

    /// Explicit transfer to another native service through the existing worker
    /// lane. The source handle and its grant stay alive until the callback has
    /// drained. A receiver with effects reconciles its outcome after cancellation;
    /// loss of delivery never implies an already committed effect was rolled back.
    func withRetainedReader<Value: Sendable>(_ work: @escaping @Sendable (UInt64) throws -> Value) async throws -> Value {
        try Task.checkCancellation()
        guard let source = session, let original = info else { throw AtlasReaderError.unavailable }
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let value = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [source]) { try work(source.handle) }
            }, onCancel: { flag.cancel(); source.cancel() })
            try Task.checkCancellation()
            guard session === source, operation == ticket, !flag.isCanceled,
                  info?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            cancellation = nil
            return value
        } catch {
            if operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Both retained handles are transferred explicitly to a single compatible
    /// registry. Analysis runs off the main actor and keeps BOTH source/grant
    /// lifetimes through return. Replacement, closure or cancellation of either
    /// reader rejects delivery; ordinary query/outline state is not transferred.
    func compare(with other: AtlasReaderCoordinator,
                 limits: AtlasReaderComparisonLimits = .init(),
                 ranges: AtlasReaderComparisonRanges? = nil) async throws -> AtlasReaderComparisonReport {
        try Task.checkCancellation()
        try limits.validate()
        guard self !== other, let before = session, let after = other.session,
              let beforeInfo = info, let afterInfo = other.info,
              beforeInfo.identity.capturedBytes <= (ranges == nil ? AtlasReaderLimits.comparisonBytes : AtlasReaderLimits.captureBytes),
              afterInfo.identity.capturedBytes <= (ranges == nil ? AtlasReaderLimits.comparisonBytes : AtlasReaderLimits.captureBytes),
              beforeInfo.captureSHA256 != nil, afterInfo.captureSHA256 != nil,
              let comparison = before.transport.comparison,
              comparison.domain == after.transport.comparison?.domain,
              beforeInfo.identity.owner != afterInfo.identity.owner,
              lastComparisonGeneration < UInt64.max else { throw AtlasReaderError.unavailable }
        if let ranges {
            guard comparison.compareRanges != nil else { throw AtlasReaderError.unavailable }
            guard ranges.isValid(before: beforeInfo.identity, after: afterInfo.identity) else {
                throw AtlasReaderError.invalidInput
            }
        }
        lastComparisonGeneration += 1
        let generation = lastComparisonGeneration
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [before, after]) {
                    let json: String?
                    if let ranges, let compare = comparison.compareRanges {
                        json = compare(before.handle, after.handle, generation, ranges, limits.editDistance, limits.work)
                    } else {
                        json = comparison.compare(before.handle, after.handle, generation, limits.editDistance, limits.work)
                    }
                    return try AtlasReaderComparisonReport.decode(json, before: beforeInfo, after: afterInfo,
                        generation: generation, limits: limits, ranges: ranges)
                }
            }, onCancel: { flag.cancel(); before.cancel(); after.cancel() })
            try Task.checkCancellation()
            guard session === before, other.session === after, operation == ticket, !flag.isCanceled,
                  info?.identity.matches(beforeInfo.identity) == true,
                  other.info?.identity.matches(afterInfo.identity) == true else { throw AtlasReaderError.canceled }
            cancellation = nil
            return result
        } catch {
            if operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Initialize this empty coordinator from another reader's exact capture.
    /// Only the new reader's queue and cancellation state are touched. Foreign
    /// work retains both sessions and their native access lease through drain.
    /// Source replacement/close during the fork revokes delivery, even when a
    /// canceled foreign operation managed to initialize its destination.
    func fork(from parent: AtlasReaderCoordinator, page original: AtlasReaderPage) async throws -> AtlasReaderPage {
        try Task.checkCancellation()
        guard session == nil, pendingSession == nil, info == nil,
              let source = parent.session, let sourceInfo = parent.info,
              sourceInfo.identity.matches(original.identity), let fork = source.transport.fork,
              original.start <= original.end, original.end <= sourceInfo.identity.capturedBytes,
              AtlasReaderWire.validHex(original.originalHex, bytes: original.end - original.start) else {
            throw AtlasReaderError.unavailable
        }
        let request = original.position?.request ?? AtlasReaderRequest.window(offset: original.start,
            bytes: max(4, min(AtlasReaderLimits.maximumPageBytes, original.end - original.start)))
        guard original.position == nil || transport.position != nil else { throw AtlasReaderError.unavailable }
        try request.validate(capturedBytes: sourceInfo.identity.capturedBytes)
        let imageSource = parent.documentImageSource
        let next = try AtlasReaderSession(transport: transport, sharingAccessFrom: source)
        pendingSession = next
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let result = try await io.perform(cancellation: flag, keepingAlive: [source, next]) {
                let copiedInfo = try AtlasReaderInfo.decode(fork(source.handle, next.handle),
                    handle: next.handle, pathBytes: sourceInfo.identity.pathBytes)
                guard !flag.isCanceled,
                      copiedInfo.identity.owner != sourceInfo.identity.owner,
                      copiedInfo.identity.capturedBytes == sourceInfo.identity.capturedBytes,
                      copiedInfo.identity.encoding == sourceInfo.identity.encoding,
                      copiedInfo.identity.pathBytes == sourceInfo.identity.pathBytes,
                      sourceInfo.captureSHA256 == nil || copiedInfo.captureSHA256 == sourceInfo.captureSHA256,
                      copiedInfo.origin == "host-supplied" else { throw AtlasReaderError.invalidResponse }
                let json: String?
                if let position = original.position {
                    guard let resolve = next.transport.position else { throw AtlasReaderError.unavailable }
                    json = resolve(next.handle, position.line, position.column, position.kind.abi, request.byteLimit)
                } else {
                    json = next.transport.window(next.handle, original.start, request.byteLimit)
                }
                let copiedPage = try AtlasReaderPage.decode(json, info: copiedInfo, request: request)
                // The independent identity cannot authorize replacement bytes
                // for a page the user already saw. Compare the shared original
                // extent, never its decoded or visually selected text.
                guard copiedPage.start == original.start else { throw AtlasReaderError.invalidResponse }
                let overlap = Int(min(copiedPage.end, original.end) - original.start) * 2
                guard copiedPage.originalHex.utf8.prefix(overlap)
                    .elementsEqual(original.originalHex.utf8.prefix(overlap)) else {
                    throw AtlasReaderError.invalidResponse
                }
                if let position = original.position {
                    guard copiedPage.end == original.end,
                          copiedPage.position?.originalOffset == position.originalOffset,
                          copiedPage.position?.windowUtf8Offset == position.windowUtf8Offset,
                          copiedPage.text.utf8.elementsEqual(original.text.utf8) else {
                        throw AtlasReaderError.invalidResponse
                    }
                }
                return (copiedInfo, copiedPage)
            }
            try Task.checkCancellation()
            guard pendingSession === next, operation == ticket, !flag.isCanceled,
                  parent.session === source, parent.info?.identity.matches(sourceInfo.identity) == true else {
                throw AtlasReaderError.canceled
            }
            session = next
            info = result.0
            documentImageSource = imageSource
            pendingSession = nil
            cancellation = nil
            operation = UUID()
            return result.1
        } catch {
            if pendingSession === next, operation == ticket {
                next.cancel()
                pendingSession = nil
                cancellation = nil
                operation = UUID()
            }
            throw Self.readerError(error)
        }
    }

    deinit {
        cancellation?.cancel()
        session?.cancel()
        pendingSession?.cancel()
    }

    /// Convenience for callers with no separate presentation transaction. An
    /// unsuccessful replacement preserves the previous accepted reader.
    func open(input: AtlasReaderInput, accessLease: AnyObject? = nil,
              imageSource: AtlasDocumentImageSource? = nil) async throws -> AtlasReaderPage {
        let replacement = try await stageOpen(input: input, accessLease: accessLease, imageSource: imageSource)
        do {
            try Task.checkCancellation()
            return try commitOpen(replacement)
        } catch {
            if operation == replacement.id { cancel() }
            throw Self.readerError(error)
        }
    }

    /// Capture and validate the first page without replacing the accepted
    /// source, query, outline or document. A native model checks its own task
    /// ticket after awaiting this, then commits and installs without suspending.
    /// An explicit live refresh can supply the original live transport instead
    /// of a search-capture-only adapter; this never happens as a fallback.
    func stageOpen(input: AtlasReaderInput, accessLease: AnyObject? = nil,
                   imageSource: AtlasDocumentImageSource? = nil,
                   using replacementTransport: AtlasReaderTransport? = nil,
                   maximumCaptureBytes: UInt64 = AtlasReaderLimits.captureBytes) async throws -> AtlasReaderReplacement {
        try Task.checkCancellation()
        guard maximumCaptureBytes > 0, maximumCaptureBytes <= AtlasReaderLimits.captureBytes else {
            throw AtlasReaderError.invalidInput
        }
        // Empty-handle admission performs no filesystem work. A refused new
        // handle must not interrupt an already admitted operation or capture.
        let next = try AtlasReaderSession(transport: replacementTransport ?? transport, accessLease: accessLease)
        cancel()
        pendingSession = next
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let result = try await io.perform(cancellation: flag, keepingAlive: [next]) {
                let info = try AtlasReaderInfo.decode(
                    next.transport.open(next.handle, input.fullPath, maximumCaptureBytes),
                    handle: next.handle, pathBytes: input.capturedPathBytes ?? Array(input.fullPath.utf8))
                guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                guard info.identity.capturedBytes <= maximumCaptureBytes else { throw AtlasReaderError.invalidResponse }
                let request = AtlasReaderRequest.firstPage
                let page = try AtlasReaderPage.decode(
                    next.transport.window(next.handle, 0, request.byteLimit), info: info, request: request)
                return (info, page)
            }
            guard pendingSession === next, operation == ticket, !flag.isCanceled,
                  !Task.isCancelled else { throw AtlasReaderError.canceled }
            stagedCapture = (ticket, result.0, result.1, imageSource)
            cancellation = nil
            return AtlasReaderReplacement(id: ticket)
        } catch {
            // A late failed attempt cannot discard a newer proposal or the
            // accepted capture. The worker's lease controls actual retirement.
            if pendingSession === next, operation == ticket {
                next.cancel()
                pendingSession = nil
                stagedCapture = nil
                cancellation = nil
                operation = UUID()
            }
            throw Self.readerError(error)
        }
    }

    /// No await and no host callbacks: the caller can install the returned page
    /// in the same main-actor turn. A proposal contains no publishable source,
    /// and replay or delivery to another coordinator cannot replace its reader.
    func commitOpen(_ replacement: AtlasReaderReplacement) throws -> AtlasReaderPage {
        guard let staged = stagedCapture, let next = pendingSession,
              staged.id == replacement.id, operation == replacement.id else {
            throw AtlasReaderError.canceled
        }
        session = next
        info = staged.info
        // Keep this explicit capability with the accepted session and its
        // native grant. Retained-only initialization never supplies one.
        documentImageSource = staged.imageSource
        pendingSession = nil
        stagedCapture = nil
        cancellation = nil
        acceptedFind = nil
        resetOutline()
        resetReferences()
        documentState.close()
        // Query targets can escape the current capture. Keep their generation
        // counters monotonic for this coordinator instead of recycling one.
        operation = UUID()
        return staged.page
    }

    /// The page text and original-byte witness remain immutable while native
    /// UTF-16 coordinates are converted and resolved on the worker. No mapping,
    /// byte materialization or foreign call runs on the AppKit callback.
    func resolveTextSelection(page: AtlasReaderPage, range: NSRange) async throws -> AtlasReaderTextSelection {
        guard let selection = try await resolveTextSelection(page: page, choosingRange: { range }) else {
            throw AtlasReaderError.invalidInput
        }
        return selection
    }

    func bracketAtCaret(page: AtlasReaderPage, location: Int) async throws -> AtlasReaderTextSelection? {
        try await resolveTextSelection(page: page, choosingRange: {
            AtlasReaderTextSelection.bracketRange(at: location, in: page.text)
        })
    }

    /// Resolve one adjacent grapheme through the retained page decoder, using
    /// its exact shared edge as the bookmark. No native offset is a byte index.
    func originalBookmark(page: AtlasReaderPage, location: Int) async throws -> AtlasReaderByteSelection {
        let neighbor = try await resolveTextSelection(page: page, choosingRange: {
            let text = page.text as NSString
            guard location >= 0, location <= text.length, text.length > 0 else { return nil }
            let range = text.rangeOfComposedCharacterSequence(at: min(location, text.length - 1))
            return location == range.location || location == NSMaxRange(range) ? range : nil
        })
        guard let neighbor, !neighbor.containsReplacements else { throw AtlasReaderError.invalidInput }
        let offset = location == neighbor.nativeRange.location ? neighbor.originalStart : neighbor.originalEnd
        return try AtlasReaderByteSelection(identity: neighbor.identity, start: offset, end: offset)
    }

    private func resolveTextSelection(page: AtlasReaderPage,
        choosingRange: @escaping @Sendable () -> NSRange?) async throws -> AtlasReaderTextSelection? {
        try Task.checkCancellation()
        guard let source = session, let original = info,
              page.identity.matches(original.identity),
              let selection = source.transport.textSelection else { throw AtlasReaderError.unavailable }
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag; activeTextSelection = ticket
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [source]) { () throws -> AtlasReaderTextSelection? in
                    guard let range = choosingRange() else { return nil }
                    let request = try AtlasReaderTextSelectionRequest(page: page, nativeRange: range)
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    let json = selection.resolve(source.handle, page.start, page.end,
                        request.utf8Start, request.utf8End)
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    return try AtlasReaderTextSelection.decode(json, request: request,
                        captureSHA256: original.captureSHA256)
                }
            }, onCancel: { flag.cancel(); source.cancel() })
            try Task.checkCancellation()
            guard session === source, operation == ticket, !flag.isCanceled,
                  info?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            activeTextSelection = nil; cancellation = nil
            return result
        } catch {
            if operation == ticket { activeTextSelection = nil; cancellation = nil }
            throw Self.readerError(error)
        }
    }

    func identifierAtCaret(page: AtlasReaderPage, location: Int) async throws -> AtlasReaderIdentifier {
        try Task.checkCancellation()
        guard let source = session, let original = info,
              page.identity.matches(original.identity),
              let identifier = source.transport.textSelection?.identifier else { throw AtlasReaderError.unavailable }
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [source]) {
                    let request = try AtlasReaderTextSelectionRequest(page: page,
                        nativeRange: NSRange(location: location, length: 0), allowCaret: true)
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    let json = identifier(source.handle, page.start, page.end, request.utf8Start)
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    return try AtlasReaderIdentifier.decode(json, request: request)
                }
            }, onCancel: { flag.cancel(); source.cancel() })
            try Task.checkCancellation()
            guard session === source, operation == ticket, !flag.isCanceled,
                  info?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            cancellation = nil
            return result
        } catch {
            if operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Selection provenance is checked before foreign work and again at
    /// delivery. Matching never reads the live path or changes query authority.
    func matchingDelimiter(selection: AtlasReaderTextSelection) async throws -> AtlasReaderDelimiterMatch {
        try Task.checkCancellation()
        guard selection.matchingBracket != nil, let source = session, let original = info,
              selection.identity.matches(original.identity),
              let match = source.transport.matchingDelimiter else { throw AtlasReaderError.unavailable }
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [source]) {
                    let json = match(source.handle, selection.originalStart, selection.originalEnd)
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    return try AtlasReaderDelimiterMatch.decode(json, selection: selection)
                }
            }, onCancel: { flag.cancel(); source.cancel() })
            try Task.checkCancellation()
            guard session === source, operation == ticket, !flag.isCanceled,
                  info?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            cancellation = nil
            return result
        } catch {
            if operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Both bracket endpoints are checked against tiny independent retained
    /// windows on the same worker. Neither window replaces the displayed page.
    func enclosingBlock(_ selected: AtlasReaderByteSelection) async throws -> AtlasReaderBlockExpansion {
        try Task.checkCancellation()
        guard let source = session, let original = info, selected.identity.matches(original.identity),
              let expand = source.transport.enclosingBlock else { throw AtlasReaderError.unavailable }
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [source]) {
                    let json = expand(source.handle, selected.start, selected.end)
                    guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                    return try AtlasReaderDelimiterMatch.expansion(json, selected: selected) { offset in
                        guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                        let window = source.transport.window(source.handle, offset, 4)
                        guard !flag.isCanceled else { throw AtlasReaderError.canceled }
                        return try AtlasReaderPage.decode(window, info: original, request: .window(offset: offset, bytes: 4))
                    }
                }
            }, onCancel: { flag.cancel(); source.cancel() })
            try Task.checkCancellation()
            guard session === source, operation == ticket, !flag.isCanceled,
                  info?.identity.matches(original.identity) == true else { throw AtlasReaderError.canceled }
            cancellation = nil
            return result
        } catch {
            if operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// A newer selection may cancel only its own in-flight work. It cannot
    /// interrupt a subsequent explicit navigation, query or desk operation.
    func cancelTextSelection() {
        guard let activeTextSelection, activeTextSelection == operation else { return }
        cancel()
    }

    func read(_ request: AtlasReaderRequest) async throws -> AtlasReaderPage {
        guard let session, let info else { throw AtlasReaderError.unavailable }
        // Reject invalid navigation before canceling an admitted operation.
        try request.validate(capturedBytes: info.identity.capturedBytes)
        try validateSelection(request)
        if case .position = request, session.transport.position == nil { throw AtlasReaderError.unavailable }
        let outline = outlineTransport
        let search = searchTransport
        let references = session.transport.references
        cancel()
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                let json: String?
                switch request {
                case .window(let offset, let bytes):
                    json = session.transport.window(session.handle, offset, bytes)
                case .lines(let first, let count, let bytes):
                    json = session.transport.lines(session.handle, first, count, bytes)
                case .position(let line, let column, let kind, let bytes):
                    guard let position = session.transport.position else { throw AtlasReaderError.unavailable }
                    json = position(session.handle, line, column, kind.abi, bytes)
                case .hit(let target):
                    guard let search else { throw AtlasReaderError.unavailable }
                    json = search.hit(session.handle, target.generation, target.index, AtlasReaderHitTarget.contextBytes)
                case .symbol(let target):
                    guard let outline else { throw AtlasReaderError.unavailable }
                    json = outline.symbol(session.handle, target.generation, target.symbol.id, AtlasOutlineTarget.contextBytes)
                case .reference(let target):
                    guard let references else { throw AtlasReaderError.unavailable }
                    json = references.reference(session.handle, target.generation, target.occurrence.id,
                        AtlasReferenceTarget.contextBytes)
                }
                return try AtlasReaderPage.decode(json, info: info, request: request)
            }
            guard self.session === session, operation == ticket, !flag.isCanceled,
                  !Task.isCancelled else { throw AtlasReaderError.canceled }
            // A host may revoke rows while foreign work is draining without
            // canceling unrelated source work. Recheck authority at delivery.
            try validateSelection(request)
            cancellation = nil
            return page
        } catch {
            if self.session === session, operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    private func validateSelection(_ request: AtlasReaderRequest) throws {
        if case .hit(let target) = request {
            guard searchTransport != nil, let acceptedFind,
                  acceptedFind.target(at: Int(target.index)) == target else { throw AtlasReaderError.invalidInput }
        }
        if case .symbol(let target) = request {
            guard outlineTransport != nil, let acceptedOutline,
                  acceptedOutline.target(id: target.symbol.id) == target else {
                throw AtlasReaderError.invalidInput
            }
        }
        if case .reference(let target) = request {
            guard supportsReferences, let acceptedReferences,
                  acceptedReferences.target(id: target.occurrence.id) == target else {
                throw AtlasReaderError.invalidInput
            }
        }
    }

    /// Search the retained source, not the current disk file or only the visible
    /// page. Attempts consume generations even when canceled or refused later.
    func find(_ needle: String, options: AtlasReaderFindOptions = .init(),
              startAfter: UInt64 = 0, maxMatches: UInt64 = AtlasReaderFindReport.maxHits) async throws -> AtlasReaderFindReport {
        guard let session, let info, let search = searchTransport else { throw AtlasReaderError.unavailable }
        let options = options.effective
        let needle = try AtlasReaderFindReport.canonicalNeedle(needle, mode: options.mode)
        guard startAfter <= info.identity.capturedBytes,
              maxMatches > 0, maxMatches <= AtlasReaderFindReport.maxHits else { throw AtlasReaderError.invalidInput }
        if options.mode == .regex {
            guard supportsFindRegex else { throw AtlasReaderError.unavailable }
            guard info.identity.capturedBytes <= AtlasReaderFindReport.maximumRegexSourceBytes else {
                throw AtlasReaderError.engine("READER_REGEX_SOURCE_LIMIT")
            }
        } else if options.mode == .expression {
            guard supportsFindExpression else { throw AtlasReaderError.unavailable }
        } else if options.mode == .hexBytes {
            guard supportsFindBytes else { throw AtlasReaderError.unavailable }
        } else {
            guard startAfter == 0 || supportsFindPages,
                  options == .init() || supportsFindOptions else { throw AtlasReaderError.unavailable }
        }
        let (generation, overflow) = lastFindGeneration.addingReportingOverflow(1)
        guard !overflow else { throw AtlasReaderError.unavailable }
        lastFindGeneration = generation
        acceptedFind = nil
        cancel()
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let report = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                try AtlasReaderFindReport.decode(
                    search.performFind(session.handle, generation, needle, maxMatches,
                        info.identity.capturedBytes, options: options, startAfter: startAfter),
                    info: info, generation: generation, needle: needle, options: options,
                    startAfter: search.supportsPages(for: options.mode) ? startAfter : nil)
            }
            guard self.session === session, operation == ticket, !flag.isCanceled else { throw AtlasReaderError.canceled }
            guard report.retainedLimit <= maxMatches else { throw AtlasReaderError.invalidResponse }
            acceptedFind = report
            cancellation = nil
            return report
        } catch {
            if self.session === session, operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Build the shared extractor's bounded inventory over this same capture.
    /// Search and outline use independent counters, even when both equal one.
    func prepareOutline(language: AtlasOutlineLanguage = .automatic) async throws -> AtlasOutlinePage {
        guard let session, let info, let outline = outlineTransport else { throw AtlasReaderError.unavailable }
        let (generation, overflow) = lastOutlineGeneration.addingReportingOverflow(1)
        guard !overflow else { throw AtlasReaderError.unavailable }
        lastOutlineGeneration = generation
        resetOutline()
        cancel()
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                try AtlasOutlinePage.decode(
                    outline.prepare(session.handle, generation, language.engineName, AtlasOutlinePage.maxItems),
                    info: info, generation: generation, request: .initial, preparing: true, language: language)
            }
            guard self.session === session, operation == ticket, !flag.isCanceled else { throw AtlasReaderError.canceled }
            outlineInventory = page.inventory
            acceptedOutline = page
            cancellation = nil
            return page
        } catch {
            if self.session === session, operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Page/filter already-retained symbols. No additional source capture or
    /// extraction. Failed work cannot authorize rows for the attempted filter.
    func outlineSymbols(_ request: AtlasOutlinePageRequest) async throws -> AtlasOutlinePage {
        try request.validate()
        guard let session, let info, let outline = outlineTransport,
              let inventory = outlineInventory else { throw AtlasReaderError.unavailable }
        acceptedOutline = nil
        cancel()
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                try AtlasOutlinePage.decode(
                    outline.symbols(session.handle, inventory.generation, request.needle,
                        request.mode.code, request.start, request.limit),
                    info: info, generation: inventory.generation, request: request, inventory: inventory)
            }
            guard self.session === session, operation == ticket, !flag.isCanceled,
                  outlineInventory?.matches(inventory) == true else { throw AtlasReaderError.canceled }
            acceptedOutline = page
            cancellation = nil
            return page
        } catch {
            if self.session === session, operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Whole-token text candidates are independent of literal Find and language
    /// outlines. Attempts never recycle generations, including canceled work.
    /// The old Rust inventory may survive a failed attempt, but it cannot regain
    /// native activation authority from an ambiguous canceled delivery.
    func prepareReferences(_ name: String, caseSensitive: Bool = true,
        window: AtlasReferenceWindowRequest? = nil) async throws -> AtlasReferencePage {
        guard let session, let info, let references = session.transport.references else {
            throw AtlasReaderError.unavailable
        }
        try AtlasReferencePage.validateName(name)
        let hasWindows = references.prepareWindow != nil || references.prepareMatchingWindow != nil
        guard (window == nil || hasWindows), (caseSensitive || references.prepareMatchingWindow != nil) else {
            throw AtlasReaderError.unavailable
        }
        let requestedWindow = window ?? (hasWindows
            ? AtlasReferenceWindowRequest(offset: 0, countAllMatches: true) : nil)
        guard info.identity.capturedBytes <= AtlasReferencePage.sourceLimit else {
            throw AtlasReaderError.engine("REFERENCE_SOURCE_LIMIT")
        }
        let (generation, overflow) = lastReferenceGeneration.addingReportingOverflow(1)
        guard !overflow else { throw AtlasReaderError.unavailable }
        lastReferenceGeneration = generation
        resetReferences()
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                let json: String?
                if let requestedWindow, let prepare = references.prepareMatchingWindow {
                    json = prepare(session.handle, generation, name, AtlasReferencePage.maxItems,
                        caseSensitive, requestedWindow.countAllMatches, requestedWindow.offset)
                } else if let requestedWindow, let prepare = references.prepareWindow {
                    json = prepare(session.handle, generation, name, AtlasReferencePage.maxItems,
                        requestedWindow.countAllMatches, requestedWindow.offset)
                } else {
                    json = references.prepare(session.handle, generation, name, AtlasReferencePage.maxItems)
                }
                return try AtlasReferencePage.decode(json, info: info, generation: generation, name: name,
                    request: .initial, preparing: true, window: requestedWindow, caseSensitive: caseSensitive)
            }
            guard self.session === session, operation == ticket, !flag.isCanceled,
                  !Task.isCancelled else { throw AtlasReaderError.canceled }
            referenceInventory = page.inventory
            acceptedReferences = page
            cancellation = nil
            return page
        } catch {
            if self.session === session, operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Page the retained occurrence inventory without rescanning or reading a
    /// live pathname. Returned IDs keep their original meaning across pages.
    func referencePage(_ request: AtlasReferencePageRequest) async throws -> AtlasReferencePage {
        try request.validate()
        guard let session, let info, let references = session.transport.references,
              let inventory = referenceInventory else { throw AtlasReaderError.unavailable }
        acceptedReferences = nil
        cancel()
        let ticket = UUID(), flag = AtlasSearchCancellation()
        operation = ticket; cancellation = flag
        do {
            let page = try await io.perform(cancellation: flag, keepingAlive: [session]) {
                try AtlasReferencePage.decode(
                    references.page(session.handle, inventory.generation, request.start, request.limit),
                    info: info, generation: inventory.generation, name: inventory.name,
                    request: request, inventory: inventory, caseSensitive: inventory.caseSensitive)
            }
            guard self.session === session, operation == ticket, !flag.isCanceled,
                  !Task.isCancelled, referenceInventory?.matches(inventory) == true else {
                throw AtlasReaderError.canceled
            }
            acceptedReferences = page
            cancellation = nil
            return page
        } catch {
            if self.session === session, operation == ticket { cancellation = nil }
            throw Self.readerError(error)
        }
    }

    /// Document parsing, paging, provenance and copy share the retained source
    /// handle and its bounded I/O lane. The optional capability stays inert for
    /// source-only hosts. Admission precedes cancellation so invalid requests
    /// cannot interrupt valid work or discard the currently accepted document.
    func document(_ request: AtlasReaderDocumentRequest) async throws -> AtlasReaderDocumentResult {
        guard !Task.isCancelled else { throw AtlasReaderError.canceled }
        guard let session, let info, let document = documentTransport else {
            throw AtlasReaderError.unavailable
        }
        var job = try documentState.admit(request, info: info)
        job.imageSource = documentImageSource
        // Capture an immutable descriptor for the worker's Sendable closure.
        let admitted = job
        cancel()
        activeDocumentJob = job
        let ticket = UUID()
        operation = ticket
        let flag = AtlasSearchCancellation()
        cancellation = flag
        do {
            let result = try await withTaskCancellationHandler(operation: {
                try await io.perform(cancellation: flag, keepingAlive: [session]) {
                    try admitted.execute(document, canceled: { flag.isCanceled })
                }
            }, onCancel: { flag.cancel(); session.cancel() })
            guard self.session === session, operation == ticket, !flag.isCanceled,
                  !Task.isCancelled else {
                throw AtlasReaderError.canceled
            }
            // A reflow, replacement, or independently revoked page cannot lend
            // its authority to a delayed source/copy/heading response.
            try documentState.accept(result, job: job)
            activeDocumentJob = nil
            cancellation = nil
            return result
        } catch {
            documentState.abandon(job)
            if self.session === session, operation == ticket {
                activeDocumentJob = nil
                cancellation = nil
            }
            throw Self.readerError(error)
        }
    }

    /// Retire preview authority synchronously before scheduling a reflow. This
    /// never resets the document generation or borrows search/outline authority.
    func revokeDocument() {
        if activeDocumentJob != nil { cancel() }
        documentState.revoke()
    }

    /// Revoke native rows, not source/search state or the bounded Rust index.
    func revokeOutlinePage() { acceptedOutline = nil }
    func resetOutline() { acceptedOutline = nil; outlineInventory = nil }
    func revokeReferencePage() { acceptedReferences = nil }
    func resetReferences() { acceptedReferences = nil; referenceInventory = nil }

    /// Revoke native activation authority without evicting captured source or
    /// interrupting unrelated byte/line navigation. The host cancels active
    /// query work separately when editing its query context.
    func clearFind() { acceptedFind = nil }

    func cancel() {
        activeTextSelection = nil
        if let job = activeDocumentJob { documentState.abandon(job) }
        activeDocumentJob = nil
        operation = UUID()
        cancellation?.cancel()
        cancellation = nil
        if let pendingSession { pendingSession.cancel() }
        else { session?.cancel() }
        pendingSession = nil
        stagedCapture = nil
        io.cancel()
    }

    func close() {
        cancel()
        info = nil
        acceptedFind = nil
        resetOutline()
        resetReferences()
        // Counters belong to this coordinator, not a capture. Old query
        // targets must not become current after close/open of identical bytes.
        documentState.close()
        documentImageSource = nil
        session = nil
    }

    private static func readerError(_ error: Error) -> AtlasReaderError {
        if let error = error as? AtlasReaderError { return error }
        if error is CancellationError { return .canceled }
        if let error = error as? AtlasProjectIOError, case .canceled = error { return .canceled }
        return .unavailable
    }
}

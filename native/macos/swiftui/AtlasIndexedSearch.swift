import Foundation

/// C-boundary injection only. The Rust atlas owns discovery, capture, trigrams,
/// fallback verification and byte ranges. No native matcher or persisted cache.
struct AtlasIndexedSearchTransport: Sendable {
    let create: @Sendable () -> UInt64
    let open: @Sendable (UInt64, String, AtlasSearchCancellation) throws -> String?
    let indexBegin: @Sendable (UInt64, UInt64) throws -> String?
    let indexStep: @Sendable (UInt64, UInt64, AtlasSearchCancellation) throws -> String?
    let queryBegin: @Sendable (UInt64, UInt64, UInt64, String) throws -> String?
    let queryStep: @Sendable (UInt64, UInt64, AtlasSearchCancellation) throws -> String?
    let page: @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?
    let sourceReader: AtlasIndexedSource.Import
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    /// Absent only for legacy transports, which may serve all-files requests.
    var scopedQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope) throws -> String?)? = nil
    var pathScopedQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope, AtlasSearchPathScope) throws -> String?)? = nil
    /// Absent legacy transports must refuse insensitive requests before I/O.
    var matchingQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope, AtlasSearchPathScope, Bool) throws -> String?)? = nil
    /// Capture admission is independent from query filtering. A legacy builder
    /// can prepare only the all-files workspace; never widen an initial scope.
    var scopedIndexBegin: (@Sendable (UInt64, UInt64, AtlasSearchFileScope, AtlasSearchPathScope) throws -> String?)? = nil
    /// Expressions are parsed and verified by the shared engine. The source
    /// capture scope is unchanged; syntax filters narrow only this query.
    var expressionQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope, AtlasSearchPathScope, Bool) throws -> String?)? = nil
    /// Existing exact-text callers opt into counting when this capability exists.
    /// Explicit count requests never fall back to a row-limited query.
    var countedQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope, AtlasSearchPathScope, Bool) throws -> String?)? = nil
    var countedExpressionQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope, AtlasSearchPathScope, Bool) throws -> String?)? = nil
    /// Regex scans the same retained captures without using literal postings.
    /// Always counts completed members and retains a bounded result window.
    var regexQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope,
        AtlasSearchPathScope, UInt64) throws -> String?)? = nil
    /// Structural extraction borrows this same index's immutable captures.
    /// Missing capability must refuse before discovery or source capture.
    var structureQueryBegin: (@Sendable (UInt64, UInt64, UInt64, AtlasSearchMode, AtlasSearchNameMode,
        String, AtlasSearchFileScope, AtlasSearchPathScope) throws -> String?)? = nil
    /// A bounded result window reruns verification over this same immutable
    /// index. The Bool arguments are case-sensitive, expression and count-all.
    var windowQueryBegin: (@Sendable (UInt64, UInt64, UInt64, String, AtlasSearchFileScope,
        AtlasSearchPathScope, Bool, Bool, Bool, UInt64) throws -> String?)? = nil
    /// Structural result windows retain extractor evidence and matching policy
    /// while borrowing the same immutable captures as the first result window.
    var structureWindowQueryBegin: (@Sendable (UInt64, UInt64, UInt64, AtlasSearchMode, AtlasSearchNameMode,
        String, AtlasSearchFileScope, AtlasSearchPathScope, Bool, UInt64) throws -> String?)? = nil
    /// Additive matching capabilities keep legacy structural callers exact.
    /// The final Bool is match-case; window Bools are match-case and count-all.
    var matchingStructureQueryBegin: (@Sendable (UInt64, UInt64, UInt64, AtlasSearchMode, AtlasSearchNameMode,
        String, AtlasSearchFileScope, AtlasSearchPathScope, Bool) throws -> String?)? = nil
    var matchingStructureWindowQueryBegin: (@Sendable (UInt64, UInt64, UInt64, AtlasSearchMode, AtlasSearchNameMode,
        String, AtlasSearchFileScope, AtlasSearchPathScope, Bool, Bool, UInt64) throws -> String?)? = nil
    /// Legacy openers retain repository-rules defaults; explicit opt-in must
    /// never silently reuse their narrower discovery universe.
    var openWithPolicy: (@Sendable (UInt64, String, AtlasDiscoveryPolicy, AtlasSearchCancellation) throws -> String?)? = nil
    /// Independently bounded directory discovery under the unchanged root grant.
    var openDirectoryWithPolicy: (@Sendable (UInt64, String, AtlasSearchCatalogScope,
        AtlasDiscoveryPolicy, AtlasSearchCancellation) throws -> String?)? = nil
    /// Direct exact-file discovery never enumerates its siblings or changes grants.
    var openFileWithPolicy: (@Sendable (UInt64, String, AtlasSearchCatalogScope,
        AtlasDiscoveryPolicy, AtlasSearchCancellation) throws -> String?)? = nil

    func hasPolicyOpener(for scope: AtlasSearchCatalogScope) -> Bool {
        switch scope.kind {
        case .workspace: return openWithPolicy != nil
        case .directory: return openDirectoryWithPolicy != nil
        case .file: return openFileWithPolicy != nil
        }
    }
}

/// A completed retained source index, without an admitted text query. A links
/// browser can borrow its captures while keeping the same bounded capture
/// builder, immutable provenance and worker-only owner used by search.
struct AtlasPreparedIndex: Sendable {
    let owner: AtlasSearchCaptureOwner
    let basis: AtlasIndexedBasis
    let root: String
}

/// An explicit captured-index session. The app serializes run() on its existing
/// one-active/one-newest search coordinator. A concurrent caller is refused,
/// never added to an unbounded queue. Construction is inert. Replace this owner
/// on refresh/root-grant changes: selected sources pin the old immutable index.
/// Completed preparation steps survive query edits; an uncertain foreign step
/// retires the private builder. No partial index is advertised as queryable.
final class AtlasIndexedSearch: @unchecked Sendable {
    private final class Session {
        let id = UUID()
        let owner: AtlasSearchCaptureOwner
        let root: String
        let grant: ObjectIdentifier?
        let basis: AtlasIndexedBasis
        let discoveryPolicy: AtlasDiscoveryPolicy
        var lastGeneration: UInt64
        init(owner: AtlasSearchCaptureOwner, root: String, grant: ObjectIdentifier?, basis: AtlasIndexedBasis,
             discoveryPolicy: AtlasDiscoveryPolicy) {
            self.owner = owner; self.root = root; self.grant = grant; self.basis = basis
            self.discoveryPolicy = discoveryPolicy
            lastGeneration = basis.index
        }
    }
    /// Only the last validated receipt is resumable. The actual source bytes
    /// and builder remain in Rust, bounded by the existing per-index quotas.
    private final class Preparation {
        let owner: AtlasSearchCaptureOwner
        let root: String
        let grant: ObjectIdentifier?
        let handle, layout: UInt64
        let files: Int
        let discovery: Bool
        let discoveryPolicy: AtlasDiscoveryPolicy
        let policyReceipt: String?
        let catalogReceipt: AtlasSearchCatalogReceipt
        var page: AtlasIndexBuildPage
        init(owner: AtlasSearchCaptureOwner, root: String, grant: ObjectIdentifier?, handle: UInt64,
             layout: UInt64, files: Int, discovery: Bool, page: AtlasIndexBuildPage,
             discoveryPolicy: AtlasDiscoveryPolicy, policyReceipt: String?, catalogReceipt: AtlasSearchCatalogReceipt) {
            self.owner = owner; self.root = root; self.grant = grant; self.handle = handle
            self.layout = layout; self.files = files; self.discovery = discovery; self.page = page
            self.discoveryPolicy = discoveryPolicy; self.policyReceipt = policyReceipt
            self.catalogReceipt = catalogReceipt
        }
    }
    private let transport: AtlasIndexedSearchTransport
    private let serial = NSLock()
    private var cached: Session?
    private var preparing: Preparation?
    init(transport: AtlasIndexedSearchTransport) { self.transport = transport }

    func prepare(root: String, scope: AtlasSearchFileScope = .all,
                 pathScope: AtlasSearchPathScope = .workspace,
                 discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules,
                 catalogScope: AtlasSearchCatalogScope = .workspace,
                 cancellation: AtlasSearchCancellation, access: AtlasSearchAccessLease,
                 progress: @Sendable (AtlasSearchReport) -> Void) throws -> AtlasPreparedIndex {
        guard !root.isEmpty, root.utf8.count <= 16_384, !root.utf8.contains(0) else {
            throw AtlasSearchError.invalidRequest
        }
        try check(cancellation)
        guard serial.try() else { throw AtlasSearchError.unavailable }
        defer { serial.unlock() }
        guard catalogScope.isWorkspace || transport.hasPolicyOpener(for: catalogScope) else {
            throw AtlasSearchError.unsupportedCatalogScope
        }
        guard pathScope.isContained(in: catalogScope) else { throw AtlasSearchError.invalidCatalogScope }
        guard discoveryPolicy == .repositoryRules || transport.hasPolicyOpener(for: catalogScope) else {
            throw AtlasSearchError.unsupportedDiscoveryPolicy
        }
        // Preparation promises this exact capture population. A cached broad
        // index cannot satisfy an unsupported narrower capture request.
        if transport.scopedIndexBegin == nil {
            guard pathScope.isWorkspace else { throw AtlasSearchError.invalidPathScope }
            guard scope.isAll else { throw AtlasSearchError.invalidScope }
        }
        let grant = access.reference.map(ObjectIdentifier.init)
        if cached.map({ $0.root.utf8.elementsEqual(root.utf8) && $0.grant == grant
            && $0.discoveryPolicy == discoveryPolicy && $0.basis.catalogReceipt.scope == catalogScope
            && $0.basis.captureScope.fileScope == scope && $0.basis.captureScope.pathScope == pathScope }) != true {
            cached = nil
            cached = try build(root: root, scope: scope, pathScope: pathScope, discoveryPolicy: discoveryPolicy,
                catalogScope: catalogScope,
                mode: .text, nameMode: .contains, caseSensitive: true, requiresExactCaptureScope: true,
                access: access, cancellation: cancellation, progress: progress)
        }
        try check(cancellation)
        guard let cached else { throw AtlasSearchError.unavailable }
        return AtlasPreparedIndex(owner: cached.owner, basis: cached.basis, root: cached.root)
    }

    func run(root: String, query: String, cancellation: AtlasSearchCancellation,
             access: AtlasSearchAccessLease, progress: @Sendable (AtlasSearchReport) -> Void) throws -> AtlasSearchReport {
        try runScoped(input: AtlasSearchInput(root: root, query: query), cancellation: cancellation,
            access: access, progress: progress)
    }

    func runScoped(input: AtlasSearchInput, cancellation: AtlasSearchCancellation,
                   access: AtlasSearchAccessLease, progress: @Sendable (AtlasSearchReport) -> Void) throws -> AtlasSearchReport {
        if input.mode == .regex {
            guard transport.regexQueryBegin != nil else { throw AtlasSearchError.unsupportedRegexRoute }
        }
        let root = input.root, query = input.query, scope = input.fileScope, pathScope = input.pathScope
        guard input.catalogScope.isWorkspace || transport.hasPolicyOpener(for: input.catalogScope) else {
            throw AtlasSearchError.unsupportedCatalogScope
        }
        guard input.discoveryPolicy == .repositoryRules || transport.hasPolicyOpener(for: input.catalogScope) else {
            throw AtlasSearchError.unsupportedDiscoveryPolicy
        }
        let usesWindows = input.mode == .regex ? transport.regexQueryBegin != nil
            : input.mode.isTextual ? transport.windowQueryBegin != nil
            : (transport.matchingStructureWindowQueryBegin != nil
                || (input.caseSensitive && transport.structureWindowQueryBegin != nil))
        let resultOffset: UInt64? = usesWindows ? (input.resultWindow?.offset ?? 0) : nil
        let countAllMatches = input.countsIndexedMatches(
            supportsCounting: transport.countedQueryBegin != nil || usesWindows)
        if let requested = input.resultWindow {
            guard usesWindows, !requested.source.isLive,
                  requested.source.matches(input, countAllMatches: countAllMatches) else {
                throw AtlasSearchError.invalidRequest
            }
        }
        if input.mode == .regex {
            guard input.caseSensitive, countAllMatches else { throw AtlasSearchError.invalidRequest }
        } else if !input.mode.isTextual {
            guard input.caseSensitive || transport.matchingStructureQueryBegin != nil
                || transport.matchingStructureWindowQueryBegin != nil else { throw AtlasSearchError.unsupportedMatching }
            guard usesWindows || transport.matchingStructureQueryBegin != nil
                || transport.structureQueryBegin != nil else { throw AtlasSearchError.unavailable }
            guard !countAllMatches || usesWindows else { throw AtlasSearchError.unsupportedCounting }
        } else if usesWindows {
            // This single capability admits every textual query policy.
        } else if countAllMatches {
            guard input.mode == .expression ? transport.countedExpressionQueryBegin != nil
                : transport.countedQueryBegin != nil else { throw AtlasSearchError.unsupportedCounting }
        } else if input.mode == .expression {
            guard transport.expressionQueryBegin != nil else { throw AtlasSearchError.unavailable }
        } else if !input.caseSensitive {
            guard transport.matchingQueryBegin != nil else { throw AtlasSearchError.unsupportedMatching }
        } else if pathScope.isWorkspace {
            guard scope.isAll || transport.scopedQueryBegin != nil else { throw AtlasSearchError.invalidScope }
        } else {
            guard transport.pathScopedQueryBegin != nil else { throw AtlasSearchError.invalidPathScope }
        }
        try check(cancellation)
        guard serial.try() else { throw AtlasSearchError.unavailable }
        defer { serial.unlock() }
        do {
            let grant = access.reference.map(ObjectIdentifier.init)
            let reused = cached.map { $0.root.utf8.elementsEqual(root.utf8) && $0.grant == grant
                && $0.discoveryPolicy == input.discoveryPolicy && $0.basis.catalogReceipt.scope == input.catalogScope } == true
            if let requested = input.resultWindow {
                // A page request may never recapture an edited live tree or
                // borrow another root/grant's equally numbered index.
                guard reused, cached?.id == requested.source.index else { throw AtlasSearchError.unavailable }
            }
            if !reused {
                cached = nil
                // Publish a successfully finished index before the next cancel
                // gate. Cancellation can suppress query delivery, not make an
                // acknowledged complete source universe need another capture.
                cached = try build(root: root, scope: scope, pathScope: pathScope,
                    discoveryPolicy: input.discoveryPolicy, catalogScope: input.catalogScope,
                    mode: input.mode, nameMode: input.nameMode, caseSensitive: input.caseSensitive,
                    access: access, cancellation: cancellation, progress: progress)
            }
            guard let session = cached else { throw AtlasSearchError.unavailable }
            let (generation, overflow) = session.lastGeneration.addingReportingOverflow(1)
            guard !overflow else { throw AtlasSearchError.identityExhausted }
            session.lastGeneration = generation // Failed/canceled attempts cannot reuse a query ID.
            let basis = session.basis, owner = session.owner
            try check(cancellation)
            let began = try owner.call { handle -> String? in
                if input.mode == .regex {
                    guard let regex = transport.regexQueryBegin else { throw AtlasSearchError.unsupportedRegexRoute }
                    return try regex(handle, generation, basis.index, query, scope, pathScope, resultOffset ?? 0)
                }
                if !input.mode.isTextual {
                    if let window = transport.matchingStructureWindowQueryBegin {
                        return try window(handle, generation, basis.index, input.mode, input.nameMode,
                            query, scope, pathScope, input.caseSensitive, countAllMatches, resultOffset ?? 0)
                    }
                    if input.caseSensitive, let window = transport.structureWindowQueryBegin {
                        return try window(handle, generation, basis.index, input.mode, input.nameMode,
                            query, scope, pathScope, countAllMatches, resultOffset ?? 0)
                    }
                    if let structure = transport.matchingStructureQueryBegin {
                        return try structure(handle, generation, basis.index, input.mode, input.nameMode,
                            query, scope, pathScope, input.caseSensitive)
                    }
                    guard input.caseSensitive, let structure = transport.structureQueryBegin else { throw AtlasSearchError.unavailable }
                    return try structure(handle, generation, basis.index, input.mode, input.nameMode, query, scope, pathScope)
                }
                if let window = transport.windowQueryBegin {
                    return try window(handle, generation, basis.index, query, scope, pathScope,
                        input.caseSensitive, input.mode == .expression, countAllMatches, resultOffset ?? 0)
                }
                if countAllMatches {
                    let counted = input.mode == .expression ? transport.countedExpressionQueryBegin
                        : transport.countedQueryBegin
                    guard let counted else { throw AtlasSearchError.unsupportedCounting }
                    return try counted(handle, generation, basis.index, query, scope, pathScope, input.caseSensitive)
                }
                if input.mode == .expression {
                    guard let expression = transport.expressionQueryBegin else { throw AtlasSearchError.unavailable }
                    return try expression(handle, generation, basis.index, query, scope, pathScope, input.caseSensitive)
                }
                if !input.caseSensitive {
                    guard let matching = transport.matchingQueryBegin else { throw AtlasSearchError.unsupportedMatching }
                    return try matching(handle, generation, basis.index, query, scope, pathScope, input.caseSensitive)
                }
                if !pathScope.isWorkspace {
                    guard let scoped = transport.pathScopedQueryBegin else { throw AtlasSearchError.invalidPathScope }
                    return try scoped(handle, generation, basis.index, query, scope, pathScope)
                }
                if scope.isAll { return try transport.queryBegin(handle, generation, basis.index, query) }
                guard let scoped = transport.scopedQueryBegin else { throw AtlasSearchError.invalidScope }
                return try scoped(handle, generation, basis.index, query, scope)
            }
            var page = try AtlasIndexedQueryPage(began,
                basis: basis, generation: generation, needle: query, scope: scope, pathScope: pathScope,
                caseSensitive: input.caseSensitive, mode: input.mode, nameMode: input.nameMode,
                countAllMatches: countAllMatches, resultOffset: resultOffset,
                command: input.mode == .regex ? "begin-indexed-regex" : !input.mode.isTextual ? "begin-indexed-structure"
                    : (input.mode == .expression ? "begin-indexed-expression" : "begin-indexed"))
            var result = AtlasIndexedAccumulator()
            var lastPublished = -Double.infinity
            var publishedHits = 0
            while true {
                try check(cancellation)
                try result.head(page, basis: basis)
                while result.hits.count < page.state.retained {
                    try check(cancellation)
                    let start = result.hits.count
                    let tail = try AtlasIndexedQueryPage(owner.call { try transport.page($0, generation, UInt64(start), 128) },
                        basis: basis, generation: generation, needle: query, scope: scope, pathScope: pathScope,
                        caseSensitive: input.caseSensitive, mode: input.mode, nameMode: input.nameMode,
                        countAllMatches: countAllMatches, resultOffset: resultOffset, command: "page")
                    try result.append(tail, start: start, limit: 128)
                }
                let state = page.state
                let capture = result.hits.isEmpty ? nil : AtlasIndexedSource.capture(owner: owner, basis: basis,
                    root: root, needle: page.expression?.primaryNeedle ?? query, hits: result.hits,
                    caseSensitive: input.caseSensitive, mode: input.mode,
                    importReader: transport.sourceReader)
                let window: AtlasSearchResultWindow? = usesWindows ? state.resultWindow.map { receipt in
                    AtlasSearchResultWindow(source: AtlasSearchResultWindowSource(index: session.id,
                        input: input, countAllMatches: countAllMatches),
                        offset: receipt.offset, skipped: receipt.skipped, retained: state.retained,
                        hasMore: receipt.hasMore, nextOffset: receipt.next, covered: receipt.covered)
                } : nil
                let report = AtlasSearchReport(hits: result.hits.map(\.hit), complete: state.complete,
                    truncated: state.truncated, unavailableFiles: state.unavailable,
                    unsupportedFiles: state.structureCoverage?.unsupportedFiles ?? 0,
                    matchesSeen: state.matches, countAllMatches: state.countAllMatches,
                    matchCountComplete: state.matchCountComplete,
                    progress: AtlasSearchProgress(isRunning: state.running, examinedFiles: state.examined, cataloguedFiles: state.eligible),
                    streamID: result.id, capture: capture,
                    indexStatus: AtlasSearchIndexStatus(building: false, reused: reused,
                        capturedFiles: basis.capturedFiles, capturedBytes: basis.sourceBytes,
                        skippedFiles: state.skipped, verifiedFiles: state.scanned, verificationBytes: state.verificationBytes,
                        captureFileScope: basis.captureScope.fileScope, capturePathScope: basis.captureScope.pathScope,
                        captureEligibleFiles: basis.captureScope.eligibleFiles,
                        captureMissingVisibleFiles: basis.captureScope.visibleMissingFiles,
                        uncapturedFiles: state.eligible - (state.expression?.excludedFiles ?? 0) - state.captured - state.captureUnavailable),
                    fileScope: scope, excludedFiles: basis.files - state.eligible, pathScope: pathScope,
                    mode: input.mode, nameMode: input.nameMode, structureCoverage: state.structureCoverage,
                    caseSensitive: input.caseSensitive, visibleMissingFiles: state.visibleMissing,
                    expression: state.expression, discoveryPolicy: input.discoveryPolicy,
                    catalogScope: basis.catalogReceipt.scope, discoveryCoverage: basis.catalogReceipt.discoveryCoverage,
                    resultWindow: window, regex: state.regex)
                try check(cancellation)
                if !state.running { return report }
                let now = ProcessInfo.processInfo.systemUptime
                if now - lastPublished >= 0.1 || (publishedHits == 0 && !result.hits.isEmpty) {
                    progress(report); lastPublished = now; publishedHits = result.hits.count
                }
                try check(cancellation)
                page = try AtlasIndexedQueryPage(owner.call { try transport.queryStep($0, generation, cancellation) },
                    basis: basis, generation: generation, needle: query, scope: scope, pathScope: pathScope,
                    caseSensitive: input.caseSensitive, mode: input.mode, nameMode: input.nameMode,
                    countAllMatches: countAllMatches, resultOffset: resultOffset, command: "step")
            }
        } catch {
            if cancellation.isCanceled { throw AtlasSearchError.canceled }
            if let error = error as? AtlasSearchError { throw error }
            throw AtlasSearchError.invalidResponse
        }
    }

    private func beginBuild(root: String, scope: AtlasSearchFileScope, pathScope: AtlasSearchPathScope,
                            discoveryPolicy: AtlasDiscoveryPolicy, catalogScope: AtlasSearchCatalogScope,
                            access: AtlasSearchAccessLease,
                            cancellation: AtlasSearchCancellation) throws -> Preparation {
        if transport.scopedIndexBegin == nil {
            guard pathScope.isWorkspace else { throw AtlasSearchError.invalidPathScope }
            guard scope.isAll else { throw AtlasSearchError.invalidScope }
        }
        let owner = try AtlasSearchCaptureOwner(create: transport.create, close: transport.close,
            retirementFailed: transport.retirementFailed)
        let handle = owner.call { $0 }
        owner.retainAccess(access)
        try check(cancellation)
        let opened = try AtlasIndexWire.decode(owner.call { handle in
            switch catalogScope.kind {
            case .file:
                guard let open = transport.openFileWithPolicy else { throw AtlasSearchError.unsupportedCatalogScope }
                return try open(handle, root, catalogScope, discoveryPolicy, cancellation)
            case .directory:
                guard let open = transport.openDirectoryWithPolicy else { throw AtlasSearchError.unsupportedCatalogScope }
                return try open(handle, root, catalogScope, discoveryPolicy, cancellation)
            case .workspace:
                if let open = transport.openWithPolicy { return try open(handle, root, discoveryPolicy, cancellation) }
                return try transport.open(handle, root, cancellation)
            }
        })
        try opened.header(schema: "fcb.atlas-session/1", command: "info", owner: handle)
        let policyReceipt = try opened.optionalText("discovery_policy")
        if let policyReceipt {
            guard discoveryPolicy.admitsAtlasReceipt(policyReceipt) else { throw AtlasIndexWire.invalid() }
        } else if !catalogScope.isWorkspace || transport.openWithPolicy != nil { throw AtlasIndexWire.invalid() }
        let catalogReceipt = try opened.catalogReceipt(scope: catalogScope)
        let files = try opened.count("catalogued_files", upTo: catalogScope.kind == .file ? 1 : AtlasSearchPathScope.maximumVisibleFiles)
        let discovery = try opened.flag("discovery_complete"), layout = try opened.number("layout_revision")
        guard layout > 0, try opened.text("scope") == "all", try opened.number("workspace_files") == UInt64(files),
              try opened.text("retention") == "frozen-catalog-and-spatial-index" else { throw AtlasIndexWire.invalid() }
        try check(cancellation)
        let page = try AtlasIndexBuildPage(owner.call { handle in
            if let scoped = transport.scopedIndexBegin { return try scoped(handle, 1, scope, pathScope) }
            return try transport.indexBegin(handle, 1)
        }, owner: handle, layout: layout, files: files, discovery: discovery,
            scope: scope, pathScope: pathScope, requiresCaptureEcho: transport.scopedIndexBegin != nil,
            policyReceipt: policyReceipt, catalogReceipt: catalogReceipt, command: "index-begin")
        guard page.steps == 0, page.examined == 0, page.bytes == 0, page.readBytes == 0, page.running else { throw AtlasIndexWire.invalid() }
        return Preparation(owner: owner, root: root, grant: access.reference.map(ObjectIdentifier.init),
            handle: handle, layout: layout, files: files, discovery: discovery, page: page,
            discoveryPolicy: discoveryPolicy, policyReceipt: policyReceipt, catalogReceipt: catalogReceipt)
    }

    private func build(root: String, scope: AtlasSearchFileScope, pathScope: AtlasSearchPathScope,
                       discoveryPolicy: AtlasDiscoveryPolicy, catalogScope: AtlasSearchCatalogScope,
                       mode: AtlasSearchMode, nameMode: AtlasSearchNameMode, caseSensitive: Bool,
                       requiresExactCaptureScope: Bool = false,
                       access: AtlasSearchAccessLease, cancellation: AtlasSearchCancellation,
                       progress: @Sendable (AtlasSearchReport) -> Void) throws -> Session {
        let grant = access.reference.map(ObjectIdentifier.init)
        // Query edits may resume their original capture and report uncovered
        // members. Explicit preparation instead admits the requested population,
        // including when a differently scoped capture paused after a valid step.
        if preparing.map({ $0.root.utf8.elementsEqual(root.utf8) && $0.grant == grant
            && $0.discoveryPolicy == discoveryPolicy && $0.catalogReceipt.scope == catalogScope
            && (!requiresExactCaptureScope || ($0.page.captureScope.fileScope == scope
                && $0.page.captureScope.pathScope == pathScope)) }) != true {
            preparing = nil
            preparing = try beginBuild(root: root, scope: scope, pathScope: pathScope,
                discoveryPolicy: discoveryPolicy, catalogScope: catalogScope, access: access, cancellation: cancellation)
        }
        guard let preparation = preparing else { throw AtlasSearchError.unavailable }
        // A replacement request gets a new report stream, even when it resumes
        // the same builder. Old-query row/selection authority is never reused.
        let stream = UUID()
        var lastPublished = -Double.infinity
        while preparation.page.running {
            try check(cancellation)
            let page = preparation.page
            let now = ProcessInfo.processInfo.systemUptime
            if now - lastPublished >= 0.1 {
                progress(AtlasSearchReport(hits: [], complete: false, truncated: false,
                    unavailableFiles: page.unavailable, unsupportedFiles: 0, matchesSeen: 0,
                    progress: AtlasSearchProgress(isRunning: true, examinedFiles: page.examined,
                        cataloguedFiles: page.captureScope.eligibleFiles),
                    streamID: stream, indexStatus: AtlasSearchIndexStatus(building: true, reused: false,
                        capturedFiles: page.captured, capturedBytes: page.bytes, skippedFiles: 0, verifiedFiles: 0, verificationBytes: 0,
                        captureFileScope: page.captureScope.fileScope, capturePathScope: page.captureScope.pathScope,
                        captureEligibleFiles: page.captureScope.eligibleFiles,
                        captureMissingVisibleFiles: page.captureScope.visibleMissingFiles),
                    fileScope: scope, pathScope: pathScope, mode: mode, nameMode: nameMode,
                    caseSensitive: caseSensitive, discoveryPolicy: discoveryPolicy, catalogScope: preparation.catalogReceipt.scope,
                    discoveryCoverage: preparation.catalogReceipt.discoveryCoverage))
                lastPublished = now
            }
            // Cancellation here leaves the last acknowledged Rust step intact.
            // It does not call atlas_cancel, whose epoch would retire the build.
            try check(cancellation)
            do {
                let next = try AtlasIndexBuildPage(preparation.owner.call { try transport.indexStep($0, 1, cancellation) },
                    owner: preparation.handle, layout: preparation.layout, files: preparation.files,
                    discovery: preparation.discovery, scope: page.captureScope.fileScope,
                    pathScope: page.captureScope.pathScope, requiresCaptureEcho: page.captureScope.hasEcho,
                    policyReceipt: preparation.policyReceipt, catalogReceipt: preparation.catalogReceipt, command: "index-step")
                guard next.captureScope == page.captureScope,
                      next.manifest == page.manifest, next.steps == page.steps + 1,
                      next.examined >= page.examined, next.examined <= page.examined + 1,
                      next.captured >= page.captured, next.unavailable >= page.unavailable,
                      next.indexed >= page.indexed, next.uncovered >= page.uncovered,
                      next.bytes >= page.bytes, next.readBytes >= page.readBytes else { throw AtlasIndexWire.invalid() }
                // An intact validated receipt establishes the completed step,
                // even if cancellation raced its return. Save before polling.
                preparation.page = next
            } catch {
                // A canceled/error/malformed foreign response cannot prove how
                // far Rust advanced. Retire it; never resume guessed progress.
                preparing = nil
                throw error
            }
        }
        let page = preparation.page
        guard let captureManifest = page.captureManifest else { throw AtlasIndexWire.invalid() }
        let basis = AtlasIndexedBasis(owner: preparation.handle, manifest: page.manifest, layout: preparation.layout, index: 1,
            captureManifest: captureManifest, files: preparation.files, capturedFiles: page.captured,
            unavailable: page.unavailable, pending: page.pending, sourceBytes: page.bytes,
            discoveryComplete: preparation.discovery, captureScope: page.captureScope,
            discoveryPolicyReceipt: preparation.policyReceipt, catalogReceipt: preparation.catalogReceipt)
        let session = Session(owner: preparation.owner, root: root, grant: grant, basis: basis,
            discoveryPolicy: discoveryPolicy)
        preparing = nil
        return session
    }
    private func check(_ flag: AtlasSearchCancellation) throws { if flag.isCanceled { throw AtlasSearchError.canceled } }
}

private struct AtlasIndexBuildPage {
    let manifest: UInt64
    let captureManifest: UInt64?
    let running: Bool
    let steps, captured, unavailable, examined, pending, indexed, uncovered: Int
    let bytes, readBytes: UInt64
    let captureScope: AtlasIndexedCaptureScope
    init(_ json: String?, owner: UInt64, layout: UInt64, files: Int, discovery: Bool,
         scope: AtlasSearchFileScope, pathScope: AtlasSearchPathScope, requiresCaptureEcho: Bool,
         policyReceipt: String?, catalogReceipt: AtlasSearchCatalogReceipt, command: String) throws {
        let w = try AtlasIndexWire.decode(json)
        try w.header(schema: "fcb.atlas-search/1", command: command, owner: owner)
        try w.validateDiscoveryPolicyReceipt(policyReceipt)
        try w.validateCatalogReceipt(catalogReceipt)
        manifest = try w.number("source_manifest")
        captureManifest = try w.optionalNumber("capture_manifest")
        captureScope = try AtlasIndexedCaptureScope(w, fileScope: scope, pathScope: pathScope,
            files: files, requiresEcho: requiresCaptureEcho)
        let eligible = captureScope.eligibleFiles
        running = try w.flag("index_build_in_progress")
        captured = try w.count("captured_files", upTo: min(eligible, 4096))
        unavailable = try w.count("unavailable_files", upTo: min(eligible, 4096))
        examined = try w.count("examined_files", upTo: min(eligible, 4096))
        pending = try w.count("pending_files", upTo: eligible)
        indexed = try w.count("indexed_files", upTo: captured)
        uncovered = try w.count("uncovered_files", upTo: captured)
        bytes = try w.number("indexed_source_bytes"); readBytes = try w.number("initial_source_bytes_read")
        steps = try w.count("build_steps", upTo: 4097)
        let stop = try w.optionalText("stop_reason")
        guard manifest > 0, try w.number("layout_revision") == layout, try w.number("index_generation") == 1,
              try w.text("scope") == "all", try w.number("workspace_files") == UInt64(files),
              captured + unavailable == examined, examined + pending == eligible, indexed + uncovered == captured,
              bytes <= 32 * 1024 * 1024, readBytes <= 32 * 1024 * 1024, bytes <= readBytes,
              try w.flag("capture_complete") == (!running && pending == 0 && unavailable == 0 && discovery
                  && captureScope.visibleMissingFiles == 0),
              running == (stop == nil) else { throw AtlasIndexWire.invalid() }
        if running {
            guard captureManifest == nil else { throw AtlasIndexWire.invalid() }
        } else {
            let (expected, overflow) = manifest.addingReportingOverflow(1)
            guard !overflow, captureManifest == expected,
                  try w.text("index_kind") == "retained-ephemeral-trigrams",
                  try w.text("source_observation") == "per-file-captures-not-atomic-workspace",
                  try w.flag("discovery_complete") == discovery,
                  ["all-files-examined", "file-limit", "source-byte-limit"].contains(stop ?? "") else { throw AtlasIndexWire.invalid() }
        }
    }
}

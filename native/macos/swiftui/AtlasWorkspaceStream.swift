import Foundation

enum AtlasWorkspaceStreamLimits {
    static let files: UInt64 = 20_000
    static let needleBytes = 1024
    static let hits: UInt64 = 256
    static let page: UInt64 = 32
    static let scanBytes: UInt64 = 256 * 1024 * 1024
    static let maximumScanBytes: UInt64 = 4 * 1024 * 1024 * 1024
    static let readCalls: UInt64 = 1_048_576
    static let regexWork = AtlasObservedReaderSearchLimits.regexWork
    static let maximumRegexWork = AtlasObservedReaderSearchLimits.maximumRegexWork
    static let responseBytes = 8 * 1024 * 1024
    static let contextBeforeBytes = AtlasRetainedSearchContext.beforeBytes
    static let contextAfterBytes = AtlasRetainedSearchContext.afterBytes
}

enum AtlasWorkspaceStreamMode: String, CaseIterable, Identifiable, Sendable {
    case text, hexBytes, expression, occurrences, regex
    var id: String { rawValue }
    var label: String {
        switch self {
        case .text: return "Text"
        case .hexBytes: return "Hex bytes"
        case .expression: return "Expression"
        case .occurrences: return "Occurrences"
        case .regex: return "Regex"
        }
    }
    var queryPrompt: String {
        switch self {
        case .text: return "Text to find"
        case .hexBytes: return "Byte pairs, e.g. 00 ff 41"
        case .expression: return "Text, required terms, -excluded, path: or lang:"
        case .occurrences: return "Whole identifier"
        case .regex: return "Regex, e.g. \\bTODO\\b|ERROR[^\\n]{0,120}"
        }
    }
    func wireMode(caseSensitive: Bool) -> String {
        switch self {
        case .text: return AtlasSearchText.wireMode(caseSensitive: caseSensitive)
        case .hexBytes: return "exact-raw-bytes"
        case .expression: return "decoded-text-expression"
        case .occurrences: return "whole-token-occurrences"
        case .regex: return "decoded-text-regex"
        }
    }
}

/// Immutable decoder policy for one project observation. Auto uses the shared
/// engine's BOM detection; explicit UTF-16 also admits files without a BOM.
enum AtlasWorkspaceStreamEncoding: String, CaseIterable, Identifiable, Sendable {
    case automatic = "auto", utf8, utf16le, utf16be
    var id: Self { self }
    var observed: AtlasObservedReaderEncoding? { AtlasObservedReaderEncoding(rawValue: rawValue) }
    var abi: UInt64 { observed?.abi ?? 0 }
    var label: String { observed?.label ?? "Auto (BOM)" }
}

/// Native input spelling only. The engine searches these original bytes and
/// owns all matching, counting and source-observation semantics.
enum AtlasWorkspaceStreamHex {
    static func bytes(_ draft: String) -> [UInt8]? {
        guard !draft.isEmpty, draft.utf8.count <= AtlasWorkspaceStreamLimits.needleBytes * 4 else { return nil }
        var bytes: [UInt8] = []
        var high: UInt8?
        for value in draft.utf8 {
            if value == 32 || value == 9 || value == 10 || value == 13 {
                guard high == nil else { return nil }
                continue
            }
            let digit: UInt8
            switch value {
            case 48...57: digit = value - 48
            case 65...70: digit = value - 55
            case 97...102: digit = value - 87
            default: return nil
            }
            if let first = high {
                guard bytes.count < AtlasWorkspaceStreamLimits.needleBytes else { return nil }
                bytes.append(first * 16 + digit); high = nil
            } else { high = digit }
        }
        return high == nil && !bytes.isEmpty ? bytes : nil
    }
}

enum AtlasWorkspaceStreamError: Error, Sendable {
    case invalidInput, unavailable, invalidResponse, canceled
    case engine(String)
    var message: String {
        switch self {
        case .invalidInput: return "Enter 1–1024 UTF-8 bytes without NUL for text modes, or 1–1024 complete hex byte pairs for Hex bytes, and choose a supported scan limit."
        case .unavailable: return "Large-file project search is unavailable. Close another search or refresh this file catalog."
        case .invalidResponse: return "The search response could not be verified. Previously accepted evidence is unchanged."
        case .canceled: return "Search canceled. Entered file work may still be draining."
        case .engine("STREAM_READ_INVALID_IDENTIFIER"):
            return "Enter one identifier without spaces or ASCII punctuation other than _ and $. An identifier cannot start with an ASCII digit."
        case .engine("REGEX_UNBOUNDED_MATCH"):
            return "Continuous Regex needs a finite maximum match length. Use bounded counts such as {1,80}; unbounded *, + and {m,} remain available in Search project Regex."
        case .engine(let code) where code.hasPrefix("REGEX_"):
            return "The Regex pattern could not be admitted (\(code)). Use the supported bounded syntax; previously retained evidence remains available."
        case .engine(let code) where code.hasPrefix("QUERY_"):
            return AtlasSearchError.query(code).message
        case .engine(let code): return "The requested search operation is unavailable (\(code))."
        }
    }
}

struct AtlasWorkspaceStreamRequest: Equatable, Sendable {
    /// The entered query. In Expression mode this is sent verbatim to the
    /// shared parser; the accepted receipt supplies the primary literal.
    let needle: String
    /// Nil for text modes. Raw requests retain both canonical hex for display
    /// and the exact counted bytes for the pointer-and-length ABI.
    let rawNeedle: [UInt8]?
    let maximumMatches, maximumScanBytes, maximumReadCalls: UInt64
    let pageStartAfter: UInt64
    let fileScope: AtlasSearchFileScope
    let pathScope: AtlasSearchPathScope
    let catalogScope: AtlasSearchCatalogScope?
    let countAllMatches: Bool
    let caseSensitive: Bool
    let mode: AtlasWorkspaceStreamMode
    let discoveryPolicy: AtlasDiscoveryPolicy
    let encoding: AtlasWorkspaceStreamEncoding
    let maximumRegexWork: UInt64
    var usesVariableWitnesses: Bool { mode == .regex || !caseSensitive }
    init(needle: String, maximumScanBytes: UInt64 = AtlasWorkspaceStreamLimits.scanBytes,
         maximumMatches: UInt64 = AtlasWorkspaceStreamLimits.hits,
         maximumReadCalls: UInt64 = AtlasWorkspaceStreamLimits.readCalls,
         fileScope: AtlasSearchFileScope = .all,
         pathScope: AtlasSearchPathScope = .workspace,
         countAllMatches: Bool = false, caseSensitive: Bool = true,
         mode: AtlasWorkspaceStreamMode = .text, pageStartAfter: UInt64 = 0,
         discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules,
         catalogScope: AtlasSearchCatalogScope? = nil,
         encoding: AtlasWorkspaceStreamEncoding = .automatic,
         maximumRegexWork: UInt64 = AtlasWorkspaceStreamLimits.regexWork) throws {
        let end = pageStartAfter.addingReportingOverflow(maximumMatches)
        let raw = mode == .hexBytes ? AtlasWorkspaceStreamHex.bytes(needle) : nil
        guard !end.overflow, end.partialValue < UInt64.max,
              (mode == .hexBytes ? raw != nil : (!needle.isEmpty
                && needle.utf8.count <= AtlasWorkspaceStreamLimits.needleBytes && !needle.utf8.contains(0))),
              (1...AtlasWorkspaceStreamLimits.hits).contains(maximumMatches),
              (1...AtlasWorkspaceStreamLimits.maximumScanBytes).contains(maximumScanBytes),
              (1...AtlasWorkspaceStreamLimits.readCalls).contains(maximumReadCalls),
              maximumRegexWork <= AtlasWorkspaceStreamLimits.maximumRegexWork,
              mode != .hexBytes || encoding == .automatic,
              catalogScope.map({ pathScope.isContained(in: $0) }) != false,
              discoveryPolicy == .repositoryRules || !pathScope.isVisible || catalogScope != nil else {
            throw AtlasWorkspaceStreamError.invalidInput
        }
        self.rawNeedle = raw
        self.needle = raw.map(AtlasObservedReaderWire.hex) ?? needle; self.maximumScanBytes = maximumScanBytes
        self.maximumMatches = maximumMatches; self.maximumReadCalls = maximumReadCalls
        self.fileScope = fileScope; self.pathScope = pathScope; self.catalogScope = catalogScope
        self.countAllMatches = mode == .expression || countAllMatches
        self.caseSensitive = mode == .hexBytes || mode == .regex || caseSensitive; self.mode = mode; self.pageStartAfter = pageStartAfter
        self.discoveryPolicy = discoveryPolicy; self.encoding = encoding
        self.maximumRegexWork = mode == .regex ? maximumRegexWork : AtlasWorkspaceStreamLimits.regexWork
    }
    static func == (a: Self, b: Self) -> Bool {
        a.needle.utf8.elementsEqual(b.needle.utf8) && a.rawNeedle == b.rawNeedle && a.maximumMatches == b.maximumMatches
            && a.maximumScanBytes == b.maximumScanBytes && a.maximumReadCalls == b.maximumReadCalls
            && a.fileScope == b.fileScope && a.pathScope == b.pathScope && a.catalogScope == b.catalogScope
            && a.countAllMatches == b.countAllMatches
            && a.caseSensitive == b.caseSensitive && a.mode == b.mode && a.pageStartAfter == b.pageStartAfter
            && a.discoveryPolicy == b.discoveryPolicy && a.encoding == b.encoding
            && a.maximumRegexWork == b.maximumRegexWork
    }
}

/// A cooperative stop keeps matches already proved by this search. It is
/// separate from cancellation, which revokes delivery and discards the attempt.
final class AtlasWorkspaceStreamStop: @unchecked Sendable {
    private let lock = NSLock()
    private var requested = false
    var isRequested: Bool { lock.lock(); defer { lock.unlock() }; return requested }
    func requestStop() { lock.lock(); requested = true; lock.unlock() }
}

struct AtlasWorkspaceStreamTransport: Sendable {
    /// Shared only by the app's native stream registries and their Desk importer.
    static let nativeDomain = UUID()
    var domain: UUID?
    typealias ProgressiveSearch = @Sendable (UInt64, AtlasWorkspaceStreamRequest,
        AtlasSearchCancellation, AtlasWorkspaceStreamStop, @Sendable (String) -> Void) throws -> String?
    let create: @Sendable () -> UInt64
    let open: @Sendable (UInt64, String, AtlasSearchCancellation) throws -> String?
    let search: @Sendable (UInt64, AtlasWorkspaceStreamRequest, AtlasSearchCancellation) throws -> String?
    let page: @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?
    let hit: @Sendable (UInt64, UInt64, UInt64) throws -> String?
    let clear: @Sendable (UInt64) throws -> String?
    let cancel: @Sendable (UInt64) -> Bool
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    let progressiveSearch: ProgressiveSearch?
    /// Catalog searches create an immutable, separately owned query. The
    /// revision is required when paging or selecting retained evidence.
    struct CatalogSearch: Sendable {
        /// Hosts schedule these bounded operations individually to pause without
        /// ending the engine's observation or discarding its active file.
        struct Incremental: Sendable {
            let open: @Sendable (UInt64, String, UInt64, AtlasWorkspaceStreamRequest) throws -> String?
            let advance: @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?
            let stop: @Sendable (UInt64, UInt64) throws -> String?
        }
        let search: @Sendable (UInt64, String, UInt64, AtlasWorkspaceStreamRequest,
            AtlasSearchCancellation, AtlasWorkspaceStreamStop, @Sendable (String) -> Void) throws -> String?
        let page: @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) throws -> String?
        let hit: @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?
        let incremental: Incremental?
        init(search: @escaping @Sendable (UInt64, String, UInt64, AtlasWorkspaceStreamRequest,
                AtlasSearchCancellation, AtlasWorkspaceStreamStop, @Sendable (String) -> Void) throws -> String?,
             page: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) throws -> String?,
             hit: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?,
             incremental: Incremental? = nil) {
            self.search = search; self.page = page; self.hit = hit; self.incremental = incremental
        }
    }
    let catalogSearch: CatalogSearch?
    let supportsDiscoveryPolicy: Bool
    let supportsExplicitEncoding: Bool
    /// A retained visible search opens this exact discovery universe once.
    /// Its policy cannot change without replacing the owning catalog.
    let retainedCatalogScope: AtlasSearchCatalogScope?
    let retainedDiscoveryPolicy: AtlasDiscoveryPolicy

    init(create: @escaping @Sendable () -> UInt64,
         open: @escaping @Sendable (UInt64, String, AtlasSearchCancellation) throws -> String?,
         search: @escaping @Sendable (UInt64, AtlasWorkspaceStreamRequest, AtlasSearchCancellation) throws -> String?,
         page: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?,
         hit: @escaping @Sendable (UInt64, UInt64, UInt64) throws -> String?,
         clear: @escaping @Sendable (UInt64) throws -> String?,
         cancel: @escaping @Sendable (UInt64) -> Bool,
         close: @escaping @Sendable (UInt64) -> Bool,
         retirementFailed: @escaping @Sendable () -> Void,
         progressiveSearch: ProgressiveSearch? = nil, catalogSearch: CatalogSearch? = nil,
         supportsDiscoveryPolicy: Bool = false, domain: UUID? = nil,
         retainedCatalogScope: AtlasSearchCatalogScope? = nil,
         retainedDiscoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules,
         supportsExplicitEncoding: Bool = false) {
        self.create = create; self.open = open; self.search = search; self.page = page
        self.hit = hit; self.clear = clear; self.cancel = cancel; self.close = close
        self.retirementFailed = retirementFailed; self.progressiveSearch = progressiveSearch
        self.catalogSearch = catalogSearch
        self.supportsDiscoveryPolicy = supportsDiscoveryPolicy; self.domain = domain
        self.supportsExplicitEncoding = supportsExplicitEncoding
        self.retainedCatalogScope = retainedCatalogScope; self.retainedDiscoveryPolicy = retainedDiscoveryPolicy
    }
}

struct AtlasWorkspaceStreamCatalog: Equatable, Sendable {
    let owner, files: UInt64
    let manifest, layout: UInt64?
    let root: String
    let discoveryComplete: Bool
    let discoveryReceipt: AtlasSearchCatalogReceipt?
    let discoveryPolicy: String?
    let requestedDiscoveryPolicy: AtlasDiscoveryPolicy
    var progressive: Bool { manifest == nil && layout == nil }
    /// This is readiness to search a granted root, not a discovery receipt.
    /// Membership is established by the catalog search's subsequent responses.
    static func ready(owner: UInt64, root: String) throws -> Self {
        guard owner > 0 else { throw AtlasWorkspaceStreamError.unavailable }
        guard root.utf8.first == 47, root.utf8.count <= AtlasObservedReaderLimits.maximumPathBytes,
              !root.utf8.contains(0) else { throw AtlasWorkspaceStreamError.invalidInput }
        return Self(owner: owner, files: 0, manifest: nil, layout: nil, root: root, discoveryComplete: false,
            discoveryReceipt: nil, discoveryPolicy: nil, requestedDiscoveryPolicy: .repositoryRules)
    }
    static func == (a: Self, b: Self) -> Bool {
        a.owner == b.owner && a.manifest == b.manifest && a.layout == b.layout && a.files == b.files
            && a.discoveryComplete == b.discoveryComplete && a.root.utf8.elementsEqual(b.root.utf8)
            && a.discoveryReceipt == b.discoveryReceipt && a.discoveryPolicy == b.discoveryPolicy
            && a.requestedDiscoveryPolicy == b.requestedDiscoveryPolicy
    }
    static func decode(_ json: String?, owner: UInt64,
        catalogScope: AtlasSearchCatalogScope? = nil,
        discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules) throws -> Self {
        let w = try AtlasWorkspaceStreamWire.read(json, owner: owner)
        do {
            try w.header(schema: "fcb.atlas-session/1", command: "info", owner: owner)
            let layout = try w.number("layout_revision"), files = try w.number("catalogued_files")
            let manifest = try w.number("source_manifest"), rawRoot = try w.object("root_path").pathBytes()
            guard let root = String(bytes: rawRoot, encoding: .utf8), manifest > 0,
                  layout > 0, files <= AtlasWorkspaceStreamLimits.files,
                  try w.number("workspace_files") == files, try w.text("scope") == "all",
                  try w.text("retention") == "frozen-catalog-and-spatial-index" else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            _ = try AtlasObservedReaderInput(root: root, relativePath: [120])
            let receipt: AtlasSearchCatalogReceipt?
            let policy: String?
            if let catalogScope {
                guard catalogScope.kind != .file || files <= 1 else { throw AtlasWorkspaceStreamError.invalidResponse }
                receipt = try w.catalogReceipt(scope: catalogScope)
                policy = try w.retainedDiscoveryPolicy(discoveryPolicy)
            } else {
                receipt = nil; policy = nil
            }
            return Self(owner: owner, files: files, manifest: manifest, layout: layout, root: root,
                discoveryComplete: try w.flag("discovery_complete"), discoveryReceipt: receipt,
                discoveryPolicy: policy, requestedDiscoveryPolicy: discoveryPolicy)
        } catch { throw AtlasWorkspaceStreamError.invalidResponse }
    }
}

struct AtlasWorkspaceStreamIdentity: Equatable, Sendable {
    let owner: UInt64
    let manifest, layout: UInt64?
    let generation: UInt64
    let root: [UInt8]
    let capturesContext: Bool
    var progressive: Bool { manifest == nil && layout == nil }
    var schema: String { progressive ? "fcb.catalog-stream/1" : "fcb.atlas-stream-search/1" }
}

/// Immutable parser and path-filter evidence for this query generation. Swift
/// validates the engine's receipt and never parses expression syntax itself.
struct AtlasWorkspaceStreamExpression: Equatable, Sendable {
    let query, primaryNeedle: String
    let scopeFiles, excludedFiles: UInt64
    static func == (a: Self, b: Self) -> Bool {
        a.query.utf8.elementsEqual(b.query.utf8) && a.primaryNeedle.utf8.elementsEqual(b.primaryNeedle.utf8)
            && a.scopeFiles == b.scopeFiles && a.excludedFiles == b.excludedFiles
    }
}

/// Immutable engine semantics plus cumulative work for this query observation.
/// No native matcher is used to reinterpret the pattern or its exact witnesses.
struct AtlasWorkspaceStreamRegex: Equatable, Sendable {
    let pattern: String
    let transitions, maximumWork: UInt64
    static func == (a: Self, b: Self) -> Bool {
        a.pattern.utf8.elementsEqual(b.pattern.utf8)
            && a.transitions == b.transitions && a.maximumWork == b.maximumWork
    }
}

struct AtlasWorkspaceStreamSummary: Equatable, Sendable {
    let identity: AtlasWorkspaceStreamIdentity
    let revision: UInt64?
    let request: AtlasWorkspaceStreamRequest
    let catalogReceipt: AtlasSearchCatalogReceipt?
    let primaryNeedle: String
    let expression: AtlasWorkspaceStreamExpression?
    let regex: AtlasWorkspaceStreamRegex?
    let discoveryComplete, complete, matchCountComplete, truncated: Bool
    /// Terminal scan and idle host are different: a paused observation keeps
    /// its source cursor, limits and revision, with completeness still false.
    let terminal: Bool
    let discoveryMore: Bool
    let pendingCataloguedFiles: UInt64
    let skippedMatches: UInt64
    let pageHasMoreMatches: Bool
    let stop: String?
    let discoveryPolicy: String
    let excludedEntries: UInt64
    let eligibleFiles, excludedFiles, missingVisibleFiles: UInt64
    let cataloguedFiles, examinedFiles, unexaminedFiles, incompleteFiles, unavailableFiles, unsupportedFiles, failedFiles, matchingFiles: UInt64
    let retainedMatchingFiles, retainedHits, matchesSeen, payloadBytes, scannedBytes, readCalls, interruptedCalls, peakBufferBytes, witnessBytes: UInt64
    let contextBytes: UInt64
    var searchedFiles: UInt64 { expression?.scopeFiles ?? eligibleFiles }

    var retainedRangeLabel: String {
        guard retainedHits > 0 else { return "No retained matches; \(skippedMatches) occurrences skipped" }
        return "Matches \(request.pageStartAfter + 1)–\(request.pageStartAfter + retainedHits) retained"
    }
    var nextStartAfter: UInt64? {
        pageHasMoreMatches && retainedHits > 0 ? request.pageStartAfter + retainedHits : nil
    }
    var countLabel: String {
        if request.pageStartAfter > 0 {
            let total = matchCountComplete ? "\(matchesSeen) matches observed" : "At least \(matchesSeen) matches observed"
            return retainedRangeLabel + "; " + total + (complete ? "" : " · partial search")
        }
        if matchCountComplete {
            let total = "\(matchesSeen) matches in \(matchingFiles) observed files"
            return truncated ? total + "; first \(retainedHits) retained" : total
        }
        if request.countAllMatches {
            return "At least \(matchesSeen) matches in \(matchingFiles) observed files; \(retainedHits) retained · partial search"
        }
        if truncated { return "At least \(matchesSeen) matches; first \(retainedHits) retained" }
        return "\(retainedHits) retained matches · partial search"
    }
    var coverage: String {
        var result = request.mode == .regex
            ? "Case-sensitive Regex with finite match lengths and leftmost-longest nonoverlapping matches. Anchors and boundaries describe the complete observed stream, including across reads and pauses. "
            : request.mode == .hexBytes ? "Exact original-byte matching; no text decoding or character-boundary restriction. " : request.mode == .occurrences
            ? (request.caseSensitive ? "Exact whole-identifier text candidates, including comments and literals; no compiler resolution. "
                : "Unicode lowercase whole-identifier text candidates, including comments and literals; no canonical normalization, full case folding or compiler resolution. ")
            : (request.caseSensitive ? "Exact text matching. " : "Unicode lowercase matching without canonical normalization or full case folding. ")
        if let expression {
            result += "Expression counts and highlights the primary literal; required and excluded terms were checked against the same completed file observation. \(expression.excludedFiles) of \(eligibleFiles) location/type-eligible files excluded by expression path or language filters. "
        }
        if request.mode != .hexBytes {
            result += request.encoding == .automatic
                ? "Decoder: Auto (UTF-8 or BOM-declared UTF-16). "
                : "Requested decoder: \(request.encoding.label), including files without a BOM. "
        }
        result += "Examined \(examinedFiles) of \(searchedFiles) search-eligible files; \(excludedFiles) catalogued files excluded by location or file type. \(unexaminedFiles) search-eligible files remain unexamined, \(incompleteFiles) incomplete (\(unavailableFiles) unavailable, \(unsupportedFiles) unsupported text, \(failedFiles) failed reads). "
        if identity.progressive {
            result += "\(cataloguedFiles) files discovered so far; \(pendingCataloguedFiles) await scope admission. "
            if discoveryMore { result += "Discovery is still open; the total project file count is unknown. " }
        }
        result += "Scanned \(scannedBytes) bytes; read \(payloadBytes) bytes in \(readCalls) calls. "
        if let regex {
            result += "Regex work: \(regex.transitions) of \(regex.maximumWork) units across all files. "
        }
        if request.pageStartAfter > 0 {
            result += "This new scan skipped \(skippedMatches) of \(request.pageStartAfter) requested occurrences. "
            result += "Files may differ from an earlier scan; these results are a separate observation. "
        }
        if request.countAllMatches && truncated {
            result += "\(retainedRangeLabel) in \(retainedMatchingFiles) files; counts include omitted matches. "
        }
        if missingVisibleFiles > 0 { result += "\(missingVisibleFiles) requested atlas files are absent from this search catalog. " }
        if !discoveryComplete && !discoveryMore { result += "Discovery is incomplete; additional project files may be absent. " }
        switch stop {
        case "match-limit": result += "The result limit stopped the scan. "
        case "byte-limit": result += "The total byte limit stopped the scan. "
        case "read-call-limit": result += "The read-call limit stopped the scan. "
        case "regex-work-limit": result += "The Regex work limit stopped the scan; confirmed prefix matches remain available and later match starts are unsearched. "
        case "user-stopped":
            result += request.mode == .expression
                ? "Stopped at your request; matches from completed expression observations were kept. The unfinished file cannot establish all required and excluded terms, so its matches remain unconfirmed. "
                : "Stopped at your request; proved matches from completed files and the unfinished file's observed prefix were kept. Remaining input was not searched, and incomplete files do not claim end of input. "
        case "discovery-unavailable": result += "Discovery could not continue; additional project files may be absent. "
        default: break
        }
        return result + "Discovery policy: \(discoveryPolicy); \(excludedEntries) excluded entries (files or directories). Files were observed separately, without an atomic workspace snapshot. "
            + (identity.capturesContext
                ? "Matching bytes and bounded surrounding excerpts are retained from those same observations. Excerpt completeness is separate from search coverage."
                : "Only matching literal bytes are retained.")
    }

    fileprivate static func decode(_ w: AtlasWorkspaceStreamWire, catalog: AtlasWorkspaceStreamCatalog,
                                   root: String, request: AtlasWorkspaceStreamRequest, terminal: Bool = true) throws -> Self {
        let identity = try w.streamIdentity(owner: catalog.owner, root: root,
            caseSensitive: request.caseSensitive, mode: request.mode, progressive: catalog.progressive)
        let revision = catalog.progressive ? try w.number("revision") : nil
        let pending = catalog.progressive ? try w.number("pending_catalogued_files") : 0
        let discoveryMore = catalog.progressive ? try w.flag("discovery_more") : false
        let limit = try w.object("limits")
        let files = try w.number("catalogued_files"), examined = try w.number("files_examined")
        let unexamined = try w.number("files_unexamined"), incomplete = try w.number("incomplete_files")
        let unavailable = try w.number("unavailable_files"), matching = try w.number("matching_files")
        let unsupported = try w.number("unsupported_files"), failed = try w.number("failed_files")
        let policy = try w.text("discovery_policy"), excluded = try w.number("excluded_entries")
        try w.discoveryPolicy(request: request, progressive: catalog.progressive,
            retainedPolicy: catalog.discoveryReceipt == nil ? nil : catalog.requestedDiscoveryPolicy)
        try w.requestedEncoding(request: request, progressive: catalog.progressive)
        if let expected = catalog.discoveryReceipt {
            guard request.catalogScope == expected.scope, request.pathScope.isContained(in: expected.scope),
                  try w.catalogReceipt(scope: expected.scope) == expected,
                  catalog.discoveryPolicy == policy else { throw AtlasWorkspaceStreamError.invalidResponse }
        } else if request.catalogScope != nil {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let retained = try w.number("retained_hits"), seen = try w.number("matches_seen")
        let payload = try w.number("payload_bytes_read"), scanned = try w.number("scanned_input_bytes")
        let calls = try w.number("read_calls"), interrupted = try w.number("interrupted_read_calls")
        let peak = try w.number("peak_input_buffer_bytes"), witnesses = try w.number("retained_witness_bytes")
        let contexts = identity.capturesContext ? try w.number("retained_context_bytes") : 0
        if identity.capturesContext {
            guard try limit.number("context_before_bytes") == AtlasWorkspaceStreamLimits.contextBeforeBytes,
                  try limit.number("context_after_bytes") == AtlasWorkspaceStreamLimits.contextAfterBytes,
                  contexts >= retained,
                  contexts <= AtlasWorkspaceStreamLimits.hits * (UInt64(AtlasWorkspaceStreamLimits.needleBytes * 12)
                    + AtlasWorkspaceStreamLimits.contextBeforeBytes + AtlasWorkspaceStreamLimits.contextAfterBytes) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        let discovery = try w.flag("discovery_complete"), complete = try w.flag("search_complete")
        let truncated = try w.flag("truncated"), stop = try w.optionalText("stop_reason")
        let counting = try w.countCoverage(request: request, complete: complete, matchingFiles: matching)
        let window = try w.matchWindow(request: request, seen: seen, retained: retained)
        let retainedFiles = counting.retainedFiles
        let scope = try w.scopeCoverage(request: request, catalogued: files, complete: complete,
            progressive: catalog.progressive)
        let primary = try w.primaryNeedle(request: request)
        let expression = try w.expressionCoverage(request: request, primary: primary, eligible: scope.eligible)
        let regex = try w.regexCoverage(request: request)
        let searchedFiles = expression?.scopeFiles ?? scope.eligible
        guard identity.layout == catalog.layout, identity.manifest == catalog.manifest,
              catalog.progressive || (files == catalog.files && discovery == catalog.discoveryComplete),
              pending <= files, !discovery || !discoveryMore,
              !policy.isEmpty, policy.utf8.count <= 256,
              policy.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }),
              try limit.number("max_matches") == request.maximumMatches,
              try limit.number("max_scan_bytes") == request.maximumScanBytes,
              try limit.number("max_read_calls") == request.maximumReadCalls,
              examined <= searchedFiles, unexamined == searchedFiles - examined, incomplete <= examined,
              unavailable <= incomplete, unsupported <= incomplete - unavailable,
              failed <= incomplete - unavailable - unsupported, matching <= examined, matching <= seen,
              retainedFiles <= matching, retainedFiles <= retained,
              (retained == 0) == (retainedFiles == 0), (seen == 0) == (matching == 0),
              retained <= request.maximumMatches, retained <= seen, seen <= scanned,
              regex == nil || seen == 0 || regex!.transitions > 0,
              stop == nil || ["match-limit", "byte-limit", "read-call-limit", "user-stopped"].contains(stop!)
                || (request.mode == .regex && stop == "regex-work-limit")
                || (catalog.progressive && stop == "discovery-unavailable"),
              terminal || (stop == nil && !complete),
              truncated == (seen > retained),
              !window.hasMore || retained == request.maximumMatches,
              payload <= request.maximumScanBytes, scanned <= payload,
              calls <= request.maximumReadCalls, interrupted <= calls,
              payload == 0 || calls > 0, peak <= min(payload, 16 * 1024),
              witnesses >= (request.usesVariableWitnesses ? retained : retainedFiles),
              witnesses <= (request.mode == .hexBytes ? retainedFiles * UInt64(request.rawNeedle?.count ?? 0)
                : request.mode == .regex ? retained * AtlasObservedReaderSearchLimits.regexWitnessBytes
                : request.caseSensitive ? retainedFiles * UInt64(primary.utf8.count * 2)
                : retained * UInt64(primary.utf8.count * 12)),
              request.mode != .hexBytes || unsupported == 0,
              stop != "byte-limit" || payload == request.maximumScanBytes,
              stop != "read-call-limit" || calls == request.maximumReadCalls,
              stop != "regex-work-limit" || (regex != nil && regex?.transitions == regex?.maximumWork),
              complete == (terminal && discovery && !discoveryMore && pending == 0
                && scope.missing == 0 && unexamined == 0 && incomplete == 0 && stop == nil) else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        if catalog.progressive {
            guard let revision, revision > 0, try w.number("progress_sequence") == revision,
                  try w.flag("more") == !terminal else { throw AtlasWorkspaceStreamError.invalidResponse }
        }
        if request.countAllMatches {
            guard stop != "match-limit" else { throw AtlasWorkspaceStreamError.invalidResponse }
        } else {
            guard matching - retainedFiles <= window.skipped + (window.hasMore ? 1 : 0),
                  window.hasMore == (stop == "match-limit"),
                  seen == window.skipped + retained + (window.hasMore ? 1 : 0), terminal || !window.hasMore else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        return Self(identity: identity, revision: revision, request: request, catalogReceipt: catalog.discoveryReceipt,
            primaryNeedle: primary, expression: expression, regex: regex,
            discoveryComplete: discovery, complete: complete,
            matchCountComplete: counting.complete, truncated: truncated,
            terminal: terminal,
            discoveryMore: discoveryMore, pendingCataloguedFiles: pending,
            skippedMatches: window.skipped, pageHasMoreMatches: window.hasMore, stop: stop,
            discoveryPolicy: policy, excludedEntries: excluded,
            eligibleFiles: scope.eligible, excludedFiles: scope.excluded, missingVisibleFiles: scope.missing,
            cataloguedFiles: files, examinedFiles: examined,
            unexaminedFiles: unexamined, incompleteFiles: incomplete, unavailableFiles: unavailable,
            unsupportedFiles: unsupported, failedFiles: failed,
            matchingFiles: matching, retainedMatchingFiles: retainedFiles,
            retainedHits: retained, matchesSeen: seen, payloadBytes: payload,
            scannedBytes: scanned, readCalls: calls, interruptedCalls: interrupted, peakBufferBytes: peak,
            witnessBytes: witnesses, contextBytes: contexts)
    }
}

struct AtlasWorkspaceStreamHit: Equatable, Identifiable, Sendable {
    let index, occurrence, file: UInt64
    let node: UInt64?
    let revision: UInt64
    let path: [UInt8]
    let displayPath: String
    let range: AtlasObservedByteRange
    /// A raw byte query has no decoder. Nil is accepted only with the explicit
    /// raw-bytes wire tag and original-byte query/witness proof.
    let encoding: AtlasObservedReaderEncoding?
    var isRaw: Bool { encoding == nil }
    var encodingLabel: String { encoding?.label ?? "original bytes" }
    let observedLength: UInt64
    let finalLength: UInt64?
    let consistency, state, witnessSHA256: String
    let complete: Bool
    let context: AtlasRetainedSearchContext?
    var id: UInt64 { index }
    static func == (a: Self, b: Self) -> Bool {
        a.index == b.index && a.occurrence == b.occurrence && a.file == b.file && a.node == b.node
            && a.revision == b.revision && a.path == b.path && a.displayPath.utf8.elementsEqual(b.displayPath.utf8)
            && a.range == b.range && a.encoding == b.encoding && a.observedLength == b.observedLength
            && a.finalLength == b.finalLength && a.consistency == b.consistency && a.state == b.state
            && a.witnessSHA256 == b.witnessSHA256 && a.complete == b.complete && a.context == b.context
    }
    fileprivate func sameFile(as other: Self) -> Bool {
        file == other.file && node == other.node && revision == other.revision && path == other.path
            && encoding == other.encoding && observedLength == other.observedLength && finalLength == other.finalLength
            && consistency == other.consistency && state == other.state && complete == other.complete
    }
    fileprivate static func decode(_ w: AtlasWorkspaceStreamWire, root: String,
                                   summary: AtlasWorkspaceStreamSummary) throws -> Self {
        let index = try w.number("index"), occurrence = try w.number("occurrence_id")
        let file = try w.number("file_id"), revision = try w.number("source_revision")
        let node: UInt64?
        if summary.identity.progressive {
            guard !w.fields.contains(AtlasWorkspaceStreamWire.Key("node_ordinal")) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            node = nil
        } else { node = try w.number("node_ordinal") }
        let path = try w.object("path"), raw = try path.pathBytes()
        _ = try AtlasObservedReaderInput(root: root, relativePath: raw)
        guard summary.request.fileScope.admitsRawPath(raw), summary.request.pathScope.admitsRawPath(raw) else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let original = try w.object("original_range")
        let range = try AtlasObservedByteRange(start: original.number("start"), end: original.number("end"))
        let encoding: AtlasObservedReaderEncoding?
        if summary.request.mode == .hexBytes {
            guard try w.text("encoding") == "raw-bytes" else { throw AtlasWorkspaceStreamError.invalidResponse }
            encoding = nil
        } else {
            guard let decoded = AtlasObservedReaderEncoding(rawValue: try w.text("encoding")),
                  summary.request.encoding == .automatic || summary.request.encoding.observed == decoded else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            encoding = decoded
        }
        let length = try w.number("observed_length"), final = try w.optionalNumber("final_observed_length")
        let consistency = try w.text("consistency"), state = try w.text("file_state")
        let complete = try w.flag("file_complete"), digest = try w.text("witness_sha256")
        guard index < summary.retainedHits, occurrence > 0, occurrence <= summary.request.pageStartAfter + index + 1,
              file > 0, revision > 0,
              (encoding.map({ summary.request.mode == .regex
                ? AtlasObservedReaderSearchRequest.validRegexWitnessRange(range, encoding: $0)
                : AtlasObservedReaderSearchRequest.validWitnessRange(range, needle: summary.primaryNeedle,
                    encoding: $0, caseSensitive: summary.request.caseSensitive) })
                ?? (range.count == UInt64(summary.request.rawNeedle?.count ?? 0) && range.count > 0)),
              range.end <= length, range.end <= summary.scannedBytes,
              encoding == nil || encoding == .utf8 || range.start % 2 == 0,
              ["complete-observed-input", "match-limit", "byte-limit", "read-call-limit", "short-read", "failed", "user-stopped"].contains(state)
                || (summary.request.mode == .regex && ["work-limit", "unsupported-text"].contains(state)),
              state != "unsupported-text" || summary.unsupportedFiles > 0,
              state != "user-stopped" || (summary.stop == "user-stopped" && summary.incompleteFiles > 0),
              summary.request.mode != .expression || state == "complete-observed-input",
              ["unchanged-metadata-not-atomic", "changed-during-read", "short-read", "metadata-unavailable"].contains(consistency),
              consistency != "unchanged-metadata-not-atomic" || final == length,
              complete == (state == "complete-observed-input" && consistency == "unchanged-metadata-not-atomic"),
              AtlasObservedReaderWire.validHex(digest, bytes: 32) else { throw AtlasWorkspaceStreamError.invalidResponse }
        let context: AtlasRetainedSearchContext?
        if summary.identity.capturesContext {
            let wire = try w.fields.decode(AtlasRetainedSearchContext.Wire.self, forKey: AtlasWorkspaceStreamWire.Key("context"))
            let retained: AtlasRetainedSearchContext
            if let encoding {
                retained = try AtlasRetainedSearchContext.decode(wire, matched: range,
                    observedLength: length, encoding: encoding, caseSensitive: summary.request.caseSensitive,
                    primary: summary.primaryNeedle, regex: summary.request.mode == .regex)
            } else {
                retained = try decodeRawContext(wire, matched: range, length: length, needle: summary.primaryNeedle)
            }
            guard retained.originalRange.end <= summary.payloadBytes else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            context = retained
        } else {
            guard !w.fields.contains(AtlasWorkspaceStreamWire.Key("context")) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            context = nil
        }
        return Self(index: index, occurrence: occurrence, file: file, node: node, revision: revision,
            path: raw, displayPath: try path.text("display"), range: range, encoding: encoding,
            observedLength: length, finalLength: final, consistency: consistency, state: state,
            witnessSHA256: digest, complete: complete, context: context)
    }

    /// Raw context is independent of text projection, so a BOM, malformed
    /// sequence or partial code unit keeps its exact witness and surrounding
    /// bytes without inventing a decoded spelling or source encoding.
    private static func decodeRawContext(_ w: AtlasRetainedSearchContext.Wire,
        matched: AtlasObservedByteRange, length: UInt64, needle: String) throws -> AtlasRetainedSearchContext {
        let requested = w.requested_range, original = w.original_range
        guard matched.end <= length, w.state == "retained", w.match_range == matched,
              requested.start == matched.start - min(matched.start, AtlasRetainedSearchContext.beforeBytes),
              requested.end == matched.end + min(length - matched.end, AtlasRetainedSearchContext.afterBytes),
              requested.contains(original), original.start == requested.start, original.contains(matched),
              original.count <= UInt64(AtlasWorkspaceStreamLimits.needleBytes)
                + AtlasRetainedSearchContext.beforeBytes + AtlasRetainedSearchContext.afterBytes,
              w.complete == (requested == original),
              AtlasObservedReaderWire.validHex(w.original_hex, bytes: original.count),
              let digest = w.extent_sha256, AtlasObservedReaderWire.validHex(digest, bytes: 32),
              w.text == nil, w.text_original_range == nil, w.match_decoded_range == nil,
              w.text_has_replacements == nil, w.text_unavailable_reason == "encoding-unavailable" else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let context = AtlasRetainedSearchContext(requestedRange: requested, originalRange: original,
            complete: w.complete, originalHex: w.original_hex, text: nil, textRange: nil,
            matchedTextRange: nil, hasReplacements: nil, unavailableReason: w.text_unavailable_reason,
            extentSHA256: digest)
        guard context.containsWitness(needle, at: matched) else { throw AtlasWorkspaceStreamError.invalidResponse }
        return context
    }
}

struct AtlasWorkspaceStreamTarget: Equatable, Sendable {
    let identity: AtlasWorkspaceStreamIdentity
    let hit: AtlasWorkspaceStreamHit

    func belongs(to identity: AtlasWorkspaceStreamIdentity, rows: [AtlasWorkspaceStreamHit]) -> Bool {
        self.identity == identity && hit.index < UInt64(rows.count) && rows[Int(hit.index)] == hit
    }
}

struct AtlasWorkspaceStreamPage: Sendable {
    let summary: AtlasWorkspaceStreamSummary
    let offset: UInt64
    let next: UInt64?
    let hits: [AtlasWorkspaceStreamHit]
    static func decode(_ json: String?, catalog: AtlasWorkspaceStreamCatalog, root: String,
                       request: AtlasWorkspaceStreamRequest, previous: AtlasWorkspaceStreamSummary? = nil,
                       offset: UInt64 = 0, requireTerminal: Bool = false,
                       allowPaused: Bool = false) throws -> Self {
        let w = try AtlasWorkspaceStreamWire.read(json, owner: catalog.owner)
        do {
            let terminal = allowPaused && catalog.progressive ? try w.flag("terminal") : true
            guard !allowPaused || catalog.progressive else { throw AtlasWorkspaceStreamError.invalidResponse }
            try w.terminalState(expected: terminal, required: allowPaused || requireTerminal || request.mode != .text)
            if !terminal { try w.retainedSelectionState() }
            return try decode(w, catalog: catalog, root: root, request: request,
                command: catalog.progressive ? "page" : previous == nil ? "search" : "page",
                terminal: terminal, previous: previous, offset: offset)
        } catch { throw AtlasWorkspaceStreamError.invalidResponse }
    }

    /// One individually scheduled engine operation. The host must stop advancing
    /// before retaining the complete revision as an actionable paused report.
    static func decodeCatalogStep(_ json: String?, command: String,
        catalog: AtlasWorkspaceStreamCatalog, request: AtlasWorkspaceStreamRequest) throws -> Self {
        let w = try AtlasWorkspaceStreamWire.read(json, owner: catalog.owner)
        do {
            guard catalog.progressive, ["info", "advance", "stop"].contains(command) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            let terminal = try w.flag("terminal")
            try w.terminalState(expected: terminal, required: true)
            try w.retainedSelectionState()
            let page = try decode(w, catalog: catalog, root: catalog.root, request: request,
                command: command, terminal: terminal)
            _ = try AtlasWorkspaceStreamReport.validatePrefix(page.hits, summary: page.summary)
            return page
        } catch { throw AtlasWorkspaceStreamError.invalidResponse }
    }

    fileprivate static func decode(_ w: AtlasWorkspaceStreamWire, catalog: AtlasWorkspaceStreamCatalog,
        root: String, request: AtlasWorkspaceStreamRequest, command: String, terminal: Bool,
        previous: AtlasWorkspaceStreamSummary? = nil, offset: UInt64 = 0) throws -> Self {
        try w.header(schema: catalog.progressive ? "fcb.catalog-stream/1" : "fcb.atlas-stream-search/1",
            command: command, owner: catalog.owner)
        let observedRoot: String
        if catalog.progressive {
            // The open receipt establishes the canonical root for an alias.
            // Progress continuity and immutable subsequent pages must keep it.
            let raw = try w.object("root_path").pathBytes()
            guard let canonical = String(bytes: raw, encoding: .utf8) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            _ = try AtlasObservedReaderInput(root: canonical, relativePath: [120])
            observedRoot = canonical
        } else { observedRoot = root }
        let summary = try AtlasWorkspaceStreamSummary.decode(w, catalog: catalog, root: observedRoot,
            request: request, terminal: terminal)
        let rows = try w.rows("hits", limit: Int(AtlasWorkspaceStreamLimits.page))
        let count = try w.number("page_count"), next = try w.optionalNumber("next_offset")
        guard previous == nil || previous == summary, offset <= summary.retainedHits,
              try w.number("page_offset") == offset, count == UInt64(rows.count),
              count == min(AtlasWorkspaceStreamLimits.page, summary.retainedHits - offset),
              next == (offset + count < summary.retainedHits ? offset + count : nil) else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let hits = try rows.enumerated().map { position, row in
            let hit = try AtlasWorkspaceStreamHit.decode(row, root: observedRoot, summary: summary)
            guard hit.index == offset + UInt64(position) else { throw AtlasWorkspaceStreamError.invalidResponse }
            return hit
        }
        return Self(summary: summary, offset: offset, next: next, hits: hits)
    }
}

/// A provisional first page is display evidence only. It cannot authorize
/// retained-hit selection, copy or a current-source read before terminal paging.
struct AtlasWorkspaceStreamProgress: Sendable {
    let sequence: UInt64
    let page: AtlasWorkspaceStreamPage
    var summary: AtlasWorkspaceStreamSummary { page.summary }
    var countLabel: String {
        let total = "\(summary.matchesSeen) matches so far in \(summary.matchingFiles) finalized files"
        if summary.request.pageStartAfter > 0 { return total + "; " + summary.retainedRangeLabel }
        return summary.truncated ? total + "; first \(summary.retainedHits) retained" : total
    }
    var coverage: String {
        "Search in progress. Matches shown come from finalized file observations. Byte and read counts also include the unfinished file; its matches are not yet retained. " + summary.coverage
    }

    static func decode(_ json: String?, catalog: AtlasWorkspaceStreamCatalog,
        request: AtlasWorkspaceStreamRequest, previous: Self? = nil) throws -> Self {
        let w = try AtlasWorkspaceStreamWire.read(json, owner: catalog.owner)
        do {
            try w.terminalState(expected: false, required: true)
            let sequence = try w.number("progress_sequence")
            guard sequence > 0 else { throw AtlasWorkspaceStreamError.invalidResponse }
            let command = catalog.progressive ? try w.text("command") : "progress"
            guard !catalog.progressive || ["info", "advance"].contains(command) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            let page = try AtlasWorkspaceStreamPage.decode(w, catalog: catalog, root: catalog.root,
                request: request, command: command, terminal: false)
            _ = try AtlasWorkspaceStreamReport.validatePrefix(page.hits, summary: page.summary)
            let result = Self(sequence: sequence, page: page)
            if let previous { try result.validate(after: previous) }
            return result
        } catch { throw AtlasWorkspaceStreamError.invalidResponse }
    }

    func validate(after previous: Self) throws {
        guard sequence > previous.sequence else { throw AtlasWorkspaceStreamError.invalidResponse }
        try Self.validateAdvance(from: previous.page, to: page)
    }
    func validateTerminal(_ terminal: AtlasWorkspaceStreamPage) throws {
        try Self.validateAdvance(from: page, to: terminal)
    }
    static func validateAdvance(from previous: AtlasWorkspaceStreamPage,
        to next: AtlasWorkspaceStreamPage) throws {
        let old = previous.summary, new = next.summary
        guard new.identity == old.identity, new.request == old.request,
              new.primaryNeedle.utf8.elementsEqual(old.primaryNeedle.utf8),
              new.missingVisibleFiles == old.missingVisibleFiles,
              new.discoveryPolicy.utf8.elementsEqual(old.discoveryPolicy.utf8),
              previous.offset == 0, next.offset == 0, next.hits.count >= previous.hits.count,
              Array(next.hits.prefix(previous.hits.count)) == previous.hits else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        if new.identity.progressive {
            guard let revision = new.revision, let priorRevision = old.revision, revision > priorRevision,
                  new.cataloguedFiles >= old.cataloguedFiles, new.eligibleFiles >= old.eligibleFiles,
                  new.excludedFiles >= old.excludedFiles, new.excludedEntries >= old.excludedEntries,
                  !old.discoveryComplete || new.discoveryComplete, old.discoveryMore || !new.discoveryMore else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            if let before = old.expression, let after = new.expression {
                guard before.query.utf8.elementsEqual(after.query.utf8),
                      before.primaryNeedle.utf8.elementsEqual(after.primaryNeedle.utf8),
                      after.scopeFiles >= before.scopeFiles, after.excludedFiles >= before.excludedFiles else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
            } else if old.expression != new.expression { throw AtlasWorkspaceStreamError.invalidResponse }
        } else {
            guard new.expression == old.expression, new.cataloguedFiles == old.cataloguedFiles,
                  new.discoveryComplete == old.discoveryComplete, new.eligibleFiles == old.eligibleFiles,
                  new.excludedFiles == old.excludedFiles, new.excludedEntries == old.excludedEntries else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        if let before = old.regex, let after = new.regex {
            guard before.pattern.utf8.elementsEqual(after.pattern.utf8),
                  before.maximumWork == after.maximumWork, after.transitions >= before.transitions else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        } else if old.regex != new.regex { throw AtlasWorkspaceStreamError.invalidResponse }
        let before = [old.examinedFiles, old.incompleteFiles, old.unavailableFiles, old.unsupportedFiles,
            old.failedFiles, old.matchingFiles, old.retainedMatchingFiles, old.retainedHits, old.matchesSeen, old.payloadBytes,
            old.scannedBytes, old.readCalls, old.interruptedCalls, old.peakBufferBytes, old.witnessBytes, old.contextBytes]
        let after = [new.examinedFiles, new.incompleteFiles, new.unavailableFiles, new.unsupportedFiles,
            new.failedFiles, new.matchingFiles, new.retainedMatchingFiles, new.retainedHits, new.matchesSeen, new.payloadBytes,
            new.scannedBytes, new.readCalls, new.interruptedCalls, new.peakBufferBytes, new.witnessBytes, new.contextBytes]
        guard zip(before, after).allSatisfy({ $0.0 <= $0.1 }) else { throw AtlasWorkspaceStreamError.invalidResponse }
    }
}

struct AtlasWorkspaceStreamReport: Sendable {
    let summary: AtlasWorkspaceStreamSummary
    let hits: [AtlasWorkspaceStreamHit]
    init(summary: AtlasWorkspaceStreamSummary, hits: [AtlasWorkspaceStreamHit]) throws {
        guard UInt64(hits.count) == summary.retainedHits else { throw AtlasWorkspaceStreamError.invalidResponse }
        let prefix = try Self.validatePrefix(hits, summary: summary)
        guard prefix.files == summary.retainedMatchingFiles, prefix.bytes == summary.witnessBytes else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        self.summary = summary; self.hits = hits
    }
    fileprivate static func validatePrefix(_ hits: [AtlasWorkspaceStreamHit],
        summary: AtlasWorkspaceStreamSummary) throws -> (files: UInt64, bytes: UInt64) {
        guard UInt64(hits.count) <= summary.retainedHits else { throw AtlasWorkspaceStreamError.invalidResponse }
        var files = Set<UInt64>(), bytes: UInt64 = 0, contextBytes: UInt64 = 0
        for (index, hit) in hits.enumerated() {
            guard hit.index == UInt64(index) else { throw AtlasWorkspaceStreamError.invalidResponse }
            if index > 0, hits[index - 1].file == hit.file {
                let previous = hits[index - 1]
                guard hit.sameFile(as: previous), hit.occurrence == previous.occurrence + 1,
                      summary.request.usesVariableWitnesses || hit.witnessSHA256 == previous.witnessSHA256,
                      summary.request.mode != .regex || hit.range.start >= previous.range.end,
                      summary.request.caseSensitive ? hit.range.start > previous.range.start
                        : hit.range.start >= previous.range.start && hit.range.end >= previous.range.end else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
            } else {
                guard files.insert(hit.file).inserted,
                      index == 0 ? hit.occurrence <= summary.skippedMatches + 1 : hit.occurrence == 1,
                      index == 0 || (summary.identity.progressive
                        ? hits[index - 1].file < hit.file
                        : hits[index - 1].path.lexicographicallyPrecedes(hit.path)) else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
                if !summary.request.usesVariableWitnesses { bytes += hit.range.count }
            }
            if summary.request.usesVariableWitnesses { bytes += hit.range.count }
            contextBytes += hit.context?.originalRange.count ?? 0
        }
        guard UInt64(files.count) <= summary.retainedMatchingFiles, bytes <= summary.witnessBytes,
              contextBytes <= summary.contextBytes else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        if UInt64(hits.count) == summary.retainedHits {
            guard UInt64(files.count) == summary.retainedMatchingFiles, bytes == summary.witnessBytes,
                  contextBytes == summary.contextBytes else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        return (UInt64(files.count), bytes)
    }
    func target(for hit: AtlasWorkspaceStreamHit) -> AtlasWorkspaceStreamTarget { .init(identity: summary.identity, hit: hit) }
    func admits(_ target: AtlasWorkspaceStreamTarget) -> Bool {
        target.belongs(to: summary.identity, rows: hits)
    }
}

struct AtlasWorkspaceStreamWitness: Sendable {
    let target: AtlasWorkspaceStreamTarget
    /// Empty only for explicitly raw witnesses, whose authoritative display
    /// and clipboard value is originalHex. No arbitrary bytes become text.
    let text, originalHex: String
    var isRaw: Bool { target.hit.isRaw }
    var context: AtlasRetainedSearchContext? { target.hit.context }

    static func fromExcerpt(_ target: AtlasWorkspaceStreamTarget,
                            summary: AtlasWorkspaceStreamSummary) -> Self? {
        let hit = target.hit
        if summary.request.mode == .hexBytes {
            guard hit.isRaw, let context = hit.context,
                  context.containsWitness(summary.primaryNeedle, at: hit.range) else { return nil }
            return Self(target: target, text: "", originalHex: summary.primaryNeedle)
        }
        guard let context = hit.context, let encoding = hit.encoding,
              let text = context.matchedSpelling ?? (!summary.request.usesVariableWitnesses ? summary.primaryNeedle : nil) else { return nil }
        let hex = AtlasObservedReaderWire.hex(AtlasObservedReaderSearchRequest.originalBytes(text, encoding: encoding))
        guard context.containsWitness(hex, at: hit.range) else { return nil }
        return Self(target: target, text: text, originalHex: hex)
    }
    static func decode(_ json: String?, report: AtlasWorkspaceStreamReport, root: String,
                       target: AtlasWorkspaceStreamTarget) throws -> Self {
        let w = try AtlasWorkspaceStreamWire.read(json, owner: target.identity.owner)
        do {
            try w.header(schema: target.identity.schema, command: "hit", owner: target.identity.owner)
            let hit = try w.object("hit")
            let row = try AtlasWorkspaceStreamHit.decode(hit, root: root, summary: report.summary)
            let text: String
            if report.summary.request.mode == .hexBytes {
                guard try hit.optionalText("text") == nil else { throw AtlasWorkspaceStreamError.invalidResponse }
                text = ""
            } else { text = try hit.text("text") }
            let hex = try hit.text("original_hex")
            let scope = try w.scopeCoverage(request: report.summary.request,
                catalogued: report.summary.cataloguedFiles, complete: report.summary.complete,
                progressive: target.identity.progressive)
            try w.matchOffset(request: report.summary.request)
            try w.discoveryPolicy(request: report.summary.request, progressive: target.identity.progressive,
                retainedPolicy: report.summary.catalogReceipt == nil ? nil : report.summary.request.discoveryPolicy)
            try w.requestedEncoding(request: report.summary.request, progressive: target.identity.progressive)
            if let expected = report.summary.catalogReceipt {
                guard try w.catalogReceipt(scope: expected.scope) == expected,
                      try w.text("discovery_policy") == report.summary.discoveryPolicy else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
            }
            let counting = try w.countCoverage(request: report.summary.request,
                complete: report.summary.complete, matchingFiles: report.summary.matchingFiles)
            let primary = try w.primaryNeedle(request: report.summary.request)
            let expression = try w.expressionCoverage(request: report.summary.request,
                primary: primary, eligible: scope.eligible)
            let regex = try w.regexCoverage(request: report.summary.request, witness: true)
            guard report.admits(target),
                  try w.streamIdentity(owner: target.identity.owner, root: root,
                    caseSensitive: report.summary.request.caseSensitive, mode: report.summary.request.mode,
                    progressive: target.identity.progressive) == target.identity,
                  scope.eligible == report.summary.eligibleFiles, scope.excluded == report.summary.excludedFiles,
                  scope.missing == report.summary.missingVisibleFiles,
                  counting.complete == report.summary.matchCountComplete,
                  counting.retainedFiles == report.summary.retainedMatchingFiles,
                  expression == report.summary.expression,
                  regex == report.summary.regex,
                  row == target.hit, primary.utf8.elementsEqual(report.summary.primaryNeedle.utf8),
                  (row.encoding.map({ report.summary.request.mode == .regex
                    ? AtlasObservedReaderSearchRequest.validRegexWitnessText(text, hex: hex, range: row.range, encoding: $0)
                    : AtlasObservedReaderSearchRequest.validWitnessText(text, hex: hex, range: row.range,
                        needle: report.summary.primaryNeedle, encoding: $0, caseSensitive: report.summary.request.caseSensitive) })
                    ?? (hex == primary && AtlasObservedReaderWire.validHex(hex, bytes: row.range.count))),
                  row.context?.containsWitness(hex, at: row.range) ?? true,
                  try w.number("additional_source_bytes_read") == 0, try w.number("additional_read_calls") == 0 else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            if target.identity.progressive {
                guard try w.number("revision") == report.summary.revision else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
                try w.terminalState(expected: report.summary.terminal, required: true)
                if !report.summary.terminal { try w.retainedSelectionState() }
            }
            return Self(target: target, text: text, originalHex: hex)
        } catch { throw AtlasWorkspaceStreamError.invalidResponse }
    }
}

/// Typed, bounded receipt parsing only. Raw path bytes remain separate from
/// escaped presentation labels; all source algorithms stay in the engine.
struct AtlasWorkspaceStreamWire: Decodable {
    struct Key: CodingKey {
        let stringValue: String
        var intValue: Int? { nil }
        init(_ value: String) { stringValue = value }
        init?(stringValue: String) { self.init(stringValue) }
        init?(intValue: Int) { return nil }
    }
    let fields: KeyedDecodingContainer<Key>
    private let catalogFields: AtlasSearchCatalogReceipt.Fields
    init(from decoder: Decoder) throws {
        fields = try decoder.container(keyedBy: Key.self)
        catalogFields = try AtlasSearchCatalogReceipt.Fields(from: decoder)
    }
    static func read(_ json: String?, owner: UInt64) throws -> Self {
        guard owner > 0, let json, json.utf8.count <= AtlasWorkspaceStreamLimits.responseBytes else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        do {
            let w = try JSONDecoder().decode(Self.self, from: Data(json.utf8))
            guard try w.number("owner") == owner else { throw AtlasWorkspaceStreamError.invalidResponse }
            if try w.text("status") == "error" {
                guard ["fcb.atlas-session/1", "fcb.atlas-stream-search/1", "fcb.catalog-stream/1"].contains(try w.text("schema")) else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
                let code = try w.object("error").text("code")
                guard !code.isEmpty, code.utf8.count <= 512,
                      code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
                throw AtlasWorkspaceStreamError.engine(code)
            }
            guard try w.text("status") == "ok" else { throw AtlasWorkspaceStreamError.invalidResponse }
            if w.fields.contains(Key("error")) {
                guard try w.fields.decodeNil(forKey: Key("error")) else { throw AtlasWorkspaceStreamError.invalidResponse }
            }
            return w
        } catch let error as AtlasWorkspaceStreamError { throw error }
        catch { throw AtlasWorkspaceStreamError.invalidResponse }
    }
    func text(_ key: String) throws -> String { try fields.decode(String.self, forKey: Key(key)) }
    func flag(_ key: String) throws -> Bool { try fields.decode(Bool.self, forKey: Key(key)) }
    func number(_ key: String) throws -> UInt64 { try Self.number(text(key)) }
    static func number(_ text: String) throws -> UInt64 {
        guard let value = UInt64(text), String(value) == text else { throw AtlasWorkspaceStreamError.invalidResponse }
        return value
    }
    func optionalText(_ key: String) throws -> String? {
        guard fields.contains(Key(key)) else { throw AtlasWorkspaceStreamError.invalidResponse }
        return try fields.decodeIfPresent(String.self, forKey: Key(key))
    }
    func optionalNumber(_ key: String) throws -> UInt64? { try optionalText(key).map(Self.number) }

    /// Every progressive reply echoes its immutable decoder. Legacy atlas
    /// receipts are accepted only for Auto; no explicit choice can disappear.
    func requestedEncoding(request: AtlasWorkspaceStreamRequest, progressive: Bool) throws {
        guard progressive || request.encoding == .automatic else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        guard fields.contains(Key("requested_encoding")) else {
            guard !progressive else { throw AtlasWorkspaceStreamError.invalidResponse }
            return
        }
        let expected: String? = request.mode == .hexBytes ? nil : request.encoding.rawValue
        guard try optionalText("requested_encoding") == expected else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
    }

    /// Raw and text queries are separate wire domains. Hex spelling and byte
    /// length must match the immutable admitted bytes on every delivery.
    func primaryNeedle(request: AtlasWorkspaceStreamRequest) throws -> String {
        if let bytes = request.rawNeedle {
            guard request.mode == .hexBytes, request.caseSensitive,
                  try optionalText("needle") == nil,
                  try text("needle_hex") == request.needle,
                  try number("needle_bytes") == UInt64(bytes.count),
                  try flag("case_sensitive"),
                  try text("capture_kind") == "literal-witnesses-with-context" else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            return request.needle
        }
        guard request.mode != .hexBytes,
              !fields.contains(Key("needle_hex")), !fields.contains(Key("needle_bytes")) else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        return try text("needle")
    }
    /// Policy is immutable query identity. In particular, an opt-in request
    /// cannot accept a narrower default scan that would silently miss files.
    func discoveryPolicy(request: AtlasWorkspaceStreamRequest, progressive: Bool,
        retainedPolicy: AtlasDiscoveryPolicy? = nil) throws {
        if progressive {
            guard request.discoveryPolicy.admits(try text("discovery_policy")) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            if request.discoveryPolicy.includesExcluded {
                guard try flag("rule_files_enabled") == false,
                      fields.contains(Key("rule_policy")), try fields.decodeNil(forKey: Key("rule_policy")) else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
            }
        } else if let retainedPolicy {
            guard request.discoveryPolicy == retainedPolicy else { throw AtlasWorkspaceStreamError.invalidResponse }
            _ = try retainedDiscoveryPolicy(retainedPolicy)
        } else if request.discoveryPolicy != .repositoryRules {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
    }

    /// Exact discovery evidence is shared with ordinary search. Missing fields,
    /// a substituted file/folder, or changed omission counts revoke this owner.
    func catalogReceipt(scope: AtlasSearchCatalogScope) throws -> AtlasSearchCatalogReceipt {
        try AtlasSearchCatalogReceipt(scope: scope,
            kind: fields.decodeIfPresent(String.self, forKey: Key("discovery_scope")),
            directory: fields.decodeIfPresent(AtlasSearchCatalogReceipt.Path.self, forKey: Key("discovery_directory")),
            file: fields.decodeIfPresent(AtlasSearchCatalogReceipt.Path.self, forKey: Key("discovery_file")),
            pathBasis: fields.decodeIfPresent(String.self, forKey: Key("path_basis")),
            hasFileEcho: catalogFields.hasFileEcho, discoveryCoverage: catalogFields.discoveryCoverage,
            requiresEcho: true)
    }
    func retainedDiscoveryPolicy(_ requested: AtlasDiscoveryPolicy) throws -> String {
        let policy = try text("discovery_policy")
        guard requested.admitsAtlasReceipt(policy) else { throw AtlasWorkspaceStreamError.invalidResponse }
        if requested.includesExcluded {
            guard try flag("rule_files_enabled") == false,
                  fields.contains(Key("rule_policy")), try fields.decodeNil(forKey: Key("rule_policy")) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        return policy
    }
    /// Match-window metadata must be complete and exact. Legacy receipts are
    /// accepted only for the initial window, never as later-scan evidence.
    func matchOffset(request: AtlasWorkspaceStreamRequest) throws {
        if !fields.contains(Key("page_start_after")) {
            guard request.mode != .hexBytes, request.mode != .regex, request.pageStartAfter == 0 else { throw AtlasWorkspaceStreamError.invalidResponse }
            return
        }
        guard try number("page_start_after") == request.pageStartAfter else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
    }
    func matchWindow(request: AtlasWorkspaceStreamRequest, seen: UInt64,
        retained: UInt64) throws -> (skipped: UInt64, hasMore: Bool) {
        let keys = ["page_start_after", "skipped_matches", "page_has_more_matches"]
        if !keys.contains(where: { fields.contains(Key($0)) }) {
            guard request.mode != .hexBytes, request.mode != .regex, request.pageStartAfter == 0 else { throw AtlasWorkspaceStreamError.invalidResponse }
            return (0, seen > retained)
        }
        guard keys.allSatisfy({ fields.contains(Key($0)) }) else { throw AtlasWorkspaceStreamError.invalidResponse }
        try matchOffset(request: request)
        let skipped = try number("skipped_matches"), more = try flag("page_has_more_matches")
        guard skipped == min(request.pageStartAfter, seen), retained <= seen - skipped,
              more == (seen - skipped > retained) else { throw AtlasWorkspaceStreamError.invalidResponse }
        return (skipped, more)
    }
    func expressionCoverage(request: AtlasWorkspaceStreamRequest, primary: String,
        eligible: UInt64) throws -> AtlasWorkspaceStreamExpression? {
        let required = ["expression", "primary_needle", "query_syntax", "predicate_scope",
            "path_filter_domain", "expression_scope_files", "expression_excluded_files"]
        guard request.mode == .expression else {
            guard !required.contains(where: { fields.contains(Key($0)) }),
                  primary.utf8.elementsEqual(request.needle.utf8) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            return nil
        }
        guard required.allSatisfy({ fields.contains(Key($0)) }),
              !primary.isEmpty, primary.utf8.count <= AtlasWorkspaceStreamLimits.needleBytes,
              !primary.utf8.contains(0), try text("expression").utf8.elementsEqual(request.needle.utf8),
              try text("primary_needle").utf8.elementsEqual(primary.utf8),
              try text("query_syntax") == "fcb-bounded-expression/1",
              try text("predicate_scope") == "same-observed-stream",
              try text("path_filter_domain") == "root-relative-utf8-or-escaped-search-key" else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let admitted = try number("expression_scope_files"), excluded = try number("expression_excluded_files")
        guard excluded <= eligible, admitted == eligible - excluded else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        return .init(query: request.needle, primaryNeedle: primary, scopeFiles: admitted, excludedFiles: excluded)
    }
    func regexCoverage(request: AtlasWorkspaceStreamRequest, witness: Bool = false) throws -> AtlasWorkspaceStreamRegex? {
        let required = ["regex_pattern", "regex_syntax", "match_semantics", "anchor_scope",
            "max_regex_work", "regex_transitions"]
        guard request.mode == .regex else {
            guard !(required + ["regex_revalidated"]).contains(where: { fields.contains(Key($0)) }) else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            return nil
        }
        guard request.caseSensitive, required.allSatisfy({ fields.contains(Key($0)) }),
              try text("regex_pattern").utf8.elementsEqual(request.needle.utf8),
              try text("regex_syntax") == "fcb-bounded-regex/1",
              try text("match_semantics") == "leftmost-longest-nonoverlapping",
              try text("anchor_scope") == "observed-stream",
              try number("max_regex_work") == request.maximumRegexWork else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let work = try number("regex_transitions")
        guard work <= request.maximumRegexWork else { throw AtlasWorkspaceStreamError.invalidResponse }
        if witness {
            guard try flag("regex_revalidated") == false else { throw AtlasWorkspaceStreamError.invalidResponse }
        } else if fields.contains(Key("regex_revalidated")) {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        return .init(pattern: request.needle, transitions: work, maximumWork: request.maximumRegexWork)
    }
    /// A legacy receipt is valid only for the original bounded-result mode.
    /// Counted searches must echo the complete extension on every page and hit.
    func countCoverage(request: AtlasWorkspaceStreamRequest, complete: Bool,
        matchingFiles: UInt64) throws -> (complete: Bool, retainedFiles: UInt64) {
        let required = ["count_all_matches", "match_count_complete", "retained_matching_files"]
        guard required.contains(where: { fields.contains(Key($0)) }) else {
            guard request.mode == .text, !request.countAllMatches else { throw AtlasWorkspaceStreamError.invalidResponse }
            return (complete, matchingFiles)
        }
        guard required.allSatisfy({ fields.contains(Key($0)) }),
              try flag("count_all_matches") == request.countAllMatches,
              try flag("match_count_complete") == complete else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        return (complete, try number("retained_matching_files"))
    }
    /// Older all-files receipts may omit the complete scope extension. A
    /// scoped query requires the exact predicate on progress, pages and hits.
    func scopeCoverage(request: AtlasWorkspaceStreamRequest, catalogued: UInt64,
        complete: Bool, progressive: Bool = false) throws -> (eligible: UInt64, excluded: UInt64, missing: UInt64) {
        guard catalogued <= UInt64(Int.max), progressive || catalogued <= AtlasWorkspaceStreamLimits.files else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let pending = progressive ? try number("pending_catalogued_files") : 0
        guard pending <= catalogued else { throw AtlasWorkspaceStreamError.invalidResponse }
        let admittedCatalog = catalogued - pending
        let required = ["search_scope", "scope_extensions", "scope_filenames", "scope_path_kind",
            "scope_path", "scope_path_hex", "eligible_files", "excluded_files", "case_sensitive"]
        let region = ["scope_region_sha256", "scope_region_files", "scope_region_path_bytes",
            "scope_region_catalogued_files", "scope_region_missing_files"]
        let present = (required + region).contains { fields.contains(Key($0)) }
        guard present else {
            guard !progressive, request.mode == .text, request.fileScope.isAll, request.pathScope.isWorkspace, request.caseSensitive else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            return (catalogued, 0, 0)
        }
        guard required.allSatisfy({ fields.contains(Key($0)) }), try flag("case_sensitive") == request.caseSensitive else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        func additive(_ key: String) throws -> String? {
            try fields.decodeIfPresent(String.self, forKey: Key(key))
        }
        try request.pathScope.validateEcho(kind: text("scope_path_kind"), path: additive("scope_path"),
            hex: text("scope_path_hex"), regionSHA256: additive("scope_region_sha256"),
            regionFiles: additive("scope_region_files"), regionPathBytes: additive("scope_region_path_bytes"))
        let eligible = try request.fileScope.eligibleFiles(kind: text("search_scope"),
            extensions: text("scope_extensions"), filenames: text("scope_filenames"),
            eligible: text("eligible_files"), excluded: text("excluded_files"),
            catalogued: Int(admittedCatalog), pathScoped: !request.pathScope.isWorkspace)
        let missing = try request.pathScope.validateRegionCoverage(catalogued: additive("scope_region_catalogued_files"),
            missing: additive("scope_region_missing_files"), eligible: eligible,
            searchCatalogFiles: Int(catalogued), allFileTypes: request.fileScope.isAll, complete: complete)
        return (UInt64(eligible), admittedCatalog - UInt64(eligible), UInt64(missing))
    }
    func object(_ key: String) throws -> Self { try fields.decode(Self.self, forKey: Key(key)) }
    func rows(_ key: String, limit: Int) throws -> [Self] {
        var array = try fields.nestedUnkeyedContainer(forKey: Key(key))
        guard array.count.map({ $0 <= limit }) ?? true else { throw AtlasWorkspaceStreamError.invalidResponse }
        var result: [Self] = []
        while !array.isAtEnd {
            guard result.count < limit else { throw AtlasWorkspaceStreamError.invalidResponse }
            result.append(try array.decode(Self.self))
        }
        return result
    }
    func pathBytes() throws -> [UInt8] {
        let hex = try text("hex"), display = try text("display")
        guard try text("encoding") == "unix-bytes", !hex.isEmpty, hex.utf8.count % 2 == 0,
              hex.utf8.count <= 2 * AtlasObservedReaderLimits.maximumPathBytes, display.utf8.count <= 65_536,
              AtlasObservedReaderWire.validHex(hex, bytes: UInt64(hex.utf8.count / 2)) else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        let raw = Array(hex.utf8)
        func digit(_ byte: UInt8) -> UInt8 { byte <= 57 ? byte - 48 : byte - 87 }
        return stride(from: 0, to: raw.count, by: 2).map { digit(raw[$0]) * 16 + digit(raw[$0 + 1]) }
    }
    /// Legacy terminal-only hosts may omit both flags. Partial new metadata or
    /// a provisional page can never cross into the actionable terminal path.
    func terminalState(expected: Bool, required: Bool) throws {
        let terminalPresent = fields.contains(Key("terminal"))
        let selectionPresent = fields.contains(Key("selection_available"))
        if !required && !terminalPresent && !selectionPresent { return }
        guard terminalPresent, selectionPresent,
              try flag("terminal") == expected, try flag("selection_available") == expected else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
    }
    /// Additive capability for immutable finalized rows in a paused catalog
    /// revision. Legacy hosts retain their terminal-only behavior unchanged.
    func retainedSelectionState() throws {
        guard try flag("retained_selection_available") == (number("retained_hits") > 0) else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
    }
    func header(schema: String, command: String, owner: UInt64) throws {
        guard try text("schema") == schema, try text("status") == "ok", try text("command") == command,
              try number("owner") == owner else { throw AtlasWorkspaceStreamError.invalidResponse }
    }
    func streamIdentity(owner: UInt64, root: String, caseSensitive: Bool,
        mode: AtlasWorkspaceStreamMode = .text, progressive: Bool = false) throws -> AtlasWorkspaceStreamIdentity {
        let manifest: UInt64?, layout: UInt64?
        if progressive {
            guard !["source_manifest", "layout_revision", "last_attempt", "node_ordinal"].contains(where: { fields.contains(Key($0)) }),
                  try text("membership") == "progressive-observation",
                  try text("ordering") == "provisional-discovery-order" else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
            manifest = nil; layout = nil
        } else {
            manifest = try number("source_manifest"); layout = try number("layout_revision")
            guard (manifest ?? 0) > 0, (layout ?? 0) > 0,
                  try number("last_attempt") >= number("query_generation") else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        let generation = try number("query_generation"), rawRoot = try object("root_path").pathBytes()
        let captureKind = try text("capture_kind")
        guard try number("owner") == owner, generation > 0,
              rawRoot.elementsEqual(root.utf8),
              try text("scope") == (progressive ? "progressively-discovered-whole-files" : "catalogued-whole-files"),
              try text("strategy") == "streaming-whole-file", try text("mode") == mode.wireMode(caseSensitive: caseSensitive),
              (mode == .regex ? captureKind == "match-witnesses-with-context"
                : ["literal-witnesses-only", "literal-witnesses-with-context"].contains(captureKind)),
              try text("source_observation") == "per-file-streams-not-atomic-workspace" else {
            throw AtlasWorkspaceStreamError.invalidResponse
        }
        if mode == .occurrences {
            guard try flag("case_sensitive") == caseSensitive,
                  try text("evidence_level") == "whole-token-text-candidate",
                  try flag("includes_comments_and_literals"), try flag("compiler_resolved") == false,
                  try flag("semantic_complete") == false else { throw AtlasWorkspaceStreamError.invalidResponse }
        }
        if mode == .hexBytes {
            guard caseSensitive, try flag("case_sensitive"), captureKind == "literal-witnesses-with-context" else {
                throw AtlasWorkspaceStreamError.invalidResponse
            }
        }
        if mode == .regex {
            guard caseSensitive, try flag("case_sensitive") else { throw AtlasWorkspaceStreamError.invalidResponse }
        }
        for key in ["capture_sha256", "whole_file_sha256", "source_revision", "capture_byte_length"] where fields.contains(Key(key)) {
            guard try fields.decodeNil(forKey: Key(key)) else { throw AtlasWorkspaceStreamError.invalidResponse }
        }
        return .init(owner: owner, manifest: manifest, layout: layout, generation: generation, root: rawRoot,
            capturesContext: captureKind == "literal-witnesses-with-context" || captureKind == "match-witnesses-with-context")
    }
}

import Foundation

private typealias SearchPoll = @convention(c) (UnsafeMutableRawPointer?) -> Int32
@_silgen_name("fcb_atlas_create") private func createSearchAtlas() -> UInt64
@_silgen_name("fcb_atlas_open_with_policy_cancelable")
private func openSearchAtlas(_ handle: UInt64, _ root: UnsafePointer<CChar>?, _ maxFiles: UInt64,
    _ discoveryPolicy: UInt64, _ poll: SearchPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_open_directory_with_policy_cancelable")
private func openSearchDirectory(_ handle: UInt64, _ root: UnsafePointer<CChar>?,
    _ directory: UnsafePointer<UInt8>?, _ directoryLength: UInt64, _ maxFiles: UInt64,
    _ discoveryPolicy: UInt64, _ poll: SearchPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_open_file_with_policy_cancelable")
private func openSearchFile(_ handle: UInt64, _ root: UnsafePointer<CChar>?,
    _ file: UnsafePointer<UInt8>?, _ fileLength: UInt64, _ maxFiles: UInt64,
    _ discoveryPolicy: UInt64, _ poll: SearchPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin")
private func beginSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_scoped")
private func beginScopedSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_path_scoped")
private func beginPathScopedSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_matching")
private func beginMatchingSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_counted_matching")
private func beginCountedMatchingSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_expression")
private func beginExpressionSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64,
    _ maxSourceBytes: UInt64, _ maxScanBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_regex")
private func beginRegexSearch(_ handle: UInt64, _ generation: UInt64, _ pattern: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64,
    _ maxSourceBytes: UInt64, _ maxTransitions: UInt64, _ flags: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_counted_expression")
private func beginCountedExpressionSearch(_ handle: UInt64, _ generation: UInt64, _ query: UnsafePointer<CChar>?,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64,
    _ maxSourceBytes: UInt64, _ maxScanBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_structure_begin")
private func beginStructureSearch(_ handle: UInt64, _ generation: UInt64, _ mode: UInt64, _ nameMode: UInt64,
    _ query: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_structure_begin_matching")
private func beginMatchingStructureSearch(_ handle: UInt64, _ generation: UInt64, _ mode: UInt64, _ nameMode: UInt64,
    _ query: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ maxMatches: UInt64, _ maxFiles: UInt64, _ maxFileBytes: UInt64, _ maxSourceBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_begin_live_window")
private func beginLiveResultWindow(_ handle: UInt64, _ generation: UInt64,
    _ sourceGeneration: UInt64, _ acceptedGeneration: UInt64, _ offset: UInt64,
    _ maxMatches: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_step_cancelable")
private func stepSearch(_ handle: UInt64, _ generation: UInt64,
    _ poll: SearchPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_page")
private func pageSearch(_ handle: UInt64, _ generation: UInt64, _ start: UInt64, _ limit: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_open_reader")
private func importSearchReader(_ atlas: UInt64, _ reader: UInt64, _ generation: UInt64, _ hit: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_close") private func closeSearchAtlas(_ handle: UInt64) -> UInt8
@_silgen_name("fcb_free_string") private func releaseSearchString(_ pointer: UnsafeMutablePointer<CChar>?)

/// Scheduling/marshaling only. The existing Rust atlas engine discovers once
/// per query, captures/verifies at most one file per step, and retains matching
/// captures for all pages. No native directory walk, matcher or source decoder.
/// A fresh search uses a fresh handle; later result windows reuse only that
/// search's retained captures. Close/destruction stays on a worker. Neither
/// progressive discovery nor a retained window is an atomic workspace snapshot.
enum AtlasNativeSearch {
    static func run(root: String, query: String,
                    cancellation: AtlasSearchCancellation) throws -> AtlasSearchReport {
        try runProgressive(root: root, query: query, cancellation: cancellation, progress: { _ in })
    }

    static func runProgressive(root: String, query: String, cancellation: AtlasSearchCancellation,
        progress: @Sendable (AtlasSearchReport) -> Void) throws -> AtlasSearchReport {
        try runWithAccess(root: root, query: query, cancellation: cancellation,
            access: AtlasSearchAccessLease(nil), progress: progress)
    }

    /// The request's grant is retained before any foreign work, including early
    /// failures. Finished/provisional reports pin the actual source session.
    static func runWithAccess(root: String, query: String, cancellation: AtlasSearchCancellation,
        access: AtlasSearchAccessLease, progress: @Sendable (AtlasSearchReport) -> Void) throws -> AtlasSearchReport {
        try runScoped(input: AtlasSearchInput(root: root, query: query), cancellation: cancellation,
            access: access, progress: progress)
    }

    static func runScoped(input: AtlasSearchInput, cancellation: AtlasSearchCancellation,
        access: AtlasSearchAccessLease, progress: @Sendable (AtlasSearchReport) -> Void) throws -> AtlasSearchReport {
        let root = input.root, query = input.query, scope = input.fileScope, pathScope = input.pathScope
        if cancellation.isCanceled { throw AtlasSearchError.canceled }
        if let request = input.resultWindow {
            guard let source = request.source.live as? AtlasNativeLiveWindow,
                  request.source.index == source.id,
                  request.source.matches(input, countAllMatches: input.countsLiveMatches) else {
                throw AtlasSearchError.invalidRequest
            }
            return try source.run(request: request, input: input, cancellation: cancellation, access: access)
        }
        let owner = try AtlasSearchCaptureOwner(create: { createSearchAtlas() },
            close: { closeSearchAtlas($0) != 0 }, retirementFailed: {
                FileHandle.standardError.write(Data("ATLAS_SEARCH_RETIREMENT_FAILED\n".utf8))
            })
        let handle = owner.call { $0 }
        owner.retainAccess(access)
        let poll: SearchPoll = { context in
            guard let context else { return 1 }
            return Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().isCanceled ? 1 : 0
        }
        return try withExtendedLifetime(cancellation) {
            let context = Unmanaged.passUnretained(cancellation).toOpaque()
            let metadataLimit: UInt64 = input.catalogScope.kind == .file ? 1
                : (pathScope.isVisible ? UInt64(AtlasSearchPathScope.maximumVisibleFiles) : 4096)
            let opened: SearchOpen = try read(root.withCString { rootPointer in
                owner.call { handle in
                    if input.catalogScope.isWorkspace {
                        return openSearchAtlas(handle, rootPointer, metadataLimit,
                            input.discoveryPolicy.rawValue, poll, context)
                    }
                    return input.catalogScope.rawPath.withUnsafeBufferPointer { path in
                        if input.catalogScope.kind == .file {
                            return openSearchFile(handle, rootPointer, path.baseAddress, UInt64(path.count),
                                metadataLimit, input.discoveryPolicy.rawValue, poll, context)
                        }
                        return openSearchDirectory(handle, rootPointer, path.baseAddress, UInt64(path.count),
                            metadataLimit, input.discoveryPolicy.rawValue, poll, context)
                    }
                }
            }, cancellation)
            guard opened.status == "ok" else { throw AtlasSearchError.unavailable }
            guard opened.schema == "fcb.atlas-session/1", opened.command == "info",
                  let openedOwner = opened.owner, let ownerID = UInt64(openedOwner),
                  ownerID > 0, ownerID == handle, String(ownerID) == openedOwner,
                  let policyReceipt = opened.discovery_policy,
                  input.discoveryPolicy.admitsAtlasReceipt(policyReceipt) else { throw AtlasSearchError.invalidResponse }
            let catalogReceipt = try AtlasSearchCatalogReceipt(scope: input.catalogScope,
                kind: opened.discovery_scope, directory: opened.discovery_directory, file: opened.discovery_file,
                pathBasis: opened.path_basis, hasFileEcho: opened.catalogFields.hasFileEcho,
                discoveryCoverage: opened.catalogFields.discoveryCoverage)
            var page: SearchPage = try read(query.withCString {
                queryPointer in scope.withCStrings { extensions, filenames in
                    pathScope.withCString { kind, path in
                        owner.call { handle in
                            if input.mode == .regex {
                                return beginRegexSearch(handle, 1, queryPointer, extensions, filenames,
                                    kind, path, AtlasSearchRegex.windowCapacity, 4096,
                                    AtlasSearchRegex.sourceByteLimit, 32 * 1024 * 1024,
                                    AtlasSearchRegex.transitionLimit, 0)
                            }
                            if input.mode == .expression {
                                if input.countsLiveMatches {
                                    return beginCountedExpressionSearch(handle, 1, queryPointer, extensions, filenames,
                                        kind, path, input.caseSensitive ? 1 : 0, 1000, 4096,
                                        1024 * 1024, 32 * 1024 * 1024, AtlasSearchExpression.scanLimit)
                                }
                                return beginExpressionSearch(handle, 1, queryPointer, extensions, filenames,
                                    kind, path, input.caseSensitive ? 1 : 0, 1000, 4096,
                                    1024 * 1024, 32 * 1024 * 1024, AtlasSearchExpression.scanLimit)
                            }
                            if !input.mode.isTextual {
                                if !input.caseSensitive {
                                    return beginMatchingStructureSearch(handle, 1, input.mode.code, input.nameMode.code,
                                        queryPointer, extensions, filenames, kind, path, 0,
                                        1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                                }
                                return beginStructureSearch(handle, 1, input.mode.code, input.nameMode.code,
                                    queryPointer, extensions, filenames, kind, path,
                                    1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                            }
                            if input.countsLiveMatches {
                                return beginCountedMatchingSearch(handle, 1, queryPointer, extensions, filenames,
                                    kind, path, input.caseSensitive ? 1 : 0, 1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                            }
                            if !input.caseSensitive {
                                return beginMatchingSearch(handle, 1, queryPointer, extensions, filenames,
                                    kind, path, 0, 1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                            }
                            if !pathScope.isWorkspace {
                                return beginPathScopedSearch(handle, 1, queryPointer, extensions, filenames,
                                    kind, path, 1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                            }
                            return scope.isAll
                                ? beginSearch(handle, 1, queryPointer, 1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                                : beginScopedSearch(handle, 1, queryPointer, extensions, filenames, 1000, 4096, 1024 * 1024, 32 * 1024 * 1024)
                        }
                    }
                }
            }, cancellation)
            var stream = SearchStream(query: query, scope: scope, pathScope: pathScope,
                mode: input.mode, nameMode: input.nameMode, caseSensitive: input.caseSensitive,
                countAllMatches: input.countsLiveMatches, ownerIdentity: openedOwner,
                discoveryPolicy: input.discoveryPolicy, policyReceipt: policyReceipt, catalogReceipt: catalogReceipt)
            var lastPublished: TimeInterval? = nil
            var publishedHits = 0
            while true {
                try stream.advance(page)
                try stream.append(page, start: 0, limit: 64)
                while stream.count < stream.retained {
                    let offset = stream.count
                    let tail: SearchPage = try read(owner.call { pageSearch($0, 1, UInt64(offset), 128) }, cancellation)
                    try stream.append(tail, start: offset, limit: 128)
                }
                let report = try stream.report(owner: owner, root: root, input: input, access: access)
                if cancellation.isCanceled { throw AtlasSearchError.canceled }
                if !report.isInProgress { return report }
                let now = ProcessInfo.processInfo.systemUptime
                // Deliver first hits promptly; otherwise bound overlay/UI work.
                // The coordinator additionally coalesces when the UI is busy.
                if lastPublished == nil || (publishedHits == 0 && stream.count > 0)
                    || now - (lastPublished ?? now) >= 0.1 {
                    progress(report)
                    lastPublished = now
                    publishedHits = stream.count
                }
                if cancellation.isCanceled { throw AtlasSearchError.canceled }
                page = try read(owner.call { stepSearch($0, 1, poll, context) }, cancellation)
            }
        }
    }

    fileprivate static func importReader(atlas: UInt64, reader: UInt64, generation: UInt64, hit: UInt64) throws -> String {
        let pointer = importSearchReader(atlas, reader, generation, hit)
        defer { releaseSearchString(pointer) }
        guard let pointer else { throw AtlasSearchError.unavailable }
        let length = strnlen(pointer, 4 * 1024 * 1024 + 1)
        guard length <= 4 * 1024 * 1024,
              let json = String(data: Data(bytes: pointer, count: length), encoding: .utf8) else {
            throw AtlasSearchError.invalidResponse
        }
        return json
    }

    fileprivate static func read<T: Decodable>(_ pointer: UnsafeMutablePointer<CChar>?,
        _ cancellation: AtlasSearchCancellation) throws -> T {
        defer { releaseSearchString(pointer) }
        if cancellation.isCanceled { throw AtlasSearchError.canceled }
        guard let pointer else { throw AtlasSearchError.unavailable }
        // The C ABI guarantees a valid NUL-terminated allocation. Bound copies
        // before Data/JSON decoding, including unknown fields in an envelope.
        let length = strnlen(pointer, 16 * 1024 * 1024 + 1)
        guard length <= 16 * 1024 * 1024 else { throw AtlasSearchError.invalidResponse }
        do {
            let data = Data(bytes: pointer, count: length)
            if let failure = AtlasSearchExpression.queryFailure(in: data)
                ?? AtlasSearchOccurrencePolicy.queryFailure(in: data)
                ?? AtlasSearchRegex.queryFailure(in: data) { throw failure }
            try AtlasSearchCatalogReceipt.validateFieldPresence(in: data)
            let result = try JSONDecoder().decode(T.self, from: data)
            if cancellation.isCanceled { throw AtlasSearchError.canceled }
            return result
        } catch let error as AtlasSearchError { throw error }
        catch { throw AtlasSearchError.invalidResponse }
    }
}

/// A capability over one completed live query. Every later window pins the
/// original captured source set and the displayed generation issuing it. Failed
/// attempts cannot reroute discovery, replace bytes or retire displayed rows.
private final class AtlasNativeLiveWindow: AtlasSearchLiveWindowSource, @unchecked Sendable {
    let id = UUID()
    private let serial = NSLock()
    private var nextGeneration: UInt64 = 2
    private let owner: AtlasSearchCaptureOwner
    private let originalInput: AtlasSearchInput
    private let baseline: SearchState
    private let identity: [String]
    private let policyReceipt: String
    private let catalogReceipt: AtlasSearchCatalogReceipt
    private let grant: ObjectIdentifier?

    init(owner: AtlasSearchCaptureOwner, input: AtlasSearchInput, baseline: SearchState,
         identity: [String], policyReceipt: String, catalogReceipt: AtlasSearchCatalogReceipt,
         access: AtlasSearchAccessLease) {
        self.owner = owner; originalInput = input; self.baseline = baseline
        self.identity = identity; self.policyReceipt = policyReceipt; self.catalogReceipt = catalogReceipt
        grant = access.reference.map(ObjectIdentifier.init)
    }

    func run(request: AtlasSearchResultWindowRequest, input: AtlasSearchInput,
             cancellation: AtlasSearchCancellation, access: AtlasSearchAccessLease) throws -> AtlasSearchReport {
        guard input.mode.isTextual, input.countsLiveMatches,
              request.source.index == id,
              request.source.matches(originalInput, countAllMatches: true),
              grant == access.reference.map(ObjectIdentifier.init),
              let acceptedGeneration = request.acceptedGeneration, acceptedGeneration > 0,
              let original = baseline.liveWindow else { throw AtlasSearchError.invalidRequest }
        if cancellation.isCanceled { throw AtlasSearchError.canceled }
        guard serial.try() else { throw AtlasSearchError.unavailable }
        defer { serial.unlock() }
        guard acceptedGeneration < nextGeneration else { throw AtlasSearchError.invalidRequest }
        let generation = nextGeneration
        let (next, overflow) = generation.addingReportingOverflow(1)
        guard !overflow else { throw AtlasSearchError.unavailable }
        nextGeneration = next
        let poll: SearchPoll = { context in
            guard let context else { return 1 }
            return Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().isCanceled ? 1 : 0
        }
        return try withExtendedLifetime(cancellation) {
            let context = Unmanaged.passUnretained(cancellation).toOpaque()
            var page: SearchPage = try AtlasNativeSearch.read(owner.call {
                beginLiveResultWindow($0, generation, original.sourceGeneration, acceptedGeneration,
                    request.offset, input.mode.resultWindowCapacity)
            }, cancellation)
            var stream = SearchStream(query: input.query, scope: input.fileScope, pathScope: input.pathScope,
                mode: input.mode, nameMode: input.nameMode, caseSensitive: input.caseSensitive,
                countAllMatches: true, ownerIdentity: identity[0], discoveryPolicy: input.discoveryPolicy,
                policyReceipt: policyReceipt, catalogReceipt: catalogReceipt, generation: generation,
                windowBaseline: baseline, requestedOffset: request.offset, expectedIdentity: Array(identity.prefix(3)))
            while true {
                try stream.advance(page)
                try stream.append(page, start: 0, limit: 64)
                while stream.count < stream.retained {
                    let offset = stream.count
                    let tail: SearchPage = try AtlasNativeSearch.read(owner.call {
                        pageSearch($0, generation, UInt64(offset), 128)
                    }, cancellation)
                    try stream.append(tail, start: offset, limit: 128)
                }
                if !stream.isRunning {
                    let report = try stream.report(owner: owner, root: input.root, input: input,
                        access: access, liveSource: self)
                    if cancellation.isCanceled { throw AtlasSearchError.canceled }
                    return report
                }
                // Keep the displayed window intact until the complete new
                // bounded window is accepted; progress cannot replace its rows.
                if cancellation.isCanceled { throw AtlasSearchError.canceled }
                page = try AtlasNativeSearch.read(owner.call {
                    stepSearch($0, generation, poll, context)
                }, cancellation)
            }
        }
    }
}

/// Decode scope-field presence beside each typed body without duplicating the
/// search envelope's decoder or mistaking an absent field for JSON null.
@dynamicMemberLookup
private struct SearchEnvelope<Body: Decodable>: Decodable {
    let body: Body
    let catalogFields: AtlasSearchCatalogReceipt.Fields
    init(from decoder: Decoder) throws {
        body = try Body(from: decoder)
        catalogFields = try AtlasSearchCatalogReceipt.Fields(from: decoder)
    }
    subscript<Value>(dynamicMember keyPath: KeyPath<Body, Value>) -> Value { body[keyPath: keyPath] }
}
private typealias SearchOpen = SearchEnvelope<SearchOpenBody>
private typealias SearchPage = SearchEnvelope<SearchPageBody>

private struct SearchOpenBody: Decodable {
    let status: String
    let schema, command, owner, discovery_policy: String?
    let discovery_scope, path_basis: String?
    let discovery_directory, discovery_file: AtlasSearchCatalogReceipt.Path?
}
private struct SearchPageBody: Decodable {
    let schema, status, command, owner, source_manifest, layout_revision, query_generation: String
    let discovery_policy: String
    let discovery_scope, path_basis: String?
    let discovery_directory, discovery_file: AtlasSearchCatalogReceipt.Path?
    let needle, mode, search_strategy: String
    let case_sensitive: Bool?
    let requested_mode, realized_mode, name_mode, name_case, evidence_level, completeness_basis: String?
    let semantic_complete: Bool?
    let includes_comments_and_literals, compiler_resolved: Bool?
    let token_policy, name_syntax, unicode_normalization: String?
    let structure_file_byte_limit, unsupported_structure_files, extraction_limited_files: String?
    let structure_metadata_omitted, structure_metadata_bytes: String?
    let discovery_complete, search_in_progress, search_complete, truncated: Bool
    let count_all_matches, match_count_complete: Bool?
    let stop_reason: String?
    let catalogued_files, examined_files, scanned_files, unavailable_files, pending_files: String
    let search_scope, scope_extensions, scope_filenames, eligible_files, excluded_files: String?
    let scope_path_kind, scope_path, scope_path_hex: String?
    let scope_region_sha256, scope_region_files, scope_region_path_bytes: String?
    let scope_region_catalogued_files, scope_region_missing_files: String?
    let matches_seen, retained_hits, displayed_hits, step_count: String
    let result_source_generation, result_capture_policy, result_captured_matches, result_capture_bytes: String?
    let result_offset, skipped_matches, next_match_offset, window_verification_bytes: String?
    let has_more_matches: Bool?
    let source_bytes_read, read_calls: String?
    let hits: [SearchWireHit]
    let next_offset: String?
    let expression, primary_needle, query_syntax, predicate_scope, path_filter_domain: String?
    let max_scan_bytes, scanned_input_bytes, expression_excluded_files, expression_scope_files: String?
    let match_policy, transition_limit, transitions, max_regex_source_bytes, max_match_witness_bytes: String?
    let matcher_strategy, max_match_scalars, source_limited_files: String?
    let worker_step_policy, max_verification_step_bytes: String?
    let max_member_transitions: String?
    let work_limited: Bool?

    var regexWire: AtlasSearchRegex.Wire {
        .init(requestedMode: requested_mode, realizedMode: realized_mode, syntax: query_syntax,
            matchPolicy: match_policy, transitionLimit: transition_limit, transitions: transitions,
            scannedInputBytes: scanned_input_bytes, sourceByteLimit: max_regex_source_bytes,
            witnessByteLimit: max_match_witness_bytes, stepPolicy: worker_step_policy,
            stepByteLimit: max_verification_step_bytes, memberTransitionLimit: max_member_transitions,
            workLimited: work_limited, matcherStrategy: matcher_strategy, maxMatchScalars: max_match_scalars,
            sourceLimitedFiles: source_limited_files)
    }

    var expressionWire: AtlasSearchExpression.Wire {
        .init(expression: expression, primary_needle: primary_needle, query_syntax: query_syntax,
            predicate_scope: predicate_scope, path_filter_domain: path_filter_domain,
            max_scan_bytes: max_scan_bytes, scanned_input_bytes: scanned_input_bytes,
            expression_excluded_files: expression_excluded_files, expression_scope_files: expression_scope_files)
    }
}
private struct SearchWireHit: Decodable, Equatable {
    let hit_id, file_id, source_revision, capture_sha256, capture_byte_length: String
    let original_range: SearchWireRange
    let path: SearchWirePath
    let structure: SearchWireStructure?
    let matched_text: String?
    let original_hex, source_occurrence_id: String?
    var excerpt: AtlasSearchExcerptWire?
    func repeats(_ old: Self) -> Bool {
        hit_id == old.hit_id && file_id == old.file_id && source_revision == old.source_revision
            && capture_sha256 == old.capture_sha256 && capture_byte_length == old.capture_byte_length
            && original_range == old.original_range && path == old.path && structure == old.structure
            && AtlasSearchText.sameActualText(matched_text, old.matched_text)
            && original_hex == old.original_hex && source_occurrence_id == old.source_occurrence_id
            && (excerpt == nil || old.excerpt == nil || excerpt == old.excerpt)
    }
}
private struct SearchWireStructure: Decodable, Equatable {
    let name, kind, language, candidate_id, evidence_level: String
    let heading_slug: String?
    let qualified_name, qualification_basis: String?
    let evidence_range: SearchWireRange

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        kind = try c.decode(String.self, forKey: .kind)
        language = try c.decode(String.self, forKey: .language)
        candidate_id = try c.decode(String.self, forKey: .candidate_id)
        evidence_level = try c.decode(String.self, forKey: .evidence_level)
        heading_slug = try c.decodeIfPresent(String.self, forKey: .heading_slug)
        evidence_range = try c.decode(SearchWireRange.self, forKey: .evidence_range)
        let hasQualifiedName = c.contains(.qualified_name)
        guard hasQualifiedName == c.contains(.qualification_basis) else { throw AtlasSearchError.invalidResponse }
        qualified_name = try hasQualifiedName ? c.decode(String.self, forKey: .qualified_name) : nil
        qualification_basis = try hasQualifiedName ? c.decode(String.self, forKey: .qualification_basis) : nil
    }

    private enum CodingKeys: CodingKey {
        case name, kind, language, candidate_id, evidence_level, heading_slug, evidence_range
        case qualified_name, qualification_basis
    }

    static func == (a: Self, b: Self) -> Bool {
        a.name.utf8.elementsEqual(b.name.utf8) && a.kind == b.kind && a.language == b.language
            && a.candidate_id == b.candidate_id && a.evidence_level == b.evidence_level
            && AtlasSearchText.sameActualText(a.heading_slug, b.heading_slug)
            && AtlasSearchText.sameActualText(a.qualified_name, b.qualified_name)
            && AtlasSearchText.sameActualText(a.qualification_basis, b.qualification_basis)
            && a.evidence_range == b.evidence_range
    }
}
private struct SearchWireRange: Decodable, Equatable { let start, end: String }
private struct SearchWirePath: Decodable, Equatable { let encoding, hex, display: String }

/// A single worker-confined accumulator. Identity/coverage are pinned before
/// appending; earlier hit witnesses must be byte-identical on repeated pages.
/// Exactly one canonical all-files row order is admitted. Raw paths are never
/// reconstructed from display labels, including non-UTF-8 Unix filenames.
private struct SearchStream {
    // Query steps no longer correspond one-to-one with files. Allow two
    // metadata/finalization calls for each of 4096 admitted members, the 512
    // full 64 KiB verification slices in the 32 MiB source allowance, and an
    // empty-scope terminal call. Capture/verification bytes remain separately
    // checked; larger expression work budgets cannot create additional source.
    private static let maximumSteps = 2 * 4096 + (32 * 1024 * 1024) / (64 * 1024) + 1
    let query: String
    let scope: AtlasSearchFileScope
    let pathScope: AtlasSearchPathScope
    let mode: AtlasSearchMode
    let nameMode: AtlasSearchNameMode
    let caseSensitive: Bool
    let countAllMatches: Bool
    let ownerIdentity: String
    let discoveryPolicy: AtlasDiscoveryPolicy
    let policyReceipt: String
    let catalogReceipt: AtlasSearchCatalogReceipt
    let generation: UInt64
    let windowBaseline: SearchState?
    let requestedOffset: UInt64
    let expectedIdentity: [String]?
    let id = UUID()
    private var identity: [String]?
    private var state: SearchState?
    private var wireHits: [SearchWireHit] = []
    private var hits: [SearchHit] = []
    private var files: [String: SearchWireHit] = [:]
    private var retainedTextBytes = 0
    private var retainedStructureBytes = 0
    private var retainedExcerptBytes = 0
    init(query: String, scope: AtlasSearchFileScope, pathScope: AtlasSearchPathScope,
         mode: AtlasSearchMode, nameMode: AtlasSearchNameMode, caseSensitive: Bool = true,
         countAllMatches: Bool, ownerIdentity: String,
         discoveryPolicy: AtlasDiscoveryPolicy, policyReceipt: String, catalogReceipt: AtlasSearchCatalogReceipt,
         generation: UInt64 = 1, windowBaseline: SearchState? = nil,
         requestedOffset: UInt64 = 0, expectedIdentity: [String]? = nil) {
        self.query = query; self.scope = scope; self.pathScope = pathScope
        self.mode = mode; self.nameMode = nameMode
        self.caseSensitive = caseSensitive
        self.countAllMatches = countAllMatches
        self.ownerIdentity = ownerIdentity; self.discoveryPolicy = discoveryPolicy; self.policyReceipt = policyReceipt
        self.catalogReceipt = catalogReceipt
        self.generation = generation; self.windowBaseline = windowBaseline
        self.requestedOffset = requestedOffset; self.expectedIdentity = expectedIdentity
    }
    var isRunning: Bool { state?.running ?? true }
    var count: Int { hits.count }
    var retained: Int { state?.retained ?? 0 }
    private var beginCommand: String {
        if windowBaseline != nil { return "begin-live-window" }
        if mode == .regex { return "begin-regex" }
        return mode == .expression ? "begin-expression" : (mode.isTextual ? "begin" : "begin-structure")
    }

    mutating func advance(_ page: SearchPage) throws {
        let next = try validated(page)
        if let previous = state {
            guard page.command == "step", previous.running,
                  next.steps == previous.steps + 1, next.steps <= Self.maximumSteps,
                  next.catalogued == previous.catalogued, next.eligible == previous.eligible,
                  next.visibleMissing == previous.visibleMissing,
                  next.discovery == previous.discovery,
                  next.examined >= previous.examined, next.examined <= previous.examined + 1,
                  next.scanned >= previous.scanned, next.unavailable >= previous.unavailable,
                  next.retained >= previous.retained, next.matches >= previous.matches else { throw invalid() }
            if let window = next.liveWindow, let old = previous.liveWindow {
                guard window.sourceGeneration == old.sourceGeneration,
                      window.offset == old.offset,
                      window.capturedMatches >= old.capturedMatches,
                      window.captureBytes >= old.captureBytes,
                      window.verificationBytes >= old.verificationBytes else { throw invalid() }
            } else if next.liveWindow != nil || previous.liveWindow != nil { throw invalid() }
            if let coverage = next.structureCoverage, let old = previous.structureCoverage {
                guard coverage.advances(old) else { throw invalid() }
            } else if next.structureCoverage != nil || previous.structureCoverage != nil { throw invalid() }
            if let expression = next.expression, let old = previous.expression {
                guard expression.advances(old) else { throw invalid() }
            } else if next.expression != nil || previous.expression != nil { throw invalid() }
            if let regex = next.regex, let old = previous.regex {
                guard regex.advances(old),
                      regex.sourceLimitedFiles - old.sourceLimitedFiles <= UInt64(next.examined - previous.examined),
                      regex.sourceLimitedFiles - old.sourceLimitedFiles <= UInt64(next.unavailable - previous.unavailable) else {
                    throw invalid()
                }
                if regex.sourceLimitedFiles != old.sourceLimitedFiles {
                    guard next.scanned == previous.scanned, next.matches == previous.matches,
                          regex.transitions == old.transitions, regex.scannedInputBytes == old.scannedInputBytes else {
                        throw invalid()
                    }
                }
            } else if next.regex != nil || previous.regex != nil { throw invalid() }
        } else {
            guard page.command == beginCommand, next.steps == 0,
                  next.retained == 0, next.running else { throw invalid() }
            if let baseline = windowBaseline {
                guard next.examined == baseline.examined, next.scanned == baseline.scanned,
                      next.unavailable == baseline.unavailable, next.matches == baseline.matches,
                      next.liveWindow?.verificationBytes == 0 else { throw invalid() }
            } else {
                guard next.examined == (next.expression?.excludedFiles ?? 0),
                      next.scanned == 0, next.unavailable == 0, next.matches == 0 else { throw invalid() }
                if let expression = next.expression {
                    guard expression.scannedInputBytes == 0 else { throw invalid() }
                }
            }
            if let coverage = next.structureCoverage {
                guard coverage.unsupportedFiles == 0, coverage.extractionLimitedFiles == 0,
                      coverage.metadataOmitted == 0, coverage.metadataBytes == 0 else { throw invalid() }
            }
            if let regex = next.regex {
                guard regex.transitions == 0, regex.scannedInputBytes == 0,
                      windowBaseline != nil || !regex.workLimited else { throw invalid() }
            }
        }
        identity = [page.owner, page.source_manifest, page.layout_revision, page.query_generation]
        state = next
    }

    mutating func append(_ page: SearchPage, start: Int, limit: Int) throws {
        guard let state, try validated(page) == state,
              start == 0 || page.command == "page",
              start <= hits.count, start <= state.retained, page.hits.count <= limit else { throw invalid() }
        // A large Regex witness can shorten a metadata page. The cursor is
        // defined by the actual admitted prefix, never the requested capacity.
        let end = start + page.hits.count
        guard end <= state.retained, start == state.retained || !page.hits.isEmpty else { throw invalid() }
        if end < state.retained {
            guard let offset = page.next_offset, try number(offset) == UInt64(end) else { throw invalid() }
        } else if page.next_offset != nil { throw invalid() }
        for (offset, wire) in page.hits.enumerated() {
            let position = start + offset
            guard try number(wire.hit_id) == UInt64(position + 1) else { throw invalid() }
            if position < hits.count {
                // Output admission may omit optional context on one response.
                // If both previews are present, their captured bytes must agree.
                guard wire.repeats(wireHits[position]) else { throw invalid() }
                continue
            }
            guard position == hits.count, hits.count < Int(mode.resultWindowCapacity) else { throw invalid() }
            var hit = try decode(wire, position: position)
            var retainedWire = wire
            if let previous = files[wire.file_id] {
                guard wire.source_revision == previous.source_revision, wire.path.hex == previous.path.hex,
                      wire.capture_sha256 == previous.capture_sha256,
                      wire.capture_byte_length == previous.capture_byte_length else { throw invalid() }
                if mode == .regex {
                    guard let current = wire.source_occurrence_id, let old = previous.source_occurrence_id,
                          try number(current) > number(old),
                          try number(wire.original_range.start) >= number(previous.original_range.end) else { throw invalid() }
                }
            }
            let charge = wire.path.hex.utf8.count + 2 * wire.path.display.utf8.count
                + (hit.sourcePath?.utf8.count ?? 0) + (hit.rawPath?.count ?? 0)
                + 2 * (hit.actualText?.utf8.count ?? 0) + 2 * (hit.structure?.metadataBytes ?? 0) + 512
                + 2 * (hit.regex?.originalHex.utf8.count ?? 0)
            guard charge <= AtlasSearchRetention.witnessBytes - retainedTextBytes else { throw invalid() }
            retainedTextBytes += charge
            if let structure = hit.structure {
                let metadataBytes = structure.metadataBytes
                guard let coverage = state.structureCoverage,
                      metadataBytes <= coverage.metadataBytes - retainedStructureBytes else { throw invalid() }
                retainedStructureBytes += metadataBytes
            }
            if let excerpt = hit.excerpt {
                let previewCharge = excerpt.retainedByteCount + (wire.excerpt?.text.utf8.count ?? 0) + 256
                if previewCharge <= AtlasSearchRetention.excerptBytes - retainedExcerptBytes {
                    retainedExcerptBytes += previewCharge
                } else {
                    hit.excerpt = nil; retainedWire.excerpt = nil
                }
            }
            files[wire.file_id] = retainedWire
            wireHits.append(retainedWire)
            hits.append(hit)
        }
    }

    func report(owner: AtlasSearchCaptureOwner, root: String, input: AtlasSearchInput,
                access: AtlasSearchAccessLease, liveSource: AtlasNativeLiveWindow? = nil) throws -> AtlasSearchReport {
        guard let state, let identity, hits.count == state.retained, hits.count == wireHits.count else { throw invalid() }
        let source = try AtlasSearchCaptureIdentity(owner: number(identity[0]), manifest: number(identity[1]),
            layout: number(identity[2]), generation: number(identity[3]), catalogReceipt: catalogReceipt)
        let witnesses = try zip(hits, wireHits).map { hit, wire in
            AtlasSearchCaptureWitness(hit: hit, file: try number(wire.file_id),
                revision: try number(wire.source_revision), pathHex: wire.path.hex)
        }
        let capture = hits.isEmpty ? nil : AtlasSearchCaptureFactory.make(owner: owner,
            identity: source, root: root, needle: state.expression?.primaryNeedle ?? query, witnesses: witnesses,
            caseSensitive: caseSensitive, mode: mode, importReader: AtlasNativeSearch.importReader)
        var resultWindow: AtlasSearchResultWindow?
        if let window = state.liveWindow {
            let visibleCaptureBytes = try files.values.reduce(UInt64(0)) { total, file in
                total + (try number(file.capture_byte_length))
            }
            guard visibleCaptureBytes <= window.captureBytes else { throw invalid() }
            if !state.running {
                let retained = liveSource ?? AtlasNativeLiveWindow(owner: owner, input: input,
                    baseline: state, identity: identity, policyReceipt: policyReceipt,
                    catalogReceipt: catalogReceipt, access: access)
                let windowSource = AtlasSearchResultWindowSource(index: retained.id, input: input,
                    countAllMatches: true, live: retained)
                resultWindow = AtlasSearchResultWindow(source: windowSource, offset: window.offset,
                    skipped: window.skipped, retained: hits.count, hasMore: window.hasMore,
                    nextOffset: window.nextOffset, acceptedGeneration: generation)
            }
        }
        return AtlasSearchReport(hits: hits, complete: state.complete, truncated: state.truncated,
            unavailableFiles: state.unavailable, unsupportedFiles: state.structureCoverage?.unsupportedFiles ?? 0, matchesSeen: state.matches,
            countAllMatches: countAllMatches,
            matchCountComplete: state.complete,
            progress: AtlasSearchProgress(isRunning: state.running, examinedFiles: state.examined,
                cataloguedFiles: state.eligible), streamID: id, capture: capture,
            fileScope: scope, excludedFiles: state.catalogued - state.eligible, pathScope: pathScope,
            mode: mode, nameMode: nameMode, structureCoverage: state.structureCoverage,
            caseSensitive: caseSensitive, visibleMissingFiles: state.visibleMissing, expression: state.expression,
            discoveryPolicy: discoveryPolicy, catalogScope: catalogReceipt.scope,
            discoveryCoverage: catalogReceipt.discoveryCoverage, resultWindow: resultWindow, regex: state.regex)
    }

    private func validated(_ page: SearchPage) throws -> SearchState {
        try catalogReceipt.validate(kind: page.discovery_scope, directory: page.discovery_directory, file: page.discovery_file,
            pathBasis: page.path_basis, hasFileEcho: page.catalogFields.hasFileEcho,
            discoveryCoverage: page.catalogFields.discoveryCoverage)
        guard page.schema == "fcb.atlas-search/1", page.status == "ok",
              page.owner == ownerIdentity, page.discovery_policy.utf8.elementsEqual(policyReceipt.utf8),
              [beginCommand, "step", "page"].contains(page.command),
              page.mode == (mode == .text ? AtlasSearchText.wireMode(caseSensitive: caseSensitive) : mode.wireMode),
              (page.case_sensitive ?? true) == caseSensitive,
              mode != .expression || page.case_sensitive != nil,
              page.search_strategy == (windowBaseline != nil ? "retained-live-result-window"
                    : (mode.isTextual ? "live-capture-scan" : "live-structure-scan")),
              mode == .expression || page.needle.utf8.elementsEqual(query.utf8),
              try number(page.query_generation) == generation else { throw invalid() }
        for key in [page.owner, page.source_manifest, page.layout_revision] {
            guard try number(key) > 0 else { throw invalid() }
        }
        if let expectedIdentity {
            guard expectedIdentity == [page.owner, page.source_manifest, page.layout_revision] else { throw invalid() }
        }
        if let identity {
            guard identity == [page.owner, page.source_manifest, page.layout_revision, page.query_generation] else { throw invalid() }
        }
        let catalogued = try count(page.catalogued_files, max: catalogReceipt.scope.kind == .file ? 1
            : (pathScope.isVisible ? AtlasSearchPathScope.maximumVisibleFiles : 4096))
        try pathScope.validateEcho(kind: page.scope_path_kind, path: page.scope_path, hex: page.scope_path_hex,
            regionSHA256: page.scope_region_sha256, regionFiles: page.scope_region_files,
            regionPathBytes: page.scope_region_path_bytes)
        let eligible = try scope.eligibleFiles(kind: page.search_scope, extensions: page.scope_extensions,
            filenames: page.scope_filenames, eligible: page.eligible_files, excluded: page.excluded_files,
            catalogued: catalogued, pathScoped: !pathScope.isWorkspace)
        let expression = try page.expressionWire.admit(mode: mode, query: query,
            needle: page.needle, eligibleFiles: eligible)
        let regex = try page.regexWire.admit(mode: mode, query: query,
            caseSensitive: page.case_sensitive, countAllMatches: page.count_all_matches)
        let expressionExcluded = expression?.excludedFiles ?? 0
        let visibleMissing = try pathScope.validateRegionCoverage(catalogued: page.scope_region_catalogued_files,
            missing: page.scope_region_missing_files, eligible: eligible, searchCatalogFiles: catalogued,
            allFileTypes: scope.isAll, complete: page.search_complete)
        let examined = try count(page.examined_files, max: min(eligible, 4096 + expressionExcluded))
        guard examined >= expressionExcluded else { throw invalid() }
        let scanned = try count(page.scanned_files, max: examined - expressionExcluded)
        let unavailable = try count(page.unavailable_files, max: examined - expressionExcluded)
        if let regex {
            guard regex.sourceLimitedFiles <= UInt64(unavailable),
                  regex.sourceLimitedFiles + UInt64(scanned) <= UInt64(examined - expressionExcluded) else {
                throw invalid()
            }
        }
        let pending = try count(page.pending_files, max: eligible)
        let retained = try count(page.retained_hits, max: Int(mode.resultWindowCapacity))
        let matches = try number(page.matches_seen)
        let steps = try count(page.step_count, max: Self.maximumSteps)
        guard (page.count_all_matches ?? false) == countAllMatches,
              !countAllMatches || page.match_count_complete != nil,
              (page.match_count_complete ?? page.search_complete) == page.search_complete,
              pending == eligible - examined, matches >= UInt64(retained),
              try number(page.displayed_hits) == UInt64(retained),
              page.search_in_progress == (page.stop_reason == nil) else { throw invalid() }
        let structureCoverage: AtlasSearchStructureCoverage?
        if mode == .occurrences {
            guard nameMode == .exact,
                  page.includes_comments_and_literals == true, page.compiler_resolved == false,
                  page.token_policy == AtlasSearchOccurrencePolicy.tokenPolicy,
                  page.name_syntax == AtlasSearchOccurrencePolicy.nameSyntax,
                  page.unicode_normalization == "none" else { throw invalid() }
        } else {
            guard page.includes_comments_and_literals == nil, page.compiler_resolved == nil,
                  page.token_policy == nil, page.name_syntax == nil,
                  page.unicode_normalization == nil else { throw invalid() }
        }
        if mode.isTextual {
            guard mode == .regex || (page.requested_mode == nil && page.realized_mode == nil), page.name_mode == nil,
                  page.name_case == nil, page.evidence_level == nil, page.semantic_complete == nil,
                  page.completeness_basis == nil, page.structure_file_byte_limit == nil,
                  page.unsupported_structure_files == nil, page.extraction_limited_files == nil,
                  page.structure_metadata_omitted == nil, page.structure_metadata_bytes == nil,
                  matches <= (countAllMatches ? UInt64(32 * 1024 * 1024) : 1001) else { throw invalid() }
            structureCoverage = nil
        } else {
            guard page.requested_mode == mode.rawValue, page.realized_mode == mode.evidence,
                  page.name_mode == nameMode.rawValue,
                  page.name_case == (caseSensitive ? "sensitive" : "unicode-lowercase"),
                  page.evidence_level == mode.evidence, page.semantic_complete == false,
                  page.completeness_basis == "admitted-extraction-processing",
                  let cap = page.structure_file_byte_limit,
                  let unsupported = page.unsupported_structure_files,
                  let extraction = page.extraction_limited_files,
                  let omitted = page.structure_metadata_omitted,
                  let bytes = page.structure_metadata_bytes else { throw invalid() }
            // Symbol IDs and counts describe declarations in the admitted
            // source, independently of the bounded retained result table.
            let maximumCandidates: Int
            if mode == .symbols {
                // Older receipts omitted I/O counters; the submitted source
                // envelope still bounds their possible declaration count.
                let sourceBytes = try page.source_bytes_read.map(number) ?? UInt64(32 * 1024 * 1024)
                guard sourceBytes <= 32 * 1024 * 1024 else { throw invalid() }
                maximumCandidates = Int(min(sourceBytes, UInt64(scanned) * mode.atlasStructureFileByteLimit))
            } else { maximumCandidates = 4096 * 4096 }
            let coverage = try AtlasSearchStructureCoverage(fileByteLimit: number(cap),
                unsupportedFiles: count(unsupported, max: unavailable),
                extractionLimitedFiles: count(extraction, max: min(scanned, unavailable)),
                metadataOmitted: count(omitted, max: maximumCandidates),
                metadataBytes: count(bytes, max: 8 * 1024 * 1024))
            guard coverage.fileByteLimit == mode.atlasStructureFileByteLimit,
                  coverage.unsupportedFiles + coverage.extractionLimitedFiles <= unavailable,
                  coverage.unsupportedFiles + scanned <= examined,
                  coverage.metadataOmitted == 0 || unavailable > 0,
                  matches <= UInt64(maximumCandidates),
                  matches <= UInt64(retained + coverage.metadataOmitted + 1) else { throw invalid() }
            structureCoverage = coverage
        }
        if let stop = page.stop_reason {
            let admitted = ["all-files-examined", "file-limit", "source-byte-limit", "match-limit", "verification-byte-limit"]
            guard admitted.contains(stop) || (mode == .regex && stop == "verification-work-limit") else { throw invalid() }
            if stop == "verification-work-limit" { guard regex?.workLimited == true else { throw invalid() } }
        }
        if regex?.workLimited == true { guard !page.search_complete else { throw invalid() } }
        if countAllMatches {
            guard page.stop_reason != "match-limit",
                  page.truncated == (matches > UInt64(retained)) else { throw invalid() }
        } else if mode.isTextual {
            guard page.truncated == (page.stop_reason == "match-limit"),
                  matches <= UInt64(retained + (page.truncated ? 1 : 0)) else { throw invalid() }
        }
        if page.search_complete {
            guard !page.search_in_progress, page.discovery_complete, pending == 0,
                  unavailable == 0,
                  countAllMatches
                    ? (page.match_count_complete == true && page.stop_reason == "all-files-examined")
                    : (!page.truncated && matches == UInt64(retained))
                  else { throw invalid() }
            if let coverage = structureCoverage {
                guard coverage.unsupportedFiles == 0, coverage.extractionLimitedFiles == 0,
                      coverage.metadataOmitted == 0 else { throw invalid() }
            }
        }
        let liveWindow = try validatedWindow(page, retained: retained, matches: matches, expression: expression)
        if let baseline = windowBaseline {
            guard let original = baseline.liveWindow, let liveWindow,
                  liveWindow.sourceGeneration == original.sourceGeneration,
                  liveWindow.capturedMatches == original.capturedMatches,
                  liveWindow.captureBytes == original.captureBytes,
                  page.source_bytes_read == "0", page.read_calls == "0",
                  catalogued == baseline.catalogued, eligible == baseline.eligible,
                  visibleMissing == baseline.visibleMissing,
                  examined == baseline.examined, scanned == baseline.scanned,
                  unavailable == baseline.unavailable, matches == baseline.matches,
                  page.discovery_complete == baseline.discovery, expression == baseline.expression,
                  page.search_in_progress || (page.search_complete == baseline.complete
                    && page.stop_reason == baseline.stop) else { throw invalid() }
            if let regex, let originalRegex = baseline.regex {
                guard regex.query.utf8.elementsEqual(originalRegex.query.utf8),
                      regex.workLimited == originalRegex.workLimited,
                      regex.matcherStrategy == originalRegex.matcherStrategy,
                      regex.maxMatchScalars == originalRegex.maxMatchScalars,
                      regex.admittedSourceBytes == originalRegex.admittedSourceBytes,
                      regex.sourceLimitedFiles == originalRegex.sourceLimitedFiles else { throw invalid() }
            } else if regex != nil || baseline.regex != nil { throw invalid() }
        }
        return SearchState(catalogued: catalogued, eligible: eligible, visibleMissing: visibleMissing,
            examined: examined, scanned: scanned,
            unavailable: unavailable, retained: retained, matches: matches, steps: steps,
            running: page.search_in_progress, complete: page.search_complete,
            discovery: page.discovery_complete, truncated: page.truncated, stop: page.stop_reason,
            structureCoverage: structureCoverage, expression: expression, regex: regex, liveWindow: liveWindow)
    }

    private func validatedWindow(_ page: SearchPage, retained: Int, matches: UInt64,
                                 expression: AtlasSearchExpression?) throws -> SearchLiveWindowState? {
        let fields = [page.result_source_generation, page.result_capture_policy,
            page.result_captured_matches, page.result_capture_bytes, page.result_offset,
            page.skipped_matches, page.window_verification_bytes]
        if fields.allSatisfy({ $0 == nil }) && page.has_more_matches == nil && page.next_match_offset == nil {
            guard windowBaseline == nil, mode != .regex else { throw invalid() }
            return nil
        }
        guard mode.isTextual, countAllMatches,
              fields.allSatisfy({ $0 != nil }),
              page.result_capture_policy == "all-counted-matching-captures",
              let sourceText = page.result_source_generation, let matchText = page.result_captured_matches,
              let byteText = page.result_capture_bytes, let offsetText = page.result_offset,
              let skippedText = page.skipped_matches, let verificationText = page.window_verification_bytes,
              let hasMore = page.has_more_matches else { throw invalid() }
        let sourceGeneration = try number(sourceText), capturedMatches = try number(matchText)
        let captureBytes = try number(byteText), offset = try number(offsetText)
        let skipped = try number(skippedText), verification = try number(verificationText)
        let (end, overflow) = offset.addingReportingOverflow(UInt64(retained))
        guard sourceGeneration > 0, sourceGeneration <= generation,
              windowBaseline != nil || sourceGeneration == generation,
              capturedMatches == matches, captureBytes <= 32 * 1024 * 1024,
              matches == 0 || captureBytes > 0,
              offset == requestedOffset, skipped == min(offset, matches),
              !overflow, hasMore == (end < matches),
              verification <= (expression?.scannedInputBytes ?? 32 * 1024 * 1024),
              windowBaseline != nil || verification == 0 else { throw invalid() }
        let nextOffset = try page.next_match_offset.map(number)
        guard nextOffset == (hasMore && retained > 0 ? end : nil) else { throw invalid() }
        if mode == .regex, !page.search_in_progress, offset < matches {
            guard retained > 0 else { throw invalid() }
        }
        return SearchLiveWindowState(sourceGeneration: sourceGeneration,
            capturedMatches: capturedMatches, captureBytes: captureBytes,
            offset: offset, skipped: skipped, verificationBytes: verification,
            hasMore: hasMore, nextOffset: nextOffset)
    }

    private func decode(_ wire: SearchWireHit, position: Int) throws -> SearchHit {
        guard try number(wire.file_id) > 0, try number(wire.source_revision) > 0 else { throw invalid() }
        let start = try number(wire.original_range.start), end = try number(wire.original_range.end)
        let length = try number(wire.capture_byte_length)
        let sourceLimit = mode == .regex ? (state?.regex?.admittedSourceBytes ?? 0) : 1024 * 1024
        guard start < end, end <= length, length <= sourceLimit,
              wire.capture_sha256.utf8.count == 64,
              wire.capture_sha256.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
              wire.path.encoding == "unix-bytes", wire.path.hex.utf8.count <= 32_768,
              wire.path.display.utf8.count <= 65_536 else { throw invalid() }
        let input = Array(wire.path.hex.utf8)
        guard !input.isEmpty, input.count.isMultiple(of: 2) else { throw invalid() }
        func nibble(_ value: UInt8) throws -> UInt8 {
            switch value { case 48...57: return value - 48; case 97...102: return value - 87; default: throw invalid() }
        }
        var raw: [UInt8] = []
        raw.reserveCapacity(input.count / 2)
        for index in stride(from: 0, to: input.count, by: 2) {
            raw.append(try nibble(input[index]) * 16 + nibble(input[index + 1]))
        }
        guard !raw.contains(0), raw.first != 47,
              !raw.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                  $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
              }), scope.admitsRawPath(raw), pathScope.admitsRawPath(raw),
              catalogReceipt.scope.containsFile(raw) else { throw invalid() }
        let structure: AtlasSearchStructure?
        let regex: AtlasSearchRegexMatch?
        if mode == .regex {
            guard let ordinal = wire.source_occurrence_id, let originalHex = wire.original_hex else { throw invalid() }
            let witness = try AtlasSearchRegexMatch(sourceOccurrence: number(ordinal), originalHex: originalHex)
            guard witness.admits(text: wire.matched_text, start: start, end: end, capturedBytes: length) else { throw invalid() }
            regex = witness
        } else {
            guard wire.source_occurrence_id == nil, wire.original_hex == nil else { throw invalid() }
            regex = nil
        }
        if mode.isTextual {
            guard wire.structure == nil, mode != .expression || wire.matched_text != nil,
                  mode == .regex || AtlasSearchText.accepts(actualText: wire.matched_text,
                    needle: state?.expression?.primaryNeedle ?? query,
                    caseSensitive: caseSensitive) else { throw invalid() }
            structure = nil
        } else {
            guard wire.matched_text == nil, let value = wire.structure,
                  !value.name.isEmpty, value.name.utf8.count <= 4096,
                  !value.kind.isEmpty, value.kind.utf8.count <= 64, !value.kind.utf8.contains(0),
                  !value.language.isEmpty, value.language.utf8.count <= 64,
                  value.evidence_level == mode.evidence,
                  AtlasSearchQualification.admits(name: value.name, qualifiedName: value.qualified_name,
                    qualificationBasis: value.qualification_basis, language: value.language,
                    evidence: value.evidence_level, headingSlug: value.heading_slug, kind: value.kind),
                  value.heading_slug == nil || (value.heading_slug!.utf8.count <= 4096 && !value.heading_slug!.utf8.contains(0)),
                  length <= mode.atlasStructureFileByteLimit else { throw invalid() }
            let candidate = try number(value.candidate_id)
            let evidenceStart = try number(value.evidence_range.start)
            let evidenceEnd = try number(value.evidence_range.end)
            guard candidate > 0, candidate <= (mode == .symbols ? length : 4096), evidenceStart <= start,
                  evidenceEnd >= end, evidenceEnd <= length else { throw invalid() }
            if mode == .headings {
                guard let slug = value.heading_slug, !slug.isEmpty,
                      value.kind == "heading", value.language == "markdown",
                      evidenceStart == start, evidenceEnd == end else { throw invalid() }
            } else if mode == .occurrences {
                guard AtlasSearchOccurrencePolicy.matches(source: value.name, query: query, caseSensitive: caseSensitive),
                      value.kind == "identifier-occurrence", value.language == "text",
                      value.heading_slug == nil, evidenceStart == start, evidenceEnd == end,
                      end - start == UInt64(value.name.utf8.count)
                        || end - start == UInt64(value.name.utf16.count * 2) else { throw invalid() }
            } else {
                guard value.heading_slug == nil,
                      ["rust", "python", "javascript", "typescript", "jsx", "tsx", "go", "cpp", "swift", "java", "csharp"].contains(value.language) else { throw invalid() }
            }
            structure = AtlasSearchStructure(name: value.name, kind: value.kind, language: value.language,
                evidence: value.evidence_level, candidate: candidate, headingSlug: value.heading_slug,
                evidenceStart: evidenceStart, evidenceEnd: evidenceEnd, qualifiedName: value.qualified_name,
                qualificationOrigin: value.qualification_basis.flatMap(AtlasSearchQualification.Origin.init(rawValue:)) ?? .lexical)
        }
        return SearchHit(id: position, path: wire.path.display, sourcePath: String(bytes: raw, encoding: .utf8),
            start: start, end: end, captureSHA256: wire.capture_sha256, captureByteLength: length,
            structure: structure, actualText: wire.matched_text,
            excerpt: try wire.excerpt?.validated(hitStart: start, hitEnd: end,
                capturedBytes: length, actualText: mode.isTextual
                    ? (wire.matched_text ?? state?.expression?.primaryNeedle ?? query)
                    : (mode == .occurrences ? structure?.name : nil)), rawPath: raw, regex: regex)
    }
    private func invalid() -> AtlasSearchError { .invalidResponse }
    private func number(_ text: String) throws -> UInt64 {
        guard let value = UInt64(text), String(value) == text else { throw invalid() }
        return value
    }
    private func count(_ text: String, max: Int) throws -> Int {
        let value = try number(text)
        guard value <= UInt64(max) else { throw invalid() }
        return Int(value)
    }
}
private struct SearchState: Equatable {
    let catalogued, eligible, visibleMissing, examined, scanned, unavailable, retained: Int
    let matches: UInt64
    let steps: Int
    let running, complete, discovery, truncated: Bool
    let stop: String?
    let structureCoverage: AtlasSearchStructureCoverage?
    let expression: AtlasSearchExpression?
    let regex: AtlasSearchRegex?
    let liveWindow: SearchLiveWindowState?
}
private struct SearchLiveWindowState: Equatable {
    let sourceGeneration, capturedMatches, captureBytes, offset, skipped, verificationBytes: UInt64
    let hasMore: Bool
    let nextOffset: UInt64?
}

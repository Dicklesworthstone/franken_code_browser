// Scripted engine envelopes, not another matcher, index, or Rust execution.
import Foundation

final class IndexedFixture: @unchecked Sendable {
    struct Configuration: Sendable {
        var files = 2
        var unavailable = 0
        var pending = 0
        var discovery = true
        var ruleFingerprint: String?
        var fallback = false
        var hitCount = 2
        var captureBytes = 4096
        var countedMatches: UInt64? = nil
        var structureMetadataOmitted = 0
        var pathHex = "612e7273"
        var fileID: UInt64 = 1
        var digest = String(repeating: "a", count: 64)
        var encoding = "utf8"
        var insensitiveText = "X"
        var insensitiveRangeBytes = 1
        var expressionPrimary = "x"
        var expressionExcluded = 0
        var expressionWorkBytes: UInt64 = 8192
        var regexText = "x"
        var regexOriginalHex = "78"
        var regexBaseOffset = 0
        // Explicit scripted scope receipts; this fixture does no file matching.
        var scopedEligible: Int? = nil
        var scopedCaptured: Int? = nil
        var scopedUnavailable: Int? = nil
        var scopedHitCount: Int? = nil
        var captureEligible: Int? = nil
        var captureCaptured: Int? = nil
        var captureUnavailable: Int? = nil
        var captureVisibleCatalogued: Int? = nil
        var captureVisibleMissing = 0
    }
    private struct Session {
        let config: Configuration
        var buildStep = 0
        var queryStep = 0
        var generation: UInt64 = 1
        var needle = ""
        var scope: AtlasSearchFileScope = .all
        var pathScope: AtlasSearchPathScope = .workspace
        var captureFileScope: AtlasSearchFileScope = .all
        var capturePathScope: AtlasSearchPathScope = .workspace
        var caseSensitive = true
        var countAllMatches = false
        var resultOffset: UInt64?
        var expression: String?
        var regex = false
        var structureMode: AtlasSearchMode?
        var nameMode: AtlasSearchNameMode = .contains
        var discoveryPolicyReceipt: String?
        var catalogScope: AtlasSearchCatalogScope?
    }
    private let lock = NSLock()
    private var config = Configuration()
    private var sessions: [UInt64: Session] = [:]
    private var last: UInt64 = 9_007_199_254_740_992
    private var events: [String] = []
    private var mutation: @Sendable (String, [String: Any]) -> [String: Any] = { _, value in value }
    private var blocked: (@Sendable (String) -> Void)?
    func configure(_ change: (inout Configuration) -> Void) { lock.lock(); defer { lock.unlock() }; change(&config) }
    func patch(_ change: @escaping @Sendable (String, [String: Any]) -> [String: Any]) { lock.lock(); mutation = change; lock.unlock() }
    func block(_ work: (@Sendable (String) -> Void)?) { lock.lock(); blocked = work; lock.unlock() }
    func count(_ prefix: String) -> Int { lock.lock(); defer { lock.unlock() }; return events.filter { $0.hasPrefix(prefix) }.count }
    func record(_ event: String) { lock.lock(); events.append(event); lock.unlock() }
    var trace: [String] { lock.lock(); defer { lock.unlock() }; return events }

    var transport: AtlasIndexedSearchTransport {
        AtlasIndexedSearchTransport(create: {
            self.lock.lock(); defer { self.lock.unlock() }
            self.last += 1; self.sessions[self.last] = Session(config: self.config)
            self.events.append("create:\(self.last)"); return self.last
        }, open: { h, _, flag in try self.response("open", h, cancellation: flag) },
        indexBegin: { h, g in precondition(g == 1); return try self.response("build-begin", h) },
        indexStep: { h, g, flag in precondition(g == 1); return try self.response("build-step", h, cancellation: flag) },
        queryBegin: { h, g, index, needle in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, needle: needle)
        }, queryStep: { h, g, flag in try self.response("query-step", h, generation: g, cancellation: flag) },
        page: { h, g, start, limit in
            precondition(limit == 128)
            return try self.response("page", h, generation: g, start: Int(start))
        }, sourceReader: { h, reader, index, file, revision in
            precondition(index == 1 && revision == 1)
            return try self.response("source", h, reader: reader, sourceFile: file)
        }, close: { h in
            self.lock.lock(); defer { self.lock.unlock() }
            precondition(self.sessions.removeValue(forKey: h) != nil)
            self.events.append("close:\(h)"); return true
        }, retirementFailed: { self.record("retirement-failed") }, scopedQueryBegin: { h, g, index, needle, scope in
            precondition(index == 1 && !scope.isAll)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope)
        }, pathScopedQueryBegin: { h, g, index, needle, scope, pathScope in
            precondition(index == 1 && !pathScope.isWorkspace)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope, pathScope: pathScope)
        }, matchingQueryBegin: { h, g, index, needle, scope, pathScope, caseSensitive in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope,
                pathScope: pathScope, caseSensitive: caseSensitive)
        }, scopedIndexBegin: { h, g, scope, pathScope in
            precondition(g == 1)
            return try self.response("build-begin", h, scope: scope, pathScope: pathScope)
        }, expressionQueryBegin: { h, g, index, expression, scope, pathScope, caseSensitive in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, scope: scope,
                pathScope: pathScope, caseSensitive: caseSensitive, expression: expression)
        })
    }

    var policyAwareTransport: AtlasIndexedSearchTransport {
        var transport = self.transport
        transport.openWithPolicy = { h, _, policy, flag in
            try self.response("open", h, discoveryPolicy: policy, cancellation: flag)
        }
        return transport
    }

    var catalogAwareTransport: AtlasIndexedSearchTransport {
        var transport = self.policyAwareTransport
        transport.openWithPolicy = { h, _, policy, flag in
            try self.response("open", h, discoveryPolicy: policy, catalogScope: .workspace, cancellation: flag)
        }
        transport.openDirectoryWithPolicy = { h, _, catalog, policy, flag in
            precondition(catalog.kind == .directory)
            return try self.response("open", h, discoveryPolicy: policy, catalogScope: catalog, cancellation: flag)
        }
        transport.openFileWithPolicy = { h, _, catalog, policy, flag in
            precondition(catalog.kind == .file)
            return try self.response("open", h, discoveryPolicy: policy, catalogScope: catalog, cancellation: flag)
        }
        return transport
    }

    /// Opt-in count receipts; the default fixture keeps legacy bounded pages.
    var countedTransport: AtlasIndexedSearchTransport {
        var transport = self.transport
        transport.countedQueryBegin = { h, g, index, needle, scope, pathScope, caseSensitive in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope,
                pathScope: pathScope, caseSensitive: caseSensitive, countAllMatches: true)
        }
        transport.countedExpressionQueryBegin = { h, g, index, expression, scope, pathScope, caseSensitive in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, scope: scope,
                pathScope: pathScope, caseSensitive: caseSensitive, countAllMatches: true, expression: expression)
        }
        return transport
    }

    var windowTransport: AtlasIndexedSearchTransport {
        var transport = countedTransport
        transport.windowQueryBegin = { h, g, index, query, scope, pathScope, caseSensitive, expression, countAll, skip in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, needle: expression ? "" : query,
                scope: scope, pathScope: pathScope, caseSensitive: caseSensitive,
                countAllMatches: countAll, resultOffset: skip, expression: expression ? query : nil)
        }
        return transport
    }

    var regexTransport: AtlasIndexedSearchTransport {
        var transport = windowTransport
        transport.regexQueryBegin = { h, g, index, pattern, scope, pathScope, skip in
            precondition(index == 1)
            return try self.response("query-begin", h, generation: g, needle: pattern,
                scope: scope, pathScope: pathScope, countAllMatches: true, resultOffset: skip, regex: true)
        }
        return transport
    }

    var structuralTransport: AtlasIndexedSearchTransport {
        var transport = self.transport
        transport.structureQueryBegin = { h, g, index, mode, nameMode, needle, scope, pathScope in
            precondition(index == 1 && !mode.isTextual)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope,
                pathScope: pathScope, structureMode: mode, nameMode: nameMode)
        }
        return transport
    }

    var structuralWindowTransport: AtlasIndexedSearchTransport {
        var transport = structuralTransport
        transport.structureWindowQueryBegin = { h, g, index, mode, nameMode, needle, scope, pathScope, countAll, skip in
            precondition(index == 1 && !mode.isTextual)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope,
                pathScope: pathScope, countAllMatches: countAll, resultOffset: skip,
                structureMode: mode, nameMode: nameMode)
        }
        return transport
    }

    var matchingStructuralTransport: AtlasIndexedSearchTransport {
        var transport = structuralTransport
        transport.matchingStructureQueryBegin = { h, g, index, mode, nameMode, needle, scope, pathScope, matching in
            precondition(index == 1 && !mode.isTextual)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope,
                pathScope: pathScope, caseSensitive: matching, structureMode: mode, nameMode: nameMode)
        }
        return transport
    }

    var matchingStructuralWindowTransport: AtlasIndexedSearchTransport {
        var transport = matchingStructuralTransport
        transport.matchingStructureWindowQueryBegin = { h, g, index, mode, nameMode, needle, scope, pathScope, matching, countAll, skip in
            precondition(index == 1 && !mode.isTextual)
            return try self.response("query-begin", h, generation: g, needle: needle, scope: scope,
                pathScope: pathScope, caseSensitive: matching, countAllMatches: countAll, resultOffset: skip,
                structureMode: mode, nameMode: nameMode)
        }
        return transport
    }

    private func response(_ phase: String, _ h: UInt64, generation: UInt64 = 1,
                          needle: String = "", start: Int = 0, reader: UInt64 = 100, sourceFile: UInt64 = 1,
                          scope: AtlasSearchFileScope = .all,
                          pathScope: AtlasSearchPathScope = .workspace,
                          caseSensitive: Bool = true,
                          countAllMatches: Bool = false,
                          resultOffset: UInt64? = nil,
                          expression: String? = nil,
                          regex: Bool = false,
                          structureMode: AtlasSearchMode? = nil,
                          nameMode: AtlasSearchNameMode = .contains,
                          discoveryPolicy: AtlasDiscoveryPolicy? = nil,
                          catalogScope: AtlasSearchCatalogScope? = nil,
                          cancellation: AtlasSearchCancellation? = nil) throws -> String? {
        lock.lock(); let block = blocked; lock.unlock()
        block?(phase)
        if cancellation?.isCanceled == true { throw AtlasSearchError.canceled }
        lock.lock(); defer { lock.unlock() }
        guard var s = sessions[h] else { preconditionFailure("Use after close") }
        events.append("\(phase):\(h):\(generation)")
        if phase == "open", let discoveryPolicy {
            s.discoveryPolicyReceipt = discoveryPolicy.wireName
            if discoveryPolicy == .repositoryRules, let fingerprint = s.config.ruleFingerprint {
                s.discoveryPolicyReceipt! += ":" + fingerprint
            }
            events.append("discovery-policy:\(discoveryPolicy.rawValue)")
        }
        if phase == "open", let catalogScope {
            s.catalogScope = catalogScope
            if catalogScope.kind == .file { events.append("discovery-file:\(catalogScope.pathHex)") }
            else { events.append("discovery-directory:\(catalogScope.isWorkspace ? "workspace" : catalogScope.directoryHex)") }
        }
        if phase == "build-begin" {
            s.captureFileScope = scope; s.capturePathScope = pathScope
            events.append("capture-scope:\(scope.wireKind):\(scope.extensions ?? ""):\(scope.filenames ?? "")")
            events.append("capture-path:\(pathScope.kind.rawValue):\(pathScope.pathHex):\(pathScope.visibleIdentity ?? "")")
        }
        if phase == "build-step" { s.buildStep += 1 }
        if phase == "query-begin" {
            precondition(generation > s.generation)
            s.generation = generation; s.needle = needle; s.queryStep = 0; s.scope = scope
            s.pathScope = pathScope
            s.caseSensitive = caseSensitive
            s.countAllMatches = countAllMatches
            s.resultOffset = resultOffset
            if let resultOffset { events.append("query-window:\(resultOffset)") }
            s.expression = expression
            s.regex = regex
            if regex { events.append("query-regex:\(needle)") }
            s.structureMode = structureMode; s.nameMode = nameMode
            if let structureMode { events.append("query-structure:\(structureMode.rawValue):\(nameMode.rawValue)") }
            if let expression {
                s.needle = s.config.expressionPrimary
                events.append("query-expression:\(expression)")
            }
            events.append("query-scope:\(scope.wireKind):\(scope.extensions ?? ""):\(scope.filenames ?? "")")
            events.append("query-path:\(pathScope.kind.rawValue):\(pathScope.pathHex)")
            events.append("query-case:\(caseSensitive)")
            events.append("query-counted:\(countAllMatches)")
        }
        if phase == "query-step" || phase == "page" { precondition(s.generation == generation) }
        if phase == "query-step" { s.queryStep += 1 }
        sessions[h] = s
        let c = s.config
        let captureScoped = !s.captureFileScope.isAll || !s.capturePathScope.isWorkspace
        let captureEligible = c.captureEligible ?? (captureScoped ? c.scopedEligible ?? c.files : c.files)
        let captureUnavailable = c.captureUnavailable ?? (captureScoped ? c.scopedUnavailable ?? c.unavailable : c.unavailable)
        let captured = c.captureCaptured ?? (captureScoped ? c.scopedCaptured ?? (captureEligible - c.pending - captureUnavailable)
            : captureEligible - c.pending - captureUnavailable)
        let capturePending = captureEligible - captured - captureUnavailable
        precondition(captureEligible <= c.files && captured >= 0 && captureUnavailable >= 0 && capturePending >= 0)
        let totalBytes = captured == 0 ? 0 : c.captureBytes + max(0, captured - 1) * 100
        var value: [String: Any] = ["schema": "fcb.atlas-search/1", "status": "ok", "owner": String(h),
            "source_manifest": "1", "layout_revision": "3", "scope": "all", "workspace_files": String(c.files),
            "catalogued_files": String(c.files), "index_generation": "1"]
        if let receipt = s.discoveryPolicyReceipt { value["discovery_policy"] = receipt }
        if let catalog = s.catalogScope {
            value["discovery_scope"] = catalog.kind.rawValue
            value["discovery_directory"] = catalog.kind == .directory ? ["encoding": "unix-bytes",
                "hex": catalog.pathHex, "display": "selected folder"] as Any : NSNull()
            value["discovery_file"] = catalog.kind == .file ? ["encoding": "unix-bytes",
                "hex": catalog.pathHex, "display": "selected file"] as Any : NSNull()
            value["path_basis"] = "project-root"
            value["discovery_excluded_entries"] = "0"; value["discovery_unavailable_entries"] = "0"
            value["discovery_symlinks_not_followed"] = "0"; value["discovery_special_objects"] = "0"
        }
        if phase != "open" {
            value["capture_search_scope"] = s.captureFileScope.wireKind
            value["capture_scope_extensions"] = s.captureFileScope.extensions ?? ""
            value["capture_scope_filenames"] = s.captureFileScope.filenames ?? ""
            value["capture_scope_path_kind"] = s.capturePathScope.kind.rawValue
            value["capture_scope_path"] = s.capturePathScope.isVisible ? "" : s.capturePathScope.path
            value["capture_scope_path_hex"] = s.capturePathScope.pathHex
            value["capture_case_sensitive"] = true
            value["capture_eligible_files"] = String(captureEligible)
            value["capture_excluded_files"] = String(c.files - captureEligible)
            if s.capturePathScope.isVisible {
                value["capture_scope_region_sha256"] = s.capturePathScope.visibleIdentity
                value["capture_scope_region_files"] = String(s.capturePathScope.visibleCount ?? 0)
                value["capture_scope_region_path_bytes"] = String(Self.visiblePathBytes(s.capturePathScope))
                value["capture_scope_region_catalogued_files"] = String(c.captureVisibleCatalogued ?? captureEligible)
                value["capture_scope_region_missing_files"] = String(c.captureVisibleMissing)
            }
        }
        if phase == "open" {
            let fields: [String: Any] = ["schema": "fcb.atlas-session/1", "command": "info", "catalogued_files": String(c.files),
                "discovery_complete": c.discovery, "retention": "frozen-catalog-and-spatial-index"]
            value.merge(fields, uniquingKeysWith: { _, n in n })
        } else if phase.hasPrefix("build") {
            let examined = min(s.buildStep, captureEligible - capturePending)
            let unavailable = max(0, examined - captured), available = examined - unavailable
            let bytes = available == 0 ? 0 : c.captureBytes + max(0, available - 1) * 100
            let running = phase == "build-begin" || examined < captureEligible - capturePending
            let fields: [String: Any] = ["command": phase == "build-begin" ? "index-begin" : "index-step",
                "index_build_in_progress": running, "capture_complete": !running && capturePending == 0
                    && captureUnavailable == 0 && c.captureVisibleMissing == 0 && c.discovery,
                "captured_files": String(available), "unavailable_files": String(unavailable), "examined_files": String(examined),
                "pending_files": String(captureEligible - examined), "indexed_files": String(c.fallback ? 0 : available),
                "uncovered_files": String(c.fallback ? available : 0), "indexed_source_bytes": String(bytes),
                "initial_source_bytes_read": String(bytes), "build_steps": String(s.buildStep),
                "stop_reason": running ? NSNull() : (capturePending > 0 ? "source-byte-limit" : "all-files-examined")]
            value.merge(fields, uniquingKeysWith: { _, n in n })
            if !running {
                value["capture_manifest"] = "2"; value["index_kind"] = "retained-ephemeral-trigrams"
                value["source_observation"] = "per-file-captures-not-atomic-workspace"; value["discovery_complete"] = c.discovery
            }
        } else if phase == "source" {
            precondition(sourceFile == c.fileID)
            let path: [String: Any] = ["encoding": "unix-bytes", "hex": c.pathHex, "display": "a.rs"]
            let fields: [String: Any] = ["command": "index-open-reader", "capture_manifest": "2", "selection_namespace": "index-source",
                "file_id": String(c.fileID), "source_revision": "1", "capture_byte_length": String(c.captureBytes), "capture_sha256": c.digest,
                "path": path, "reader_owner": String(reader), "source_reopened": false, "source_observation": "retained-index-capture",
                "reader": ["schema": "fcb.reader-session/1", "status": "ok", "command": "info", "owner": String(reader),
                    "file_id": "1", "source_revision": "1", "captured_bytes": String(c.captureBytes), "encoding": c.encoding, "path": path,
                    "capture_origin": "host-supplied", "initial_source_bytes_read": "0", "initial_read_calls": "0",
                    "additional_source_bytes_read": "0", "native_presented": false]]
            value.merge(fields, uniquingKeysWith: { _, n in n })
        } else {
            let scoped = !s.scope.isAll || !s.pathScope.isWorkspace
            let eligible = scoped ? c.scopedEligible ?? c.files : c.files
            let expressionExcluded = s.expression == nil ? 0 : c.expressionExcluded
            let available = max(0, (scoped ? c.scopedCaptured ?? captured : captured) - expressionExcluded)
            let unavailable = min(scoped ? c.scopedUnavailable ?? captureUnavailable : captureUnavailable,
                eligible - expressionExcluded - available)
            let pending = eligible - expressionExcluded - available - unavailable
            precondition(eligible <= c.files && available <= captured && unavailable <= captureUnavailable && pending >= 0)
            let examined = min(s.queryStep, available)
            let scanned = s.caseSensitive && s.structureMode == nil && !s.regex ? min(1, examined) : examined
            let skipped = max(0, examined - scanned)
            let configuredCount = examined > 0 ? (scoped ? c.scopedHitCount ?? c.hitCount : c.hitCount) : 0
            let observed = examined > 0 ? (c.countedMatches ?? UInt64(configuredCount)) : 0
            let matches: UInt64
            let windowMatches: Int
            if let offset = s.resultOffset {
                matches = s.countAllMatches ? observed : min(observed, offset + 1001)
                windowMatches = Int(min(s.regex ? AtlasSearchRegex.windowCapacity : 1000, matches - min(offset, matches)))
            } else {
                windowMatches = configuredCount
                matches = s.countAllMatches && examined > 0 ? observed : UInt64(windowMatches)
            }
            let metadataOmitted = s.structureMode != nil && s.resultOffset != nil
                ? min(c.structureMetadataOmitted, windowMatches) : 0
            let count = windowMatches - metadataOmitted
            let analysisUnavailable = metadataOmitted > 0 ? 1 : 0
            let hasMore = s.resultOffset.map { matches > $0 + UInt64(windowMatches) } ?? false
            let stoppedAtWindow = s.resultOffset != nil && !s.countAllMatches && hasMore
            let running = phase == "query-begin" || (examined < available && !stoppedAtWindow)
            let complete = !running && !stoppedAtWindow && pending == 0 && unavailable == 0
                && analysisUnavailable == 0
                && (!s.pathScope.isVisible || c.captureVisibleMissing == 0) && c.discovery
            let first = phase == "page" ? start : 0, end = min(count, first + (phase == "page" ? 128 : 64))
            var rows: [[String: Any]] = []
            if first < end {
                for n in first..<end {
                    let name = s.structureMode == .occurrences && !s.caseSensitive ? c.insensitiveText : s.needle
                    let width = s.regex ? c.regexOriginalHex.utf8.count / 2
                        : s.structureMode == .occurrences && c.encoding.hasPrefix("utf16")
                        ? name.utf16.count * 2 : (s.structureMode != nil ? name.utf8.count
                        : (s.caseSensitive ? (s.expression == nil ? 1 : s.needle.utf8.count) : c.insensitiveRangeBytes))
                    let position = Int(s.resultOffset ?? 0) + n + metadataOmitted
                    let byteStart = s.regex ? c.regexBaseOffset + position * max(2, width) : position * 2
                    let range: [String: String] = ["start": String(byteStart), "end": String(byteStart + width)]
                    let path: [String: String] = ["encoding": "unix-bytes", "hex": c.pathHex, "display": "a.rs"]
                    var row: [String: Any] = ["hit_id": String(n + 1), "file_id": String(c.fileID), "source_revision": "1",
                        "capture_sha256": c.digest, "capture_byte_length": String(c.captureBytes), "original_range": range, "path": path]
                    if !s.caseSensitive && s.structureMode == nil { row["matched_text"] = c.insensitiveText }
                    else if s.expression != nil { row["matched_text"] = s.needle }
                    if s.regex {
                        row["matched_text"] = c.regexText
                        row["original_hex"] = c.regexOriginalHex
                        row["source_occurrence_id"] = String(position + 1)
                    }
                    if let mode = s.structureMode {
                        var structure: [String: Any] = ["name": name,
                            "kind": mode == .headings ? "heading" : (mode == .occurrences ? "identifier-occurrence" : "function"),
                            "language": mode == .headings ? "markdown" : (mode == .occurrences ? "text" : "rust"),
                            "candidate_id": String(n + 1), "evidence_level": mode.evidence,
                            "heading_slug": mode == .headings ? "x-\(n + 1)" : NSNull(), "evidence_range": range]
                        if s.resultOffset != nil { structure["occurrence_id"] = String(position + 1) }
                        row["structure"] = structure
                    }
                    rows.append(row)
                }
            }
            let fields: [String: Any] = ["command": phase == "query-begin" ? (s.expression == nil ? "begin-indexed" : "begin-indexed-expression") : (phase == "page" ? "page" : "step"),
                "capture_manifest": "2", "query_generation": String(generation), "needle": s.needle,
                "mode": s.caseSensitive ? "exact-decoded-literal" : "unicode-lowercase-literal",
                "case_sensitive": s.caseSensitive, "search_strategy": "retained-ephemeral-index",
                "catalogued_files": String(c.files), "discovery_complete": c.discovery,
                "examined_files": String(expressionExcluded + examined + unavailable), "scanned_files": String(scanned), "verified_files": String(scanned),
                "skipped_by_index": String(skipped), "fallback_files": String(c.fallback || !s.caseSensitive ? scanned : 0),
                "unavailable_files": String(unavailable + analysisUnavailable), "pending_files": String(eligible - expressionExcluded - examined - unavailable),
                "retained_hits": String(count), "displayed_hits": String(count), "matches_seen": String(matches), "step_count": String(s.queryStep),
                "verification_source_bytes": String(scanned == 0 ? 0 : min(c.captureBytes, totalBytes)), "source_bytes_read": "0", "read_calls": "0",
                "search_in_progress": running, "search_complete": complete,
                "truncated": matches > UInt64(count), "stop_reason": running ? NSNull() : (stoppedAtWindow ? "match-limit" : (pending > 0
                    ? (capturePending > 0 ? "source-byte-limit" : "capture-scope") : "all-files-examined")),
                "hits": rows, "next_offset": end < count ? String(end) : NSNull()]
            value.merge(fields, uniquingKeysWith: { _, n in n })
            if let offset = s.resultOffset {
                value["result_offset"] = String(offset)
                value["skipped_matches"] = String(min(offset, matches))
                value["has_more_matches"] = hasMore
                value["next_match_offset"] = hasMore && windowMatches > 0 ? String(offset + UInt64(windowMatches)) : NSNull()
                if s.structureMode != nil { value["window_matches"] = String(windowMatches) }
                value["count_all_matches"] = s.countAllMatches
                value["match_count_complete"] = complete
            }
            if let mode = s.structureMode {
                value["command"] = phase == "query-begin" ? "begin-indexed-structure" : (phase == "page" ? "page" : "step")
                value["mode"] = mode.wireMode; value["search_strategy"] = "retained-capture-structure"
                value["requested_mode"] = mode.rawValue; value["realized_mode"] = mode.evidence
                value["name_mode"] = s.nameMode.rawValue
                value["name_case"] = s.caseSensitive ? "sensitive" : "unicode-lowercase"
                value["evidence_level"] = mode.evidence; value["semantic_complete"] = false
                value["completeness_basis"] = "admitted-extraction-processing"
                value["structure_file_byte_limit"] = String(mode.atlasStructureFileByteLimit)
                value["unsupported_structure_files"] = "0"; value["extraction_limited_files"] = "0"
                let nameBytes = (s.structureMode == .occurrences && !s.caseSensitive ? c.insensitiveText : s.needle).utf8.count
                value["structure_metadata_omitted"] = String(metadataOmitted)
                value["structure_metadata_bytes"] = String(count * max(128, nameBytes + 16))
                value["fallback_files"] = "0"; value["verification_source_bytes"] = String(scanned == 0 ? 0 : c.captureBytes + (scanned - 1) * 100)
                value["count_all_matches"] = s.countAllMatches; value["match_count_complete"] = complete
                if mode == .occurrences {
                    value["includes_comments_and_literals"] = true; value["compiler_resolved"] = false
                    value["token_policy"] = AtlasSearchOccurrencePolicy.tokenPolicy
                    value["name_syntax"] = AtlasSearchOccurrencePolicy.nameSyntax; value["unicode_normalization"] = "none"
                }
            }
            if s.countAllMatches {
                value["count_all_matches"] = true
                value["match_count_complete"] = complete
            }
            if let expression = s.expression {
                let scannedInput = UInt64(scanned) * c.expressionWorkBytes
                value["mode"] = "decoded-text-expression"; value["expression"] = expression
                value["primary_needle"] = s.needle; value["query_syntax"] = "fcb-bounded-expression/1"
                value["predicate_scope"] = "same-complete-capture"; value["path_filter_domain"] = "utf8-or-escaped-search-key"
                value["max_scan_bytes"] = String(AtlasSearchExpression.scanLimit)
                value["scanned_input_bytes"] = String(scannedInput); value["verification_source_bytes"] = String(scannedInput)
                value["expression_excluded_files"] = String(expressionExcluded)
                value["expression_scope_files"] = String(eligible - expressionExcluded)
                value["eligible_captured_files"] = String(available)
                value["scoped_capture_unavailable_files"] = String(unavailable)
            }
            if s.regex {
                let inspected = scanned == 0 ? 0 : c.captureBytes + (scanned - 1) * 100
                value["command"] = phase == "query-begin" ? "begin-indexed-regex" : (phase == "page" ? "page" : "step")
                value["mode"] = "decoded-text-regex"; value["search_strategy"] = "retained-capture-regex"
                value["requested_mode"] = "regex"; value["realized_mode"] = "decoded-text-regex"
                value["query_syntax"] = "fcb-bounded-regex/1"; value["match_policy"] = "leftmost-longest-nonoverlapping"
                value["transition_limit"] = String(AtlasSearchRegex.transitionLimit)
                value["transitions"] = String(scanned * 20); value["scanned_input_bytes"] = String(inspected)
                value["max_regex_source_bytes"] = String(AtlasSearchRegex.completeSourceByteLimit)
                value["max_match_witness_bytes"] = String(AtlasSearchRegex.witnessByteLimit)
                value["worker_step_policy"] = "one-complete-capture"
                value["max_verification_step_bytes"] = String(AtlasSearchRegex.completeSourceByteLimit)
                value["max_member_transitions"] = "67108864"; value["work_limited"] = false
                value["fallback_files"] = String(scanned); value["verification_source_bytes"] = String(inspected)
            }
            if scoped {
                value["search_scope"] = s.scope.wireKind
                value["scope_extensions"] = s.scope.extensions ?? ""
                value["scope_filenames"] = s.scope.filenames ?? ""
                value["eligible_files"] = String(eligible)
                value["excluded_files"] = String(c.files - eligible)
                value["eligible_captured_files"] = String(available)
                value["scoped_capture_unavailable_files"] = String(unavailable)
                value["scope_path_kind"] = s.pathScope.kind.rawValue
                value["scope_path"] = s.pathScope.isVisible ? "" : s.pathScope.path
                value["scope_path_hex"] = s.pathScope.pathHex
                if s.pathScope.isVisible {
                    value["scope_region_sha256"] = s.pathScope.visibleIdentity
                    value["scope_region_files"] = String(s.pathScope.visibleCount ?? 0)
                    value["scope_region_path_bytes"] = String(Self.visiblePathBytes(s.pathScope))
                    value["scope_region_catalogued_files"] = String(c.captureVisibleCatalogued ?? eligible)
                    value["scope_region_missing_files"] = String(c.captureVisibleMissing)
                }
            }
        }
        value = mutation(phase, value)
        return String(decoding: try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }

    private static func visiblePathBytes(_ scope: AtlasSearchPathScope) -> Int {
        scope.path.split(separator: ",").reduce(0) { $0 + $1.utf8.count / 2 }
    }
}

final class IndexReports: @unchecked Sendable {
    private let lock = NSLock()
    private var reports: [AtlasSearchReport] = []
    func offer(_ value: AtlasSearchReport) { lock.lock(); reports.append(value); lock.unlock() }
    func clear() { lock.lock(); reports = []; lock.unlock() }
    var values: [AtlasSearchReport] { lock.lock(); defer { lock.unlock() }; return reports }
}

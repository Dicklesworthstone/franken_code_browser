// Full production worker, typed JSON decoder, captured-source handoff and
// original owner retirement. Scripted envelopes are NOT actual Rust execution.
import Foundation
import Dispatch

@main private enum AtlasIndexedSearchTests {
    @MainActor private static var checks = 0
    @MainActor private static func check(_ value: @autoclosure () -> Bool, _ label: String) {
        precondition(value(), label); checks += 1
    }
    @MainActor private static func run(_ worker: AtlasIndexedSearch, query: String = "x", root: String = "/repo",
                                      access: AnyObject? = nil, flag: AtlasSearchCancellation = AtlasSearchCancellation(),
                                      reports: IndexReports = IndexReports(), caseSensitive: Bool = true,
                                      countAllMatches: Bool? = nil,
                                      discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules) throws -> AtlasSearchReport {
        try worker.runScoped(input: AtlasSearchInput(root: root, query: query, caseSensitive: caseSensitive,
            countAllMatches: countAllMatches, discoveryPolicy: discoveryPolicy),
            cancellation: flag, access: AtlasSearchAccessLease(access), progress: reports.offer)
    }
    @MainActor private static func scoped(_ worker: AtlasIndexedSearch, scope: AtlasSearchFileScope,
                                         pathScope: AtlasSearchPathScope = .workspace,
                                         flag: AtlasSearchCancellation = AtlasSearchCancellation()) throws -> AtlasSearchReport {
        try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x", fileScope: scope, pathScope: pathScope),
            cancellation: flag, access: AtlasSearchAccessLease(nil), progress: { _ in })
    }
    @MainActor private static func wait(_ condition: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        while !condition() && Date() < deadline { Thread.sleep(forTimeInterval: 0.001) }
        check(condition(), "Timed out awaiting deferred retirement")
    }
    @MainActor private static func reject(_ phase: String, _ key: String, value: String) throws {
        let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
        f.patch { p, object in var object = object; if p == phase { object[key] = value }; return object }
        do { _ = try run(w); preconditionFailure("Accepted bad \(phase).\(key)") }
        catch AtlasSearchError.invalidResponse { checks += 1 }
    }
    private static func withExcerpts(_ original: [String: Any], text: String = "x context") -> [String: Any] {
        var value = original
        if let rows = original["hits"] as? [[String: Any]] {
            value["hits"] = rows.map { originalRow in
                var row = originalRow
                let range = row["original_range"] as! [String: String]
                let start = UInt64(range["start"]!)!
                row["excerpt"] = ["text": text,
                    "original_range": ["start": String(start), "end": String(start + UInt64(text.utf8.count))],
                    "match_utf8_range": ["start": "0", "end": "1"],
                    "has_replacements": false, "clipped_start": start != 0, "clipped_end": true] as [String: Any]
                return row
            }
        }
        return value
    }
    @MainActor private static func lowercaseOccurrencesKeepOriginalSpelling() throws {
        for (source, query, accepted) in [
            ("Scan", "scan", true), ("Scanner", "scan", false),
            ("İ", "i\u{307}", true), ("İ", "i", false),
            ("ΟΣ", "οσ", true), ("ΟΣ", "ος", false),
            ("Straße", "STRASSE", false), ("é", "e\u{301}", false)
        ] {
            check(AtlasSearchOccurrencePolicy.matches(source: source, query: query, caseSensitive: false) == accepted,
                "Occurrence witnesses use full scalar-lowercase tokens without case folding or normalization")
        }
        for encoding in ["utf8", "utf16le", "utf16be"] {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.encoding = encoding; $0.insensitiveText = "İ" }
            let worker = AtlasIndexedSearch(transport: f.matchingStructuralTransport)
            let input = try AtlasSearchInput(root: "/repo", query: "i\u{307}", mode: .occurrences,
                nameMode: .prefix, caseSensitive: false, countAllMatches: false)
            let report = try worker.runScoped(input: input, cancellation: AtlasSearchCancellation(),
                access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(!input.caseSensitive && input.nameMode == .exact && !report.caseSensitive && report.complete,
                "Captured occurrence queries retain their submitted lowercase policy")
            check(report.hits.count == 2 && report.hits[0].structure?.name == "İ"
                && report.hits[0].end - report.hits[0].start == 2 && report.hits[0].actualText == nil,
                "Lowercase expansion retains original source spelling and encoding-specific byte coordinates")
            let target = report.capture!.target(report.hits[0])!
            check(target.needle.utf8.elementsEqual("İ".utf8)
                && target.occurrenceQuery?.utf8.elementsEqual(input.query.utf8) == true && !target.caseSensitive,
                "The reader receives exact source spelling plus the independently frozen occurrence query")
            _ = try target.openReader(100)
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.insensitiveText = String(repeating: "K", count: 512) }
            let input = try AtlasSearchInput(root: "/repo", query: String(repeating: "K", count: 512),
                mode: .occurrences, caseSensitive: false)
            let report = try AtlasIndexedSearch(transport: f.matchingStructuralTransport).runScoped(input: input,
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            let target = report.capture!.target(report.hits[0])!
            check(target.needle.utf8.count == 1536 && target.occurrenceQuery?.utf8.count == 512,
                "A longer original spelling does not replace the bounded retained-reference query")
        }
        do {
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.structuralTransport)
            let input = try AtlasSearchInput(root: "/repo", query: "x", mode: .occurrences, caseSensitive: false)
            do { _ = try worker.runScoped(input: input, cancellation: AtlasSearchCancellation(),
                    access: AtlasSearchAccessLease(nil), progress: { _ in })
                preconditionFailure("A legacy structural transport silently substituted exact matching") }
            catch AtlasSearchError.unsupportedMatching { checks += 1 }
            check(f.count("create:") == 0, "Unsupported occurrence policies refuse before discovery and capture")
        }
        for defect in ["name_case", "case_sensitive", "source_name"] {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.insensitiveText = "X" }
            f.patch { phase, original in
                guard phase == "query-step" else { return original }
                var value = original
                if defect == "name_case" { value["name_case"] = "sensitive" }
                else if defect == "case_sensitive" { value["case_sensitive"] = true }
                else {
                    var hits = value["hits"] as! [[String: Any]]
                    var structure = hits[0]["structure"] as! [String: Any]
                    structure["name"] = "Y"; hits[0]["structure"] = structure; value["hits"] = hits
                }
                return value
            }
            let input = try AtlasSearchInput(root: "/repo", query: "x", mode: .occurrences, caseSensitive: false)
            do { _ = try AtlasIndexedSearch(transport: f.matchingStructuralTransport).runScoped(input: input,
                    cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
                preconditionFailure("A forged lowercase occurrence policy or source spelling was accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
    }

    @MainActor private static func qualifiedCapturedNamesAndLowercaseModes() throws {
        for mode in [AtlasSearchMode.symbols, .headings] {
            for windowed in [false, true] {
                let fixture = IndexedFixture()
                fixture.configure { $0.files = 1 }
                fixture.patch { phase, original in
                    guard original["mode"] as? String == mode.wireMode,
                        phase == "query-step" || phase == "page" else { return original }
                    var value = original
                    if var rows = value["hits"] as? [[String: Any]] {
                        for index in rows.indices {
                            var witness = rows[index]["structure"] as! [String: Any]
                            witness["name"] = "X"
                            if mode == .symbols {
                                witness["qualified_name"] = "module::X"
                                witness["qualification_basis"] = AtlasSearchQualification.basis
                            }
                            let start = (rows[index]["original_range"] as! [String: String])["start"]!
                            let range = ["start": start, "end": String(UInt64(start)! + 1)]
                            rows[index]["original_range"] = range; witness["evidence_range"] = range
                            rows[index]["structure"] = witness
                        }
                        value["hits"] = rows
                    }
                    return value
                }
                let transport = windowed ? fixture.matchingStructuralWindowTransport : fixture.matchingStructuralTransport
                let worker = AtlasIndexedSearch(transport: transport)
                let input = try AtlasSearchInput(root: "/repo", query: mode == .symbols ? "module::x" : "x",
                    mode: mode, caseSensitive: false, countAllMatches: false)
                let report = try worker.runScoped(input: input, cancellation: AtlasSearchCancellation(),
                    access: AtlasSearchAccessLease(nil), progress: { _ in })
                let hit = report.hits[0]
                check(!report.caseSensitive && report.complete && hit.structure?.name == "X"
                    && hit.end - hit.start == 1 && fixture.count("query-case:false") == 1,
                    "Captured structural queries preserve lowercase policy and exact leaf ranges")
                if mode == .symbols {
                    check(hit.structure?.displayName == "module::X", "Captured rows display named ancestors")
                    var changed = hit, structure = hit.structure!
                    structure.qualifiedName = "Other::X"; changed.structure = structure
                    check(report.capture?.target(changed) == nil, "Forged ancestry cannot activate a retained source")
                }
                let target = report.capture!.target(hit)!
                _ = try run(worker, query: "replacement")
                _ = try target.openReader(100)
                check(fixture.count("build-begin:") == 1 && fixture.count("source:") == 1,
                    "Qualified targets survive later queries without rereading source")
            }
        }

        for defect in ["orphan-name", "orphan-basis", "null-pair", "basis", "leaf", "oversized", "budget", "repeated-qualification"] {
            let fixture = IndexedFixture()
            fixture.patch { phase, original in
                guard phase == "query-step" else { return original }
                var value = original, rows = value["hits"] as! [[String: Any]]
                for index in rows.indices {
                    var witness = rows[index]["structure"] as! [String: Any]
                    witness["qualified_name"] = "Café::x"; witness["qualification_basis"] = AtlasSearchQualification.basis
                    if index == 0 {
                        switch defect {
                        case "orphan-name": witness.removeValue(forKey: "qualification_basis")
                        case "orphan-basis": witness.removeValue(forKey: "qualified_name")
                        case "null-pair": witness["qualified_name"] = NSNull(); witness["qualification_basis"] = NSNull()
                        case "basis": witness["qualification_basis"] = "semantic"
                        case "leaf": witness["qualified_name"] = "crate::other"
                        case "oversized": witness["qualified_name"] = String(repeating: "a", count: 4096) + "::x"
                        case "budget": value["structure_metadata_bytes"] = "2"
                        default:
                            if value["step_count"] as? String == "2" { witness["qualified_name"] = "Cafe\u{301}::x" }
                        }
                    }
                    rows[index]["structure"] = witness
                }
                value["hits"] = rows; return value
            }
            let input = try AtlasSearchInput(root: "/repo", query: "x", mode: .symbols)
            do {
                _ = try AtlasIndexedSearch(transport: fixture.structuralTransport).runScoped(input: input,
                    cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
                preconditionFailure("Invalid captured qualified-name witness was accepted: " + defect)
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
    }

    @MainActor private static func structuralSearch() throws {
        func search(_ worker: AtlasIndexedSearch, _ mode: AtlasSearchMode,
                    nameMode: AtlasSearchNameMode = .contains,
                    scope: AtlasSearchFileScope = .all, pathScope: AtlasSearchPathScope = .workspace,
                    reports: IndexReports = IndexReports()) throws -> AtlasSearchReport {
            try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x", fileScope: scope,
                pathScope: pathScope, mode: mode, nameMode: nameMode), cancellation: AtlasSearchCancellation(),
                access: AtlasSearchAccessLease(nil), progress: reports.offer)
        }
        do {
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.structuralTransport)
            let text = try run(worker)
            let source = text.capture!.target(text.hits[0])!
            var selected: [AtlasSearchCapturedHit] = [source]
            for mode in [AtlasSearchMode.symbols, .headings, .occurrences] {
                let report = try search(worker, mode, nameMode: .prefix)
                check(report.complete && report.mode == mode && !report.countAllMatches,
                    "Each structural mode searches the same complete captured source universe")
                check(report.nameMode == mode.effectiveNameMode(.prefix)
                    && report.structureCoverage?.fileByteLimit == mode.atlasStructureFileByteLimit,
                    "Structural name policy and extraction bounds survive the report boundary")
                check(report.indexStatus?.reused == true && report.indexStatus?.verifiedFiles == 2
                    && report.indexStatus?.skippedFiles == 0 && report.indexStatus?.verificationBytes == 4196,
                    "Extraction visits captured sources without claiming trigram skips")
                check(report.hits.allSatisfy { $0.structure?.mode == mode && $0.actualText == nil },
                    "Structural rows preserve qualified evidence rather than text-match claims")
                check(report.resultLabel == mode.resultLabel && report.summary.contains("Captured index;"),
                    "Structural result labels and summaries retain the frozen-source distinction")
                let hit = report.hits[0]
                var forged = hit
                forged.structure = nil
                check(report.capture?.target(forged) == nil, "Removing structural evidence cannot forge activation")
                let target = report.capture!.target(hit)!
                check(target.mode == mode, "Captured activation retains structural mode")
                selected.append(target)
            }
            _ = try run(worker, query: "another query")
            for target in selected { _ = try target.openReader(100) }
            check(f.count("create:") == 1 && f.count("build-begin:") == 1 && f.count("build-step:") == 2
                && f.count("source:") == 4, "Mode edits reuse one index and all earlier source capabilities remain valid")
            check(f.count("query-structure:occurrences:exact") == 1,
                "Occurrence requests normalize the name policy to exact before the bridge")
        }
        do {
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.transport)
            do { _ = try search(worker, .symbols); preconditionFailure("Missing structural capability accepted") }
            catch AtlasSearchError.unavailable { checks += 1 }
            check(f.count("create:") == 0, "Legacy transports refuse structural requests before any discovery or capture")
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.captureBytes = 1024 * 1024 }
            let report = try search(AtlasIndexedSearch(transport: f.structuralTransport), .occurrences)
            check(report.complete && report.structureCoverage?.fileByteLimit == 1024 * 1024
                && report.hits[0].captureByteLength == 1024 * 1024,
                "Indexed occurrences admit the complete atlas capture above the old extractor ceiling")
            check(report.capture?.target(report.hits[0]) != nil,
                "The larger indexed occurrence keeps its exact captured source authority")
        }

        for mode in [AtlasSearchMode.occurrences, .symbols, .headings] {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                if (phase == "query-step" || phase == "page"), value["examined_files"] as? String == "2" {
                    value["skipped_by_index"] = "1"; value["scanned_files"] = "1"
                    value["verified_files"] = "1"; value["verification_source_bytes"] = "4096"
                }
                return value
            }
            do {
                let report = try search(AtlasIndexedSearch(transport: f.structuralTransport), mode)
                check(mode == .occurrences && report.complete && report.indexStatus?.skippedFiles == 1
                    && report.indexStatus?.verifiedFiles == 1, "Only occurrences can certify a structural skip")
            } catch AtlasSearchError.invalidResponse {
                check(mode != .occurrences, "Valid whole-token skip failed capture accounting")
            }
        }
        // A late symbol in a full 1 MiB captured source keeps its original
        // range through index-to-reader transfer, independently of query state.
        // Scripted receipts do not claim execution of the Rust extractor.
        for encoding in ["utf8", "utf16le", "utf16be"] {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.hitCount = 1; $0.captureBytes = 1_048_576; $0.encoding = encoding }
            let start: UInt64 = encoding == "utf8" ? 1_048_575 : 1_048_574
            f.patch { phase, original in
                var value = original
                if phase == "query-step", value["requested_mode"] as? String == "symbols",
                   let originalRows = value["hits"] as? [[String: Any]] {
                    value["hits"] = originalRows.map { originalRow in
                        var row = originalRow, structure = row["structure"] as! [String: Any]
                        let range = ["start": String(start), "end": "1048576"]
                        row["original_range"] = range; structure["evidence_range"] = range
                        structure["candidate_id"] = "4097"
                        row["structure"] = structure; return row
                    }
                }
                return value
            }
            let worker = AtlasIndexedSearch(transport: f.structuralTransport)
            let report = try search(worker, .symbols)
            check(report.complete && report.structureCoverage?.fileByteLimit == 1_048_576
                && report.hits[0].start == start && report.hits[0].end == 1_048_576
                && report.hits[0].structure?.candidate == 4097,
                "Large captured symbol range or source-global declaration ID was rejected")
            let target = report.capture!.target(report.hits[0])!
            _ = try run(worker, query: "replacement")
            let imported = try AtlasIndexWire.decode(target.openReader(100))
            let capturedBytes = try imported.number("captured_bytes")
            let actualEncoding = try imported.text("encoding")
            check(capturedBytes == 1_048_576 && actualEncoding == encoding
                && target.start == start && target.end == 1_048_576 && f.count("source:") == 1
                && f.count("build-begin:") == 1,
                "A replaced query lost the retained large-symbol reader or reread source")
        }
        for wrongLimit in ["65536", "1048577"] {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                if phase == "query-step" { value["structure_file_byte_limit"] = wrongLimit }
                return value
            }
            do { _ = try search(AtlasIndexedSearch(transport: f.structuralTransport), .symbols)
                preconditionFailure("Captured symbols admitted an obsolete or excessive extractor limit") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }

        for wrongLimit in ["524288", "33554432"] {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                if phase == "query-step" { value["structure_file_byte_limit"] = wrongLimit }
                return value
            }
            do { _ = try search(AtlasIndexedSearch(transport: f.structuralTransport), .occurrences)
                preconditionFailure("Indexed occurrence coverage accepted another surface's source limit") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.hitCount = 200 }
            let worker = AtlasIndexedSearch(transport: f.structuralTransport)
            let reports = IndexReports()
            let report = try search(worker, .headings, nameMode: .exact, reports: reports)
            check(report.hits.count == 200 && f.count("page:") > 0
                && report.hits[199].structure?.candidate == 200,
                "Paged structural metadata and source witnesses survive bounded page delivery")
            check(reports.values.allSatisfy { $0.mode == .headings && $0.nameMode == .exact },
                "Index-build progress retains the requested mode and name policy")
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.files = 3; $0.captureEligible = 1; $0.captureCaptured = 1
                $0.scopedEligible = 1; $0.scopedCaptured = 1; $0.scopedHitCount = 1 }
            let worker = AtlasIndexedSearch(transport: f.structuralTransport)
            _ = try search(worker, .symbols, pathScope: AtlasSearchPathScope(kind: .file, path: "a.rs"))
            let broader = try search(worker, .occurrences)
            check(!broader.complete && broader.indexStatus?.uncapturedFiles == 2 && broader.indexStatus?.reused == true,
                "A broader structural query reports uncaptured members instead of opening live paths")
            check(f.count("build-begin:") == 1, "Scope broadening leaves capture membership immutable")
        }
        do {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                if phase == "query-step", value["step_count"] as? String == "2" {
                    value["scanned_files"] = "1"; value["verified_files"] = "1"
                    value["verification_source_bytes"] = "4096"
                    value["unsupported_structure_files"] = "1"; value["unavailable_files"] = "1"
                    value["search_complete"] = false; value["match_count_complete"] = false
                }
                return value
            }
            let report = try search(AtlasIndexedSearch(transport: f.structuralTransport), .symbols)
            check(!report.complete && report.unsupportedFiles == 1 && report.unavailableFiles == 1
                && report.hits.count == 2, "Unsupported captured members preserve useful rows with partial extraction coverage")
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.hitCount = 0 }
            f.patch { phase, original in
                var value = original
                if phase == "query-step" {
                    value["scanned_files"] = "0"; value["verified_files"] = "0"
                    value["extraction_limited_files"] = "1"; value["unavailable_files"] = "1"
                    value["search_complete"] = false; value["match_count_complete"] = false
                }
                return value
            }
            let report = try search(AtlasIndexedSearch(transport: f.structuralTransport), .headings)
            check(!report.complete && report.structureCoverage?.extractionLimitedFiles == 1
                && report.indexStatus?.verifiedFiles == 0 && report.indexStatus?.verificationBytes == 4096,
                "Heading qualification failure preserves admitted work without claiming accepted extraction")
        }
        // Wire admission only; Rust public-route cases own declaration extraction.
        for language in ["java", "csharp", "javascript", "typescript", "jsx", "tsx", "cpp", "kotlin"] {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                if phase == "query-step", let originalRows = value["hits"] as? [[String: Any]] {
                    value["hits"] = originalRows.map { originalRow in
                        var row = originalRow, structure = originalRow["structure"] as! [String: Any]
                        structure["language"] = language; row["structure"] = structure
                        return row
                    }
                }
                return value
            }
            if language == "kotlin" {
                do { _ = try search(AtlasIndexedSearch(transport: f.structuralTransport), .symbols)
                    preconditionFailure("Unknown symbol language accepted by captured search") }
                catch AtlasSearchError.invalidResponse { checks += 1 }
            } else {
                let report = try search(AtlasIndexedSearch(transport: f.structuralTransport), .symbols)
                check(report.hits.count == 2 && report.hits.allSatisfy { $0.structure?.language == language },
                    "Supported structural language metadata was refused by captured search")
                check(report.capture?.target(report.hits[0])?.mode == .symbols,
                    "Declaration language lost captured activation authority")
            }
        }
        for defect in ["strategy", "io", "mode", "semantic", "name-policy", "range", "candidate", "candidate-beyond-source", "missing-evidence", "repeated-evidence"] {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                guard phase == "query-step" else { return value }
                switch defect {
                case "strategy": value["search_strategy"] = "retained-ephemeral-index"
                case "io": value["source_bytes_read"] = "1"
                case "mode": value["requested_mode"] = "headings"
                case "semantic": value["semantic_complete"] = true
                case "name-policy": value["name_mode"] = "exact"
                default:
                    var rows = value["hits"] as! [[String: Any]]
                    var structure = rows[0]["structure"] as! [String: Any]
                    if defect == "range" { structure["evidence_range"] = ["start": "1", "end": "1"] }
                    if defect == "candidate" { structure["candidate_id"] = "0" }
                    if defect == "candidate-beyond-source" {
                        structure["candidate_id"] = String(UInt64(rows[0]["capture_byte_length"] as! String)! + 1)
                    }
                    if defect == "repeated-evidence", value["step_count"] as? String == "2" { structure["name"] = "changed" }
                    rows[0]["structure"] = defect == "missing-evidence" ? NSNull() : structure
                    value["hits"] = rows
                }
                return value
            }
            do { _ = try search(AtlasIndexedSearch(transport: f.structuralTransport), .symbols)
                preconditionFailure("Invalid captured structural receipt accepted: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture()
            f.patch { phase, original in
                guard phase == "query-begin" else { return original }
                return ["schema": "fcb.atlas-search/1", "status": "error", "error": ["code": "REFERENCE_INVALID_NAME"]]
            }
            do { _ = try search(AtlasIndexedSearch(transport: f.structuralTransport), .occurrences)
                preconditionFailure("Invalid identifier query accepted") }
            catch AtlasSearchError.query(let code) { check(code == "REFERENCE_INVALID_NAME", "Shared token-policy query failures remain actionable") }
        }
    }

    @MainActor private static func countedSearch() throws {
        do {
            let f = IndexedFixture(), reports = IndexReports()
            f.configure { $0.hitCount = 1000; $0.countedMatches = 3000 }
            let w = AtlasIndexedSearch(transport: f.countedTransport)
            let first = try run(w, reports: reports)
            check(first.complete && first.truncated && first.countAllMatches && first.matchCountComplete,
                "An exhaustive count remains complete when retained results are capped")
            check(first.matchesSeen == 3000 && first.hits.count == 1000
                && first.hits.map(\.id) == Array(0..<1000), "Counted totals do not expand or renumber retained witnesses")
            check(first.summary.contains("3000 exact matches") && first.summary.contains("first 1000 retained"),
                "Completed indexed search presents the total separately from its retained rows")
            check(reports.values.contains { $0.isInProgress && $0.countAllMatches && !$0.matchCountComplete
                && $0.truncated && $0.matchesSeen == 3000 && $0.hits.count == 1000
                && $0.summary.contains("counted so far") }, "Progressive counts stay provisional past the row limit")
            let target = first.capture!.target(first.hits[999])!
            let next = try run(w)
            check(next.indexStatus?.reused == true && next.matchesSeen == 3000
                && next.streamID != first.streamID && f.count("build-step:") == 2 && f.count("open:") == 1,
                "Repeated full counts reuse the captured index without recapturing live files")
            _ = try target.openReader(100)
            check(f.count("source:") == 1 && f.count("query-counted:true") == 2,
                "Bounded retained witnesses still open their original source after another counted query")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.countedTransport)
            let insensitive = try run(w, caseSensitive: false)
            let expression = try w.runScoped(input: AtlasSearchInput(root: "/repo", query: "x", mode: .expression),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(!insensitive.countAllMatches && !expression.countAllMatches && f.count("query-counted:true") == 0,
                "Insensitive literals and expressions retain their existing bounded semantics")
            let legacy = try run(AtlasIndexedSearch(transport: IndexedFixture().transport))
            check(!legacy.countAllMatches && legacy.complete, "Legacy bounded transports remain supported")
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.files = 3; $0.scopedEligible = 1; $0.scopedCaptured = 1
                $0.hitCount = 1000; $0.countedMatches = 3000 }
            var transport = f.countedTransport
            transport.scopedQueryBegin = nil; transport.pathScopedQueryBegin = nil
            let w = AtlasIndexedSearch(transport: transport)
            let path = try AtlasSearchPathScope(kind: .file, path: "a.rs")
            let scope = try AtlasSearchFileScope(extensions: ["rs"])
            let selected = try scoped(w, scope: scope, pathScope: path)
            check(selected.complete && selected.matchCountComplete && selected.matchesSeen == 3000
                && selected.fileScope == scope && selected.pathScope == path && selected.excludedFiles == 2,
                "The counted admission carries file-type and exact-path scopes without legacy scoped entry points")
            let broader = try run(w)
            check(!broader.complete && !broader.matchCountComplete && broader.countAllMatches
                && broader.matchesSeen == 3000 && broader.indexStatus?.uncapturedFiles == 2,
                "Widening a query beyond its original captures cannot claim a global total")
        }
        for reason in ["pending", "unavailable", "discovery", "verification"] {
            let f = IndexedFixture()
            f.configure { c in
                c.files = 3; c.hitCount = 1000; c.countedMatches = 3000
                if reason == "pending" { c.pending = 1 }
                if reason == "unavailable" { c.unavailable = 1 }
                if reason == "discovery" { c.discovery = false }
            }
            if reason == "verification" {
                f.patch { phase, original in
                    var value = original
                    if (phase == "query-step" || phase == "page"), value["step_count"] as? String == "1" {
                        value["search_in_progress"] = false; value["stop_reason"] = "verification-byte-limit"
                    }
                    return value
                }
            }
            let partial = try run(AtlasIndexedSearch(transport: f.countedTransport))
            check(partial.countAllMatches && !partial.complete && !partial.matchCountComplete
                && partial.truncated && partial.matchesSeen == 3000 && partial.hits.count == 1000
                && partial.summary.contains("total count is not complete"),
                "Incomplete \(reason) coverage cannot label its observed count as exhaustive")
        }
        do {
            let f = IndexedFixture(), flag = AtlasSearchCancellation(), reports = IndexReports()
            f.configure { $0.hitCount = 1000; $0.countedMatches = 3000 }
            let w = AtlasIndexedSearch(transport: f.countedTransport)
            do {
                _ = try w.run(root: "/repo", query: "x", cancellation: flag, access: AtlasSearchAccessLease(nil)) { report in
                    reports.offer(report)
                    if report.truncated { flag.cancel() }
                }
                preconditionFailure("Count continuation ignored cancellation")
            } catch AtlasSearchError.canceled { checks += 1 }
            check(f.count("query-step:") == 1 && reports.values.allSatisfy { !$0.matchCountComplete },
                "Canceling after useful retained rows suppresses any exhaustive-count claim or further work")
            let next = try run(w)
            check(next.matchCountComplete && next.indexStatus?.reused == true && f.count("create:") == 1
                && f.trace.contains { $0.hasPrefix("query-begin:") && $0.hasSuffix(":3") },
                "A canceled count consumes its generation while preserving the completed source index")
        }
        for defect in ["missing-policy", "missing-completion", "null-policy", "non-bool-policy", "wrong-policy",
                       "early-complete", "too-many-matches", "wrong-truncation", "wrong-stop", "match-limit",
                       "stale-generation", "page-count-drift", "page-missing-receipt", "decreasing-count", "false-total"] {
            let f = IndexedFixture()
            f.configure { $0.hitCount = 1000; $0.countedMatches = 3000 }
            f.patch { phase, original in
                var value = original
                if phase == "query-begin" {
                    switch defect {
                    case "missing-policy": value.removeValue(forKey: "count_all_matches")
                    case "missing-completion": value.removeValue(forKey: "match_count_complete")
                    case "null-policy": value["count_all_matches"] = NSNull()
                    case "non-bool-policy": value["count_all_matches"] = "true"
                    case "wrong-policy": value["count_all_matches"] = false
                    default: break
                    }
                }
                if phase == "query-step" {
                    switch defect {
                    case "early-complete": value["search_complete"] = true; value["match_count_complete"] = true
                    case "too-many-matches": value["matches_seen"] = "4197"
                    case "wrong-truncation": value["truncated"] = false
                    case "stale-generation": value["query_generation"] = "1"
                    default: break
                    }
                    if value["step_count"] as? String == "2" {
                        switch defect {
                        case "wrong-stop": value["stop_reason"] = "verification-byte-limit"
                        case "match-limit": value["stop_reason"] = "match-limit"
                        case "decreasing-count": value["matches_seen"] = "2999"
                        case "false-total": value["match_count_complete"] = false
                        default: break
                        }
                    }
                }
                if phase == "page" {
                    if defect == "page-count-drift" { value["matches_seen"] = "3001" }
                    if defect == "page-missing-receipt" {
                        value.removeValue(forKey: "count_all_matches"); value.removeValue(forKey: "match_count_complete")
                    }
                }
                return value
            }
            do { _ = try run(AtlasIndexedSearch(transport: f.countedTransport)); preconditionFailure("Accepted counted defect: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture()
            f.patch { phase, original in
                var value = original
                if phase == "query-begin" { value["count_all_matches"] = true; value["match_count_complete"] = false }
                return value
            }
            do { _ = try run(AtlasIndexedSearch(transport: f.transport)); preconditionFailure("Bounded request accepted counted receipt") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        #if canImport(CryptoKit)
        for falselyComplete in [false, true] {
            let f = IndexedFixture()
            f.configure { c in
                c.scopedEligible = 1; c.scopedCaptured = 1; c.captureVisibleCatalogued = 1
                c.captureVisibleMissing = 1; c.hitCount = 1000; c.countedMatches = 3000
            }
            if falselyComplete {
                f.patch { phase, original in
                    var value = original
                    if phase == "query-step" { value["search_complete"] = true; value["match_count_complete"] = true }
                    return value
                }
            }
            let region = try AtlasSearchPathScope(visiblePaths: [Array("a.rs".utf8), Array("missing.rs".utf8)])
            do {
                let partial = try scoped(AtlasIndexedSearch(transport: f.countedTransport), scope: .all, pathScope: region)
                check(!falselyComplete && !partial.matchCountComplete && partial.visibleMissingFiles == 1
                    && partial.countAllMatches && partial.matchesSeen == 3000,
                    "Missing visible membership prevents an exhaustive count even after all available captures were searched")
            } catch AtlasSearchError.invalidResponse {
                check(falselyComplete, "Only a false visible completeness receipt is rejected")
            }
        }
        #endif
    }
    @MainActor private static func discoveryPolicyOwnership() throws {
        do {
            let fixture = IndexedFixture(), reports = IndexReports()
            fixture.configure { $0.ruleFingerprint = String(repeating: "a", count: 64) }
            let worker = AtlasIndexedSearch(transport: fixture.policyAwareTransport)
            let rules = try run(worker, reports: reports)
            let selected = rules.capture!.target(rules.hits[0])!
            check(rules.discoveryPolicy == .repositoryRules && fixture.count("discovery-policy:0") == 1,
                "Default index pins the requested rule-aware universe and fingerprint")
            let expanded = try run(worker, reports: reports, discoveryPolicy: .includeExcluded)
            check(expanded.discoveryPolicy == .includeExcluded && expanded.indexStatus?.reused == false
                && fixture.count("create:") == 2 && fixture.count("discovery-policy:1") == 1,
                "Discovery policy replacement creates a new index despite identical root and grant")
            let again = try run(worker, query: "new query", discoveryPolicy: .includeExcluded)
            check(again.indexStatus?.reused == true && fixture.count("create:") == 2,
                "Repeated queries reuse the accepted expanded universe")
            _ = try selected.openReader(100)
            check(fixture.count("source:") == 1, "A policy switch preserves an independently retained old capture")
            let prepared = try worker.prepare(root: "/repo", discoveryPolicy: .repositoryRules,
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(prepared.basis.discoveryPolicyReceipt == "repository-rules-v1:" + String(repeating: "a", count: 64)
                && fixture.count("create:") == 3, "Explicit preparation cannot reuse an index from another policy")
            check(reports.values.contains { $0.indexStatus?.building == true && $0.discoveryPolicy == .includeExcluded },
                "Provisional build reports retain the selected discovery scope")
        }
        do {
            let fixture = IndexedFixture(), worker = AtlasIndexedSearch(transport: fixture.transport)
            do { _ = try run(worker, discoveryPolicy: .includeExcluded); preconditionFailure("Legacy discovery silently narrowed") }
            catch AtlasSearchError.unsupportedDiscoveryPolicy { checks += 1 }
            do {
                _ = try worker.prepare(root: "/repo", discoveryPolicy: .includeExcluded,
                    cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
                preconditionFailure("Legacy preparation silently narrowed")
            } catch AtlasSearchError.unsupportedDiscoveryPolicy { checks += 1 }
            check(fixture.count("create:") == 0, "Unsupported expanded discovery is refused before owner allocation or I/O")
            _ = try run(worker)
            check(fixture.count("create:") == 1, "Legacy default callers keep working")
        }
        for phase in ["build-begin", "build-step", "query-begin", "query-step", "page", "source"] {
            for receipt in ["all-regular-files/no-rule-files-v1", "repository-rules-v1"] {
                let fixture = IndexedFixture(), worker = AtlasIndexedSearch(transport: fixture.transport)
                fixture.configure { $0.hitCount = 200 }
                fixture.patch { actual, original in
                    var value = original
                    if phase == actual { value["discovery_policy"] = receipt }
                    return value
                }
                do {
                    let report = try run(worker)
                    if phase == "source" { _ = try report.capture!.target(report.hits[0])!.openReader(100) }
                    preconditionFailure("Legacy owner introduced an unpinned policy at \(phase)")
                } catch AtlasSearchError.invalidResponse { checks += 1 }
            }
        }
        for phase in ["open", "build-begin", "build-step", "query-begin", "query-step", "page"] {
            let fixture = IndexedFixture(), worker = AtlasIndexedSearch(transport: fixture.policyAwareTransport)
            fixture.configure { $0.hitCount = 200 }
            fixture.patch { actual, original in
                var value = original
                if phase == actual { value["discovery_policy"] = "all-regular-files/no-rule-files-v1" }
                return value
            }
            do { _ = try run(worker); preconditionFailure("Accepted changed index discovery policy at \(phase)") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
            if phase == "open" {
                check(fixture.count("build-begin:") == 0, "Wrong-policy metadata cannot start source capture")
            }
        }
        for phase in ["open", "build-begin", "query-step"] {
            let fixture = IndexedFixture(), worker = AtlasIndexedSearch(transport: fixture.policyAwareTransport)
            fixture.patch { actual, original in
                var value = original
                if phase == actual { value.removeValue(forKey: "discovery_policy") }
                return value
            }
            do { _ = try run(worker); preconditionFailure("Accepted missing policy at \(phase)") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let fixture = IndexedFixture(), worker = AtlasIndexedSearch(transport: fixture.policyAwareTransport)
            fixture.configure { $0.ruleFingerprint = String(repeating: "a", count: 64) }
            fixture.patch { phase, original in
                var value = original
                if phase == "build-step" { value["discovery_policy"] = "repository-rules-v1:" + String(repeating: "b", count: 64) }
                return value
            }
            do { _ = try run(worker); preconditionFailure("Frozen rules changed beneath index preparation") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
    }

    @MainActor private static func directoryCatalogs() throws {
        let directory = try AtlasSearchCatalogScope(directory: Array("zz-late".utf8))
        let folder = try AtlasSearchPathScope(kind: .directory, path: "zz-late")
        func selected(_ worker: AtlasIndexedSearch, catalog: AtlasSearchCatalogScope? = nil,
                      path: AtlasSearchPathScope? = nil, policy: AtlasDiscoveryPolicy = .repositoryRules,
                      reports: IndexReports = IndexReports()) throws -> AtlasSearchReport {
            try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x", pathScope: path ?? folder,
                discoveryPolicy: policy, catalogScope: catalog ?? directory),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: reports.offer)
        }
        func fixture() -> IndexedFixture {
            let value = IndexedFixture()
            value.configure { $0.pathHex = "7a7a2d6c6174652f612e7273" }
            return value
        }
        do {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport), reports = IndexReports()
            let first = try selected(worker, reports: reports)
            let retained = first.capture!.target(first.hits[0])!
            check(first.complete && first.catalogScope == directory
                && first.hits[0].sourcePath == "zz-late/a.rs" && retained.root == "/repo",
                "A late-folder catalog preserves complete local coverage and original project-relative source identity")
            check(f.count("discovery-directory:" + directory.directoryHex) == 1
                && reports.values.allSatisfy { $0.catalogScope == directory },
                "Directory discovery is explicit before capture and remains frozen in progressive reports")
            let repeated = try selected(worker)
            check(repeated.indexStatus?.reused == true && f.count("create:") == 1,
                "Typing within one catalog reuses the retained source index")
            let broad = try run(worker)
            check(broad.catalogScope.isWorkspace && broad.indexStatus?.reused == false
                && f.count("create:") == 2 && f.count("build-begin:") == 2
                && f.count("discovery-directory:workspace") == 1,
                "Workspace search cannot reuse an independently discovered folder as its source universe")
            _ = try retained.openReader(100)
            check(f.count("source:") == 1, "The old folder result remains readable after a wider index replaces it")
            let prepared = try worker.prepare(root: "/repo", pathScope: folder, catalogScope: directory,
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(prepared.basis.catalogReceipt.scope == directory && f.count("create:") == 3,
                "Explicit preparation also keys reuse by the actual catalog directory")
        }
        do {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.transport)
            do { _ = try selected(worker); preconditionFailure("Legacy opener silently substituted the whole project") }
            catch AtlasSearchError.unsupportedCatalogScope { checks += 1 }
            check(f.count("create:") == 0 && f.count("build-begin:") == 0,
                "Missing directory capability refuses before allocating a retained owner or reading sources")
        }
        do {
            let f = fixture()
            f.configure { $0.files = 1; $0.countedMatches = 1201 }
            var transport = f.windowTransport
            let scopedTransport = f.catalogAwareTransport
            transport.openWithPolicy = scopedTransport.openWithPolicy
            transport.openDirectoryWithPolicy = scopedTransport.openDirectoryWithPolicy
            let worker = AtlasIndexedSearch(transport: transport)
            let first = try selected(worker)
            let request = first.resultWindow!.next!
            let retained = first.capture!.target(first.hits[0])!
            let next = try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x",
                pathScope: folder, catalogScope: directory, resultWindow: request),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(first.hits.count == 1000 && next.hits.count == 201 && next.indexStatus?.reused == true
                && next.resultWindow?.source.index == first.resultWindow?.source.index
                && next.resultWindow?.source.catalogScope == directory,
                "Folder result windows reuse the same capture and retain exact discovery identity")
            check(f.count("create:") == 1 && f.count("build-begin:") == 1
                && f.count("query-window:1000") == 1, "Moving between result windows never recaptures a live folder")
            _ = try retained.openReader(100)
            let before = f.count("query-begin:")
            do {
                let invalid = try AtlasSearchInput(root: "/repo", query: "x", pathScope: folder, resultWindow: request)
                _ = try worker.runScoped(input: invalid, cancellation: AtlasSearchCancellation(),
                    access: AtlasSearchAccessLease(nil), progress: { _ in })
                preconditionFailure("A folder window lease borrowed the whole-project catalog")
            } catch AtlasSearchError.invalidRequest { checks += 1 }
            check(f.count("create:") == 1 && f.count("query-begin:") == before,
                "A catalog mismatch refuses the window before discovery or verification")
        }
        for phase in ["open", "build-begin", "build-step", "query-begin", "query-step", "page", "source"] {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            if phase == "page" { f.configure { $0.hitCount = 70 } }
            f.patch { current, original in
                var value = original
                if current == phase {
                    value["discovery_directory"] = ["encoding": "unix-bytes", "hex": "6f74686572", "display": "zz-late"]
                }
                return value
            }
            do {
                let report = try selected(worker)
                if phase == "source" { _ = try report.capture!.target(report.hits[0])!.openReader(100) }
                preconditionFailure("Changed catalog directory accepted at " + phase)
            } catch AtlasSearchError.invalidResponse { checks += 1 }
            if phase == "open" { check(f.count("build-begin:") == 0, "A mismatched catalog cannot begin source capture") }
        }
        for missing in ["discovery_scope", "discovery_directory", "path_basis"] {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.patch { phase, original in
                var value = original
                if phase == "open" { value.removeValue(forKey: missing) }
                return value
            }
            do { _ = try selected(worker); preconditionFailure("Partial directory receipt accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
            check(f.count("build-begin:") == 0, "A partial discovery receipt cannot spend the capture allowance")
        }
        for phase in ["build-begin", "build-step", "query-begin", "query-step", "page", "source"] {
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.transport)
            if phase == "page" { f.configure { $0.hitCount = 70 } }
            f.patch { current, original in
                var value = original
                if current == phase {
                    value["discovery_scope"] = "workspace"; value["discovery_directory"] = NSNull()
                    value["path_basis"] = "project-root"
                }
                return value
            }
            do {
                let report = try run(worker)
                if phase == "source" { _ = try report.capture!.target(report.hits[0])!.openReader(100) }
                preconditionFailure("A legacy catalog introduced a later unpinned receipt")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        for phase in ["open", "build-begin", "build-step", "query-begin", "query-step", "page", "source"] {
            for defect in ["partial", "all-null"] {
                let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.transport)
                if phase == "page" { f.configure { $0.hitCount = 70 } }
                f.patch { current, original in
                    var value = original
                    if current == phase {
                        value["discovery_directory"] = NSNull()
                        if defect == "all-null" {
                            value["discovery_scope"] = NSNull(); value["path_basis"] = NSNull()
                        }
                    }
                    return value
                }
                do {
                    let report = try run(worker)
                    if phase == "source" { _ = try report.capture!.target(report.hits[0])!.openReader(100) }
                    preconditionFailure("Legacy index accepted partial or null-only discovery metadata")
                } catch AtlasSearchError.invalidResponse { checks += 1 }
                if phase == "open" { check(f.count("build-begin:") == 0, "Malformed workspace metadata cannot start source capture") }
            }
        }
        #if canImport(CryptoKit)
        do {
            let opaque = try AtlasSearchCatalogScope(directory: [122, 255, 92, 45])
            let member = opaque.directory + Array("/a.rs".utf8)
            let visible = try AtlasSearchPathScope(visiblePaths: [member])
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.configure { $0.files = 1; $0.hitCount = 1; $0.pathHex = "7aff5c2d2f612e7273" }
            let report = try selected(worker, catalog: opaque, path: visible, policy: .includeExcluded)
            check(report.complete && report.catalogScope == opaque && report.pathScope == visible
                && report.hits[0].sourcePath == nil && report.discoveryPolicy == .includeExcluded,
                "Frozen visible raw filenames use their accepted folder and selected rule policy")
            check(f.count("discovery-directory:" + opaque.directoryHex) == 1
                && f.count("discovery-policy:1") == 1, "Visible discovery never substitutes the root's alphabetic prefix")
        }
        #endif
    }

    @MainActor private static func exactFileCatalogs() throws {
        let catalog = try AtlasSearchCatalogScope(file: Array("zz-late/chosen.rs".utf8))
        let path = try AtlasSearchPathScope(kind: .file, path: "zz-late/chosen.rs")
        func fixture() -> IndexedFixture {
            let f = IndexedFixture()
            f.configure { $0.files = 1; $0.pathHex = catalog.pathHex }
            return f
        }
        func selected(_ worker: AtlasIndexedSearch, reports: IndexReports = IndexReports()) throws -> AtlasSearchReport {
            try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x", pathScope: path, catalogScope: catalog),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: reports.offer)
        }
        do {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport), reports = IndexReports()
            let first = try selected(worker, reports: reports)
            let retained = first.capture!.target(first.hits[0])!
            check(first.complete && first.catalogScope == catalog
                && first.hits[0].sourcePath == "zz-late/chosen.rs" && retained.root == "/repo",
                "Exact-file discovery preserves the project grant and original relative source path")
            check(f.count("discovery-file:" + catalog.pathHex) == 1 && f.count("discovery-directory:") == 0
                && reports.values.allSatisfy { $0.catalogScope == catalog && $0.discoveryCoverage?.excludedEntries == 0 },
                "File discovery is explicit before capture and remains frozen in progressive coverage")
            let repeated = try selected(worker)
            check(repeated.indexStatus?.reused == true && f.count("create:") == 1,
                "Repeated exact-file queries reuse their immutable capture")
            let parent = try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x",
                pathScope: AtlasSearchPathScope(kind: .directory, path: "zz-late"),
                catalogScope: AtlasSearchCatalogScope(directory: Array("zz-late".utf8))),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(parent.catalogScope.kind == .directory && parent.indexStatus?.reused == false
                && f.count("create:") == 2 && f.count("build-begin:") == 2,
                "A parent directory never borrows a one-file catalog as complete membership")
            _ = try retained.openReader(100)
            check(f.count("source:") == 1, "The old file capture stays readable after parent discovery replaces the cache")
            let prepared = try worker.prepare(root: "/repo", pathScope: path, catalogScope: catalog,
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(prepared.basis.catalogReceipt.scope == catalog && f.count("create:") == 3,
                "Explicit source preparation keys reuse by typed exact-file scope")
        }
        do {
            let f = fixture()
            var transport = f.catalogAwareTransport; transport.openFileWithPolicy = nil
            let worker = AtlasIndexedSearch(transport: transport)
            do { _ = try selected(worker); preconditionFailure("Missing file opener used a parent or root catalog") }
            catch AtlasSearchError.unsupportedCatalogScope { checks += 1 }
            check(f.count("create:") == 0 && f.count("open:") == 0,
                "Missing exact-file capability refuses before creating an owner or reading metadata")
        }
        do {
            let f = fixture(); f.configure { $0.countedMatches = 1201 }
            var transport = f.windowTransport
            let catalogTransport = f.catalogAwareTransport
            transport.openWithPolicy = catalogTransport.openWithPolicy
            transport.openDirectoryWithPolicy = catalogTransport.openDirectoryWithPolicy
            transport.openFileWithPolicy = catalogTransport.openFileWithPolicy
            let worker = AtlasIndexedSearch(transport: transport), first = try selected(worker)
            let next = try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x",
                pathScope: path, catalogScope: catalog, resultWindow: first.resultWindow!.next!),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(first.hits.count == 1000 && next.hits.count == 201 && next.indexStatus?.reused == true
                && next.resultWindow?.source.catalogScope == catalog && next.resultWindow?.source.index == first.resultWindow?.source.index,
                "Later matches retain the same independently selected file and captured bytes")
            check(f.count("create:") == 1 && f.count("build-begin:") == 1 && f.count("query-window:1000") == 1,
                "Result-window navigation cannot reopen a live file")
        }
        for phase in ["open", "build-begin", "build-step", "query-begin", "query-step", "page", "source"] {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            if phase == "page" { f.configure { $0.hitCount = 70 } }
            f.patch { current, original in
                var value = original
                if current == phase {
                    value["discovery_file"] = ["encoding": "unix-bytes", "hex": "6f746865722e7273", "display": "chosen.rs"]
                }
                return value
            }
            do {
                let result = try selected(worker)
                if phase == "source" { _ = try result.capture!.target(result.hits[0])!.openReader(100) }
                preconditionFailure("Changed exact-file receipt accepted at " + phase)
            } catch AtlasSearchError.invalidResponse { checks += 1 }
            if phase == "open" { check(f.count("build-begin:") == 0, "Wrong file scope cannot begin source capture") }
        }
        for key in ["discovery_file", "discovery_directory", "discovery_excluded_entries",
                    "discovery_unavailable_entries", "discovery_symlinks_not_followed", "discovery_special_objects"] {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.patch { phase, original in
                var value = original; if phase == "open" { value.removeValue(forKey: key) }; return value
            }
            do { _ = try selected(worker); preconditionFailure("File discovery accepted an incomplete receipt") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
            check(f.count("build-begin:") == 0, "Exact-file discovery requires bounded exclusion/unavailability accounting")
        }
        for phase in ["build-step", "query-step", "source"] {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.patch { current, original in
                var value = original; if current == phase { value["discovery_excluded_entries"] = "1" }; return value
            }
            do {
                let result = try selected(worker)
                if phase == "source" { _ = try result.capture!.target(result.hits[0])!.openReader(100) }
                preconditionFailure("Frozen discovery accounting changed under a retained catalog")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.configure { $0.files = 2 }
            do { _ = try selected(worker); preconditionFailure("A file catalog claimed multiple members") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
            check(f.count("build-begin:") == 0, "An exact-file catalog cannot spend a sibling's capture allowance")
        }
        do {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.configure { $0.files = 0; $0.hitCount = 0; $0.discovery = false }
            f.patch { _, original in
                var value = original; value["discovery_excluded_entries"] = "1"; return value
            }
            let report = try selected(worker)
            check(!report.complete && report.hits.isEmpty && report.discoveryCoverage?.excludedEntries == 1
                && report.excludedFiles == 0 && report.summary.contains("excluded from discovery"),
                "An excluded selected file remains distinct from query/type exclusions and a no-match proof")
        }
        // Older non-file owners may consistently omit only the additive file
        // field and coverage group; accepting them must not weaken file admission.
        do {
            let f = fixture(), worker = AtlasIndexedSearch(transport: f.catalogAwareTransport)
            f.patch { _, original in
                var value = original
                for key in ["discovery_file", "discovery_excluded_entries", "discovery_unavailable_entries",
                            "discovery_symlinks_not_followed", "discovery_special_objects"] { value.removeValue(forKey: key) }
                return value
            }
            let report = try worker.runScoped(input: AtlasSearchInput(root: "/repo", query: "x",
                pathScope: AtlasSearchPathScope(kind: .directory, path: "zz-late"),
                catalogScope: AtlasSearchCatalogScope(directory: Array("zz-late".utf8))),
                cancellation: AtlasSearchCancellation(), access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(report.complete && report.discoveryCoverage == nil && report.catalogScope.kind == .directory,
                "Consistent three-field legacy directory receipts remain supported")
        }
    }


    /// Exercise the production wire decoder and monotonic accumulator with
    /// several worker replies for one retained capture. Scripted receipts do
    /// not qualify Rust verification or native presentation.
    @MainActor private static func slicedVerificationReceipts() throws {
        let fixture = IndexedFixture()
        fixture.configure { $0.files = 1; $0.captureBytes = 3 * 65536; $0.hitCount = 0; $0.fallback = true }
        let transport = fixture.transport
        let worker = AtlasIndexedSearch(transport: transport)
        let prepared = try worker.prepare(root: "/repo", cancellation: AtlasSearchCancellation(),
            access: AtlasSearchAccessLease(nil), progress: { _ in })
        let began = try prepared.owner.call { try transport.queryBegin($0, 2, prepared.basis.index, "x") }
        let completed = try prepared.owner.call { try transport.queryStep($0, 2, AtlasSearchCancellation()) }
        guard let completed, let data = completed.data(using: .utf8),
              let terminal = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            preconditionFailure("Invalid scripted terminal receipt")
        }
        func decode(_ fields: [String: Any]) throws -> AtlasIndexedQueryPage {
            let data = try JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys])
            return try AtlasIndexedQueryPage(String(decoding: data, as: UTF8.self),
                basis: prepared.basis, generation: 2, needle: "x", command: "step")
        }
        func slice(_ step: Int, finished: Bool, bytes: Int) -> [String: Any] {
            var fields = terminal
            fields["step_count"] = String(step)
            fields["examined_files"] = finished ? "1" : "0"
            fields["scanned_files"] = finished ? "1" : "0"
            fields["verified_files"] = finished ? "1" : "0"
            fields["fallback_files"] = finished ? "1" : "0"
            fields["pending_files"] = finished ? "0" : "1"
            fields["verification_source_bytes"] = String(bytes)
            fields["search_in_progress"] = !finished
            fields["search_complete"] = finished
            if fields["match_count_complete"] != nil { fields["match_count_complete"] = finished }
            fields["stop_reason"] = finished ? "all-files-examined" : NSNull()
            return fields
        }
        let first = try AtlasIndexedQueryPage(began, basis: prepared.basis,
            generation: 2, needle: "x", command: "begin-indexed")
        var accumulator = AtlasIndexedAccumulator()
        try accumulator.head(first, basis: prepared.basis)
        for step in 1...3 {
            let page = try decode(slice(step, finished: step == 3, bytes: step * 65536))
            try accumulator.head(page, basis: prepared.basis)
            check(accumulator.hits.isEmpty, "Sliced verification does not invent retained hits")
            check(page.state.examined == (step == 3 ? 1 : 0)
                && page.state.scanned == (step == 3 ? 1 : 0)
                && page.state.verificationBytes == UInt64(step * 65536),
                "Source work advances while finalized-member counts stay private")
        }
        let late = try decode(slice(4098, finished: true, bytes: 3 * 65536))
        check(late.state.step == 4098, "Multi-slice campaigns may exceed the old one-step-per-file bound")
        for defect in ["excessive-steps", "byte-overflow", "premature-scan"] {
            var fields = slice(1, finished: false, bytes: 65536)
            if defect == "excessive-steps" { fields["step_count"] = "8706" }
            if defect == "byte-overflow" { fields["verification_source_bytes"] = String(3 * 65536 + 1) }
            if defect == "premature-scan" {
                fields["scanned_files"] = "1"; fields["verified_files"] = "1"; fields["fallback_files"] = "1"
            }
            do { _ = try decode(fields); preconditionFailure("Invalid slice receipt accepted: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        var ordered = AtlasIndexedAccumulator()
        try ordered.head(first, basis: prepared.basis)
        try ordered.head(decode(slice(1, finished: false, bytes: 65536)), basis: prepared.basis)
        do {
            try ordered.head(decode(slice(3, finished: false, bytes: 2 * 65536)), basis: prepared.basis)
            preconditionFailure("A missing verification receipt was accepted")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        var monotonic = AtlasIndexedAccumulator()
        try monotonic.head(first, basis: prepared.basis)
        try monotonic.head(decode(slice(1, finished: false, bytes: 65536)), basis: prepared.basis)
        do {
            try monotonic.head(decode(slice(2, finished: false, bytes: 65535)), basis: prepared.basis)
            preconditionFailure("Verification bytes moved backwards")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
    }

    /// A relationship browser explicitly prepares source membership. Query
    /// filters remain independent and may reuse that frozen membership later.
    @MainActor private static func exactPreparationScopes() throws {
        let file = try AtlasSearchPathScope(kind: .file, path: "a.rs")
        let rust = try AtlasFileScope.rust.searchScope()
        func prepare(_ worker: AtlasIndexedSearch, scope: AtlasSearchFileScope = .all,
            path: AtlasSearchPathScope = .workspace, flag: AtlasSearchCancellation = AtlasSearchCancellation()) throws -> AtlasPreparedIndex {
            try worker.prepare(root: "/repo", scope: scope, pathScope: path,
                cancellation: flag, access: AtlasSearchAccessLease(nil), progress: { _ in })
        }
        let replacementFixture = IndexedFixture()
        do {
            let f = replacementFixture, worker = AtlasIndexedSearch(transport: replacementFixture.transport)
            f.configure { $0.files = 3; $0.scopedEligible = 1; $0.scopedCaptured = 1; $0.scopedUnavailable = 0 }
            let initial = try run(worker), retained = initial.capture!.target(initial.hits[0])!
            let narrowed = try prepare(worker, path: file)
            check(narrowed.basis.captureScope.pathScope == file && narrowed.basis.capturedFiles == 1
                && f.count("create:") == 2,
                "Explicit local preparation cannot borrow a completed global capture")
            let repeated = try prepare(worker, path: file)
            check(repeated.basis == narrowed.basis && f.count("create:") == 2,
                "An unchanged explicit preparation reuses its exact admitted capture")
            let typed = try prepare(worker, scope: rust, path: file)
            check(typed.basis.owner != narrowed.basis.owner && typed.basis.captureScope.fileScope == rust
                && typed.basis.captureScope.pathScope == file && f.count("create:") == 3,
                "File-type capture policy participates in explicit preparation identity")
            let broaderQuery = try run(worker, query: "next query")
            check(broaderQuery.indexStatus?.reused == true && !broaderQuery.complete
                && broaderQuery.indexStatus?.captureFileScope == rust
                && broaderQuery.indexStatus?.capturePathScope == file && f.count("create:") == 3,
                "Query edits retain the accepted capture and report uncovered members without recapture")
            let expanded = try prepare(worker)
            check(expanded.basis.captureScope.fileScope.isAll && expanded.basis.captureScope.pathScope.isWorkspace
                && expanded.basis.capturedFiles == 3 && f.count("create:") == 4,
                "An explicit wider preparation captures the newly requested population")
            _ = try retained.openReader(100)
            check(f.count("source:") == 1, "Earlier accepted source remains readable after capture-scope replacements")
        }
        // That scenario pinned all four native owners. Last-owner destruction
        // schedules real retirement off-thread; the next independent scenario
        // must start after the fixture has observed those handles closing.
        wait { replacementFixture.count("close:") == 4 }
        do {
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.transport), flag = AtlasSearchCancellation()
            f.configure { $0.files = 3; $0.scopedEligible = 1; $0.scopedCaptured = 1; $0.scopedUnavailable = 0 }
            f.patch { phase, value in
                if phase == "build-step", value["build_steps"] as? String == "1" { flag.cancel() }
                return value
            }
            do { _ = try prepare(worker, flag: flag); preconditionFailure("Paused preparation ignored cancellation") }
            catch AtlasSearchError.canceled { checks += 1 }
            f.patch { _, value in value }
            let selected = try prepare(worker, path: file)
            check(selected.basis.captureScope.pathScope == file && selected.basis.capturedFiles == 1
                && f.count("create:") == 2 && f.count("build-begin:") == 2 && f.count("build-step:") == 2,
                "Explicit local preparation cannot resume a paused global capture under a new label")
        }
        do {
            let f = IndexedFixture(), worker = AtlasIndexedSearch(transport: f.transport), flag = AtlasSearchCancellation()
            let folder = try AtlasSearchPathScope(kind: .directory, path: "src")
            f.configure { $0.files = 3; $0.scopedEligible = 2; $0.scopedCaptured = 2; $0.scopedUnavailable = 0 }
            f.patch { phase, value in
                if phase == "build-step", value["build_steps"] as? String == "1" { flag.cancel() }
                return value
            }
            do { _ = try prepare(worker, path: folder, flag: flag); preconditionFailure("Paused scoped preparation ignored cancellation") }
            catch AtlasSearchError.canceled { checks += 1 }
            f.patch { _, value in value }
            let resumed = try prepare(worker, path: folder)
            check(resumed.basis.captureScope.pathScope == folder && resumed.basis.capturedFiles == 2
                && f.count("create:") == 1 && f.count("build-begin:") == 1 && f.count("build-step:") == 2,
                "An unchanged explicit scope resumes its last validated preparation step")
        }
        do {
            let f = IndexedFixture(); var transport = f.transport; transport.scopedIndexBegin = nil
            let worker = AtlasIndexedSearch(transport: transport), broad = try prepare(worker)
            do { _ = try prepare(worker, path: file); preconditionFailure("Legacy cached capture widened an explicit file request") }
            catch AtlasSearchError.invalidPathScope { checks += 1 }
            do { _ = try prepare(worker, scope: rust); preconditionFailure("Legacy cached capture ignored explicit file types") }
            catch AtlasSearchError.invalidScope { checks += 1 }
            let retained = try prepare(worker)
            check(retained.basis == broad.basis && f.count("create:") == 1 && f.count("build-begin:") == 1,
                "Unsupported capture requests refuse before source work and preserve the usable cache")
        }
    }

    @MainActor private static func symbolCountsUseVerifiedOriginalBytes() throws {
        for laterWindow in [false, true] {
            var object: [String: Any] = [
                "requested_mode": "symbols", "realized_mode": AtlasSearchMode.symbols.evidence,
                "name_mode": "contains", "name_case": "sensitive", "evidence_level": AtlasSearchMode.symbols.evidence,
                "semantic_complete": false, "completeness_basis": "admitted-extraction-processing",
                "structure_file_byte_limit": "1048576", "unsupported_structure_files": "0",
                "extraction_limited_files": "0", "structure_metadata_bytes": "64",
                "structure_metadata_omitted": laterWindow ? "903" : "4999"
            ]
            if laterWindow {
                object.merge(["result_offset": "4096", "skipped_matches": "4096", "window_matches": "904",
                    "has_more_matches": false, "next_match_offset": NSNull()] as [String: Any],
                    uniquingKeysWith: { _, next in next })
            }
            let data = try JSONSerialization.data(withJSONObject: object)
            let wire = try AtlasIndexWire.decode(String(decoding: data, as: UTF8.self))
            let window: AtlasIndexedResultWindow?
            if laterWindow {
                window = try AtlasIndexedResultWindow(wire, expected: 4096, matches: 5000, retained: 1, structural: true)
            } else { window = nil }
            let coverage = try AtlasIndexedStructure.coverage(wire, mode: .symbols, nameMode: .contains,
                scanned: 1, examined: 1, unavailable: 1, retained: 1, matches: 5000,
                sourceBytes: 65_536, window: window)
            check(coverage?.metadataOmitted == (laterWindow ? 903 : 4999),
                "Symbol counts above the retained-row limit lost their bounded source coverage")
            do {
                _ = try AtlasIndexedStructure.coverage(wire, mode: .symbols, nameMode: .contains,
                    scanned: 1, examined: 1, unavailable: 1, retained: 1, matches: 5000,
                    sourceBytes: 4999, window: window)
                preconditionFailure("A symbol count exceeded the verified original capture bytes")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
    }

    @MainActor static func main() throws {
        try symbolCountsUseVerifiedOriginalBytes()
        try exactPreparationScopes()
        try slicedVerificationReceipts()
        try directoryCatalogs()
        try exactFileCatalogs()
        try discoveryPolicyOwnership()
        try lowercaseOccurrencesKeepOriginalSpelling()
        try structuralSearch()
        try qualifiedCapturedNamesAndLowercaseModes()
        try countedSearch()
        for caseSensitive in [true, false] {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.countedTransport)
            f.configure { $0.hitCount = 1000; $0.countedMatches = 2500 }
            let reports = IndexReports()
            let counted = try run(w, reports: reports, caseSensitive: caseSensitive, countAllMatches: true)
            check(counted.complete && counted.matchCountComplete && counted.countAllMatches && counted.truncated,
                "A complete count remains complete when retained navigation rows are capped")
            check(counted.matchesSeen == 2500 && counted.hits.count == 1000 && f.count("page:") > 0,
                "Totals exceed the row cap without retaining or fetching extra rows")
            check(counted.summary.contains("2500") && counted.summary.contains("first 1000 retained")
                && !counted.summary.contains("Partial search"),
                "The summary separates an exact total from the retained page limit")
            check(reports.values.filter { $0.indexStatus?.building == false }.allSatisfy {
                $0.countAllMatches && !$0.matchCountComplete
            }, "Running counts never claim a complete total")
            let target = counted.capture!.target(counted.hits[0])!
            let bounded = try run(w, caseSensitive: caseSensitive, countAllMatches: false)
            check(bounded.indexStatus?.reused == true && !bounded.countAllMatches
                && f.count("build-begin:") == 1 && f.count("query-counted:true") == 1
                && f.count("query-counted:false") == 1,
                "Changing the count policy reuses captures and admits a fresh bounded query")
            _ = try target.openReader(100)
            check(f.count("source:") == 1 && f.count("open:") == 1,
                "Earlier counted results retain capture-bound activation after a policy change")
        }
        for defect in ["missing-policy", "changed-policy", "missing-completeness", "false-completeness",
                       "truncation", "count-overflow", "match-stop"] {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.countedTransport)
            f.configure { $0.hitCount = 1000; $0.countedMatches = 2500 }
            f.patch { phase, original in
                var value = original
                guard phase == "query-step" else { return value }
                switch defect {
                case "missing-policy": value.removeValue(forKey: "count_all_matches")
                case "changed-policy": value["count_all_matches"] = false
                case "missing-completeness": value.removeValue(forKey: "match_count_complete")
                case "false-completeness": value["match_count_complete"] = true
                case "truncation": value["truncated"] = false
                case "count-overflow": value["matches_seen"] = "18446744073709551615"
                default: value["stop_reason"] = "match-limit"; value["search_in_progress"] = false
                }
                return value
            }
            do { _ = try run(w, countAllMatches: true); preconditionFailure("Accepted invalid count proof: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.countedTransport)
            f.configure { $0.unavailable = 1; $0.hitCount = 1000; $0.countedMatches = 2500 }
            let partial = try run(w, countAllMatches: true)
            check(!partial.complete && !partial.matchCountComplete && partial.matchesSeen == 2500
                && partial.summary.contains("Partial search") && partial.summary.contains("2500"),
                "Unavailable captures keep counted totals explicitly partial")
        }
        do {
            let f = IndexedFixture(); var transport = f.countedTransport
            transport.countedQueryBegin = nil
            do { _ = try run(AtlasIndexedSearch(transport: transport), countAllMatches: true)
                preconditionFailure("A counted request silently used a legacy row-limited query")
            } catch AtlasSearchError.unsupportedCounting { checks += 1 }
            check(f.count("create:") == 0, "Unsupported count policy is refused before discovery or capture")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { $0.hitCount = 70 }
            f.patch { _, original in withExcerpts(original) }
            let report = try run(w)
            check(report.hits.count == 70 && report.hits.allSatisfy { $0.excerpt?.matched == "x" },
                "Captured excerpts survive progressive delivery and the extra result page")
            check(report.hits[1].excerpt?.originalStart == 2 && report.hits[1].start == 2,
                "Repeated text in one file retains distinct occurrence coordinates")
            var withoutPreview = report.hits[0]; withoutPreview.excerpt = nil
            check(report.capture?.target(withoutPreview) != nil,
                "Optional presentation context does not grant or revoke exact hit activation")
        }
        for defect in ["changed-context", "wrong-highlight"] {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.patch { phase, original in
                let changed = phase == "query-step" && original["step_count"] as? String == "2"
                return withExcerpts(original, text: changed ? (defect == "changed-context" ? "x altered" : "y context") : "x context")
            }
            do { _ = try run(w); preconditionFailure("Inconsistent indexed excerpt accepted: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.patch { _, original in
                original["step_count"] as? String == "2" ? original : withExcerpts(original)
            }
            let report = try run(w)
            check(report.complete && report.hits.allSatisfy { $0.excerpt != nil },
                "Output-limited repeated pages may omit context without invalidating accepted results")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let spelling = String(repeating: "K", count: 1024)
            f.configure { $0.hitCount = 1000; $0.insensitiveText = spelling
                $0.insensitiveRangeBytes = 2048; $0.encoding = "utf16le" }
            f.patch { _, original in
                var value = original
                if let rows = original["hits"] as? [[String: Any]] {
                    value["hits"] = rows.map { originalRow in
                        var row = originalRow
                        let range = row["original_range"] as! [String: String]
                        let start = UInt64(range["start"]!)!, end = UInt64(range["end"]!)!
                        row["excerpt"] = ["text": spelling + " context",
                            "original_range": ["start": String(start), "end": String(end + 16)],
                            "match_utf8_range": ["start": "0", "end": "3072"],
                            "has_replacements": false, "clipped_start": start != 0,
                            "clipped_end": true] as [String: Any]
                        return row
                    }
                }
                return value
            }
            let report = try run(w, query: String(repeating: "k", count: 1024), caseSensitive: false)
            check(report.complete && report.hits.count == 1000 && report.hits.first?.excerpt != nil
                && report.hits.last?.excerpt == nil,
                "Optional excerpt retention cannot starve a full page set of valid long-spelling witnesses")
            check(report.capture?.target(report.hits.last!)?.needle.utf8.elementsEqual(spelling.utf8) == true,
                "A result without retained preview still activates its exact original spelling")
            check(report.hits.compactMap(\.excerpt).reduce(0) { $0 + $1.retainedByteCount + 256 }
                <= AtlasSearchRetention.excerptBytes, "Indexed previews stay within their separate fixed allowance")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport), reports = IndexReports()
            f.configure { $0.hitCount = 70 }
            let first = try run(w, reports: reports)
            check(first.complete && first.hits.count == 70, "First query returns all paginated hits")
            check(first.hits.map(\.id) == Array(0..<70), "Occurrence identity survives extra pages")
            check(first.indexStatus?.reused == false && first.indexStatus?.capturedFiles == 2, "First query reports a new captured index")
            check(first.indexStatus?.skippedFiles == 1 && first.indexStatus?.verifiedFiles == 1, "Actual verification/skip counters are exposed")
            check(first.summary.contains("Refresh to include file edits"), "Snapshot freshness cannot be mistaken for a live scan")
            check(reports.values.contains { $0.indexStatus?.building == true && $0.hits.isEmpty && !$0.complete }, "Index preparation is not an empty complete query")
            check(reports.values.contains { $0.indexStatus?.building == false && $0.isInProgress && $0.hits.count == 70 }, "Indexed hits publish progressively")
            check(reports.values.filter { $0.indexStatus?.building == false }.allSatisfy { $0.streamID == first.streamID }, "One query keeps one row identity")
            let oldTarget = first.capture!.target(first.hits[0])!
            let second = try run(w, query: "new exact query")
            check(second.indexStatus?.reused == true && second.streamID != first.streamID, "Second query reuses source, not result identities")
            check(f.count("create:") == 1 && f.count("open:") == 1 && f.count("build-begin:") == 1 && f.count("build-step:") == 2,
                  "Repeated queries do not rediscover, recapture or rebuild")
            check(f.count("query-begin:") == 2 && f.count("query-step:") == 4 && f.count("page:") == 2, "Only new query verification and needed pages repeat")
            check(f.trace.contains { $0.hasPrefix("query-begin:") && $0.hasSuffix(":3") }, "Monotone full-width query identities")
            let info = try oldTarget.openReader(100)
            check(info.contains("host-supplied") && f.count("source:") == 1, "An earlier query's source still imports after result replacement")
            check(f.count("open:") == 1 && f.count("build-step:") == 2, "Source activation does not read the live file")
            let forged = SearchHit(id: 0, path: "a.rs", sourcePath: "a.rs", start: 2, end: 3,
                captureSHA256: first.hits[0].captureSHA256, captureByteLength: 4096)
            check(first.capture?.target(forged) == nil, "Reused row numbers do not borrow capture witnesses")
        }
        do {
            let f = IndexedFixture()
            var w: AtlasIndexedSearch? = AtlasIndexedSearch(transport: f.transport)
            var first: AtlasSearchReport? = try run(w!)
            var target = first!.capture!.target(first!.hits[0])
            let firstID = first!.streamID
            first = nil; w = nil
            check(f.count("close:") == 0, "Selected target pins old index through refresh")
            f.configure { $0.digest = String(repeating: "b", count: 64) }
            let newer = AtlasIndexedSearch(transport: f.transport)
            let second = try run(newer)
            check(second.streamID != firstID && second.hits[0].captureSHA256 == String(repeating: "b", count: 64), "Explicit refresh establishes a new source owner")
            _ = try target!.openReader(100)
            check(f.count("create:") == 2 && f.count("source:") == 1, "Old source remains importable from old owner after refresh")
            target = nil; wait { f.count("close:") == 1 }
            check(f.count("retirement-failed") == 0, "Old index retires without affecting replacement")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { $0.fallback = true }
            let r = try run(w)
            check(r.complete && r.hits.count == 2, "Uncovered gram segments retain fallback matches")
            check(r.indexStatus?.verifiedFiles == 1, "Fallback verification is recorded")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport), progress = IndexReports()
            f.configure { $0.insensitiveText = "İ"; $0.insensitiveRangeBytes = 2; $0.encoding = "utf16le" }
            let first = try run(w, query: "i\u{307}", reports: progress, caseSensitive: false)
            check(!first.caseSensitive && first.complete && first.hits[0].actualText == "İ"
                && first.hits[0].end == 2, "Insensitive indexed result retains source spelling and original UTF-16 range")
            check(progress.values.contains { $0.indexStatus?.building == true }
                && progress.values.allSatisfy { !$0.caseSensitive },
                "Index preparation and query progress carry the same frozen case semantics")
            check(first.indexStatus?.skippedFiles == 0 && first.indexStatus?.verifiedFiles == 2,
                "Insensitive fallback verification counters do not imply case-sensitive index exclusions")
            let target = first.capture!.target(first.hits[0])!
            check(target.needle.utf8.elementsEqual("İ".utf8) && !target.caseSensitive,
                "Captured-index reader receives the actual spelling as an exact query")
            _ = try run(w, query: "i\u{307}")
            let again = try run(w, query: "i\u{307}", caseSensitive: false)
            check(again.indexStatus?.reused == true && again.streamID != first.streamID,
                "Toggling Match Case keeps sources and replaces only query identity")
            check(f.count("create:") == 1 && f.count("build-begin:") == 1 && f.count("build-step:") == 2
                && f.count("query-case:false") == 2 && f.count("query-case:true") == 1,
                "Changing case never recaptures or rebuilds the index")
            _ = try target.openReader(100)
            check(f.count("source:") == 1 && f.count("open:") == 1,
                "Original insensitive target remains importable after replacement queries without live I/O")
            var forged = first.hits[0]; forged.actualText = "i\u{307}"
            check(first.capture?.target(forged) == nil, "A substituted matched spelling cannot borrow the indexed range")
        }
        do {
            let f = IndexedFixture(); var transport = f.transport; transport.matchingQueryBegin = nil
            let w = AtlasIndexedSearch(transport: transport)
            do { _ = try run(w, caseSensitive: false); preconditionFailure("Legacy transport ignored Match Case") }
            catch AtlasSearchError.unsupportedMatching { checks += 1 }
            check(f.count("create:") == 0, "Unsupported matching is refused before index allocation or source reads")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let types = try AtlasSearchFileScope(extensions: ["rs"])
            let location = try AtlasSearchPathScope(kind: .directory, path: "src")
            f.configure { $0.pathHex = "7372632f612e7273"; $0.scopedEligible = 1; $0.scopedCaptured = 1 }
            let result = try w.runScoped(input: AtlasSearchInput(root: "/repo", query: "x", fileScope: types,
                pathScope: location, caseSensitive: false), cancellation: AtlasSearchCancellation(),
                access: AtlasSearchAccessLease(nil), progress: { _ in })
            check(!result.caseSensitive && result.fileScope == types && result.pathScope == location
                && result.excludedFiles == 1 && result.hits[0].sourcePath == "src/a.rs",
                "Insensitive indexed queries preserve combined type and path predicates")
        }
        for defect in ["case", "missing-case", "mode", "missing-text", "empty-text", "nul-text", "oversized-text"] {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.patch { phase, original in
                var value = original
                guard phase == "query-step" else { return value }
                if defect == "case" { value["case_sensitive"] = true }
                else if defect == "missing-case" { value.removeValue(forKey: "case_sensitive") }
                else if defect == "mode" { value["mode"] = "exact-decoded-literal" }
                else {
                    var rows = value["hits"] as! [[String: Any]]
                    if defect == "missing-text" { rows[0].removeValue(forKey: "matched_text") }
                    if defect == "empty-text" { rows[0]["matched_text"] = "" }
                    if defect == "nul-text" { rows[0]["matched_text"] = "x\0y" }
                    if defect == "oversized-text" { rows[0]["matched_text"] = String(repeating: "X", count: 4097) }
                    value["hits"] = rows
                }
                return value
            }
            do { _ = try run(w, caseSensitive: false); preconditionFailure("Invalid indexed matching receipt: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { $0.insensitiveText = "é"; $0.insensitiveRangeBytes = 2 }
            f.patch { phase, original in
                var value = original
                if phase == "query-step", value["step_count"] as? String == "2" {
                    var rows = value["hits"] as! [[String: Any]]
                    rows[0]["matched_text"] = "e\u{301}"; value["hits"] = rows
                }
                return value
            }
            do { _ = try run(w, query: "é", caseSensitive: false); preconditionFailure("Repeated indexed witness changed spelling") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        for mode in 0..<3 {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { c in
                if mode == 0 { c.unavailable = 1 }
                if mode == 1 { c.pending = 1 }
                if mode == 2 { c.discovery = false }
            }
            let r = try run(w)
            check(!r.complete && !r.isInProgress && r.hits.count == 2, "Partial catalog/captures remain useful but never exhaustive")
            let rerun = try run(w)
            check(rerun.indexStatus?.reused == true, "Partial index is explicit and reusable without silently excluding coverage")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { $0.files = 0 }
            let r = try run(w)
            check(r.complete && r.hits.isEmpty && r.indexStatus?.capturedFiles == 0, "Empty closed catalog finalizes without a phantom source")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { $0.pathHex = "ff2e7273" }
            let r = try run(w)
            let target = r.capture?.target(r.hits[0])
            check(r.hits[0].sourcePath == nil && r.hits[0].pathBytes == [255, 46, 114, 115]
                && target?.pathBytes == [255, 46, 114, 115] && target?.livePath == nil,
                "Non-UTF-8 index hits retain a capture-only opener and exact native identity")
            let info = try target!.openReader(100)
            let wire = try JSONSerialization.jsonObject(with: Data(info.utf8)) as! [String: Any]
            check((wire["path"] as? [String: Any])?["hex"] as? String == "ff2e7273"
                && f.count("source:") == 1 && f.count("build-begin:") == 1,
                "Raw-name activation imports the existing index source without a new capture")
            var alias = r.hits[0]; alias.rawPath = Array(alias.path.utf8)
            check(r.capture?.target(alias) == nil,
                "An escaped label cannot impersonate the indexed raw filename")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let canceled = AtlasSearchCancellation(); canceled.cancel()
            do { _ = try run(w, flag: canceled); preconditionFailure("Pre-cancel admitted") }
            catch AtlasSearchError.canceled { checks += 1 }
            check(f.count("create:") == 0, "Canceled query does not create an index")
            do { _ = try run(w, query: ""); preconditionFailure("Invalid input admitted") }
            catch AtlasSearchError.invalidRequest { checks += 1 }
            check(f.count("create:") == 0, "Invalid input is inert")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport), flag = AtlasSearchCancellation()
            f.block { p in if p == "build-step" { flag.cancel() } }
            do { _ = try run(w, flag: flag); preconditionFailure("Build cancellation ignored") }
            catch AtlasSearchError.canceled { checks += 1 }
            wait { f.count("close:") == 1 }
            f.block(nil)
            let retry = try run(w)
            check(retry.indexStatus?.reused == false && f.count("create:") == 2, "Canceled candidate is never cached as ready")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            _ = try run(w)
            let flag = AtlasSearchCancellation()
            f.block { p in if p == "query-step" { flag.cancel() } }
            do { _ = try run(w, query: "canceled", flag: flag); preconditionFailure("Query cancellation ignored") }
            catch AtlasSearchError.canceled { checks += 1 }
            f.block(nil)
            let next = try run(w, query: "after canceled")
            check(next.indexStatus?.reused == true && f.count("create:") == 1, "Canceled query preserves accepted index")
            check(f.trace.contains { $0.hasPrefix("query-begin:") && $0.hasSuffix(":4") }, "Canceled attempt cannot reuse generation")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport), flags = IndexReports()
            let flag = AtlasSearchCancellation()
            do {
                _ = try w.run(root: "/repo", query: "x", cancellation: flag, access: AtlasSearchAccessLease(nil)) { r in
                    flags.offer(r)
                    if !r.hits.isEmpty { flag.cancel() }
                }
                preconditionFailure("Progress cancellation ignored")
            } catch AtlasSearchError.canceled { checks += 1 }
            check(f.count("query-step:") == 1, "Cancel after first hits prevents another step")
            let rerun = try run(w)
            check(rerun.indexStatus?.reused == true, "Index survives stopping after useful early matches")
        }
        do {
            final class Grant {}
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport), a = Grant(), b = Grant()
            _ = try run(w, access: a); _ = try run(w, access: a)
            check(f.count("create:") == 1, "Same raw root and grant reuse index")
            _ = try run(w, access: b)
            check(f.count("create:") == 2, "New grant does not borrow old native access")
            _ = try run(w, root: "/re\u{301}po", access: b)
            _ = try run(w, root: "/répo", access: b)
            check(f.count("create:") == 4, "Canonically equivalent root strings remain distinct byte identities")
        }
        for (phase, key, value) in [
            ("open", "owner", "1"), ("open", "layout_revision", "0"), ("open", "catalogued_files", "20001"),
            ("build-begin", "index_generation", "2"), ("build-step", "source_manifest", "2"),
            ("build-step", "captured_files", "03"), ("build-step", "indexed_source_bytes", "33554433"),
            ("query-begin", "query_generation", "1"), ("query-step", "query_generation", "99"),
            ("query-step", "capture_manifest", "3"), ("query-step", "index_generation", "2"),
            ("query-step", "needle", "not the query"), ("query-step", "read_calls", "1"),
            ("query-step", "source_bytes_read", "1"), ("query-step", "search_strategy", "live-capture-scan"),
            ("query-step", "step_count", "99"), ("query-step", "verified_files", "2"),
            ("query-step", "pending_files", "0"), ("query-step", "retained_hits", "1001"),
            ("query-step", "verification_source_bytes", "999999"), ("query-step", "stop_reason", "unrecognized")
        ] { try reject(phase, key, value: value) }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.patch { p, object in var o = object; if p == "query-step" { o["search_complete"] = true }; return o }
            do { _ = try run(w); preconditionFailure("Early exhaustive flag accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { $0.hitCount = 70 }
            f.patch { p, object in var o = object; if p == "page" { o["matches_seen"] = "71" }; return o }
            do { _ = try run(w); preconditionFailure("Page from different coverage accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        for field in ["query_generation", "hit_id", "original_range", "source_reopened", "capture_sha256", "capture_manifest", "reader_owner"] {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let r = try run(w), t = r.capture!.target(r.hits[0])!
            f.patch { p, object in
                var o = object
                if p == "source" {
                    if field == "source_reopened" { o[field] = true }
                    else { o[field] = "wrong" }
                }
                return o
            }
            do { _ = try t.openReader(100); preconditionFailure("Corrupt source handoff accepted: \(field)") }
            catch { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.patch { phase, object in
                var o = object
                if phase == "query-step", o["step_count"] as? String == "2" {
                    var rows = o["hits"] as! [[String: Any]]
                    rows[0]["capture_sha256"] = String(repeating: "b", count: 64); o["hits"] = rows
                }
                return o
            }
            do { _ = try run(w); preconditionFailure("Changed repeated source witness accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        let rustScope = try AtlasFileScope.rust.searchScope()
        do {
            let f = IndexedFixture()
            f.configure { c in c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0 }
            let w = AtlasIndexedSearch(transport: f.transport)
            let first = try scoped(w, scope: rustScope)
            check(first.complete && first.fileScope == rustScope && first.hits.count == 2, "Indexed query admits its frozen file scope")
            check(first.progress?.cataloguedFiles == 1 && first.excludedFiles == 1, "Indexed progress uses eligible membership")
            let onlyRS = try AtlasSearchFileScope(extensions: ["rs"])
            let second = try scoped(w, scope: onlyRS)
            check(second.fileScope == onlyRS && second.streamID != first.streamID && second.indexStatus?.reused == true,
                "Scope change creates a query generation without changing captured bytes")
            check(f.count("create:") == 1 && f.count("build-step:") == 1 && f.count("query-step:") == 2,
                "Scope changes do not rebuild the index or silently fall back to live discovery")
            let all = try run(w)
            check(all.fileScope.isAll && all.progress?.cataloguedFiles == 2 && all.indexStatus?.reused == true,
                "Widening a scope recomputes candidates against the same index")
            let selected = first.capture!.target(first.hits[0])!
            _ = try selected.openReader(100)
            check(f.count("source:") == 1, "Scope replacement leaves selected old capture usable")
        }
        do {
            let f = IndexedFixture()
            f.configure { c in
                c.files = 20_000; c.pending = 19_998
                c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0
            }
            let w = AtlasIndexedSearch(transport: f.transport)
            let broad = try run(w)
            check(!broad.complete && broad.progress?.cataloguedFiles == 20_000
                && broad.progress?.examinedFiles == 2 && broad.indexStatus?.capturedFiles == 2,
                "Wide metadata stays separate from bounded captured sources and reports incomplete coverage")
            let selected = try scoped(w, scope: .all,
                pathScope: AtlasSearchPathScope(kind: .file, path: "a.rs"))
            check(selected.complete && selected.progress?.cataloguedFiles == 1
                && selected.excludedFiles == 19_999 && selected.indexStatus?.reused == true,
                "Narrowing the wide metadata universe searches the same retained captures")
            check(f.count("create:") == 1 && f.count("build-step:") == 2,
                "Scope changes never recapture a wide catalog merely to change query membership")
        }
        for mode in 0..<3 {
            let f = IndexedFixture()
            f.configure { c in
                c.files = 3; c.scopedCaptured = 1
                if mode == 0 { c.unavailable = 1; c.scopedEligible = 1; c.scopedUnavailable = 0 }
                if mode == 1 { c.unavailable = 1; c.scopedEligible = 2; c.scopedUnavailable = 1 }
                if mode == 2 { c.pending = 1; c.scopedEligible = 2; c.scopedUnavailable = 0 }
            }
            let w = AtlasIndexedSearch(transport: f.transport), r = try scoped(w, scope: rustScope)
            if mode == 0 {
                check(r.complete && r.unavailableFiles == 0 && r.excludedFiles == 2, "Failures outside requested scope do not falsify selected completeness")
            } else {
                check(!r.complete && r.progress?.cataloguedFiles == 2, "Uncaptured or unavailable selected files remain explicit partial coverage")
            }
        }
        do {
            let f = IndexedFixture()
            f.configure { c in c.scopedEligible = 0; c.scopedCaptured = 0; c.scopedUnavailable = 0; c.scopedHitCount = 0 }
            let w = AtlasIndexedSearch(transport: f.transport)
            let r = try scoped(w, scope: AtlasSearchFileScope(extensions: []))
            check(r.complete && r.hits.isEmpty && r.excludedFiles == 2 && r.progress?.cataloguedFiles == 0
                && r.indexStatus?.verificationBytes == 0, "Empty included scope never verifies or exposes every indexed file")
        }
        do {
            let f = IndexedFixture()
            var transport = f.transport; transport.scopedQueryBegin = nil
            let w = AtlasIndexedSearch(transport: transport)
            do { _ = try scoped(w, scope: rustScope); preconditionFailure("Legacy transport widened scope") }
            catch AtlasSearchError.invalidScope { checks += 1 }
            check(f.count("create:") == 0, "Unsupported scope refuses before any source capture")
            let permitted = try run(w)
            check(permitted.complete, "Legacy all-files route still succeeds")
        }
        for defect in ["search_scope", "scope_extensions", "eligible_files", "excluded_files", "eligible_captured_files", "scoped_capture_unavailable_files", "excluded-hit"] {
            let f = IndexedFixture()
            f.configure { c in c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0 }
            f.patch { phase, object in
                var o = object
                if phase == "query-step" {
                    if defect == "search_scope" { o[defect] = "all" }
                    else if defect == "scope_extensions" { o[defect] = "py" }
                    else if defect == "excluded-hit" {
                        var rows = o["hits"] as! [[String: Any]]
                        rows[0]["path"] = ["encoding": "unix-bytes", "hex": "612e747874", "display": "a.rs"]
                        o["hits"] = rows
                    } else { o[defect] = "3" }
                }
                return o
            }
            let w = AtlasIndexedSearch(transport: f.transport)
            do { _ = try scoped(w, scope: rustScope); preconditionFailure("Malformed scope accepted: \(defect)") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport), flag = AtlasSearchCancellation()
            flag.cancel()
            do { _ = try scoped(w, scope: rustScope, flag: flag); preconditionFailure("Canceled scope admitted") }
            catch AtlasSearchError.canceled { checks += 1 }
            check(f.count("create:") == 0, "Scoped pre-cancellation performs no capture")
        }
        let directory = try AtlasSearchPathScope(kind: .directory, path: "src")
        let file = try AtlasSearchPathScope(kind: .file, path: "src/a.rs")
        do {
            let f = IndexedFixture()
            f.configure { c in c.pathHex = "7372632f612e7273"; c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0 }
            let w = AtlasIndexedSearch(transport: f.transport)
            let folder = try scoped(w, scope: .all, pathScope: directory)
            check(folder.complete && folder.pathScope == directory && folder.hits.count == 2
                && folder.progress?.cataloguedFiles == 1 && folder.excludedFiles == 1,
                "Path-only index query verifies its selected capture population")
            let selected = folder.capture!.target(folder.hits[0])!
            let exact = try scoped(w, scope: rustScope, pathScope: file)
            check(exact.complete && exact.pathScope == file && exact.fileScope == rustScope
                && exact.streamID != folder.streamID && exact.indexStatus?.reused == true,
                "Location changes freeze a fresh query while reusing the accepted index")
            let broad = try run(w)
            check(broad.pathScope.isWorkspace && broad.progress?.cataloguedFiles == 2 && broad.indexStatus?.reused == true,
                "Returning to workspace widens candidates without rebuilding captures")
            check(f.count("create:") == 1 && f.count("open:") == 1 && f.count("build-step:") == 1,
                "Folder/file/extension query changes do not reread the repository")
            check(f.trace.contains("query-path:directory:737263") && f.trace.contains("query-path:file:7372632f612e7273"),
                "The transport receives exact frozen location bytes")
            _ = try selected.openReader(100)
            check(f.count("source:") == 1, "A selected old hit keeps its capture after path-scope replacement")
            let flag = AtlasSearchCancellation()
            f.block { phase in if phase == "query-step" { flag.cancel() } }
            do { _ = try scoped(w, scope: .all, pathScope: file, flag: flag); preconditionFailure("Path-scoped query cancellation ignored") }
            catch AtlasSearchError.canceled { checks += 1 }
            f.block(nil)
            let retried = try scoped(w, scope: .all, pathScope: directory)
            check(retried.indexStatus?.reused == true && f.count("create:") == 1,
                "Canceling a file query preserves captured sources for the next folder query")
        }
        for mode in 0..<3 {
            let f = IndexedFixture()
            f.configure { c in
                c.pathHex = "7372632f612e7273"; c.files = 3; c.scopedCaptured = 1
                if mode == 0 { c.unavailable = 1; c.scopedEligible = 1; c.scopedUnavailable = 0 }
                if mode == 1 { c.unavailable = 1; c.scopedEligible = 2; c.scopedUnavailable = 1 }
                if mode == 2 { c.pending = 1; c.scopedEligible = 2; c.scopedUnavailable = 0 }
            }
            let w = AtlasIndexedSearch(transport: f.transport), result = try scoped(w, scope: .all, pathScope: directory)
            check(result.pathScope == directory && result.complete == (mode == 0),
                "Only excluded failures leave selected-directory coverage complete")
            check(result.progress?.cataloguedFiles == (mode == 0 ? 1 : 2),
                "Selected missing/unreadable files remain in the path-scope denominator")
        }
        do {
            let f = IndexedFixture()
            f.configure { c in c.scopedEligible = 0; c.scopedCaptured = 0; c.scopedUnavailable = 0; c.scopedHitCount = 0 }
            let w = AtlasIndexedSearch(transport: f.transport)
            let empty = try scoped(w, scope: .all, pathScope: file)
            check(empty.complete && empty.hits.isEmpty && empty.progress?.cataloguedFiles == 0
                && empty.excludedFiles == 2 && empty.indexStatus?.verificationBytes == 0,
                "An exact path absent from the index remains a complete empty selection")
        }
        do {
            let f = IndexedFixture()
            f.configure { $0.pathHex = "7372632fff2e7273" }
            let w = AtlasIndexedSearch(transport: f.transport)
            let raw = try scoped(w, scope: .all, pathScope: directory)
            check(raw.hits.count == 2 && raw.hits[0].sourcePath == nil
                && raw.capture?.target(raw.hits[0])?.pathBytes == [115, 114, 99, 47, 255, 46, 114, 115]
                && raw.capture?.target(raw.hits[0])?.livePath == nil,
                "A non-UTF8 directory descendant opens retained source within its exact search scope")
        }
        do {
            let f = IndexedFixture()
            var transport = f.transport; transport.pathScopedQueryBegin = nil
            let w = AtlasIndexedSearch(transport: transport)
            do { _ = try scoped(w, scope: .all, pathScope: directory); preconditionFailure("Legacy index widened path scope") }
            catch AtlasSearchError.invalidPathScope { checks += 1 }
            check(f.count("create:") == 0, "Unsupported location rejects before source capture")
            let permitted = try run(w)
            check(permitted.complete, "Legacy workspace query remains usable")
        }
        for phase in ["query-begin", "query-step", "page"] {
            let defects = ["missing", "kind", "path", "hex"] + (phase == "query-begin" ? [] : ["sibling-prefix"])
            for defect in defects {
                let f = IndexedFixture()
                f.configure { c in c.pathHex = "7372632f612e7273"; c.hitCount = 70; c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0 }
                f.patch { received, object in
                    var value = object
                    if received == phase {
                        if defect == "missing" {
                            for key in ["scope_path_kind", "scope_path", "scope_path_hex"] { value.removeValue(forKey: key) }
                        } else if defect == "kind" { value["scope_path_kind"] = "file" }
                        else if defect == "path" { value["scope_path"] = "src2" }
                        else if defect == "hex" { value["scope_path_hex"] = "00" }
                        else {
                            var rows = value["hits"] as! [[String: Any]]
                            rows[0]["path"] = ["encoding": "unix-bytes", "hex": "737263322f612e7273", "display": "src/a.rs"]
                            value["hits"] = rows
                        }
                    }
                    return value
                }
                let w = AtlasIndexedSearch(transport: f.transport)
                do { _ = try scoped(w, scope: .all, pathScope: directory); preconditionFailure("Corrupt path \(phase)/\(defect) admitted") }
                catch AtlasSearchError.invalidResponse { checks += 1 }
            }
        }
        let composed = try AtlasSearchPathScope(kind: .directory, path: "café")
        let decomposed = try AtlasSearchPathScope(kind: .directory, path: "cafe\u{301}")
        for defect in ["echo", "row"] {
            let f = IndexedFixture()
            f.configure { $0.pathHex = composed.pathHex + "2f612e7273" }
            f.patch { phase, object in
                var value = object
                if phase == "query-step" {
                    if defect == "echo" { value["scope_path"] = decomposed.path }
                    else {
                        var rows = value["hits"] as! [[String: Any]]
                        rows[0]["path"] = ["encoding": "unix-bytes", "hex": decomposed.pathHex + "2f612e7273", "display": "café/a.rs"]
                        value["hits"] = rows
                    }
                }
                return value
            }
            let w = AtlasIndexedSearch(transport: f.transport)
            do { _ = try scoped(w, scope: .all, pathScope: composed); preconditionFailure("Normalized index path accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let late = try AtlasSearchPathScope(kind: .file, path: "zz-last.rs")
            f.configure { c in
                c.files = 20_000; c.fileID = 19_999; c.pathHex = "7a7a2d6c6173742e7273"
                c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0
            }
            let selected = try scoped(w, scope: .all, pathScope: late)
            check(selected.complete && selected.progress?.cataloguedFiles == 1 && selected.excludedFiles == 19_999,
                "An initial late-file scope captures its own population before the global file quota")
            check(selected.indexStatus?.capturedFiles == 1 && selected.indexStatus?.captureEligibleFiles == 1
                && selected.indexStatus?.capturePathScope == late && selected.indexStatus?.uncapturedFiles == 0,
                "Capture provenance records the exact scope that admitted source work")
            check(f.count("build-step:") == 1 && f.trace.contains("capture-path:file:7a7a2d6c6173742e7273:"),
                "Selected capture admission reaches the scoped transport once")
            let target = selected.capture!.target(selected.hits[0])!
            let broad = try run(w, query: "another query")
            check(!broad.complete && broad.progress?.cataloguedFiles == 20_000
                && broad.indexStatus?.reused == true && broad.indexStatus?.uncapturedFiles == 19_999,
                "Widening queries keeps the retained scope and reports the uncaptured population")
            check(broad.summary.contains("Refresh to capture the current scope")
                && f.count("create:") == 1 && f.count("build-step:") == 1,
                "Broadening explains explicit Refresh without a hidden recapture or live fallback")
            f.configure { $0.digest = String(repeating: "b", count: 64) }
            let refreshed = AtlasIndexedSearch(transport: f.transport)
            let fresh = try scoped(refreshed, scope: .all, pathScope: late)
            check(fresh.complete && fresh.indexStatus?.reused == false
                && fresh.hits[0].captureSHA256 != selected.hits[0].captureSHA256 && f.count("create:") == 2,
                "Explicit owner replacement captures the current selected scope again")
            _ = try target.openReader(100)
            check(f.count("source:") == 1 && f.count("open:") == 2,
                "The earlier late-file capture still imports after refreshed bytes replace the query")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let location = try AtlasSearchPathScope(kind: .directory, path: "src")
            let flag = AtlasSearchCancellation()
            f.configure { c in
                c.files = 5; c.pathHex = "7372632f612e7273"
                c.scopedEligible = 2; c.scopedCaptured = 2; c.scopedUnavailable = 0
            }
            f.patch { phase, value in
                if phase == "build-step", value["build_steps"] as? String == "1" { flag.cancel() }
                return value
            }
            do { _ = try scoped(w, scope: .all, pathScope: location, flag: flag); preconditionFailure("Paused build cancellation ignored") }
            catch AtlasSearchError.canceled { checks += 1 }
            f.patch { _, value in value }
            let reports = IndexReports(), broad = try run(w, query: "replacement", reports: reports)
            check(f.count("create:") == 1 && f.count("build-begin:") == 1 && f.count("build-step:") == 2,
                "A validated preparation step survives cancellation and resumes its original scope")
            check(!broad.complete && broad.pathScope.isWorkspace
                && broad.indexStatus?.capturePathScope == location && broad.indexStatus?.uncapturedFiles == 3,
                "Changed query membership does not relabel the paused capture")
            check(reports.values.contains { $0.indexStatus?.building == true && $0.pathScope.isWorkspace
                && $0.progress?.cataloguedFiles == 2 && $0.indexStatus?.capturePathScope == location
                && $0.summary.contains("selected folder") },
                "Resumed progress keeps current query authority and separately describes original capture scope")
        }
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            f.configure { c in
                c.pathHex = "7372632f612e7273"; c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0
            }
            _ = try scoped(w, scope: .all, pathScope: AtlasSearchPathScope(kind: .directory, path: "src"))
            f.patch { phase, original in
                var value = original
                if phase == "query-step" {
                    var rows = value["hits"] as! [[String: Any]]
                    rows[0]["path"] = ["encoding": "unix-bytes", "hex": "6f746865722f612e7273", "display": "other/a.rs"]
                    value["hits"] = rows
                }
                return value
            }
            do { _ = try run(w); preconditionFailure("Broader query borrowed an uncaptured source witness") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture(); var transport = f.transport; transport.scopedIndexBegin = nil
            let worker = AtlasIndexedSearch(transport: transport)
            do {
                _ = try scoped(worker, scope: .all, pathScope: AtlasSearchPathScope(kind: .file, path: "a.rs"))
                preconditionFailure("Legacy builder silently captured a global prefix")
            } catch AtlasSearchError.invalidPathScope { checks += 1 }
            do { _ = try scoped(worker, scope: rustScope); preconditionFailure("Legacy builder widened initial type scope") }
            catch AtlasSearchError.invalidScope { checks += 1 }
            check(f.count("create:") == 0, "Unsupported scoped preparation is refused before discovery or source work")
            let permitted = try run(worker)
            check(permitted.complete && permitted.indexStatus?.capturePathScope.isWorkspace == true,
                "Legacy all-workspace preparation still serves its declared contract")
        }
        do {
            let f = IndexedFixture(); var transport = f.transport; transport.scopedIndexBegin = nil
            f.patch { _, original in
                original.filter { entry in
                    let key = entry.key
                    return !(key == "capture_search_scope" || key.hasPrefix("capture_scope_")
                        || key == "capture_case_sensitive" || key == "capture_eligible_files" || key == "capture_excluded_files")
                }
            }
            let old = try run(AtlasIndexedSearch(transport: transport))
            check(old.complete && old.indexStatus?.captureEligibleFiles == 2,
                "Truly legacy all-workspace receipts remain supported without invented scoped authority")
        }
        for phase in ["build-begin", "build-step", "query-begin", "query-step", "page", "source"] {
            for defect in ["missing", "filter", "path", "case", "eligible", "excluded", "catalog"] {
                let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
                f.configure { $0.hitCount = 70 }
                f.patch { received, original in
                    var value = original
                    guard received == phase else { return value }
                    switch defect {
                    case "missing": value.removeValue(forKey: "capture_scope_path_hex")
                    case "filter": value["capture_scope_extensions"] = "rs"
                    case "path": value["capture_scope_path_kind"] = "directory"
                    case "case": value["capture_case_sensitive"] = false
                    case "eligible": value["capture_eligible_files"] = "1"
                    case "excluded": value["capture_excluded_files"] = "1"
                    default: value["catalogued_files"] = "1"
                    }
                    return value
                }
                do {
                    let report = try run(w)
                    if phase == "source" { _ = try report.capture!.target(report.hits[0])!.openReader(100) }
                    preconditionFailure("Capture provenance corruption accepted: \(phase)/\(defect)")
                } catch { checks += 1 }
            }
        }
        #if canImport(CryptoKit)
        do {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let visible = try AtlasSearchPathScope(visiblePaths: [Array("zz-last.rs".utf8), [255, 46, 114, 115]])
            f.configure { c in
                c.files = 20_000; c.pathHex = "7a7a2d6c6173742e7273"; c.fileID = 19_999
                c.scopedEligible = 2; c.scopedCaptured = 2; c.scopedUnavailable = 0
            }
            let report = try scoped(w, scope: .all, pathScope: visible)
            check(report.complete && report.indexStatus?.capturePathScope == visible
                && report.indexStatus?.captureEligibleFiles == 2 && f.count("build-step:") == 2,
                "Frozen raw-byte visible membership, including non-UTF8 paths, selects capture work before quotas")
            let emptyFixture = IndexedFixture()
            emptyFixture.configure { c in c.scopedEligible = 0; c.scopedCaptured = 0; c.scopedUnavailable = 0; c.scopedHitCount = 0 }
            let empty = try scoped(AtlasIndexedSearch(transport: emptyFixture.transport), scope: .all,
                pathScope: AtlasSearchPathScope(visiblePaths: []))
            check(empty.complete && empty.hits.isEmpty && empty.indexStatus?.capturedBytes == 0
                && empty.indexStatus?.captureEligibleFiles == 0,
                "An empty visible capture stays empty and never widens to the workspace")
        }
        for defect in ["digest", "missing", "coverage", "complete"] {
            let f = IndexedFixture(), w = AtlasIndexedSearch(transport: f.transport)
            let visible = try AtlasSearchPathScope(visiblePaths: [Array("a.rs".utf8), Array("missing.rs".utf8)])
            f.configure { c in
                c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0
                c.captureVisibleCatalogued = 1; c.captureVisibleMissing = 1
            }
            f.patch { phase, original in
                var value = original
                guard phase == "build-step" else { return value }
                switch defect {
                case "digest": value["capture_scope_region_sha256"] = String(repeating: "0", count: 64)
                case "missing": value.removeValue(forKey: "capture_scope_region_files")
                case "coverage": value["capture_scope_region_missing_files"] = "0"
                default: value["capture_complete"] = true
                }
                return value
            }
            do { _ = try scoped(w, scope: .all, pathScope: visible); preconditionFailure("Corrupt visible capture accepted: " + defect) }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            let f = IndexedFixture()
            let visible = try AtlasSearchPathScope(visiblePaths: [Array("a.rs".utf8), Array("missing.rs".utf8)])
            f.configure { c in
                c.scopedEligible = 1; c.scopedCaptured = 1; c.scopedUnavailable = 0
                c.captureVisibleCatalogued = 1; c.captureVisibleMissing = 1
            }
            let partial = try scoped(AtlasIndexedSearch(transport: f.transport), scope: .all, pathScope: visible)
            check(!partial.complete && partial.hits.count == 2 && partial.visibleMissingFiles == 1
                && partial.indexStatus?.captureMissingVisibleFiles == 1,
                "Missing visible paths preserve useful captured results with explicit incomplete membership")
        }
        #endif
        print("AtlasIndexedSearchTests: \(checks) checks passed")
    }
}

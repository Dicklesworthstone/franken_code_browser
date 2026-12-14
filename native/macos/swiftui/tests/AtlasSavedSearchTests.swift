import Foundation
import Dispatch

/// Shares one raw handoff receipt between the worker fixture and assertions.
private final class SavedSymbolReceiptFixture: @unchecked Sendable {
    private let lock = NSLock()
    private var raw: String?
    func set(_ value: String) { lock.lock(); raw = value; lock.unlock() }
    func get() -> String? { lock.lock(); defer { lock.unlock() }; return raw }
}

/// Uses the shared foreign boundary fixture and the production saved-search
/// decoders, observable model, receipt validator and retained-reader worker.
/// Original ranges and digests are independent fixed UTF-8/UTF-16 vectors.
@main private enum AtlasSavedSearchTests {
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<2000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(message)
    }
    @MainActor private static func prepared(_ fixture: SavedRepositoryFixture) async -> AtlasSavedRepositoryModel {
        let model = AtlasSavedRepositoryModel(transport: fixture.savedTransport)
        model.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("archive did not open") { !model.busy }
        precondition(model.info?.identity.owner == 40)
        model.prepareRelationships()
        await wait("documentation links did not prepare") { !model.busy }
        precondition(model.relationshipGeneration == 1)
        model.searchInput = "ana"; model.search()
        await wait("saved decoded search did not finish") { !model.busy }
        precondition(model.queryGeneration == 1 && model.searchPage?.hits.count == 4)
        return model
    }
    @MainActor private static func preparedExpression(_ fixture: SavedRepositoryFixture) async -> AtlasSavedRepositoryModel {
        let model = await prepared(fixture)
        model.searchMode = .expression; model.searchInput = "ana +banana -unsafe"; model.search()
        await wait("saved expression did not finish") { !model.busy }
        precondition(model.expressionGeneration == 1 && model.expressionPage?.hits.count == 4)
        precondition(model.queryGeneration == 1 && model.relationshipGeneration == 1)
        return model
    }
    private static func rejected(_ message: String, _ operation: () throws -> Void) {
        do { try operation(); preconditionFailure(message) } catch { }
    }
    @MainActor private static func refused(_ message: String, _ operation: @MainActor () async throws -> Void) async {
        do { try await operation(); preconditionFailure(message) } catch { }
    }
    @MainActor static func main() async throws {
        try await AtlasSavedRawSearchTests.run()
        try savedRegexPagesBindOriginalRangesAndScopeOrdinals()
        try matchingPoliciesBindPagesAndRejectIncompatiblePostings()
        try await lowercaseSearchKeepsOriginalReadersAndFrozenIndexPolicy()
        try await lowercaseExpansionReadersKeepWholeOriginalScalars()
        await canceledLowercaseSearchRecoversItsSubmittedPolicy()
        await forgedLowercaseActivationPoliciesRetireDestinations()
        try exactPageAndPartialCoverageContracts()
        try countedTotalsRemainIndependentOfStoredRows()
        try laterWindowsValidateOffsetsCountsAndContinuations()
        try savedRawScopesBindCoverageAndMembership()
        try await AtlasSavedResultWindowTests.run()
        try await countedPoliciesStayFrozenAcrossPagingAndReaders()
        try await exactUTF8AndUTF16HandoffsKeepOriginalMatches()
        await frozenArchiveQueryPageAndEditorRejectStaleHits()
        await failedAndLostRepliesReconcileWithoutRepeatingSearch()
        await canceledSearchKeepsAcceptedQueriesAndRelationships()
        await invalidMetadataAndHitReceiptsNeverPublishReaders()
        await closeDuringHitHandoffDrainsAndRetires()
        try expressionCoverageAndNamespaceContracts()
        try expressionMatchingPoliciesBindPagesAndOccurrences()
        try expressionIndexReceiptsBindScopedAccounting()
        try await indexedExpressionsFreezeReceiptsAcrossIndexChanges()
        await forgedExpressionIndexReadersRetire()
        try await lowercaseExpressionsKeepOriginalReadersAndFrozenPolicy()
        try await lowercaseExpressionExpansionsKeepWholeOriginalScalars()
        await forgedLowercaseExpressionPoliciesRetireDestinations()
        try await scopedExpressionsKeepExactReadersAndIndependentModes()
        await expressionRecoveryCancellationAndArchiveReplacement()
        await forgedExpressionReceiptsAndLateReadersRetire()
        try structureCoverageAndEvidenceContracts()
        try qualifiedSavedMetadataContracts()
        try await qualifiedSavedReadersKeepLeafBytes()
        try await sourceGlobalSavedSymbolsRetainOriginalReaders()
        try await jsxAndTsxSavedDeclarationsKeepRetainedReaderWitnesses()
        try await structuralModesKeepExactReadersAndIndependentState()
        try await lowercaseOccurrencesKeepOriginalReadersAndFrozenPolicy()
        try await longLowercaseOccurrencesVerifyTheirReaderWindow()
        await structureRecoveryCancellationAndArchiveReplacement()
        await forgedStructuralReceiptsAndLateReadersRetire()
        try await largeStructuralTargetsRemainBounded()
        try await structuralQueriesRemainIndependentOfSavedIndex()
        try indexReceiptsRequireArchiveCoverageAndTrustedPin()
        try await indexAttachmentPreservesQueriesAndRetainsGrants()
        await unknownIndexStateRetainsBothGrantsUntilReconciled()
        await damagedIndexKeepsAcceptedResultsAndCanDetach()
        await canceledAndClosedIndexAttachmentsDrainBeforeRelease()
        print("Saved raw-byte, text and structural search, index attachment and coverage, UTF-8/UTF-16 captures, independent generations, grant lifetimes, bounded navigation and recovery regressions passed.")
    }

    private static func savedRegexPagesBindOriginalRangesAndScopeOrdinals() throws {
        let f = SavedRepositoryFixture()
        let path = Array("src/".utf8) + [255]
        let digest = String(repeating: "b", count: 64)
        let pattern = "[ab]+"
        func request(_ offset: UInt64 = 0, generation: UInt64 = 5, matches: UInt64 = 2) -> AtlasSavedRegexRequest {
            .init(generation: generation, pattern: pattern, caseSensitive: true, matches: matches,
                scanBytes: 128, transitions: AtlasSavedRegexRequest.transitionLimit, offset: offset, scope: .member(path))
        }
        // BOM-marked UTF-16 coordinates for "a bb a" (14 original bytes).
        // Each range is a different length from the five UTF-8 pattern bytes.
        let ranges = [(2, 4), (6, 10), (12, 14)]
        func row(_ i: Int) -> [String: Any] {
            ["member_ordinal": "2", "path": f.path(path, "src/raw"), "source_digest": digest, "observed_bytes": "14",
             "scope_occurrence_id": String(i + 1), "occurrence_id": String(i + 1),
             "original_range": ["start": String(ranges[i].0), "end": String(ranges[i].1)]]
        }
        func wire(_ q: AtlasSavedRegexRequest) -> [String: Any] {
            let skipped = min(q.offset, 3), kept = min(q.matches, 3 - skipped), end = skipped + kept
            var w = f.header(40, "regex-search")
            w.merge(["query_generation": String(q.generation), "pattern": pattern, "mode": "decoded-text-regex",
                "index_used": false, "case_sensitive": true, "strategy": "direct-verified-member-scan",
                "scope": "saved-member", "scope_path_hex": f.hex(path), "scope_known_members": "1",
                "scope_captured_members": "1", "scope_membership_complete": true, "match_count_complete": true,
                "matches_seen": "3", "retained_hits": String(kept), "result_offset": String(q.offset),
                "skipped_matches": String(skipped), "has_more_matches": end < 3,
                "next_match_offset": kept > 0 && end < 3 ? String(end) as Any : NSNull(),
                "files_searched": "1", "byte_limited_files": "0", "decoded_limited_files": "0",
                "work_limited_files": "0", "unsupported_text_files_count": "0",
                "member_payload_bytes_loaded": "14", "scanned_input_bytes": "14", "transitions": "50",
                "max_scan_bytes": "128", "max_matches": String(q.matches),
                "max_transitions": String(AtlasSavedRegexRequest.transitionLimit),
                "hits": (Int(skipped)..<Int(end)).map(row)] as [String: Any], uniquingKeysWith: { _, new in new })
            return w
        }
        let q = request(), first = wire(q)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(first).utf8))
        func decode(_ w: [String: Any], _ q: AtlasSavedRegexRequest) throws -> AtlasSavedRegexPage {
            try AtlasSavedRegexPage.decode(f.encode(w), identity: identity, request: q)
        }
        let page = try decode(first, q), nextRequest = request(2, generation: 6)
        let next = try decode(wire(nextRequest), nextRequest)
        precondition(page.complete && page.matchesSeen == 3 && page.nextOffset == 2 && next.nextOffset == nil)
        precondition(page.hits[1].path.bytes == path && page.hits[1].start == 6 && page.hits[1].end == 10
            && page.hits[1].file == 3 && page.hits[1].revision == 3 && next.hits[0].memberOccurrence == 3)
        precondition(next.sameSearch(as: page))
        let count = request(matches: 0), far = request(UInt64.max)
        let counted = try decode(wire(count), count), empty = try decode(wire(far), far)
        precondition(counted.hits.isEmpty && counted.matchesSeen == 3 && counted.nextOffset == nil && empty.hits.isEmpty)
        for (field, wrong) in [("archive_digest", String(repeating: "c", count: 64) as Any),
            ("query_generation", "6"), ("pattern", "different"), ("scope_path_hex", "61"),
            ("retained_hits", "1"), ("skipped_matches", "1"), ("next_match_offset", "3"),
            ("match_count_complete", false), ("files_searched", "2"), ("max_scan_bytes", "127"),
            ("work_limited_files", UInt64.max.description), ("transitions", UInt64.max.description),
            ("index_used", true), ("case_sensitive", false)] {
            var bad = first; bad[field] = wrong
            rejected("forged regex query, scope, budget or cursor accepted") { _ = try decode(bad, q) }
        }
        var missing = first; missing.removeValue(forKey: "next_match_offset")
        rejected("missing mandatory nullable cursor accepted") { _ = try decode(missing, q) }
        for (field, wrong) in [("scope_occurrence_id", "1" as Any), ("occurrence_id", "1"),
            ("observed_bytes", "13"), ("source_digest", String(repeating: "c", count: 64)),
            ("member_ordinal", "5"), ("path", f.path(Array("elsewhere".utf8), "src/raw")),
            ("original_range", ["start": "3", "end": "6"]), ("original_range", ["start": "6", "end": "15"])] {
            var bad = first, rows = [row(0), row(1)]; rows[1][field] = wrong; bad["hits"] = rows
            rejected("forged regex match witness accepted") { _ = try decode(bad, q) }
        }
        var overlap = wire(nextRequest), last = row(2)
        last["original_range"] = ["start": "8", "end": "12"]; overlap["hits"] = [last]
        let incompatible = try decode(overlap, nextRequest)
        precondition(!incompatible.sameSearch(as: page))
        var partial = first
        partial.merge(["files_searched": "0", "byte_limited_files": "1", "match_count_complete": false,
            "member_payload_bytes_loaded": "0", "scanned_input_bytes": "0", "transitions": "0",
            "retained_hits": "0", "matches_seen": "0", "has_more_matches": false,
            "next_match_offset": NSNull(), "hits": []] as [String: Any], uniquingKeysWith: { _, new in new })
        let skippedMember = try decode(partial, q)
        precondition(!skippedMember.complete && skippedMember.matchesSeen == 0 && skippedMember.byteLimited == 1)
        partial["match_count_complete"] = true
        rejected("unsearched member was counted as an exhaustive zero") { _ = try decode(partial, q) }

        func indexed(_ original: [String: Any], generation: UInt64? = 7) -> [String: Any] {
            var out = original
            out.merge(["index_used": generation != nil,
                "strategy": generation == nil ? "direct-verified-member-scan" : "indexed-regex-literal-filter",
                "index_generation": generation.map { String($0) as Any } ?? NSNull(),
                "index_pin": generation == nil ? NSNull() : String(repeating: "a", count: 64) as Any,
                "index_policy": generation == nil ? "direct-verified-member-scan" : "necessary-exact-literals-with-source-fallback",
                "index_eligible_files": generation == nil ? "0" : "1",
                "index_excluded_files": "0", "index_candidate_files": "0",
                "index_fallback_files": generation == nil ? "0" : "1", "index_literal_probes": "0",
                "index_posting_list_lookups": "0", "index_posting_entries_visited": "0",
                "index_posting_membership_lookups": "0", "index_page_bytes_read": "0",
                "index_page_loads": "0", "index_cache_hits": "0"] as [String: Any], uniquingKeysWith: { _, new in new })
            return out
        }
        let indexedFirst = try decode(indexed(first), q)
        let indexedNext = try decode(indexed(wire(nextRequest)), nextRequest)
        precondition(indexedFirst.index.hasReceipt && indexedFirst.index.fallback == 1
            && indexedFirst.index.generation == 7 && indexedNext.sameSearch(as: indexedFirst))
        precondition(indexedFirst.index.matchesSubmittedIndex(generation: 7, pin: String(repeating: "a", count: 64)))
        precondition(!indexedFirst.index.matchesSubmittedIndex(generation: nil, pin: nil))
        var warm = indexed(wire(nextRequest))
        warm["index_cache_hits"] = "12"
        let warmedPage = try decode(warm, nextRequest)
        precondition(warmedPage.sameSearch(as: indexedFirst), "cache residency changed query identity")
        let replacement = try decode(indexed(wire(nextRequest), generation: 8), nextRequest)
        precondition(!replacement.sameSearch(as: indexedFirst), "different index generation joined one result window")
        let modernDirect = try decode(indexed(first, generation: nil), q)
        precondition(modernDirect.index.hasReceipt && modernDirect.index.generation == nil)

        var excluded = indexed(partial)
        excluded["byte_limited_files"] = "0"
        excluded["index_excluded_files"] = "1"
        excluded["index_fallback_files"] = "0"
        excluded["index_literal_probes"] = "1"
        let negative = try decode(excluded, q)
        precondition(negative.complete && negative.matchesSeen == 0 && negative.filesSearched == 0
            && negative.verifiedBytes == 0 && negative.index.excluded == 1)
        for (field, wrong) in [("index_eligible_files", "0" as Any), ("index_excluded_files", "2"),
            ("index_candidate_files", "1"), ("index_fallback_files", "1"), ("index_literal_probes", "0"),
            ("index_literal_probes", "17"),
            ("index_generation", NSNull()), ("index_pin", NSNull()), ("index_used", false),
            ("index_policy", "direct-verified-member-scan"), ("strategy", "direct-verified-member-scan"),
            ("match_count_complete", false), ("byte_limited_files", "1")] {
            var bad = excluded; bad[field] = wrong
            rejected("inconsistent indexed negative proof accepted") { _ = try decode(bad, q) }
        }
        var missingIndex = excluded
        missingIndex.removeValue(forKey: "index_posting_entries_visited")
        rejected("partial index receipt accepted") { _ = try decode(missingIndex, q) }

        // Streaming verifies a complete saved member even when the exact hit
        // is beyond the old 1 MiB ceiling. Its original range is never rebased
        // to the matcher buffer or to its decoded UTF-8 coordinates.
        let length: UInt64 = 2 * 1024 * 1024 + 20
        let largeRequest = AtlasSavedRegexRequest(generation: 9, pattern: "needle[0-9]{2}",
            caseSensitive: true, matches: 2, scanBytes: AtlasSavedRegexRequest.scanLimit,
            transitions: AtlasSavedRegexRequest.transitionLimit, offset: 0, scope: .member(path))
        var large = indexed(first), largeHit = row(0)
        largeHit["observed_bytes"] = String(length)
        largeHit["original_range"] = ["start": String(length - 16), "end": String(length)]
        large.merge(["query_generation": "9", "pattern": largeRequest.pattern,
            "max_scan_bytes": String(largeRequest.scanBytes), "matches_seen": "1", "retained_hits": "1",
            "next_match_offset": NSNull(), "has_more_matches": false,
            "member_payload_bytes_loaded": String(length), "scanned_input_bytes": String(length),
            "hits": [largeHit]] as [String: Any], uniquingKeysWith: { _, new in new })
        let acceptedLarge = try decode(large, largeRequest)
        precondition(acceptedLarge.complete && acceptedLarge.filesSearched == 1
            && acceptedLarge.hits[0].start > 1024 * 1024 && acceptedLarge.hits[0].end == length
            && acceptedLarge.hits[0].digest == digest && acceptedLarge.verifiedBytes == length)
        var beyondAdmission = large, oversizedHit = largeHit
        oversizedHit["observed_bytes"] = String(AtlasSavedWire.memberBytes + 1)
        beyondAdmission["hits"] = [oversizedHit]
        rejected("saved Regex exceeded the source reader's member admission") {
            _ = try decode(beyondAdmission, largeRequest)
        }

        // On a work cutoff the unread suffix is still SHA-256 verified, but
        // that does not qualify matches or a count for the incomplete member.
        var drained = large
        drained.merge(["files_searched": "0", "work_limited_files": "1", "match_count_complete": false,
            "scanned_input_bytes": "65536", "transitions": String(AtlasSavedRegexRequest.transitionLimit),
            "matches_seen": "0", "retained_hits": "0", "hits": []] as [String: Any],
            uniquingKeysWith: { _, new in new })
        let incomplete = try decode(drained, largeRequest)
        precondition(!incomplete.complete && incomplete.verifiedBytes > incomplete.scannedBytes
            && incomplete.workLimited == 1 && incomplete.hits.isEmpty && incomplete.matchesSeen == 0)
        var forgedComplete = drained
        forgedComplete["work_limited_files"] = "0"; forgedComplete["files_searched"] = "1"
        forgedComplete["match_count_complete"] = true
        rejected("integrity-only suffix became fully searched input") {
            _ = try decode(forgedComplete, largeRequest)
        }
        var prematureHits = drained
        prematureHits["hits"] = [largeHit]; prematureHits["retained_hits"] = "1"; prematureHits["matches_seen"] = "1"
        rejected("partial-member Regex matches crossed the saved publication boundary") {
            _ = try decode(prematureHits, largeRequest)
        }
    }

    private static func savedRawScopesBindCoverageAndMembership() throws {
        let f = SavedRepositoryFixture(searchVectors: true)
        let member = AtlasSavedStructureScope.member(f.rawPath)
        let folder = AtlasSavedStructureScope.directory(Array("src".utf8))
        let scopeFields = ["scope", "scope_path_hex", "scope_known_members",
            "scope_captured_members", "scope_membership_complete"]
        func scoped(expression: Bool, directory: Bool = false) -> [String: Any] {
            var out = expression
                ? f.expressionPage(40, generation: 1, countAllMatches: true, caseSensitive: false)
                : f.searchPage(40, generation: 1, index: 7, pin: String(repeating: "a", count: 64),
                    countAllMatches: true, caseSensitive: false)
            // The selected captured file can be closed even when discovery of
            // unrelated archive members was interrupted.
            out["discovery_complete"] = false
            out["scope"] = directory ? "saved-directory" : "saved-member"
            out["scope_path_hex"] = f.hex(directory ? Array("src".utf8) : f.rawPath)
            out["scope_known_members"] = "1"; out["scope_captured_members"] = "1"
            out["scope_membership_complete"] = !directory
            var rows = Array((out["hits"] as! [[String: Any]]).prefix(2))
            if directory {
                for index in rows.indices {
                    rows[index]["path"] = f.path(Array("src/".utf8) + f.rawPath, "src/raw-file.rs")
                }
            }
            out["hits"] = rows; out["retained_hits"] = "2"; out["matches_seen"] = "2"
            out["matching_files"] = "1"; out["retained_matching_files"] = "1"
            out["unavailable_files"] = "0"; out["matches_seen_exact"] = !directory
            out["member_read_calls"] = "1"; out["member_bytes_read"] = String(f.searchUTF8.count)
            out["peak_source_bytes"] = String(f.searchUTF8.count)
            out["scanned_bytes"] = String(f.searchUTF8.count)
            if expression {
                out["metadata_examined"] = "1"; out["scope_files"] = "1"; out["metadata_excluded"] = "0"
                out["members_loaded"] = "1"; out["loaded_bytes"] = String(f.searchUTF8.count)
                out["predicate_scans"] = "2"; out["predicate_rejections"] = "0"; out["primary_scans"] = "1"
                out["complete"] = !directory
            } else {
                out["search_complete"] = !directory
                out["index_eliminated_files"] = "0"; out["fallback_files"] = "1"
            }
            return out
        }
        let literalObject = scoped(expression: false)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(literalObject).utf8))
        func literal(_ out: [String: Any], scope: AtlasSavedStructureScope? = nil) throws -> AtlasSavedSearchPage {
            try AtlasSavedSearchPage.decode(f.encode(out), identity: identity, generation: 1, needle: "ana",
                start: 0, limit: 64, countAllMatches: true, caseSensitive: false, scope: scope ?? member)
        }
        func expression(_ out: [String: Any], scope: AtlasSavedStructureScope? = nil) throws -> AtlasSavedExpressionPage {
            try AtlasSavedExpressionPage.decode(f.encode(out), identity: identity, generation: 1,
                expression: "ana +banana -unsafe", start: 0, limit: 64,
                countAllMatches: true, caseSensitive: false, scope: scope ?? member)
        }
        let page = try literal(literalObject), expressionObject = scoped(expression: true)
        let expressionPage = try expression(expressionObject)
        precondition(!identity.discoveryComplete && page.complete && expressionPage.complete)
        precondition(page.scope.scope == member && page.scope.captured == 1 && page.counting.exact
            && page.indexGeneration == 7 && page.fallbackFiles == 1)
        precondition(page.hits.allSatisfy { $0.path.bytes == f.rawPath })
        precondition(expressionPage.scope == page.scope && expressionPage.scopeFiles == 1)
        rejected("an unrelated scope satisfied a literal request") { _ = try literal(literalObject, scope: folder) }
        rejected("an unrelated scope satisfied an expression request") { _ = try expression(expressionObject, scope: folder) }
        for field in scopeFields {
            var bad = literalObject; bad.removeValue(forKey: field)
            rejected("literal search accepted a missing scope receipt field: \(field)") { _ = try literal(bad) }
            bad = expressionObject; bad.removeValue(forKey: field)
            rejected("expression search accepted a missing scope receipt field: \(field)") { _ = try expression(bad) }
        }
        var bad = literalObject; bad["scope_captured_members"] = "2"
        rejected("scope capture count exceeded selected membership") { _ = try literal(bad) }
        bad = literalObject; bad["scope_membership_complete"] = false
        rejected("known exact member lost its closed membership receipt") { _ = try literal(bad) }
        bad = expressionObject; bad["metadata_examined"] = "5"; bad["metadata_excluded"] = "4"
        rejected("expression metadata silently covered the whole archive") { _ = try expression(bad) }
        bad = literalObject; bad["fallback_files"] = "2"
        rejected("index fallback accounting escaped the selected member") { _ = try literal(bad) }

        let directoryObject = scoped(expression: false, directory: true)
        let directoryPage = try literal(directoryObject, scope: folder)
        precondition(!directoryPage.complete && !directoryPage.scope.complete && directoryPage.scope.members == 1)
        bad = directoryObject
        var rows = bad["hits"] as! [[String: Any]]
        rows[0]["path"] = f.path(Array("src-other/file.rs".utf8), "src/file.rs")
        bad["hits"] = rows
        rejected("a directory prefix sibling escaped raw component matching") { _ = try literal(bad, scope: folder) }

        var missing = literalObject
        for key in ["scope_known_members", "scope_captured_members", "retained_hits", "matches_seen",
            "matching_files", "retained_matching_files", "member_read_calls", "member_bytes_read",
            "scanned_bytes", "peak_source_bytes", "fallback_files", "posting_entries_visited"] { missing[key] = "0" }
        missing["scope_path_hex"] = f.hex(Array("absent.rs".utf8))
        missing["scope_membership_complete"] = false; missing["search_complete"] = false
        missing["matches_seen_exact"] = false; missing["hits"] = [[String: Any]]()
        let absent = try literal(missing, scope: .member(Array("absent.rs".utf8)))
        precondition(!absent.complete && !absent.scope.complete && absent.hits.isEmpty)

        // Old whole-archive producers remain source-compatible; a partially
        // populated new receipt must never masquerade as a legacy reply.
        let legacy = f.searchPage(40, generation: 1, countAllMatches: true)
        let legacyIdentity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(legacy).utf8))
        _ = try AtlasSavedSearchPage.decode(f.encode(legacy), identity: legacyIdentity, generation: 1,
            needle: "ana", start: 0, limit: 64)
        var half = legacy
        half["scope"] = "whole-saved-archive"; half["scope_known_members"] = "5"
        half["scope_captured_members"] = "4"; half["scope_membership_complete"] = true
        rejected("an archive receipt omitted its raw path framing") {
            _ = try AtlasSavedSearchPage.decode(f.encode(half), identity: legacyIdentity, generation: 1,
                needle: "ana", start: 0, limit: 64)
        }
    }

    private static func matchingPoliciesBindPagesAndRejectIncompatiblePostings() throws {
        let f = SavedRepositoryFixture(searchVectors: true)
        let exactObject = f.searchPage(40, generation: 1, countAllMatches: true)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(exactObject).utf8))
        let exact = try AtlasSavedSearchPage.decode(f.encode(exactObject), identity: identity, generation: 1,
            needle: "ana", start: 0, limit: 64, countAllMatches: true, caseSensitive: true)
        var lowercase = f.searchPage(40, generation: 1, countAllMatches: true, caseSensitive: false)
        func decode(_ object: [String: Any]) throws -> AtlasSavedSearchPage {
            try AtlasSavedSearchPage.decode(f.encode(object), identity: identity, generation: 1,
                needle: "ana", start: 0, limit: 64, countAllMatches: true, caseSensitive: false)
        }
        let accepted = try decode(lowercase)
        precondition(!accepted.caseSensitive && accepted.indexGeneration == nil)
        precondition(accepted.counting == exact.counting && !accepted.hasSameSummary(as: exact))
        rejected("an exact response satisfied a lowercase request") { _ = try decode(exactObject) }
        for field in ["case_sensitive", "mode", "index_used", "index_policy"] {
            var bad = lowercase; bad.removeValue(forKey: field)
            rejected("lowercase page accepted a missing \(field)") { _ = try decode(bad) }
        }
        for (field, value) in [("case_sensitive", true as Any), ("case_sensitive", "false" as Any),
            ("mode", "full-case-fold" as Any), ("index_used", true as Any),
            ("index_policy", "exact-compatible-postings" as Any)] {
            var bad = lowercase; bad[field] = value
            rejected("lowercase page accepted an inconsistent \(field)") { _ = try decode(bad) }
        }
        var indexed = lowercase
        indexed["index_generation"] = "1"; indexed["index_pin"] = String(repeating: "a", count: 64)
        indexed["index_used"] = true; indexed["index_policy"] = "exact-compatible-postings"
        rejected("lowercase query claimed incompatible exact postings") { _ = try decode(indexed) }
        indexed = f.searchPage(40, generation: 1, index: 1, pin: String(repeating: "a", count: 64),
            countAllMatches: true, caseSensitive: false)
        let accelerated = try decode(indexed)
        precondition(!accelerated.caseSensitive && accelerated.indexGeneration == 1
            && accelerated.indexPin == String(repeating: "a", count: 64))
        precondition(accelerated.indexEliminatedFiles == 1 && accelerated.fallbackFiles == 2
            && accelerated.postingEntriesVisited == 3 && !accelerated.hasSameSummary(as: accepted))
        for field in ["case_sensitive", "index_used", "index_policy"] {
            var bad = indexed; bad.removeValue(forKey: field)
            rejected("indexed lowercase page accepted a missing \(field)") { _ = try decode(bad) }
        }
        for policy in ["direct-verified-member-scan", "exact-compatible-postings", "ascii-case-variants"] {
            var bad = indexed; bad["index_policy"] = policy
            rejected("indexed lowercase page accepted incompatible postings policy") { _ = try decode(bad) }
        }
        var mislabeledExact = indexed
        mislabeledExact["case_sensitive"] = true; mislabeledExact["mode"] = "exact-decoded-literal"
        rejected("exact query accepted a lowercase index-policy receipt") {
            _ = try AtlasSavedSearchPage.decode(f.encode(mislabeledExact), identity: identity, generation: 1,
                needle: "ana", start: 0, limit: 64, countAllMatches: true, caseSensitive: true)
        }
        var legacy = exactObject
        for field in ["case_sensitive", "index_used", "index_policy"] { legacy.removeValue(forKey: field) }
        let previous = try AtlasSavedSearchPage.decode(f.encode(legacy), identity: identity, generation: 1,
            needle: "ana", start: 0, limit: 64, countAllMatches: true, caseSensitive: true)
        precondition(previous.caseSensitive && previous.hasSameSummary(as: exact))
        // Normalized occurrences retain separate IDs even when source bounds
        // coincide. Exact literal pages continue to require increasing starts.
        var hits = lowercase["hits"] as! [[String: Any]]
        hits[1]["original_range"] = hits[0]["original_range"]; lowercase["hits"] = hits
        let overlapping = try decode(lowercase)
        precondition(overlapping.hits[0].id != overlapping.hits[1].id)
        precondition(overlapping.hits[0].start == overlapping.hits[1].start)
        var exactDuplicate = lowercase
        exactDuplicate["case_sensitive"] = true; exactDuplicate["mode"] = "exact-decoded-literal"
        rejected("exact literal accepted duplicate source occurrences") {
            _ = try AtlasSavedSearchPage.decode(f.encode(exactDuplicate), identity: identity, generation: 1,
                needle: "ana", start: 0, limit: 64, countAllMatches: true, caseSensitive: true)
        }
    }

    @MainActor private static func lowercaseSearchKeepsOriginalReadersAndFrozenIndexPolicy() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        precondition(model.searchCaseSensitive && model.searchPage?.caseSensitive == true)
        let pin = String(repeating: "a", count: 64)
        var grant: FileGrant? = FileGrant(); weak var held = grant
        model.attachIndex(path: "/saved/index.fcbd", pin: pin, accessLease: grant); grant = nil
        await wait("matching index did not attach") { !model.busy }
        model.searchCaseSensitive = false; model.searchInput = "ANA"; model.search()
        await wait("lowercase search did not finish") { !model.busy }
        let accepted = model.searchPage!
        precondition(!accepted.caseSensitive && accepted.needle == "ANA" && accepted.hits.count == 4)
        precondition(accepted.indexGeneration == 1 && accepted.indexPin == pin && model.index?.generation == 1)
        precondition(held != nil && model.searchIsCurrent && accepted.counting.all)
        let utf8 = try await model.openHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        let utf16 = try await model.openHit(accepted.hits[3], from: accepted, readerTransport: f.readerTransport())
        precondition(utf8.match?.originalHex == "616e61" && utf16.match?.originalHex == "61006e006100")
        precondition(!utf8.origin.matchingCaseSensitive && !utf16.origin.matchingCaseSensitive)
        model.searchCaseSensitive = true
        precondition(!model.searchIsCurrent && utf8.canUseMatch && utf16.canUseMatch)
        await refused("edited case policy authorized an old hit") {
            _ = try await model.openHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        }
        model.searchCaseSensitive = false
        f.corruptNext("case-policy"); model.loadSearchResults(start: 2, from: accepted)
        await wait("forged matching policy did not drain") { !model.busy }
        precondition(model.searchPage?.start == 0 && model.searchPage?.caseSensitive == false)
        model.loadSearchResults(start: 2, from: accepted)
        await wait("indexed lowercase metadata page did not finish") { !model.busy }
        precondition(model.searchPage?.start == 2 && model.searchPage?.indexGeneration == 1
            && model.searchPage?.indexPin == pin && model.searchIsCurrent)
        f.corruptNext("index-query-pin"); model.loadSearchResults(start: 0, from: model.searchPage!)
        await wait("forged lowercase index pin did not drain") { !model.busy }
        precondition(model.searchPage?.start == 2 && model.searchPage?.indexPin == pin)
        f.corruptNext("search-lost"); model.search()
        await wait("lost lowercase reply did not reconcile") { !model.busy }
        precondition(model.queryGeneration == 3 && model.searchPage?.caseSensitive == false && model.searchIsCurrent)
        precondition(f.calls.filter { $0 == "search:40:3:ANA" }.count == 1)
        precondition(model.searchPage?.indexGeneration == 1 && model.searchPage?.indexPin == pin
            && model.index?.generation == 1 && held != nil)
        model.searchCaseSensitive = true; model.searchInput = "ana"; model.search()
        await wait("exact replacement did not finish") { !model.busy }
        precondition(model.searchPage?.caseSensitive == true && model.searchPage?.indexGeneration == 1)
        await refused("replacement query rebound an old lowercase hit") {
            _ = try await model.openHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        }
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch)
        _ = try await utf16.withMatchReader { $0 }
        await wait("closed archive retained its index grant") { held == nil }
        precondition(!f.calls.contains("LIVE-OPEN"))
        utf8.reader.close(); utf16.reader.close(); model.close()
    }

    @MainActor private static func lowercaseExpansionReadersKeepWholeOriginalScalars() async throws {
        let f = SavedRepositoryFixture(searchVectors: true, expansionVectors: true)
        let model = AtlasSavedRepositoryModel(transport: f.savedTransport)
        model.open(path: "/saved/expansions.fcbs", accessLease: nil)
        await wait("expansion archive did not open") { !model.busy }
        model.searchCaseSensitive = false; model.searchInput = "i"; model.search()
        await wait("expansion search did not finish") { !model.busy }
        let page = model.searchPage!
        precondition(page.hits.count == 2 && page.seen == 2 && !page.caseSensitive)
        let utf8 = try await model.openHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        let utf16 = try await model.openHit(page.hits[1], from: page, readerTransport: f.readerTransport())
        precondition(utf8.match?.start == 0 && utf8.match?.end == 2 && utf8.match?.originalHex == "c4b0")
        precondition(utf16.match?.start == 2 && utf16.match?.end == 4 && utf16.match?.originalHex == "3001")
        precondition(utf16.reader.page?.identity.encoding == "utf16le")
        model.searchInput = "\u{307}"; model.search()
        await wait("combining expansion query did not finish") { !model.busy }
        let combining = model.searchPage!
        let scalar = try await model.openHit(combining.hits[0], from: combining, readerTransport: f.readerTransport())
        precondition(scalar.match?.originalHex == "c4b0", "an expansion narrowed the original scalar witness")
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch && scalar.canUseMatch)
        utf8.reader.close(); utf16.reader.close(); scalar.reader.close(); model.close()
    }

    @MainActor private static func canceledLowercaseSearchRecoversItsSubmittedPolicy() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        f.blockNextSearch(); model.searchCaseSensitive = false; model.searchInput = "ANA"; model.search()
        await wait("lowercase query did not enter the worker") { f.entered.wait(timeout: .now()) == .success }
        model.searchCaseSensitive = true; model.cancel(); f.resume.signal()
        await wait("canceled lowercase query did not reconcile") { !model.busy }
        precondition(model.queryGeneration == 2 && model.searchPage?.caseSensitive == false)
        precondition(!model.searchIsCurrent && model.relationshipGeneration == 1)
        precondition(f.calls.filter { $0 == "search:40:2:ANA" }.count == 1)
        let accepted = model.searchPage!
        await refused("canceled reply inherited the edited matching policy") {
            _ = try await model.openHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        }
        model.searchCaseSensitive = false
        precondition(model.searchIsCurrent)
        model.close()
    }

    @MainActor private static func forgedLowercaseActivationPoliciesRetireDestinations() async {
        for fault in ["hit-case", "hit-mode", "hit-text", "hit-text-missing", "hit-policy-missing"] {
            let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
            model.searchCaseSensitive = false; model.searchInput = "ANA"; model.search()
            await wait("lowercase fault fixture did not search") { !model.busy }
            let page = model.searchPage!
            f.corruptNext(fault)
            await refused("forged lowercase activation published a reader: \(fault)") {
                _ = try await model.openHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            }
            await wait("forged lowercase destination did not retire") { f.calls.contains("reader-close:100") }
            precondition(f.calls.filter { $0 == "handoff:100" }.count == 1 && !f.calls.contains("LIVE-OPEN"))
            precondition(model.queryGeneration == 2 && model.searchPage?.caseSensitive == false)
            model.close()
        }
    }

    private static func countedTotalsRemainIndependentOfStoredRows() throws {
        let f = SavedRepositoryFixture(searchVectors: true)
        var literal = f.searchPage(40, generation: 1, countAllMatches: true)
        literal["captured_members"] = "5"; literal["unavailable_files"] = "0"
        literal["search_complete"] = true; literal["matches_seen_exact"] = true
        literal["max_matches"] = "1"; literal["retained_hits"] = "1"
        literal["matches_seen"] = "12000"; literal["matching_files"] = "2"
        literal["retained_matching_files"] = "1"; literal["truncated"] = true
        literal["member_bytes_read"] = "60000"; literal["scanned_bytes"] = "60000"
        literal["hits"] = [f.hitObject(1)]
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(literal).utf8))
        func decodeLiteral(_ object: [String: Any]) throws -> AtlasSavedSearchPage {
            try AtlasSavedSearchPage.decode(f.encode(object), identity: identity, generation: 1,
                needle: "ana", start: 0, limit: 64, countAllMatches: true)
        }
        let all = try decodeLiteral(literal)
        precondition(all.complete && all.truncated && all.counting.exact && all.seen == 12000)
        precondition(all.retained == 1 && all.counting.matchingFiles == 2 && all.counting.retainedMatchingFiles == 1)
        precondition(all.counting.summary(seen: all.seen, retained: all.retained).contains("12000 matches"))
        var zero = literal
        zero["max_matches"] = "0"; zero["retained_hits"] = "0"
        zero["retained_matching_files"] = "0"; zero["hits"] = [[String: Any]]()
        let countOnly = try decodeLiteral(zero)
        precondition(countOnly.complete && countOnly.hits.isEmpty && countOnly.seen == 12000 && countOnly.truncated)
        precondition(countOnly.window.hasMore && countOnly.window.next == nil,
            "Legacy count-only metadata invented a nonprogressing result window")
        for offset in [UInt64(0), 7000] {
            var countedWindow = zero
            countedWindow["result_offset"] = String(offset); countedWindow["skipped_matches"] = String(offset)
            countedWindow["has_more_matches"] = true; countedWindow["next_match_offset"] = NSNull()
            let accepted = try decodeLiteral(countedWindow)
            precondition(accepted.counting.exact && accepted.seen == 12000 && accepted.window.offset == offset
                && accepted.window.hasMore && accepted.window.next == nil)
            countedWindow["next_match_offset"] = String(offset)
            rejected("literal count-only evidence authorized an unchanged cursor") { _ = try decodeLiteral(countedWindow) }
            countedWindow["next_match_offset"] = String(offset + 1)
            rejected("literal count-only evidence invented a row to advance") { _ = try decodeLiteral(countedWindow) }
        }
        for field in ["count_all_matches", "matches_seen_exact", "max_matches", "matching_files", "retained_matching_files"] {
            var bad = literal; bad.removeValue(forKey: field)
            rejected("counted literal accepted missing \(field)") { _ = try decodeLiteral(bad) }
        }
        for (field, value) in [("count_all_matches", false as Any), ("matches_seen_exact", false as Any),
            ("matching_files", "0" as Any), ("retained_matching_files", "0" as Any),
            ("max_matches", "4096" as Any), ("matches_seen", "60001" as Any)] {
            var bad = literal; bad[field] = value
            rejected("counted literal accepted inconsistent \(field)") { _ = try decodeLiteral(bad) }
        }

        var expression = f.expressionPage(40, generation: 1, query: "ana path:raw", countAllMatches: true)
        expression["max_hits"] = "1"; expression["retained_hits"] = "1"
        expression["matches_seen"] = "12000"; expression["truncated"] = true
        expression["hits"] = [f.hitObject(1)]
        expression["member_bytes_read"] = "60000"; expression["loaded_bytes"] = "60000"
        expression["scanned_bytes"] = "60000"
        let expressionIdentity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(expression).utf8))
        func decodeExpression(_ object: [String: Any]) throws -> AtlasSavedExpressionPage {
            try AtlasSavedExpressionPage.decode(f.encode(object), identity: expressionIdentity, generation: 1,
                expression: "ana path:raw", start: 0, limit: 64, countAllMatches: true)
        }
        let complete = try decodeExpression(expression)
        precondition(complete.complete && complete.state == "complete" && complete.truncated && complete.seen == 12000)
        var partial = expression
        partial["state"] = "work-limit"; partial["complete"] = false; partial["matches_seen_exact"] = false
        let limited = try decodeExpression(partial)
        precondition(!limited.counting.exact && limited.counting.summary(seen: limited.seen, retained: limited.retained).contains("At least"))
        var expressionZero = expression
        expressionZero["max_hits"] = "0"; expressionZero["retained_hits"] = "0"
        expressionZero["retained_matching_files"] = "0"; expressionZero["hits"] = [[String: Any]]()
        let noRows = try decodeExpression(expressionZero)
        precondition(noRows.complete && noRows.seen == 12000 && noRows.hits.isEmpty)
        precondition(noRows.window.hasMore && noRows.window.next == nil)
        expressionZero["result_offset"] = "7000"; expressionZero["skipped_matches"] = "7000"
        expressionZero["has_more_matches"] = true; expressionZero["next_match_offset"] = NSNull()
        let countedTail = try decodeExpression(expressionZero)
        precondition(countedTail.complete && countedTail.window.hasMore && countedTail.window.next == nil)
        expressionZero["state"] = "work-limit"; expressionZero["complete"] = false
        expressionZero["matches_seen_exact"] = false
        let partialTail = try decodeExpression(expressionZero)
        precondition(!partialTail.counting.exact && partialTail.seen == 12000 && partialTail.window.next == nil)
        expressionZero["next_match_offset"] = "7000"
        rejected("expression count-only evidence authorized an unchanged cursor") { _ = try decodeExpression(expressionZero) }
        for field in ["count_all_matches", "matching_files", "retained_matching_files"] {
            var bad = expression; bad.removeValue(forKey: field)
            rejected("counted expression accepted missing \(field)") { _ = try decodeExpression(bad) }
        }
        var stoppedAtRows = expression; stoppedAtRows["state"] = "truncated"
        stoppedAtRows["complete"] = false; stoppedAtRows["matches_seen_exact"] = false
        rejected("count-all expression stopped at its retained-row limit") { _ = try decodeExpression(stoppedAtRows) }
    }


    private static func laterWindowsValidateOffsetsCountsAndContinuations() throws {
        let f = SavedRepositoryFixture(searchVectors: true, headingVectors: true)
        func window(_ input: [String: Any], offset: UInt64, skipped: UInt64,
            seen: UInt64, more: Bool, next: UInt64?) -> [String: Any] {
            var out = input
            out["result_offset"] = String(offset); out["skipped_matches"] = String(skipped)
            out["matches_seen"] = String(seen); out["has_more_matches"] = more
            out["next_match_offset"] = next.map(String.init) as Any? ?? NSNull()
            return out
        }
        var literal = f.searchPage(40, generation: 1, countAllMatches: true)
        literal["captured_members"] = "5"; literal["unavailable_files"] = "0"
        literal["search_complete"] = true; literal["matches_seen_exact"] = true
        literal["truncated"] = true; literal["member_bytes_read"] = "60000"; literal["scanned_bytes"] = "60000"
        literal = window(literal, offset: 4096, skipped: 4096, seen: 4100, more: false, next: nil)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(literal).utf8))
        func decode(_ object: [String: Any], offset: UInt64 = 4096) throws -> AtlasSavedSearchPage {
            try AtlasSavedSearchPage.decode(f.encode(object), identity: identity, generation: 1,
                needle: "ana", start: 0, limit: 64, resultOffset: offset)
        }
        let tail = try decode(literal)
        precondition(tail.complete && tail.truncated && tail.retained == 4 && tail.seen == 4100)
        precondition(!tail.window.hasMore && tail.window.next == nil && tail.window.earlier == 0)
        precondition(tail.counting.summary(seen: tail.seen, retained: tail.retained,
            skipped: tail.window.skipped).contains("after 4096"))
        var bounded = literal; bounded["count_all_matches"] = false
        let boundedTail = try decode(bounded)
        precondition(boundedTail.complete, "exact last bounded window was mistaken for truncation")
        rejected("response rebound a requested result offset") { _ = try decode(literal, offset: 0) }
        for field in ["result_offset", "skipped_matches", "has_more_matches", "next_match_offset"] {
            var bad = literal; bad.removeValue(forKey: field)
            rejected("partial window receipt accepted missing \(field)") { _ = try decode(bad) }
        }
        for (field, value) in [("result_offset", "4095" as Any), ("skipped_matches", "4095" as Any),
            ("has_more_matches", true as Any), ("next_match_offset", "4100" as Any),
            ("result_offset", "04096" as Any)] {
            var bad = literal; bad[field] = value
            rejected("inconsistent window receipt accepted \(field)") { _ = try decode(bad) }
        }
        var empty = window(literal, offset: UInt64.max, skipped: 4100, seen: 4100, more: false, next: nil)
        empty["retained_hits"] = "0"; empty["retained_matching_files"] = "0"; empty["hits"] = [[String: Any]]()
        let beyond = try decode(empty, offset: UInt64.max)
        precondition(beyond.hits.isEmpty && beyond.window.skipped == 4100 && beyond.complete)
        var legacy = f.searchPage(40, generation: 1, countAllMatches: true)
        legacy["captured_members"] = "5"; legacy["unavailable_files"] = "0"
        legacy["search_complete"] = true; legacy["matches_seen_exact"] = true
        var zeroBounded = window(legacy, offset: 0, skipped: 0, seen: 0, more: false, next: nil)
        zeroBounded["count_all_matches"] = false; zeroBounded["max_matches"] = "0"
        zeroBounded["retained_hits"] = "0"; zeroBounded["matching_files"] = "0"
        zeroBounded["retained_matching_files"] = "0"; zeroBounded["hits"] = [[String: Any]]()
        rejected("unsupported noncounting zero-cap literal receipt was accepted") { _ = try decode(zeroBounded, offset: 0) }
        zeroBounded["truncated"] = true; zeroBounded["search_complete"] = false
        zeroBounded["matches_seen_exact"] = false
        rejected("core no-scan zero-cap result crossed the saved-host boundary") { _ = try decode(zeroBounded, offset: 0) }
        let first = try AtlasSavedSearchPage.decode(f.encode(legacy), identity: identity, generation: 1,
            needle: "ana", start: 0, limit: 64)
        precondition(first.window.offset == 0 && first.window.skipped == 0 && !first.window.hasMore)
        rejected("legacy first-window receipt satisfied an explicit window request") { _ = try decode(legacy, offset: 0) }
        precondition(!first.hasSameSummary(as: tail))

        var expression = f.expressionPage(40, generation: 1, query: "ana path:raw", countAllMatches: true)
        expression["member_bytes_read"] = "60000"; expression["loaded_bytes"] = "60000"
        expression["scanned_bytes"] = "60000"; expression["truncated"] = true
        expression = window(expression, offset: 4096, skipped: 4096, seen: 4098, more: false, next: nil)
        let expressionIdentity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(expression).utf8))
        let expressionTail = try AtlasSavedExpressionPage.decode(f.encode(expression), identity: expressionIdentity,
            generation: 1, expression: "ana path:raw", start: 0, limit: 64, resultOffset: 4096)
        precondition(expressionTail.complete && expressionTail.retained == 2 && !expressionTail.window.hasMore)
        expression["count_all_matches"] = false
        let boundedExpression = try AtlasSavedExpressionPage.decode(f.encode(expression), identity: expressionIdentity,
            generation: 1, expression: "ana path:raw", start: 0, limit: 64, resultOffset: 4096)
        precondition(boundedExpression.complete && boundedExpression.truncated)
        var workLimited = window(expression, offset: 4096, skipped: 100, seen: 100, more: false, next: nil)
        workLimited["state"] = "work-limit"; workLimited["complete"] = false; workLimited["matches_seen_exact"] = false
        workLimited["retained_hits"] = "0"; workLimited["retained_matching_files"] = "0"
        workLimited["hits"] = [[String: Any]]()
        let partial = try AtlasSavedExpressionPage.decode(f.encode(workLimited), identity: expressionIdentity,
            generation: 1, expression: "ana path:raw", start: 0, limit: 64, resultOffset: 4096)
        precondition(!partial.complete && partial.window.skipped == 100 && !partial.window.hasMore)

        let structural = window(f.structurePage(40, generation: 1, mode: .occurrences,
            nameMode: .exact, needle: f.occurrenceNeedle), offset: 4096, skipped: 4096, seen: 4098, more: false, next: nil)
        let structureIdentity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(structural).utf8))
        let structureTail = try AtlasSavedStructurePage.decode(f.encode(structural), identity: structureIdentity,
            generation: 1, mode: .occurrences, nameMode: .exact, needle: f.occurrenceNeedle,
            start: 0, limit: 64, resultOffset: 4096)
        precondition(!structureTail.truncated && structureTail.seen == 4098 && structureTail.window.skipped == 4096)
        var omitted = window(structural, offset: 4096, skipped: 4096, seen: 4102, more: true, next: 4101)
        omitted["max_hits"] = "2"; omitted["metadata_omitted"] = "3"; omitted["state"] = "truncated"; omitted["truncated"] = true
        let omittedTail = try AtlasSavedStructurePage.decode(f.encode(omitted), identity: structureIdentity,
            generation: 1, mode: .occurrences, nameMode: .exact, needle: f.occurrenceNeedle,
            start: 0, limit: 64, resultOffset: 4096)
        precondition(omittedTail.window.next == 4101, "omitted qualified candidates did not advance the continuation")
        omitted["next_match_offset"] = "4098"
        rejected("structural metadata omission rebound the next match offset") {
            _ = try AtlasSavedStructurePage.decode(f.encode(omitted), identity: structureIdentity,
                generation: 1, mode: .occurrences, nameMode: .exact, needle: f.occurrenceNeedle,
                start: 0, limit: 64, resultOffset: 4096)
        }
    }

    @MainActor private static func countedPoliciesStayFrozenAcrossPagingAndReaders() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let accepted = model.searchPage!
        precondition(model.countAllMatches && accepted.counting.all)
        let reader = try await model.openHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        model.countAllMatches = false
        precondition(!model.searchIsCurrent && reader.canUseMatch)
        await refused("edited count policy authorized an old result") {
            _ = try await model.openHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        }
        model.countAllMatches = true; f.corruptNext("count-policy")
        model.loadSearchResults(start: 2, from: accepted)
        await wait("changed count policy did not drain") { !model.busy }
        precondition(model.searchPage?.start == 0 && model.searchPage?.counting.all == true)
        model.countAllMatches = false; model.search()
        await wait("bounded legacy search did not complete") { !model.busy }
        precondition(model.searchPage?.counting.all == false && model.searchIsCurrent)
        model.searchMode = .expression; model.searchInput = "ana path:raw"; model.countAllMatches = true; model.search()
        await wait("counted expression did not complete") { !model.busy }
        let expression = model.expressionPage!
        precondition(expression.counting.all && expression.complete)
        model.countAllMatches = false
        await refused("edited expression count policy authorized an old result") {
            _ = try await model.openExpressionHit(expression.hits[0], from: expression, readerTransport: f.readerTransport())
        }
        model.countAllMatches = true; f.corruptNext("expression-count-policy")
        model.loadExpressionResults(start: 1, from: expression)
        await wait("changed expression policy did not drain") { !model.busy }
        precondition(model.expressionPage?.start == 0 && model.expressionPage?.counting.all == true)
        model.closeArchive()
        precondition(reader.canUseMatch)
        _ = try await reader.withMatchReader { $0 }
        reader.reader.close(); model.close()
    }

    private static func indexReceiptsRequireArchiveCoverageAndTrustedPin() throws {
        let f = SavedRepositoryFixture(searchVectors: true), pin = String(repeating: "a", count: 64)
        let identity = try AtlasSavedInfo.decode(f.encode(f.info(40)), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true).identity
        let index = try AtlasSavedIndex.decodeAttach(f.encode(f.indexAttachment(40, generation: UInt64.max, pin: pin)),
            identity: identity, generation: UInt64.max, pin: pin)
        precondition(index.indexed == 3 && index.uncovered == 1 && index.unavailable == 1)
        precondition(index.pageBytes == 0 && index.cacheCapacity == 65_536)
        for field in ["owner", "archive_digest", "index_generation", "index_pin", "last_index_attempt", "index_members",
                      "index_indexed_files", "index_uncovered_files", "index_unavailable_files", "index_pin_scope",
                      "index_kind", "index_body_verified_on_open", "index_file_bytes", "index_manifest_bytes_read",
                      "index_page_bytes_read", "index_cache_capacity_bytes"] {
            var bad = f.indexAttachment(40, generation: 1, pin: pin)
            switch field {
            case "owner": bad[field] = "41"
            case "archive_digest", "index_pin": bad[field] = String(repeating: "b", count: 64)
            case "index_generation", "last_index_attempt": bad[field] = "2"
            case "index_members": bad[field] = "6"
            case "index_indexed_files": bad[field] = "4"
            case "index_uncovered_files", "index_unavailable_files": bad[field] = "0"
            case "index_body_verified_on_open": bad[field] = true
            case "index_file_bytes": bad[field] = "25165825"
            case "index_manifest_bytes_read": bad[field] = "4194337"
            case "index_page_bytes_read": bad[field] = "8"
            default: bad.removeValue(forKey: field)
            }
            rejected("forged attached index accepted: \(field)") {
                _ = try AtlasSavedIndex.decodeAttach(f.encode(bad), identity: identity, generation: 1, pin: pin)
            }
        }
        var info = f.info(40, index: 1, pin: pin, indexAttempt: 2)
        let accepted = try AtlasSavedInfo.decode(f.encode(info), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8), identity: identity)
        precondition(accepted.index?.generation == 1 && accepted.lastIndexAttempt == 2)
        let failedPage = try AtlasSavedInfo.decode(f.encode(f.info(40, index: 1, pin: pin,
            indexAttempt: 2, indexPageBytes: 16)), handle: 40, expectedPath: Array("/saved/repository.fcbs".utf8))
        precondition(failedPage.index?.pageBytes == 16 && failedPage.index?.pageLoads == 0)
        info["accepted_index_generation"] = NSNull()
        rejected("detached info retained contradictory index metadata") {
            _ = try AtlasSavedInfo.decode(f.encode(info), handle: 40, expectedPath: Array("/saved/repository.fcbs".utf8))
        }
        info = f.info(40, index: 2, pin: pin, indexAttempt: 1)
        rejected("accepted generation exceeded the attempted generation") {
            _ = try AtlasSavedInfo.decode(f.encode(info), handle: 40, expectedPath: Array("/saved/repository.fcbs".utf8))
        }
        var detach = f.header(40, "index-detach")
        detach["accepted_index_generation"] = NSNull(); detach["last_index_attempt"] = "3"
        try AtlasSavedIndex.decodeDetach(f.encode(detach), identity: identity, generation: 3)
        rejected("detach receipt rebound to another attempt") {
            try AtlasSavedIndex.decodeDetach(f.encode(detach), identity: identity, generation: 4)
        }
        var direct = f.searchPage(40, generation: 1)
        direct["index_eliminated_files"] = "1"
        rejected("direct scan claimed an index elimination") {
            _ = try AtlasSavedSearchPage.decode(f.encode(direct), identity: identity, generation: 1,
                needle: "ana", start: 0, limit: 64)
        }
    }

    private final class FileGrant {}
    @MainActor private static func indexAttachmentPreservesQueriesAndRetainsGrants() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let direct = model.searchPage!, pin = String(repeating: "a", count: 64)
        var grant: FileGrant? = FileGrant(); weak var held = grant
        model.attachIndex(path: "/saved/index.fcbd", pin: pin, accessLease: grant); grant = nil
        await wait("index did not attach") { !model.busy }
        precondition(model.index?.generation == 1 && model.indexPath == "/saved/index.fcbd" && held != nil)
        precondition(model.queryGeneration == direct.generation && model.relationshipGeneration == 1)
        model.loadSearchResults(start: 0, from: direct)
        await wait("pre-index results did not paginate") { !model.busy }
        precondition(model.searchPage?.indexGeneration == nil)
        model.search()
        await wait("indexed search did not finish") { !model.busy }
        let indexed = model.searchPage!
        precondition(indexed.indexGeneration == 1 && indexed.indexPin == pin && indexed.indexEliminatedFiles == 1)
        precondition(indexed.fallbackFiles == 2 && indexed.postingEntriesVisited == 3)
        f.corruptNext("index-query-pin"); model.loadSearchResults(start: 0, from: indexed)
        await wait("forged query page did not finish") { !model.busy }
        precondition(model.searchPage?.indexPin == pin, "pagination rebound a query to another index")
        var refused: FileGrant? = FileGrant(); weak var discarded = refused
        f.corruptNext("index-refused")
        model.attachIndex(path: "/saved/wrong.fcbd", pin: pin, accessLease: refused); refused = nil
        await wait("refused replacement did not finish") { !model.busy }
        precondition(model.index?.generation == 1 && model.info?.lastIndexAttempt == 2 && held != nil)
        await wait("refused replacement kept its unused grant") { discarded == nil }
        var replacement: FileGrant? = FileGrant(); weak var retained = replacement
        let nextPin = String(repeating: "b", count: 64)
        f.corruptNext("index-lost")
        model.attachIndex(path: "/saved/new.fcbd", pin: nextPin, accessLease: replacement); replacement = nil
        await wait("lost attach reply did not reconcile") { !model.busy }
        precondition(model.index?.generation == 3 && model.index?.pin == nextPin && retained != nil)
        await wait("replaced index grant was retained") { held == nil }
        precondition(f.calls.filter { $0.hasPrefix("index-attach:") }.count == 3, "attachment replayed a pathname")
        f.corruptNext("index-detach-lost"); model.detachIndex()
        await wait("lost detach reply did not reconcile") { !model.busy }
        precondition(model.index == nil && model.info?.lastIndexAttempt == 4 && model.indexStateKnown)
        await wait("detached index grant did not retire") { retained == nil }
        model.loadSearchResults(start: 0, from: indexed)
        await wait("detached-index query page did not survive") { !model.busy }
        precondition(model.searchPage?.indexGeneration == 1 && model.searchPage?.indexPin == pin)
        let capture = try await model.openHit(indexed.hits[0], from: model.searchPage!, readerTransport: f.readerTransport())
        precondition(capture.match?.start == 203, "detaching the index changed exact captured match navigation")
        model.close(); capture.reader.close()
    }

    @MainActor private static func unknownIndexStateRetainsBothGrantsUntilReconciled() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let pin = String(repeating: "a", count: 64)
        var first: FileGrant? = FileGrant(); weak var previous = first
        model.attachIndex(path: "/saved/first.fcbd", pin: pin, accessLease: first); first = nil
        await wait("initial index did not attach") { !model.busy }
        var second: FileGrant? = FileGrant(); weak var candidate = second
        f.corruptNext("index-unknown")
        model.attachIndex(path: "/saved/second.fcbd", pin: String(repeating: "b", count: 64), accessLease: second); second = nil
        await wait("unknown attachment did not finish") { !model.busy }
        precondition(!model.indexStateKnown && !model.canChangeIndex && !model.canSearch)
        precondition(previous != nil && candidate != nil, "unconfirmed acceptance released an index grant")
        let attempts = f.calls.filter { $0.hasPrefix("index-attach:") }.count
        model.attachIndex(path: "/saved/third.fcbd", pin: pin, accessLease: nil); model.search()
        precondition(!model.busy && f.calls.filter { $0.hasPrefix("index-attach:") }.count == attempts)
        model.reloadIndex()
        await wait("index status did not recover") { !model.busy }
        precondition(model.indexStateKnown && model.index?.generation == 2 && candidate != nil)
        await wait("old grant survived accepted replacement") { previous == nil }
        f.corruptNext("index-unknown"); model.detachIndex()
        await wait("unknown detach did not finish") { !model.busy }
        precondition(!model.indexStateKnown && candidate != nil)
        model.reloadIndex()
        await wait("detached status did not recover") { !model.busy }
        precondition(model.indexStateKnown && model.index == nil)
        await wait("detached grant survived reconciliation") { candidate == nil }
        model.close()
    }

    @MainActor private static func canceledAndClosedIndexAttachmentsDrainBeforeRelease() async {
        for closing in [false, true] {
            let f = SavedRepositoryFixture(), model = AtlasSavedRepositoryModel(transport: f.savedTransport)
            var source: FileGrant? = FileGrant(); weak var archiveGrant = source
            model.open(path: "/saved/repository.fcbs", accessLease: source); source = nil
            await wait("archive grant fixture did not open") { !model.busy }
            var selected: FileGrant? = FileGrant(); weak var indexGrant = selected
            f.blockNextIndex()
            model.attachIndex(path: "/saved/pending.fcbd", pin: String(repeating: "a", count: 64), accessLease: selected)
            selected = nil
            await wait("index call did not enter worker") { f.entered.wait(timeout: .now()) == .success }
            if closing { model.close() } else { model.cancel() }
            precondition(archiveGrant != nil && indexGrant != nil && !f.calls.contains("saved-close:40"))
            f.resume.signal()
            await wait("entered index work did not drain") { !model.busy }
            if !closing {
                precondition(model.indexStateKnown && model.index?.generation == 1 && indexGrant != nil,
                    "cancel after acceptance dropped the accepted index grant")
                model.close()
            }
            await wait("saved resources did not retire together") {
                f.calls.contains("saved-close:40") && archiveGrant == nil && indexGrant == nil
            }
        }
    }

    @MainActor private static func damagedIndexKeepsAcceptedResultsAndCanDetach() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        model.attachIndex(path: "/saved/damaged.fcbd", pin: String(repeating: "a", count: 64), accessLease: nil)
        await wait("damage fixture index did not attach") { !model.busy }
        f.corruptNext("index-page-failed"); model.search()
        await wait("failed page verification did not reconcile") { !model.busy }
        precondition(model.indexStateKnown && model.queryGeneration == 1)
        precondition(model.index?.pageBytes == 16 && model.index?.pageLoads == 0 && model.canChangeIndex)
        model.detachIndex()
        await wait("damaged index could not be detached") { !model.busy }
        precondition(model.index == nil && model.queryGeneration == 1)
        model.close()
    }

    private static func exactPageAndPartialCoverageContracts() throws {
        let f = SavedRepositoryFixture(searchVectors: true)
        let info = try AtlasSavedInfo.decode(f.encode(f.info(40)), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
        let page = try AtlasSavedSearchPage.decode(f.encode(f.searchPage(40, generation: 1, searching: true)),
            identity: info.identity, generation: 1, needle: "ana", start: 0, limit: 64, searching: true)
        precondition(!page.complete && !page.truncated && page.unavailable == 1 && page.unsupported == 0)
        precondition(page.retained == 4 && page.seen == 4 && page.indexGeneration == nil && page.indexPin == nil)
        precondition(page.hits.map(\.start) == [203, 205, 406, 410])
        precondition(page.hits.map(\.end) == [206, 208, 412, 416])
        precondition(page.hits[0].path.bytes == f.rawPath)
        precondition(page.hits[0].end - page.hits[0].start == 3)
        precondition(page.hits[2].end - page.hits[2].start == 6, "UTF-16 width was equated with the UTF-8 needle")
        let second = try AtlasSavedSearchPage.decode(f.encode(f.searchPage(40, generation: 1, start: 2, limit: 1)),
            identity: info.identity, generation: 1, needle: "ana", start: 2, limit: 1)
        precondition(second.hits.map(\.id) == [3] && second.next == 3)
        let empty = try AtlasSavedSearchPage.decode(f.encode(f.searchPage(40, generation: 1, start: 4)),
            identity: info.identity, generation: 1, needle: "ana", start: 4, limit: 64)
        precondition(empty.hits.isEmpty && empty.next == nil && !empty.complete)

        var truncated = f.searchPage(40, generation: 1)
        truncated["hits"] = Array((truncated["hits"] as! [[String: Any]]).prefix(2))
        truncated["retained_hits"] = "2"; truncated["matches_seen"] = "3"; truncated["truncated"] = true
        let partial = try AtlasSavedSearchPage.decode(f.encode(truncated), identity: info.identity,
            generation: 1, needle: "ana", start: 0, limit: 64)
        precondition(partial.truncated && !partial.complete && partial.seen == 3 && partial.hits.count == 2)

        for field in ["owner", "query_generation", "mode", "search_complete", "matches_seen",
                      "unavailable_files", "scanned_bytes", "retained_source_payload_bytes",
                      "index_generation", "index_pin", "next_offset"] {
            var bad = f.searchPage(40, generation: 1)
            switch field {
            case "owner": bad[field] = "41"
            case "query_generation": bad[field] = "2"
            case "mode": bad[field] = "raw-byte-substring"
            case "search_complete": bad[field] = true
            case "matches_seen": bad[field] = "5"
            case "unavailable_files": bad[field] = "0"
            case "scanned_bytes": bad[field] = "67108865"
            case "retained_source_payload_bytes": bad[field] = "1"
            default: bad.removeValue(forKey: field)
            }
            rejected("forged query page accepted: \(field)") {
                _ = try AtlasSavedSearchPage.decode(f.encode(bad), identity: info.identity,
                    generation: 1, needle: "ana", start: 0, limit: 64)
            }
        }
        var equivalent = f.searchPage(40, generation: 1)
        equivalent["needle"] = "e\u{301}"
        rejected("canonically equivalent query bytes rebound an accepted search") {
            _ = try AtlasSavedSearchPage.decode(f.encode(equivalent), identity: info.identity,
                generation: 1, needle: "é", start: 0, limit: 64)
        }
        var wrongOrder = f.searchPage(40, generation: 1)
        var rows = wrongOrder["hits"] as! [[String: Any]]
        rows[1]["original_range"] = ["start": "203", "end": "206"]
        wrongOrder["hits"] = rows
        rejected("a duplicate source occurrence was accepted under another result ID") {
            _ = try AtlasSavedSearchPage.decode(f.encode(wrongOrder), identity: info.identity,
                generation: 1, needle: "ana", start: 0, limit: 64)
        }
        for field in ["file_id", "source_revision", "original_range", "hit_id"] {
            var bad = f.hitObject(1)
            switch field {
            case "original_range": bad[field] = ["start": "9", "end": "8"]
            case "hit_id": bad[field] = 1
            default: bad[field] = "9"
            }
            rejected("forged hit identity or original range accepted: \(field)") {
                _ = try JSONDecoder().decode(AtlasSavedHit.self, from: Data(f.encode(bad).utf8))
            }
        }
        precondition(AtlasSavedSearchWire.validNeedle(" \n") && AtlasSavedSearchWire.validNeedle("\u{feff}"))
        for needle in ["", "a\0b", String(repeating: "é", count: 513)] {
            precondition(!AtlasSavedSearchWire.validNeedle(needle))
        }
        var clear = f.header(40, "clear-results")
        clear["accepted_query_generation"] = NSNull(); clear["retained_hits"] = "0"
        try AtlasSavedSearchPage.decodeClear(f.encode(clear), identity: info.identity)
        clear.removeValue(forKey: "accepted_query_generation")
        rejected("missing accepted-generation field became a successful clear") {
            try AtlasSavedSearchPage.decodeClear(f.encode(clear), identity: info.identity)
        }
    }

    @MainActor private static func exactUTF8AndUTF16HandoffsKeepOriginalMatches() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let page = model.searchPage!, links = model.relationships!
        let utf8 = try await model.openHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        guard let first = utf8.match else { preconditionFailure("UTF-8 hit lost its exact match receipt") }
        precondition(first.start == 203 && first.end == 206 && first.originalHex == "616e61")
        precondition(utf8.reader.page?.start == 71 && utf8.reader.page?.identity.pathBytes == f.rawPath)
        precondition(utf8.reader.page?.selection == nil && utf8.canUseMatch && !utf8.reader.canRefresh)
        let utf16 = try await model.openHit(page.hits[3], from: page, readerTransport: f.readerTransport())
        guard let second = utf16.match else { preconditionFailure("UTF-16 hit lost its exact original-byte match") }
        precondition(second.start == 410 && second.end == 416 && second.originalHex == "61006e006100")
        precondition(utf16.reader.page?.start == 278 && utf16.reader.page?.identity.encoding == "utf16le")
        precondition(utf16.reader.page?.originalHex == f.hex(f.searchUTF16[278...]))
        precondition(model.relationshipGeneration == links.generation && model.queryGeneration == page.generation)
        let borrowed = try await utf16.withMatchReader { $0 }
        precondition(borrowed == second.identity.owner)

        // This selected FEFF is inside UTF-16BE content. Treating its two
        // witness bytes as a separately BOM-prefixed document would erase it.
        model.searchInput = "\u{feff}"; model.search()
        await wait("in-content BOM search did not finish") { !model.busy }
        let bomPage = model.searchPage!
        let bom = try await model.openHit(bomPage.hits[0], from: bomPage, readerTransport: f.readerTransport())
        precondition(bom.match?.start == 4 && bom.match?.end == 6 && bom.match?.originalHex == "feff")
        precondition(bom.reader.page?.identity.encoding == "utf16be" && bom.canUseMatch)
        precondition(bom.reader.page?.start == 2 && bom.reader.page?.boundariesAdjusted == true)
        precondition(bom.reader.page?.originalHex == "0061feff0062")
        precondition(model.relationshipGeneration == 1 && model.queryGeneration == 2)
        model.closeArchive()
        precondition(model.info == nil && utf16.canUseMatch && utf8.canUseMatch)
        let independent = try await utf16.withMatchReader { $0 }
        precondition(independent == second.identity.owner)
        utf16.reader.offsetInput = "406"; utf16.reader.goToByte()
        await wait("retained UTF-16 reader did not navigate after archive close") { !utf16.reader.busy }
        precondition(utf16.reader.page?.originalHex == f.hex(f.searchUTF16[406...]))
        precondition(utf16.canUseMatch, "viewport movement replaced the original source identity")
        precondition(!f.calls.contains("LIVE-OPEN"))
        utf8.reader.close(); utf16.reader.close(); bom.reader.close()
        precondition(!utf16.canUseMatch)
        await refused("a closed reader still lent a saved-match capability") { _ = try await utf16.withMatchReader { $0 } }
        model.close()
    }

    @MainActor private static func frozenArchiveQueryPageAndEditorRejectStaleHits() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let old = model.searchPage!
        model.searchInput = "another query"
        await refused("edited query text left an old hit actionable") {
            _ = try await model.openHit(old.hits[0], from: old, readerTransport: f.readerTransport())
        }
        model.searchInput = "ana"; model.search()
        await wait("replacement query did not finish") { !model.busy }
        await refused("old query generation rebound through equal occurrences") {
            _ = try await model.openHit(old.hits[0], from: old, readerTransport: f.readerTransport())
        }
        let current = model.searchPage!
        model.loadSearchResults(start: 2, from: current)
        await wait("result pagination did not finish") { !model.busy }
        precondition(model.searchPage?.start == 2 && model.searchPage?.hits.map(\.id) == [3, 4])
        await refused("an old page row bypassed current result-page admission") {
            _ = try await model.openHit(current.hits[0], from: current, readerTransport: f.readerTransport())
        }
        let last = model.searchPage!
        await refused("foreign reader registry accepted a saved hit") {
            _ = try await model.openHit(last.hits[0], from: last, readerTransport: f.readerTransport(domain: UUID()))
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") || $0.hasPrefix("handoff:") }))
        model.open(path: "/saved/equal-archive.fcbs", accessLease: nil)
        await wait("archive replacement did not finish") { !model.busy }
        model.searchInput = "ana"; model.search()
        await wait("replacement archive query did not finish") { !model.busy }
        precondition(model.queryGeneration == 1 && model.info?.identity.owner == 41)
        precondition(model.info?.identity.digest == old.identity.digest)
        await refused("old archive row rebound into equal bytes, query, member and range") {
            _ = try await model.openHit(old.hits[0], from: old, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") || $0.hasPrefix("handoff:") }))
        model.close()
    }

    @MainActor private static func failedAndLostRepliesReconcileWithoutRepeatingSearch() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let old = model.searchPage!, links = model.relationships!
        f.corruptNext("search"); model.search()
        await wait("refused query did not reconcile") { !model.busy }
        precondition(model.queryGeneration == old.generation && model.searchPage?.hits.map(\.id) == old.hits.map(\.id))
        precondition(model.relationshipGeneration == links.generation)
        f.corruptNext("search-lost"); model.search()
        await wait("lost accepted search reply did not recover") { !model.busy }
        precondition(model.queryGeneration == 3 && model.searchPage?.generation == 3)
        precondition(f.calls.filter { $0 == "search:40:3:ana" }.count == 1)
        precondition(f.calls.contains("results:40:3:0"))
        let accepted = model.searchPage!
        f.corruptNext("results"); model.loadSearchResults(start: 2, from: accepted)
        await wait("failed result page did not finish") { !model.busy }
        precondition(model.searchPage?.start == 0 && model.queryGeneration == 3)
        model.prepareRelationships()
        await wait("independent relationship replacement did not finish") { !model.busy }
        precondition(model.relationshipGeneration == 2 && model.queryGeneration == 3)
        f.corruptNext("clear-lost"); model.clearSearch()
        await wait("unconfirmed clear did not reconcile") { !model.busy }
        precondition(model.queryGeneration == nil && model.searchPage == nil && model.relationshipGeneration == 2)
        precondition(f.calls.filter { $0 == "clear-search:40:4" }.count == 1)
        precondition(model.relationships?.links.map(\.id) == links.links.map(\.id))
        model.close()
    }

    @MainActor private static func canceledSearchKeepsAcceptedQueriesAndRelationships() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        f.corruptNext("search"); f.blockNextSearch(); model.search()
        await wait("query did not enter the worker") { f.entered.wait(timeout: .now()) == .success }
        model.cancel()
        precondition(model.busy && model.queryGeneration == 1 && model.relationshipGeneration == 1)
        f.resume.signal()
        await wait("canceled query did not drain and reconcile") { !model.busy }
        precondition(model.queryGeneration == 1 && model.searchPage?.hits.count == 4 && model.relationshipGeneration == 1)
        precondition(f.calls.filter { $0 == "search:40:2:ana" }.count == 1)
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.close()
    }

    @MainActor private static func invalidMetadataAndHitReceiptsNeverPublishReaders() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f), page = model.searchPage!
        f.corruptNext("metadata")
        await refused("changed hit member metadata reached reader admission") {
            _ = try await model.openHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.close()
        for fault in ["lost", "hit-generation", "hit-id", "hit-domain", "hit-range", "hit-hex", "hit-context",
                      "digest", "nested-owner", "nested-path", "inherited-query", "page-bytes"] {
            let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f), page = model.searchPage!
            f.corruptNext(fault)
            await refused("corrupt saved match was published: \(fault)") {
                _ = try await model.openHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            }
            precondition(model.queryGeneration == 1 && model.relationshipGeneration == 1 && !model.busy)
            await wait("rejected match destination did not retire: \(fault)") { f.calls.contains("reader-close:100") }
            precondition(f.calls.filter { $0 == "handoff:100" }.count == 1 && !f.calls.contains("LIVE-OPEN"))
            model.close()
        }
    }

    @MainActor private static func closeDuringHitHandoffDrainsAndRetires() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f), page = model.searchPage!
        f.blockNextHandoff()
        let pending = Task {
            try await model.openHit(page.hits[2], from: page, readerTransport: f.readerTransport())
        }
        await wait("hit handoff did not enter") { f.entered.wait(timeout: .now()) == .success }
        model.close()
        precondition(!f.calls.contains("saved-close:40"))
        f.resume.signal()
        await refused("late hit appeared after archive closure") { _ = try await pending.value }
        await wait("closed archive or late hit reader did not retire") {
            f.calls.contains("reader-close:100") && f.calls.contains("saved-close:40")
        }
        precondition(model.closed && model.info == nil && model.queryGeneration == nil && !f.calls.contains("LIVE-OPEN"))
    }

    private static func expressionIndexReceiptsBindScopedAccounting() throws {
        let f = SavedRepositoryFixture(searchVectors: true), pin = String(repeating: "a", count: 64)
        let direct = f.expressionPage(40, generation: 1, countAllMatches: true)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(direct).utf8))
        func decode(_ object: [String: Any], matching: Bool = true) throws -> AtlasSavedExpressionPage {
            try AtlasSavedExpressionPage.decode(f.encode(object), identity: identity, generation: 1,
                expression: "ana +banana -unsafe", start: 0, limit: 64, countAllMatches: true, caseSensitive: matching)
        }
        let legacy = try decode(direct)
        precondition(!legacy.index.hasReceipt && legacy.index.matchesSubmittedIndex(generation: 7, pin: pin))
        var explicitDirect = direct
        explicitDirect.merge(f.expressionIndexFields(generation: nil, pin: nil, loaded: 4, caseSensitive: true)) { _, next in next }
        let sourceOnly = try decode(explicitDirect)
        precondition(sourceOnly.index.hasReceipt && sourceOnly.index.generation == nil)
        precondition(sourceOnly.index.matchesSubmittedIndex(generation: nil, pin: nil)
            && !sourceOnly.index.matchesSubmittedIndex(generation: 7, pin: pin))
        precondition(!sourceOnly.hasSameSummary(as: legacy), "an explicit receipt silently downgraded to legacy")

        // Two eligible captures were eliminated by compatible postings. One
        // posting candidate and one decoder fallback still ran all predicates.
        var indexed = direct
        indexed.merge(f.expressionIndexFields(generation: 7, pin: pin, loaded: 2, caseSensitive: true)) { _, next in next }
        indexed["index_eliminated_files"] = "2"; indexed["index_candidates"] = "1"; indexed["fallback_files"] = "1"
        indexed["posting_list_lookups"] = "1"; indexed["posting_entries_visited"] = "2"
        let sourceBytes = f.searchUTF8.count + f.searchUTF16.count
        indexed["members_loaded"] = "2"; indexed["member_read_calls"] = "2"
        indexed["loaded_bytes"] = String(sourceBytes); indexed["member_bytes_read"] = String(sourceBytes)
        indexed["peak_source_bytes"] = String(max(f.searchUTF8.count, f.searchUTF16.count))
        indexed["predicate_scans"] = "4"; indexed["predicate_rejections"] = "0"; indexed["primary_scans"] = "2"
        indexed["scanned_bytes"] = String(sourceBytes * 3)
        let accepted = try decode(indexed)
        precondition(accepted.state == "complete" && !accepted.complete && accepted.unavailable == 1)
        precondition(accepted.index.generation == 7 && accepted.index.pin == pin
            && accepted.index.eliminatedFiles == 2 && accepted.index.candidates == 1 && accepted.index.fallbackFiles == 1)
        precondition(accepted.hits.count == 4 && accepted.required == 1 && accepted.excluded == 1)
        precondition(accepted.index.matchesSubmittedIndex(generation: 7, pin: pin)
            && !accepted.index.matchesSubmittedIndex(generation: 8, pin: pin))
        var changed = indexed; changed["posting_entries_visited"] = "3"
        let changedPage = try decode(changed)
        precondition(!changedPage.hasSameSummary(as: accepted), "metadata rewrote frozen index diagnostics")
        let fields = ["index_used", "index_generation", "index_pin", "index_policy", "index_eliminated_files",
            "index_candidates", "fallback_files", "posting_list_lookups", "posting_entries_visited",
            "posting_membership_lookups", "posting_cursor_complete"]
        for field in fields {
            var bad = indexed; bad.removeValue(forKey: field)
            rejected("partial expression index receipt accepted: \(field)") { _ = try decode(bad) }
        }
        for (field, value) in [("index_used", false as Any), ("index_generation", "0" as Any),
            ("index_pin", NSNull() as Any), ("index_policy", "ascii-case-variants-with-source-fallback" as Any),
            ("index_eliminated_files", "3" as Any), ("index_candidates", "2" as Any), ("fallback_files", "2" as Any),
            ("members_loaded", "3" as Any), ("posting_entries_visited", "02" as Any),
            ("posting_cursor_complete", false as Any)] {
            var bad = indexed; bad[field] = value
            rejected("inconsistent expression index evidence accepted: \(field)") { _ = try decode(bad) }
        }
        var lowercase = indexed
        lowercase["case_sensitive"] = false; lowercase["mode"] = "unicode-lowercase-expression"
        lowercase["index_policy"] = "ascii-case-variants-with-source-fallback"
        let lowercasePage = try decode(lowercase, matching: false)
        precondition(lowercasePage.index.generation == 7)
        lowercase["index_policy"] = "exact-compatible-postings"
        rejected("lowercase expression admitted an exact-only index policy") { _ = try decode(lowercase, matching: false) }

        // Path/language filters exclude every recorded member, including the
        // unavailable one. Completion requires no source or posting-page I/O.
        var empty = direct
        empty.merge(f.expressionIndexFields(generation: 7, pin: pin, loaded: 0, caseSensitive: true)) { _, next in next }
        empty["posting_list_lookups"] = "1" // Cursor construction may inspect term metadata without loading a page.
        for key in ["scope_files", "unavailable_files", "members_loaded", "member_read_calls", "loaded_bytes",
            "member_bytes_read", "peak_source_bytes", "predicate_scans", "predicate_rejections", "primary_scans",
            "scanned_bytes", "retained_hits", "matches_seen", "matching_files", "retained_matching_files"] { empty[key] = "0" }
        empty["metadata_excluded"] = "5"; empty["complete"] = true; empty["matches_seen_exact"] = true
        empty["hits"] = [[String: Any]]()
        let noEligible = try decode(empty)
        precondition(noEligible.complete && noEligible.scopeFiles == 0 && noEligible.index.postingListLookups == 1
            && noEligible.index.postingEntriesVisited == 0 && !noEligible.index.postingCursorComplete)
        var outsideEligible = empty; outsideEligible["index_eliminated_files"] = "1"
        rejected("raw archive membership replaced the filtered eligible denominator") { _ = try decode(outsideEligible) }

        // A bounded cursor can admit one candidate before its source load is
        // refused. It cannot count that member as scanned or prove absence.
        var limited = empty
        limited["scope_files"] = "5"; limited["metadata_excluded"] = "0"; limited["unavailable_files"] = "1"
        limited["state"] = "work-limit"; limited["complete"] = false; limited["matches_seen_exact"] = false
        limited["index_candidates"] = "1"; limited["posting_list_lookups"] = "1"
        let pending = try decode(limited)
        precondition(!pending.complete && pending.sourceBytes == 0 && pending.index.candidates == 1)
        var finalCursor = limited
        finalCursor["posting_cursor_complete"] = true; finalCursor["index_eliminated_files"] = "3"
        let pendingSource = try decode(finalCursor)
        precondition(!pendingSource.complete && pendingSource.index.postingCursorComplete
            && pendingSource.index.eliminatedFiles == 3 && pendingSource.sourceBytes == 0)
        limited["index_candidates"] = "2"
        rejected("two pending expression candidates exceeded the single admitted source") { _ = try decode(limited) }
        var directCounters = explicitDirect; directCounters["posting_cursor_complete"] = true
        rejected("direct expression invented a completed posting cursor") { _ = try decode(directCounters) }
    }

    @MainActor private static func indexedExpressionsFreezeReceiptsAcrossIndexChanges() async throws {
        let f = SavedRepositoryFixture(searchVectors: true)
        f.expressionIndexReceipts = true
        let model = await preparedExpression(f), direct = model.expressionPage!
        precondition(direct.index.hasReceipt && direct.index.generation == nil)
        let pin = String(repeating: "a", count: 64), replacementPin = String(repeating: "b", count: 64)
        model.attachIndex(path: "/saved/expression.fcbd", pin: pin, accessLease: nil)
        await wait("expression index did not attach") { !model.busy }
        model.searchInput = "ANA +BANANA -UNSAFE"; model.searchCaseSensitive = false; model.search()
        await wait("indexed lowercase expression did not finish") { !model.busy }
        let accepted = model.expressionPage!
        precondition(accepted.generation == 2 && accepted.index.generation == 1 && accepted.index.pin == pin)
        precondition(accepted.index.policy == "ascii-case-variants-with-source-fallback"
            && accepted.index.fallbackFiles == 4 && accepted.hits.count == 4 && !accepted.caseSensitive)
        model.detachIndex(); await wait("expression index did not detach") { !model.busy }
        precondition(model.index == nil && model.expressionIsCurrent && model.expressionPage?.index == accepted.index)
        model.loadExpressionResults(start: 2, from: accepted)
        await wait("indexed expression metadata did not survive detach") { !model.busy }
        let retained = model.expressionPage!
        precondition(retained.start == 2 && retained.index == accepted.index)
        let utf16 = try await model.openExpressionHit(retained.hits[1], from: retained, readerTransport: f.readerTransport())
        precondition(utf16.match?.start == 410 && utf16.match?.end == 416
            && utf16.match?.originalHex == "61006e006100" && utf16.canUseMatch)
        guard case .expressionHit(_, _, _, _, _, _, let readerIndex) = utf16.origin else {
            preconditionFailure("indexed expression reader lost its accepted provenance")
        }
        precondition(readerIndex == accepted.index)
        f.corruptNext("expression-index-policy"); model.loadExpressionResults(start: 0, from: retained)
        await wait("changed indexed expression summary did not drain") { !model.busy }
        precondition(model.expressionPage?.start == 2 && model.expressionPage?.index == accepted.index)

        // A fresh query uses the current attachment, while retained rows and
        // exact readers keep the index from their accepted generation.
        model.search(); await wait("direct expression after detach did not finish") { !model.busy }
        precondition(model.expressionPage?.generation == 3 && model.expressionPage?.index.generation == nil)
        precondition(utf16.canUseMatch)
        model.attachIndex(path: "/saved/replacement.fcbd", pin: replacementPin, accessLease: nil)
        await wait("replacement expression index did not attach") { !model.busy }
        let replacementGeneration = model.index!.generation
        f.corruptNext("expression-lost"); model.search()
        await wait("lost indexed expression did not reconcile") { !model.busy }
        let recovered = model.expressionPage!
        precondition(recovered.generation == 4 && recovered.index.generation == replacementGeneration
            && recovered.index.pin == replacementPin && model.expressionIsCurrent)
        precondition(f.calls.filter { $0 == "expression:40:4:ANA +BANANA -UNSAFE" }.count == 1)
        model.searchInput = "\"unterminated"; f.corruptNext("expression"); model.search()
        await wait("failed indexed expression replacement did not reconcile") { !model.busy }
        precondition(model.expressionPage?.index == recovered.index && model.expressionGeneration == 4 && !model.expressionIsCurrent)
        model.searchInput = recovered.expression
        f.corruptNext("index-unknown")
        model.attachIndex(path: "/saved/uncertain.fcbd", pin: pin, accessLease: nil)
        await wait("unconfirmed expression index replacement did not drain") { !model.busy }
        precondition(!model.indexStateKnown && !model.canSearch && model.expressionIsCurrent)
        let scans = f.calls.filter { $0.hasPrefix("expression:") }.count
        model.search()
        precondition(!model.busy && f.calls.filter { $0.hasPrefix("expression:") }.count == scans)
        let stillRetained = try await model.openExpressionHit(recovered.hits[0], from: recovered, readerTransport: f.readerTransport())
        precondition(stillRetained.canUseMatch)
        model.reloadIndex(); await wait("expression index status did not reconcile") { !model.busy }
        precondition(model.indexStateKnown && model.canSearch && model.expressionPage?.index == recovered.index)
        model.closeArchive()
        precondition(utf16.canUseMatch && stillRetained.canUseMatch && !f.calls.contains("LIVE-OPEN"))
        _ = try await utf16.withMatchReader { $0 }
        utf16.reader.close(); stillRetained.reader.close(); model.close()
    }

    @MainActor private static func forgedExpressionIndexReadersRetire() async {
        for fault in ["expression-index-generation", "expression-index-pin", "expression-index-counter",
            "expression-index-omitted", "expression-index-downgrade"] {
            let f = SavedRepositoryFixture(searchVectors: true)
            f.expressionIndexReceipts = true
            let model = await preparedExpression(f)
            model.attachIndex(path: "/saved/expression.fcbd", pin: String(repeating: "a", count: 64), accessLease: nil)
            await wait("forged-reader index did not attach") { !model.busy }
            model.search(); await wait("indexed expression for forged reader did not finish") { !model.busy }
            let page = model.expressionPage!
            precondition(page.index.generation == 1)
            f.corruptNext(fault)
            await refused("expression reader accepted altered index provenance: \(fault)") {
                _ = try await model.openExpressionHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            }
            await wait("invalid index receipt did not retire reader: \(fault)") { f.calls.contains("reader-close:100") }
            precondition(model.expressionPage?.index == page.index && !f.calls.contains("LIVE-OPEN"))
            model.close()
        }
    }

    private static func expressionMatchingPoliciesBindPagesAndOccurrences() throws {
        let f = SavedRepositoryFixture(searchVectors: true)
        let exactObject = f.expressionPage(40, generation: 1, countAllMatches: true)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(exactObject).utf8))
        func decode(_ object: [String: Any], caseSensitive: Bool = false) throws -> AtlasSavedExpressionPage {
            try AtlasSavedExpressionPage.decode(f.encode(object), identity: identity, generation: 1,
                expression: "ana +banana -unsafe", start: 0, limit: 64,
                countAllMatches: true, caseSensitive: caseSensitive)
        }
        let exact = try decode(exactObject, caseSensitive: true)
        var lowercase = f.expressionPage(40, generation: 1, countAllMatches: true, caseSensitive: false)
        let accepted = try decode(lowercase)
        precondition(!accepted.caseSensitive && accepted.counting == exact.counting && !accepted.hasSameSummary(as: exact))
        rejected("an exact expression response satisfied a lowercase request") { _ = try decode(exactObject) }
        for field in ["case_sensitive", "mode", "normalization"] {
            var bad = lowercase; bad.removeValue(forKey: field)
            rejected("lowercase expression omitted its \(field)") { _ = try decode(bad) }
        }
        for (field, value) in [("case_sensitive", true as Any), ("case_sensitive", "false" as Any),
            ("mode", "unicode-lowercase-literal" as Any), ("normalization", "nfc" as Any),
            ("index_used", true as Any), ("index_policy", "exact-compatible-postings" as Any)] {
            var bad = lowercase; bad[field] = value
            rejected("expression accepted inconsistent \(field)") { _ = try decode(bad) }
        }
        var legacy = exactObject
        legacy.removeValue(forKey: "mode"); legacy.removeValue(forKey: "normalization")
        let legacyPage = try decode(legacy, caseSensitive: true)
        precondition(legacyPage.hasSameSummary(as: exact))
        // Distinct normalized positions may cover the same original scalar.
        // The producer's occurrence IDs remain distinct across that expansion.
        var hits = lowercase["hits"] as! [[String: Any]]
        hits[1]["original_range"] = hits[0]["original_range"]; lowercase["hits"] = hits
        let overlapping = try decode(lowercase)
        precondition(overlapping.hits[0].id != overlapping.hits[1].id)
        precondition(overlapping.hits[0].start == overlapping.hits[1].start)
        var exactDuplicate = lowercase
        exactDuplicate["case_sensitive"] = true; exactDuplicate["mode"] = "decoded-text-expression"
        rejected("exact expression accepted duplicate source occurrences") { _ = try decode(exactDuplicate, caseSensitive: true) }
        hits[1]["original_range"] = ["start": "202", "end": "205"]; lowercase["hits"] = hits
        rejected("lowercase expression accepted backward source occurrences") { _ = try decode(lowercase) }
    }

    @MainActor private static func lowercaseExpressionsKeepOriginalReadersAndFrozenPolicy() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await preparedExpression(f)
        model.searchCaseSensitive = false; model.searchInput = "ANA +BANANA -UNSAFE"; model.search()
        await wait("lowercase expression did not finish") { !model.busy }
        let accepted = model.expressionPage!
        precondition(!accepted.caseSensitive && accepted.primaryNeedle == "ANA" && accepted.hits.count == 4)
        precondition(model.expressionIsCurrent && accepted.counting.all && model.queryGeneration == 1)
        let utf8 = try await model.openExpressionHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        let utf16 = try await model.openExpressionHit(accepted.hits[3], from: accepted, readerTransport: f.readerTransport())
        precondition(utf8.match?.originalHex == "616e61" && utf16.match?.originalHex == "61006e006100")
        precondition(!utf8.origin.matchingCaseSensitive && !utf16.origin.matchingCaseSensitive)
        model.searchCaseSensitive = true
        precondition(!model.expressionIsCurrent && utf8.canUseMatch && utf16.canUseMatch)
        await refused("edited case policy authorized an old expression hit") {
            _ = try await model.openExpressionHit(accepted.hits[0], from: accepted, readerTransport: f.readerTransport())
        }
        let calls = f.calls.count
        model.loadExpressionResults(start: 2, from: accepted)
        precondition(!model.busy && f.calls.count == calls, "draft case policy requested old expression pages")
        model.searchCaseSensitive = false
        f.corruptNext("expression-case-policy"); model.loadExpressionResults(start: 2, from: accepted)
        await wait("forged expression matching policy did not drain") { !model.busy }
        precondition(model.expressionPage?.start == 0 && model.expressionPage?.caseSensitive == false)
        f.corruptNext("expression-lost"); model.search()
        await wait("lost lowercase expression did not reconcile") { !model.busy }
        precondition(model.expressionGeneration == 3 && model.expressionPage?.caseSensitive == false && model.expressionIsCurrent)
        precondition(f.calls.filter { $0 == "expression:40:3:ANA +BANANA -UNSAFE" }.count == 1)
        f.blockNextSearch(); model.search()
        await wait("lowercase expression did not enter its worker") { f.entered.wait(timeout: .now()) == .success }
        model.searchCaseSensitive = true; model.cancel(); f.resume.signal()
        await wait("canceled expression did not reconcile its frozen case policy") { !model.busy }
        precondition(model.expressionGeneration == 4 && model.expressionPage?.caseSensitive == false && !model.expressionIsCurrent)
        precondition(model.queryGeneration == 1 && model.relationshipGeneration == 1)
        model.searchCaseSensitive = false
        precondition(model.expressionIsCurrent)
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch)
        _ = try await utf16.withMatchReader { $0 }
        precondition(!f.calls.contains("LIVE-OPEN"))
        utf8.reader.close(); utf16.reader.close(); model.close()
    }

    @MainActor private static func lowercaseExpressionExpansionsKeepWholeOriginalScalars() async throws {
        let f = SavedRepositoryFixture(searchVectors: true, expansionVectors: true)
        let model = AtlasSavedRepositoryModel(transport: f.savedTransport)
        model.open(path: "/saved/expansions.fcbs", accessLease: nil)
        await wait("expression expansion archive did not open") { !model.busy }
        model.searchMode = .expression; model.searchCaseSensitive = false
        model.searchInput = "i +i -absent"; model.search()
        await wait("expression expansion search did not finish") { !model.busy }
        let page = model.expressionPage!
        precondition(page.hits.count == 2 && page.seen == 2 && !page.caseSensitive)
        let utf8 = try await model.openExpressionHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        let utf16 = try await model.openExpressionHit(page.hits[1], from: page, readerTransport: f.readerTransport())
        precondition(utf8.match?.start == 0 && utf8.match?.end == 2 && utf8.match?.originalHex == "c4b0")
        precondition(utf16.match?.start == 2 && utf16.match?.end == 4 && utf16.match?.originalHex == "3001")
        model.searchInput = "\u{307} +i -absent"; model.search()
        await wait("combining expression expansion did not finish") { !model.busy }
        let combining = model.expressionPage!
        let scalar = try await model.openExpressionHit(combining.hits[0], from: combining, readerTransport: f.readerTransport())
        precondition(scalar.match?.originalHex == "c4b0", "an expression expansion narrowed the source scalar witness")
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch && scalar.canUseMatch)
        utf8.reader.close(); utf16.reader.close(); scalar.reader.close(); model.close()
    }

    @MainActor private static func forgedLowercaseExpressionPoliciesRetireDestinations() async {
        for fault in ["expression-reader-case", "expression-reader-mode", "expression-reader-normalization",
                      "expression-reader-policy-missing", "hit-case", "hit-mode", "hit-text",
                      "hit-text-missing", "hit-policy-missing", "hit-normalization"] {
            let f = SavedRepositoryFixture(searchVectors: true), model = await preparedExpression(f)
            model.searchCaseSensitive = false; model.searchInput = "ANA +BANANA -UNSAFE"; model.search()
            await wait("lowercase expression fault fixture did not search") { !model.busy }
            let page = model.expressionPage!
            f.corruptNext(fault)
            await refused("forged lowercase expression published a reader: \(fault)") {
                _ = try await model.openExpressionHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            }
            await wait("forged expression destination did not retire") { f.calls.contains("reader-close:100") }
            precondition(f.calls.filter { $0 == "handoff:100" }.count == 1 && !f.calls.contains("LIVE-OPEN"))
            precondition(model.expressionGeneration == 2 && model.expressionPage?.caseSensitive == false)
            model.close()
        }
    }

    private static func expressionCoverageAndNamespaceContracts() throws {
        let f = SavedRepositoryFixture(searchVectors: true), archivePath = Array("/saved/repository.fcbs".utf8)
        let info = try AtlasSavedInfo.decode(f.encode(f.info(40)), handle: 40, expectedPath: archivePath, fresh: true)
        func decode(_ object: [String: Any], query: String = "ana +banana -unsafe") throws -> AtlasSavedExpressionPage {
            try AtlasSavedExpressionPage.decode(f.encode(object), identity: info.identity,
                generation: 1, expression: query, start: 0, limit: 64)
        }
        let full = try decode(f.expressionPage(40, generation: 1))
        precondition(full.state == "complete" && !full.complete && full.unavailable == 1)
        precondition(full.required == 1 && full.excluded == 1 && full.primaryNeedle == "ana")
        precondition(full.scannedBytes > full.sourceBytes, "predicate work was confused with unique payload I/O")
        let scoped = try decode(f.expressionPage(40, generation: 1, query: "ana path:raw"), query: "ana path:raw")
        precondition(scoped.complete && scoped.scopeFiles == 1 && scoped.filteredFiles == 4 && scoped.hits.count == 2)

        var limited = f.expressionPage(40, generation: 1)
        limited["state"] = "work-limit"; limited["max_scan_bytes"] = limited["scanned_bytes"]
        limited["retained_hits"] = "2"; limited["matches_seen"] = "2"
        limited["hits"] = Array((limited["hits"] as! [[String: Any]]).prefix(2))
        let earlier = try decode(limited)
        precondition(!earlier.complete && !earlier.truncated && earlier.hits.count == 2 && earlier.seen == 2)
        var zero = limited
        zero["max_scan_bytes"] = "0"; zero["scanned_bytes"] = "0"; zero["hits"] = [[String: Any]]()
        zero["retained_hits"] = "0"; zero["matches_seen"] = "0"; zero["members_loaded"] = "0"
        zero["member_bytes_read"] = "0"; zero["loaded_bytes"] = "0"
        zero["peak_source_bytes"] = "0"; zero["member_read_calls"] = "0"
        zero["predicate_scans"] = "0"; zero["predicate_rejections"] = "0"; zero["primary_scans"] = "0"
        let empty = try decode(zero)
        precondition(empty.state == "work-limit" && !empty.complete && empty.hits.isEmpty && empty.sourceBytes == 0)
        var truncated = limited
        truncated["state"] = "truncated"; truncated["truncated"] = true; truncated["matches_seen"] = "3"
        let capped = try decode(truncated)
        precondition(capped.truncated && capped.seen == 3 && !capped.complete)

        for field in ["selection_namespace", "expression_generation", "predicate_scope", "index_used",
                      "complete", "matches_seen_exact", "scanned_bytes", "metadata_excluded", "required_terms",
                      "retained_source_payload_bytes", "primary_needle", "next_offset", "member_read_calls"] {
            var bad = f.expressionPage(40, generation: 1)
            switch field {
            case "selection_namespace": bad[field] = "saved-literal"
            case "expression_generation": bad[field] = "2"
            case "predicate_scope": bad[field] = "visible-window"
            case "index_used", "complete", "matches_seen_exact": bad[field] = true
            case "scanned_bytes": bad[field] = "67108865"
            case "metadata_excluded", "retained_source_payload_bytes": bad[field] = "1"
            case "required_terms": bad[field] = "64"
            case "primary_needle": bad[field] = ""
            case "member_read_calls": bad[field] = "04"
            default: bad.removeValue(forKey: field)
            }
            rejected("forged expression coverage accepted: \(field)") { _ = try decode(bad) }
        }
        var differentBytes = f.expressionPage(40, generation: 1)
        differentBytes["expression"] = "e\u{301}"
        rejected("canonical string equality rebound an expression") { _ = try decode(differentBytes, query: "é") }
        var tooMany = f.expressionPage(40, generation: 1)
        tooMany["hits"] = Array(repeating: f.hitObject(1), count: 129)
        rejected("expression decoder admitted an oversized page") { _ = try decode(tooMany) }
        var clear = f.header(40, "expression-clear")
        clear["selection_namespace"] = "saved-expression"; clear["expression_generation"] = "2"
        clear["accepted_expression_generation"] = NSNull(); clear["retained_hits"] = "0"
        try AtlasSavedExpressionPage.decodeClear(f.encode(clear), identity: info.identity, generation: 2)
        rejected("a clear receipt from a different attempt was accepted") {
            try AtlasSavedExpressionPage.decodeClear(f.encode(clear), identity: info.identity, generation: 3)
        }
        clear.removeValue(forKey: "accepted_expression_generation")
        rejected("omitted expression authority became a successful clear") {
            try AtlasSavedExpressionPage.decodeClear(f.encode(clear), identity: info.identity, generation: 2)
        }
        var legacy = f.info(40)
        legacy.removeValue(forKey: "accepted_expression_generation"); legacy.removeValue(forKey: "last_expression_attempt")
        let old = try AtlasSavedInfo.decode(f.encode(legacy), handle: 40, expectedPath: archivePath, fresh: true)
        precondition(!old.expressionStateKnown && old.expressionGeneration == nil)
        legacy["accepted_expression_generation"] = NSNull()
        rejected("half-present expression recovery metadata was accepted") {
            _ = try AtlasSavedInfo.decode(f.encode(legacy), handle: 40, expectedPath: archivePath)
        }
        rejected("an accepted expression beyond its attempted generation was accepted") {
            _ = try AtlasSavedInfo.decode(f.encode(f.info(40, expression: 2, expressionAttempt: 1)),
                handle: 40, expectedPath: archivePath)
        }
    }

    @MainActor private static func scopedExpressionsKeepExactReadersAndIndependentModes() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await preparedExpression(f)
        let expression = model.expressionPage!, literal = model.searchPage!
        precondition(expression.generation == literal.generation && expression.hits[0].matches(literal.hits[0]))
        model.searchMode = .literal; model.searchInput = "ana"
        precondition(model.searchIsCurrent && !model.expressionIsCurrent)
        await refused("literal mode authorized an expression occurrence with equal numeric IDs") {
            _ = try await model.openExpressionHit(expression.hits[0], from: expression, readerTransport: f.readerTransport())
        }
        model.searchMode = .expression; model.searchInput = expression.expression
        await refused("expression mode authorized a literal occurrence with equal numeric IDs") {
            _ = try await model.openHit(literal.hits[0], from: literal, readerTransport: f.readerTransport())
        }
        let utf8 = try await model.openExpressionHit(expression.hits[0], from: expression, readerTransport: f.readerTransport())
        let utf16 = try await model.openExpressionHit(expression.hits[3], from: expression, readerTransport: f.readerTransport())
        precondition(utf8.match?.start == 203 && utf8.match?.end == 206 && utf8.match?.originalHex == "616e61")
        precondition(utf16.match?.start == 410 && utf16.match?.end == 416 && utf16.match?.originalHex == "61006e006100")
        precondition(utf16.reader.page?.start == 278 && utf16.reader.page?.identity.encoding == "utf16le")
        guard case .expressionHit(let generation, let query, let primary, _, _, _, _) = utf16.origin else {
            preconditionFailure("expression reader lost its accepted predicate provenance")
        }
        precondition(generation == 1 && query == expression.expression && primary == "ana")
        model.searchInput = "ana path:raw"
        await refused("an edited expression left old occurrences actionable") {
            _ = try await model.openExpressionHit(expression.hits[0], from: expression, readerTransport: f.readerTransport())
        }
        model.search(); await wait("scoped expression did not finish") { !model.busy }
        precondition(model.expressionGeneration == 2 && model.expressionPage?.complete == true)
        await refused("an old expression generation rebound to equal scoped occurrences") {
            _ = try await model.openExpressionHit(expression.hits[0], from: expression, readerTransport: f.readerTransport())
        }
        let scoped = model.expressionPage!
        f.corruptNext("expression-results-primary"); model.loadExpressionResults(start: 1, from: scoped)
        await wait("changed primary page did not finish") { !model.busy }
        precondition(model.expressionPage?.start == 0 && model.expressionPage?.primaryNeedle == "ana")
        model.loadExpressionResults(start: 1, from: scoped)
        await wait("scoped pagination did not finish") { !model.busy }
        precondition(model.expressionPage?.hits.map(\.id) == [2])
        await refused("a row outside the current expression page reached reader admission") {
            _ = try await model.openExpressionHit(scoped.hits[0], from: scoped, readerTransport: f.readerTransport())
        }
        model.clearSearch(); await wait("expression clear did not finish") { !model.busy }
        precondition(model.expressionPage == nil && model.expressionGeneration == nil)
        precondition(model.queryGeneration == 1 && model.searchPage?.hits.count == 4 && model.relationshipGeneration == 1)
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch)
        let reader = try await utf16.withMatchReader { $0 }
        precondition(reader == utf16.match?.identity.owner)
        utf16.reader.offsetInput = "406"; utf16.reader.goToByte()
        await wait("expression reader did not navigate after archive close") { !utf16.reader.busy }
        precondition(utf16.reader.page?.originalHex == f.hex(f.searchUTF16[406...]) && utf16.canUseMatch)
        precondition(!f.calls.contains("LIVE-OPEN"))
        utf8.reader.close(); utf16.reader.close(); model.close()
    }

    @MainActor private static func expressionRecoveryCancellationAndArchiveReplacement() async {
        let f = SavedRepositoryFixture(searchVectors: true), model = await preparedExpression(f)
        let accepted = model.expressionPage!
        model.searchInput = "\"unterminated"; f.corruptNext("expression"); model.search()
        await wait("syntax refusal did not recover accepted expression") { !model.busy }
        precondition(model.expressionGeneration == 1 && model.expressionPage?.expression == accepted.expression)
        precondition(model.info?.lastExpressionAttempt == 2 && model.notice.contains("QUERY_SYNTAX_ERROR"))
        precondition(!model.expressionIsCurrent && model.queryGeneration == 1 && model.relationshipGeneration == 1)
        model.searchInput = accepted.expression; f.corruptNext("expression-lost"); model.search()
        await wait("lost accepted expression reply did not recover") { !model.busy }
        precondition(model.expressionGeneration == 3 && model.expressionPage?.generation == 3)
        precondition(f.calls.filter { $0 == "expression:40:3:\(accepted.expression)" }.count == 1)
        precondition(f.calls.contains("expression-results:40:3:0"))
        f.corruptNext("expression"); f.blockNextSearch(); model.search()
        await wait("expression did not enter cancelable worker") { f.entered.wait(timeout: .now()) == .success }
        model.cancel(); precondition(model.busy && model.expressionGeneration == 3)
        f.resume.signal(); await wait("canceled expression did not drain") { !model.busy }
        precondition(model.expressionGeneration == 3 && model.info?.lastExpressionAttempt == 4)
        f.corruptNext("expression-clear-lost"); model.clearSearch()
        await wait("unconfirmed expression clear did not reconcile") { !model.busy }
        precondition(model.expressionGeneration == nil && model.expressionPage == nil && model.info?.lastExpressionAttempt == 5)
        precondition(model.queryGeneration == 1 && model.relationshipGeneration == 1)
        precondition(f.calls.filter { $0 == "expression-clear:40:5" }.count == 1)
        model.searchInput = accepted.expression; model.search()
        await wait("expression after clear did not finish") { !model.busy }
        precondition(model.expressionGeneration == 6)
        let oldArchive = model.expressionPage!
        model.open(path: "/saved/equal-archive.fcbs", accessLease: nil)
        await wait("replacement expression archive did not open") { !model.busy }
        precondition(model.expressionPage == nil && model.expressionGeneration == nil && model.queryGeneration == nil)
        model.searchInput = accepted.expression; model.search()
        await wait("expression in new archive did not finish") { !model.busy }
        precondition(model.expressionGeneration == 1 && model.info?.identity.owner == 41)
        await refused("same-digest archive replacement rebound an old expression occurrence") {
            _ = try await model.openExpressionHit(oldArchive.hits[0], from: oldArchive, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.close()
    }

    @MainActor private static func forgedExpressionReceiptsAndLateReadersRetire() async {
        for fault in ["expression-namespace", "expression-generation", "expression-primary", "expression-selection",
                      "hit-id", "hit-range", "hit-hex", "digest", "lost"] {
            let f = SavedRepositoryFixture(searchVectors: true), model = await preparedExpression(f)
            let page = model.expressionPage!
            f.corruptNext(fault)
            await refused("forged expression receipt published a reader: \(fault)") {
                _ = try await model.openExpressionHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            }
            await wait("rejected expression reader did not retire: \(fault)") { f.calls.contains("reader-close:100") }
            precondition(model.expressionGeneration == 1 && model.queryGeneration == 1 && model.relationshipGeneration == 1)
            precondition(f.calls.filter { $0 == "expression-open:40:1:1" }.count == 1 && !f.calls.contains("LIVE-OPEN"))
            model.close()
        }
        let f = SavedRepositoryFixture(searchVectors: true), model = await preparedExpression(f), page = model.expressionPage!
        f.blockNextHandoff()
        let pending = Task { try await model.openExpressionHit(page.hits[2], from: page, readerTransport: f.readerTransport()) }
        await wait("expression reader handoff did not enter") { f.entered.wait(timeout: .now()) == .success }
        model.close(); precondition(!f.calls.contains("saved-close:40"))
        f.resume.signal()
        await refused("late expression reader appeared after closing its archive") { _ = try await pending.value }
        await wait("closed expression archive and late reader did not retire") {
            f.calls.contains("saved-close:40") && f.calls.contains("reader-close:100")
        }
        precondition(model.expressionGeneration == nil && model.expressionPage == nil && !f.calls.contains("LIVE-OPEN"))
    }

    private static func globalSavedSymbolWitness(candidate: UInt64, start: UInt64, end: UInt64) -> [String: Any] {
        ["name": "banana", "qualified_name": "scope::banana", "qualification_basis": AtlasSearchQualification.basis,
         "kind": "function", "language": "rust", "candidate_id": String(candidate), "heading_slug": NSNull(),
         "evidence_level": AtlasSearchMode.symbols.evidence,
         "evidence_range": ["start": String(start), "end": String(end)]]
    }

    @MainActor private static func sourceGlobalSavedSymbolsRetainOriginalReaders() async throws {
        // A module, 4095 earlier declarations, then the selected 4097th
        // declaration. Digests and original ranges are independent fixed
        // UTF-8/UTF-16 vectors; Rust tests own extraction of the actual source.
        let vectors: [(String, String, UInt64, UInt64, UInt64, UInt64, String)] = [
            ("utf8", "eb04de459a6d880d3873304cca0239eb3488ebda4b9c8db303d08242d1ecd113",
             65535, 65541, 65532, 65546, "62616e616e61"),
            ("utf16le", "725b0faef8ab236d15dfceae6a6d1ce6ebbd5d4559298982a796835cd066a918",
             131072, 131084, 131066, 131094, "620061006e0061006e006100"),
            ("utf16be", "dbe7dfddc31b87319e3095d45eccd3daecad45b129cdae1df2c70d9b69972e98",
             131072, 131084, 131066, 131094, "00620061006e0061006e0061")
        ]
        for (encoding, digest, start, end, evidenceStart, evidenceEnd, hex) in vectors {
            let rawPath = Array("src/".utf8) + [UInt8(255)] + Array(".rs".utf8)
            let source = "mod scope {\n" + String(repeating: "fn earlier() {}\n", count: 4095) + "fn banana() {}\n}\n"
            let payload: [UInt8]
            if encoding == "utf8" { payload = Array(source.utf8) }
            else {
                let bom: [UInt8] = encoding == "utf16le" ? [255, 254] : [254, 255]
                payload = bom + source.utf16.flatMap { unit -> [UInt8] in
                    encoding == "utf16le" ? [UInt8(unit & 255), UInt8(unit >> 8)]
                        : [UInt8(unit >> 8), UInt8(unit & 255)]
                }
            }
            let fixture = SavedRepositoryFixture(searchVectors: true,
                sourceMemberOverride: .init(path: rawPath, display: "src/raw.rs", bytes: payload,
                    digest: digest, encoding: encoding))
            let base = fixture.savedTransport, receipts = SavedSymbolReceiptFixture()
            let transport = AtlasSavedTransport(create: base.create, run: { owner, request in
                guard let json = base.run(owner, request) else { return nil }
                switch request {
                case .structureSearch, .structureResults, .openStructureHit:
                    guard var object = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
                    let witness = globalSavedSymbolWitness(candidate: 4097, start: evidenceStart, end: evidenceEnd)
                    let range = ["start": String(start), "end": String(end)]
                    if var rows = object["hits"] as? [[String: Any]] {
                        for index in rows.indices { rows[index]["structure"] = witness; rows[index]["original_range"] = range }
                        object["hits"] = rows; object["metadata_bytes"] = String(rows.count * 19)
                    }
                    if case .openStructureHit(let destination, _, _) = request {
                        object["structure"] = witness
                        var selection = object["selection"] as! [String: Any]
                        selection["original_range"] = range; selection["original_hex"] = hex
                        object["selection"] = selection
                        let first = start - 132, limit = min(UInt64(payload.count), end + 132) - first
                        guard let page = fixture.readerTransport().window(destination, first, limit),
                              let window = try? JSONSerialization.jsonObject(with: Data(page.utf8)) as? [String: Any] else { return nil }
                        object["window"] = window
                        let response = fixture.encode(object); receipts.set(response); return response
                    }
                    return fixture.encode(object)
                default: return json
                }
            }, cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed, readerDomain: base.readerDomain)
            let model = AtlasSavedRepositoryModel(transport: transport)
            model.open(path: "/saved/symbols.fcbs", accessLease: nil)
            await wait("late symbol archive did not open") { !model.busy }
            model.searchMode = .symbols; model.searchNameMode = .exact; model.searchInput = "banana"
            model.search(); await wait("late saved symbol did not finish") { !model.busy }
            guard let accepted = model.structurePage else { preconditionFailure(model.notice) }
            let item = accepted.hits[0]
            precondition(item.structure.candidate == 4097 && item.structure.displayName == "scope::banana"
                && item.hit.start == start && item.hit.end == end && item.hit.path.bytes == rawPath)
            let reader = try await model.openStructureHit(item, from: accepted, readerTransport: fixture.readerTransport())
            precondition(reader.canUseMatch && reader.match?.start == start && reader.match?.end == end
                && reader.match?.originalHex == hex && reader.reader.retainedCaptureSHA256 == digest
                && reader.reader.page?.identity.encoding == encoding && !reader.reader.canRefresh,
                "A late global symbol ID changed the verified source range or retained reader")

            func decode(_ value: [String: Any]) throws -> AtlasSavedStructurePage {
                try AtlasSavedStructurePage.decode(fixture.encode(value), identity: accepted.identity,
                    generation: accepted.generation, mode: .symbols, nameMode: .exact, needle: "banana",
                    start: 0, limit: 64)
            }
            var counted = fixture.structurePage(40, generation: accepted.generation, nameMode: .exact)
            var row = (counted["hits"] as! [[String: Any]])[0]
            row["original_range"] = ["start": String(start), "end": String(end)]
            row["structure"] = globalSavedSymbolWitness(candidate: 4097, start: evidenceStart, end: evidenceEnd)
            counted["hits"] = [row]; counted["metadata_bytes"] = "19"
            counted["max_hits"] = "1"; counted["matches_seen"] = "5000"; counted["metadata_omitted"] = "4999"
            let completeCount = try decode(counted)
            precondition(completeCount.seen == 5000 && completeCount.hits.count == 1
                && completeCount.metadataOmitted == 4999 && completeCount.extractionLimited == 0)
            var impossibleCount = counted
            impossibleCount["matches_seen"] = String(payload.count + 1)
            impossibleCount["metadata_omitted"] = String(payload.count)
            rejected("symbol count exceeded loaded original bytes") { _ = try decode(impossibleCount) }

            var forged = row
            forged["structure"] = globalSavedSymbolWitness(candidate: UInt64(payload.count) + 1,
                start: evidenceStart, end: evidenceEnd)
            var impossiblePage = counted; impossiblePage["hits"] = [forged]
            rejected("symbol ID exceeded the page's largest captured member") { _ = try decode(impossiblePage) }
            let forgedItem = try JSONDecoder().decode(AtlasSavedStructureHit.self, from: Data(fixture.encode(forged).utf8))
            var receipt = try JSONSerialization.jsonObject(with: Data(receipts.get()!.utf8)) as! [String: Any]
            receipt["structure"] = forged["structure"]
            rejected("symbol ID exceeded its verified member during reader activation") {
                _ = try AtlasSavedReaderReceipt.decode(fixture.encode(receipt), saved: accepted.identity,
                    member: reader.member, origin: .structureHit(generation: accepted.generation, mode: .symbols,
                        nameMode: .exact, needle: "banana", hit: forgedItem, policy: accepted.policy), destination: reader.owner)
            }
            model.clearSearch(); await wait("late symbol results did not clear") { !model.busy }
            model.closeArchive()
            precondition(reader.canUseMatch && reader.match?.originalHex == hex && !fixture.calls.contains("LIVE-OPEN"),
                "Clearing the query or archive retired a separately retained late symbol")
            reader.reader.close(); model.close()
        }
    }

    private static func qualifiedSavedWitness(_ original: [String: Any]) -> [String: Any] {
        var witness = original
        // The source fixture contains the six bytes "banana". Qualification
        // belongs to metadata and never replaces that selected source spelling.
        witness["name"] = "banana"
        witness["qualified_name"] = "crate::banana"
        witness["qualification_basis"] = AtlasSearchQualification.basis
        return witness
    }

    private static func qualifiedSavedMetadataContracts() throws {
        let fixture = SavedRepositoryFixture(searchVectors: true)
        let info = try AtlasSavedInfo.decode(fixture.encode(fixture.info(40)), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
        func decode(_ value: [String: Any]) throws -> AtlasSavedStructurePage {
            try AtlasSavedStructurePage.decode(fixture.encode(value), identity: info.identity, generation: 1,
                mode: .symbols, nameMode: .contains, needle: "banana", start: 0, limit: 64)
        }
        let original = fixture.structurePage(40, generation: 1)
        var value = original, rows = original["hits"] as! [[String: Any]]
        rows[0]["structure"] = qualifiedSavedWitness(rows[0]["structure"] as! [String: Any])
        value["hits"] = rows; value["metadata_bytes"] = "19"
        let page = try decode(value), item = page.hits[0]
        precondition(item.structure.name == "banana" && item.structure.displayName == "crate::banana"
            && item.hit.start == 202 && item.hit.end == 208 && item.structure.evidenceEnd == 209,
            "Saved qualification changed the original source witness")
        let legacy = try decode(original)
        precondition(legacy.hits[0].structure.qualifiedName == nil
            && legacy.hits[0].structure.displayName == legacy.hits[0].structure.name)

        for defect in ["orphan-name", "orphan-basis", "null-pair", "basis", "leaf", "separator", "oversized", "budget"] {
            var bad = value, changed = rows, witness = rows[0]["structure"] as! [String: Any]
            switch defect {
            case "orphan-name": witness.removeValue(forKey: "qualification_basis")
            case "orphan-basis": witness.removeValue(forKey: "qualified_name")
            case "null-pair": witness["qualified_name"] = NSNull(); witness["qualification_basis"] = NSNull()
            case "basis": witness["qualification_basis"] = "compiler"
            case "leaf": witness["qualified_name"] = "crate::other"
            case "separator": witness["qualified_name"] = "crate.banana"
            case "oversized": witness["qualified_name"] = String(repeating: "a", count: 4096) + "::banana"
            default: bad["metadata_bytes"] = "18"
            }
            changed[0]["structure"] = witness; bad["hits"] = changed
            rejected("Invalid saved qualification was accepted: " + defect) { _ = try decode(bad) }
        }
        var different = value, changed = rows, witness = rows[0]["structure"] as! [String: Any]
        witness["qualified_name"] = "other::banana"; changed[0]["structure"] = witness
        different["hits"] = changed
        let other = try decode(different)
        precondition(!item.matches(other.hits[0]), "Saved hit equality ignored lexical ancestry")
        for mode in [AtlasSavedSearchMode.headings, .occurrences] {
            let otherFixture = SavedRepositoryFixture(searchVectors: true, headingVectors: true)
            let query = mode == .headings ? "Café" : otherFixture.occurrenceNeedle
            let nameMode: AtlasSearchNameMode = mode == .occurrences ? .exact : .contains
            let otherInfo = try AtlasSavedInfo.decode(otherFixture.encode(otherFixture.info(40)), handle: 40,
                expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
            var wrongMode = otherFixture.structurePage(40, generation: 1, mode: mode, nameMode: nameMode, needle: query)
            _ = try AtlasSavedStructurePage.decode(otherFixture.encode(wrongMode), identity: otherInfo.identity, generation: 1,
                mode: mode, nameMode: nameMode, needle: query, start: 0, limit: 64)
            var modeRows = wrongMode["hits"] as! [[String: Any]]
            var modeWitness = modeRows[0]["structure"] as! [String: Any]
            modeWitness["qualified_name"] = "Guide." + (modeWitness["name"] as! String)
            modeWitness["qualification_basis"] = AtlasSearchQualification.basis
            modeRows[0]["structure"] = modeWitness; wrongMode["hits"] = modeRows
            wrongMode["metadata_bytes"] = "8192"
            rejected("Non-symbol saved witness acquired lexical qualification") {
                _ = try AtlasSavedStructurePage.decode(otherFixture.encode(wrongMode), identity: otherInfo.identity, generation: 1,
                    mode: mode, nameMode: nameMode, needle: query, start: 0, limit: 64)
            }
        }
    }

    @MainActor private static func qualifiedSavedReadersKeepLeafBytes() async throws {
        let fixture = SavedRepositoryFixture(searchVectors: true), base = fixture.savedTransport
        let transport = AtlasSavedTransport(create: base.create, run: { owner, request in
            guard let json = base.run(owner, request) else { return nil }
            switch request {
            case .structureSearch, .structureResults, .openStructureHit:
                guard var object = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
                if var rows = object["hits"] as? [[String: Any]] {
                    for index in rows.indices {
                        rows[index]["structure"] = qualifiedSavedWitness(rows[index]["structure"] as! [String: Any])
                    }
                    object["hits"] = rows
                    object["metadata_bytes"] = String(rows.count * 19)
                }
                if let original = object["structure"] as? [String: Any] {
                    var witness = qualifiedSavedWitness(original)
                    if original["evidence_level"] as? String == "compiler-resolved" {
                        // Reuse the fixture's one-shot fault signal to change
                        // only the accepted ancestry in the reader receipt.
                        witness["evidence_level"] = AtlasSearchMode.symbols.evidence
                        witness["qualified_name"] = "other::banana"
                    }
                    object["structure"] = witness
                }
                return fixture.encode(object)
            default: return json
            }
        }, cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed, readerDomain: base.readerDomain)
        let model = AtlasSavedRepositoryModel(transport: transport)
        model.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("Qualified saved archive did not open") { !model.busy }
        model.searchMode = .symbols; model.searchNameMode = .exact
        model.searchInput = "crate::banana"; model.search()
        await wait("Qualified saved query did not finish") { !model.busy }
        guard let page = model.structurePage else { preconditionFailure(model.notice) }
        precondition(page.hits[0].structure.name == "banana" && page.hits[0].structure.displayName == "crate::banana")
        let reader = try await model.openStructureHit(page.hits[0], from: page, readerTransport: fixture.readerTransport())
        precondition(reader.canUseMatch && reader.match?.originalHex == "62616e616e61"
            && reader.match?.start == 202 && reader.match?.end == 208,
            "Saved qualified lookup selected ancestry text instead of the source leaf")
        fixture.corruptNext("structure-witness")
        await refused("Changed qualification in a saved reader receipt was accepted") {
            _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: fixture.readerTransport())
        }
        await wait("Rejected qualified reader did not retire") { fixture.calls.contains("reader-close:101") }
        precondition(model.structureIsCurrent && model.structureGeneration == page.generation && reader.canUseMatch)
        model.closeArchive()
        precondition(reader.canUseMatch && !fixture.calls.contains("LIVE-OPEN"),
            "Qualified saved navigation reopened a live path or borrowed archive lifetime")
        reader.reader.close(); model.close()
    }

    private static func structureCoverageAndEvidenceContracts() throws {
        let f = SavedRepositoryFixture(searchVectors: true, headingVectors: true)
        let path = Array("/saved/repository.fcbs".utf8)
        let info = try AtlasSavedInfo.decode(f.encode(f.info(40)), handle: 40, expectedPath: path, fresh: true)
        precondition(info.structureStateKnown && info.structureGeneration == nil && info.lastStructureAttempt == 0)
        func decode(_ object: [String: Any], mode: AtlasSavedSearchMode = .symbols,
            name: AtlasSearchNameMode = .contains, needle: String = "banana") throws -> AtlasSavedStructurePage {
            try AtlasSavedStructurePage.decode(f.encode(object), identity: info.identity, generation: 1,
                mode: mode, nameMode: name, needle: needle, start: 0, limit: 64)
        }
        let page = try decode(f.structurePage(40, generation: 1))
        precondition(page.hits.count == 1 && page.hits[0].structure.name == "crate::banana")
        precondition(page.hits[0].hit.start == 202 && page.hits[0].hit.end == 208)
        precondition(page.hits[0].structure.evidenceEnd == 209 && page.unsupported == 3 && page.unavailable == 1)
        precondition(!page.complete && !page.truncated && page.seen == 1 && page.loaded == 1 && page.searched == 1)
        var scoped = f.structurePage(40, generation: 1)
        let file = page.hits[0].hit.path.bytes
        scoped["scope"] = "saved-member"; scoped["scope_path_hex"] = f.hex(file)
        scoped["scope_known_members"] = "1"; scoped["scope_membership_complete"] = true
        scoped["members_visited"] = "1"; scoped["unavailable_files"] = "0"; scoped["unsupported_files"] = "0"
        scoped["complete"] = true; scoped["matches_seen_exact"] = true
        let singleton = try decode(scoped)
        precondition(singleton.scopeMembers == 1 && singleton.complete && singleton.policy.scope == .member(file))
        scoped["scope_path_hex"] = f.hex(file + [120])
        rejected("saved structural hit escaped the accepted member") { _ = try decode(scoped) }
        scoped["scope"] = "saved-directory"; scoped["scope_path_hex"] = f.hex(file)
        rejected("file is not its own directory descendant") { _ = try decode(scoped) }
        scoped["scope"] = "saved-member"; scoped["scope_membership_complete"] = false
        rejected("singleton reported inconsistent membership") { _ = try decode(scoped) }
        let heading = try decode(f.structurePage(40, generation: 1, mode: .headings, needle: "Café"),
            mode: .headings, needle: "Café")
        precondition(heading.hits[0].structure.headingSlug == "caf-details" && heading.hits[0].hit.start == 207)
        let occurrences = try decode(f.structurePage(40, generation: 1, mode: .occurrences,
            nameMode: .exact, needle: f.occurrenceNeedle), mode: .occurrences, name: .exact, needle: f.occurrenceNeedle)
        precondition(occurrences.hits.map(\.hit.start) == [0, 2] && occurrences.hits.map(\.hit.end) == [208, 416])


        // The saved-search decoder accepts a late declaration in a 1 MiB
        // member while preserving the independent source-read accounting.
        var largeSymbols = f.structurePage(40, generation: 1)
        largeSymbols["loaded_bytes"] = "1048576"; largeSymbols["member_bytes_read"] = "1048576"
        largeSymbols["peak_source_bytes"] = "1048576"
        var symbolRows = largeSymbols["hits"] as! [[String: Any]]
        symbolRows[0]["original_range"] = ["start": "1048570", "end": "1048576"]
        var symbolEvidence = symbolRows[0]["structure"] as! [String: Any]
        symbolEvidence["evidence_range"] = ["start": "1048567", "end": "1048576"]
        symbolRows[0]["structure"] = symbolEvidence; largeSymbols["hits"] = symbolRows
        let largeSymbol = try decode(largeSymbols)
        precondition(largeSymbol.peakSourceBytes == 1_048_576
            && largeSymbol.hits[0].hit.start == 1_048_570 && largeSymbol.hits[0].hit.end == 1_048_576
            && largeSymbol.hits[0].structure.name == "crate::banana",
            "saved symbol limit did not retain late qualified declaration evidence")
        var oversizedSymbol = largeSymbols
        oversizedSymbol["peak_source_bytes"] = "1048577"
        oversizedSymbol["loaded_bytes"] = "1048577"; oversizedSymbol["member_bytes_read"] = "1048577"
        rejected("saved symbol source exceeds the independent 1 MiB extraction cap") {
            _ = try decode(oversizedSymbol)
        }
        oversizedSymbol = largeSymbols
        symbolRows[0]["original_range"] = ["start": "1048571", "end": "1048577"]
        symbolEvidence["evidence_range"] = ["start": "1048568", "end": "1048577"]
        symbolRows[0]["structure"] = symbolEvidence; oversizedSymbol["hits"] = symbolRows
        rejected("saved symbol evidence exceeds the symbol cap despite a legal peak receipt") {
            _ = try decode(oversizedSymbol)
        }

        // Admit original UTF-8 and UTF-16 ranges at the end of two retained
        // 32 MiB members; extraction remains the shared engine's responsibility.
        var largeOccurrences = f.structurePage(40, generation: 1, mode: .occurrences,
            nameMode: .exact, needle: f.occurrenceNeedle)
        largeOccurrences["max_source_bytes"] = "67108864"
        largeOccurrences["loaded_bytes"] = "67108864"; largeOccurrences["member_bytes_read"] = "67108864"
        largeOccurrences["peak_source_bytes"] = "33554432"
        var largeRows = largeOccurrences["hits"] as! [[String: Any]]
        for index in largeRows.indices {
            let original = largeRows[index]["original_range"] as! [String: Any]
            let width = UInt64(original["end"] as! String)! - UInt64(original["start"] as! String)!
            let range = ["start": String(33_554_432 - width), "end": "33554432"]
            largeRows[index]["original_range"] = range
            var witness = largeRows[index]["structure"] as! [String: Any]
            witness["evidence_range"] = range; largeRows[index]["structure"] = witness
        }
        largeOccurrences["hits"] = largeRows
        let large = try decode(largeOccurrences, mode: .occurrences, name: .exact, needle: f.occurrenceNeedle)
        precondition(large.sourceBytes == 67_108_864 && large.hits.count == 2
            && large.hits.map(\.hit.start) == [33_554_224, 33_554_018]
            && large.hits.allSatisfy { $0.hit.end == 33_554_432 },
            "saved occurrence receipts did not preserve large UTF-8/UTF-16 member ranges")
        var oversizedOccurrence = largeOccurrences
        oversizedOccurrence["peak_source_bytes"] = "33554433"
        rejected("saved occurrences exceeded the retained-member limit") {
            _ = try decode(oversizedOccurrence, mode: .occurrences, name: .exact, needle: f.occurrenceNeedle)
        }
        var oversizedHeading = f.structurePage(40, generation: 1, mode: .headings, needle: "Café")
        oversizedHeading["peak_source_bytes"] = "524289"
        oversizedHeading["loaded_bytes"] = "524289"; oversizedHeading["member_bytes_read"] = "524289"
        rejected("larger occurrence allowance leaked into heading extraction") {
            _ = try decode(oversizedHeading, mode: .headings, needle: "Café")
        }


        // Wire admission only; saved-structure CLI tests run the actual extractor.
        // The engine emits distinct JSX/TSX names; request aliases are not wire tags.
        let supported = ["java", "csharp", "javascript", "typescript", "jsx", "tsx", "cpp"]
        let unsupported = ["kotlin", "js", "ts", "c", "JSX", "TSX"]
        for language in supported + unsupported {
            var object = f.structurePage(40, generation: 1)
            var hits = object["hits"] as! [[String: Any]], witness = hits[0]["structure"] as! [String: Any]
            witness["language"] = language; hits[0]["structure"] = witness; object["hits"] = hits
            if unsupported.contains(language) {
                rejected("Unknown saved symbol language accepted: \(language)") { _ = try decode(object) }
            } else {
                let accepted = try decode(object)
                precondition(accepted.hits.count == 1 && accepted.hits[0].structure.language == language
                    && accepted.hits[0].hit.matches(page.hits[0].hit)
                    && accepted.hits[0].structure.name == page.hits[0].structure.name
                    && accepted.hits[0].structure.evidence == page.hits[0].structure.evidence
                    && accepted.hits[0].structure.evidenceStart == page.hits[0].structure.evidenceStart
                    && accepted.hits[0].structure.evidenceEnd == page.hits[0].structure.evidenceEnd
                    && accepted.complete == page.complete && accepted.unsupported == page.unsupported,
                    "Supported saved declaration language changed captured evidence or coverage")
            }
        }

        var truncated = f.structurePage(40, generation: 1)
        truncated["max_hits"] = "1"; truncated["state"] = "truncated"; truncated["truncated"] = true; truncated["matches_seen"] = "2"
        let capped = try decode(truncated)
        precondition(capped.truncated)
        var omitted = f.structurePage(40, generation: 1)
        omitted["metadata_omitted"] = "1"; omitted["matches_seen"] = "2"
        let boundedMetadata = try decode(omitted)
        precondition(boundedMetadata.metadataOmitted == 1)

        var counted = truncated
        counted["count_all_matches"] = true; counted["case_sensitive"] = false; counted["name_case"] = "unicode-lowercase"
        counted["state"] = "complete"; counted["matches_seen"] = "8"; counted["metadata_omitted"] = "2"
        counted["members_total"] = "2"; counted["captured_members"] = "2"; counted["members_visited"] = "2"
        counted["members_loaded"] = "2"; counted["files_searched"] = "2"; counted["member_read_calls"] = "2"
        counted["unavailable_files"] = "0"; counted["unsupported_files"] = "0"; counted["matches_seen_exact"] = true
        let fullIdentity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(f.encode(counted).utf8))
        func countedPage() throws -> AtlasSavedStructurePage {
            try AtlasSavedStructurePage.decode(f.encode(counted), identity: fullIdentity, generation: 1,
                mode: .symbols, nameMode: .contains, needle: "banana", start: 0, limit: 64,
                policy: .init(caseSensitive: false, countAllMatches: true))
        }
        let exact = try countedPage()
        precondition(exact.matchesSeenExact && !exact.complete && exact.truncated && exact.window.next == 3)
        precondition(exact.policy == .init(caseSensitive: false, countAllMatches: true))
        counted["metadata_omitted"] = "0"; counted["complete"] = true
        let navigable = try countedPage()
        precondition(navigable.complete && navigable.truncated && navigable.window.next == 1)
        let countBeforeCorruption = counted["matches_seen"]!
        counted["matches_seen"] = String(UInt64(counted["loaded_bytes"] as! String)! + 1)
        rejected("structural count exceeded all admitted source bytes") { _ = try countedPage() }
        counted["matches_seen"] = countBeforeCorruption
        counted["max_hits"] = "0"; counted["retained_hits"] = "0"; counted["hits"] = [[String: Any]]()
        counted["result_offset"] = "0"; counted["skipped_matches"] = "0"; counted["has_more_matches"] = false
        counted["next_match_offset"] = NSNull()
        let total = try countedPage()
        precondition(total.matchesSeenExact && total.seen == 8 && total.window.next == nil)
        counted["has_more_matches"] = true; counted["next_match_offset"] = "0"
        rejected("count-only structural result offers a nonprogressing continuation") { _ = try countedPage() }
        var legacy = f.structurePage(40, generation: 1)
        legacy.removeValue(forKey: "case_sensitive"); legacy.removeValue(forKey: "count_all_matches")
        let legacyPage = try decode(legacy)
        precondition(legacyPage.policy == .standard)
        legacy["case_sensitive"] = true
        rejected("partial structural policy receipt accepted") { _ = try decode(legacy) }
        var zero = f.structurePage(40, generation: 1)
        zero["state"] = "work-limit"; zero["max_source_bytes"] = "0"
        zero["members_visited"] = "2"; zero["unsupported_files"] = "1"; zero["unavailable_files"] = "0"
        zero["members_loaded"] = "0"; zero["files_searched"] = "0"
        for field in ["loaded_bytes", "peak_source_bytes", "metadata_bytes", "member_bytes_read", "member_read_calls",
                      "retained_hits", "matches_seen"] { zero[field] = "0" }
        zero["hits"] = [[String: Any]]()
        let empty = try decode(zero)
        precondition(empty.hits.isEmpty && empty.sourceBytes == 0 && !empty.complete && empty.state == "work-limit")

        for field in ["selection_namespace", "structure_generation", "mode", "requested_mode", "realized_mode",
                      "evidence_level", "semantic_complete", "name_case", "name_mode", "scope", "completeness_basis",
                      "index_policy", "complete", "matches_seen_exact", "members_visited", "members_loaded",
                      "files_searched", "loaded_bytes", "metadata_bytes", "peak_source_bytes",
                      "retained_source_payload_bytes", "next_offset", "member_read_calls"] {
            var bad = f.structurePage(40, generation: 1)
            switch field {
            case "selection_namespace": bad[field] = "saved-expression"
            case "structure_generation": bad[field] = "2"
            case "mode": bad[field] = "markdown-heading"
            case "requested_mode": bad[field] = "literal"
            case "realized_mode", "evidence_level": bad[field] = "compiler-resolved"
            case "semantic_complete", "complete", "matches_seen_exact": bad[field] = true
            case "name_case": bad[field] = "insensitive"
            case "name_mode": bad[field] = "prefix"
            case "scope": bad[field] = "live-project"
            case "completeness_basis": bad[field] = "semantic-completeness"
            case "index_policy": bad[field] = "live-index"
            case "members_visited": bad[field] = "6"
            case "members_loaded": bad[field] = "5"
            case "files_searched": bad[field] = "2"
            case "loaded_bytes": bad[field] = "67108865"
            case "metadata_bytes": bad[field] = "8388609"
            case "peak_source_bytes": bad[field] = "65537"
            case "retained_source_payload_bytes": bad[field] = "1"
            case "member_read_calls": bad[field] = "01"
            default: bad.removeValue(forKey: field)
            }
            rejected("forged structural coverage accepted: \(field)") { _ = try decode(bad) }
        }
        for field in ["candidate_id", "heading_slug", "evidence_level", "evidence_range", "name"] {
            var bad = f.structurePage(40, generation: 1)
            var hits = bad["hits"] as! [[String: Any]], witness = hits[0]["structure"] as! [String: Any]
            switch field {
            case "candidate_id": witness[field] = "0"
            case "heading_slug": witness[field] = "foreign-heading"
            case "evidence_level": witness[field] = "whole-token-text-candidate"
            case "evidence_range": witness[field] = ["start": "203", "end": "208"]
            default: witness[field] = String(repeating: "x", count: 4097)
            }
            hits[0]["structure"] = witness; bad["hits"] = hits
            rejected("forged structural witness accepted: \(field)") { _ = try decode(bad) }
        }
        var wrongPolicy = f.structurePage(40, generation: 1, mode: .occurrences, nameMode: .exact, needle: f.occurrenceNeedle)
        wrongPolicy["compiler_resolved"] = true
        rejected("occurrences became compiler references") {
            _ = try decode(wrongPolicy, mode: .occurrences, name: .exact, needle: f.occurrenceNeedle)
        }
        var tooMany = f.structurePage(40, generation: 1)
        tooMany["hits"] = Array(repeating: f.structureHitObject(1, mode: .symbols, needle: "banana"), count: 129)
        rejected("oversized structural page accepted") { _ = try decode(tooMany) }
        var normalized = f.structurePage(40, generation: 1, mode: .headings, needle: "Café")
        normalized["needle"] = "Cafe\u{301}"
        rejected("Unicode equivalence rebound structural query bytes") { _ = try decode(normalized, mode: .headings, needle: "Café") }

        var clear = f.header(40, "structure-clear")
        clear["selection_namespace"] = "saved-structure"; clear["structure_generation"] = "2"
        clear["accepted_structure_generation"] = NSNull(); clear["retained_hits"] = "0"
        try AtlasSavedStructurePage.decodeClear(f.encode(clear), identity: info.identity, generation: 2)
        rejected("foreign structural clear attempt accepted") {
            try AtlasSavedStructurePage.decodeClear(f.encode(clear), identity: info.identity, generation: 3)
        }
        clear.removeValue(forKey: "accepted_structure_generation")
        rejected("omitted structural authority became an accepted clear") {
            try AtlasSavedStructurePage.decodeClear(f.encode(clear), identity: info.identity, generation: 2)
        }
        var legacy = f.info(40)
        legacy.removeValue(forKey: "accepted_structure_generation"); legacy.removeValue(forKey: "last_structure_attempt")
        let old = try AtlasSavedInfo.decode(f.encode(legacy), handle: 40, expectedPath: path)
        precondition(!old.structureStateKnown && old.structureGeneration == nil)
        legacy["accepted_structure_generation"] = NSNull()
        rejected("half-present structural recovery state was accepted") {
            _ = try AtlasSavedInfo.decode(f.encode(legacy), handle: 40, expectedPath: path)
        }
        rejected("accepted structural state exceeded its attempted generation") {
            _ = try AtlasSavedInfo.decode(f.encode(f.info(40, structure: 2, structureAttempt: 1)), handle: 40, expectedPath: path)
        }
    }

    @MainActor private static func jsxAndTsxSavedDeclarationsKeepRetainedReaderWitnesses() async throws {
        // Inject only the producer's distinct language tag. The production page,
        // model, receipt and retained-reader paths still validate every witness.
        // These transport fixtures do not claim JSX/TSX extraction qualification.
        for language in ["jsx", "tsx"] {
            let f = SavedRepositoryFixture(searchVectors: true), base = f.savedTransport
            let transport = AtlasSavedTransport(create: base.create, run: { owner, request in
                guard let json = base.run(owner, request) else { return nil }
                switch request {
                case .structureSearch, .structureResults, .openStructureHit:
                    guard var object = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else {
                        return nil
                    }
                    if var rows = object["hits"] as? [[String: Any]] {
                        for index in rows.indices {
                            guard var witness = rows[index]["structure"] as? [String: Any] else { return nil }
                            witness["language"] = language; rows[index]["structure"] = witness
                        }
                        object["hits"] = rows
                    }
                    if var witness = object["structure"] as? [String: Any] {
                        witness["language"] = language; object["structure"] = witness
                    }
                    return f.encode(object)
                default: return json
                }
            }, cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed,
                readerDomain: base.readerDomain)
            let model = AtlasSavedRepositoryModel(transport: transport)
            model.open(path: "/saved/repository.fcbs", accessLease: nil)
            await wait("JSX/TSX archive did not open") { !model.busy }
            model.searchMode = .symbols; model.searchNameMode = .contains
            model.searchInput = "banana"; model.search()
            await wait("JSX/TSX declaration search did not finish") { !model.busy }
            guard let first = model.structurePage else { preconditionFailure("Valid JSX/TSX page was rejected") }
            precondition(model.structureIsCurrent && first.hits.count == 1
                && first.hits[0].structure.language == language)
            model.loadStructureResults(start: 0, from: first)
            await wait("JSX/TSX metadata page did not finish") { !model.busy }
            let page = model.structurePage!
            precondition(page.hits[0].matches(first.hits[0]) && page.generation == first.generation)
            let reader = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            precondition(reader.canUseMatch && reader.match?.originalHex == "62616e616e61"
                && reader.match?.start == 202 && reader.match?.end == 208,
                "JSX/TSX saved declaration failed to retain its original source bytes")

            for (index, fault) in ["structure-name-mode", "structure-needle", "structure-witness",
                                   "hit-range", "digest", "live"].enumerated() {
                f.corruptNext(fault)
                await refused("JSX/TSX language acceptance relaxed a reader witness: \(fault)") {
                    _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
                }
                await wait("Rejected JSX/TSX reader did not retire: \(fault)") {
                    f.calls.contains("reader-close:\(101 + index)")
                }
                precondition(model.structureIsCurrent && model.structureGeneration == page.generation)
            }
            model.closeArchive()
            precondition(reader.canUseMatch && !f.calls.contains("LIVE-OPEN"),
                "Saved JSX/TSX selection depended on a live source or archive lifetime")
            reader.reader.close(); model.close()
        }
    }

    @MainActor private static func preparedStructure(_ f: SavedRepositoryFixture,
        mode: AtlasSavedSearchMode = .headings, needle: String = "Café") async -> AtlasSavedRepositoryModel {
        let model = AtlasSavedRepositoryModel(transport: f.savedTransport)
        model.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("structural archive did not open") { !model.busy }
        model.searchMode = mode; model.searchInput = needle; model.search()
        await wait("structural query did not finish") { !model.busy }
        precondition(model.structureGeneration == 1 && model.structurePage?.hits.isEmpty == false)
        return model
    }

    @MainActor private static func structuralModesKeepExactReadersAndIndependentState() async throws {
        let f = SavedRepositoryFixture(searchVectors: true, headingVectors: true)
        let model = await preparedExpression(f), literal = model.searchPage!, expression = model.expressionPage!
        model.searchMode = .symbols; model.searchNameMode = .exact; model.searchInput = "crate::banana"; model.search()
        await wait("symbol query did not finish") { !model.busy }
        let symbols = model.structurePage!
        precondition(symbols.generation == 1 && symbols.nameMode == .exact && model.structureIsCurrent)
        await refused("structural mode authorized a literal row with equal numeric identities") {
            _ = try await model.openHit(literal.hits[0], from: literal, readerTransport: f.readerTransport())
        }
        await refused("structural mode authorized an expression row with equal numeric identities") {
            _ = try await model.openExpressionHit(expression.hits[0], from: expression, readerTransport: f.readerTransport())
        }
        let symbolReader = try await model.openStructureHit(symbols.hits[0], from: symbols, readerTransport: f.readerTransport())
        precondition(symbolReader.match?.originalHex == "62616e616e61", "qualified names were incorrectly treated as literal source spelling")
        precondition(symbolReader.match?.start == 202 && symbolReader.match?.end == 208)
        model.searchNameMode = .prefix
        precondition(!model.structureIsCurrent)
        await refused("editing name matching left structural rows actionable") {
            _ = try await model.openStructureHit(symbols.hits[0], from: symbols, readerTransport: f.readerTransport())
        }
        model.searchMode = .headings; model.searchNameMode = .contains; model.searchInput = "CAFÉ"
        model.searchCaseSensitive = false; model.countAllMatches = true
        await refused("a heading draft authorized stale symbol results") {
            _ = try await model.openStructureHit(symbols.hits[0], from: symbols, readerTransport: f.readerTransport())
        }
        model.search(); await wait("heading query did not finish") { !model.busy }
        let headings = model.structurePage!
        precondition(headings.generation == 2 && headings.hits[0].structure.headingSlug == "caf-details")
        precondition(headings.policy == .init(caseSensitive: false, countAllMatches: true))
        model.searchCaseSensitive = true; precondition(!model.structureIsCurrent); model.searchCaseSensitive = false
        model.countAllMatches = false; precondition(!model.structureIsCurrent); model.countAllMatches = true
        f.corruptNext("structure-count")
        await refused("changed structural count policy authorized a reader") {
            _ = try await model.openStructureHit(headings.hits[0], from: headings, readerTransport: f.readerTransport())
        }
        let headingReader = try await model.openStructureHit(headings.hits[0], from: headings, readerTransport: f.readerTransport())
        precondition(headingReader.match?.start == 207 && headingReader.match?.end == 223)
        precondition(headingReader.match?.originalHex == f.hex(f.headingBytes[207..<223]))
        precondition(headingReader.reader.page?.start == 75)

        model.searchMode = .occurrences; model.searchNameMode = .prefix; model.searchInput = f.occurrenceNeedle; model.search()
        await wait("identifier occurrences did not finish") { !model.busy }
        let occurrences = model.structurePage!
        precondition(occurrences.generation == 3 && occurrences.nameMode == .exact && model.structureIsCurrent)
        let utf16 = try await model.openStructureHit(occurrences.hits[1], from: occurrences, readerTransport: f.readerTransport())
        precondition(utf16.match?.start == 2 && utf16.match?.end == 416 && utf16.reader.page?.identity.encoding == "utf16le")
        precondition(utf16.match?.originalHex == f.hex(f.searchUTF16[2..<416]))
        let reads = f.calls.filter { $0.hasPrefix("structure:") }.count
        model.loadStructureResults(start: 1, from: occurrences)
        await wait("structural metadata pagination did not finish") { !model.busy }
        precondition(model.structurePage?.hits.map(\.id) == [2])
        precondition(f.calls.filter { $0.hasPrefix("structure:") }.count == reads)
        await refused("an older structural page remained actionable after pagination") {
            _ = try await model.openStructureHit(occurrences.hits[0], from: occurrences, readerTransport: f.readerTransport())
        }
        model.clearSearch(); await wait("structural clear did not finish") { !model.busy }
        precondition(model.structurePage == nil && model.structureGeneration == nil)
        precondition(model.queryGeneration == 1 && model.expressionGeneration == 1 && model.relationshipGeneration == 1)
        model.closeArchive()
        precondition(symbolReader.canUseMatch && headingReader.canUseMatch && utf16.canUseMatch)
        utf16.reader.offsetInput = "406"; utf16.reader.goToByte()
        await wait("structural reader did not survive archive close") { !utf16.reader.busy }
        precondition(utf16.reader.page?.originalHex == f.hex(f.searchUTF16[406...]) && !f.calls.contains("LIVE-OPEN"))
        symbolReader.reader.close(); headingReader.reader.close(); utf16.reader.close(); model.close()
    }

    @MainActor private static func lowercaseOccurrencesKeepOriginalReadersAndFrozenPolicy() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await prepared(f)
        let query = "É" + String(repeating: "X", count: 200) + "BANANA"
        model.searchMode = .occurrences; model.searchNameMode = .contains
        model.searchCaseSensitive = false; model.searchInput = query; model.search()
        await wait("lowercase occurrences did not finish") { !model.busy }
        let page = model.structurePage!
        precondition(page.needle.utf8.elementsEqual(query.utf8) && page.nameMode == .exact
            && !page.policy.caseSensitive && page.hits.count == 2 && model.structureIsCurrent)
        precondition(page.hits.allSatisfy { $0.structure.name.utf8.elementsEqual(f.occurrenceNeedle.utf8) })
        let utf8 = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        let utf16 = try await model.openStructureHit(page.hits[1], from: page, readerTransport: f.readerTransport())
        precondition(utf8.match?.originalHex == f.hex(f.searchUTF8[0..<208])
            && utf16.match?.originalHex == f.hex(f.searchUTF16[2..<416]))
        precondition(!utf8.origin.matchingCaseSensitive && !utf16.origin.matchingCaseSensitive)
        model.searchCaseSensitive = true
        precondition(!model.structureIsCurrent && utf8.canUseMatch && utf16.canUseMatch)
        await refused("an edited occurrence policy authorized an accepted row") {
            _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        }
        model.searchCaseSensitive = false
        f.corruptNext("structure-case")
        await refused("a changed occurrence matching receipt authorized a reader") {
            _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        }
        model.loadStructureResults(start: 1, from: page)
        await wait("lowercase occurrence metadata page did not finish") { !model.busy }
        precondition(model.structurePage?.start == 1 && model.structurePage?.policy == page.policy)
        f.corruptNext("structure-lost"); model.search()
        await wait("lost lowercase occurrence reply did not reconcile") { !model.busy }
        precondition(model.structureGeneration == 2 && model.structureIsCurrent
            && model.structurePage?.policy == page.policy)
        precondition(f.calls.filter { $0.hasPrefix("structure:40:2:") }.count == 1)
        model.searchCaseSensitive = true; model.search()
        await wait("exact occurrence replacement did not finish") { !model.busy }
        precondition(model.structurePage?.retained == 0 && model.structurePage?.policy.caseSensitive == true)
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch && !f.calls.contains("LIVE-OPEN"))
        _ = try await utf16.withMatchReader { $0 }
        utf8.reader.close(); utf16.reader.close(); model.close()
    }

    @MainActor private static func longLowercaseOccurrencesVerifyTheirReaderWindow() async throws {
        let f = SavedRepositoryFixture(searchVectors: true, longOccurrence: true)
        let model = AtlasSavedRepositoryModel(transport: f.savedTransport)
        model.open(path: "/saved/long-occurrences.fcbs", accessLease: nil)
        await wait("long occurrence archive did not open") { !model.busy }
        model.searchMode = .occurrences; model.searchCaseSensitive = false
        model.searchInput = String(repeating: "K", count: 1024); model.search()
        await wait("long lowercase occurrence query did not finish") { !model.busy }
        let page = model.structurePage!
        precondition(page.hits.count == 2 && page.needle.utf8.count == 1024)
        precondition(page.hits[0].structure.name.utf8.count == 3072)
        let utf8 = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        let utf16 = try await model.openStructureHit(page.hits[1], from: page, readerTransport: f.readerTransport())
        precondition(utf8.match?.start == 0 && utf8.match?.end == 3072
            && utf8.match?.originalHex == f.hex(f.searchUTF8[0..<3072]) && utf8.canUseMatch)
        precondition(utf16.match?.start == 2 && utf16.match?.end == 2050
            && utf16.match?.originalHex == f.hex(f.searchUTF16[2..<2050]) && utf16.canUseMatch)
        f.corruptNext("structure-large-hex")
        await refused("a long occurrence accepted an invalid oversized inline receipt") {
            _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        }
        f.corruptNext("page-bytes")
        await refused("a long occurrence accepted original bytes different from its spelling witness") {
            _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        }
        model.closeArchive()
        precondition(utf8.canUseMatch && utf16.canUseMatch && !f.calls.contains("LIVE-OPEN"))
        _ = try await utf8.withMatchReader { $0 }
        utf8.reader.close(); utf16.reader.close(); model.close()
    }

    @MainActor private static func structureRecoveryCancellationAndArchiveReplacement() async {
        let f = SavedRepositoryFixture(searchVectors: true, headingVectors: true)
        let model = await preparedStructure(f), accepted = model.structurePage!
        model.searchMode = .occurrences; model.searchInput = "invalid token"; f.corruptNext("structure"); model.search()
        await wait("structural refusal did not recover") { !model.busy }
        precondition(model.structureGeneration == 1 && model.structurePage?.mode == .headings && !model.structureIsCurrent)
        precondition(model.info?.lastStructureAttempt == 2 && model.notice.contains("REFERENCE_INVALID_NAME"))
        model.searchMode = .headings; model.searchInput = accepted.needle; f.corruptNext("structure-lost"); model.search()
        await wait("lost structural acceptance did not recover") { !model.busy }
        precondition(model.structureGeneration == 3 && model.structureIsCurrent)
        precondition(f.calls.filter { $0.hasPrefix("structure:40:3:") }.count == 1)
        precondition(f.calls.contains("structure-results:40:3:0"))
        f.corruptNext("structure"); f.blockNextSearch(); model.search()
        await wait("structural scan did not enter worker") { f.entered.wait(timeout: .now()) == .success }
        model.cancel(); precondition(model.busy && model.structureGeneration == 3)
        f.resume.signal(); await wait("canceled structural scan did not drain") { !model.busy }
        precondition(model.structureGeneration == 3 && model.info?.lastStructureAttempt == 4)
        f.corruptNext("structure-clear-lost"); model.clearSearch()
        await wait("lost structural clear did not reconcile") { !model.busy }
        precondition(model.structurePage == nil && model.structureGeneration == nil && model.info?.lastStructureAttempt == 5)
        precondition(f.calls.filter { $0 == "structure-clear:40:5" }.count == 1)
        model.searchInput = accepted.needle; model.search()
        await wait("structural query after clear did not finish") { !model.busy }
        precondition(model.structureGeneration == 6)
        let old = model.structurePage!
        model.open(path: "/saved/equal-archive.fcbs", accessLease: nil)
        await wait("replacement structural archive did not open") { !model.busy }
        precondition(model.structurePage == nil && model.structureGeneration == nil)
        model.searchInput = accepted.needle; model.search()
        await wait("new archive structural query did not finish") { !model.busy }
        precondition(model.structureGeneration == 1 && model.info?.identity.owner == 41)
        await refused("same-digest archive replacement rebound an old structural result") {
            _ = try await model.openStructureHit(old.hits[0], from: old, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.close()
    }

    @MainActor private static func forgedStructuralReceiptsAndLateReadersRetire() async {
        for fault in ["structure-namespace", "structure-generation", "structure-mode", "structure-name-mode",
                      "structure-needle", "structure-witness", "structure-selection", "hit-id", "hit-domain", "hit-range",
                      "hit-hex", "digest", "live", "page-bytes", "lost"] {
            let f = SavedRepositoryFixture(headingVectors: true), model = await preparedStructure(f), page = model.structurePage!
            f.corruptNext(fault)
            await refused("forged structural receipt published a reader: \(fault)") {
                _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
            }
            await wait("rejected structural destination did not retire: \(fault)") { f.calls.contains("reader-close:100") }
            precondition(model.structureGeneration == 1 && !f.calls.contains("LIVE-OPEN"))
            precondition(f.calls.filter { $0 == "structure-open:40:1:1" }.count == 1)
            model.close()
        }
        let f = SavedRepositoryFixture(headingVectors: true), model = await preparedStructure(f), page = model.structurePage!
        f.blockNextHandoff()
        let pending = Task { try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport()) }
        await wait("structural reader did not enter") { f.entered.wait(timeout: .now()) == .success }
        model.close(); precondition(!f.calls.contains("saved-close:40"))
        f.resume.signal()
        await refused("late structural reader appeared after archive close") { _ = try await pending.value }
        await wait("late structural reader and archive did not retire") {
            f.calls.contains("saved-close:40") && f.calls.contains("reader-close:100")
        }
        precondition(model.structurePage == nil && !f.calls.contains("LIVE-OPEN"))
    }

    @MainActor private static func largeStructuralTargetsRemainBounded() async throws {
        let f = SavedRepositoryFixture(headingVectors: true, longHeading: true)
        let model = await preparedStructure(f, needle: "A"), page = model.structurePage!
        precondition(page.hits[0].hit.start == 0 && page.hits[0].hit.end == 3003)
        let capture = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        precondition(capture.match == nil && capture.reader.page?.end == 3004)
        precondition(capture.reader.canPin)
        f.corruptNext("structure-large-hex")
        await refused("large structural target invented a full selection witness") {
            _ = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        }
        await wait("invalid large-target destination did not retire") { f.calls.contains("reader-close:101") }
        model.closeArchive(); precondition(capture.reader.canPin)
        capture.reader.offsetInput = "2048"; capture.reader.goToByte()
        await wait("large structural reader did not navigate after archive close") { !capture.reader.busy }
        precondition(capture.reader.page?.start == 2048 && !f.calls.contains("LIVE-OPEN"))
        capture.reader.close(); model.close()
    }

    @MainActor private static func structuralQueriesRemainIndependentOfSavedIndex() async throws {
        let f = SavedRepositoryFixture(searchVectors: true, headingVectors: true)
        let model = await preparedStructure(f), initial = model.structurePage!
        model.attachIndex(path: "/saved/first.fcbd", pin: String(repeating: "a", count: 64), accessLease: nil)
        await wait("index did not attach alongside structural query") { !model.busy }
        precondition(model.index?.generation == 1 && model.structureGeneration == initial.generation)
        model.searchMode = .occurrences; model.searchInput = f.occurrenceNeedle; model.search()
        await wait("structural extraction with attached index did not finish") { !model.busy }
        precondition(model.structureGeneration == 2 && model.structurePage?.mode == .occurrences && model.index?.generation == 1)

        f.corruptNext("index-unknown")
        model.attachIndex(path: "/saved/replacement.fcbd", pin: String(repeating: "b", count: 64), accessLease: nil)
        await wait("unconfirmed index replacement did not finish") { !model.busy }
        precondition(!model.indexStateKnown)
        model.searchMode = .literal
        precondition(!model.canSearch)
        model.searchMode = .headings; model.searchInput = "Café"
        precondition(model.canSearch, "independent structural extraction waited for a literal-only index")
        model.search(); await wait("structural query was blocked by uncertain index state") { !model.busy }
        precondition(model.structureGeneration == 3 && model.structureIsCurrent && !model.indexStateKnown)
        model.reloadIndex(); await wait("index status did not reconcile alongside structural results") { !model.busy }
        precondition(model.index?.generation == 2 && model.indexStateKnown && model.structureGeneration == 3)
        model.detachIndex(); await wait("index detach did not finish") { !model.busy }
        precondition(model.index == nil && model.structureGeneration == 3 && model.structureIsCurrent)
        let page = model.structurePage!
        let reader = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        precondition(reader.match?.start == 207 && reader.match?.end == 223)
        precondition(!f.calls.contains("LIVE-OPEN") && !f.calls.contains(where: { $0.hasPrefix("search:") }))
        model.close(); reader.reader.close()
    }
}

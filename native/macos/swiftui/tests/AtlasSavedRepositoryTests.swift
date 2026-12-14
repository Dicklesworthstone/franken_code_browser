import Foundation
import Dispatch

/// Only the foreign transport is injected. Production saved-archive decoding,
/// model reconciliation, retained-reader scheduling and receipt admission run.
/// This does not qualify the native ABI, filesystem grants or physical Mac UI.
final class SavedRepositoryFixture: @unchecked Sendable {
    struct Member: Sendable {
        let path: [UInt8]
        let display: String
        let bytes: [UInt8]?
        let digest: String?
        let encoding: String
        init(path: [UInt8], display: String, bytes: [UInt8]?, digest: String?, encoding: String = "utf8") {
            self.path = path; self.display = display; self.bytes = bytes; self.digest = digest; self.encoding = encoding
        }
    }
    struct QueryHit: Sendable {
        let member: UInt64
        let start: UInt64
        let end: UInt64
    }
    struct Session {
        let path: String
        var generation: UInt64?
        var queryGeneration: UInt64?
        var needle: String?
        var countAllMatches = false
        var caseSensitive = true
        var expressionGeneration: UInt64?
        var expression: String?
        var countAllExpressionMatches = false
        var expressionCaseSensitive = true
        var expressionIndexGeneration: UInt64?
        var expressionIndexPin: String?
        var expressionAttempt: UInt64 = 0
        var structureGeneration: UInt64?
        var structureMode: AtlasSavedSearchMode?
        var structureNameMode: AtlasSearchNameMode?
        var structurePolicy = AtlasSavedStructurePolicy.standard
        var structureNeedle: String?
        var structureAttempt: UInt64 = 0
        var indexGeneration: UInt64?
        var indexPin: String?
        var indexAttempt: UInt64 = 0
        var indexPageBytes: UInt64 = 0
        var queryIndexGeneration: UInt64?
        var queryIndexPin: String?
        var readBytes: UInt64 = 0
        var readCalls: UInt64 = 0
        var refused = false
    }
    let domain = UUID()
    let searchVectors: Bool
    var expressionIndexReceipts = false
    let expansionVectors: Bool
    let imageVectors: Bool
    let headingVectors: Bool
    let longHeading: Bool
    let longOccurrence: Bool
    let lineEncoding: String?
    let lineRange: (UInt64, UInt64)?
    let sourceMemberOverride: Member?
    init(searchVectors: Bool = false, headingVectors: Bool = false, longHeading: Bool = false,
        lineEncoding: String? = nil, lineRange: (UInt64, UInt64)? = nil, expansionVectors: Bool = false,
        imageVectors: Bool = false, sourceMemberOverride: Member? = nil, longOccurrence: Bool = false) {
        precondition(lineEncoding == nil || (["utf8", "utf16le", "utf16be"].contains(lineEncoding!) && !searchVectors && !headingVectors))
        precondition(!expansionVectors || (searchVectors && !headingVectors && lineEncoding == nil))
        precondition(!imageVectors || (!searchVectors && !headingVectors && lineEncoding == nil))
        self.searchVectors = searchVectors; self.expansionVectors = expansionVectors; self.imageVectors = imageVectors
        self.headingVectors = headingVectors; self.longHeading = longHeading; self.longOccurrence = longOccurrence
        self.lineEncoding = lineEncoding; self.lineRange = lineRange
        self.sourceMemberOverride = sourceMemberOverride
    }
    let archiveDigest = String(repeating: "d", count: 64)
    var source: [UInt8] {
        if imageVectors { return [239, 187, 191] + Array("![Captured](logo.png)\n".utf8) }
        if expansionVectors { return [] }
        return Array((headingVectors
            ? "\u{feff}---\ntitle: Saved\n---\n\n[guide](docs/guide.md#caf-%64etails) [again](docs/guide.md) [missing](absent.rs) [empty]()\n"
            : "\u{feff}---\ntitle: Saved\n---\n\n[code](src/lib.rs#L2) [again](src/lib.rs) [missing](absent.rs) [empty]()\n").utf8)
    }
    var sourceDigest: String { imageVectors ? "f516e5137a5d7dece58f380f377c14957965d8536721aea27ff60ad62e67a20c" : expansionVectors
        ? "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855" : headingVectors
        ? "9359955440643a4a2294506051b4cd66f7009333234a8e3f85392495ec5a9a0f"
        : "8591776e77fd8d9050b0a5796da773312c306092c3fc05f22dbe9413cfcff6d3" }
    var headingBytes: [UInt8] {
        if longHeading { return Array(("## " + String(repeating: "A", count: 3000) + "\n").utf8) }
        return Array(("\u{feff}" + String(repeating: "x", count: 200) + "\r\n\r\n## Café Details\r\n\r\nBody.\r\n").utf8)
    }
    var lineBounds: (UInt64, UInt64) { lineRange ?? (lineEncoding == "utf8" ? (7, 9) : (16, 20)) }
    private var lineMember: Member? {
        guard let lineEncoding else { return nil }
        let text = "first\r\n\r\nlet x = 7;\r\nlast\r\n"
        let bytes: [UInt8], digest: String
        switch lineEncoding {
        case "utf8":
            bytes = Array(text.utf8)
            digest = "5cca6e0d05bfa2b08813fc9f5f62c8beef040de0f7898560647e69d4f64d8b02"
        case "utf16le":
            bytes = [255, 254] + text.utf16.flatMap { [UInt8(truncatingIfNeeded: $0), UInt8(truncatingIfNeeded: $0 >> 8)] }
            digest = "b5107653ea8bc775adfd3890c97e0d9af21bd88982e247ae76de4af28529d82a"
        default:
            bytes = [254, 255] + text.utf16.flatMap { [UInt8(truncatingIfNeeded: $0 >> 8), UInt8(truncatingIfNeeded: $0)] }
            digest = "96119d4e760066f18541045ec4e737bf326656b12743530828704edc34ded703"
        }
        return Member(path: Array("src/lib.rs".utf8), display: "src/lib.rs", bytes: bytes, digest: digest, encoding: lineEncoding)
    }
    let rawPath = Array("raw-".utf8) + [UInt8(255)] + Array(".rs".utf8)
    let entered = DispatchSemaphore(value: 0)
    let resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var nextSaved: UInt64 = 40
    private var nextReader: UInt64 = 100
    private var sessions: [UInt64: Session] = [:]
    private var readers: [UInt64: Member] = [:]
    private var documentStates: [UInt64: (generation: UInt64, width: UInt64)] = [:]
    private var displayWidths: [UInt64: UInt64] = [:]
    private var blockedImage = false
    private var log: [String] = []
    private var fault: String?
    private var blocked = false
    private var blockedSearch = false
    private var blockedIndex = false
    private var wrongPage: Set<UInt64> = []

    private func locked<T>(_ body: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return body() }
    var calls: [String] { locked { log } }
    func corruptNext(_ kind: String) { locked { fault = kind } }
    func blockNextHandoff() { locked { blocked = true } }
    func blockNextSearch() { locked { blockedSearch = true } }
    func blockNextIndex() { locked { blockedIndex = true } }
    func blockNextImage() { locked { blockedImage = true } }
    let png: [UInt8] = [137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,1,0,0,0,1,8,6,0,0,0,31,21,196,137,0,0,0,16,73,68,65,84,120,1,1,5,0,250,255,0,255,0,0,255,5,0,1,255,250,92,136,209,0,0,0,0,73,69,78,68,174,66,96,130]
    let pngDigest = "18f4fa5bba0f3aee92c9c6c7b85367a2247e976a9ff46056a06338685487cfc1"
    private var imageMember: Member? {
        imageVectors ? Member(path: Array("logo.png".utf8), display: "logo.png",
            bytes: png, digest: pngDigest, encoding: "unsupported") : nil
    }
    var searchUTF8: [UInt8] { expansionVectors ? [0xc4, 0xb0]
        : longOccurrence ? Array((String(repeating: "K", count: 1024) + "\n").utf8)
        : Array(("é" + String(repeating: "x", count: 200) + "banana\n").utf8) }
    var searchUTF16: [UInt8] {
        if expansionVectors { return [255, 254, 0x30, 0x01] }
        if longOccurrence { return [255, 254] + Array(repeating: [UInt8(0x2a), 0x21], count: 1024).flatMap { $0 } + [10, 0] }
        return [255, 254, 233, 0] + Array(repeating: [UInt8(120), 0], count: 200).flatMap { $0 }
            + [98, 0, 97, 0, 110, 0, 97, 0, 110, 0, 97, 0, 10, 0]
    }
    var members: [Member] {
        [
            Member(path: Array("README.md".utf8), display: "README.md", bytes: source, digest: sourceDigest),
            sourceMemberOverride ?? Member(path: rawPath, display: "raw-\\xff.rs",
                bytes: searchVectors ? searchUTF8 : Array("changed bytes\n".utf8),
                digest: longOccurrence ? "151f326e144244c78b246ab5fbdca63e991763e8be33db20af064913c2fad935"
                    : expansionVectors ? "a65018cffe8e0ed3f3112a79326e4c9718dc498a1f18a3a72f2f77c792c48b70" : searchVectors ? "ec34a752af5a6ce18bfd388bda04c6c9f60b22301b44d413c085507ca994f6cc"
                    : "7c60358cb724c1b671469c5f167cea45a4f70df4e3ac87b79340692e6f17f574"),
            Member(path: Array("skipped.md".utf8), display: "skipped.md",
                bytes: searchVectors ? searchUTF16 : [255],
                digest: longOccurrence ? "d7516ffc1185670a55df06c39862d7edfa9a56d8e699c88a1b374837e3949e85"
                    : expansionVectors ? "138366bfcd2687fbf98b5a0f74101c54efbf1fdda422e4a8de157b57e633ac3b" : searchVectors ? "0896dfbe40292ec212fa69dac19c681c8f56ba79c407cbad6817580762413ecf"
                    : "a8100ae6aa1940d0b663bb31cd466142ebbdbd5187131b92d93818987832eb89",
                encoding: searchVectors ? "utf16le" : "utf8"),
            imageMember ?? lineMember ?? Member(path: Array((headingVectors ? "docs/guide.md" : "src/lib.rs").utf8),
                display: headingVectors ? "docs/guide.md" : "src/lib.rs",
                bytes: headingVectors ? headingBytes : (searchVectors ? [254, 255, 0, 97, 254, 255, 0, 98] : Array("abc".utf8)),
                digest: headingVectors ? (longHeading
                    ? "62f9f79efe4621e0d2707ab9770a46ca345c885c7453d5a20827158ff76b8d33"
                    : "764c4fad3f4ed654c16f17da7c527d4213539d68ca1f13a944eab08c7dd456c9")
                    : (searchVectors ? "c71ff6c5ed08a430f34d4fcd60b2c151d57934c79a6087aa25496d9b06c65cc7"
                    : "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
                encoding: headingVectors ? "utf8" : (searchVectors ? "utf16be" : "utf8")),
            Member(path: Array("unavailable.md".utf8), display: "unavailable.md", bytes: nil, digest: nil)
        ]
    }
    func encode(_ value: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }
    func hex(_ bytes: some Sequence<UInt8>) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
    func path(_ bytes: [UInt8], _ display: String) -> [String: Any] {
        ["encoding": "unix-bytes", "hex": hex(bytes), "display": display]
    }
    func header(_ owner: UInt64, _ command: String) -> [String: Any] {
        ["schema": "fcb.saved-repository/1", "status": "ok", "command": command, "owner": String(owner),
         "archive_digest": archiveDigest, "members_total": "5", "captured_members": "4",
         "discovery_complete": true, "live_root_authority": false, "native_presented": false]
    }
    func memberObject(_ id: UInt64) -> [String: Any] {
        let member = members[Int(id)]
        var out: [String: Any] = ["member": String(id), "file_id": String(id + 1),
            "path": path(member.path, member.display), "observed_bytes": String(member.bytes?.count ?? 99),
            "captured": member.bytes != nil]
        if let digest = member.digest { out["source_digest"] = digest }
        else { out["reason"] = "READ_DENIED" }
        return out
    }
    func memberPage(_ owner: UInt64, start: UInt64, limit: UInt64) -> [String: Any] {
        var out = header(owner, "members")
        let end = min(5, start + limit)
        out["members"] = (start..<end).map(memberObject)
        out["next_offset"] = end < 5 ? String(end) as Any : NSNull()
        return out
    }
    func linkObject(_ id: UInt64) -> [String: Any] {
        let target = headingVectors ? "docs/guide.md" : "src/lib.rs"
        let suffix = headingVectors ? "#caf-%64etails" : "#L2"
        let destination = [1: target + suffix, 2: target, 3: "absent.rs", 4: ""][Int(id)]!
        let captured = id <= 2
        return ["link_id": String(id), "source_member": "0", "source_file_id": "1",
            "source_revision": "1", "source_digest": sourceDigest,
            "source_path": path(Array("README.md".utf8), "README.md"),
            "evidence_range": ["start": "0", "end": String(source.count)],
            "block_index": "0", "source_link_id": String(id), "destination": destination,
            "resolution": captured ? "captured" : (id == 3 ? "missing" : "unresolved"),
            "target_member": captured ? "3" as Any : NSNull(),
            "target_path": captured ? path(Array(target.utf8), target) as Any : NSNull(),
            "target_suffix": id == 1 ? suffix : "",
            "fragment_resolution": id == 1 ? (headingVectors ? "resolved" : (lineEncoding != nil ? "resolved-lines" : "unsupported")) : "none",
            "fragment_slug": id == 1 ? (headingVectors ? "caf-details" : "L2") as Any : NSNull(),
            "target_range": id == 1 && headingVectors ? ["start": "207", "end": "223"] as Any
                : (id == 1 && lineEncoding != nil ? ["start": String(lineBounds.0), "end": String(lineBounds.1)] as Any : NSNull())]
    }
    func relationships(_ owner: UInt64, generation: UInt64, direction: AtlasSavedDirection = .all,
        member: UInt64? = nil, start: UInt64 = 0, limit: UInt64 = 64, preparing: Bool = false) -> [String: Any] {
        var out = header(owner, preparing ? "relationships-prepare" : "relationships")
        let ids: [UInt64]
        switch direction {
        case .all: ids = [1, 2, 3, 4]
        case .outgoing: ids = member == 0 ? [1, 2, 3, 4] : []
        case .incoming: ids = member == 3 ? [1, 2] : []
        case .dependencies, .dependents, .cycle:
            preconditionFailure("Legacy saved fixture does not advertise documentation graph capability")
        }
        let end = min(UInt64(ids.count), start + limit)
        out.merge([
            "relationship_generation": String(generation), "projection": "markdown-document-links",
            "evidence_precision": "whole-captured-markdown-document", "resolver": "fmd-exact-member-v1",
            "extractor": "franken-markdown-d6fbd1d5/document-evidence-v1",
            "completeness_scope": "parsed-document-links-in-saved-manifest",
            "relationships_complete": false, "truncated": false, "markdown_members": headingVectors ? "4" : "3",
            "scanned_markdown_members": headingVectors ? "2" : "1", "unavailable_markdown_members": "1",
            "unsupported_markdown_members": "1", "source_limited_members": "0", "diagnostic_markdown_members": "0",
            "retained_links": "4", "links_seen": "4", "matching_links": String(ids.count),
            "member_bytes_read": String(source.count + members[2].bytes!.count + (headingVectors ? 2 * headingBytes.count : 0)
                + (lineEncoding != nil ? members[3].bytes!.count : 0)),
            "member_read_calls": headingVectors ? "4" : (lineEncoding != nil ? "3" : "2"),
            "retained_source_payload_bytes": "0", "direction": direction.rawValue,
            "filter_member": member.map(String.init) as Any? ?? NSNull(),
            "links": ids[Int(start)..<Int(end)].map(linkObject),
            "next_offset": end < UInt64(ids.count) ? String(end) as Any : NSNull()
        ]) { _, new in new }
        return out
    }
    func info(_ owner: UInt64, path archivePath: String = "/saved/repository.fcbs",
        generation: UInt64? = nil, query: UInt64? = nil, bytes: UInt64 = 0, calls: UInt64 = 0,
        expression: UInt64? = nil, expressionAttempt: UInt64 = 0,
        index: UInt64? = nil, pin: String? = nil, indexAttempt: UInt64 = 0, indexPageBytes: UInt64 = 0,
        structure: UInt64? = nil, structureAttempt: UInt64 = 0) -> [String: Any] {
        var out = header(owner, "info")
        out["archive_path"] = path(Array(archivePath.utf8), archivePath)
        out["accepted_relationship_generation"] = generation.map(String.init) as Any? ?? NSNull()
        out["accepted_query_generation"] = query.map(String.init) as Any? ?? NSNull()
        out["accepted_index_generation"] = index.map(String.init) as Any? ?? NSNull()
        out["last_index_attempt"] = String(indexAttempt)
        if let index, let pin {
            out.merge(indexFields(generation: index, pin: pin)) { _, new in new }
            out["index_page_bytes_read"] = String(indexPageBytes)
        }
        out["accepted_expression_generation"] = expression.map(String.init) as Any? ?? NSNull()
        out["last_expression_attempt"] = String(expressionAttempt)
        out["accepted_structure_generation"] = structure.map(String.init) as Any? ?? NSNull()
        out["last_structure_attempt"] = String(structureAttempt)
        out["initial_archive_bytes_read"] = "2048"; out["directory_reserved_bytes"] = "4096"
        out["member_bytes_read"] = String(bytes); out["member_read_calls"] = String(calls)
        return out
    }
    func indexFields(generation: UInt64, pin: String) -> [String: Any] {
        ["index_generation": String(generation), "index_pin": pin,
         "index_kind": "demand-paged-postings-v1", "index_pin_scope": "page-manifest-envelope-sha256",
         "index_body_verified_on_open": false, "index_members": "5", "index_indexed_files": "3",
         "index_uncovered_files": "1", "index_unavailable_files": "1", "index_file_bytes": "4096",
         "index_manifest_bytes_read": "512", "index_page_bytes_read": "0", "index_page_loads": "0",
         "index_cache_hits": "0", "index_cache_capacity_bytes": "65536"]
    }
    func indexAttachment(_ owner: UInt64, generation: UInt64, pin: String) -> [String: Any] {
        var out = header(owner, "index-attach")
        out.merge(indexFields(generation: generation, pin: pin)) { _, new in new }
        out["last_index_attempt"] = String(generation)
        return out
    }
    /// Fixed "x" matches in the existing raw-name UTF-8 member. These receipts
    /// follow the actually attached fixture index; production engine tests own
    /// literal planning and posting elimination. This member always falls back.
    func modernRegexPage(_ owner: UInt64, request: AtlasSavedRegexRequest) -> String? {
        precondition(!Thread.isMainThread && searchVectors && !expansionVectors && !longOccurrence
            && request.pattern == "x" && request.scope == .member(rawPath))
        return locked {
            guard let session = sessions[owner] else { return nil }
            log.append("regex:\(owner):\(request.generation):\(request.offset)")
            let member = members[1], total: UInt64 = 200
            let skipped = min(request.offset, total), kept = min(request.matches, total - skipped)
            let end = skipped + kept
            let indexed = session.indexGeneration != nil
            let hits: [[String: Any]] = (skipped..<end).map { ordinal in
                ["member_ordinal": "1", "path": path(member.path, member.display),
                 "source_digest": member.digest!, "observed_bytes": String(member.bytes!.count),
                 "occurrence_id": String(ordinal + 1), "scope_occurrence_id": String(ordinal + 1),
                 "original_range": ["start": String(ordinal + 2), "end": String(ordinal + 3)]]
            }
            var out = header(owner, "regex-search")
            out.merge(["query_generation": String(request.generation), "pattern": request.pattern,
                "mode": "decoded-text-regex", "case_sensitive": true,
                "scope": "saved-member", "scope_path_hex": hex(member.path),
                "scope_known_members": "1", "scope_captured_members": "1", "scope_membership_complete": true,
                "match_count_complete": true, "matches_seen": String(total), "retained_hits": String(kept),
                "result_offset": String(request.offset), "skipped_matches": String(skipped),
                "has_more_matches": end < total,
                "next_match_offset": kept > 0 && end < total ? String(end) as Any : NSNull(),
                "files_searched": "1", "byte_limited_files": "0", "decoded_limited_files": "0",
                "work_limited_files": "0", "unsupported_text_files_count": "0",
                "member_payload_bytes_loaded": String(member.bytes!.count), "scanned_input_bytes": String(member.bytes!.count),
                "transitions": "1000", "max_transitions": String(request.transitions),
                "max_scan_bytes": String(request.scanBytes), "max_matches": String(request.matches),
                "index_used": indexed, "strategy": indexed ? "indexed-regex-literal-filter" : "direct-verified-member-scan",
                "index_generation": session.indexGeneration.map { String($0) as Any } ?? NSNull(),
                "index_pin": session.indexPin.map { $0 as Any } ?? NSNull(),
                "index_policy": indexed ? "necessary-exact-literals-with-source-fallback" : "direct-verified-member-scan",
                "index_eligible_files": indexed ? "1" : "0", "index_excluded_files": "0",
                "index_candidate_files": "0", "index_fallback_files": indexed ? "1" : "0", "index_literal_probes": "0",
                "index_posting_list_lookups": "0", "index_posting_entries_visited": "0",
                "index_posting_membership_lookups": "0", "index_page_bytes_read": "0",
                "index_page_loads": "0", "index_cache_hits": "0", "hits": hits] as [String: Any],
                uniquingKeysWith: { _, new in new })
            if let fault, fault.hasPrefix("regex-index-") {
                self.fault = nil
                switch fault {
                case "regex-index-generation": out["index_generation"] = "99"
                case "regex-index-pin": out["index_pin"] = String(repeating: "f", count: 64)
                case "regex-index-downgrade":
                    for key in ["index_generation", "index_pin", "index_policy", "index_eligible_files",
                        "index_excluded_files", "index_candidate_files", "index_fallback_files", "index_literal_probes",
                        "index_posting_list_lookups", "index_posting_entries_visited", "index_posting_membership_lookups",
                        "index_page_bytes_read", "index_page_loads", "index_cache_hits"] {
                        out.removeValue(forKey: key)
                    }
                    out["index_used"] = false; out["strategy"] = "direct-verified-member-scan"
                default: preconditionFailure("Unexpected Regex index fixture fault")
                }
            }
            return encode(out)
        }
    }
    func searchHits(_ needle: String, caseSensitive: Bool = true) -> [QueryHit] {
        // Independent fixed vectors; no substitute matcher or offset inference.
        guard searchVectors else { return [] }
        if expansionVectors {
            guard (!caseSensitive && (needle.utf8.elementsEqual("i".utf8) || needle.utf8.elementsEqual("\u{307}".utf8)))
                || needle.utf8.elementsEqual("\u{130}".utf8) else { return [] }
            return [QueryHit(member: 1, start: 0, end: 2), QueryHit(member: 2, start: 2, end: 4)]
        }
        if !caseSensitive && needle.utf8.elementsEqual("ANA".utf8) { return searchHits("ana") }
        if needle.utf8.elementsEqual("\u{feff}".utf8) { return [QueryHit(member: 3, start: 4, end: 6)] }
        guard needle.utf8.elementsEqual("ana".utf8) else { return [] }
        return [QueryHit(member: 1, start: 203, end: 206), QueryHit(member: 1, start: 205, end: 208),
            QueryHit(member: 2, start: 406, end: 412), QueryHit(member: 2, start: 410, end: 416)]
    }
    func hitObject(_ id: UInt64, needle: String = "ana", caseSensitive: Bool = true) -> [String: Any] {
        let hit = searchHits(needle, caseSensitive: caseSensitive)[Int(id - 1)], member = members[Int(hit.member)]
        return ["hit_id": String(id), "member": String(hit.member), "file_id": String(hit.member + 1),
            "source_revision": String(hit.member + 1), "source_digest": member.digest!,
            "path": path(member.path, member.display),
            "original_range": ["start": String(hit.start), "end": String(hit.end)]]
    }
    func searchPage(_ owner: UInt64, generation: UInt64, needle: String = "ana",
        start: UInt64 = 0, limit: UInt64 = 64, searching: Bool = false,
        index: UInt64? = nil, pin: String? = nil, countAllMatches: Bool? = nil,
        caseSensitive: Bool = true) -> [String: Any] {
        var out = header(owner, searching ? "search" : "results")
        let hits = searchHits(needle, caseSensitive: caseSensitive), end = min(UInt64(hits.count), start + limit)
        let sourceBytes = members.compactMap(\.bytes).reduce(0) { $0 + $1.count }
        out.merge(["query_generation": String(generation), "needle": needle,
            "index_generation": index.map(String.init) as Any? ?? NSNull(), "index_pin": pin as Any? ?? NSNull(),
            "mode": caseSensitive ? "exact-decoded-literal" : "unicode-lowercase-literal",
            "case_sensitive": caseSensitive, "index_used": index != nil,
            "index_policy": index == nil ? "direct-verified-member-scan"
                : caseSensitive ? "exact-compatible-postings" : "ascii-case-variants-with-source-fallback",
            "search_complete": false, "truncated": false, "retained_hits": String(hits.count),
            "matches_seen": String(hits.count), "unavailable_files": "1", "unsupported_files": "0",
            "member_bytes_read": String(sourceBytes), "member_read_calls": "4",
            "scanned_bytes": String(sourceBytes), "peak_source_bytes": String(members.compactMap(\.bytes).map(\.count).max() ?? 0),
            "index_eliminated_files": index == nil ? "0" : "1", "fallback_files": index == nil ? "0" : "2",
            "posting_entries_visited": index == nil ? "0" : "3",
            "retained_source_payload_bytes": "0",
            "hits": (start..<end).map { hitObject($0 + 1, needle: needle, caseSensitive: caseSensitive) },
            "next_offset": end < UInt64(hits.count) ? String(end) as Any : NSNull()
        ]) { _, new in new }
        if let countAllMatches {
            out["count_all_matches"] = countAllMatches; out["matches_seen_exact"] = false
            out["max_matches"] = "4096"
            out["matching_files"] = String(Set(hits.map(\.member)).count)
            out["retained_matching_files"] = out["matching_files"]
        }
        return out
    }
    func expressionPrimary(_ query: String) -> String {
        switch query {
        case "ANA +BANANA -UNSAFE": return "ANA"
        case "i +i -absent": return "i"
        case "\u{307} +i -absent": return "\u{307}"
        default: return "ana"
        }
    }
    /// Fixed protocol evidence: use a source-fallback-only attached index so
    /// existing member and predicate vectors remain unchanged. Engine tests own
    /// posting elimination and whole-member expression evaluation.
    func expressionIndexFields(generation: UInt64?, pin: String?, loaded: UInt64, caseSensitive: Bool) -> [String: Any] {
        ["index_used": generation != nil, "index_generation": generation.map { String($0) as Any } ?? NSNull(),
         "index_pin": pin.map { $0 as Any } ?? NSNull(),
         "index_policy": generation == nil ? "direct-verified-member-scan"
            : caseSensitive ? "exact-compatible-postings" : "ascii-case-variants-with-source-fallback",
         "index_eliminated_files": "0", "index_candidates": "0", "fallback_files": generation == nil ? "0" : String(loaded),
         "posting_list_lookups": "0", "posting_entries_visited": "0", "posting_membership_lookups": "0",
         "posting_cursor_complete": generation != nil && loaded > 0]
    }
    func expressionPage(_ owner: UInt64, generation: UInt64, query: String = "ana +banana -unsafe",
        start: UInt64 = 0, limit: UInt64 = 64, countAllMatches: Bool? = nil,
        caseSensitive: Bool = true) -> [String: Any] {
        // Fixed protocol vectors. The production Rust tests own grammar and
        // predicate evaluation; this fixture does not implement either.
        let filtered = query == "ana path:raw"
        let primary = expressionPrimary(query)
        let hits = searchHits(primary, caseSensitive: caseSensitive)
        let count = UInt64(filtered ? min(2, hits.count) : hits.count)
        let sourceBytes = filtered ? members[1].bytes!.count : members.compactMap(\.bytes).reduce(0) { $0 + $1.count }
        let end = min(count, start + limit)
        var out = header(owner, "expression")
        out.merge([
            "selection_namespace": "saved-expression", "expression_generation": String(generation),
            "expression": query, "primary_needle": primary, "predicate_scope": "whole-captured-member",
            "case_sensitive": caseSensitive,
            "mode": caseSensitive ? "decoded-text-expression" : "unicode-lowercase-expression",
            "normalization": "exact", "index_used": false, "index_policy": "direct-verified-member-scan",
            "state": "complete", "complete": filtered, "matches_seen_exact": filtered, "truncated": false,
            "required_terms": filtered ? "0" : "1", "excluded_terms": filtered ? "0" : "1",
            "max_hits": "4096", "max_scan_bytes": "67108864", "retained_hits": String(count), "matches_seen": String(count),
            "metadata_examined": "5", "scope_files": filtered ? "1" : "5", "metadata_excluded": filtered ? "4" : "0",
            "unavailable_files": filtered ? "0" : "1", "unsupported_files": "0", "members_loaded": filtered ? "1" : "4",
            "member_bytes_read": String(sourceBytes), "member_read_calls": filtered ? "1" : "4",
            "loaded_bytes": String(sourceBytes), "peak_source_bytes": String(filtered ? sourceBytes : members.compactMap(\.bytes).map(\.count).max()!),
            "predicate_scans": filtered ? "0" : "8", "predicate_rejections": filtered ? "0" : "2",
            "primary_scans": filtered ? "1" : "2", "scanned_bytes": String(filtered ? sourceBytes : sourceBytes * 2 + searchUTF8.count + searchUTF16.count),
            "retained_source_payload_bytes": "0",
            "hits": (start..<end).map { hitObject($0 + 1, needle: primary, caseSensitive: caseSensitive) },
            "next_offset": end < count ? String(end) as Any : NSNull()
        ]) { _, next in next }
        if let countAllMatches {
            out["count_all_matches"] = countAllMatches
            out["matching_files"] = String(Set(hits.prefix(Int(count)).map(\.member)).count)
            out["retained_matching_files"] = out["matching_files"]
        }
        if expressionIndexReceipts {
            let session = sessions[owner]
            out.merge(expressionIndexFields(generation: session?.expressionIndexGeneration, pin: session?.expressionIndexPin,
                loaded: filtered ? 1 : 4, caseSensitive: caseSensitive)) { _, next in next }
        }
        return out
    }
    var occurrenceNeedle: String { longOccurrence ? String(repeating: "K", count: 1024)
        : "é" + String(repeating: "x", count: 200) + "banana" }
    func structureHits(_ mode: AtlasSavedSearchMode, needle: String, caseSensitive: Bool = true) -> [QueryHit] {
        // Fixed producer vectors; this fixture does not parse declarations,
        // Markdown or identifier tokens. The shared Rust suites own extraction.
        switch mode {
        case .symbols:
            guard searchVectors, needle == "banana" || needle == "crate::banana" else { return [] }
            return [QueryHit(member: 1, start: 202, end: 208)]
        case .headings:
            guard headingVectors, (needle == (longHeading ? "A" : "Café") || (!longHeading && needle == "CAFÉ")) else { return [] }
            return [QueryHit(member: 3, start: longHeading ? 0 : 207, end: longHeading ? 3003 : 223)]
        case .occurrences:
            // Fixed exact/lowercase producer queries, independent of native matching.
            let uppercase = longOccurrence ? String(repeating: "K", count: 1024)
                : "É" + String(repeating: "X", count: 200) + "BANANA"
            guard searchVectors, needle.utf8.elementsEqual(occurrenceNeedle.utf8)
                || (!caseSensitive && needle.utf8.elementsEqual(uppercase.utf8)) else { return [] }
            return longOccurrence ? [QueryHit(member: 1, start: 0, end: 3072), QueryHit(member: 2, start: 2, end: 2050)]
                : [QueryHit(member: 1, start: 0, end: 208), QueryHit(member: 2, start: 2, end: 416)]
        case .literal, .hexBytes, .regex, .expression: return []
        }
    }
    func structureObject(_ mode: AtlasSavedSearchMode, hit: QueryHit) -> [String: Any] {
        let name: String, kind: String, language: String, slug: Any
        switch mode {
        case .symbols:
            name = "crate::banana"; kind = "function"; language = "rust"; slug = NSNull()
        case .headings:
            name = longHeading ? String(repeating: "A", count: 3000) : "Café Details"
            kind = "heading"; language = "markdown"
            slug = longHeading ? String(repeating: "a", count: 3000) : "caf-details"
        case .occurrences:
            name = occurrenceNeedle; kind = "identifier-occurrence"; language = "text"; slug = NSNull()
        case .literal, .hexBytes, .regex, .expression: preconditionFailure("non-structural fixture")
        }
        return ["name": name, "kind": kind, "language": language, "candidate_id": "1",
            "heading_slug": slug, "evidence_level": mode.structure!.evidence,
            "evidence_range": ["start": String(hit.start), "end": String(mode == .symbols ? 209 : hit.end)]]
    }
    func structureHitObject(_ id: UInt64, mode: AtlasSavedSearchMode, needle: String,
        caseSensitive: Bool = true) -> [String: Any] {
        let hit = structureHits(mode, needle: needle, caseSensitive: caseSensitive)[Int(id - 1)], member = members[Int(hit.member)]
        return ["hit_id": String(id), "member": String(hit.member), "file_id": String(hit.member + 1),
            "source_revision": String(hit.member + 1), "source_digest": member.digest!,
            "path": path(member.path, member.display),
            "original_range": ["start": String(hit.start), "end": String(hit.end)],
            "structure": structureObject(mode, hit: hit)]
    }
    func structurePage(_ owner: UInt64, generation: UInt64, mode: AtlasSavedSearchMode = .symbols,
        nameMode: AtlasSearchNameMode = .contains, needle: String = "banana", start: UInt64 = 0,
        limit: UInt64 = 64, policy: AtlasSavedStructurePolicy = .standard) -> [String: Any] {
        let hits = structureHits(mode, needle: needle, caseSensitive: policy.caseSensitive)
        let end = min(UInt64(hits.count), start + limit)
        let indices: [Int] = mode == .symbols ? [1] : (mode == .headings ? [0, 2, 3] : [0, 1, 2, 3])
        let bytes = indices.compactMap { members[$0].bytes }.reduce(0) { $0 + $1.count }
        let searched = mode == .symbols ? 1 : (mode == .headings ? 2 : 4)
        let unsupported = mode == .symbols ? 3 : (mode == .headings ? 2 : 0)
        let metadata = hits.reduce(0) { total, hit in
            let object = structureObject(mode, hit: hit)
            return total + (object["name"] as! String).utf8.count + ((object["heading_slug"] as? String)?.utf8.count ?? 0)
        }
        var out = header(owner, "structure")
        out.merge([
            "selection_namespace": "saved-structure", "structure_generation": String(generation),
            "needle": needle, "mode": mode.structure!.wireMode, "requested_mode": mode.rawValue,
            "realized_mode": mode.structure!.evidence, "evidence_level": mode.structure!.evidence,
            "semantic_complete": false, "name_case": policy.caseSensitive ? "sensitive" : "unicode-lowercase",
            "case_sensitive": policy.caseSensitive, "count_all_matches": policy.countAllMatches, "name_mode": nameMode.rawValue,
            "scope": "whole-saved-archive", "completeness_basis": "admitted-extraction-processing",
            "index_used": false, "index_policy": "direct-verified-member-extraction",
            "state": "complete", "complete": false, "matches_seen_exact": false, "truncated": false,
            "max_hits": "4096", "max_source_bytes": "67108864",
            "retained_hits": String(hits.count), "matches_seen": String(hits.count),
            "members_visited": "5", "members_loaded": String(indices.count), "files_searched": String(searched),
            "unsupported_files": String(unsupported), "unavailable_files": "1",
            "source_limited_files": "0", "extraction_limited_files": "0", "metadata_omitted": "0",
            "loaded_bytes": String(bytes), "peak_source_bytes": String(indices.compactMap { members[$0].bytes?.count }.max()!),
            "metadata_bytes": String(metadata), "member_bytes_read": String(bytes), "member_read_calls": String(indices.count),
            "retained_source_payload_bytes": "0",
            "hits": (start..<end).map { structureHitObject($0 + 1, mode: mode, needle: needle,
                caseSensitive: policy.caseSensitive) },
            "next_offset": end < UInt64(hits.count) ? String(end) as Any : NSNull()
        ]) { _, next in next }
        if mode == .occurrences {
            out["includes_comments_and_literals"] = true; out["compiler_resolved"] = false
            out["token_policy"] = "ascii-alphanumeric-underscore-dollar-plus-nonascii-nonwhitespace-noncontrol-v1"
            out["name_syntax"] = "single-token-no-leading-ascii-digit"; out["unicode_normalization"] = "none"
        }
        return out
    }
    private func readerHeader(_ owner: UInt64, member: Member, command: String) -> [String: Any] {
        ["schema": "fcb.reader-session/1", "status": "ok", "command": command, "owner": String(owner),
         "file_id": "1", "source_revision": "1", "captured_bytes": String(member.bytes!.count), "encoding": member.encoding,
         "path": path(member.path, member.display), "capture_origin": "host-supplied", "capture_sha256": member.digest!,
         "additional_source_bytes_read": "0", "native_presented": false]
    }
    private func readerInfo(_ owner: UInt64, member: Member) -> [String: Any] {
        var out = readerHeader(owner, member: member, command: "info")
        out["initial_source_bytes_read"] = "0"; out["initial_read_calls"] = "0"
        out["accepted_query_generation"] = NSNull(); out["accepted_outline_generation"] = NSNull()
        out["accepted_document_generation"] = NSNull()
        return out
    }
    private func window(_ owner: UInt64, member: Member, offset: UInt64, limit: UInt64) -> [String: Any] {
        let bytes = member.bytes!, end = min(UInt64(bytes.count), offset + limit)
        // The real extent decoder excludes a recognized file BOM from its
        // visible range while retaining the original requested byte range.
        // These fixed vectors otherwise use scalar-aligned window boundaries.
        let header: UInt64
        if member.encoding == "utf8" && bytes.starts(with: [0xef, 0xbb, 0xbf]) { header = 3 }
        else if member.encoding == "utf16le" && bytes.starts(with: [0xff, 0xfe]) { header = 2 }
        else if member.encoding == "utf16be" && bytes.starts(with: [0xfe, 0xff]) { header = 2 }
        else { header = 0 }
        let visibleStart = max(offset, header), visibleEnd = max(end, visibleStart)
        let raw = bytes[Int(visibleStart)..<Int(visibleEnd)]
        var out = readerHeader(owner, member: member, command: "window")
        out["requested_original_range"] = ["start": String(offset), "end": String(end)]
        out["visible_range"] = ["start": String(visibleStart), "end": String(visibleEnd)]
        out["text_kind"] = "logical-captured-text-not-shaped"
        // Fixture text decoding does not derive match coordinates: every hit
        // range and witness comes from the fixed transport vectors above.
        if member.encoding == "utf16le" || member.encoding == "utf16be" {
            out["text"] = String(data: Data(raw),
                encoding: member.encoding == "utf16le" ? .utf16LittleEndian : .utf16BigEndian)!
            out["has_replacements"] = false
        } else {
            out["text"] = String(decoding: raw, as: UTF8.self)
            out["has_replacements"] = String(bytes: raw, encoding: .utf8) == nil
        }
        out["original_hex"] = hex(raw)
        out["range_limited"] = false
        out["boundaries_adjusted"] = visibleStart != offset || visibleEnd != end
        out["first_physical_line"] = NSNull(); out["selection"] = NSNull()
        out["next_offset"] = visibleEnd < UInt64(bytes.count) ? String(visibleEnd) as Any : NSNull()
        return out
    }
    private func handoff(_ saved: UInt64, reader: UInt64, ordinal: UInt64,
        generation: UInt64?, link: UInt64?, side: AtlasSavedLinkSide?,
        query: UInt64? = nil, hitID: UInt64? = nil, expression: UInt64? = nil,
        structure: UInt64? = nil) -> String? {
        let member = members[Int(ordinal)]
        guard let bytes = member.bytes else { return nil }
        readers[reader] = member
        log.append("handoff:\(reader)")
        var out = header(saved, generation == nil ? "open-reader" : "relationships-open-reader")
        var nested = readerInfo(reader, member: member)
        out["member"] = String(ordinal); out["file_id"] = String(ordinal + 1); out["source_revision"] = String(ordinal + 1)
        out["source_digest"] = member.digest!; out["source_observation"] = "verified-saved-member"
        out["live_source_reopened"] = false; out["member_bytes_read"] = String(bytes.count); out["member_read_calls"] = "1"
        out["selection"] = side == .evidence ? ["start": "0", "end": String(bytes.count)] as Any : NSNull()
        out["reader_owner"] = String(reader)
        var windowStart: UInt64 = 0, windowBytes: UInt64 = 16 * 1024
        if let query, let hitID, let session = sessions[saved], let needle = session.needle {
            let hit = searchHits(needle, caseSensitive: session.caseSensitive)[Int(hitID - 1)]
            let original = Array(bytes[Int(hit.start)..<Int(hit.end)])
            let spelling: String
            if member.encoding == "utf8" { spelling = String(decoding: original, as: UTF8.self) }
            else {
                let units = stride(from: 0, to: original.count, by: 2).map { offset in
                    member.encoding == "utf16le"
                        ? UInt16(original[offset]) | UInt16(original[offset + 1]) << 8
                        : UInt16(original[offset]) << 8 | UInt16(original[offset + 1])
                }
                spelling = String(decoding: units, as: UTF16.self)
            }
            out["selection"] = ["query_generation": String(query), "hit_id": String(hitID),
                "case_sensitive": session.caseSensitive,
                "mode": session.caseSensitive ? "exact-decoded-literal" : "unicode-lowercase-literal", "text": spelling,
                "domain": "original-source-bytes", "original_range": ["start": String(hit.start), "end": String(hit.end)],
                "original_hex": hex(original)]
            windowStart = hit.start - min(hit.start, 132)
            windowBytes = max(4, min(UInt64(bytes.count), hit.end + 132) - windowStart)
        }
        if let expression, let hitID, let session = sessions[saved], let query = session.expression {
            let primary = expressionPrimary(query)
            let hit = searchHits(primary, caseSensitive: session.expressionCaseSensitive)[Int(hitID - 1)]
            let original = Array(bytes[Int(hit.start)..<Int(hit.end)])
            let spelling: String
            if member.encoding == "utf8" { spelling = String(decoding: original, as: UTF8.self) }
            else {
                let units = stride(from: 0, to: original.count, by: 2).map { offset in
                    member.encoding == "utf16le"
                        ? UInt16(original[offset]) | UInt16(original[offset + 1]) << 8
                        : UInt16(original[offset]) << 8 | UInt16(original[offset + 1])
                }
                spelling = String(decoding: units, as: UTF16.self)
            }
            let mode = session.expressionCaseSensitive ? "decoded-text-expression" : "unicode-lowercase-expression"
            out["command"] = "expression-open-reader"
            out["selection_namespace"] = "saved-expression"; out["expression_generation"] = String(expression)
            out["primary_needle"] = primary
            out["case_sensitive"] = session.expressionCaseSensitive; out["mode"] = mode; out["normalization"] = "exact"
            if expressionIndexReceipts {
                out.merge(expressionIndexFields(generation: session.expressionIndexGeneration, pin: session.expressionIndexPin,
                    loaded: query == "ana path:raw" ? 1 : 4, caseSensitive: session.expressionCaseSensitive)) { _, next in next }
            }
            out["selection"] = ["expression_generation": String(expression), "hit_id": String(hitID),
                "case_sensitive": session.expressionCaseSensitive, "mode": mode, "normalization": "exact", "text": spelling,
                "domain": "original-source-bytes", "original_range": ["start": String(hit.start), "end": String(hit.end)],
                "original_hex": hex(original)]
            windowStart = hit.start - min(hit.start, 132)
            windowBytes = max(4, min(UInt64(bytes.count), hit.end + 132) - windowStart)
        }
        if let structure, let hitID, let session = sessions[saved], let mode = session.structureMode,
            let nameMode = session.structureNameMode, let needle = session.structureNeedle {
            let hit = structureHits(mode, needle: needle, caseSensitive: session.structurePolicy.caseSensitive)[Int(hitID - 1)]
            out["command"] = "structure-open-reader"; out["selection_namespace"] = "saved-structure"
            out["structure_generation"] = String(structure); out["needle"] = needle
            out["requested_mode"] = mode.rawValue; out["name_mode"] = nameMode.rawValue
            out["case_sensitive"] = session.structurePolicy.caseSensitive; out["count_all_matches"] = session.structurePolicy.countAllMatches
            out["name_case"] = session.structurePolicy.caseSensitive ? "sensitive" : "unicode-lowercase"
            out["structure"] = structureObject(mode, hit: hit)
            out["selection"] = ["structure_generation": String(structure), "hit_id": String(hitID),
                "domain": "original-source-bytes", "original_range": ["start": String(hit.start), "end": String(hit.end)],
                "original_hex": hit.end - hit.start <= 2048 ? hex(bytes[Int(hit.start)..<Int(hit.end)]) as Any : NSNull()]
            windowStart = hit.start - min(hit.start, 132)
            windowBytes = hit.end - hit.start <= 2048
                ? max(4, min(UInt64(bytes.count), hit.end + 132) - windowStart) : 16 * 1024
        }
        if let generation, let link, let side {
            out["relationship_generation"] = String(generation); out["link_id"] = String(link); out["side"] = side.rawValue
            out["offset"] = "0"; out["evidence_precision"] = "whole-captured-markdown-document"
            let accepted = linkObject(link)
            for field in ["fragment_resolution", "fragment_slug", "target_range"] { out[field] = accepted[field] }
            if headingVectors && link == 1 && side == .target {
                out["offset"] = "207"; out["selection"] = accepted["target_range"]
                windowStart = 79
            }
            if lineEncoding != nil && link == 1 && side == .target {
                out["offset"] = String(lineBounds.0); out["selection"] = accepted["target_range"]
                windowStart = lineBounds.0 > 128 ? lineBounds.0 - 128 : 0
            }
        }
        if let fault {
            self.fault = nil
            switch fault {
            case "lost": return nil // Destination accepted before a missing receipt.
            case "owner": out["owner"] = String(saved + 1)
            case "archive": out["archive_digest"] = String(repeating: "e", count: 64)
            case "generation": out["relationship_generation"] = String((generation ?? 0) + 1)
            case "selection": out["selection"] = ["start": "1", "end": String(bytes.count)]
            case "heading-range": out["target_range"] = ["start": "208", "end": "223"]
            case "heading-offset": out["offset"] = "0"
            case "heading-slug": out["fragment_slug"] = "caf-other"
            case "heading-resolution": out["fragment_resolution"] = "missing-heading"
            case "digest": out["source_digest"] = String(repeating: "e", count: 64)
            case "live": out["live_source_reopened"] = true
            case "nested-owner": nested["owner"] = "999"
            case "nested-path": nested["path"] = path(Array("another.rs".utf8), member.display)
            case "inherited-query": nested["accepted_query_generation"] = "1"
            case "many-read-calls": out["member_read_calls"] = "1024" // Interrupted reads can exceed source length.
            case "page-bytes": wrongPage.insert(reader)
            case "structure-count": out["count_all_matches"] = !(out["count_all_matches"] as! Bool)
            case "structure-case": out["case_sensitive"] = !(out["case_sensitive"] as! Bool)
            case "structure-namespace": out["selection_namespace"] = "saved-expression"
            case "structure-generation": out["structure_generation"] = String((structure ?? 0) + 1)
            case "structure-mode": out["requested_mode"] = "symbols"
            case "structure-name-mode": out["name_mode"] = "prefix"
            case "structure-needle": out["needle"] = "different"
            case "structure-witness":
                var witness = out["structure"] as! [String: Any]
                witness["evidence_level"] = "compiler-resolved"
                out["structure"] = witness
            case "structure-selection":
                var selected = out["selection"] as! [String: Any]
                selected["query_generation"] = selected.removeValue(forKey: "structure_generation")
                out["selection"] = selected
            case "structure-large-hex":
                var selected = out["selection"] as! [String: Any]
                selected["original_hex"] = ""
                out["selection"] = selected
            case "expression-namespace": out["selection_namespace"] = "saved-literal"
            case "expression-generation": out["expression_generation"] = String((expression ?? 0) + 1)
            case "expression-primary": out["primary_needle"] = "banana"
            case "expression-index-generation": out["index_generation"] = "99"
            case "expression-index-pin": out["index_pin"] = String(repeating: "b", count: 64)
            case "expression-index-counter": out["posting_entries_visited"] = "1"
            case "expression-index-omitted": out.removeValue(forKey: "index_candidates")
            case "expression-index-downgrade":
                for key in ["index_generation", "index_pin", "index_eliminated_files", "index_candidates", "fallback_files",
                    "posting_list_lookups", "posting_entries_visited", "posting_membership_lookups", "posting_cursor_complete"] {
                    out.removeValue(forKey: key)
                }
                out["index_used"] = false; out["index_policy"] = "direct-verified-member-scan"
            case "expression-reader-case": out["case_sensitive"] = true
            case "expression-reader-mode": out["mode"] = "decoded-text-expression"
            case "expression-reader-normalization": out["normalization"] = "nfc"
            case "expression-reader-policy-missing":
                for field in ["case_sensitive", "mode", "normalization"] { out.removeValue(forKey: field) }
            case "expression-selection":
                var selected = out["selection"] as! [String: Any]
                selected["query_generation"] = selected.removeValue(forKey: "expression_generation")
                out["selection"] = selected
            case "hit-case", "hit-mode", "hit-text", "hit-text-missing", "hit-policy-missing", "hit-normalization":
                var selected = out["selection"] as! [String: Any]
                switch fault {
                case "hit-case": selected["case_sensitive"] = true
                case "hit-mode": selected["mode"] = "exact-decoded-literal"
                case "hit-text": selected["text"] = "ANA"
                case "hit-text-missing": selected.removeValue(forKey: "text")
                case "hit-normalization": selected["normalization"] = "nfc"
                default:
                    for field in ["case_sensitive", "mode", "text"] { selected.removeValue(forKey: field) }
                }
                out["selection"] = selected
            case "hit-generation", "hit-id", "hit-domain", "hit-range", "hit-hex":
                var selected = out["selection"] as! [String: Any]
                switch fault {
                case "hit-generation": selected["query_generation"] = String((query ?? 0) + 1)
                case "hit-id": selected["hit_id"] = String((hitID ?? 0) + 1)
                case "hit-domain": selected["domain"] = "decoded-text"
                case "hit-range": selected["original_range"] = ["start": "0", "end": "3"]
                default: selected["original_hex"] = "000000"
                }
                out["selection"] = selected
            case "hit-context": windowStart = 0; windowBytes = 16 * 1024
            default: preconditionFailure("unexpected handoff fault")
            }
        }
        out["reader"] = nested
        out["window"] = window(reader, member: member, offset: windowStart, limit: windowBytes)
        return encode(out)
    }
    var savedTransport: AtlasSavedTransport {
        AtlasSavedTransport(create: { [self] in locked {
            let id = nextSaved; nextSaved += 1; log.append("saved-create:\(id)"); return id
        } }, run: { [self] handle, request in
            precondition(!Thread.isMainThread)
            switch request {
            case .openMember, .openRelationship, .openHit, .openExpressionHit, .openStructureHit:
                let pause = locked { let value = blocked; blocked = false; return value }
                if pause { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
            case .search, .countedSearch, .matchingSearch, .expressionSearch, .countedExpressionSearch,
                 .matchingExpressionSearch, .structureSearch:
                let pause = locked { let value = blockedSearch; blockedSearch = false; return value }
                if pause { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
            case .attachIndex, .detachIndex:
                let pause = locked { let value = blockedIndex; blockedIndex = false; return value }
                if pause { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
            default: break
            }
            return locked {
                switch request {
                case .open(let path):
                    log.append("open:\(handle)")
                    let refused = fault == "open"
                    let lostReply = fault == "open-reply"
                    if refused || lostReply { fault = nil }
                    sessions[handle] = Session(path: path, refused: refused)
                    return refused || lostReply ? nil : encode(info(handle, path: path))
                case .info:
                    log.append("info:\(handle)")
                    guard let session = sessions[handle], !session.refused else { return nil }
                    if fault == "index-info" { fault = nil; return nil }
                    return encode(info(handle, path: session.path, generation: session.generation, query: session.queryGeneration,
                        bytes: session.readBytes, calls: session.readCalls, expression: session.expressionGeneration,
                        expressionAttempt: session.expressionAttempt, index: session.indexGeneration,
                        pin: session.indexPin, indexAttempt: session.indexAttempt, indexPageBytes: session.indexPageBytes,
                        structure: session.structureGeneration, structureAttempt: session.structureAttempt))
                case .attachIndex(let generation, let path, let pin):
                    log.append("index-attach:\(handle):\(generation):\(path)")
                    guard var session = sessions[handle], generation > session.indexAttempt else { return nil }
                    session.indexAttempt = generation
                    if fault == "index-refused" {
                        fault = nil; sessions[handle] = session
                        return encode(["schema": "fcb.saved-repository/1", "status": "error", "owner": String(handle),
                            "error": ["code": "SNAPSHOT_INDEX_PIN_MISMATCH"]])
                    }
                    session.indexGeneration = generation; session.indexPin = pin; session.indexPageBytes = 0
                    sessions[handle] = session
                    if fault == "index-lost" { fault = nil; return nil }
                    if fault == "index-unknown" { fault = "index-info"; return nil }
                    return encode(indexAttachment(handle, generation: generation, pin: pin))
                case .detachIndex(let generation):
                    log.append("index-detach:\(handle):\(generation)")
                    guard var session = sessions[handle], generation > session.indexAttempt else { return nil }
                    session.indexAttempt = generation; session.indexGeneration = nil; session.indexPin = nil
                    sessions[handle] = session
                    if fault == "index-detach-lost" { fault = nil; return nil }
                    if fault == "index-unknown" { fault = "index-info"; return nil }
                    var out = header(handle, "index-detach")
                    out["accepted_index_generation"] = NSNull(); out["last_index_attempt"] = String(generation)
                    return encode(out)
                case .members(let start, let limit):
                    guard sessions[handle] != nil, start <= 5 else { return nil }
                    log.append("members:\(handle):\(start):\(limit)")
                    var page = memberPage(handle, start: start, limit: limit)
                    if limit == 1, fault == "metadata" {
                        fault = nil
                        var rows = page["members"] as! [[String: Any]]
                        rows[0]["source_digest"] = String(repeating: "e", count: 64)
                        page["members"] = rows
                    }
                    return encode(page)
                case .prepareRelationships(let generation, let links, let bytes):
                    precondition(links == 4096 && bytes == AtlasSavedWire.relationshipBytes)
                    log.append("prepare:\(handle):\(generation)")
                    guard var session = sessions[handle] else { return nil }
                    if fault == "build" { fault = nil; return nil }
                    session.generation = generation
                    session.readBytes += UInt64(source.count + members[2].bytes!.count
                        + (headingVectors ? 2 * headingBytes.count : 0) + (lineEncoding != nil ? members[3].bytes!.count : 0))
                    session.readCalls += headingVectors ? 4 : (lineEncoding != nil ? 3 : 2)
                    sessions[handle] = session
                    if fault == "build-lost" { fault = nil; return nil }
                    return encode(relationships(handle, generation: generation, preparing: true))
                case .relationships(let generation, let direction, let member, let start, let limit):
                    log.append("links:\(handle):\(generation):\(direction.rawValue):\(start)")
                    guard sessions[handle]?.generation == generation else { return nil }
                    var page = relationships(handle, generation: generation, direction: direction,
                        member: member, start: start, limit: limit)
                    if direction == .outgoing, let fault, fault.hasPrefix("document-link-") {
                        self.fault = nil
                        if fault == "document-link-omitted" {
                            page["links"] = [[String: Any]](); page["matching_links"] = "0"; page["next_offset"] = NSNull()
                        } else {
                            var rows = page["links"] as! [[String: Any]]
                            switch fault {
                            case "document-link-occurrence": rows[0]["source_link_id"] = "10"
                            case "document-link-block": rows[0]["block_index"] = "1"
                            case "document-link-destination": rows[0]["destination"] = "other.rs#L2"
                            case "document-link-digest": rows[0]["source_digest"] = String(repeating: "e", count: 64)
                            case "document-link-path": rows[0]["source_path"] = path(Array("OTHER.md".utf8), "README.md")
                            case "document-link-range": rows[0]["evidence_range"] = ["start": "0", "end": String(source.count - 1)]
                            default: preconditionFailure("unexpected document lookup fault")
                            }
                            page["links"] = rows
                        }
                    }
                    return encode(page)
                case .openMember(let reader, let member):
                    guard sessions[handle] != nil, member < 5 else { return nil }
                    return handoff(handle, reader: reader, ordinal: member, generation: nil, link: nil, side: nil)
                case .openRelationship(let reader, let generation, let link, let side):
                    guard sessions[handle]?.generation == generation, (1...4).contains(link),
                          side == .evidence || link <= 2 else { return nil }
                    return handoff(handle, reader: reader, ordinal: side == .evidence ? 0 : 3,
                        generation: generation, link: link, side: side)
                case .search(let generation, let needle, let matches),
                     .countedSearch(let generation, let needle, let matches),
                     .matchingSearch(let generation, let needle, _, _, let matches):
                    precondition(matches == 4096)
                    let caseSensitive: Bool, countAllMatches: Bool
                    switch request {
                    case .matchingSearch(_, _, let matching, let counting, _):
                        caseSensitive = matching; countAllMatches = counting
                    case .countedSearch: caseSensitive = true; countAllMatches = true
                    default: caseSensitive = true; countAllMatches = false
                    }
                    log.append("search:\(handle):\(generation):\(needle)")
                    guard var session = sessions[handle] else { return nil }
                    if fault == "search" { fault = nil; return nil }
                    if fault == "index-page-failed" {
                        fault = nil; session.indexPageBytes += 16; sessions[handle] = session
                        return encode(["schema": "fcb.saved-repository/1", "status": "error", "owner": String(handle),
                            "error": ["code": "PAGED_INDEX_CHANGED_PAGE"]])
                    }
                    session.queryGeneration = generation; session.needle = needle
                    session.caseSensitive = caseSensitive; session.countAllMatches = countAllMatches
                    session.queryIndexGeneration = session.indexGeneration
                    session.queryIndexPin = session.indexPin
                    session.readBytes += UInt64(members.compactMap(\.bytes).reduce(0) { $0 + $1.count }); session.readCalls += 4
                    sessions[handle] = session
                    if fault == "search-lost" { fault = nil; return nil }
                    return encode(searchPage(handle, generation: generation, needle: needle, searching: true,
                        index: session.queryIndexGeneration, pin: session.queryIndexPin,
                        countAllMatches: session.countAllMatches, caseSensitive: session.caseSensitive))
                case .results(let generation, let start, let limit):
                    log.append("results:\(handle):\(generation):\(start)")
                    guard let session = sessions[handle], session.queryGeneration == generation, let needle = session.needle else { return nil }
                    if fault == "results" { fault = nil; return nil }
                    var page = searchPage(handle, generation: generation, needle: needle, start: start, limit: limit,
                        index: session.queryIndexGeneration, pin: session.queryIndexPin,
                        countAllMatches: session.countAllMatches, caseSensitive: session.caseSensitive)
                    if fault == "index-query-pin" { fault = nil; page["index_pin"] = String(repeating: "f", count: 64) }
                    if fault == "count-policy" { fault = nil; page["count_all_matches"] = !session.countAllMatches }
                    if fault == "case-policy" { fault = nil; page["case_sensitive"] = !session.caseSensitive }
                    return encode(page)
                case .clearResults(let generation):
                    log.append("clear-search:\(handle):\(generation)")
                    sessions[handle]?.queryGeneration = nil; sessions[handle]?.needle = nil
                    if fault == "clear-lost" { fault = nil; return nil }
                    var out = header(handle, "clear-results")
                    out["accepted_query_generation"] = NSNull(); out["retained_hits"] = "0"
                    return encode(out)
                case .openHit(let reader, let generation, let id):
                    guard let session = sessions[handle], session.queryGeneration == generation,
                          let needle = session.needle, id > 0,
                          id <= UInt64(searchHits(needle, caseSensitive: session.caseSensitive).count) else { return nil }
                    return handoff(handle, reader: reader,
                        ordinal: searchHits(needle, caseSensitive: session.caseSensitive)[Int(id - 1)].member,
                        generation: nil, link: nil, side: nil, query: generation, hitID: id)
                case .expressionSearch(let generation, let query, let matches, let bytes),
                     .countedExpressionSearch(let generation, let query, let matches, let bytes),
                     .matchingExpressionSearch(let generation, let query, _, _, let matches, let bytes):
                    precondition(matches == 4096 && bytes == AtlasSavedSearchWire.maximumSourceBytes)
                    log.append("expression:\(handle):\(generation):\(query)")
                    guard var session = sessions[handle], generation > session.expressionAttempt else { return nil }
                    session.expressionAttempt = generation
                    if fault == "expression" {
                        fault = nil; sessions[handle] = session
                        return encode(["schema": "fcb.saved-repository/1", "owner": String(handle), "status": "error",
                            "error": ["code": "QUERY_SYNTAX_ERROR"]])
                    }
                    session.expressionGeneration = generation; session.expression = query
                    session.expressionIndexGeneration = session.indexGeneration; session.expressionIndexPin = session.indexPin
                    switch request {
                    case .countedExpressionSearch:
                        session.countAllExpressionMatches = true; session.expressionCaseSensitive = true
                    case .matchingExpressionSearch(_, _, let caseSensitive, let countAll, _, _):
                        session.countAllExpressionMatches = countAll; session.expressionCaseSensitive = caseSensitive
                    default:
                        session.countAllExpressionMatches = false; session.expressionCaseSensitive = true
                    }
                    session.readBytes += UInt64(members.compactMap(\.bytes).reduce(0) { $0 + $1.count }); session.readCalls += 4
                    sessions[handle] = session
                    if fault == "expression-lost" { fault = nil; return nil }
                    return encode(expressionPage(handle, generation: generation, query: query,
                        countAllMatches: session.countAllExpressionMatches, caseSensitive: session.expressionCaseSensitive))
                case .expressionResults(let generation, let start, let limit):
                    log.append("expression-results:\(handle):\(generation):\(start)")
                    guard let session = sessions[handle], session.expressionGeneration == generation,
                          let query = session.expression else { return nil }
                    if fault == "expression-results" { fault = nil; return nil }
                    var page = expressionPage(handle, generation: generation, query: query, start: start, limit: limit,
                        countAllMatches: session.countAllExpressionMatches, caseSensitive: session.expressionCaseSensitive)
                    if fault == "expression-results-primary" { fault = nil; page["primary_needle"] = "banana" }
                    if fault == "expression-count-policy" { fault = nil; page["count_all_matches"] = !session.countAllExpressionMatches }
                    if fault == "expression-case-policy" { fault = nil; page["case_sensitive"] = !session.expressionCaseSensitive }
                    if fault == "expression-index-policy" { fault = nil; page["posting_entries_visited"] = "1" }
                    return encode(page)
                case .clearExpression(let generation):
                    guard var session = sessions[handle], generation > session.expressionAttempt else { return nil }
                    session.expressionAttempt = generation; session.expressionGeneration = nil; session.expression = nil
                    sessions[handle] = session; log.append("expression-clear:\(handle):\(generation)")
                    if fault == "expression-clear-lost" { fault = nil; return nil }
                    var out = header(handle, "expression-clear")
                    out["selection_namespace"] = "saved-expression"; out["expression_generation"] = String(generation)
                    out["accepted_expression_generation"] = NSNull(); out["retained_hits"] = "0"
                    return encode(out)
                case .openExpressionHit(let reader, let generation, let id):
                    guard let session = sessions[handle], session.expressionGeneration == generation,
                          let query = session.expression, id > 0 else { return nil }
                    let hits = searchHits(expressionPrimary(query), caseSensitive: session.expressionCaseSensitive)
                    guard id <= UInt64(query == "ana path:raw" ? min(2, hits.count) : hits.count) else { return nil }
                    log.append("expression-open:\(handle):\(generation):\(id)")
                    return handoff(handle, reader: reader, ordinal: hits[Int(id - 1)].member,
                        generation: nil, link: nil, side: nil, hitID: id, expression: generation)
                case .structureSearch(let generation, let mode, let nameMode, let needle, let matches, let bytes, let policy):
                    precondition(matches == 4096 && bytes == AtlasSavedSearchWire.maximumSourceBytes)
                    precondition(mode != .occurrences || nameMode == .exact)
                    log.append("structure:\(handle):\(generation):\(mode.rawValue):\(nameMode.rawValue):\(needle)")
                    guard var session = sessions[handle], generation > session.structureAttempt else { return nil }
                    session.structureAttempt = generation
                    if fault == "structure" {
                        fault = nil; sessions[handle] = session
                        return encode(["schema": "fcb.saved-repository/1", "owner": String(handle), "status": "error",
                            "error": ["code": "REFERENCE_INVALID_NAME"]])
                    }
                    session.structureGeneration = generation; session.structureMode = mode
                    session.structureNameMode = nameMode; session.structureNeedle = needle; session.structurePolicy = policy
                    let page = structurePage(handle, generation: generation, mode: mode, nameMode: nameMode, needle: needle, policy: policy)
                    session.readBytes += UInt64(page["member_bytes_read"] as! String)!
                    session.readCalls += UInt64(page["member_read_calls"] as! String)!
                    sessions[handle] = session
                    if fault == "structure-lost" { fault = nil; return nil }
                    return encode(page)
                case .structureResults(let generation, let start, let limit):
                    log.append("structure-results:\(handle):\(generation):\(start)")
                    guard let session = sessions[handle], session.structureGeneration == generation,
                          let mode = session.structureMode, let nameMode = session.structureNameMode,
                          let needle = session.structureNeedle else { return nil }
                    if fault == "structure-results" { fault = nil; return nil }
                    var page = structurePage(handle, generation: generation, mode: mode, nameMode: nameMode,
                        needle: needle, start: start, limit: limit, policy: session.structurePolicy)
                    if fault == "structure-results-mode" { fault = nil; page["requested_mode"] = "symbols" }
                    return encode(page)
                case .clearStructure(let generation):
                    guard var session = sessions[handle], generation > session.structureAttempt else { return nil }
                    session.structureAttempt = generation; session.structureGeneration = nil
                    session.structureMode = nil; session.structureNameMode = nil; session.structureNeedle = nil
                    sessions[handle] = session; log.append("structure-clear:\(handle):\(generation)")
                    if fault == "structure-clear-lost" { fault = nil; return nil }
                    var out = header(handle, "structure-clear")
                    out["selection_namespace"] = "saved-structure"; out["structure_generation"] = String(generation)
                    out["accepted_structure_generation"] = NSNull(); out["retained_hits"] = "0"
                    return encode(out)
                case .openStructureHit(let reader, let generation, let id):
                    guard let session = sessions[handle], session.structureGeneration == generation,
                          let mode = session.structureMode, let needle = session.structureNeedle, id > 0,
                          id <= UInt64(structureHits(mode, needle: needle,
                            caseSensitive: session.structurePolicy.caseSensitive).count) else { return nil }
                    log.append("structure-open:\(handle):\(generation):\(id)")
                    return handoff(handle, reader: reader, ordinal: structureHits(mode, needle: needle,
                        caseSensitive: session.structurePolicy.caseSensitive)[Int(id - 1)].member,
                        generation: nil, link: nil, side: nil, hitID: id, structure: generation)
                case .searchWindow, .rawSearchWindow, .expressionWindow, .scopedSearchWindow, .scopedExpressionWindow, .structureWindow:
                    return nil // Dedicated result-window fixture wraps this shared source owner.
                case .pathSearch, .pathResults, .clearPaths, .openPathHit:
                    return nil // Dedicated path fixture wraps this shared source owner.
                case .buildIndex, .refreshIndex, .indexBuildReceipt, .openWithCatalog, .writeCatalog, .catalogReceipt:
                    return nil // Dedicated publication fixture wraps this shared source owner.
                case .prepareImports, .imports, .importPath, .clearImports, .openImport:
                    return nil // Dedicated imports fixture wraps this shared source owner.
                case .clearRelationships(let generation):
                    sessions[handle]?.generation = nil
                    var out = header(handle, "relationships-clear")
                    out["accepted_relationship_generation"] = NSNull(); out["retained_links"] = "0"
                    log.append("clear:\(generation)")
                    return encode(out)
                }
            }
        }, cancel: { [self] handle in locked { log.append("saved-cancel:\(handle)") }; return true },
        close: { [self] handle in
            precondition(!Thread.isMainThread)
            locked { sessions.removeValue(forKey: handle); log.append("saved-close:\(handle)") }; return true
        }, retirementFailed: { fatalError("saved retirement failed") }, readerDomain: domain,
            imagesAuthorize: { [self] archive, reader, member, generation in
                imageReply("document-images-authorize", archive: archive, reader: reader,
                    member: member, generation: generation)
            }, imagePrepare: { [self] archive, reader, member, generation, item, request in
                imageReply("document-image-prepare", archive: archive, reader: reader,
                    member: member, generation: generation, item: item, request: request)
            })
    }
    /// Fixed upstream-boundary replies for the actual saved source reader.
    /// Production document decoding, preview activation, saved lookup and
    /// capture handoff execute; these fixtures do not qualify Markdown parsing.
    private func documentReply(_ command: String, owner: UInt64, generation: UInt64,
                               width: UInt64? = nil, first: UInt64 = 0, link: UInt64 = 0,
                               anchor: UInt64 = 0) -> String? {
        precondition(!Thread.isMainThread)
        return locked {
            guard let member = readers[owner], member.path == Array("README.md".utf8),
                  member.bytes == source else { return nil }
            if let width { documentStates[owner] = (generation, width) }
            guard let state = documentStates[owner], state.generation == generation else { return nil }
            log.append("\(command):\(owner):\(generation)")
            var out = readerHeader(owner, member: member, command: command)
            out.merge([
                "document_generation": String(generation), "document_ready": true,
                "layout_complete": true, "native_shaped": false,
                "rendering": "logical-frankenmarkdown-flow",
                "source_mapping": "enclosing-regions-not-glyph-exact",
                "width_columns": String(state.width), "parser_source_base": "3",
                "total_flow_lines": "1", "total_headings": "0", "rendered_utf8_bytes": imageVectors ? "8" : "14"
            ]) { _, new in new }
            func linkRow(_ id: UInt64) -> [String: Any] {
                let saved = linkObject(id)
                return ["link_id": String(id), "block_index": "0",
                    "evidence_range": ["start": "0", "end": String(source.count)],
                    "destination": saved["destination"]!, "destination_display": saved["destination"]!,
                    "kind": id == 4 ? "same-document-start" : "local-reference", "fragment_slug": NSNull()]
            }
            if ["document-links-prepare", "document-links", "document-link"].contains(command) {
                out.merge(["links_ready": true, "links_complete": true, "links_truncated": false,
                    "links_seen": "4", "retained_links": "4", "parser_diagnostics": "0",
                    "evidence_precision": "whole-captured-markdown-document"]) { _, new in new }
                if command == "document-link" {
                    guard (1...3).contains(link) else { return nil }
                    out["link"] = linkRow(link); out["activated"] = false
                } else {
                    guard first == 0 || first == 4 else { return nil }
                    out["first_link"] = String(first)
                    out["links"] = (first..<4).map { linkRow($0 + 1) }
                    out["next_link"] = NSNull()
                }
            } else {
                guard first == 0 else { return nil }
                out["first_flow_line"] = "0"
                out["flow_lines"] = [["flow_line": "0", "text": imageVectors ? "Captured" : "Saved document",
                    "rendered_utf8_range": ["start": "0", "end": imageVectors ? "8" : "14"],
                    "enclosing_original_range": ["start": "3", "end": String(source.count)]]]
                out["next_flow_line"] = NSNull(); out["whole_document_visible"] = true
                out["headings"] = [[String: Any]](); out["next_heading"] = NSNull()
                if command == "document-from-source" { out["original_anchor"] = String(anchor) }
            }
            return encode(out)
        }
    }
    var documentTransport: AtlasReaderDocumentTransport {
        var result = AtlasReaderDocumentTransport(prepare: { [self] owner, generation, width in
            documentReply("document-prepare", owner: owner, generation: generation, width: width)
        }, window: { [self] owner, generation, first, _ in
            documentReply("document-window", owner: owner, generation: generation, first: first)
        }, headings: { [self] owner, generation, first, _ in
            documentReply("document-headings", owner: owner, generation: generation, first: first)
        }, heading: { _, _, _, _ in nil }, fromSource: { [self] owner, generation, offset, _ in
            documentReply("document-from-source", owner: owner, generation: generation, anchor: offset)
        }, source: { _, _, _, _, _ in nil }, copy: { _, _, _, _, _ in nil },
        prepareLinks: { [self] owner, generation, _ in
            documentReply("document-links-prepare", owner: owner, generation: generation)
        }, links: { [self] owner, generation, first, _ in
            documentReply("document-links", owner: owner, generation: generation, first: first)
        }, link: { [self] owner, generation, id, _ in
            documentReply("document-link", owner: owner, generation: generation, link: id)
        })
        if imageVectors {
            result.prepareDisplay = { [self] reader, generation, width in
                imageDisplay("document-display-prepare", reader: reader, generation: generation, width: width)
            }
            result.displayPage = { [self] reader, generation, first, _ in
                imageDisplay("document-display-page", reader: reader, generation: generation, first: first)
            }
            result.displayFromSource = { [self] reader, generation, offset, _ in
                imageDisplay("document-display-from-source", reader: reader, generation: generation, anchor: offset)
            }
            result.displayFont = { _, _, _, _, _ in preconditionFailure("Image-only page requested font payload") }
            result.imagesAuthorize = { _, _, _, _ in preconditionFailure("Saved reader attempted current-root authorization") }
            result.imagePrepare = { _, _, _, _ in preconditionFailure("Saved reader attempted current-root image acquisition") }
            result.imageChunk = { _, _, _, _, _, _ in preconditionFailure("One-chunk PNG requested an extra image chunk") }
        }
        return result
    }

    /// Fixed shaped image occurrence and real encoded PNG bytes at the foreign
    /// boundary. Parser/path/digest verification is exercised by Rust tests;
    /// these fixtures execute the production saved provider, worker, wire checks
    /// and (on macOS) ImageIO decode rather than a replacement image decoder.
    private func imageDisplay(_ command: String, reader: UInt64, generation: UInt64,
        width: UInt64? = nil, first: UInt64 = 0, anchor: UInt64? = nil) -> String? {
        precondition(!Thread.isMainThread)
        return locked {
            guard imageVectors, let member = readers[reader], member.bytes == source,
                  documentStates[reader]?.generation == generation, first <= 1 else { return nil }
            if let width { displayWidths[reader] = width }
            guard let width = displayWidths[reader] else { return nil }
            let bounds: [String: Any] = ["x": 0, "y": 0, "width": width, "height": 20]
            var out = readerHeader(reader, member: member, command: command)
            out.merge([
                "document_generation": String(generation), "display_width_points": String(width),
                "rendering": "bundled-frankenmarkdown-display", "native_shaped": false, "glyph_shaped": true,
                "source_mapping": "enclosing-ast-blocks-not-glyph-exact", "source_ranges_qualified": true,
                "total_display_items": "1", "total_glyphs": "0", "unresolved_images": "1",
                "display_bounds": bounds, "fonts": [[String: Any]](), "first_display_item": String(first),
                "display_items": first == 0 ? [[
                    "item_index": "0", "kind": "image", "bounds": bounds,
                    "enclosing_original_range": ["start": "3", "end": String(source.count)],
                    "request_id": "44", "destination": "logo.png", "alt_text": "Captured", "is_resolved": false
                ]] : [[String: Any]](), "next_display_item": NSNull()
            ]) { _, new in new }
            if let anchor { out["original_anchor"] = String(anchor) }
            log.append("image-display:\(reader):\(generation)")
            return encode(out)
        }
    }
    private func imageReply(_ command: String, archive: UInt64, reader: UInt64,
        member sourceMember: UInt64, generation: UInt64, item: UInt64 = 0, request: UInt64 = 44) -> String? {
        precondition(!Thread.isMainThread)
        let pause = locked {
            let value = command == "document-image-prepare" && blockedImage
            if value { blockedImage = false }
            log.append("saved-image-enter:\(command):\(archive):\(reader):\(sourceMember):\(generation)")
            return value
        }
        if pause { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
        return locked {
            guard imageVectors, sessions[archive] != nil, sourceMember == 0,
                  let member = readers[reader], member.bytes == source,
                  documentStates[reader]?.generation == generation, let width = displayWidths[reader],
                  item == 0, request == 44 else { return nil }
            var out = readerHeader(reader, member: member, command: command)
            out.merge([
                "document_generation": String(generation), "display_width_points": String(width),
                "saved_archive_owner": String(archive), "saved_archive_digest": archiveDigest,
                "saved_source_member": String(sourceMember), "source_relative": path(member.path, member.display),
                "live_root_authority": false, "max_image_bytes": "4194304",
                "max_image_cache_bytes": "8388608", "max_images": "16", "max_image_chunk_bytes": "65536"
            ]) { _, new in new }
            if command == "document-images-authorize" {
                out.merge(["images_authorized": true, "source_authority": "verified-saved-member",
                    "authorization_reused": false, "source_verification_bytes_read": "0",
                    "source_verification_read_calls": "0", "retained_image_bytes": "0", "retained_images": "0"]) { _, new in new }
            } else {
                out.merge(["item_index": "0", "request_id": "44", "destination": "logo.png",
                    "enclosing_original_range": ["start": "3", "end": String(source.count)],
                    "image_sha256": pngDigest, "image_format": "png", "format_validation": "signature-only",
                    "decoded": false, "image_observation": "verified-saved-member",
                    "image_member": "3", "image_archive_digest": archiveDigest,
                    "total_image_bytes": String(png.count), "image_offset": "0", "image_bytes": String(png.count),
                    "image_hex": hex(png), "next_image_offset": NSNull(),
                    "image_bytes_read": String(png.count), "image_read_calls": "1",
                    "retained_image_bytes": String(png.count), "retained_images": "1"]) { _, new in new }
            }
            log.append("saved-image-return:\(command):\(archive):\(reader):\(generation)")
            return encode(out)
        }
    }

    func readerTransport(domain: UUID? = nil) -> AtlasReaderTransport {
        AtlasReaderTransport(create: { [self] in locked {
            let id = nextReader; nextReader += 1; log.append("reader-create:\(id)"); return id
        } }, open: { [self] _, _, _ in locked { log.append("LIVE-OPEN") }; return nil },
        window: { [self] owner, offset, limit in
            precondition(!Thread.isMainThread)
            return locked {
                guard let member = readers[owner], offset <= UInt64(member.bytes!.count) else { return nil }
                var page = window(owner, member: member, offset: offset, limit: limit)
                log.append("reader-window:\(owner):\(offset)")
                if wrongPage.remove(owner) != nil {
                    let emitted = page["original_hex"] as! String
                    page["original_hex"] = String(repeating: "00", count: emitted.utf8.count / 2)
                }
                return encode(page)
            }
        }, lines: { _, _, _, _ in nil },
        cancel: { [self] owner in locked { log.append("reader-cancel:\(owner)") }; return true },
        close: { [self] owner in
            precondition(!Thread.isMainThread)
            locked { readers.removeValue(forKey: owner); log.append("reader-close:\(owner)") }; return true
        }, retirementFailed: { fatalError("reader retirement failed") },
        fork: { [self] source, destination in locked {
            guard let member = readers[source] else { return nil }
            readers[destination] = member
            return encode(readerInfo(destination, member: member))
        } }, comparison: AtlasReaderComparisonTransport(domain: domain ?? self.domain, compare: { _, _, _, _, _ in nil }))
    }
}

#if !FCB_SAVED_SEARCH_TESTS
@main private enum AtlasSavedRepositoryTests {
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<2000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(message)
    }
    @MainActor private static func opened(_ fixture: SavedRepositoryFixture) async -> AtlasSavedRepositoryModel {
        let model = AtlasSavedRepositoryModel(transport: fixture.savedTransport)
        model.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("archive did not finish opening") { !model.busy }
        precondition(model.info?.identity.owner == 40 && model.members?.items.count == 5)
        return model
    }
    @MainActor private static func prepared(_ fixture: SavedRepositoryFixture) async -> AtlasSavedRepositoryModel {
        let model = await opened(fixture)
        model.prepareRelationships()
        await wait("relationships did not finish preparing") { !model.busy }
        precondition(model.relationshipGeneration == 1 && model.relationships?.links.count == 4)
        return model
    }
    private static func rejected(_ message: String, _ operation: () throws -> Void) {
        do { try operation(); preconditionFailure(message) } catch { }
    }
    @MainActor private static func refused(_ message: String, _ operation: @MainActor () async throws -> Void) async {
        do { try await operation(); preconditionFailure(message) } catch { }
    }
    @MainActor static func main() async throws {
        try decoderContracts()
        try await actualModelNavigationAndIndependentReaders()
        try await regexKeepsExactRangesAndVerifiedWindows()
        try await regexIndexReceiptsKeepWindowsAndHitsDistinct()
        try await savedImagesUseCapturedProviderAndSurviveArchiveClosure()
        try await savedImagesRevokeOnReplacementAndPreserveFailedReplacement()
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        try await savedImageLateCompletionAndCancellationKeepSourceIndependent()
#endif
        try await savedPreviewLocalLinksAndHistory()
        try await savedPreviewLinkIdentityAndRecovery()
        try await savedPreviewLateHandoffs()
        try await savedReaderHistoryIsBounded()
        try await readerQueriesUseSavedSourceAndKeepHistory()
        try await readerTextQueryKeepsExactSpellingAndOriginalRange()
        try await readerQueriesRejectReplacedArchivesAndDrainCancellation()
        try await capturedHeadingNavigationAndFrozenReceipts()
        try await capturedSourceLineNavigationAndAlignment()
        await failedReplacementAndGenerationRecovery()
        await savedExportDigestPinsReplacement()
        await staleRowsAndForeignRegistryCannotTriggerHandoff()
        await invalidMetadataAndReceiptsRetireDestinations()
        await closedArchiveRejectsLateHandoffAndDrainsItsLease()
        print("Saved repository decoder, backlinks, raw names, retained navigation, replacement, stale identity and cancellation regressions passed.")
    }

    @MainActor private static func regexKeepsExactRangesAndVerifiedWindows() async throws {
        // BOM-marked UTF-16LE: one match longer than a reader page, followed
        // by 200 single-scalar matches. The member name contains a raw byte.
        let rawPath = Array("src/".utf8) + [UInt8(255)] + Array(".txt".utf8)
        let payload = [UInt8(255), 254] + Array(repeating: [UInt8(120), 0], count: 70_000).flatMap { $0 }
            + Array(repeating: [UInt8(122), 0], count: 200).flatMap { $0 }
        let sourceDigest = "3911c47d6c8594a916356a8b856be927a75fff8ff0325b4c2f45a01c3a52d435"
        let fixture = SavedRepositoryFixture(sourceMemberOverride: .init(path: rawPath, display: "src/raw.txt",
            bytes: payload, digest: sourceDigest, encoding: "utf16le"))
        var transport = fixture.savedTransport
        transport.regexSearch = { owner, request in
            precondition(!Thread.isMainThread && request.caseSensitive && request.matches == 128)
            if request.pattern == "[" { return nil }
            if request.pattern == "blocked" || request.pattern == "stale" {
                fixture.entered.signal()
                precondition(fixture.resume.wait(timeout: .now() + .seconds(5)) == .success)
            }
            let total: UInt64 = 201, stop = min(total, request.offset + request.matches)
            let count = stop - request.offset
            let hits: [[String: Any]] = (request.offset..<stop).map { index in
                let start: UInt64 = index == 0 ? 2 : 140_002 + 2 * (index - 1)
                return ["member_ordinal": "1", "path": fixture.path(rawPath, "src/raw.txt"),
                    "observed_bytes": String(payload.count), "source_digest": request.pattern == "forged" ? String(repeating: "e", count: 64) : sourceDigest,
                    "occurrence_id": String(index + 1), "scope_occurrence_id": String(index + 1),
                    "original_range": ["start": String(start), "end": String(index == 0 ? 140_002 : start + 2)]]
            }
            var reply = fixture.header(owner, "regex-search")
            reply.merge(["pattern": request.pattern, "mode": "decoded-text-regex",
                "query_generation": String(request.generation), "scope": "saved-member",
                "scope_path_hex": fixture.hex(rawPath), "scope_known_members": "1",
                "scope_captured_members": "1", "scope_membership_complete": true,
                "match_count_complete": true, "matches_seen": String(total), "retained_hits": String(count),
                "result_offset": String(request.offset), "skipped_matches": String(request.offset),
                "has_more_matches": stop < total, "next_match_offset": stop < total ? String(stop) as Any : NSNull(),
                "files_searched": "1", "byte_limited_files": "0", "decoded_limited_files": "0",
                "work_limited_files": "0", "unsupported_text_files_count": "0",
                "member_payload_bytes_loaded": String(payload.count), "scanned_input_bytes": String(payload.count),
                "transitions": "250000", "max_transitions": String(request.transitions),
                "max_scan_bytes": String(request.scanBytes), "max_matches": String(request.matches),
                "index_used": false, "case_sensitive": true, "strategy": "direct-verified-member-scan",
                "hits": hits], uniquingKeysWith: { _, new in new })
            return fixture.encode(reply)
        }
        let model = AtlasSavedRepositoryModel(transport: transport)
        model.open(path: "/saved/regex.fcbs", accessLease: nil)
        await wait("regex archive opening") { !model.busy }
        model.searchMode = .regex; model.structureScope = .member(rawPath)
        model.searchInput = "x+|z"; model.searchCaseSensitive = false; model.countAllMatches = false
        model.search(); await wait("first regex window") { !model.busy }
        guard let first = model.regexPage else { preconditionFailure(model.notice) }
        precondition(first.complete && first.matchesSeen == 201 && first.hits.count == 128 && first.nextOffset == 128)
        let long = try await model.openRegexHit(first.hits[0], from: first, readerTransport: fixture.readerTransport())
        guard let selected = long.reader.currentByteSelection else { preconditionFailure("Missing regex byte selection") }
        precondition(selected.start == 2 && selected.end == 140_002 && long.reader.page!.end < selected.end
            && long.reader.page?.identity.encoding == "utf16le" && long.reader.retainedCaptureSHA256 == sourceDigest
            && long.member.path.bytes == rawPath && !long.reader.canRefresh)
        var history = AtlasSavedReaderHistory(long)
        model.searchInput = "["; model.search(); await wait("invalid regex must drain") { !model.busy }
        precondition(model.regexPage?.request == first.request && !model.regexIsCurrent)
        model.searchInput = "blocked"; model.search()
        await wait("regex scan did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        model.cancel(); fixture.resume.signal()
        await wait("canceled regex did not drain") { !model.busy }
        precondition(model.regexPage?.request == first.request)
        model.searchInput = "stale"; model.search()
        await wait("stale regex scan did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        model.searchInput = "different draft"; fixture.resume.signal()
        await wait("stale regex scan did not drain") { !model.busy }
        precondition(model.regexPage?.request == first.request)
        model.searchInput = "x+|z"
        model.loadRegexWindow(offset: 128, from: first); await wait("later regex window") { !model.busy }
        guard let last = model.regexPage else { preconditionFailure(model.notice) }
        precondition(last.request.offset == 128 && last.hits.count == 73 && last.nextOffset == nil)
        await refused("Old regex row opened through a newer accepted window") {
            _ = try await model.openRegexHit(first.hits[0], from: first, readerTransport: fixture.readerTransport())
        }
        let tail = try await model.openRegexHit(last.hits[0], from: last, readerTransport: fixture.readerTransport())
        precondition(tail.reader.currentByteSelection?.start == 140_256 && tail.reader.currentByteSelection?.end == 140_258
            && tail.reader.page?.start == 140_256 && history.accept(tail))
        model.searchInput = "forged"; model.search(); await wait("regex digest mismatch fixture") { !model.busy }
        guard let forged = model.regexPage else { preconditionFailure(model.notice) }
        precondition(forged.request.pattern == "forged")
        await refused("A regex row with the wrong member digest opened") {
            _ = try await model.openRegexHit(forged.hits[0], from: forged, readerTransport: fixture.readerTransport())
        }
        precondition(!fixture.calls.contains("LIVE-OPEN"))
        model.closeArchive()
        history.back()
        precondition(history.current === long && long.reader.currentByteSelection?.end == 140_002)
        history.forward()
        precondition(history.current === tail && tail.reader.page?.identity.pathBytes == rawPath)
        history.close(); model.close()
    }

    @MainActor private static func regexIndexReceiptsKeepWindowsAndHitsDistinct() async throws {
        let fixture = SavedRepositoryFixture(searchVectors: true)
        var transport = fixture.savedTransport
        transport.regexSearch = { owner, request in fixture.modernRegexPage(owner, request: request) }
        let model = AtlasSavedRepositoryModel(transport: transport)
        model.open(path: "/saved/indexed-regex.fcbs", accessLease: nil)
        await wait("indexed Regex archive opening") { !model.busy }
        let firstPin = String(repeating: "a", count: 64), secondPin = String(repeating: "b", count: 64)
        model.attachIndex(path: "/saved/first.fcbd", pin: firstPin, accessLease: nil)
        await wait("first Regex index attachment") { !model.busy }
        precondition(model.index?.generation == 1 && model.index?.pin == firstPin)
        model.searchMode = .regex; model.structureScope = .member(fixture.rawPath); model.searchInput = "x"
        model.search(); await wait("indexed Regex first window") { !model.busy }
        guard let first = model.regexPage else { preconditionFailure(model.notice) }
        precondition(first.index.hasReceipt && first.index.generation == 1 && first.index.pin == firstPin
            && first.hits.count == 128 && first.nextOffset == 128 && model.canContinueRegexSearch,
            "A modern Regex receipt must bind the accepted attachment before enabling another window")

        for fault in ["regex-index-generation", "regex-index-pin"] {
            let calls = fixture.calls.filter { $0.hasPrefix("regex:") }.count
            fixture.corruptNext(fault); model.search()
            await wait("foreign Regex index receipt did not settle") { !model.busy }
            precondition(fixture.calls.filter { $0.hasPrefix("regex:") }.count == calls + 1
                && model.regexPage?.request == first.request && model.canContinueRegexSearch,
                "A fresh search cannot publish another generation or pin's index proof")
        }
        model.loadRegexWindow(offset: 128, from: first)
        await wait("indexed Regex later window") { !model.busy }
        guard let later = model.regexPage else { preconditionFailure(model.notice) }
        precondition(later.request.offset == 128 && later.hits.count == 72 && later.sameSearch(as: first))
        model.loadRegexWindow(offset: 0, from: later)
        await wait("indexed Regex first window restore") { !model.busy }
        guard let beforeReplacement = model.regexPage else { preconditionFailure(model.notice) }

        model.attachIndex(path: "/saved/replacement.fcbd", pin: secondPin, accessLease: nil)
        await wait("replacement Regex index attachment") { !model.busy }
        precondition(model.index?.generation == 2 && model.index?.pin == secondPin
            && model.regexPage?.request == beforeReplacement.request && model.regexIsCurrent
            && model.canSearch && !model.canContinueRegexSearch,
            "Replacing the index keeps accepted rows while disabling windows from its former plan")
        let beforeBlockedWindow = fixture.calls
        model.loadRegexWindow(offset: 128, from: beforeReplacement)
        precondition(fixture.calls == beforeBlockedWindow && !model.busy,
            "An old index plan cannot start another Regex window")
        let priorHit = try await model.openRegexHit(beforeReplacement.hits[0], from: beforeReplacement,
            readerTransport: fixture.readerTransport())
        precondition(priorHit.reader.currentByteSelection?.start == 2 && priorHit.reader.currentByteSelection?.end == 3,
            "An accepted exact source hit remains openable after index replacement")
        priorHit.reader.close()
        model.search(); await wait("replacement Regex plan") { !model.busy }
        guard let replacement = model.regexPage else { preconditionFailure(model.notice) }
        precondition(replacement.index.generation == 2 && replacement.index.pin == secondPin
            && model.canContinueRegexSearch, "A fresh search establishes the replacement plan")

        model.detachIndex(); await wait("Regex index detach") { !model.busy }
        precondition(model.index == nil && model.regexPage?.request == replacement.request
            && model.regexIsCurrent && !model.canContinueRegexSearch,
            "Detaching keeps accepted matches without merging indexed and direct windows")
        let beforeDetachedWindow = fixture.calls
        model.loadRegexWindow(offset: 128, from: replacement)
        precondition(fixture.calls == beforeDetachedWindow && !model.busy)
        let detachedHit = try await model.openRegexHit(replacement.hits[0], from: replacement,
            readerTransport: fixture.readerTransport())
        precondition(detachedHit.reader.currentByteSelection?.start == 2 && detachedHit.reader.currentByteSelection?.end == 3,
            "Detaching an index cannot revoke an already accepted member's exact hit")
        detachedHit.reader.close()
        model.search(); await wait("modern direct Regex search") { !model.busy }
        guard let direct = model.regexPage else { preconditionFailure(model.notice) }
        precondition(direct.index.hasReceipt && direct.index.generation == nil && direct.index.pin == nil
            && model.canContinueRegexSearch, "A fresh direct scan restores window navigation after detach")
        fixture.corruptNext("regex-index-downgrade"); model.search()
        await wait("Regex receipt downgrade") { !model.busy }
        precondition(model.regexPage?.request == direct.request,
            "Modern index evidence cannot disappear from a later generation on the same archive")
        model.clearSearch(); model.searchInput = "x"
        fixture.corruptNext("regex-index-downgrade"); model.search()
        await wait("Regex downgrade after Clear") { !model.busy }
        precondition(model.regexPage == nil, "Clear cannot erase the archive's modern Regex receipt requirement")
        model.search(); await wait("modern Regex recovery after Clear") { !model.busy }
        guard let recovered = model.regexPage else { preconditionFailure(model.notice) }

        fixture.corruptNext("index-unknown")
        model.attachIndex(path: "/saved/unconfirmed.fcbd", pin: firstPin, accessLease: nil)
        await wait("unconfirmed Regex index attachment") { !model.busy }
        precondition(!model.indexStateKnown && !model.canSearch && !model.canContinueRegexSearch
            && model.regexPage?.request == recovered.request,
            "Unconfirmed index effects block new Regex searches while accepted rows remain available")
        let beforeUnknown = fixture.calls
        model.search(); model.loadRegexWindow(offset: 128, from: recovered)
        precondition(fixture.calls == beforeUnknown && !model.busy)
        model.reloadIndex(); await wait("Regex index reconciliation") { !model.busy }
        precondition(model.indexStateKnown && model.index?.generation == 4 && model.canSearch
            && !model.canContinueRegexSearch, "Recovered index status still requires a fresh plan for older rows")
        model.search(); await wait("Regex search with reconciled attachment") { !model.busy }
        precondition(model.regexPage?.index.generation == 4 && model.canContinueRegexSearch)
        model.close()
    }

    @MainActor private static func readerQueriesUseSavedSourceAndKeepHistory() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await opened(f)
        let source = try await model.openMember(model.members!.items[1], from: model.info!.identity,
            readerTransport: f.readerTransport())
        var history = AtlasSavedReaderHistory(source)
        let identity = source.reader.page!.identity, navigation = source.reader.navigation
        let declaration = try AtlasReaderSelectionQuery(identifier:
            AtlasReaderIdentifier(identity: identity, start: 202, end: 208, text: "banana"), mode: .symbols)
        model.searchCaseSensitive = false; model.searchNameMode = .contains; model.countAllMatches = false
        precondition(model.canSearchFromReader(source) && model.searchFromReader(declaration, source: source))
        precondition(model.searchMode == .symbols && model.searchNameMode == .exact
            && model.searchInput == "banana" && model.searchCaseSensitive && !model.countAllMatches)
        await wait("reader declaration query did not finish") { !model.busy }
        let page = model.structurePage!
        precondition(model.structureIsCurrent && page.mode == .symbols && page.hits.count == 1)
        precondition(source.reader.page!.identity.matches(identity) && source.reader.navigation == navigation)

        let result = try await model.openStructureHit(page.hits[0], from: page, readerTransport: f.readerTransport())
        precondition(history.accept(result) && history.current.id == result.id)
        history.back()
        precondition(history.current.id == source.id && history.canForward)
        precondition(source.reader.page!.identity.matches(identity) && source.reader.navigation == navigation)

        // Equal path and source bytes in another reader do not authorize a
        // selection supplied with that reader's distinct captured identity.
        let foreign = try AtlasReaderSelectionQuery(identifier:
            AtlasReaderIdentifier(identity: result.reader.page!.identity, start: 202, end: 208, text: "banana"), mode: .symbols)
        let calls = f.calls.count
        model.searchInput = "preserve this draft"
        precondition(!model.searchFromReader(foreign, source: source))
        precondition(model.searchInput == "preserve this draft" && f.calls.count == calls && !model.busy)

        let occurrence = try AtlasReaderSelectionQuery(identifier:
            AtlasReaderIdentifier(identity: identity, start: 0, end: 208, text: f.occurrenceNeedle), mode: .occurrences)
        model.countAllMatches = true
        precondition(model.searchFromReader(occurrence, source: source))
        await wait("reader occurrence query did not finish") { !model.busy }
        precondition(model.structureIsCurrent && model.structurePage?.mode == .occurrences
            && model.structurePage?.hits.count == 2 && model.structurePage?.policy.countAllMatches == true)
        precondition(history.current.id == source.id && history.canForward)

        // A failed producer request preserves the selected scope and source,
        // even when older accepted rows survive reconciliation.
        let scope = AtlasSavedStructureScope.member(source.member.path.bytes)
        model.structureScope = scope
        f.corruptNext("structure")
        precondition(model.searchFromReader(declaration, source: source))
        precondition(model.structureScope == scope && model.countAllMatches)
        await wait("failed scoped reader query did not drain") { !model.busy }
        precondition(model.structureScope == scope && history.current.id == source.id)
        precondition(source.reader.page!.identity.matches(identity) && source.reader.navigation == navigation)
        precondition(!model.structureIsCurrent && !f.calls.contains("LIVE-OPEN"))
        history.close(); model.close()
    }

    @MainActor private static func readerTextQueryKeepsExactSpellingAndOriginalRange() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await opened(f)
        let source = try await model.openMember(model.members!.items[2], from: model.info!.identity,
            readerTransport: f.readerTransport())
        let identity = source.reader.page!.identity
        // The independent transport fixture contains UTF-16LE "ana" at these
        // original bytes. Native positions and decoded UTF-8 offsets differ.
        let selection = AtlasReaderTextSelection(id: UUID(), identity: identity,
            pageStart: 2, pageEnd: UInt64(f.searchUTF16.count), nativeRange: NSRange(location: 202, length: 3),
            utf8Start: 203, utf8End: 206, originalStart: 406, originalEnd: 412,
            text: "ana", originalHex: "61006e006100", containsReplacements: false, withLocationText: "ana")
        let query = try AtlasReaderSelectionQuery(selection: selection, mode: .text)
        model.searchMode = .expression; model.searchCaseSensitive = false; model.countAllMatches = true
        precondition(model.searchFromReader(query, source: source))
        precondition(model.searchMode == .literal && model.searchInput == "ana"
            && model.searchCaseSensitive && model.countAllMatches)
        await wait("reader literal query did not finish") { !model.busy }
        let page = model.searchPage!
        precondition(model.searchIsCurrent && page.hits.count == 4 && page.counting.all && page.caseSensitive)
        let hit = page.hits.first { $0.member == source.member.id }!
        let result = try await model.openHit(hit, from: page, readerTransport: f.readerTransport())
        precondition(result.match?.start == 406 && result.match?.end == 412)
        precondition(result.match?.originalHex == "61006e006100" && source.reader.page!.identity.matches(identity))
        let oldCalls = f.calls.count, oldInput = model.searchInput
        let beyond = try AtlasReaderSelectionQuery(identifier:
            AtlasReaderIdentifier(identity: identity, start: 0, end: identity.capturedBytes + 1, text: "banana"), mode: .symbols)
        precondition(!model.searchFromReader(beyond, source: source) && f.calls.count == oldCalls
            && model.searchInput == oldInput)
        precondition(!f.calls.contains("LIVE-OPEN"))
        result.reader.close(); source.reader.close(); model.close()
    }

    @MainActor private static func readerQueriesRejectReplacedArchivesAndDrainCancellation() async throws {
        let f = SavedRepositoryFixture(searchVectors: true), model = await opened(f)
        let source = try await model.openMember(model.members!.items[1], from: model.info!.identity,
            readerTransport: f.readerTransport())
        let identity = source.reader.page!.identity
        let query = try AtlasReaderSelectionQuery(identifier:
            AtlasReaderIdentifier(identity: identity, start: 202, end: 208, text: "banana"), mode: .symbols)
        f.blockNextSearch()
        precondition(model.searchFromReader(query, source: source))
        await wait("reader query did not enter the saved worker") { f.entered.wait(timeout: .now()) == .success }
        let calls = f.calls.count
        precondition(!model.searchFromReader(query, source: source) && f.calls.count == calls)
        model.cancel(); f.resume.signal()
        await wait("canceled reader query did not drain") { !model.busy }
        precondition(source.reader.page!.identity.matches(identity) && source.reader.canPin)

        model.open(path: "/saved/equal-bytes-other-archive.fcbs", accessLease: nil)
        await wait("reader query replacement archive did not open") { !model.busy }
        precondition(model.info?.identity.owner == 41 && model.info?.identity.digest == f.archiveDigest)
        model.searchInput = "keep replacement draft"
        let replacedCalls = f.calls.count
        precondition(!model.canSearchFromReader(source) && !model.searchFromReader(query, source: source))
        precondition(model.searchInput == "keep replacement draft" && f.calls.count == replacedCalls)
        model.closeArchive()
        precondition(!model.searchFromReader(query, source: source))
        precondition(source.reader.page!.identity.matches(identity) && source.reader.canPin)
        precondition(!f.calls.contains("LIVE-OPEN"))
        source.reader.close(); model.close()
    }

    private static func decoderContracts() throws {
        let f = SavedRepositoryFixture()
        let info = try AtlasSavedInfo.decode(f.encode(f.info(40)), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
        let members = try AtlasSavedMembers.decode(f.encode(f.memberPage(40, start: 0, limit: 64)),
            identity: info.identity, start: 0, limit: 64)
        precondition(members.items[1].path.bytes == f.rawPath)
        precondition(!members.items[4].captured && members.items[4].observedBytes == 99)
        var largeArchive = f.info(40)
        largeArchive["initial_archive_bytes_read"] = "1090519040"
        let largeInfo = try AtlasSavedInfo.decode(f.encode(largeArchive), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
        precondition(largeInfo.initialArchiveBytes == 1024 * 1024 * 1024 + 16 * 1024 * 1024)
        largeArchive["initial_archive_bytes_read"] = "1090519041"
        rejected("Archive reads above the paged ceiling were accepted") {
            _ = try AtlasSavedInfo.decode(f.encode(largeArchive), handle: 40,
                expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
        }
        var largeMember = f.memberObject(0)
        largeMember["observed_bytes"] = "33554432"
        let retainedMember = try JSONDecoder().decode(AtlasSavedMember.self, from: Data(f.encode(largeMember).utf8))
        precondition(retainedMember.captured && retainedMember.observedBytes == 32 * 1024 * 1024)
        largeMember["observed_bytes"] = "33554433"
        rejected("Captured members above the retained reader ceiling were accepted") {
            _ = try JSONDecoder().decode(AtlasSavedMember.self, from: Data(f.encode(largeMember).utf8))
        }
        let page = try AtlasSavedRelationships.decode(f.encode(f.relationships(40, generation: 1)),
            identity: info.identity, generation: 1, direction: .all, member: nil, start: 0, limit: 64)
        precondition(!page.complete && !page.truncated && page.unsupported == 1 && page.unavailable == 1)
        precondition(page.markdown == page.scanned + page.unsupported + page.unavailable + page.sourceLimited)
        precondition(page.links[0].evidenceEnd == UInt64(f.source.count) && page.links[0].fragmentUnresolved)
        precondition(page.links[3].destination.isEmpty && !page.links[3].canOpenTarget)
        precondition(!page.links[2].canOpenTarget)
        let backlinks = try AtlasSavedRelationships.decode(f.encode(f.relationships(40, generation: 1,
            direction: .incoming, member: 3, start: 1, limit: 1)), identity: info.identity, generation: 1,
            direction: .incoming, member: 3, start: 1, limit: 1)
        precondition(backlinks.links.map(\.id) == [2] && backlinks.matching == 2 && backlinks.next == nil)
        // This occurrence can follow omitted destinations; it is not the
        // retained global-link cap and must not be narrowed to 4096.
        var occurrence = f.linkObject(1)
        occurrence["source_link_id"] = "4097"; occurrence["evidence_range"] = ["start": "0", "end": "262144"]
        _ = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(occurrence).utf8))

        var limited = f.relationships(40, generation: 1)
        for key in ["scanned_markdown_members", "unsupported_markdown_members", "retained_links", "links_seen",
                    "matching_links", "member_bytes_read", "member_read_calls"] { limited[key] = "0" }
        limited["source_limited_members"] = "2"; limited["links"] = [[String: Any]]()
        let omitted = try AtlasSavedRelationships.decode(f.encode(limited), identity: info.identity,
            generation: 1, direction: .all, member: nil, start: 0, limit: 64)
        precondition(!omitted.complete && omitted.links.isEmpty && omitted.sourceLimited == 2)
        for field in ["owner", "archive_digest", "evidence_precision", "relationships_complete",
                      "retained_source_payload_bytes", "filter_member", "next_offset"] {
            var bad = f.relationships(40, generation: 1)
            switch field {
            case "owner": bad[field] = "41"
            case "archive_digest": bad[field] = String(repeating: "e", count: 64)
            case "evidence_precision": bad[field] = "exact-link-token"
            case "relationships_complete": bad[field] = true
            case "retained_source_payload_bytes": bad[field] = "1"
            case "filter_member": bad[field] = "0"
            default: bad[field] = "1"
            }
            rejected("forged relationship page accepted: \(field)") {
                _ = try AtlasSavedRelationships.decode(f.encode(bad), identity: info.identity,
                    generation: 1, direction: .all, member: nil, start: 0, limit: 64)
            }
        }
        for field in ["range", "source_file_id", "fragment", "occurrence", "target", "number"] {
            var bad = f.linkObject(1)
            switch field {
            case "range": bad["evidence_range"] = ["start": "1", "end": String(f.source.count)]
            case "source_file_id": bad[field] = "2"
            case "fragment": bad["fragment_resolution"] = "none"
            case "occurrence": bad["source_link_id"] = "131073"
            case "target": bad["target_member"] = NSNull()
            default: bad["link_id"] = 1 // Wire integers are decimal strings.
            }
            rejected("forged link accepted: \(field)") {
                _ = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(bad).utf8))
            }
        }
        let headings = SavedRepositoryFixture(headingVectors: true)
        for field in ["missing-range", "empty-range", "oversized-range", "missing-slug", "control-slug", "unqualified-range"] {
            var bad = headings.linkObject(1)
            switch field {
            case "missing-range": bad["target_range"] = NSNull()
            case "empty-range": bad["target_range"] = ["start": "207", "end": "207"]
            case "oversized-range": bad["target_range"] = ["start": "207", "end": "262145"]
            case "missing-slug": bad["fragment_slug"] = NSNull()
            case "control-slug": bad["fragment_slug"] = "caf\0details"
            default: bad["fragment_resolution"] = "missing-heading"
            }
            rejected("invalid qualified heading metadata accepted: \(field)") {
                _ = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(headings.encode(bad).utf8))
            }
        }
        for state in ["missing-heading", "ambiguous", "limited", "unsupported"] {
            var outcome = headings.linkObject(1)
            outcome["fragment_resolution"] = state; outcome["target_range"] = NSNull()
            let unresolved = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(headings.encode(outcome).utf8))
            precondition(unresolved.canOpenTarget && unresolved.fragmentUnresolved && unresolved.targetRange == nil)
        }
        var line = f.linkObject(1)
        line["fragment_resolution"] = "resolved-lines"
        line["target_range"] = ["start": "270000", "end": "270006"]
        let sourceLine = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(line).utf8))
        precondition(sourceLine.targetRange?.start == 270_000 && !sourceLine.fragmentUnresolved
            && sourceLine.targetActionLabel == "Read captured source lines",
            "Source line metadata uses the archive member cap, not the Markdown document cap")
        for field in ["empty-range", "member-cap", "missing-range", "missing-slug", "invalid-slug", "markdown-target"] {
            var bad = line
            switch field {
            case "empty-range": bad["target_range"] = ["start": "270000", "end": "270000"]
            case "member-cap": bad["target_range"] = ["start": "270000", "end": "1048577"]
            case "missing-range": bad["target_range"] = NSNull()
            case "missing-slug": bad["fragment_slug"] = NSNull()
            case "invalid-slug": bad["fragment_slug"] = "L2-L1"
            default: bad["target_path"] = f.path(Array("docs/guide.MD".utf8), "docs/guide.MD")
            }
            rejected("invalid source line metadata accepted: \(field)") {
                _ = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(bad).utf8))
            }
        }
        var absent = line; absent["fragment_resolution"] = "missing-line"; absent["target_range"] = NSNull()
        let missingLine = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(absent).utf8))
        precondition(missingLine.canOpenTarget && missingLine.fragmentUnresolved
            && missingLine.targetNavigationDescription.contains("absent") && missingLine.targetRange == nil)
        var rawMismatch = f.info(40)
        rawMismatch["archive_path"] = f.path(Array("/saved/other.fcbs".utf8), "/saved/repository.fcbs")
        rejected("display path rebound exact archive bytes") {
            _ = try AtlasSavedInfo.decode(f.encode(rawMismatch), handle: 40,
                expectedPath: Array("/saved/repository.fcbs".utf8), fresh: true)
        }
    }

    @MainActor private static func actualModelNavigationAndIndependentReaders() async throws {
        let f = SavedRepositoryFixture(), model = await prepared(f)
        let info = model.info!, all = model.relationships!, source = all.links[0]
        let evidence = try await model.openLink(source, from: all, side: .evidence, readerTransport: f.readerTransport())
        precondition(evidence.reader.page?.start == 3 && evidence.reader.page?.boundariesAdjusted == true)
        precondition(evidence.reader.page?.originalHex == f.hex(f.source.dropFirst(3)))
        precondition(evidence.evidenceLabel.contains("0..<\(f.source.count)") && !evidence.reader.canRefresh)
        let code = model.members!.items[3]
        model.selectMember(code, from: info.identity)
        model.loadRelationships(direction: .incoming)
        await wait("backlinks did not load") { !model.busy }
        let incoming = model.relationships!
        precondition(incoming.links.map(\.id) == [1, 2] && incoming.member == 3 && incoming.matching == 2)
        f.corruptNext("many-read-calls")
        let target = try await model.openLink(incoming.links[0], from: incoming, side: .target, readerTransport: f.readerTransport())
        precondition(target.reader.page?.originalHex == "616263" && target.reader.page?.start == 0)
        precondition(target.evidenceLabel.contains("no supported navigation") && !target.reader.canRefresh)
        let raw = try await model.openMember(model.members!.items[1], from: info.identity, readerTransport: f.readerTransport())
        precondition(raw.reader.page?.identity.pathBytes == f.rawPath)
        precondition(raw.reader.page?.originalHex == f.hex("changed bytes\n".utf8))
        model.closeArchive()
        precondition(model.info == nil && model.relationships == nil)
        target.reader.offsetInput = "1"; target.reader.goToByte()
        await wait("independent target failed after archive close") { !target.reader.busy }
        precondition(target.reader.page?.originalHex == "6263")
        target.reader.refreshFromDisk()
        precondition(!f.calls.contains("LIVE-OPEN"))
        await wait("archive did not retire independently") { f.calls.contains("saved-close:40") }
        evidence.reader.close(); target.reader.close(); raw.reader.close(); model.close()
    }

    @MainActor private static func imageReader(_ f: SavedRepositoryFixture, _ model: AtlasSavedRepositoryModel,
        styled: Bool = true) async throws -> AtlasSavedReaderCapture {
        let capture = try await model.openMember(model.members!.items[0], from: model.info!.identity,
            readerTransport: f.readerTransport(), document: f.documentTransport)
        capture.reader.documentPreview.selectStyled(styled)
        capture.reader.documentPreview.prepare()
        await wait("saved image source preview did not prepare") {
            !capture.reader.documentPreview.busy && (styled
                ? capture.reader.documentPreview.displayPage != nil : capture.reader.documentPreview.page != nil)
        }
        return capture
    }
    @MainActor private static func savedImagesUseCapturedProviderAndSurviveArchiveClosure() async throws {
        let f = SavedRepositoryFixture(imageVectors: true), model = await opened(f)
        let capture = try await imageReader(f, model)
        let preview = capture.reader.documentPreview
        let sourcePage = capture.reader.page!, displayed = preview.displayPage!
        precondition(sourcePage.identity.pathBytes == Array("README.md".utf8) && !capture.reader.canRefresh)
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(displayed.images.count == 1 && displayed.imageNotice == nil)
        let image = displayed.images[0]
        precondition(image.width == 1 && image.height == 1 && image.byteCount == 4 && image.format == .png)
        precondition(image.target.destination == "logo.png")
        precondition(f.calls.contains("saved-image-enter:document-images-authorize:40:100:0:1"))
        precondition(f.calls.contains("saved-image-enter:document-image-prepare:40:100:0:1"))
#else
        precondition(displayed.images.isEmpty && displayed.imageNotice?.contains("decoding") == true)
        precondition(!f.calls.contains { $0.hasPrefix("saved-image-enter:") })
#endif
        // A pin uses its destination reader handle with the frozen source member,
        // rather than retaining or reusing the original handle's cache identity.
        let pinned = try await capture.reader.fork()
        pinned.documentPreview.prepare()
        await wait("pinned saved source did not prepare its independent preview") {
            !pinned.documentPreview.busy && pinned.documentPreview.displayPage != nil
        }
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(pinned.documentPreview.displayPage?.images.count == 1)
        precondition(f.calls.contains("saved-image-enter:document-image-prepare:40:101:0:1"))
#endif
        let requests = f.calls.filter { $0.hasPrefix("saved-image-enter:") }.count
        model.closeArchive()
        precondition(preview.displayPage?.id == displayed.id && capture.reader.page?.identity.matches(sourcePage.identity) == true
            && capture.reader.page?.originalHex == sourcePage.originalHex)
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(preview.displayPage!.images[0] === displayed.images[0],
            "Archive close discarded an independently retained decoded image")
#endif
        await wait("saved readers retained archive authority after close") { f.calls.contains("saved-close:40") }
        preview.prepareDisplay()
        await wait("closed saved provider prevented readable display replay") { !preview.busy }
        precondition(preview.displayPage?.images.isEmpty == true)
        precondition(preview.displayPage?.imageNotice?.contains("closed or replaced") == true)
        precondition(f.calls.filter { $0.hasPrefix("saved-image-enter:") }.count == requests)
        capture.reader.offsetInput = "4"; capture.reader.goToByte()
        await wait("retained Markdown stopped paging after archive close") { !capture.reader.busy }
        precondition(capture.reader.page?.originalHex == f.hex(f.source.dropFirst(4)))
        precondition(!f.calls.contains("LIVE-OPEN"))
        pinned.close(); capture.reader.close(); model.close()
    }

    @MainActor private static func savedImagesRevokeOnReplacementAndPreserveFailedReplacement() async throws {
        let f = SavedRepositoryFixture(imageVectors: true), model = await opened(f)
        let capture = try await imageReader(f, model), preview = capture.reader.documentPreview
        let original = model.info!.identity, source = capture.reader.page!
        f.corruptNext("open"); model.open(path: "/saved/refused.fcbs", accessLease: nil)
        await wait("failed saved-image replacement did not drain") { !model.busy }
        precondition(model.info?.identity == original)
        preview.prepareDisplay()
        await wait("original saved provider was lost after failed replacement") { !preview.busy }
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(preview.displayPage?.images.count == 1)
#endif
        model.open(path: "/saved/equal-content.fcbs", accessLease: nil)
        await wait("replacement archive did not open") { !model.busy }
        precondition(model.info?.identity.owner == 42 && model.info?.identity.digest == original.digest)
        let requests = f.calls.filter { $0.hasPrefix("saved-image-enter:") }.count
        preview.prepareDisplay()
        await wait("revoked old reader lost styled source replay") { !preview.busy }
        precondition(preview.displayPage?.images.isEmpty == true
            && preview.displayPage?.imageNotice?.contains("closed or replaced") == true)
        precondition(f.calls.filter { $0.hasPrefix("saved-image-enter:") }.count == requests)
        precondition(capture.reader.page?.identity.matches(source.identity) == true
            && capture.reader.page?.originalHex == source.originalHex)
        let fresh = try await imageReader(f, model)
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(fresh.reader.documentPreview.displayPage?.images.count == 1)
        precondition(f.calls.contains("saved-image-enter:document-image-prepare:42:101:0:1"))
#endif
        precondition(!f.calls.contains("LIVE-OPEN"))
        capture.reader.close(); fresh.reader.close(); model.close()
    }

#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
    private final class SavedImageAccessLease {}
    @MainActor private static func savedImageLateCompletionAndCancellationKeepSourceIndependent() async throws {
        for closing in [true, false] {
            let f = SavedRepositoryFixture(imageVectors: true)
            let model = AtlasSavedRepositoryModel(transport: f.savedTransport)
            var grant: SavedImageAccessLease? = SavedImageAccessLease()
            weak var held = grant
            model.open(path: "/saved/repository.fcbs", accessLease: grant)
            grant = nil
            await wait("archive grant did not open") { !model.busy }
            let capture = try await imageReader(f, model, styled: false)
            let preview = capture.reader.documentPreview, source = capture.reader.page!
            f.blockNextImage()
            preview.prepareDisplay()
            await wait("saved image prepare did not enter worker") { f.entered.wait(timeout: .now()) == .success }
            if closing {
                model.closeArchive()
                precondition(held != nil && !f.calls.contains("saved-close:40"),
                    "Archive grant retired before entered image acquisition drained")
            } else { preview.cancel() }
            f.resume.signal()
            await wait("entered image call did not drain") {
                f.calls.contains("saved-image-return:document-image-prepare:40:100:1") && !preview.busy
            }
            if closing {
                await wait("revoked archive did not retire after image drain") {
                    held == nil && f.calls.contains("saved-close:40")
                }
                precondition(preview.displayPage?.images.isEmpty == true)
                precondition(preview.displayPage?.imageNotice?.contains("closed or replaced") == true)
                let requests = f.calls.filter { $0.hasPrefix("saved-image-enter:") }.count
                preview.prepareDisplay()
                await wait("revoked provider blocked source display") { !preview.busy }
                precondition(f.calls.filter { $0.hasPrefix("saved-image-enter:") }.count == requests)
            } else {
                precondition(preview.displayPage == nil, "Canceled image work published a late display")
                // The same archive/source remains available for an explicit retry.
                preview.prepareDisplay()
                await wait("saved-image retry did not publish after canceled work drained") {
                    !preview.busy && preview.displayPage != nil
                }
                precondition(preview.displayPage?.images.count == 1)
            }
            precondition(capture.reader.page?.identity.matches(source.identity) == true
            && capture.reader.page?.originalHex == source.originalHex && !f.calls.contains("LIVE-OPEN"))
            capture.reader.close(); model.close()
        }
    }
#endif

    @MainActor private static func previewed(_ f: SavedRepositoryFixture, _ model: AtlasSavedRepositoryModel)
        async throws -> AtlasSavedReaderCapture {
        let source = try await model.openMember(model.members!.items[0], from: model.info!.identity,
            readerTransport: f.readerTransport(), document: f.documentTransport)
        precondition(source.archiveIdentity == model.info?.identity && model.canFollowDocumentLinks(from: source))
        source.reader.documentPreview.prepare()
        await wait("saved Markdown preview did not prepare") { !source.reader.documentPreview.busy }
        precondition(source.reader.documentPreview.canNavigate)
        source.reader.documentPreview.prepareLinks()
        await wait("saved Markdown links did not prepare") { !source.reader.documentPreview.busy }
        precondition(source.reader.documentPreview.links?.rows.count == 4)
        return source
    }

    @MainActor private static func savedPreviewLocalLinksAndHistory() async throws {
        for f in [SavedRepositoryFixture(headingVectors: true), SavedRepositoryFixture(lineEncoding: "utf8"),
                  SavedRepositoryFixture(lineEncoding: "utf16le"), SavedRepositoryFixture(lineEncoding: "utf16be"),
                  SavedRepositoryFixture()] {
            let model = await opened(f), source = try await previewed(f, model)
            let sourcePage = source.reader.page!, target = source.reader.documentPreview.links!.target(id: 1)!
            var activated: AtlasReaderDocumentLinkTarget?
            source.reader.documentPreview.openLink(target, openLocal: { activated = $0 })
            await wait("explicit saved local-link action did not verify the originating occurrence") {
                activated != nil && !source.reader.documentPreview.busy
            }
            precondition(activated == target && f.calls.contains("document-link:100:1"))
            let followed = try await model.openDocumentLink(activated!, from: source,
                readerTransport: f.readerTransport(), document: f.documentTransport)
            precondition(followed.member.id == 3 && followed.archiveIdentity == source.archiveIdentity)
            precondition(followed.reader.retainedCaptureSHA256 == f.members[3].digest && !followed.reader.canRefresh)
            if f.headingVectors { precondition(followed.evidenceLabel.contains("#caf-details")) }
            else if f.lineEncoding != nil { precondition(followed.evidenceLabel.contains("source line 2")) }
            else { precondition(followed.evidenceLabel.contains("no supported navigation"),
                "Unsupported fragments must keep the verified byte-zero fallback explanation") }
            precondition(source.reader.page?.identity.matches(sourcePage.identity) == true
                && source.reader.page?.originalHex == sourcePage.originalHex
                && source.reader.documentPreview.allows(target), "Following a link changed the source reader")
            precondition(f.calls.filter { $0.hasPrefix("prepare:") }.count == 1)
            var history = AtlasSavedReaderHistory(source)
            precondition(history.accept(followed) && history.current.id == followed.id && history.canBack)
            history.back()
            precondition(history.current.id == source.id && history.current.reader.page?.originalHex == sourcePage.originalHex)
            history.forward()
            precondition(history.current.id == followed.id)
            history.back()
            let second = source.reader.documentPreview.links!.target(id: 2)!
            let replacement = try await model.openDocumentLink(second, from: source,
                readerTransport: f.readerTransport(), document: f.documentTransport)
            precondition(history.accept(replacement) && !history.canForward && history.entries.count == 2)
            await wait("discarded forward reader did not retire") { f.calls.contains("reader-close:101") }
            precondition(f.calls.filter { $0.hasPrefix("prepare:") }.count == 1,
                "Onward navigation reparsed the archive instead of paging retained link metadata")
            model.closeArchive()
            precondition(!model.canFollowDocumentLinks(from: source) && !model.canFollowDocumentLinks(from: replacement))
            let calls = f.calls.count
            await refused("closed archive authorized a fresh target") {
                _ = try await model.openDocumentLink(target, from: source, readerTransport: f.readerTransport())
            }
            precondition(f.calls.count == calls)
            history.back()
            source.reader.offsetInput = "25"; source.reader.goToByte()
            await wait("original saved reader stopped paging after archive closure") { !source.reader.busy }
            precondition(history.current.id == source.id && source.reader.page?.start == 25
                && source.reader.page?.originalHex == f.hex(f.source.dropFirst(25)))
            precondition(!f.calls.contains("LIVE-OPEN"))
            history.close(); model.close()
        }
    }

    @MainActor private static func savedPreviewLinkIdentityAndRecovery() async throws {
        let f = SavedRepositoryFixture(headingVectors: true), model = await opened(f)
        let source = try await previewed(f, model)
        let target = source.reader.documentPreview.links!.target(id: 1)!
        let first = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(f.linkObject(1)).utf8))
        var duplicate = f.linkObject(1)
        duplicate["link_id"] = "2"; duplicate["source_link_id"] = "2"; duplicate["block_index"] = "1"
        let sameDestination = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(duplicate).utf8))
        precondition(first.matchesDocumentOccurrence(target, source: source.member)
            && !sameDestination.matchesDocumentOccurrence(target, source: source.member))
        let secondTarget = AtlasReaderDocumentLinkTarget(inventory: target.inventory, pageID: target.pageID,
            link: AtlasReaderDocumentLink(id: 2, blockIndex: 1, evidence: target.link.evidence,
                destination: target.link.destination, display: target.link.display, kind: .local, fragment: nil))
        precondition(sameDestination.matchesDocumentOccurrence(secondTarget, source: source.member)
            && !first.matchesDocumentOccurrence(secondTarget, source: source.member),
            "Equal destinations lost their independent parser occurrence/block identity")
        let callsBeforeForged = f.calls.count
        await refused("a forged but equal-destination occurrence reached archive work") {
            _ = try await model.openDocumentLink(secondTarget, from: source, readerTransport: f.readerTransport())
        }
        precondition(f.calls.count == callsBeforeForged)

        f.corruptNext("build-lost")
        await refused("lost relationship build receipt was treated as a verified target") {
            _ = try await model.openDocumentLink(target, from: source, readerTransport: f.readerTransport())
        }
        precondition(model.relationshipGeneration == 1 && f.calls.filter { $0.hasPrefix("prepare:") }.count == 1)
        let recovered = try await model.openDocumentLink(target, from: source, readerTransport: f.readerTransport())
        precondition(recovered.member.id == 3 && f.calls.filter { $0.hasPrefix("prepare:") }.count == 1)
        recovered.reader.close()

        for fault in ["document-link-occurrence", "document-link-block", "document-link-destination",
                      "document-link-digest", "document-link-path", "document-link-range", "document-link-omitted"] {
            let admissions = f.calls.filter { $0.hasPrefix("reader-create:") }.count
            f.corruptNext(fault)
            await refused("mismatched saved link evidence admitted a target: \(fault)") {
                _ = try await model.openDocumentLink(target, from: source, readerTransport: f.readerTransport())
            }
            precondition(f.calls.filter { $0.hasPrefix("reader-create:") }.count == admissions
                && source.reader.documentPreview.allows(target), "Lookup failure discarded the originating preview")
            if fault == "document-link-omitted" { precondition(model.notice.contains("coverage may be partial")) }
        }
        let missing = source.reader.documentPreview.links!.target(id: 3)!
        let admissions = f.calls.filter { $0.hasPrefix("reader-create:") }.count
        await refused("uncaptured saved target was opened from the working tree") {
            _ = try await model.openDocumentLink(missing, from: source, readerTransport: f.readerTransport())
        }
        precondition(model.notice.contains("no captured target")
            && f.calls.filter { $0.hasPrefix("reader-create:") }.count == admissions)

        source.reader.documentPreview.widthInput = "80"; source.reader.documentPreview.prepare()
        let beforeReflow = f.calls.filter { $0.hasPrefix("links:") || $0.hasPrefix("prepare:") }.count
        await refused("reflowed preview reused a stale link target") {
            _ = try await model.openDocumentLink(target, from: source, readerTransport: f.readerTransport())
        }
        await wait("reflow did not finish") { !source.reader.documentPreview.busy }
        precondition(f.calls.filter { $0.hasPrefix("links:") || $0.hasPrefix("prepare:") }.count == beforeReflow)
        source.reader.documentPreview.prepareLinks()
        await wait("reflowed links did not reload") { !source.reader.documentPreview.busy }
        let current = source.reader.documentPreview.links!.target(id: 1)!
        precondition(current.inventory.generation != target.inventory.generation)

        let original = source.reader.page!
        model.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("equal-content archive replacement did not finish") { !model.busy }
        precondition(model.info?.identity.digest == source.archiveIdentity?.digest
            && model.info?.identity.owner != source.owner && !model.canFollowDocumentLinks(from: source))
        let calls = f.calls.count
        await refused("same saved pathname and bytes revived the old archive capability") {
            _ = try await model.openDocumentLink(current, from: source, readerTransport: f.readerTransport())
        }
        precondition(f.calls.count == calls && source.reader.page?.identity.matches(original.identity) == true
            && source.reader.page?.originalHex == original.originalHex && !f.calls.contains("LIVE-OPEN"))
        source.reader.close(); model.close()
    }

    @MainActor private static func savedPreviewLateHandoffs() async throws {
        for action in ["cancel", "reflow", "close"] {
            let f = SavedRepositoryFixture(lineEncoding: "utf16le"), model = await opened(f)
            let source = try await previewed(f, model)
            let original = source.reader.page!, target = source.reader.documentPreview.links!.target(id: 1)!
            f.blockNextHandoff()
            let pending = Task {
                try await model.openDocumentLink(target, from: source, readerTransport: f.readerTransport())
            }
            await wait("saved document handoff did not enter") { f.entered.wait(timeout: .now()) == .success }
            if action == "cancel" { pending.cancel() }
            else if action == "close" { model.close() }
            else {
                source.reader.documentPreview.widthInput = "80"; source.reader.documentPreview.prepare()
                await wait("source preview could not reflow independently of the target transfer") {
                    !source.reader.documentPreview.busy
                }
            }
            precondition(!f.calls.contains("saved-close:40") && !f.calls.contains("reader-close:100"))
            f.resume.signal()
            await refused("late \(action) target escaped its originating preview") { _ = try await pending.value }
            await wait("canceled or stale saved-link destination did not retire") { f.calls.contains("reader-close:101") }
            precondition(!f.calls.contains("reader-close:100") && source.reader.page?.identity.matches(original.identity) == true
                && source.reader.page?.originalHex == original.originalHex && !f.calls.contains("LIVE-OPEN"))
            if action == "close" {
                await wait("closed archive grant did not drain") { f.calls.contains("saved-close:40") }
            }
            source.reader.close(); model.close()
        }
    }

    @MainActor private static func savedReaderHistoryIsBounded() async throws {
        let f = SavedRepositoryFixture(), model = await opened(f)
        let identity = model.info!.identity, member = model.members!.items[0]
        let first = try await model.openMember(member, from: identity, readerTransport: f.readerTransport())
        var history = AtlasSavedReaderHistory(first)
        for _ in 0..<4 {
            let next = try await model.openMember(member, from: identity, readerTransport: f.readerTransport())
            precondition(history.accept(next))
        }
        precondition(history.entries.count == AtlasSavedReaderHistory.capacity
            && history.position == AtlasSavedReaderHistory.capacity - 1)
        await wait("oldest history capture was not retired at the bound") { f.calls.contains("reader-close:100") }
        let forwardOwner = history.current.reader.page!.identity.owner
        history.back(); history.back()
        let replacement = try await model.openMember(member, from: identity, readerTransport: f.readerTransport())
        precondition(history.accept(replacement) && !history.canForward && history.entries.count == 3)
        await wait("abandoned forward capture was not retired") {
            f.calls.contains("reader-close:\(forwardOwner)")
        }
        model.open(path: "/saved/other.fcbs", accessLease: nil)
        await wait("history archive replacement did not finish") { !model.busy }
        let foreign = try await model.openMember(model.members!.items[0], from: model.info!.identity,
            readerTransport: f.readerTransport())
        precondition(!history.accept(foreign) && history.current.id == replacement.id)
        foreign.reader.close()
        history.close(); history.close()
        precondition(history.closed && !history.canBack && !history.canForward)
        await wait("history retained sources did not retire") {
            (100...106).allSatisfy { f.calls.contains("reader-close:\($0)") }
        }
        model.close()
    }

    @MainActor private static func capturedSourceLineNavigationAndAlignment() async throws {
        for encoding in ["utf8", "utf16le", "utf16be"] {
            let f = SavedRepositoryFixture(lineEncoding: encoding), model = await prepared(f)
            let page = model.relationships!, link = page.links[0]
            let expected = f.lineBounds
            precondition(link.fragmentResolution == .resolvedLines && link.fragmentSlug == "L2"
                && link.targetRange?.start == expected.0 && link.targetRange?.end == expected.1)
            let capture = try await model.openLink(link, from: page, side: .target, readerTransport: f.readerTransport())
            let bytes = f.members[3].bytes!, bom = encoding == "utf8" ? 0 : 2
            precondition(capture.reader.page?.identity.encoding == encoding
                && capture.reader.page?.originalHex == f.hex(bytes.dropFirst(bom)))
            precondition(capture.evidenceLabel.contains("source line 2") && !capture.evidenceLabel.contains("heading")
                && capture.evidenceLabel.contains("\(expected.0)..<\(expected.1)") && !capture.reader.canRefresh)
            model.closeArchive()
            capture.reader.offsetInput = String(expected.0); capture.reader.goToByte()
            await wait("saved source-line capture did not survive archive closure") { !capture.reader.busy }
            precondition(capture.reader.page?.start == expected.0 && capture.reader.canGoBack
                && capture.reader.page?.originalHex == f.hex(bytes.dropFirst(Int(expected.0))))
            capture.reader.back()
            await wait("saved source-line context did not survive Back") { !capture.reader.busy }
            precondition(capture.reader.page?.start == UInt64(bom) && capture.reader.canPin && !f.calls.contains("LIVE-OPEN"))
            capture.reader.close(); model.close()
        }
        // The relationship page has no encoding authority. A row may only
        // acquire a source anchor after its independently opened capture agrees.
        let invalidRanges: [(UInt64, UInt64)] = [(16, 19), (15, 20), (16, 58)]
        for range in invalidRanges {
            let f = SavedRepositoryFixture(lineEncoding: "utf16le", lineRange: range), model = await prepared(f)
            let page = model.relationships!, link = page.links[0]
            await refused("unaligned or out-of-capture saved line range opened a reader") {
                _ = try await model.openLink(link, from: page, side: .target, readerTransport: f.readerTransport())
            }
            if range.1 > UInt64(f.members[3].bytes!.count) {
                precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") || $0.hasPrefix("handoff:") }),
                    "An out-of-member line range must fail before reader admission")
            } else {
                await wait("invalid saved line candidate did not retire") { f.calls.contains("reader-close:100") }
            }
            precondition(model.relationships?.generation == page.generation
                && model.relationships?.links.first?.matches(link) == true && !f.calls.contains("LIVE-OPEN"))
            model.close()
        }
    }
    @MainActor private static func capturedHeadingNavigationAndFrozenReceipts() async throws {
        let f = SavedRepositoryFixture(headingVectors: true), model = await prepared(f)
        let page = model.relationships!, link = page.links[0]
        precondition(link.fragmentResolution == .resolved && link.fragmentSlug == "caf-details")
        precondition(link.suffix == "#caf-%64etails" && link.targetRange?.start == 207 && !link.fragmentUnresolved)
        var changed = f.linkObject(1)
        changed["target_range"] = ["start": "208", "end": "223"]
        let forged = try JSONDecoder().decode(AtlasSavedLink.self, from: Data(f.encode(changed).utf8))
        await refused("a changed heading range rebound the accepted link") {
            _ = try await model.openLink(forged, from: page, side: .target, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        let opened = try await model.openLink(link, from: page, side: .target, readerTransport: f.readerTransport())
        precondition(opened.reader.page?.start == 79 && f.calls.contains("reader-window:100:79"))
        precondition(opened.reader.page?.originalHex == f.hex(f.headingBytes.dropFirst(79)))
        precondition(opened.evidenceLabel.contains("#caf-details") && opened.evidenceLabel.contains("207..<223"))
        model.prepareRelationships(); await wait("heading projection did not advance") { !model.busy }
        await refused("an old qualified heading survived generation replacement") {
            _ = try await model.openLink(link, from: page, side: .target, readerTransport: f.readerTransport())
        }
        model.closeArchive()
        opened.reader.offsetInput = "207"; opened.reader.goToByte()
        await wait("captured heading reader lost its independent source") { !opened.reader.busy }
        precondition(opened.reader.page?.originalHex == f.hex(f.headingBytes.dropFirst(207)))
        precondition(!f.calls.contains("LIVE-OPEN"))
        opened.reader.close(); model.close()

        for fault in ["heading-range", "heading-offset", "heading-slug", "heading-resolution", "selection"] {
            let f = SavedRepositoryFixture(headingVectors: true), model = await prepared(f), page = model.relationships!
            f.corruptNext(fault)
            await refused("a changed heading receipt was accepted: \(fault)") {
                _ = try await model.openLink(page.links[0], from: page, side: .target, readerTransport: f.readerTransport())
            }
            await wait("rejected heading reader did not retire") { f.calls.contains("reader-close:100") }
            precondition(f.calls.filter { $0 == "handoff:100" }.count == 1)
            model.close()
        }
    }

    @MainActor private static func failedReplacementAndGenerationRecovery() async {
        let f = SavedRepositoryFixture(), model = await prepared(f)
        let identity = model.info!.identity, old = model.relationships!
        f.corruptNext("build"); model.prepareRelationships()
        await wait("refused build did not reconcile") { !model.busy }
        precondition(model.relationshipGeneration == 1 && model.relationships?.links.map(\.id) == old.links.map(\.id))
        precondition(f.calls.filter { $0 == "prepare:40:2" }.count == 1 && f.calls.contains("info:40"))
        model.prepareRelationships()
        await wait("new generation did not prepare after refused attempt") { !model.busy }
        precondition(model.relationshipGeneration == 3)
        f.corruptNext("open"); model.open(path: "/saved/refused.fcbs", accessLease: nil)
        await wait("refused replacement did not drain") { !model.busy }
        precondition(model.info?.identity == identity && model.relationshipGeneration == 3)
        precondition(f.calls.filter { $0 == "open:41" }.count == 1 && f.calls.filter { $0 == "info:41" }.count == 1)
        await wait("failed replacement handle did not retire") { f.calls.contains("saved-close:41") }
        precondition(!f.calls.contains("saved-close:40"))
        model.close()
    }

    @MainActor private static func savedExportDigestPinsReplacement() async {
        let f = SavedRepositoryFixture(), model = await opened(f)
        let original = model.info!.identity
        let expected = String(repeating: "e", count: 64)
        model.open(path: "/saved/export.fcbs", accessLease: nil, expectedDigest: expected)
        await wait("mismatched exported archive did not drain") { !model.busy }
        precondition(model.info?.identity == original && !f.calls.contains("members:41:0:64"))
        await wait("mismatched candidate did not retire") { f.calls.contains("saved-close:41") }
        f.corruptNext("open-reply")
        model.open(path: "/saved/export.fcbs", accessLease: nil, expectedDigest: expected)
        await wait("reconciled mismatch did not drain") { !model.busy }
        precondition(model.info?.identity == original && f.calls.contains("info:42")
            && !f.calls.contains("members:42:0:64"))
        model.open(path: "/saved/export.fcbs", accessLease: nil, expectedDigest: f.archiveDigest)
        await wait("matching saved digest did not open") { !model.busy }
        precondition(model.info?.identity.owner == 43 && model.info?.identity.digest == f.archiveDigest)
        let before = f.calls.count
        model.open(path: "/saved/export.fcbs", accessLease: nil, expectedDigest: "invalid")
        precondition(f.calls.count == before && !model.busy)
        model.close()
    }

    @MainActor private static func staleRowsAndForeignRegistryCannotTriggerHandoff() async {
        let f = SavedRepositoryFixture(), model = await prepared(f)
        let oldPage = model.relationships!, oldIdentity = model.info!.identity, oldMember = model.members!.items[1]
        model.prepareRelationships(); await wait("replacement generation did not prepare") { !model.busy }
        await refused("old relationship occurrence rebound into new generation") {
            _ = try await model.openLink(oldPage.links[0], from: oldPage, side: .evidence, readerTransport: f.readerTransport())
        }
        let page = model.relationships!
        await refused("a foreign reader registry was admitted") {
            _ = try await model.openLink(page.links[0], from: page, side: .target,
                readerTransport: f.readerTransport(domain: UUID()))
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") || $0.hasPrefix("handoff:") }))
        model.open(path: "/saved/equal-bytes-other-archive.fcbs", accessLease: nil)
        await wait("second archive did not open") { !model.busy }
        precondition(model.info?.identity.owner == 41 && model.info?.identity.digest == oldIdentity.digest)
        model.selectMember(oldMember, from: oldIdentity)
        precondition(model.selectedMember?.id == 0)
        await refused("old member rebound through equal archive bytes and ordinal") {
            _ = try await model.openMember(oldMember, from: oldIdentity, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") || $0.hasPrefix("handoff:") }))
        model.close()
    }

    @MainActor private static func invalidMetadataAndReceiptsRetireDestinations() async {
        let f = SavedRepositoryFixture(), model = await prepared(f), page = model.relationships!
        f.corruptNext("metadata")
        await refused("evidence metadata changed before reader admission") {
            _ = try await model.openLink(page.links[0], from: page, side: .evidence, readerTransport: f.readerTransport())
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.close()
        for fault in ["lost", "owner", "archive", "generation", "selection", "digest", "live",
                      "nested-owner", "nested-path", "inherited-query", "page-bytes"] {
            let f = SavedRepositoryFixture(), model = await prepared(f), page = model.relationships!
            f.corruptNext(fault)
            await refused("invalid saved handoff accepted: \(fault)") {
                _ = try await model.openLink(page.links[0], from: page, side: .evidence, readerTransport: f.readerTransport())
            }
            precondition(model.info?.identity.owner == 40 && model.relationshipGeneration == 1 && !model.busy)
            await wait("initialized but rejected reader was not retired: \(fault)") { f.calls.contains("reader-close:100") }
            precondition(f.calls.filter { $0 == "handoff:100" }.count == 1 && !f.calls.contains("LIVE-OPEN"))
            model.close()
        }
    }

    @MainActor private static func closedArchiveRejectsLateHandoffAndDrainsItsLease() async {
        let f = SavedRepositoryFixture(), model = await prepared(f), page = model.relationships!
        f.blockNextHandoff()
        let pending = Task {
            try await model.openLink(page.links[0], from: page, side: .target, readerTransport: f.readerTransport())
        }
        await wait("saved handoff did not enter worker") { f.entered.wait(timeout: .now()) == .success }
        model.close()
        precondition(!f.calls.contains("saved-close:40"), "archive retired before entered handoff drained")
        f.resume.signal()
        await refused("late transfer escaped closed archive") { _ = try await pending.value }
        await wait("late destination or archive did not retire") {
            f.calls.contains("reader-close:100") && f.calls.contains("saved-close:40")
        }
        precondition(!f.calls.contains("LIVE-OPEN") && model.closed && model.info == nil)
    }
}
#endif

import Foundation
import Dispatch

private final class ProjectRefreshChangeDriver: AtlasProjectChangeDriver, @unchecked Sendable {
    private let lock = NSLock()
    private var delivery: (UUID, @Sendable (UUID, AtlasProjectChangeEvent) -> Void)?
    func watch(root: String, generation: UUID, accessLease: AnyObject?,
               emit: @escaping @Sendable (UUID, AtlasProjectChangeEvent) -> Void) {
        lock.lock(); delivery = (generation, emit); lock.unlock()
    }
    func stop() { lock.lock(); delivery = nil; lock.unlock() }
    func emit(_ event: AtlasProjectChangeEvent) {
        lock.lock(); let current = delivery; lock.unlock()
        if let current { current.1(current.0, event) }
    }
}

/// Only the foreign boundary is injected. Production page admission, current
/// row authority, recovery and retained-reader scheduling remain in use.
private final class ProjectBrowserFixture: @unchecked Sendable {
    struct Session { var latest: UInt64 = 1; var paused = false }
    let domain = UUID(), entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    let source = Array("captured\n".utf8)
    let digest = "af9f5d825b4a9e493a23ea438db355287c4320107eb98c3542879fef26b82628"
    let headingSource = Array("preface\n\n## Details\n\nTarget.\n".utf8)
    let headingDigest = "12e28cc36046d8f48dd90d5364790e2d5d591c7c9b1658dcd636125a631bd59d"
    let lineSource = Array("first\r\n\r\nlet x = 7;\r\nlast\r\n".utf8)
    let lineDigest = "5cca6e0d05bfa2b08813fc9f5f62c8beef040de0f7898560647e69d4f64d8b02"
    let emptyFirst: Bool
    let completeFirst: Bool
    let fragmentStatus: String
    let repositoryRules: Bool
    let policyAware: Bool
    let ruleFailure: String?
    let observedBytes: UInt64
    private let lock = NSLock()
    private var sessions: [UInt64: Session] = [:], readers: [UInt64: [UInt8]] = [:]
    private var policies: [UInt64: AtlasDiscoveryPolicy] = [:]
    private var policyOverride: AtlasDiscoveryPolicy?
    private var receipts: [UInt64: (page: UInt64, file: UInt64)] = [:]
    private var documents: [UInt64: (generation: UInt64, width: UInt64)] = [:]
    private var nextOwner: UInt64 = 40, nextReader: UInt64 = 100
    private var nextDirectFile: UInt64 = 1 << 63
    private var fault: String?, blocked = false
    private var log: [String] = []
    init(emptyFirst: Bool = false, completeFirst: Bool = false, fragmentStatus: String = "unsupported",
        repositoryRules: Bool = false, ruleFailure: String? = nil, observedBytes: UInt64 = 4096,
        policyAware: Bool = false) {
        precondition(["none", "document-start", "resolved", "missing-heading", "ambiguous",
            "limited", "unsupported", "invalid", "resolved-lines", "missing-line"].contains(fragmentStatus))
        precondition(ruleFailure == nil || repositoryRules)
        self.emptyFirst = emptyFirst; self.completeFirst = completeFirst; self.fragmentStatus = fragmentStatus
        self.repositoryRules = repositoryRules; self.ruleFailure = ruleFailure
        self.observedBytes = observedBytes; self.policyAware = policyAware
    }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    var calls: [String] { locked { log } }
    func corrupt(_ value: String) { locked { fault = value } }
    func blockNext() { locked { blocked = true } }
    func overridePolicy(_ policy: AtlasDiscoveryPolicy?) { locked { policyOverride = policy } }
    func json(_ value: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }
    func hex(_ bytes: some Sequence<UInt8>) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
    func path(_ bytes: [UInt8]) -> [String: Any] {
        ["encoding": "unix-bytes", "hex": hex(bytes), "display": String(bytes: bytes, encoding: .utf8) ?? "\\xff.rs"]
    }
    func raw(_ page: UInt64) -> [UInt8] {
        if page == 2 { return [255, 46, 114, 115] }
        if page == 3 && !["unsupported", "resolved-lines", "missing-line"].contains(fragmentStatus) { return Array("src/guide.md".utf8) }
        return Array("src/p\(page).rs".utf8)
    }
    private func sourceBytes(for raw: [UInt8]) -> [UInt8] {
        if fragmentStatus == "resolved-lines" && raw == self.raw(3) { return lineSource }
        return fragmentStatus == "resolved" && raw == self.raw(3) ? headingSource : source
    }
    private func captureDigest(for raw: [UInt8]) -> String {
        if fragmentStatus == "resolved-lines" && raw == self.raw(3) { return lineDigest }
        return fragmentStatus == "resolved" && raw == self.raw(3) ? headingDigest : digest
    }
    private var fragmentSuffix: String {
        switch fragmentStatus {
        case "none": return ""
        case "document-start": return "#"
        case "missing-heading": return "#absent"
        case "resolved-lines": return "#%4C2-L3"
        case "missing-line": return "#L999"
        case "ambiguous": return "#repeat-2"
        case "invalid": return "#%ff"
        default: return "#details"
        }
    }
    private var fragmentSlug: String? {
        switch fragmentStatus {
        case "none", "document-start", "invalid": return nil
        case "missing-heading": return "absent"
        case "resolved-lines": return "L2-L3"
        case "missing-line": return "L999"
        case "ambiguous": return "repeat-2"
        default: return "details"
        }
    }
    func row(_ page: UInt64) -> [String: Any] {
        ["file_id": String(page - (emptyFirst ? 1 : 0)), "path": path(raw(page)), "observed_bytes": String(observedBytes)]
    }
    private func ruleEvidence(scopeComplete: Bool) -> [String: Any] {
        let diagnostics: [[String: Any]] = ruleFailure.map {
            [["path": path(Array("nested/.gitignore".utf8)), "code": $0]]
        } ?? []
        return ["observed_rules_complete": ruleFailure == nil, "scope_complete": scopeComplete,
            "configuration_bytes_read": "24", "configuration_read_calls": "2", "configuration_checks": "6",
            "files_read": "2", "files_loaded": ruleFailure == nil ? "2" : "1", "rules_loaded": "2",
            "compiled_admission_bytes": "256", "match_steps": "12", "failed_files": ruleFailure == nil ? "0" : "1",
            "unresolved_paths": "0", "diagnostics_omitted": "0", "diagnostics": diagnostics,
            "limits": ["max_file_bytes": "16384", "max_total_bytes": "65536", "max_files": "256",
                "max_checks": "32768", "max_read_calls": "65536", "max_rules": "1024", "max_pattern_bytes": "512",
                "max_compiled_bytes": "16777216", "max_match_steps": "1000000", "max_total_match_steps": "64000000"]]
    }
    func header(_ owner: UInt64 = 40, command: String = "info", latest: UInt64 = 1, paused: Bool = false) -> [String: Any] {
        let first = latest > 4 ? latest - 3 : 1
        let pages = Array(first...latest), files = pages.filter { !(emptyFirst && $0 == 1) }
        let count = latest - (emptyFirst ? 1 : 0)
        let partialRules = ruleFailure != nil
        let complete = completeFirst && latest == 1 && !paused && !partialRules
        var out: [String: Any] = ["schema": "fcb.project-catalog-session/1", "status": "ok", "command": command, "owner": String(owner),
            "identity_scope": "retained-session", "ordering": "provisional-discovery-order",
            "policy": "product-defaults/no-rule-files-v1", "native_presented": false,
            "discovery_source_bytes_read": "0", "discovery_source_read_calls": "0",
            "state": partialRules ? "partial" : (paused ? "paused" : (complete ? "complete" : "discovering")),
            "more": !complete && !partialRules, "paused": paused && !partialRules, "discovery_complete": complete,
            "latest_page": String(latest), "first_retained_page": String(first), "retained_pages": String(pages.count),
            "retained_files": String(files.count), "retained_path_bytes": String(files.reduce(0) { $0 + raw($1).count }),
            "catalogued_files": String(count),
            "limits": ["page_entries": "256", "page_path_bytes": "67584", "max_path_bytes": "2048",
                "retained_pages": "4", "retained_files": "1024", "retained_path_bytes": "270336"],
            "discovery": ["files": String(count), "directories": String(latest), "excluded_entries": "0",
                "symlinks_not_followed": "0", "special_objects": "0", "unavailable": "0", "cycles": "0",
                "path_limited": "0", "depth_limited": "0", "queue_refused": "0"]]
        if repositoryRules {
            out["policy"] = "repository-rules-v1"
            out["rule_files_enabled"] = true
            out["rule_policy"] = ruleEvidence(scopeComplete: complete)
        }
        if let selected = policies[owner] {
            let policy = policyOverride ?? selected
            out["policy"] = policy.wireName; out["rule_files_enabled"] = !policy.includesExcluded
            out["rule_policy"] = policy.includesExcluded ? NSNull() : ruleEvidence(scopeComplete: complete) as Any
        }
        return out
    }
    func page(_ id: UInt64 = 1, owner: UInt64 = 40, latest: UInt64 = 1, paused: Bool = false) -> [String: Any] {
        var out = header(owner, command: "page", latest: latest, paused: paused)
        out["page_id"] = String(id); out["after_page"] = String(id - 1)
        out["files"] = emptyFirst && id == 1 ? [] : [row(id)]
        return out
    }
    private func readerHeader(_ owner: UInt64, raw: [UInt8], command: String) -> [String: Any] {
        ["schema": "fcb.reader-session/1", "status": "ok", "command": command, "owner": String(owner),
            "file_id": "1", "source_revision": "1", "captured_bytes": String(sourceBytes(for: raw).count), "encoding": "utf8",
            "path": path(raw), "capture_origin": "host-supplied", "capture_sha256": captureDigest(for: raw),
            "additional_source_bytes_read": "0", "native_presented": false]
    }
    private func readerInfo(_ owner: UInt64, raw: [UInt8]) -> [String: Any] {
        var out = readerHeader(owner, raw: raw, command: "info")
        out["initial_source_bytes_read"] = "0"; out["initial_read_calls"] = "0"
        out["accepted_query_generation"] = NSNull(); out["accepted_outline_generation"] = NSNull()
        out["accepted_document_generation"] = NSNull()
        return out
    }
    private func window(_ owner: UInt64, raw: [UInt8], start: UInt64, limit: UInt64) -> [String: Any] {
        let source = sourceBytes(for: raw)
        let end = min(UInt64(source.count), start + limit), bytes = source[Int(start)..<Int(end)]
        var out = readerHeader(owner, raw: raw, command: "window")
        out["requested_original_range"] = ["start": String(start), "end": String(end)]
        out["visible_range"] = ["start": String(start), "end": String(end)]
        out["text_kind"] = "logical-captured-text-not-shaped"; out["text"] = String(decoding: bytes, as: UTF8.self)
        out["original_hex"] = hex(bytes); out["range_limited"] = false; out["boundaries_adjusted"] = false
        out["has_replacements"] = false; out["first_physical_line"] = NSNull(); out["selection"] = NSNull()
        out["next_offset"] = end < UInt64(source.count) ? String(end) as Any : NSNull()
        return out
    }
    private func documentDestination(_ raw: [UInt8]) -> String {
        raw == self.raw(3) ? "p1.rs" : (["unsupported", "resolved-lines", "missing-line"].contains(fragmentStatus)
            ? "p3.rs" : "guide.md") + fragmentSuffix
    }
    /// Bounded logical output at the injected boundary. The sample capture is
    /// unchanged; neither the fixture nor native model implements a Markdown
    /// parser. Rust's real parser/receipt integration has its separate tests.
    private func document(_ owner: UInt64, command: String, generation: UInt64,
        width newWidth: UInt64? = nil, first: UInt64 = 0, anchor: UInt64? = nil) -> String? {
        precondition(!Thread.isMainThread)
        return locked {
            guard let raw = readers[owner] else { return nil }
            if let newWidth { documents[owner] = (generation, newWidth) }
            guard let accepted = documents[owner], accepted.generation == generation else { return nil }
            log.append("\(command):\(owner):\(generation)")
            var out = readerHeader(owner, raw: raw, command: command)
            out["document_generation"] = String(generation); out["document_ready"] = true
            out["layout_complete"] = true; out["native_shaped"] = false
            out["rendering"] = "logical-frankenmarkdown-flow"
            out["source_mapping"] = "enclosing-regions-not-glyph-exact"
            out["width_columns"] = String(accepted.width); out["parser_source_base"] = "0"
            out["total_flow_lines"] = "1"; out["total_headings"] = "0"; out["rendered_utf8_bytes"] = "8"
            if command == "document-prepare" || command == "document-window" || command == "document-from-source" {
                if let anchor { out["original_anchor"] = String(anchor) }
                precondition(first == 0)
                out["first_flow_line"] = "0"; out["next_flow_line"] = NSNull(); out["whole_document_visible"] = true
                out["flow_lines"] = [["flow_line": "0", "text": "captured",
                    "rendered_utf8_range": ["start": "0", "end": "8"],
                    "enclosing_original_range": ["start": "0", "end": String(sourceBytes(for: raw).count)]] as [String: Any]]
                out["headings"] = [] as [String]; out["next_heading"] = NSNull()
            } else {
                let destination = documentDestination(raw)
                let link: [String: Any] = ["link_id": "1", "block_index": "0",
                    "evidence_range": ["start": "0", "end": String(sourceBytes(for: raw).count)], "destination": destination,
                    "destination_display": destination, "kind": "local-reference", "fragment_slug": NSNull()]
                out["links_ready"] = true; out["links_complete"] = true; out["links_truncated"] = false
                out["links_seen"] = "1"; out["retained_links"] = "1"; out["parser_diagnostics"] = "0"
                out["evidence_precision"] = "whole-captured-markdown-document"
                if command == "document-link" {
                    out["link"] = link; out["activated"] = false
                } else {
                    precondition(first == 0)
                    out["first_link"] = "0"; out["links"] = [link]; out["next_link"] = NSNull()
                }
            }
            return json(out)
        }
    }
    var documentTransport: AtlasReaderDocumentTransport {
        .init(prepare: { [self] owner, generation, width in
            document(owner, command: "document-prepare", generation: generation, width: width)
        }, window: { [self] owner, generation, first, count in
            precondition(count == 64)
            return document(owner, command: "document-window", generation: generation, first: first)
        }, headings: { _, _, _, _ in nil }, heading: { _, _, _, _ in nil },
        fromSource: { [self] owner, generation, offset, count in
            precondition(count == 64)
            return document(owner, command: "document-from-source", generation: generation, anchor: offset)
        }, source: { _, _, _, _, _ in nil }, copy: { _, _, _, _, _ in nil },
        prepareLinks: { [self] owner, generation, limit in
            precondition(limit == 4096)
            return document(owner, command: "document-links-prepare", generation: generation)
        }, links: { [self] owner, generation, first, count in
            precondition(count == 64)
            return document(owner, command: "document-links", generation: generation, first: first)
        }, link: { [self] owner, generation, id, count in
            precondition(id == 1 && count == 64)
            return document(owner, command: "document-link", generation: generation)
        })
    }
    /// An image-only display from the injected service. Image authority is
    /// recorded and then refused, so these tests exercise production routing
    /// and grant lifetime without performing codec work.
    private func imageDisplay(_ owner: UInt64, generation: UInt64, width: UInt64, first: UInt64) -> String? {
        precondition(!Thread.isMainThread)
        return locked {
            guard let raw = readers[owner], documents[owner]?.generation == generation else { return nil }
            var out = readerHeader(owner, raw: raw, command: "document-display-prepare")
            let bounds: [String: Double] = ["x": 0, "y": 0, "width": 64, "height": 64]
            out["document_generation"] = String(generation); out["display_width_points"] = String(width)
            out["rendering"] = "bundled-frankenmarkdown-display"
            out["native_shaped"] = false; out["glyph_shaped"] = true
            out["source_mapping"] = "enclosing-ast-blocks-not-glyph-exact"
            out["source_ranges_qualified"] = true; out["total_display_items"] = "1"
            out["unresolved_images"] = "1"; out["display_bounds"] = bounds
            out["fonts"] = [[String: String]](); out["first_display_item"] = String(first)
            out["display_items"] = [[
                "item_index": "0", "kind": "image", "bounds": bounds,
                "enclosing_original_range": ["start": "0", "end": String(sourceBytes(for: raw).count)],
                "request_id": "17", "destination": "assets/red.png", "alt_text": "Red pixel", "is_resolved": false
            ]] as [[String: Any]]
            out["next_display_item"] = NSNull()
            return json(out)
        }
    }
    var imageDocumentTransport: AtlasReaderDocumentTransport {
        var transport = documentTransport
        transport.prepareDisplay = { [self] owner, generation, width in
            imageDisplay(owner, generation: generation, width: width, first: 0)
        }
        transport.displayFont = { _, _, _, _, _ in preconditionFailure("Image-only display requested fonts") }
        transport.displayPage = { _, _, _, _ in preconditionFailure("Image fixture unexpectedly paginated") }
        transport.displayFromSource = { _, _, _, _ in preconditionFailure("Image fixture unexpectedly restored a source anchor") }
        transport.imagesAuthorize = { [self] owner, _, root, relative in
            precondition(!Thread.isMainThread)
            let pause = locked {
                log.append("image-authorize:\(owner):\(root):\(relative)")
                let pause = blocked; blocked = false; return pause
            }
            if pause { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
            return json(["schema": "fcb.reader-session/1", "status": "error", "owner": String(owner),
                "exit_code": "2", "error": ["code": "DOCUMENT_IMAGE_ORIGIN_CHANGED"]])
        }
        transport.imagePrepare = { _, _, _, _ in preconditionFailure("Refused image source was read") }
        transport.imageChunk = { _, _, _, _, _, _ in preconditionFailure("Refused image source supplied bytes") }
        return transport
    }
    private var policyOpen: AtlasProjectBrowserTransport.OpenWithPolicy? {
        guard policyAware else { return nil }
        return { [self] owner, root, policy in
            locked { policies[owner] = policy; log.append("policy:\(owner):\(policy.rawValue)") }
            return transport.run(owner, .open(root))
        }
    }
    var transport: AtlasProjectBrowserTransport {
        AtlasProjectBrowserTransport(create: { [self] in locked { let id = nextOwner; nextOwner += 1; return id } },
            run: { [self] owner, request in
                precondition(!Thread.isMainThread)
                let delay: Bool
                switch request {
                case .open, .advance, .openReader, .openDocumentLink:
                    delay = locked { let value = blocked; blocked = false; return value }
                default: delay = false
                }
                let response: String? = locked {
                    switch request {
                    case .open:
                        sessions[owner] = Session(); log.append("open:\(owner)")
                        if fault == "open-lost" { fault = nil; return nil }
                        if fault == "open-recovery-lost" { fault = "info-lost"; return nil }
                        return json(page(owner: owner))
                    case .info:
                        guard let session = sessions[owner] else { return nil }
                        log.append("info:\(owner)")
                        if fault == "info-lost" { fault = nil; return nil }
                        return json(header(owner, latest: session.latest, paused: session.paused))
                    case .page(let id):
                        guard let session = sessions[owner], id > 0, id <= session.latest, session.latest - id < 4 else { return nil }
                        log.append("page:\(owner):\(id)")
                        return json(page(id, owner: owner, latest: session.latest, paused: session.paused))
                    case .advance(let after):
                        guard var session = sessions[owner], after == session.latest else { return nil }
                        session.latest += 1; session.paused = false; sessions[owner] = session
                        log.append("advance:\(owner):\(after)")
                        if fault == "advance-lost" { fault = nil; return nil }
                        return json(page(session.latest, owner: owner, latest: session.latest))
                    case .stop:
                        guard var session = sessions[owner] else { return nil }
                        session.paused = true; sessions[owner] = session; log.append("stop:\(owner)")
                        return json(header(owner, command: "stop", latest: session.latest, paused: true))
                    case .openReader(let reader, let pageID, let file, let bytes):
                        guard let session = sessions[owner], pageID <= session.latest, session.latest - pageID < 4,
                              file == pageID - (emptyFirst ? 1 : 0), bytes == AtlasReaderLimits.captureBytes else { return nil }
                        log.append("capture:\(owner):\(pageID):\(file)")
                        if fault == "capture-limit" {
                            fault = nil
                            return json(["schema": "fcb.project-catalog-session/1", "status": "error", "owner": String(owner),
                                "error": ["code": "CLI_INPUT_LIMIT"]])
                        }
                        let raw = raw(pageID); readers[reader] = raw
                        receipts[reader] = (pageID, file)
                        var out = header(owner, command: "open-reader", latest: session.latest, paused: session.paused)
                        out["page_id"] = String(pageID); out["file_id"] = String(file); out["path"] = path(raw)
                        out["reader_owner"] = String(reader); out["source_observation"] = "new-capture-after-metadata-selection"
                        out["source_bytes_read"] = String(sourceBytes(for: raw).count); out["source_read_calls"] = "1"
                        var nested = readerInfo(reader, raw: raw)
                        if let fault {
                            self.fault = nil
                            switch fault {
                            case "lost": return nil
                            case "page": out["page_id"] = String(pageID + 1)
                            case "file": out["file_id"] = String(file + 1)
                            case "path": out["path"] = path(Array("other.rs".utf8))
                            case "observation": out["source_observation"] = "metadata-snapshot"
                            case "reader-path": nested["path"] = path(Array("other.rs".utf8))
                            case "reader-generation": nested["accepted_query_generation"] = "1"
                            default: preconditionFailure("unknown capture fault")
                            }
                        }
                        out["reader"] = nested; out["window"] = window(reader, raw: raw, start: 0, limit: 16_384)
                        return json(out)
                    case .openDocumentLink(let origin, let destination, let pageID, let file, let generation, let link, let bytes):
                        guard let session = sessions[owner], let raw = readers[origin],
                              let document = documents[origin], document.generation == generation,
                              let receipt = receipts[origin], receipt.page == pageID, receipt.file == file,
                              link == 1, bytes == AtlasReaderLimits.captureBytes, readers[destination] == nil else { return nil }
                        log.append("link:\(owner):\(origin):\(destination):\(pageID):\(file):\(generation):\(link)")
                        let targetPage: UInt64 = raw == self.raw(3) ? 1 : 3
                        let retained = targetPage <= session.latest && session.latest - targetPage < 4
                        let acceptedPage = retained ? targetPage : 0
                        let acceptedFile = retained ? targetPage - (emptyFirst ? 1 : 0) : nextDirectFile
                        if !retained { nextDirectFile += 1 }
                        let targetRaw = self.raw(targetPage), destinationText = documentDestination(raw)
                        let suffix = targetPage == 3 ? fragmentSuffix : ""
                        let status = targetPage == 3 ? fragmentStatus : "none"
                        let slug = targetPage == 3 ? fragmentSlug : nil
                        let offset: UInt64 = status == "resolved" ? 9 : (status == "resolved-lines" ? 7 : 0)
                        let targetBytes = sourceBytes(for: targetRaw)
                        readers[destination] = targetRaw
                        receipts[destination] = (acceptedPage, acceptedFile)
                        var targetFile = row(targetPage); targetFile["file_id"] = String(acceptedFile)
                        if !retained { targetFile["observed_bytes"] = String(targetBytes.count) }
                        var out = header(owner, command: "open-document-link", latest: session.latest, paused: session.paused)
                        out["source_page_id"] = String(pageID); out["source_file_id"] = String(file)
                        out["source_reader_owner"] = String(origin); out["source_capture_sha256"] = captureDigest(for: raw)
                        out["document_generation"] = String(generation); out["link_id"] = String(link)
                        out["target_page_id"] = String(acceptedPage); out["target_file"] = targetFile
                        out["source_authority"] = "retained-catalog-capture"
                        out["target_resolution"] = retained ? "retained-catalog-entry" : "root-grant-path"
                        out["reader_owner"] = String(destination); out["source_observation"] = "new-capture-after-document-link"
                        out["source_bytes_read"] = String(targetBytes.count); out["source_read_calls"] = "1"
                        out["destination"] = destinationText; out["destination_suffix"] = suffix
                        out["fragment_status"] = status
                        out["fragment_slug"] = slug.map { $0 as Any } ?? NSNull()
                        out["target_range"] = status == "resolved" ? ["start": "9", "end": "20"] as Any
                            : (status == "resolved-lines" ? ["start": "7", "end": "21"] as Any : NSNull())
                        out["fragment_suffix"] = suffix; out["initial_original_offset"] = String(offset)
                        var nested = readerInfo(destination, raw: targetRaw)
                        var first = window(destination, raw: targetRaw, start: offset, limit: 16_384)
                        if let fault {
                            self.fault = nil
                            switch fault {
                            case "link-lost": return nil
                            case "link-catalog": out["owner"] = String(owner + 1)
                            case "link-source-sha": out["source_capture_sha256"] = String(repeating: "0", count: 64)
                            case "link-source-owner": out["source_reader_owner"] = String(origin + 99)
                            case "link-source-page": out["source_page_id"] = String(pageID + 1)
                            case "link-source-file": out["source_file_id"] = String(file + 1)
                            case "link-source-authority": out["source_authority"] = "path-label"
                            case "link-authority-fields":
                                out.removeValue(forKey: "source_authority"); out.removeValue(forKey: "target_resolution")
                            case "link-generation": out["document_generation"] = String(generation + 1)
                            case "link-id": out["link_id"] = String(link + 1)
                            case "link-destination": out["destination"] = "other.rs"
                            case "link-target-page": out["target_page_id"] = String(session.latest + 1)
                            case "link-target-resolution": out["target_resolution"] = "invented"
                            case "link-target-resolution-mismatch":
                                out["target_resolution"] = retained ? "root-grant-path" : "retained-catalog-entry"
                            case "link-target-file":
                                var target = targetFile
                                target["file_id"] = retained ? String(session.latest + 1) : "1"
                                out["target_file"] = target
                            case "link-target-zero-file":
                                var target = targetFile; target["file_id"] = "0"; out["target_file"] = target
                            case "link-target-observed-bytes":
                                var target = targetFile; target["observed_bytes"] = String(targetBytes.count + 1); out["target_file"] = target
                            case "link-target-path":
                                var target = targetFile; target["path"] = path(Array("other.rs".utf8)); out["target_file"] = target
                            case "link-reader-owner": out["reader_owner"] = String(destination + 99)
                            case "link-reader-path": nested["path"] = path(Array("other.rs".utf8))
                            case "link-reader-generation": nested["accepted_document_generation"] = "1"
                            case "link-source-bytes": out["source_bytes_read"] = String(targetBytes.count + 1)
                            case "link-observation": out["source_observation"] = "metadata-snapshot"
                            case "link-fragment": out["fragment_suffix"] = "#invented"
                            case "link-fragment-resolved": out["fragment_status"] = "resolved"
                            case "link-fragment-offset":
                                out["initial_original_offset"] = "1"
                                first = window(destination, raw: targetRaw, start: 1, limit: 16_384)
                            case "link-fragment-slug": out["fragment_slug"] = NSNull()
                            case "link-line-slug": out["fragment_slug"] = "L03-L2"
                            case "link-fragment-fields":
                                out.removeValue(forKey: "fragment_slug"); out.removeValue(forKey: "target_range")
                            case "link-fragment-empty-range": out["target_range"] = ["start": "9", "end": "9"]
                            case "link-fragment-outside": out["target_range"] = ["start": "9", "end": String(targetBytes.count + 1)]
                            case "link-fragment-fallback-range": out["fragment_status"] = "unsupported"
                            case "link-fragment-unknown": out["fragment_status"] = "invented"
                            case "link-window-zero": first = window(destination, raw: targetRaw, start: 0, limit: 16_384)
                            case "link-window":
                                // Valid reader/window metadata with different
                                // original bytes must fail the second-window
                                // round trip after destination initialization.
                                let tampered = Array(repeating: UInt8(120), count: targetBytes.count - Int(offset))
                                first["text"] = String(decoding: tampered, as: UTF8.self); first["original_hex"] = hex(tampered)
                            default: preconditionFailure("unknown link receipt fault")
                            }
                        }
                        out["reader"] = nested; out["window"] = first
                        return json(out)
                    }
                }
                // Hold an already accepted foreign result, not the model's
                // validation. This exercises late delivery after cancellation
                // or reflow while the candidate reader really exists.
                if delay {
                    entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success)
                }
                return response
            }, cancel: { [self] owner in locked { log.append("cancel:\(owner)") }; return true },
            close: { [self] owner in locked { sessions.removeValue(forKey: owner); log.append("close:\(owner)") }; return true },
            retirementFailed: { fatalError("catalog retirement failed") }, readerDomain: domain,
            verifiedDocumentLink: { [self] owner, origin, destination, generation, link, bytes in
                verifiedLink(owner: owner, origin: origin, destination: destination,
                    generation: generation, link: link, bytes: bytes)
            }, openWithPolicy: policyOpen)
    }
    /// Inject the distinct service verification receipt. Source-byte comparison
    /// and root confinement belong to the real Rust service tests; native tests
    /// ensure only its qualified result can publish a new target reader.
    private func verifiedLink(owner: UInt64, origin: UInt64, destination: UInt64,
        generation: UInt64, link: UInt64, bytes: UInt64) -> String? {
        precondition(!Thread.isMainThread)
        let verification: (raw: [UInt8], file: UInt64, fault: String?)? = locked {
            guard sessions[owner] != nil, let raw = readers[origin], readers[destination] == nil,
                  documents[origin]?.generation == generation, link == 1,
                  bytes == AtlasReaderLimits.captureBytes else { return nil }
            log.append("verify:\(owner):\(origin):\(destination):\(generation):\(link)")
            let verificationFault = fault?.hasPrefix("verify-") == true ? fault : nil
            if verificationFault != nil { fault = nil }
            if verificationFault == "verify-origin-changed" { return (raw, 0, verificationFault) }
            let file = nextDirectFile; nextDirectFile += 1
            receipts[origin] = (0, file)
            return (raw, file, verificationFault)
        }
        guard let verification else { return nil }
        if verification.fault == "verify-origin-changed" {
            return json(["schema": "fcb.project-catalog-session/1", "status": "error",
                "owner": String(owner), "exit_code": "2",
                "error": ["code": "CATALOG_SESSION_ORIGIN_CAPTURE_CHANGED"]])
        }
        guard let response = transport.run(owner, .openDocumentLink(origin: origin, destination: destination,
            page: 0, file: verification.file, generation: generation, link: link, bytes: bytes)),
              var out = try? JSONSerialization.jsonObject(with: Data(response.utf8)) as? [String: Any] else { return nil }
        guard out["status"] as? String == "ok" else { return response }
        let count = sourceBytes(for: verification.raw).count
        out["source_authority"] = "verified-current-source"
        out["source_verification_bytes_read"] = String(count)
        out["source_verification_read_calls"] = count == 0 ? "0" : "1"
        switch verification.fault {
        case "verify-command": out["command"] = "open-verified-document-link"
        case "verify-authority": out["source_authority"] = "retained-catalog-capture"
        case "verify-page": out["source_page_id"] = "1"
        case "verify-file": out["source_file_id"] = "1"
        case "verify-digest": out["source_capture_sha256"] = String(repeating: "0", count: 64)
        case "verify-bytes": out["source_verification_bytes_read"] = String(count + 1)
        case "verify-calls": out["source_verification_read_calls"] = "0"
        case "verify-call-limit": out["source_verification_read_calls"] = "1048577"
        case "verify-fields":
            out.removeValue(forKey: "source_verification_bytes_read"); out.removeValue(forKey: "source_verification_read_calls")
        case nil: break
        default: preconditionFailure("unknown verification receipt fault")
        }
        return json(out)
    }
    var readerTransport: AtlasReaderTransport {
        AtlasReaderTransport(create: { [self] in locked { let id = nextReader; nextReader += 1; log.append("reader-create:\(id)"); return id } },
            open: { [self] _, _, _ in locked { log.append("LABEL-OPEN") }; return nil },
            window: { [self] owner, start, limit in locked {
                guard let raw = readers[owner] else { return nil }
                log.append("reader-window:\(owner)")
                log.append("reader-window-offset:\(owner):\(start)")
                return json(window(owner, raw: raw, start: start, limit: limit))
            } }, lines: { _, _, _, _ in nil },
            cancel: { [self] owner in locked { log.append("reader-cancel:\(owner)") }; return true },
            close: { [self] owner in locked {
                readers.removeValue(forKey: owner); documents.removeValue(forKey: owner)
                receipts.removeValue(forKey: owner); log.append("reader-close:\(owner)")
            }; return true },
            retirementFailed: { fatalError("reader retirement failed") },
            fork: { [self] origin, destination in locked {
                guard let raw = readers[origin], readers[destination] == nil else { return nil }
                readers[destination] = raw; log.append("reader-fork:\(origin):\(destination)")
                return json(readerInfo(destination, raw: raw))
            } }, comparison: .init(domain: domain, compare: { _, _, _, _, _ in nil }))
    }
}

/// Add the scope contract at the foreign boundary while retaining the existing
/// causal catalog, reader, cancellation and exact-link fixture behavior.
private final class ProjectBrowserDirectoryFixture: @unchecked Sendable {
    let base: ProjectBrowserFixture
    let folderRows: Bool
    private let lock = NSLock()
    private var directories: [UInt64: AtlasDirectoryFocus] = [:]
    private var failure: String?
    private var requests: [(String, AtlasDirectoryFocus, AtlasDiscoveryPolicy)] = []
    init(complete: Bool = false, folderRows: Bool = false, emptyFirst: Bool = false) {
        base = ProjectBrowserFixture(emptyFirst: emptyFirst, completeFirst: complete, policyAware: true)
        self.folderRows = folderRows
    }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    func corrupt(_ failure: String?) { locked { self.failure = failure } }
    var opens: [(String, AtlasDirectoryFocus, AtlasDiscoveryPolicy)] { locked { requests } }
    private func folderPath(_ directory: AtlasDirectoryFocus, page: UInt64) -> [UInt8] {
        let component: [UInt8] = directory.isProject && page == 1 ? [255] : Array("child\(page)".utf8)
        return directory.isProject ? component : directory.rawPath + [47] + component
    }
    func page(_ id: UInt64 = 1, owner: UInt64 = 40, latest: UInt64 = 1) -> [String: Any] {
        let json = decorate(base.json(base.page(id, owner: owner, latest: latest)), owner: owner)!
        return try! JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
    }
    private func decorate(_ json: String?, owner: UInt64) -> String? {
        guard let json, var value = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
              value["status"] as? String == "ok" else { return json }
        let (directory, failure) = locked { (directories[owner] ?? .project, self.failure) }
        value["discovery_scope"] = directory.isProject ? "workspace" : "directory"
        value["discovery_directory"] = directory.isProject ? NSNull() : base.path(directory.rawPath) as Any
        value["path_basis"] = "project-root"
        if !directory.isProject {
            let files = UInt64(value["retained_files"] as? String ?? "0")!
            value["retained_path_bytes"] = String(files * UInt64(directory.rawPath.count + 32))
            if let rows = value["files"] as? [[String: Any]] {
                value["files"] = rows.map { row in
                    var row = row
                    let path = row["path"] as! [String: String]
                    let raw = try! AtlasReaderWire.pathBytes(path["hex"]!)
                    if !directory.containsFile(raw) {
                        row["path"] = base.path(directory.rawPath + [47] + Array(raw.split(separator: 47).last!))
                    }
                    return row
                }
            }
        }
        if folderRows {
            let latest = UInt64(value["latest_page"] as! String)!, first = UInt64(value["first_retained_page"] as! String)!
            value["directory_rows_policy"] = "direct-child-directories-v1"
            value["catalogued_directories"] = String(latest)
            value["retained_directories"] = String(latest - first + 1)
            let folderBytes = (first...latest).reduce(0) { $0 + folderPath(directory, page: $1).count }
            value["retained_path_bytes"] = String(UInt64(value["retained_path_bytes"] as! String)! + UInt64(folderBytes))
            if let page = value["page_id"] as? String, value["command"] as? String == "page" {
                let id = UInt64(page)!, raw = folderPath(directory, page: id)
                value["directories"] = [["directory_id": page, "path": base.path(raw),
                    "within_browse_limits": raw.split(separator: 47).count <= AtlasProjectBrowserScope.maximumDirectoryComponents]]
            }
        }
        switch failure {
        case "missing":
            value.removeValue(forKey: "discovery_scope")
            value.removeValue(forKey: "discovery_directory")
            value.removeValue(forKey: "path_basis")
        case "wrong-directory":
            value["discovery_scope"] = "directory"; value["discovery_directory"] = base.path(Array("sibling".utf8))
        case "wrong-basis": value["path_basis"] = "directory"
        case "outside-row":
            if var rows = value["files"] as? [[String: Any]], !rows.isEmpty {
                rows[0]["path"] = base.path(Array("outside.rs".utf8)); value["files"] = rows
            }
        case "missing-folder-policy": value.removeValue(forKey: "directory_rows_policy")
        case "outside-folder-row":
            if var rows = value["directories"] as? [[String: Any]], !rows.isEmpty {
                rows[0]["path"] = base.path(Array("sibling/child".utf8)); value["directories"] = rows
            }
        case "legacy-folder-contract":
            for key in ["directory_rows_policy", "catalogued_directories", "retained_directories", "directories"] {
                value.removeValue(forKey: key)
            }
        default: break
        }
        return base.json(value)
    }
    var transport: AtlasProjectBrowserTransport {
        let original = base.transport
        return AtlasProjectBrowserTransport(create: original.create,
            run: { [self] owner, request in decorate(original.run(owner, request), owner: owner) },
            cancel: original.cancel, close: { [self] owner in
                let closed = original.close(owner)
                if closed { _ = locked { directories.removeValue(forKey: owner) } }
                return closed
            }, retirementFailed: original.retirementFailed, readerDomain: original.readerDomain,
            verifiedDocumentLink: { [self] owner, origin, destination, generation, link, bytes in
                decorate(original.verifiedDocumentLink!(owner, origin, destination, generation, link, bytes), owner: owner)
            }, openWithPolicy: { [self] owner, root, policy in
                locked { directories[owner] = .project; requests.append((root, .project, policy)) }
                return decorate(original.openWithPolicy!(owner, root, policy), owner: owner)
            }, openDirectoryWithPolicy: { [self] owner, root, directory, policy in
                locked { directories[owner] = directory; requests.append((root, directory, policy)) }
                return decorate(original.openWithPolicy!(owner, root, policy), owner: owner)
            })
    }
}

/// The injected boundary projects the same immutable metadata rows. Production
/// decoder, cancellation recovery and the native worker lease remain unchanged.
private final class ProjectAtlasFixture: @unchecked Sendable {
    let pages: ProjectBrowserDirectoryFixture
    let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var failure: String?
    private var blocked = false
    private var projected: [(UInt64, UInt64)] = []
    init(complete: Bool = false, emptyFirst: Bool = false) {
        pages = ProjectBrowserDirectoryFixture(complete: complete, folderRows: true, emptyFirst: emptyFirst)
    }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    func corrupt(_ failure: String?) { locked { self.failure = failure } }
    func blockProjection() { locked { blocked = true } }
    var projections: [(UInt64, UInt64)] { locked { projected } }
    func geometry(_ page: [String: Any]) -> [String: Any] {
        var value = page
        value["command"] = "atlas-page"
        value["atlas_is_full_scope"] = false
        value["source_payload_read"] = false
        value["payload_bytes_read"] = "0"; value["read_calls"] = "0"
        value["world"] = ["w": 4096, "h": 4096]
        let files = value["files"] as! [[String: Any]]
        value["atlas_files"] = String(files.count)
        value["files"] = files.map { file in
            var file = file
            file["x"] = 0; file["y"] = 0; file["w"] = 32; file["h"] = 16
            return file
        }
        // The engine projects file geometry, not the directory row list.
        value.removeValue(forKey: "directories")
        return value
    }
    var transport: AtlasProjectBrowserTransport {
        let original = pages.transport
        return AtlasProjectBrowserTransport(create: original.create, run: original.run,
            cancel: original.cancel, close: original.close, retirementFailed: original.retirementFailed,
            readerDomain: original.readerDomain, verifiedDocumentLink: original.verifiedDocumentLink,
            openWithPolicy: original.openWithPolicy, openDirectoryWithPolicy: original.openDirectoryWithPolicy,
            atlasPage: { [self] owner, page in
                precondition(!Thread.isMainThread)
                guard let json = original.run(owner, .page(page)),
                      let raw = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
                let (delay, failure) = locked {
                    projected.append((owner, page))
                    let delay = blocked; blocked = false
                    return (delay, self.failure)
                }
                if delay { entered.signal(); resume.wait() }
                var value = geometry(raw)
                if failure == "lost" { return nil }
                if failure == "wrong-path", var files = value["files"] as? [[String: Any]], !files.isEmpty {
                    files[0]["path"] = pages.base.path(Array("unselected.rs".utf8)); value["files"] = files
                }
                if failure == "full-scope" { value["atlas_is_full_scope"] = true }
                return pages.base.json(value)
            })
    }
}

@main private enum AtlasProjectBrowserTests {
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<2000 { if ready() { return }; try? await Task.sleep(nanoseconds: 1_000_000) }
        preconditionFailure(message)
    }
    private static func reject(_ message: String, _ operation: () throws -> Void) {
        do { try operation(); preconditionFailure(message) } catch { }
    }
    @MainActor private static func refuse(_ message: String, _ operation: @MainActor () async throws -> Void) async {
        do { try await operation(); preconditionFailure(message) } catch { }
    }
    @MainActor static func main() async throws {
        try await atlasBatchWireRejectsUnqualifiedGeometry()
        try await atlasBatchesKeepIndependentPagesAndReaders()
        try await atlasBatchCancellationRecoversWithoutSkippingAndDrainsGrant()
        try await projectCapturesKeepImageAccessThroughForkAndDrain()
        try await projectLinkImagesUseTheVerifiedTargetPath()
        try await retainedLabelsAndNonUTF8PathsStayImageInert()
        try boundedWireAndCoverage()
        try directoryScopeWireAndCoverage()
        try directoryRowsWireAndBounds()
        try directoryBreadcrumbsKeepRawAncestors()
        try await directoryRowsKeepAcceptedAuthority()
        try await directoryOnlyPagesAndFailedClicksKeepTheAcceptedScope()
        try await directoryNavigationKeepsGrantHistoryAndReaders()
        try await directoryNavigationRejectsWrongScopeAndDrainsCancellation()
        try await directoryRefreshAndBoundedHistory()
        try repositoryRuleWireAndCoverage()
        try includeExcludedPolicyWire()
        try await discoveryPolicyTransactions()
        try await refreshRejectsCatalogPolicyMismatch()
        try await repositoryRuleFailuresKeepRowsAndDirtyHints()
        try await canceledInitialDiscoveryRejectsLatePage()
        try await savedReadingPlaceUsesRediscoveredBytes()
        try await emptyPagesLostRepliesPauseAndEviction()
        try await workspaceTransferKeepsCapturedIdentityAndProjectGrant()
        try await exactRawFileCaptureAndForgedReceipts()
        try await observedRangeAdmissionUsesCurrentRawRowsAndGrant()
        try await projectFileOpeningChoosesAuthorizedReader()
        try await captureLimitOffersIndependentCurrentRanges()
        try await projectRangeRevocationDrainsWithoutClosingCaptures()
        try await closeDrainsGrantAndLateCapture()
        try await refreshKeepsAcceptedProjectUsableUntilPublication()
        try await refreshWaitsForAtlasPreparationAndDrainsCancellation()
        try await failedAndRejectedRefreshKeepTheAcceptedProject()
        try await canceledRefreshDrainsBeforeRetryAndRetainsItsGrant()
        try await refreshPreservesPartialAndEmptyCoverage()
        try await liveRefreshUsesTheRealTransactionAndPreservesReaders()
        try await refreshedCatalogVerifiesLinksWithoutReplacingTheReader()
        await refreshRejectsInvalidRootsAndCancelBeforeEntry()
        try await capturedDocumentLinkOpensIndependentChain()
        try await forgedDocumentLinkReceiptsAreRefused()
        try await unobservedLinkTargetOpensWithoutDiscovery()
        try await evictedOriginAndTargetKeepCapturedLinkAuthority()
        try await forgedDirectLinkReceiptsAreRefused()
        try await verifiedPinnedSourceOpensAndChainsWithoutDiscovery()
        try await unqualifiedVerifiedLinksDoNotCreateCandidates()
        try await changedVerifiedOriginKeepsRetainedReader()
        try await forgedVerifiedLinkReceiptsAreRefused()
        try await interruptedVerifiedLinksRetireOnlyCandidates()
        try await staleAndInterruptedDocumentLinksRetireOnlyCandidates()
        try await qualifiedHeadingOffsetStartsReaderAndHistoryAtCapturedAnchor()
        sourceLineFragmentWirePolicy()
        try await qualifiedSourceLinesStartIndependentReaderAndHistory()
        try await typedFragmentFallbacksKeepReadableTargets()
        try await malformedQualifiedHeadingReceiptsNeverPublishTargets()
        print("Progressive project pages, repository-rule coverage, staged refresh, recovery, raw-file capture, page-independent document-link proofs, independent targets and grant-lifetime regressions passed.")
    }
    @MainActor private static func atlasBatchWireRejectsUnqualifiedGeometry() async throws {
        let fixture = ProjectAtlasFixture(complete: true)
        let model = AtlasProjectBrowserModel(transport: fixture.transport)
        let directory = try AtlasDirectoryFocus(rawPath: [255])
        try await model.open(root: "/repo", accessLease: nil, directory: directory)
        let expected = model.page!, owner = expected.info.owner
        let valid = fixture.geometry(fixture.pages.page(owner: owner))
        let catalog = try AtlasProjectAtlasPage.decode(fixture.pages.base.json(valid), root: "/repo",
            expected: expected, discoveryPolicy: .repositoryRules)
        precondition(catalog.entries.count == 1 && catalog.entries[0].rawPath == expected.files[0].rawPath)
        precondition(catalog.entries[0].sourcePath == nil && catalog.entries[0].readerRoute(captureLimit: .max) == .observed)
        precondition(catalog.requestedRoot == "/repo" && catalog.requestedDirectory == directory)
        precondition(catalog.batch?.owner == owner && catalog.batch?.page == 1
            && catalog.batch?.discoveryComplete == true && catalog.batch?.more == false)
        precondition(!catalog.discoveryComplete && catalog.summary.contains("only the displayed batch"),
            "A completed walk must never qualify one batch as a complete folder atlas")
        let changes: [(String, (inout [String: Any]) -> Void)] = [
            ("owner", { $0["owner"] = String(owner + 1) }),
            ("page", { $0["page_id"] = "2" }),
            ("after", { $0["after_page"] = "1" }),
            ("full scope", { $0["atlas_is_full_scope"] = true }),
            ("missing scope proof", { $0.removeValue(forKey: "atlas_is_full_scope") }),
            ("count", { $0["atlas_files"] = "2" }),
            ("noncanonical count", { $0["atlas_files"] = "01" }),
            ("source payload", { $0["source_payload_read"] = true }),
            ("source read", { $0["payload_bytes_read"] = "1" }),
            ("world", { $0["world"] = ["w": 8192, "h": 4096] }),
            ("scope", { $0["discovery_directory"] = fixture.pages.base.path(Array("other".utf8)) }),
            ("policy", { $0["policy"] = "all-regular-files/no-rule-files-v1"; $0["rule_files_enabled"] = false; $0["rule_policy"] = NSNull() }),
            ("path", {
                var files = $0["files"] as! [[String: Any]]
                files[0]["path"] = fixture.pages.base.path(directory.rawPath + Array("/other.rs".utf8)); $0["files"] = files
            }),
            ("file identity", {
                var files = $0["files"] as! [[String: Any]]; files[0]["file_id"] = "2"; $0["files"] = files
            }),
            ("observed bytes", {
                var files = $0["files"] as! [[String: Any]]; files[0]["observed_bytes"] = "1"; $0["files"] = files
            }),
            ("geometry", {
                var files = $0["files"] as! [[String: Any]]; files[0]["x"] = 4096; $0["files"] = files
            }),
            ("negative geometry", {
                var files = $0["files"] as! [[String: Any]]; files[0]["w"] = -1; $0["files"] = files
            }),
            ("unbounded rows", {
                let row = ($0["files"] as! [[String: Any]])[0]
                $0["files"] = Array(repeating: row, count: 257); $0["atlas_files"] = "257"
            })
        ]
        for (name, mutate) in changes {
            var forged = valid; mutate(&forged)
            reject("Accepted atlas geometry with " + name) {
                _ = try AtlasProjectAtlasPage.decode(fixture.pages.base.json(forged), root: "/repo",
                    expected: expected, discoveryPolicy: .repositoryRules)
            }
        }
        model.close()
        let empty = ProjectAtlasFixture(emptyFirst: true), emptyModel = AtlasProjectBrowserModel(transport: empty.transport)
        try await emptyModel.open(root: "/repo", accessLease: nil, discoveryPolicy: .includeExcluded)
        let emptyCatalog = try await emptyModel.atlasCatalog()
        precondition(emptyCatalog.entries.isEmpty && emptyCatalog.batch?.more == true
            && !emptyCatalog.discoveryComplete && emptyCatalog.policy == AtlasDiscoveryPolicy.includeExcluded.wireName)
        emptyModel.close()
    }

    @MainActor private static func atlasBatchesKeepIndependentPagesAndReaders() async throws {
        let fixture = ProjectAtlasFixture(), files = AtlasProjectBrowserModel(transport: fixture.pages.transport)
        let atlas = AtlasProjectBrowserModel(transport: fixture.transport)
        final class Grant { }
        let grant = Grant()
        try await files.open(root: "/repo", accessLease: grant)
        let firstFiles = files.page!
        let capture = try await files.openFile(firstFiles.files[0], from: firstFiles,
            readerTransport: fixture.pages.base.readerTransport)
        let sourceIdentity = capture.reader.page!.identity
        try await atlas.open(root: "/repo", accessLease: grant)
        let first = try await atlas.atlasCatalog()
        precondition(first.batch?.owner != firstFiles.info.owner && first.batch?.page == 1)
        let raw = try await atlas.atlasCatalog(advance: true)
        precondition(raw.entries[0].rawPath == [255, 46, 114, 115] && raw.entries[0].sourcePath == nil)
        for page in 3...7 {
            let next = try await atlas.atlasCatalog(advance: true)
            precondition(next.batch?.page == UInt64(page) && next.entries.count == 1)
            precondition(atlas.info!.retainedPages <= 4 && atlas.info!.retainedFiles <= 4)
        }
        precondition(atlas.info?.firstRetained == 4 && atlas.info?.discovered == 7)
        let replay = try await atlas.atlasCatalog(page: 4)
        precondition(replay.batch?.page == 4 && replay.batch?.discovered == 7 && atlas.info?.latest == 7)
        await refuse("An evicted atlas page was replayed") { _ = try await atlas.atlasCatalog(page: 1) }
        fixture.corrupt("wrong-path")
        await refuse("Unverified atlas rows were published") { _ = try await atlas.atlasCatalog(page: 7) }
        fixture.corrupt(nil)
        let repaired = try await atlas.atlasCatalog(page: 7)
        precondition(repaired.entries[0].rawPath == fixture.pages.base.raw(7))
        precondition(files.page?.id == firstFiles.id && files.info?.latest == 1
            && files.currentFile(firstFiles.files[0], from: firstFiles) != nil)
        precondition(capture.reader.page?.identity.matches(sourceIdentity) == true && !capture.reader.closed,
            "Atlas discovery and page eviction must preserve Project Files reader captures")
        let sourceCalls = fixture.pages.base.calls.filter { $0.hasPrefix("capture:") }
        precondition(sourceCalls.count == 1, "Metadata atlas traversal must perform no source captures")
        atlas.close()
        precondition(!capture.reader.closed && files.canOperate)
        capture.reader.close(); files.close()
    }

    @MainActor private static func atlasBatchCancellationRecoversWithoutSkippingAndDrainsGrant() async throws {
        let fixture = ProjectAtlasFixture(), model = AtlasProjectBrowserModel(transport: fixture.transport)
        try await model.open(root: "/repo", accessLease: nil)
        let accepted = try await model.atlasCatalog()
        fixture.blockProjection()
        let canceled = Task { try await model.atlasCatalog(advance: true) }
        await wait("Atlas projection did not enter its worker") { fixture.entered.wait(timeout: .now()) == .success }
        canceled.cancel()
        precondition(model.busy && accepted.batch?.page == 1)
        fixture.resume.signal()
        await refuse("A canceled atlas candidate was published") { _ = try await canceled.value }
        precondition(!model.busy && model.page?.id == 1)
        let recovered = try await model.atlasCatalog(advance: true)
        precondition(recovered.batch?.page == 2 && model.info?.latest == 2,
            "Resume must show the page consumed by cancellation before advancing again")
        precondition(fixture.pages.base.calls.filter { $0 == "advance:40:1" }.count == 1)
        fixture.corrupt("lost")
        await refuse("A missing atlas reply was published") { _ = try await model.atlasCatalog(advance: true) }
        precondition(model.info?.latest == 3, "Lost geometry can recover metadata without publishing its map")
        fixture.corrupt(nil)
        let earlier = try await model.atlasCatalog(page: 1)
        precondition(earlier.batch?.page == 1 && model.info?.latest == 3,
            "Replaying an earlier retained page must not discard a pending unmapped advance")
        let retried = try await model.atlasCatalog(advance: true)
        precondition(retried.batch?.page == 3 && model.info?.latest == 3,
            "Metadata recovery must not skip the pending unmapped page")
        precondition(fixture.pages.base.calls.filter { $0 == "advance:40:2" }.count == 1
            && !fixture.pages.base.calls.contains("advance:40:3"))
        let next = try await model.atlasCatalog(advance: true)
        precondition(next.batch?.page == 4)
        model.close()

        final class Grant { }
        let draining = ProjectAtlasFixture(), closing = AtlasProjectBrowserModel(transport: draining.transport)
        var grant: Grant? = Grant()
        weak var retainedGrant = grant
        try await closing.open(root: "/repo", accessLease: grant)
        _ = try await closing.atlasCatalog()
        draining.blockProjection()
        let entered = Task { try await closing.atlasCatalog(advance: true) }
        await wait("Closing atlas projection did not enter") { draining.entered.wait(timeout: .now()) == .success }
        closing.close(); grant = nil
        precondition(retainedGrant != nil, "The root grant must outlive an entered atlas worker")
        draining.resume.signal()
        await refuse("A closed atlas cursor published late geometry") { _ = try await entered.value }
        await wait("Atlas cursor did not retire its grant after the worker drained") { retainedGrant == nil }
        precondition(closing.page == nil && closing.info == nil && closing.closed)
    }

    @MainActor private static func prepareImages(_ reader: AtlasPagedReaderModel) async {
        reader.documentPreview.prepare()
        await wait("image display did not prepare") {
            !reader.documentPreview.busy && reader.documentPreview.displayPage != nil
        }
        precondition(reader.documentPreview.showsStyled && reader.documentPreview.displayPage?.items.count == 1)
    }

    @MainActor private static func projectCapturesKeepImageAccessThroughForkAndDrain() async throws {
        final class Grant {}
        let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        var grant: Grant? = Grant(); weak var held = grant
        try await model.open(root: "/repo", accessLease: grant); grant = nil
        let page = model.page!
        let capture = try await model.openFile(page.files[0], from: page,
            readerTransport: f.readerTransport, document: f.imageDocumentTransport)
        precondition(!f.calls.contains(where: { $0.hasPrefix("image-authorize:") }),
            "Opening source implicitly read images")
        await prepareImages(capture.reader)
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(f.calls.contains("image-authorize:100:/repo:src/p1.rs"))
        precondition(capture.reader.documentPreview.displayPage?.imageNotice?.contains("verified") == true)
#else
        precondition(!f.calls.contains(where: { $0.hasPrefix("image-authorize:") }))
#endif
        let pinned = try await capture.reader.fork()
        model.close(); capture.reader.close()
        await wait("catalog or original reader did not retire") {
            f.calls.contains("close:40") && f.calls.contains("reader-close:100")
        }
        precondition(held != nil && pinned.canPin && !pinned.canRefresh,
            "The image grant was lost or became a live refresh capability")
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        f.blockNext(); pinned.documentPreview.prepare()
        await wait("pinned image authorization did not enter") { f.entered.wait(timeout: .now()) == .success }
        precondition(f.calls.contains("image-authorize:101:/repo:src/p1.rs"))
        pinned.close()
        precondition(held != nil && !f.calls.contains("reader-close:101"),
            "Reader close revoked root access before image work drained")
        f.resume.signal()
#else
        await prepareImages(pinned); pinned.close()
#endif
        await wait("last pinned reader or its root grant did not retire") {
            f.calls.contains("reader-close:101") && held == nil
        }
        precondition(!f.calls.contains("LABEL-OPEN"))
    }

    @MainActor private static func projectLinkImagesUseTheVerifiedTargetPath() async throws {
        final class Grant {}
        let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        var grant: Grant? = Grant(); weak var held = grant
        try await model.open(root: "/repo", accessLease: grant); grant = nil
        let page = model.page!
        let origin = try await model.openFile(page.files[0], from: page,
            readerTransport: f.readerTransport, document: f.imageDocumentTransport)
        let link = await prepareLink(origin.reader)
        let target = try await model.openDocumentLink(link, from: origin,
            readerTransport: f.readerTransport, document: f.imageDocumentTransport)
        precondition(target.file.rawPath == Array("src/p3.rs".utf8))
        precondition(!f.calls.contains(where: { $0.hasPrefix("image-authorize:101:") }))
        model.close(); origin.reader.close()
        await wait("link source or catalog did not retire") {
            f.calls.contains("close:40") && f.calls.contains("reader-close:100")
        }
        precondition(held != nil, "Linked reader lost its current project grant")
        await prepareImages(target.reader)
#if canImport(ImageIO) && canImport(CoreGraphics) && canImport(CryptoKit)
        precondition(f.calls.contains("image-authorize:101:/repo:src/p3.rs"),
            "Linked image authority used the source path or decoded destination instead of the verified target")
#endif
        target.reader.close()
        await wait("linked reader kept its grant after retirement") {
            f.calls.contains("reader-close:101") && held == nil
        }
        precondition(!f.calls.contains("LABEL-OPEN"))
    }

    @MainActor private static func retainedLabelsAndNonUTF8PathsStayImageInert() async throws {
        let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        try await model.open(root: "/repo", accessLease: nil)
        let page = model.page!
        let origin = try await model.openFile(page.files[0], from: page, readerTransport: f.readerTransport)
        let sourceOwner = origin.reader.page!.identity.owner, rawPath = origin.file.rawPath
        let retained = AtlasPagedReaderModel(transport: f.readerTransport, document: f.imageDocumentTransport)
        try await retained.openRetained(pathBytes: rawPath, offset: 0, registryDomain: f.domain) { destination in
            f.readerTransport.fork!(sourceOwner, destination)
        }
        await prepareImages(retained)
        precondition(retained.documentPreview.displayPage?.imageNotice?.contains("folder access") == true)
        precondition(!f.calls.contains(where: { $0.hasPrefix("image-authorize:") }),
            "Default retained initialization inherited current-source authority from a path label")

        // Supplying a capability requires both an explicit access lease and
        // an exact match to the initialized reader's verified raw path.
        for (access, relative) in [(false, "src/p1.rs"), (true, "src/other.rs")] {
            let candidate = AtlasPagedReaderModel(transport: f.readerTransport, document: f.imageDocumentTransport)
            let capability = try AtlasDocumentImageSource(root: "/repo", relativePath: relative)
            let lease: AnyObject? = access ? NSObject() : nil
            await refuse("unbound retained image capability was accepted") {
                try await candidate.openRetained(registryDomain: f.domain, accessLease: lease) { destination in
                    let info = try AtlasReaderInfo.decodeRetainedInitialization(
                        f.readerTransport.fork!(sourceOwner, destination), handle: destination, pathBytes: rawPath)
                    return AtlasReaderRetainedInitialization(info: info, initialOriginalOffset: 0,
                        imageSource: capability)
                }
            }
            precondition(candidate.page == nil)
            candidate.close()
        }
        model.advance()
        await wait("non-UTF8 metadata page did not arrive") { !model.busy }
        let rawPage = model.page!
        let raw = try await model.openFile(rawPage.files[0], from: rawPage,
            readerTransport: f.readerTransport, document: f.imageDocumentTransport)
        await prepareImages(raw.reader)
        precondition(raw.reader.page?.identity.pathBytes == rawPage.files[0].rawPath)
        precondition(raw.reader.documentPreview.displayPage?.imageNotice?.contains("folder access") == true)
        precondition(!f.calls.contains(where: { $0.hasPrefix("image-authorize:") }))
        retained.close(); raw.reader.close(); origin.reader.close(); model.close()
    }

    private static func directoryScopeWireAndCoverage() throws {
        let f = ProjectBrowserFixture(completeFirst: true)
        var root = f.page()
        root["discovery_scope"] = "workspace"; root["discovery_directory"] = NSNull(); root["path_basis"] = "project-root"
        let whole = try AtlasProjectBrowserPage.decode(f.json(root), owner: 40)
        precondition(whole.info.scope.echoed && whole.info.completesProjectDiscovery)
        var folder = root
        folder["discovery_scope"] = "directory"; folder["discovery_directory"] = f.path(Array("src".utf8))
        let scoped = try AtlasProjectBrowserPage.decode(f.json(folder), owner: 40)
        precondition(scoped.info.complete && !scoped.info.completesProjectDiscovery
            && scoped.info.scope.directory.rawPath == Array("src".utf8))
        for field in ["discovery_scope", "discovery_directory", "path_basis"] {
            var bad = folder; bad.removeValue(forKey: field)
            reject("partial scope echo was accepted: \(field)") { _ = try AtlasProjectBrowserPage.decode(f.json(bad), owner: 40) }
        }
        for fault in ["workspace-path", "null-directory", "unknown-scope", "wrong-basis", "sibling", "traversal", "absolute"] {
            var bad = folder
            switch fault {
            case "workspace-path": bad["discovery_scope"] = "workspace"
            case "null-directory": bad["discovery_directory"] = NSNull()
            case "unknown-scope": bad["discovery_scope"] = "selection"
            case "wrong-basis": bad["path_basis"] = "directory"
            case "sibling": bad["discovery_directory"] = f.path(Array("sr".utf8))
            case "traversal": bad["discovery_directory"] = f.path(Array("src/../elsewhere".utf8))
            default: bad["discovery_directory"] = f.path(Array("/src".utf8))
            }
            reject("forged directory scope admitted: \(fault)") { _ = try AtlasProjectBrowserPage.decode(f.json(bad), owner: 40) }
        }
        var raw = folder, row = f.row(1)
        raw["discovery_directory"] = f.path([255]); row["path"] = f.path([255, 47, 97]); raw["files"] = [row]
        let nonUTF8 = try AtlasProjectBrowserPage.decode(f.json(raw), owner: 40)
        precondition(nonUTF8.info.scope.directory.rawPath == [255] && nonUTF8.files[0].rawPath == [255, 47, 97])
        let empty = ProjectBrowserFixture(emptyFirst: true)
        var deep = empty.page()
        deep["discovery_scope"] = "directory"; deep["path_basis"] = "project-root"
        deep["discovery_directory"] = f.path(Array(Array(repeating: "d", count: 31).joined(separator: "/").utf8))
        _ = try AtlasProjectBrowserPage.decode(f.json(deep), owner: 40)
        deep["discovery_directory"] = f.path(Array(Array(repeating: "d", count: 32).joined(separator: "/").utf8))
        reject("overdeep folder echo admitted") { _ = try AtlasProjectBrowserPage.decode(f.json(deep), owner: 40) }
    }

    private static func directoryRowsWireAndBounds() throws {
        let f = ProjectBrowserFixture()
        func envelope(_ paths: [[UInt8]], scope: AtlasDirectoryFocus = .project,
            files: [[String: Any]] = []) -> [String: Any] {
            var value = f.page(), discovery = value["discovery"] as! [String: String]
            value["files"] = files
            value["catalogued_files"] = String(files.count); value["retained_files"] = String(files.count)
            discovery["files"] = String(files.count); discovery["directories"] = String(paths.count)
            value["discovery"] = discovery
            value["discovery_scope"] = scope.isProject ? "workspace" : "directory"
            value["discovery_directory"] = scope.isProject ? NSNull() : f.path(scope.rawPath) as Any
            value["path_basis"] = "project-root"
            value["directory_rows_policy"] = "direct-child-directories-v1"
            value["catalogued_directories"] = String(paths.count); value["retained_directories"] = String(paths.count)
            value["directories"] = paths.enumerated().map { index, raw in
                ["directory_id": String(index + 1), "path": f.path(raw),
                    "within_browse_limits": raw.split(separator: 47).count <= 31] as [String: Any]
            }
            let fileBytes = files.reduce(0) { count, row in
                count + ((row["path"] as! [String: Any])["hex"] as! String).utf8.count / 2
            }
            value["retained_path_bytes"] = String(fileBytes + paths.reduce(0) { $0 + $1.count })
            return value
        }
        func decode(_ value: [String: Any]) throws -> AtlasProjectBrowserPage {
            try AtlasProjectBrowserPage.decode(f.json(value), owner: 40, page: 1)
        }
        let legacy = try decode(f.page())
        precondition(!legacy.info.supportsDirectoryRows && legacy.directories.isEmpty)
        let rawFolders: [[UInt8]] = [[255], Array("src".utf8)]
        let full = envelope(rawFolders, files: [f.row(1)]), page = try decode(full)
        precondition(page.info.supportsDirectoryRows && page.info.cataloguedDirectories == 2
            && page.info.retainedDirectories == 2 && page.directories.map(\.rawPath) == rawFolders)
        precondition(page.directories[0].id == page.files[0].id,
            "The independent directory namespace collided with file identities")
        let directoriesOnly = try decode(envelope([[255]]))
        precondition(directoriesOnly.files.isEmpty && directoriesOnly.directories.count == 1 && directoriesOnly.info.more)

        for field in ["directory_rows_policy", "catalogued_directories", "retained_directories", "directories"] {
            var missing = full; missing.removeValue(forKey: field)
            reject("partial directory extension admitted: \(field)") { _ = try decode(missing) }
            var null = full; null[field] = NSNull()
            reject("null directory extension admitted: \(field)") { _ = try decode(null) }
        }
        var unqualified = f.page(); unqualified["directories"] = []
        reject("directory array gained authority without its policy") { _ = try decode(unqualified) }
        var wrongPolicy = full; wrongPolicy["directory_rows_policy"] = "recursive-directories-v1"
        reject("unknown directory policy admitted") { _ = try decode(wrongPolicy) }
        var noScope = full
        for key in ["discovery_scope", "discovery_directory", "path_basis"] { noScope.removeValue(forKey: key) }
        reject("directory rows borrowed a legacy implicit scope") { _ = try decode(noScope) }
        for path in ["", "/absolute", "src//child", "src/../child", "src/./child", "src/", "a\0b"] {
            reject("malformed folder admitted: \(path)") { _ = try decode(envelope([Array(path.utf8)])) }
        }
        reject("nested folder was presented as an immediate child") {
            _ = try decode(envelope([Array("src/nested".utf8)]))
        }
        let scope = try AtlasDirectoryFocus(rawPath: Array("src".utf8))
        _ = try decode(envelope([Array("src/nested".utf8)], scope: scope))
        for path in ["src", "sr/nested", "src-other/nested", "src/nested/deeper"] {
            reject("folder outside the exact parent admitted: \(path)") {
                _ = try decode(envelope([Array(path.utf8)], scope: scope))
            }
        }
        reject("duplicate folder path admitted") { _ = try decode(envelope([[255], [255]])) }
        var collision = f.row(1); collision["path"] = f.path(Array("src".utf8))
        reject("file and directory shared one path") {
            _ = try decode(envelope([Array("src".utf8)], files: [collision]))
        }
        for id in ["0", "2", "18446744073709551615"] {
            var forged = envelope([[255]]), rows = forged["directories"] as! [[String: Any]]
            rows[0]["directory_id"] = id; forged["directories"] = rows
            reject("unqualified directory ID admitted: \(id)") { _ = try decode(forged) }
        }
        var duplicateID = full, rows = duplicateID["directories"] as! [[String: Any]]
        rows[1]["directory_id"] = "1"; duplicateID["directories"] = rows
        reject("duplicate directory ID admitted") { _ = try decode(duplicateID) }
        var reversedIDs = full
        reversedIDs["directories"] = Array((full["directories"] as! [[String: Any]]).reversed())
        reject("directory discovery IDs reordered") { _ = try decode(reversedIDs) }
        for key in ["catalogued_directories", "retained_directories"] {
            var understated = full; understated[key] = "1"
            reject("directory counts understate accepted rows: \(key)") { _ = try decode(understated) }
        }
        var unseen = full; unseen["catalogued_directories"] = "3"
        reject("catalogued folders exceeded discovered directories") { _ = try decode(unseen) }

        let deepParent = try AtlasDirectoryFocus(rawPath: Array(Array(repeating: "d", count: 31).joined(separator: "/").utf8))
        let boundary = envelope([deepParent.rawPath + [47, 100]], scope: deepParent)
        let boundaryPage = try decode(boundary)
        precondition(!boundaryPage.directories[0].withinBrowseLimits)
        var falsePermission = boundary, boundaryRows = boundary["directories"] as! [[String: Any]]
        boundaryRows[0]["within_browse_limits"] = true; falsePermission["directories"] = boundaryRows
        reject("depth-boundary row became navigable") { _ = try decode(falsePermission) }
        var falseLimit = envelope([[255]]), shortRows = falseLimit["directories"] as! [[String: Any]]
        shortRows[0]["within_browse_limits"] = false; falseLimit["directories"] = shortRows
        reject("false directory limit admitted") { _ = try decode(falseLimit) }
        let depth30 = deepParent.parent!
        let lastBrowsable = try decode(envelope([deepParent.rawPath], scope: depth30))
        precondition(lastBrowsable.directories[0].withinBrowseLimits)

        let many = (0..<255).map { Array("child\($0)".utf8) }
        let maximum = try decode(envelope(many, files: [f.row(1)]))
        precondition(maximum.files.count + maximum.directories.count == 256)
        reject("files and folders exceeded one shared page limit") {
            _ = try decode(envelope(many + [Array("extra".utf8)], files: [f.row(1)]))
        }
        let long = (0..<33).map { index -> [UInt8] in
            let prefix = Array("folder\(index)-".utf8)
            return prefix + Array(repeating: UInt8(120), count: 2048 - prefix.count)
        }
        let fullPathPage = try decode(envelope(long))
        precondition(fullPathPage.info.retainedPathBytes == 67_584)
        reject("folder paths exceeded the shared page byte limit") {
            _ = try decode(envelope(long + [Array("extra".utf8)]))
        }
        reject("overlong folder path admitted") { _ = try decode(envelope([Array(repeating: 120, count: 2049)])) }
        var retained = full, discovery = retained["discovery"] as! [String: String]
        retained["latest_page"] = "4"; retained["retained_pages"] = "4"
        retained["catalogued_files"] = "1022"; retained["retained_files"] = "1022"
        discovery["files"] = "1022"; retained["discovery"] = discovery
        _ = try decode(retained)
        retained["catalogued_directories"] = "3"; retained["retained_directories"] = "3"
        discovery["directories"] = "3"; retained["discovery"] = discovery
        reject("retained files and folders exceeded the shared limit") { _ = try decode(retained) }
    }

    private static func directoryBreadcrumbsKeepRawAncestors() throws {
        let raw: [UInt8] = [255, 47, 10, 47] + Array("leaf".utf8)
        let trail = AtlasProjectBrowserBreadcrumb.trail(to: try AtlasDirectoryFocus(rawPath: raw))
        precondition(trail.map(\.directory.rawPath) == [[], [255], [255, 47, 10], raw])
        precondition(trail.map(\.title) == ["Project", "\\xff", "\\u{a}", "leaf"])
        precondition(trail.map(\.id) == trail.map(\.directory.rawPath))
        let deep = try AtlasDirectoryFocus(rawPath: Array(Array(repeating: "d", count: 31).joined(separator: "/").utf8))
        let bounded = AtlasProjectBrowserBreadcrumb.trail(to: deep)
        precondition(bounded.count == 32 && bounded.first?.directory.isProject == true
            && bounded.last?.directory == deep)
    }

    @MainActor private static func directoryRowsKeepAcceptedAuthority() async throws {
        let f = ProjectBrowserDirectoryFixture(folderRows: true), model = AtlasProjectBrowserModel(transport: f.transport)
        let grant = NSObject()
        try await model.open(root: "/repo", accessLease: grant, discoveryPolicy: .includeExcluded)
        let first = model.page!, folder = first.directories[0]
        precondition(folder.rawPath == [255] && model.currentDirectory(folder, from: first)?.rawPath == [255])
        let capture = try await model.openFile(first.files[0], from: first, readerTransport: f.base.readerTransport)
        let captured = capture.reader.page!.identity, rootIdentity = model.rootAccessIdentity
        var forged = f.page(), rows = forged["directories"] as! [[String: Any]], path = rows[0]["path"] as! [String: Any]
        path["display"] = "a different folder label"; rows[0]["path"] = path; forged["directories"] = rows
        let relabeled = try AtlasProjectBrowserPage.decode(f.base.json(forged), owner: first.info.owner)
        precondition(model.currentDirectory(relabeled.directories[0], from: relabeled)?.display == folder.display,
            "A display label replaced the accepted folder's raw identity")
        rows[0]["path"] = f.base.path([254]); forged["directories"] = rows
        let substituted = try AtlasProjectBrowserPage.decode(f.base.json(forged), owner: first.info.owner)
        precondition(model.currentDirectory(substituted.directories[0], from: substituted) == nil)
        let foreign = try AtlasProjectBrowserPage.decode(f.base.json(f.page(owner: 99)), owner: 99)
        precondition(model.currentDirectory(foreign.directories[0], from: foreign) == nil)

        let destination = try AtlasDirectoryFocus(rawPath: model.currentDirectory(folder, from: first)!.rawPath)
        precondition(model.navigate(to: destination))
        await wait("clicked raw folder did not publish") { !model.busy }
        precondition(model.directory == destination && model.rootAccessIdentity == rootIdentity
            && model.discoveryPolicy == .includeExcluded && model.root == "/repo")
        precondition(f.opens.last?.1.rawPath == [255] && model.currentDirectory(folder, from: first) == nil)
        precondition(model.directoryBreadcrumbs.map(\.directory.rawPath) == [[], [255]])
        precondition(capture.reader.page?.identity.matches(captured) == true)
        precondition(model.navigate(to: .project, move: .back))
        await wait("folder Back did not replace the cursor") { !model.busy }
        let returned = model.page!, returnedFolder = returned.directories[0]
        precondition(returnedFolder.id == folder.id && returned.info.owner != first.info.owner
            && model.currentDirectory(folder, from: first) == nil)
        precondition(model.currentDirectory(returnedFolder, from: returned) != nil)
        model.advance()
        await wait("folder page did not advance") { !model.busy }
        precondition(model.info?.retains(returned.id) == true
            && model.currentDirectory(returnedFolder, from: returned) == nil,
            "A retained but undisplayed page remained clickable")
        model.load(page: returned.id)
        await wait("retained folder page did not replay") { !model.busy }
        precondition(model.currentDirectory(returnedFolder, from: returned) != nil)
        for _ in 0..<4 {
            model.advance(); await wait("folder eviction did not finish") { !model.busy }
        }
        precondition(model.info?.retains(returned.id) == false
            && model.currentDirectory(returnedFolder, from: returned) == nil)
        precondition(capture.reader.page?.identity.matches(captured) == true)
        capture.reader.close(); model.close()
    }

    @MainActor private static func directoryOnlyPagesAndFailedClicksKeepTheAcceptedScope() async throws {
        let f = ProjectBrowserDirectoryFixture(folderRows: true, emptyFirst: true)
        let model = AtlasProjectBrowserModel(transport: f.transport)
        try await model.open(root: "/repo", accessLease: NSObject())
        let first = model.page!, folder = first.directories[0]
        precondition(first.files.isEmpty && first.info.more && model.currentDirectory(folder, from: first) != nil)
        let destination = try AtlasDirectoryFocus(rawPath: folder.rawPath)
        for failure in ["missing-folder-policy", "outside-folder-row", "wrong-directory"] {
            f.corrupt(failure)
            precondition(model.navigate(to: destination))
            await wait("invalid folder candidate did not drain") { !model.busy }
            precondition(model.directory.isProject && model.previousDirectories.isEmpty
                && model.page?.info.owner == first.info.owner && model.currentDirectory(folder, from: first) != nil)
        }
        f.corrupt("legacy-folder-contract"); model.load(page: first.id)
        await wait("directory extension downgrade did not drain") { !model.busy }
        precondition(model.info?.supportsDirectoryRows == true && model.currentDirectory(folder, from: first) != nil)
        f.corrupt(nil); f.base.blockNext()
        precondition(model.navigate(to: destination))
        await wait("clicked folder did not enter") { f.base.entered.wait(timeout: .now()) == .success }
        precondition(model.currentDirectory(folder, from: first) == nil && !model.navigate(to: destination))
        model.stop(); f.base.resume.signal()
        await wait("canceled folder click did not drain") { !model.busy }
        precondition(model.directory.isProject && model.previousDirectories.isEmpty
            && model.currentDirectory(folder, from: first) != nil)
        precondition(!f.base.calls.contains("cancel:\(first.info.owner)"))
        precondition(model.navigate(to: destination))
        await wait("folder-only retry did not publish") { !model.busy }
        precondition(model.directory == destination && model.page?.files.isEmpty == true
            && model.page?.directories.count == 1)
        model.close()

        let boundary = ProjectBrowserDirectoryFixture(folderRows: true, emptyFirst: true)
        let deep = AtlasProjectBrowserModel(transport: boundary.transport)
        let parent = try AtlasDirectoryFocus(rawPath: Array(Array(repeating: "d", count: 31).joined(separator: "/").utf8))
        try await deep.open(root: "/repo", accessLease: nil, directory: parent)
        let page = deep.page!, limited = page.directories[0], opened = boundary.opens.count
        precondition(!limited.withinBrowseLimits && deep.currentDirectory(limited, from: page) == nil)
        let limitedTarget = try AtlasDirectoryFocus(rawPath: limited.rawPath)
        precondition(!deep.navigate(to: limitedTarget))
        precondition(boundary.opens.count == opened && deep.page?.info.owner == page.info.owner)
        deep.close()
    }

    @MainActor private static func directoryNavigationKeepsGrantHistoryAndReaders() async throws {
        let f = ProjectBrowserDirectoryFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        let grant = NSObject(), directory = try AtlasDirectoryFocus(rawPath: [255, 47] + Array("nested".utf8))
        try await model.open(root: "/repo", accessLease: grant, discoveryPolicy: .includeExcluded)
        let old = model.page!, rootIdentity = model.rootAccessIdentity
        let capture = try await model.openFile(old.files[0], from: old,
            readerTransport: f.base.readerTransport, document: f.base.documentTransport)
        let link = await prepareLink(capture.reader), readerPage = capture.reader.page!
        precondition(model.navigate(to: directory))
        await wait("raw directory did not publish") { !model.busy }
        precondition(model.directory == directory && model.info?.scope.directory == directory
            && model.root == "/repo" && model.rootAccessIdentity == rootIdentity
            && model.discoveryPolicy == .includeExcluded && model.previousDirectories == [.project])
        precondition(f.opens.last?.0 == "/repo" && f.opens.last?.1 == directory && f.opens.last?.2 == .includeExcluded)
        precondition(model.currentFile(old.files[0], from: old) == nil,
            "Old page/file identities were borrowed by a replacement folder cursor")
        // A browse folder is not an access boundary. Current-source verified
        // local links can legitimately open a file outside its discovery scope.
        let target = try await model.openRetainedDocumentLink(link, from: capture,
            readerTransport: f.base.readerTransport, document: f.base.documentTransport)
        precondition(target.file.rawPath == f.base.raw(3) && !directory.containsFile(target.file.rawPath)
            && target.pageID == 0 && capture.reader.page?.identity.matches(readerPage.identity) == true)
        precondition(model.navigate(to: .project, move: .back))
        await wait("folder Back did not publish") { !model.busy }
        precondition(model.directory.isProject && model.followingDirectories == [directory])
        precondition(model.navigate(to: directory, move: .forward))
        await wait("folder Forward did not publish") { !model.busy }
        let parent = directory.parent!
        precondition(model.navigate(to: parent))
        await wait("folder Up did not publish") { !model.busy }
        precondition(model.directory.rawPath == [255] && model.followingDirectories.isEmpty)
        precondition(model.navigate(to: .project))
        await wait("whole-project navigation did not publish") { !model.busy }
        precondition(model.directory.isProject && model.rootAccessIdentity == rootIdentity
            && capture.reader.page?.identity.matches(readerPage.identity) == true)
        target.reader.close(); capture.reader.close(); model.close()
    }

    @MainActor private static func directoryNavigationRejectsWrongScopeAndDrainsCancellation() async throws {
        let f = ProjectBrowserDirectoryFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        try await model.open(root: "/repo", accessLease: nil)
        let original = model.page!, folder = try AtlasDirectoryFocus(rawPath: Array("src".utf8))
        for failure in ["missing", "wrong-directory", "wrong-basis", "outside-row"] {
            f.corrupt(failure)
            precondition(model.navigate(to: folder))
            await wait("invalid scope candidate did not drain") { !model.busy }
            precondition(model.page?.info.owner == original.info.owner && model.directory.isProject
                && model.previousDirectories.isEmpty && model.followingDirectories.isEmpty
                && model.currentFile(original.files[0], from: original) != nil)
        }
        f.corrupt(nil); f.base.blockNext()
        precondition(model.navigate(to: folder))
        await wait("directory open did not enter") { f.base.entered.wait(timeout: .now()) == .success }
        precondition(model.busy && model.pendingDirectory == folder && model.page?.info.owner == original.info.owner)
        precondition(!model.navigate(to: .project), "A draining folder candidate admitted another cursor")
        model.stop()
        precondition(!f.base.calls.contains("cancel:\(original.info.owner)"), "Canceling navigation stopped the accepted cursor")
        f.base.resume.signal()
        await wait("canceled directory candidate did not drain") { !model.busy }
        precondition(model.directory.isProject && model.previousDirectories.isEmpty && model.pendingDirectory == nil)
        precondition(model.navigate(to: folder))
        await wait("directory retry did not publish") { !model.busy }
        let accepted = model.page!
        f.corrupt("missing"); model.load(page: accepted.id)
        await wait("missing post-open scope echo did not drain") { !model.busy }
        precondition(model.page?.info.owner == accepted.info.owner && model.info?.scope.echoed == true)
        f.corrupt(nil); model.close()
        let legacy = ProjectBrowserFixture(), unsupported = AtlasProjectBrowserModel(transport: legacy.transport)
        await refuse("legacy transport silently widened a folder request") {
            try await unsupported.open(root: "/repo", accessLease: nil, directory: folder)
        }
        precondition(legacy.calls.isEmpty); unsupported.close()
    }

    @MainActor private static func directoryRefreshAndBoundedHistory() async throws {
        let f = ProjectBrowserDirectoryFixture(complete: true), grant = NSObject()
        let model = AtlasProjectBrowserModel(transport: f.transport)
        try await model.open(root: "/repo", accessLease: grant)
        for number in 0..<(AtlasProjectBrowserModel.maximumDirectoryHistory + 3) {
            let directory = try AtlasDirectoryFocus(rawPath: Array("folder\(number)".utf8))
            precondition(model.navigate(to: directory))
            await wait("bounded history navigation did not publish") { !model.busy }
        }
        precondition(model.previousDirectories.count == AtlasProjectBrowserModel.maximumDirectoryHistory
            && model.info?.complete == true && model.info?.completesProjectDiscovery == false)
        let refresh = AtlasProjectRefresh(transport: f.transport)
        var installed: AtlasProjectBrowserModel?
        precondition(refresh.stage(root: "/repo", project: UUID(), accessLease: grant,
            directory: model.directory, accepted: { candidate in
                candidate.browser.inheritDirectoryHistory(from: model); installed = candidate.browser; return true
            }, failed: { _ in preconditionFailure("scoped refresh failed") }) != nil)
        await wait("scoped refresh did not publish") { !refresh.isRefreshing }
        precondition(installed?.directory == model.directory && installed?.rootAccessIdentity == model.rootAccessIdentity
            && installed?.previousDirectories == model.previousDirectories && installed?.info?.completesProjectDiscovery == false)
        precondition(refresh.notice.contains("Whole-project coverage remains unchanged"))
        refresh.close(); installed?.close(); model.close()
    }

    private static func boundedWireAndCoverage() throws {
        let f = ProjectBrowserFixture()
        let first = try AtlasProjectBrowserPage.decode(f.json(f.page()), owner: 40, page: 1)
        precondition(first.files.count == 1 && first.info.more && !first.info.complete)
        var large = f.page(20_001, latest: 20_001)
        let admitted = try AtlasProjectBrowserPage.decode(f.json(large), owner: 40, page: 20_001)
        precondition(admitted.info.discovered == 20_001 && admitted.files[0].id == 20_001 && admitted.info.retainedPages == 4)
        large["state"] = "complete"; large["more"] = false; large["discovery_complete"] = true
        let finished = try AtlasProjectBrowserPage.decode(f.json(large), owner: 40)
        precondition(finished.info.complete && !finished.info.more)
        for field in ["owner", "identity_scope", "retained_pages", "first_retained_page", "more", "after_page",
                      "discovery_source_bytes_read", "catalogued_files", "files"] {
            var bad = f.page()
            switch field {
            case "owner": bad[field] = "41"
            case "identity_scope": bad[field] = "response-local"
            case "retained_pages": bad[field] = "5"
            case "first_retained_page": bad[field] = "0"
            case "more": bad[field] = false
            case "after_page": bad[field] = "1"
            case "discovery_source_bytes_read": bad[field] = "1"
            case "catalogued_files": bad[field] = "2"
            default: bad[field] = Array(repeating: f.row(1), count: 257)
            }
            reject("forged catalog page accepted: \(field)") { _ = try AtlasProjectBrowserPage.decode(f.json(bad), owner: 40, page: 1) }
        }
        var omitted = large, discovery = omitted["discovery"] as! [String: String]
        discovery["unavailable"] = "1"; omitted["discovery"] = discovery
        reject("complete discovery hid an unavailable entry") { _ = try AtlasProjectBrowserPage.decode(f.json(omitted), owner: 40) }
        omitted["state"] = "partial"; omitted["discovery_complete"] = false
        let partial = try AtlasProjectBrowserPage.decode(f.json(omitted), owner: 40)
        precondition(!partial.info.more && !partial.info.complete && partial.info.unavailable == 1)
        var unknownFile = f.page(), row = f.row(1)
        row["file_id"] = "2"; unknownFile["files"] = [row]
        reject("row ID exceeded the discovered identity domain") { _ = try AtlasProjectBrowserPage.decode(f.json(unknownFile), owner: 40) }
        var collision = f.page(), counts = collision["discovery"] as! [String: String]
        let directFile = String(UInt64(1) << 63)
        collision["catalogued_files"] = directFile; counts["files"] = directFile; collision["discovery"] = counts
        reject("metadata claimed the direct-capture identity range") { _ = try AtlasProjectBrowserPage.decode(f.json(collision), owner: 40) }
        var unordered = f.page(2, latest: 2)
        unordered["files"] = [f.row(2), f.row(1)]
        reject("non-increasing file IDs were accepted") { _ = try AtlasProjectBrowserPage.decode(f.json(unordered), owner: 40) }
    }
    private static func repositoryRuleWireAndCoverage() throws {
        // The production page/info decoders accept old service receipts, but
        // new policy claims require evidence even when the page has no rows.
        let legacy = ProjectBrowserFixture()
        let old = try AtlasProjectBrowserPage.decode(legacy.json(legacy.page()), owner: 40)
        precondition(old.info.policy.name == "product-defaults/no-rule-files-v1" && old.info.policy.evidence == nil)
        var explicitLegacy = legacy.header()
        explicitLegacy["rule_files_enabled"] = false; explicitLegacy["rule_policy"] = NSNull()
        let legacyInfo = try AtlasProjectBrowserInfo.decode(legacy.json(explicitLegacy), owner: 40)
        precondition(legacyInfo.policy == old.info.policy)

        let progressive = ProjectBrowserFixture(repositoryRules: true)
        let first = try AtlasProjectBrowserPage.decode(progressive.json(progressive.page()), owner: 40, page: 1)
        let evidence = first.info.policy.evidence!
        precondition(first.info.policy.name == "repository-rules-v1" && first.info.more && !first.info.complete)
        precondition(evidence.observedRulesComplete && !evidence.scopeComplete
            && evidence.configurationBytesRead == 24 && evidence.configurationReadCalls == 2
            && evidence.configurationChecks == 6 && evidence.filesRead == 2 && evidence.filesLoaded == 2
            && evidence.rulesLoaded == 2 && evidence.compiledAdmissionBytes == 256 && evidence.matchSteps == 12)
        precondition(first.files[0].rawPath == progressive.raw(1) && evidence.diagnostics.isEmpty)
        let paused = try AtlasProjectBrowserInfo.decode(progressive.json(progressive.header(command: "stop", paused: true)),
            owner: 40, command: "stop")
        precondition(paused.paused && paused.more && !paused.complete && paused.policy == first.info.policy)

        let complete = ProjectBrowserFixture(completeFirst: true, repositoryRules: true)
        let finished = try AtlasProjectBrowserPage.decode(complete.json(complete.page()), owner: 40)
        let info = try AtlasProjectBrowserInfo.decode(complete.json(complete.header()), owner: 40)
        precondition(finished.info.complete && !finished.info.more && info.policy == finished.info.policy
            && info.policy.evidence?.scopeComplete == true && info.omissionCount == 0)
        let empty = ProjectBrowserFixture(emptyFirst: true, completeFirst: true, repositoryRules: true)
        let emptyPage = try AtlasProjectBrowserPage.decode(empty.json(empty.page()), owner: 40)
        precondition(emptyPage.files.isEmpty && emptyPage.info.complete && emptyPage.info.policy.evidence?.scopeComplete == true)

        for fault in ["unknown-policy", "legacy-with-rules", "missing-enabled", "disabled", "missing-evidence",
                      "scope-progressive", "scope-incomplete", "failed-complete", "configuration-bytes",
                      "configuration-type", "rule-limits", "source-bytes", "source-calls"] {
            var bad = complete.page(), proof = bad["rule_policy"] as! [String: Any]
            switch fault {
            case "unknown-policy": bad["policy"] = "repository-rules-invented"
            case "legacy-with-rules": bad["policy"] = "product-defaults/no-rule-files-v1"
            case "missing-enabled": bad.removeValue(forKey: "rule_files_enabled")
            case "disabled": bad["rule_files_enabled"] = false
            case "missing-evidence": bad["rule_policy"] = NSNull()
            case "scope-progressive":
                bad["state"] = "discovering"; bad["more"] = true; bad["discovery_complete"] = false
            case "scope-incomplete": proof["scope_complete"] = false; bad["rule_policy"] = proof
            case "failed-complete":
                proof["failed_files"] = "1"; proof["observed_rules_complete"] = false
                proof["scope_complete"] = false; bad["rule_policy"] = proof
            case "configuration-bytes": proof["configuration_bytes_read"] = "65537"; bad["rule_policy"] = proof
            case "configuration-type": proof["configuration_read_calls"] = 2; bad["rule_policy"] = proof
            case "rule-limits":
                var limits = proof["limits"] as! [String: String]
                limits["max_total_bytes"] = "131072"; proof["limits"] = limits; bad["rule_policy"] = proof
            case "source-bytes": bad["discovery_source_bytes_read"] = "1"
            default: bad["discovery_source_read_calls"] = "1"
            }
            reject("browser page trusted invalid rule coverage: \(fault)") {
                _ = try AtlasProjectBrowserPage.decode(complete.json(bad), owner: 40)
            }
            bad["command"] = "info"
            reject("browser recovery info trusted invalid rule coverage: \(fault)") {
                _ = try AtlasProjectBrowserInfo.decode(complete.json(bad), owner: 40)
            }
        }
    }
    private static func includeExcludedPolicyWire() throws {
        let fixture = ProjectBrowserFixture()
        var value = fixture.page()
        value["policy"] = AtlasDiscoveryPolicy.includeExcluded.wireName
        value["rule_files_enabled"] = false; value["rule_policy"] = NSNull()
        let page = try AtlasProjectBrowserPage.decode(fixture.json(value), owner: 40)
        precondition(page.info.policy.evidence == nil && page.info.policy.summary.contains("Ignored and generated files included"))
        for fault in ["missing-disabled", "enabled", "evidence"] {
            var invalid = value
            if fault == "missing-disabled" { invalid.removeValue(forKey: "rule_files_enabled") }
            else if fault == "enabled" { invalid["rule_files_enabled"] = true }
            else { invalid["rule_policy"] = ProjectBrowserFixture(repositoryRules: true).page()["rule_policy"] }
            reject("invalid include-excluded browser policy: \(fault)") {
                _ = try AtlasProjectBrowserPage.decode(fixture.json(invalid), owner: 40)
            }
        }
    }
    @MainActor private static func discoveryPolicyTransactions() async throws {
        let fixture = ProjectBrowserFixture(policyAware: true)
        let original = AtlasProjectBrowserModel(transport: fixture.transport)
        try await original.open(root: "/repo", accessLease: nil)
        precondition(original.discoveryPolicy == .repositoryRules && original.supportsDiscoveryPolicy)
        let oldPage = original.page!
        let capture = try await original.openFile(oldPage.files[0], from: oldPage, readerTransport: fixture.readerTransport)
        let oldHex = capture.reader.page!.originalHex
        let refresh = AtlasProjectRefresh(transport: fixture.transport), project = UUID()
        var installed: AtlasProjectBrowserModel?
        fixture.blockNext()
        precondition(refresh.stage(root: "/repo", project: project, accessLease: nil,
            discoveryPolicy: .includeExcluded, accepted: { candidate in
                precondition(candidate.browser.discoveryPolicy == .includeExcluded
                    && candidate.browser.info?.policy.name == AtlasDiscoveryPolicy.includeExcluded.wireName
                    && original.canOperate && original.currentPage)
                installed = candidate.browser; original.close(); return true
            }, failed: { _ in preconditionFailure("Policy candidate failed") }) != nil)
        await wait("policy candidate did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        precondition(installed == nil && original.discoveryPolicy == .repositoryRules
            && original.currentPage && capture.reader.page?.originalHex == oldHex)
        fixture.resume.signal()
        await wait("policy candidate did not publish") { !refresh.isRefreshing }
        let included = installed!
        precondition(original.closed && included.canOperate && fixture.calls.contains("policy:41:1")
            && capture.reader.page?.originalHex == oldHex && capture.reader.canPin)

        // A lost/corrupt response must not recover into a narrower policy.
        fixture.overridePolicy(.repositoryRules)
        included.reload(); await wait("mismatched recovery did not finish") { !included.busy }
        precondition(!included.currentPage && !included.canOperate && included.discoveryPolicy == .includeExcluded)
        fixture.overridePolicy(nil)
        included.reload(); await wait("same-policy recovery did not finish") { !included.busy }
        precondition(included.currentPage && included.canOperate
            && included.info?.policy.name == AtlasDiscoveryPolicy.includeExcluded.wireName)

        // Failed replacement leaves the accepted policy and captured readers.
        fixture.overridePolicy(.repositoryRules)
        var failed = false
        let acceptedPage = included.page!
        precondition(refresh.stage(root: "/repo", project: UUID(), accessLease: nil,
            discoveryPolicy: included.discoveryPolicy, accepted: { _ in
                preconditionFailure("Narrower refresh was accepted")
            }, failed: { _ in failed = true }) != nil)
        await wait("failed policy candidate did not drain") { !refresh.isRefreshing }
        precondition(failed && included.canOperate && included.page?.info.owner == acceptedPage.info.owner
            && included.discoveryPolicy == .includeExcluded && capture.reader.page?.originalHex == oldHex)
        fixture.overridePolicy(nil)
        var refreshed: AtlasProjectBrowserModel?
        precondition(refresh.stage(root: "/repo", project: UUID(), accessLease: nil,
            discoveryPolicy: included.discoveryPolicy, accepted: { candidate in
                refreshed = candidate.browser; included.close(); return true
            }, failed: { _ in preconditionFailure("Accepted policy was lost on refresh") }) != nil)
        await wait("included refresh did not finish") { !refresh.isRefreshing }
        precondition(refreshed?.discoveryPolicy == .includeExcluded && fixture.calls.contains("policy:43:1"))
        refresh.close(); refreshed?.close(); capture.reader.close()

        let legacyFixture = ProjectBrowserFixture()
        let legacy = AtlasProjectBrowserModel(transport: legacyFixture.transport)
        await refuse("Legacy transport silently ignored opt-in") {
            try await legacy.open(root: "/repo", accessLease: nil, discoveryPolicy: .includeExcluded)
        }
        precondition(legacyFixture.calls.isEmpty && legacy.root.isEmpty && !legacy.supportsDiscoveryPolicy)
        legacy.close()
    }
    @MainActor private static func refreshRejectsCatalogPolicyMismatch() async throws {
        for acceptedPolicy in [AtlasDiscoveryPolicy.repositoryRules, .includeExcluded] {
            let requestedPolicy: AtlasDiscoveryPolicy = acceptedPolicy == .repositoryRules ? .includeExcluded : .repositoryRules
            let fixture = ProjectBrowserFixture(policyAware: true)
            let original = AtlasProjectBrowserModel(transport: fixture.transport)
            try await original.open(root: "/repo", accessLease: nil, discoveryPolicy: acceptedPolicy)
            let page = original.page!
            let capture = try await original.openFile(page.files[0], from: page, readerTransport: fixture.readerTransport)
            let originalBytes = capture.reader.page!.originalHex
            let receipt: [String: Any] = ["schema": "fcb.project-catalog/1", "status": "ok", "command": "catalog",
                "identity_scope": "response-local", "native_presented": false, "source_payload_read": false,
                "payload_bytes_read": "0", "read_calls": "0", "discovery_complete": true,
                "catalogued_files": "0", "policy": acceptedPolicy.wireName, "world": ["w": 4096, "h": 4096], "files": []]
            let metadata = try JSONSerialization.data(withJSONObject: receipt)
            let refresh = AtlasProjectRefresh(transport: fixture.transport)
            var failed = false
            precondition(refresh.stage(root: "/repo", project: UUID(), accessLease: nil,
                discoveryPolicy: requestedPolicy, prepare: { _ in
                    _ = try AtlasProjectCatalog.decode(metadata, requestedRoot: "/repo",
                        requestedPolicy: requestedPolicy.wireName)
                }, accepted: { _ in preconditionFailure("Wrong-policy atlas replaced the accepted project") },
                failed: { _ in failed = true }) != nil)
            await wait("wrong-policy atlas candidate did not drain") { !refresh.isRefreshing }
            await wait("wrong-policy atlas candidate did not retire") { fixture.calls.contains("close:41") }
            precondition(failed && original.canOperate && original.currentPage
                && original.discoveryPolicy == acceptedPolicy && original.page?.info.owner == page.info.owner)
            precondition(capture.reader.page?.originalHex == originalBytes && capture.reader.canPin,
                "Atlas receipt refusal preserves the accepted policy, browser and independently retained reader")
            refresh.close(); original.close(); capture.reader.close()
        }
    }
    @MainActor private static func repositoryRuleFailuresKeepRowsAndDirtyHints() async throws {
        for failure in ["RULE_UNSUPPORTED_PATTERN", "RULE_READ_FAILED"] {
            let f = ProjectBrowserFixture(completeFirst: true, repositoryRules: true, ruleFailure: failure)
            let model = AtlasProjectBrowserModel(transport: f.transport)
            try await model.open(root: "/repo", accessLease: nil)
            let page = model.page!, policy = page.info.policy, evidence = policy.evidence!
            precondition(model.currentPage && model.canOperate && !model.canContinue && page.info.state == "partial")
            precondition(!page.info.complete && !page.info.more && page.info.omissionCount == 0
                && !evidence.observedRulesComplete && !evidence.scopeComplete && evidence.failedFiles == 1)
            precondition(evidence.diagnostics.count == 1 && evidence.diagnostics[0].code == failure
                && evidence.diagnostics[0].path.hex == f.hex(Array("nested/.gitignore".utf8)))
            precondition(policy.summary.contains("affected paths were omitted")
                && policy.summary.contains(failure == "RULE_UNSUPPORTED_PATTERN"
                    ? "unsupported ignore pattern" : "ignore file could not be read"))
            // General directory omissions can be zero while rule scope is
            // unresolved. That exhausted page must not acknowledge dirty hints.
            var changes = AtlasProjectChangeState()
            let watcher = UUID(), project = UUID()
            changes.bind(watcher)
            changes.receive(AtlasProjectChangeDelivery(generation: watcher, monitoring: true, hints: .contentsChanged))
            changes.beginDiscovery(project: project)
            changes.reportDiscovery(project: project, complete: page.info.complete, more: page.info.more,
                omissions: page.info.omissionCount, pendingChanges: false)
            precondition(changes.hints.contains(.contentsChanged))
            // Rule failures do not revoke qualified rows elsewhere in the
            // project. Reader receipts and replayed info carry the same policy.
            let capture = try await model.openFile(page.files[0], from: page, readerTransport: f.readerTransport)
            precondition(capture.reader.page?.text == "captured\n" && model.info?.policy == policy)
            model.reload(); await wait("partial rule coverage did not survive page recovery") { !model.busy }
            precondition(model.currentPage && model.info?.policy == policy && model.info?.complete == false)
            model.close()
            precondition(capture.reader.canPin && !f.calls.contains("LABEL-OPEN"))
            capture.reader.close()
        }
    }
    @MainActor private static func canceledInitialDiscoveryRejectsLatePage() async throws {
        let fixture = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: fixture.transport)
        fixture.blockNext()
        let opening = Task { try await model.open(root: "/repo", accessLease: nil) }
        await wait("first page never entered discovery") { fixture.entered.wait(timeout: .now()) == .success }
        opening.cancel()
        precondition(fixture.calls.contains("cancel:40"), "Stop must signal the entered native cursor")
        precondition(model.busy && model.page == nil && !fixture.calls.contains("close:40"))
        fixture.resume.signal()
        await refuse("the canceled first page was accepted") { try await opening.value }
        await wait("canceled cursor did not retire") { fixture.calls.contains("close:40") }
        precondition(model.closed && !model.busy && model.info == nil && model.page == nil)
        precondition(!fixture.calls.contains("info:40"), "lost-reply recovery revived a canceled open")
    }
    @MainActor private static func savedReadingPlaceUsesRediscoveredBytes() async throws {
        let fixture = ProjectBrowserFixture(emptyFirst: true)
        let catalog = AtlasProjectBrowserModel(transport: fixture.transport)
        try await catalog.open(root: "/repo", accessLease: nil)
        let (file, page) = try await catalog.locateSavedFile(fixture.raw(2))
        precondition(page.id == 2 && file.rawPath == [255, 46, 114, 115] && !catalog.busy)
        let source = try await catalog.openFile(file, from: page, readerTransport: fixture.readerTransport)
        catalog.close()
        await refuse("changed content authorized a persisted offset") {
            try await source.reader.restoreReadingPlace(digest: String(repeating: "0", count: 64), offset: 3)
        }
        precondition(source.reader.page?.start == 0)
        try await source.reader.restoreReadingPlace(digest: fixture.digest, offset: 3)
        precondition(source.reader.page?.start == 3 && source.reader.page?.text == "tured\n")
        precondition(!fixture.calls.contains("LABEL-OPEN"))
        source.reader.close()

        let emptyFixture = ProjectBrowserFixture(emptyFirst: true, completeFirst: true)
        let empty = AtlasProjectBrowserModel(transport: emptyFixture.transport)
        try await empty.open(root: "/repo", accessLease: nil)
        await refuse("missing path reopened from its old label") { _ = try await empty.locateSavedFile(file.rawPath) }
        precondition(!emptyFixture.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        empty.close()

        let changed = ProjectBrowserFixture(emptyFirst: true)
        let replacement = AtlasProjectBrowserModel(transport: changed.transport)
        try await replacement.open(root: "/repo", accessLease: nil)
        let raw = changed.raw(2)
        do {
            _ = try await replacement.openSavedFile(raw,
                destination: .verifiedPage(digest: String(repeating: "0", count: 64), offset: 3),
                readerTransport: changed.readerTransport)
            preconditionFailure("different captured bytes accepted an old saved page")
        } catch AtlasReaderError.engine("SAVED_READER_CHANGED") {}
        let current = try await replacement.openSavedFile(raw, destination: .currentVersion, readerTransport: changed.readerTransport)
        precondition(current.file.rawPath == raw && current.reader.page?.start == 0
            && current.reader.page?.text == "captured\n" && current.reader.retainedCaptureSHA256 == changed.digest)
        precondition(!changed.calls.contains("LABEL-OPEN") && !changed.calls.contains(where: { $0.hasSuffix(":3") && $0.hasPrefix("reader-window-offset:") }))
        current.reader.close()
        replacement.close()

        let nested = ProjectBrowserDirectoryFixture()
        let scoped = AtlasProjectBrowserModel(transport: nested.transport)
        let nestedPath = nested.base.raw(1)
        let parent = try AtlasDirectoryFocus.containingFile(rawPath: nestedPath)
        try await scoped.open(root: "/repo", accessLease: nil, discoveryPolicy: .repositoryRules, directory: parent)
        let (nestedFile, nestedPage) = try await scoped.locateSavedFile(nestedPath)
        precondition(nestedFile.rawPath == nestedPath && nestedPage.info.scope.directory == parent)
        await refuse("a folder-scoped restore admitted a file outside its parent") {
            _ = try await scoped.locateSavedFile(file.rawPath)
        }
        scoped.close()
    }

    @MainActor private static func emptyPagesLostRepliesPauseAndEviction() async throws {
        let failed = ProjectBrowserFixture(), recovered = AtlasProjectBrowserModel(transport: failed.transport)
        failed.corrupt("open-recovery-lost")
        await refuse("an unverifiable initial page was accepted") { try await recovered.open(root: "/repo", accessLease: nil) }
        precondition(recovered.info == nil && recovered.page == nil)
        recovered.reload(); await wait("manual initial-page recovery did not finish") { !recovered.busy }
        precondition(recovered.currentPage && recovered.canContinue && failed.calls.filter { $0 == "open:40" }.count == 1)
        recovered.close()
        let f = ProjectBrowserFixture(emptyFirst: true), model = AtlasProjectBrowserModel(transport: f.transport)
        f.corrupt("open-lost"); try await model.open(root: "/repo", accessLease: nil)
        precondition(model.page?.files.isEmpty == true && model.canContinue)
        precondition(f.calls.filter { $0 == "open:40" }.count == 1 && f.calls.contains("page:40:1"))
        f.corrupt("advance-lost"); model.advance()
        await wait("lost consumed page did not recover") { !model.busy }
        precondition(model.page?.id == 2 && model.info?.discovered == 1)
        precondition(f.calls.filter { $0 == "advance:40:1" }.count == 1 && f.calls.contains("page:40:2"))
        let old = model.page!
        f.blockNext(); model.advance()
        await wait("advance did not enter") { f.entered.wait(timeout: .now()) == .success }
        model.stop(); precondition(model.busy)
        f.resume.signal(); await wait("paused advance did not drain/reconcile") { !model.busy }
        precondition(model.info?.paused == true && model.page?.id == 3 && model.canContinue)
        for _ in 0..<3 { model.advance(); await wait("discovery did not continue") { !model.busy } }
        precondition(model.page?.id == 6 && model.info?.firstRetained == 3 && model.page?.files.count == 1)
        await refuse("an evicted row authorized a capture") { _ = try await model.openFile(old.files[0], from: old, readerTransport: f.readerTransport) }
        precondition(!f.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.load(page: 3); await wait("retained page replay did not finish") { !model.busy }
        precondition(model.page?.id == 3 && model.info?.latest == 6)
        model.close()
    }
    @MainActor private static func workspaceTransferKeepsCapturedIdentityAndProjectGrant() async throws {
        final class Grant { }
        let grant = Grant(), replacedGrant = Grant()
        let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        let root = "/é", equivalent = "/e\u{301}"
        precondition(root == equivalent && !root.utf8.elementsEqual(equivalent.utf8))
        try await model.open(root: root, accessLease: grant)
        model.advance()
        await wait("raw file page did not arrive") { !model.busy }
        let page = model.page!, file = page.files[0]
        precondition(String(bytes: file.rawPath, encoding: .utf8) == nil)
        let captured = try await model.openFile(file, from: page, readerTransport: f.readerTransport)
        let identity = captured.reader.page!.identity, acceptedCalls = f.calls
        precondition(captured.canTransfer(from: model, root: root, accessIdentity: ObjectIdentifier(grant)))
        precondition(!captured.canTransfer(from: model, root: equivalent, accessIdentity: ObjectIdentifier(grant)))
        precondition(!captured.canTransfer(from: model, root: root, accessIdentity: ObjectIdentifier(replacedGrant)))
        precondition(!captured.canTransfer(from: model, root: root, accessIdentity: nil))
        for (owner, digest) in [(captured.catalogOwner + 1, captured.captureSHA256),
            (captured.catalogOwner, String(repeating: "0", count: 64))] {
            let forged = AtlasProjectBrowserCapture(file: file, reader: captured.reader,
                catalogOwner: owner, pageID: captured.pageID, captureSHA256: digest)
            precondition(!forged.canTransfer(from: model, root: root, accessIdentity: ObjectIdentifier(grant)))
        }
        precondition(f.calls == acceptedCalls && captured.reader.page?.identity.matches(identity) == true,
            "transfer admission must neither reread a file nor modify the retained reader")
        for _ in 0..<4 {
            model.advance()
            await wait("discovery did not advance") { !model.busy }
        }
        precondition(model.info?.retains(page.id) == false)
        precondition(captured.canTransfer(from: model, root: root, accessIdentity: ObjectIdentifier(grant)),
            "evicting metadata does not invalidate an independently retained capture")
        model.close()
        precondition(!captured.canTransfer(from: model, root: root, accessIdentity: ObjectIdentifier(grant)))
        precondition(captured.reader.canPin && captured.reader.page?.identity.matches(identity) == true)
        captured.reader.close()
    }
    @MainActor private static func exactRawFileCaptureAndForgedReceipts() async throws {
        let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        try await model.open(root: "/repo", accessLease: nil); model.advance()
        await wait("raw filename page did not arrive") { !model.busy }
        let page = model.page!, file = page.files[0]
        precondition(String(bytes: file.rawPath, encoding: .utf8) == nil)
        let capture = try await model.openFile(file, from: page, readerTransport: f.readerTransport)
        precondition(capture.reader.page?.identity.pathBytes == file.rawPath && capture.reader.page?.text == "captured\n")
        precondition(capture.reader.page?.identity.capturedBytes == 9 && file.observedBytes == 4096)
        model.close(); precondition(capture.reader.canPin && !capture.reader.canRefresh)
        capture.reader.offsetInput = "4"; capture.reader.goToByte()
        await wait("captured reader stopped working after project close") { !capture.reader.busy }
        precondition(capture.reader.page?.text == "ured\n" && !f.calls.contains("LABEL-OPEN"))
        capture.reader.close()
        for fault in ["page", "file", "path", "observation", "reader-path", "reader-generation", "lost"] {
            let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
            try await model.open(root: "/repo", accessLease: nil)
            let page = model.page!; f.corrupt(fault)
            await refuse("corrupt file capture was published: \(fault)") {
                _ = try await model.openFile(page.files[0], from: page, readerTransport: f.readerTransport)
            }
            await wait("corrupt reader did not retire") { f.calls.contains("reader-close:100") }
            precondition(f.calls.filter { $0 == "capture:40:1:1" }.count == 1 && !f.calls.contains("LABEL-OPEN"))
            model.close()
        }
    }
    @MainActor private static func closeDrainsGrantAndLateCapture() async throws {
        final class Grant { }
        let f = ProjectBrowserFixture(), model = AtlasProjectBrowserModel(transport: f.transport)
        var grant: Grant? = Grant(); weak var observed = grant
        try await model.open(root: "/repo", accessLease: grant); grant = nil
        let page = model.page!; f.blockNext()
        let pending = Task { try await model.openFile(page.files[0], from: page, readerTransport: f.readerTransport) }
        await wait("capture did not enter") { f.entered.wait(timeout: .now()) == .success }
        model.close(); precondition(observed != nil && !f.calls.contains("close:40"))
        f.resume.signal()
        await refuse("closed project published a late reader") { _ = try await pending.value }
        await wait("closed project/capture failed to retire") { f.calls.contains("close:40") && f.calls.contains("reader-close:100") && observed == nil }
        precondition(model.info == nil && model.page == nil && !f.calls.contains("LABEL-OPEN"))
    }

    @MainActor private static func observedRangeAdmissionUsesCurrentRawRowsAndGrant() async throws {
        final class Grant { }
        let f = ProjectBrowserFixture(observedBytes: (1 << 33) + 32)
        let model = AtlasProjectBrowserModel(transport: f.transport), grant = Grant(), project = UUID()
        let root = "/r\u{e9}po"
        try await model.open(root: root, accessLease: grant)
        model.advance(); await wait("raw range row did not arrive") { !model.busy }
        let page = model.page!, file = page.files[0], before = f.calls
        let source = try model.observedSource(file, from: page, root: root, project: project,
            browserOwner: page.info.owner, accessLease: grant)
        precondition(source.input.relativePath == [255, 46, 114, 115]
            && source.input.absolutePath == Array(root.utf8) + [47, 255, 46, 114, 115]
            && source.identity.project == project && source.identity.grant == ObjectIdentifier(grant)
            && source.currentMatch == nil && file.observedBytes > UInt64(UInt32.max))
        precondition(f.calls == before, "Admitting a large row must not create a reader, capture source or rediscover files")

        func row(_ fields: [String: Any]) throws -> AtlasProjectBrowserFile {
            try JSONDecoder().decode(AtlasProjectBrowserFile.self, from: Data(f.json(fields).utf8))
        }
        var changedDisplay = f.row(2), label = f.path(f.raw(2))
        label["display"] = "/outside/never-open-this-label"; changedDisplay["path"] = label
        let relabeled = try model.observedSource(row(changedDisplay), from: page, root: root,
            project: project, browserOwner: page.info.owner, accessLease: grant)
        precondition(relabeled.input == source.input, "Display labels cannot replace a retained row's raw filename")
        for (key, value) in [("file_id", "99" as Any), ("observed_bytes", "0" as Any),
            ("path", f.path(Array("other.rs".utf8)) as Any)] {
            var forged = f.row(2); forged[key] = value
            reject("Changed row identity acquired current-source authority") {
                _ = try model.observedSource(row(forged), from: page, root: root,
                    project: project, browserOwner: page.info.owner, accessLease: grant)
            }
        }
        for differentRoot in ["/other", "/re\u{301}po"] {
            reject("Different raw root acquired current-source authority") {
                _ = try model.observedSource(file, from: page, root: differentRoot,
                    project: project, browserOwner: page.info.owner, accessLease: grant)
            }
        }
        let differentGrants: [AnyObject?] = [Grant(), nil]
        for differentGrant in differentGrants {
            reject("Replaced or absent grant acquired current-source authority") {
                _ = try model.observedSource(file, from: page, root: root,
                    project: project, browserOwner: page.info.owner, accessLease: differentGrant)
            }
        }
        reject("Different catalog owner acquired current-source authority") {
            _ = try model.observedSource(file, from: page, root: root,
                project: project, browserOwner: page.info.owner + 1, accessLease: grant)
        }
        let foreign = try AtlasProjectBrowserPage.decode(f.json(f.page(2, owner: 99, latest: 2)), owner: 99)
        reject("Foreign page acquired current-source authority") {
            _ = try model.observedSource(file, from: foreign, root: root,
                project: project, browserOwner: page.info.owner, accessLease: grant)
        }
        f.blockNext(); model.advance()
        await wait("Discovery did not enter before range admission") { f.entered.wait(timeout: .now()) == .success }
        reject("Busy page admitted a second source action") {
            _ = try model.observedSource(file, from: page, root: root,
                project: project, browserOwner: page.info.owner, accessLease: grant)
        }
        f.resume.signal(); await wait("Discovery failed to drain") { !model.busy }
        reject("A row from the previously displayed page remained actionable") {
            _ = try model.observedSource(file, from: page, root: root,
                project: project, browserOwner: page.info.owner, accessLease: grant)
        }
        model.load(page: page.id); await wait("Retained raw page failed to reload") { !model.busy }
        let reloaded = try model.observedSource(file, from: page, root: root, project: project,
            browserOwner: page.info.owner, accessLease: grant)
        precondition(reloaded.input == source.input)
        model.close()
        reject("Closed browser retained current-source authority") {
            _ = try model.observedSource(file, from: page, root: root,
                project: project, browserOwner: page.info.owner, accessLease: grant)
        }
        precondition(!f.calls.contains(where: { $0.hasPrefix("capture:") }) && !f.calls.contains("LABEL-OPEN"))
    }

    @MainActor private static func projectFileOpeningChoosesAuthorizedReader() async throws {
        let large = ProjectBrowserFixture(observedBytes: AtlasReaderLimits.captureBytes + 1)
        let browser = AtlasProjectBrowserModel(transport: large.transport)
        try await browser.open(root: "/repo", accessLease: nil)
        let page = browser.page!, file = page.files[0]
        let opened = try await browser.openForReading(file, from: page, allowRanges: true,
            readerTransport: large.readerTransport)
        guard case .readRanges(let current) = opened else { preconditionFailure("Large row tried to allocate a full capture") }
        precondition(current.matches(file) && !large.calls.contains(where: { $0.hasPrefix("capture:") }))
        guard case .captured(let previous) = try await browser.openForReading(file, from: page,
            allowRanges: false, readerTransport: large.readerTransport) else {
            preconditionFailure("Explicit capture was silently replaced with live observations")
        }
        let identity = previous.reader.page!.identity
        browser.close()
        do {
            _ = try await browser.openForReading(file, from: page, allowRanges: true, readerTransport: large.readerTransport)
            preconditionFailure("A stale large row could open a range reader")
        } catch AtlasProjectBrowserError.stale {}
        precondition(previous.reader.page?.identity.matches(identity) == true)
        previous.reader.close()

        let small = ProjectBrowserFixture(observedBytes: AtlasReaderLimits.captureBytes)
        let model = AtlasProjectBrowserModel(transport: small.transport)
        try await model.open(root: "/repo", accessLease: nil)
        let smallPage = model.page!, row = smallPage.files[0]
        guard case .captured(let exact) = try await model.openForReading(row, from: smallPage,
            allowRanges: true, readerTransport: small.readerTransport) else {
            preconditionFailure("The inclusive capture limit lost the complete reader")
        }
        small.corrupt("capture-limit")
        guard case .readRanges(let grown) = try await model.openForReading(row, from: smallPage,
            allowRanges: true, readerTransport: small.readerTransport), grown.matches(row) else {
            preconditionFailure("A file that grew after discovery did not reach the range reader")
        }
        small.corrupt("capture-limit")
        do {
            _ = try await model.openForReading(row, from: smallPage, allowRanges: false, readerTransport: small.readerTransport)
            preconditionFailure("A host without range access cannot change capture semantics")
        } catch AtlasProjectBrowserError.engine("CLI_INPUT_LIMIT") {}
        small.corrupt("path")
        do {
            _ = try await model.openForReading(row, from: smallPage, allowRanges: true, readerTransport: small.readerTransport)
            preconditionFailure("A wrong source receipt fell through to a live file")
        } catch AtlasProjectBrowserError.invalidResponse {}
        precondition(exact.reader.page?.identity.capturedBytes == 9)
        exact.reader.close(); model.close()
    }

    @MainActor private static func captureLimitOffersIndependentCurrentRanges() async throws {
        // Old metadata does not authorize weakening a complete capture. A file
        // can shrink below the cap or grow beyond it after the discovery page.
        let f = ProjectBrowserFixture(observedBytes: (1 << 33) + 32)
        let model = AtlasProjectBrowserModel(transport: f.transport), project = UUID()
        try await model.open(root: "/repo", accessLease: nil)
        let page = model.page!, file = page.files[0]
        let capture = try await model.openFile(file, from: page, readerTransport: f.readerTransport)
        let exact = capture.reader.page!
        precondition(exact.identity.capturedBytes == 9 && file.observedBytes > AtlasReaderLimits.captureBytes,
            "Observed metadata size must not refuse a now-small complete capture")
        f.corrupt("capture-limit")
        do {
            _ = try await model.openFile(file, from: page, readerTransport: f.readerTransport)
            preconditionFailure("An oversized file became a partial complete capture")
        } catch let error as AtlasProjectBrowserError {
            guard case .engine("CLI_INPUT_LIMIT") = error else { throw error }
            precondition(error.captureMessage.contains("Read ranges") && error.captureMessage.contains("32 MiB"))
        }
        precondition(model.currentPage && model.canOperate && capture.reader.page?.identity.matches(exact.identity) == true)
        let probe = ObservedReaderProbe()
        let presentation = AtlasObservedReaderPresentation(source: try model.observedSource(file, from: page,
            root: "/repo", project: project, browserOwner: page.info.owner, accessLease: nil), transport: probe.transport)
        presentation.model.pageBytes = 4
        precondition(probe.createCount == 0, "Choosing ranges constructs no source owner on the interaction callback")
        presentation.start()
        await wait("Large-file ranges failed to open after capture refusal") { !presentation.model.busy && presentation.model.page != nil }
        precondition(presentation.model.page?.observation.observedLength == ObservedReaderFixture.length
            && presentation.model.page?.observation.wholeFileObserved == false
            && presentation.model.page?.visibleRange.count == 4
            && capture.reader.page?.text == exact.text && probe.openCount == 1)
        presentation.close()
        await wait("Independent range owner did not retire") { probe.closedCount == 1 }
        precondition(capture.reader.canPin && capture.reader.page?.identity.matches(exact.identity) == true)
        probe.failOpen()
        let failed = AtlasObservedReaderPresentation(source: try model.observedSource(file, from: page,
            root: "/repo", project: project, browserOwner: page.info.owner, accessLease: nil), transport: probe.transport)
        failed.model.pageBytes = 4; failed.start()
        await wait("Unavailable current source did not finish") { !failed.model.busy }
        precondition(failed.model.page == nil && capture.reader.page?.text == exact.text && model.canOperate,
            "A failed current-file open must preserve the previous complete capture and discovery page")
        failed.close()
        await wait("Failed observed candidate did not retire") { probe.closedCount == 2 }
        capture.reader.close(); model.close()
    }

    @MainActor private static func projectRangeRevocationDrainsWithoutClosingCaptures() async throws {
        let f = ProjectBrowserFixture(), probe = ObservedReaderProbe()
        let browser = AtlasProjectBrowserModel(transport: f.transport), project = UUID()
        var grant: ObservedReaderGrant? = ObservedReaderGrant(probe, "project-ranges")
        try await browser.open(root: "/repo", accessLease: grant)
        let page = browser.page!, file = page.files[0]
        let capture = try await browser.openFile(file, from: page, readerTransport: f.readerTransport)
        var presentation: AtlasObservedReaderPresentation? = AtlasObservedReaderPresentation(
            source: try browser.observedSource(file, from: page, root: "/repo", project: project,
                browserOwner: page.info.owner, accessLease: grant), transport: probe.transport)
        grant = nil
        let rangeReader = presentation!.model; rangeReader.pageBytes = 4
        presentation!.start()
        await wait("Project range reader failed to open") { !rangeReader.busy && rangeReader.page != nil }
        let gate = ObservedReaderGate(); probe.block(4, on: gate)
        rangeReader.observe(offset: 4)
        await wait("Project range worker did not enter") { gate.entered }
        // Match App's authority-change route: revoke the presentation before
        // releasing the sheet, without touching the independently kept capture.
        presentation!.close(); presentation!.start(); presentation = nil; browser.close()
        precondition(rangeReader.closed && probe.createCount == 1 && probe.closedCount == 0
            && !probe.hasReleased("project-ranges") && capture.reader.canPin)
        gate.release()
        await wait("Revoked observed worker did not drain") { probe.closedCount == 1 && f.calls.contains("close:40") }
        precondition(rangeReader.page == nil && !probe.hasReleased("project-ranges"),
            "Late observations stay revoked; the surviving capture still owns its native access lease")
        capture.reader.offsetInput = "4"; capture.reader.goToByte()
        await wait("Exact capture stopped reading after current-range revocation") { !capture.reader.busy }
        precondition(capture.reader.page?.text == "ured\n" && probe.openCount == 1 && probe.maximumActive == 1)
        capture.reader.close()
        await wait("Final captured grant did not drain") { probe.hasReleased("project-ranges") }
    }
    @MainActor private static func refreshKeepsAcceptedProjectUsableUntilPublication() async throws {
        let f = ProjectBrowserFixture(), old = AtlasProjectBrowserModel(transport: f.transport)
        try await old.open(root: "/repo", accessLease: nil)
        let page = old.page!, previousProject = UUID()
        let capture = try await old.openFile(page.files[0], from: page, readerTransport: f.readerTransport)
        let original = capture.reader.page!
        let refresh = AtlasProjectRefresh(transport: f.transport)
        var installed: AtlasProjectBrowserModel?, publishedProject: UUID?
        f.blockNext()
        let candidateProject = refresh.stage(root: "/repo", project: previousProject, accessLease: nil,
            accepted: { candidate in
                precondition(!old.closed && old.currentPage && candidate.previousProject == previousProject)
                precondition(candidate.project == candidate.opening.projectID && candidate.opening.canBrowse
                    && candidate.opening.canPrepare && !candidate.opening.hasAtlas)
                precondition(candidate.root.utf8.elementsEqual(old.root.utf8) && candidate.accessIdentity == nil)
                installed = candidate.browser; publishedProject = candidate.project
                old.close()
                return true
            }, failed: { _ in preconditionFailure("successful refresh reported failure") })!
        await wait("refresh did not enter its private discovery") { f.entered.wait(timeout: .now()) == .success }
        precondition(refresh.isRefreshing && installed == nil && old.canOperate && old.currentPage)
        precondition(!f.calls.contains("close:40") && !f.calls.contains("reader-close:100"))
        precondition(refresh.stage(root: "/repo", project: previousProject, accessLease: nil,
            accepted: { _ in preconditionFailure("a second candidate was admitted") }, failed: { _ in }) == nil)
        // The accepted browser has its own queue: user browsing remains live
        // even while the replacement's foreign call is blocked.
        old.advance(); await wait("accepted project stopped browsing during refresh") { !old.busy }
        precondition(old.page?.id == 2 && old.currentPage && installed == nil)
        f.resume.signal()
        await wait("refresh did not publish its qualified replacement") { !refresh.isRefreshing }
        let replacement = installed!
        precondition(old.closed && replacement.canContinue && publishedProject == candidateProject
            && candidateProject != previousProject && replacement.info?.owner == 41)
        precondition(capture.reader.page?.identity.matches(original.identity) == true
            && capture.reader.page?.originalHex == original.originalHex && capture.reader.canPin)
        capture.reader.offsetInput = "4"; capture.reader.goToByte()
        await wait("retained source stopped reading after refresh") { !capture.reader.busy }
        precondition(capture.reader.page?.text == "ured\n" && !f.calls.contains("LABEL-OPEN"))
        refresh.close()
        precondition(replacement.canOperate && !replacement.closed)
        capture.reader.close(); replacement.close()
    }
    @MainActor private static func refreshWaitsForAtlasPreparationAndDrainsCancellation() async throws {
        final class Grant { }
        enum Failure: Error { case preparation }
        for mode in ["accepted", "rejected", "failed", "canceled"] {
            let f = ProjectBrowserFixture(), old = AtlasProjectBrowserModel(transport: f.transport)
            try await old.open(root: "/repo", accessLease: nil)
            let oldPage = old.page!, refresh = AtlasProjectRefresh(transport: f.transport), project = UUID()
            var grant: Grant? = Grant(); weak var observed = grant
            var resume: CheckedContinuation<Void, Never>?
            var preparationToken: AtlasSearchCancellation?
            var publications = 0, failures: [UUID] = []
            var installed: AtlasProjectBrowserModel?
            let candidateProject = refresh.stage(root: "/repo", project: project, accessLease: grant,
                prepare: { cancellation in
                    preparationToken = cancellation
                    await withCheckedContinuation { resume = $0 }
                    if mode == "failed" { throw Failure.preparation }
                }, accepted: { candidate in
                    publications += 1
                    precondition(candidate.previousProject == project && old.canOperate && old.page?.id == oldPage.id)
                    guard mode == "accepted" else { return false }
                    installed = candidate.browser
                    return true
                }, failed: { failures.append($0) })!
            grant = nil
            await wait("refresh did not enter atlas preparation") { resume != nil }
            precondition(refresh.isRefreshing && publications == 0 && failures.isEmpty && observed != nil)
            precondition(old.currentPage && old.canOperate && old.page?.id == oldPage.id,
                "the first candidate page cannot replace the project before its atlas is admitted")
            if mode == "canceled" {
                refresh.cancel(); refresh.cancel()
                precondition(preparationToken?.isCanceled == true && observed != nil && refresh.isRefreshing)
                precondition(failures == [candidateProject] && old.canOperate)
                precondition(refresh.stage(root: "/repo", project: project, accessLease: nil,
                    accepted: { _ in preconditionFailure("canceled preparation accumulated another worker") },
                    failed: { _ in }) == nil)
            }
            resume?.resume(); resume = nil
            await wait("atlas preparation did not drain") { !refresh.isRefreshing }
            if mode == "accepted" {
                precondition(publications == 1 && failures.isEmpty && installed?.canOperate == true && observed != nil)
            } else {
                await wait("refused atlas candidate or grant was retained") { observed == nil && f.calls.contains("close:41") }
                precondition(publications == (mode == "rejected" ? 1 : 0) && failures == [candidateProject])
            }
            precondition(old.canOperate && old.page?.id == oldPage.id && !f.calls.contains("close:40"))
            refresh.close(); installed?.close(); old.close()
        }
    }

    @MainActor private static func failedAndRejectedRefreshKeepTheAcceptedProject() async throws {
        for mode in ["failed", "rejected"] {
            let f = ProjectBrowserFixture(), old = AtlasProjectBrowserModel(transport: f.transport)
            try await old.open(root: "/repo", accessLease: nil)
            let page = old.page!, project = UUID(), refresh = AtlasProjectRefresh(transport: f.transport)
            var deliveries = 0, failures: [UUID] = []
            if mode == "failed" { f.corrupt("open-recovery-lost") }
            let candidateProject = refresh.stage(root: "/repo", project: project, accessLease: nil,
                accepted: { candidate in
                    deliveries += 1
                    precondition(candidate.browser.currentPage && old.canOperate && !old.closed)
                    return false // The host revoked the original project/root/grant.
                }, failed: { failures.append($0) })!
            await wait("failed/rejected candidate did not drain") { !refresh.isRefreshing }
            await wait("failed/rejected candidate was not retired") { f.calls.contains("close:41") }
            precondition(failures == [candidateProject] && deliveries == (mode == "failed" ? 0 : 1))
            precondition(old.currentPage && old.canOperate && old.page?.id == page.id
                && old.info?.owner == 40 && !f.calls.contains("close:40"))
            precondition(f.calls.filter { $0 == "open:41" }.count == 1
                && f.calls.filter { $0 == "close:41" }.count == 1)
            let capture = try await old.openFile(page.files[0], from: page, readerTransport: f.readerTransport)
            precondition(capture.reader.page?.text == "captured\n")
            refresh.close(); precondition(failures.count == 1)
            capture.reader.close(); old.close()
        }
    }
    @MainActor private static func canceledRefreshDrainsBeforeRetryAndRetainsItsGrant() async throws {
        final class Grant { }
        let f = ProjectBrowserFixture(), old = AtlasProjectBrowserModel(transport: f.transport)
        try await old.open(root: "/repo", accessLease: nil)
        let refresh = AtlasProjectRefresh(transport: f.transport), project = UUID()
        var grant: Grant? = Grant(); weak var observed = grant
        var failures: [UUID] = [], publications = 0
        f.blockNext()
        let candidateProject = refresh.stage(root: "/repo", project: project, accessLease: grant,
            accepted: { _ in publications += 1; return true }, failed: { failures.append($0) })!
        grant = nil
        await wait("cancel fixture did not enter discovery") { f.entered.wait(timeout: .now()) == .success }
        refresh.cancel(); refresh.cancel()
        precondition(failures == [candidateProject] && publications == 0 && old.canOperate)
        precondition(refresh.isRefreshing && observed != nil && !f.calls.contains("close:41"))
        precondition(refresh.stage(root: "/repo", project: project, accessLease: nil,
            accepted: { _ in preconditionFailure("retry accumulated behind canceled work") }, failed: { _ in }) == nil)
        f.resume.signal()
        await wait("canceled discovery/grant did not retire") {
            !refresh.isRefreshing && f.calls.contains("close:41") && observed == nil
        }
        precondition(publications == 0 && failures == [candidateProject] && old.currentPage)
        var installed: AtlasProjectBrowserModel?
        precondition(refresh.stage(root: "/repo", project: project, accessLease: nil,
            accepted: { installed = $0.browser; return true },
            failed: { _ in preconditionFailure("retry failed") }) != nil)
        await wait("refresh slot did not reopen after cancellation drained") { !refresh.isRefreshing }
        precondition(installed?.info?.owner == 42 && installed?.canOperate == true && old.canOperate)
        precondition(f.calls.filter { $0 == "close:41" }.count == 1)
        installed?.close(); old.close()
    }
    @MainActor private static func refreshPreservesPartialAndEmptyCoverage() async throws {
        for complete in [false, true] {
            let f = ProjectBrowserFixture(emptyFirst: true, completeFirst: complete)
            let refresh = AtlasProjectRefresh(transport: f.transport), generation = UUID()
            var changes = AtlasProjectChangeState(), installed: AtlasProjectBrowserModel?
            changes.bind(generation)
            changes.receive(AtlasProjectChangeDelivery(generation: generation, monitoring: true, hints: .contentsChanged))
            let candidateProject = refresh.stage(root: "/repo", project: UUID(), accessLease: nil,
                accepted: { candidate in
                    let info = candidate.browser.info!
                    precondition(candidate.browser.page?.files.isEmpty == true && candidate.opening.canBrowse)
                    precondition(info.complete == complete && info.more == !complete)
                    changes.reportDiscovery(project: candidate.project, complete: info.complete,
                        more: info.more, omissions: info.omissionCount, pendingChanges: false)
                    installed = candidate.browser
                    return true
                }, failed: { changes.cancelDiscovery(project: $0) })!
            changes.beginDiscovery(project: candidateProject)
            await wait("empty first page failed refresh admission") { !refresh.isRefreshing }
            precondition(installed?.currentPage == true && changes.hints.isEmpty == complete)
            precondition(installed?.canContinue == !complete)
            precondition(refresh.notice.contains("discovery remains incomplete") == !complete)
            installed?.close()
        }
    }
    /// The Project Files sheet uses this route after the old discovery owner
    /// retires. A coincidentally equal page/file number must not authorize a
    /// link; only a successful current-source proof can open a new target.
    @MainActor private static func refreshedCatalogVerifiesLinksWithoutReplacingTheReader() async throws {
        for changedSource in [false, true] {
            let f = ProjectBrowserFixture(), old = AtlasProjectBrowserModel(transport: f.transport)
            try await old.open(root: "/repo", accessLease: nil)
            let page = old.page!
            let origin = try await old.openFile(page.files[0], from: page,
                readerTransport: f.readerTransport, document: f.documentTransport)
            let local = await prepareLink(origin.reader)
            origin.reader.offsetInput = "4"; origin.reader.goToByte()
            await wait("retained reader did not navigate before refresh") { !origin.reader.busy }
            origin.reader.fileQuery = "ured"
            let original = origin.reader.page!, source = origin.reader.source
            let navigation = origin.reader.navigation, preview = origin.reader.documentPreview.page?.id
            precondition(original.start == 4 && origin.reader.canGoBack)
            let refresh = AtlasProjectRefresh(transport: f.transport)
            var installed: AtlasProjectBrowserModel?
            precondition(refresh.stage(root: "/repo", project: UUID(), accessLease: nil,
                accepted: { candidate in
                    installed = candidate.browser
                    old.close()
                    return true
                }, failed: { _ in preconditionFailure("retained-reader refresh failed") }) != nil)
            await wait("replacement catalog was not installed") { !refresh.isRefreshing }
            let replacement = installed!
            precondition(replacement.info?.owner == 41 && replacement.page?.id == page.id
                && replacement.page?.files.first?.id == origin.file.id)
            let allocations = f.calls.filter { $0.hasPrefix("reader-create:") }.count
            await refuse("an old catalog receipt authorized a refreshed catalog link") {
                _ = try await replacement.openDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            precondition(f.calls.filter { $0.hasPrefix("reader-create:") }.count == allocations)
            if changedSource {
                f.corrupt("verify-origin-changed")
                await refuse("changed live bytes authorized the retained document's old link") {
                    _ = try await replacement.openRetainedDocumentLink(local, from: origin,
                        readerTransport: f.readerTransport, document: f.documentTransport)
                }
                await wait("rejected refreshed-link reader did not retire") { f.calls.contains("reader-close:101") }
                precondition(replacement.notice.contains("differs from the retained capture"))
            } else {
                let target = try await replacement.openRetainedDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
                precondition(target.catalogOwner == 41 && target.reader.page?.identity.owner == 101)
                precondition(target.file.rawPath == f.raw(3) && target.pageID == 0)
                target.reader.close()
            }
            precondition(f.calls.contains("verify:41:100:101:1:1"))
            precondition(origin.reader.page?.identity.matches(original.identity) == true
                && origin.reader.page?.originalHex == original.originalHex && origin.reader.page?.start == 4)
            precondition(origin.reader.source === source && origin.reader.navigation == navigation
                && origin.reader.fileQuery == "ured" && origin.reader.canGoBack)
            precondition(origin.reader.documentPreview.page?.id == preview && origin.reader.documentPreview.allows(local))
            precondition(!f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))
            origin.reader.back()
            await wait("retained navigation history stopped working after refresh") { !origin.reader.busy }
            precondition(origin.reader.page?.start == 0 && origin.reader.canGoForward)
            origin.reader.close(); replacement.close()
        }
    }
    @MainActor private static func refreshRejectsInvalidRootsAndCancelBeforeEntry() async {
        let f = ProjectBrowserFixture(), refresh = AtlasProjectRefresh(transport: f.transport)
        for root in ["relative", "/bad\0root", "/" + String(repeating: "a", count: 16_384)] {
            precondition(refresh.stage(root: root, project: UUID(), accessLease: nil,
                accepted: { _ in preconditionFailure("invalid root was opened") },
                failed: { _ in preconditionFailure("invalid root created an attempt") }) == nil)
        }
        var failures: [UUID] = []
        let project = refresh.stage(root: "/repo", project: UUID(), accessLease: nil,
            accepted: { _ in preconditionFailure("canceled pre-entry refresh was published") },
            failed: { failures.append($0) })!
        refresh.close()
        precondition(refresh.isRefreshing && failures == [project])
        await wait("pre-entry cancel did not release its slot") { !refresh.isRefreshing }
        precondition(f.calls.isEmpty && failures == [project])
    }

    /// A real refresh coordinator and retained reader, with only foreign
    /// discovery/source calls and the debounce delay injected. New hints and
    /// protected current-project workflows are rechecked after entered work.
    @MainActor private static func liveRefreshUsesTheRealTransactionAndPreservesReaders() async throws {
        for race in ["none", "newer-event", "workflow", "pause"] {
            let f = ProjectBrowserFixture(), old = AtlasProjectBrowserModel(transport: f.transport)
            try await old.open(root: "/repo", accessLease: nil)
            let capture = try await old.openFile(old.page!.files[0], from: old.page!, readerTransport: f.readerTransport)
            let original = capture.reader.page!
            let driver = ProjectRefreshChangeDriver(), changes = AtlasProjectChanges(makeDriver: { driver })
            let live = AtlasProjectLiveRefresh(wait: {}), refresh = AtlasProjectRefresh(transport: f.transport)
            let project = UUID()
            var enabled = true, protectedWorkflow = false, attempts = 0, failures = 0
            var installed: AtlasProjectBrowserModel?, entered: CheckedContinuation<Void, Never>?
            changes.bind(root: "/repo", accessLease: nil)
            driver.emit(.watching); driver.emit(.changed(.contentsChanged))
            await wait("watcher did not publish a dirty epoch") { changes.refreshTicket != nil && changes.allowsAutomaticRefresh }
            let initial = changes.refreshTicket!
            let input = AtlasProjectLiveRefreshInput(generation: changes.generation, change: initial.change,
                enabled: true, watching: true, canRefresh: true)
            live.update(input) { ticket in
                guard enabled, !protectedWorkflow, changes.acceptsAutomaticRefresh(ticket) else { return false }
                guard let candidate = refresh.stage(root: "/repo", project: project, accessLease: nil,
                    prepare: { _ in await withCheckedContinuation { entered = $0 } },
                    accepted: { candidate in
                        guard enabled, !protectedWorkflow, changes.acceptsAutomaticRefresh(ticket) else { return false }
                        installed = candidate.browser
                        let info = candidate.browser.info!
                        changes.reportDiscovery(project: candidate.project, complete: info.complete,
                            more: info.more, omissions: info.omissionCount)
                        old.close()
                        return true
                    }, failed: { candidate in failures += 1; changes.cancelDiscovery(project: candidate) }) else { return false }
                attempts += 1
                changes.beginDiscovery(project: candidate)
                return true
            }
            await wait("automatic work did not enter the real refresh coordinator") { entered != nil }
            precondition(attempts == 1 && refresh.isRefreshing && !old.closed && installed == nil)
            precondition(capture.reader.page?.identity.matches(original.identity) == true)
            switch race {
            case "newer-event":
                driver.emit(.changed(.contentsChanged))
                await wait("newer dirty epoch was not delivered") { changes.refreshTicket != initial }
            case "workflow": protectedWorkflow = true
            case "pause": enabled = false; live.close(); refresh.cancel()
            default: break
            }
            entered!.resume(); entered = nil
            await wait("automatic refresh did not drain") { !refresh.isRefreshing }
            precondition(attempts == 1 && (installed != nil) == (race == "none"))
            precondition(failures == (race == "none" ? 0 : 1))
            precondition(old.closed == (race == "none"))
            precondition(capture.reader.page?.identity.matches(original.identity) == true
                && capture.reader.page?.originalHex == original.originalHex && capture.reader.canPin,
                "Automatic refresh replaced or retired an independent exact source reader")
            capture.reader.offsetInput = "4"; capture.reader.goToByte()
            await wait("retained source navigation failed after automatic refresh") { !capture.reader.busy }
            precondition(capture.reader.page?.text == "ured\n")
            if race == "none" {
                precondition(changes.refreshTicket == initial && installed?.canContinue == true,
                    "A partial first page cannot acknowledge the filesystem hint")
                live.update(input) { _ in preconditionFailure("Partial coverage triggered a repeated automatic scan") }
                for _ in 0..<10 { await Task.yield() }
                precondition(attempts == 1)
            }
            live.close(); refresh.close(); changes.close()
            capture.reader.close(); installed?.close(); old.close()
        }
    }
    @MainActor private static func prepareLink(_ reader: AtlasPagedReaderModel) async -> AtlasReaderDocumentLinkTarget {
        let preview = reader.documentPreview
        preview.prepare()
        await wait("logical document preparation did not finish") { !preview.busy }
        precondition(preview.canNavigate && preview.page?.lines.count == 1)
        preview.prepareLinks()
        await wait("captured link preparation did not finish") { !preview.busy }
        let target = preview.links!.target(id: 1)!
        precondition(preview.allows(target) && target.link.kind == .local)
        return target
    }
    @MainActor private static func linkEnvironment(_ f: ProjectBrowserFixture, retainTarget: Bool = true)
        async throws -> (AtlasProjectBrowserModel, AtlasProjectBrowserCapture, AtlasReaderDocumentLinkTarget) {
        let model = AtlasProjectBrowserModel(transport: f.transport)
        try await model.open(root: "/repo", accessLease: nil)
        let page = model.page!
        let origin = try await model.openFile(page.files[0], from: page,
            readerTransport: f.readerTransport, document: f.documentTransport)
        if retainTarget {
            for _ in 0..<2 { model.advance(); await wait("target metadata was not observed") { !model.busy } }
            precondition(model.info?.latest == 3 && model.info?.retains(origin.pageID) == true)
        }
        return (model, origin, await prepareLink(origin.reader))
    }
    @MainActor private static func capturedDocumentLinkOpensIndependentChain() async throws {
        let f = ProjectBrowserFixture()
        let (model, origin, local) = try await linkEnvironment(f)
        let original = origin.reader.page!, previewID = origin.reader.documentPreview.page!.id
        let sourceReads = f.calls.filter { $0 == "reader-window:100" }.count
        var forwarded: AtlasReaderDocumentLinkTarget?
        origin.reader.documentPreview.openLink(local, openLocal: { target in
            precondition(!origin.reader.documentPreview.busy)
            // Dismissing the source preview after activation drains must leave
            // the accepted captured link available to the project callback.
            origin.reader.documentPreview.cancel(silent: true)
            precondition(origin.reader.documentPreview.allows(target))
            forwarded = target
        })
        await wait("local activation did not reach its explicit project callback") { forwarded != nil }
        precondition(forwarded == local && f.calls.contains("document-link:100:1"))
        let target = try await model.openRetainedDocumentLink(forwarded!, from: origin,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(target.catalogOwner == origin.catalogOwner && target.pageID == 3 && target.file.id == 3)
        precondition(target.file.rawPath == f.raw(3) && target.file.observedBytes == 4096)
        precondition(target.reader.page?.identity.capturedBytes == 9 && target.captureSHA256 == f.digest)
        precondition(target.unappliedFragment == "#details" && target.reader.page?.start == 0)
        precondition(target.fragment.status == .unsupported && target.fragment.slug == "details"
            && target.fragment.targetRange == nil && target.fragment.initialOriginalOffset == 0)
        precondition(target.reader.page?.identity.owner == 101 && target.reader.page?.text == "captured\n")
        precondition(origin.reader.page?.identity.matches(original.identity) == true
            && origin.reader.page?.originalHex == original.originalHex && origin.reader.page?.start == original.start)
        precondition(origin.reader.documentPreview.page?.id == previewID && origin.reader.documentPreview.allows(local))
        precondition(f.calls.filter { $0 == "reader-window:100" }.count == sourceReads)
        precondition(!f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))

        let back = await prepareLink(target.reader)
        let second = try await model.openDocumentLink(back, from: target,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(second.catalogOwner == origin.catalogOwner && second.pageID == 1 && second.file.id == origin.file.id)
        precondition(second.reader.page?.identity.pathBytes == origin.file.rawPath
            && second.reader.page?.identity.owner == 102 && second.unappliedFragment.isEmpty)
        precondition(f.calls.contains("link:40:101:102:3:3:1:1"))
        // Closing independent targets is the return path; no original filename
        // is reopened and the origin's capture/preview position remains exact.
        second.reader.close(); target.reader.close()
        await wait("independent targets did not retire") {
            f.calls.contains("reader-close:101") && f.calls.contains("reader-close:102")
        }
        precondition(origin.reader.canPin && origin.reader.page?.originalHex == original.originalHex)
        precondition(origin.reader.documentPreview.page?.id == previewID && !f.calls.contains("reader-close:100"))
        origin.reader.close(); model.close()
    }
    @MainActor private static func forgedDocumentLinkReceiptsAreRefused() async throws {
        for fault in ["link-catalog", "link-source-sha", "link-source-owner", "link-source-page", "link-source-file",
                      "link-source-authority", "link-authority-fields", "link-generation", "link-id", "link-destination", "link-target-page", "link-target-file",
                      "link-target-resolution", "link-target-resolution-mismatch", "link-target-zero-file",
                      "link-target-path", "link-reader-owner", "link-reader-path", "link-reader-generation",
                      "link-source-bytes", "link-observation", "link-fragment", "link-fragment-resolved",
                      "link-fragment-offset", "link-window", "link-lost"] {
            let f = ProjectBrowserFixture()
            let (model, origin, local) = try await linkEnvironment(f)
            let original = origin.reader.page!
            f.corrupt(fault)
            await refuse("forged local-link capture was published: \(fault)") {
                _ = try await model.openDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            await wait("rejected local-link candidate failed to retire: \(fault)") { f.calls.contains("reader-close:101") }
            precondition(f.calls.filter { $0 == "link:40:100:101:1:1:1:1" }.count == 1)
            precondition(origin.reader.page?.identity.matches(original.identity) == true
                && origin.reader.page?.originalHex == original.originalHex && origin.reader.documentPreview.allows(local))
            precondition(!model.busy && !model.closed && !f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))
            origin.reader.close(); model.close()
        }
    }
    @MainActor private static func unobservedLinkTargetOpensWithoutDiscovery() async throws {
        let f = ProjectBrowserFixture()
        let (model, origin, local) = try await linkEnvironment(f, retainTarget: false)
        let original = origin.reader.page!
        let target = try await model.openDocumentLink(local, from: origin,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(target.pageID == 0 && target.file.id == (UInt64(1) << 63))
        precondition(target.file.rawPath == f.raw(3) && target.file.observedBytes == UInt64(f.source.count))
        precondition(target.reader.page?.identity.owner == 101 && target.reader.page?.text == "captured\n")
        precondition(model.info?.latest == 1 && model.info?.discovered == 1 && model.page?.id == 1)
        precondition(!f.calls.contains(where: { $0.hasPrefix("advance:") }) && !f.calls.contains("LABEL-OPEN"))
        precondition(origin.reader.page?.identity.matches(original.identity) == true
            && origin.reader.page?.originalHex == original.originalHex && origin.reader.documentPreview.allows(local))

        let back = await prepareLink(target.reader)
        let returned = try await model.openDocumentLink(back, from: target,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(returned.pageID == 1 && returned.file.id == origin.file.id)
        precondition(returned.reader.page?.identity.owner == 102 && returned.file.rawPath == origin.file.rawPath)
        precondition(f.calls.contains("link:40:101:102:0:\(target.file.id):1:1"))
        returned.reader.close(); target.reader.close(); origin.reader.close(); model.close()
    }
    @MainActor private static func evictedOriginAndTargetKeepCapturedLinkAuthority() async throws {
        let f = ProjectBrowserFixture()
        let (model, origin, local) = try await linkEnvironment(f)
        let original = origin.reader.page!, previewID = origin.reader.documentPreview.page!.id
        for _ in 0..<4 { model.advance(); await wait("metadata eviction did not finish") { !model.busy } }
        precondition(model.info?.latest == 7 && model.info?.retains(origin.pageID) == false
            && model.info?.retains(3) == false)
        let discoveries = f.calls.filter { $0.hasPrefix("advance:") }.count
        let sourceReads = f.calls.filter { $0 == "reader-window:100" }.count
        let target = try await model.openDocumentLink(local, from: origin,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(target.pageID == 0 && target.file.id == (UInt64(1) << 63) && target.file.rawPath == f.raw(3))
        let back = await prepareLink(target.reader)
        let returned = try await model.openDocumentLink(back, from: target,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(returned.pageID == 0 && returned.file.id == target.file.id + 1
            && returned.file.rawPath == origin.file.rawPath)
        precondition(model.info?.latest == 7 && model.info?.discovered == 7
            && f.calls.filter { $0.hasPrefix("advance:") }.count == discoveries)
        precondition(origin.reader.page?.identity.matches(original.identity) == true
            && origin.reader.page?.originalHex == original.originalHex && origin.reader.page?.start == original.start)
        precondition(origin.reader.documentPreview.page?.id == previewID && origin.reader.documentPreview.allows(local))
        precondition(f.calls.filter { $0 == "reader-window:100" }.count == sourceReads
            && !f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))
        returned.reader.close(); target.reader.close(); origin.reader.close(); model.close()
    }
    @MainActor private static func forgedDirectLinkReceiptsAreRefused() async throws {
        for fault in ["link-source-authority", "link-authority-fields", "link-source-sha", "link-source-page", "link-source-file",
                      "link-target-page", "link-target-file", "link-target-zero-file", "link-target-observed-bytes",
                      "link-target-resolution", "link-target-resolution-mismatch", "link-target-path",
                      "link-reader-path", "link-source-bytes", "link-window", "link-lost"] {
            let f = ProjectBrowserFixture()
            let (model, origin, local) = try await linkEnvironment(f, retainTarget: false)
            let original = origin.reader.page!
            f.corrupt(fault)
            await refuse("forged direct-link capture was published: \(fault)") {
                _ = try await model.openDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            await wait("rejected direct-link candidate failed to retire: \(fault)") { f.calls.contains("reader-close:101") }
            precondition(model.info?.latest == 1 && model.info?.discovered == 1
                && !f.calls.contains(where: { $0.hasPrefix("advance:") }))
            precondition(origin.reader.page?.identity.matches(original.identity) == true
                && origin.reader.page?.originalHex == original.originalHex && origin.reader.documentPreview.allows(local))
            precondition(!f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))
            origin.reader.close(); model.close()
        }
    }
    @MainActor private static func verifiedLinkEnvironment(_ f: ProjectBrowserFixture)
        async throws -> (AtlasProjectBrowserModel, AtlasPagedReaderModel, AtlasReaderDocumentLinkTarget) {
        let (model, source, _) = try await linkEnvironment(f, retainTarget: false)
        let pinned = try await source.reader.fork()
        source.reader.close()
        await wait("original reader did not retire before independent verification") { f.calls.contains("reader-close:100") }
        precondition(pinned.page?.identity.owner == 101 && pinned.retainedCaptureSHA256 == f.digest)
        precondition(model.canOpenVerifiedDocumentLinks && f.calls.contains("reader-fork:100:101"))
        // A fork preserves the capture, not the catalog's private receipt.
        return (model, pinned, await prepareLink(pinned))
    }
    @MainActor private static func verifiedPinnedSourceOpensAndChainsWithoutDiscovery() async throws {
        let f = ProjectBrowserFixture()
        let (model, origin, local) = try await verifiedLinkEnvironment(f)
        let original = origin.page!, previewID = origin.documentPreview.page!.id
        let target = try await model.openVerifiedDocumentLink(local, from: origin,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(target.pageID == 0 && target.file.id == (UInt64(1) << 63) + 1)
        precondition(target.reader.page?.identity.owner == 102 && target.file.rawPath == f.raw(3))
        precondition(model.info?.latest == 1 && model.info?.discovered == 1
            && !f.calls.contains(where: { $0.hasPrefix("advance:") }))
        precondition(f.calls.contains("verify:40:101:102:1:1")
            && f.calls.filter { $0.hasPrefix("capture:") }.count == 1 && !f.calls.contains("LABEL-OPEN"))
        precondition(origin.page?.identity.matches(original.identity) == true
            && origin.page?.originalHex == original.originalHex && origin.page?.start == original.start)
        precondition(origin.documentPreview.page?.id == previewID && origin.documentPreview.allows(local)
            && origin.retainedCaptureSHA256 == f.digest && origin.canPin)
        precondition(!f.calls.contains("reader-close:101") && model.notice.contains("Verified this capture"))

        let back = await prepareLink(target.reader)
        let returned = try await model.openDocumentLink(back, from: target,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(returned.pageID == 1 && returned.file.id == 1
            && returned.reader.page?.identity.owner == 103 && returned.file.rawPath == original.identity.pathBytes)
        precondition(f.calls.filter { $0.hasPrefix("verify:") }.count == 1)
        returned.reader.close(); target.reader.close(); origin.close(); model.close()
    }
    @MainActor private static func changedVerifiedOriginKeepsRetainedReader() async throws {
        let f = ProjectBrowserFixture()
        let (model, origin, local) = try await verifiedLinkEnvironment(f)
        let original = origin.page!, previewID = origin.documentPreview.page!.id
        f.corrupt("verify-origin-changed")
        do {
            _ = try await model.openVerifiedDocumentLink(local, from: origin,
                readerTransport: f.readerTransport, document: f.documentTransport)
            preconditionFailure("a changed source authorized its old captured link")
        } catch {
            guard let error = error as? AtlasProjectBrowserError,
                  case .engine(let code) = error, code == "CATALOG_SESSION_ORIGIN_CAPTURE_CHANGED" else {
                preconditionFailure("changed source lost its qualified service error: \(error)")
            }
        }
        await wait("changed-origin candidate failed to retire") { f.calls.contains("reader-close:102") }
        precondition(model.notice.contains("differs from the retained capture") && model.notice.contains("remains readable"))
        precondition(!f.calls.contains(where: { $0.hasPrefix("link:") }) && !f.calls.contains("reader-close:101"))
        precondition(origin.page?.identity.matches(original.identity) == true
            && origin.page?.originalHex == original.originalHex && origin.documentPreview.page?.id == previewID)
        precondition(origin.documentPreview.allows(local) && origin.canPin && origin.retainedCaptureSHA256 == f.digest)
        origin.close(); model.close()
    }
    @MainActor private static func unqualifiedVerifiedLinksDoNotCreateCandidates() async throws {
        let f = ProjectBrowserFixture()
        let (model, origin, local) = try await verifiedLinkEnvironment(f)
        let allocations = f.calls.filter { $0.hasPrefix("reader-create:") }.count
        let foreign = ProjectBrowserFixture()
        await refuse("a different reader registry authorized source verification") {
            _ = try await model.openVerifiedDocumentLink(local, from: origin,
                readerTransport: foreign.readerTransport, document: foreign.documentTransport)
        }
        precondition(!foreign.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        origin.documentPreview.prepareLinks()
        await wait("link replacement did not finish before verification") { !origin.documentPreview.busy }
        precondition(!origin.documentPreview.allows(local))
        await refuse("stale captured link authorized source verification") {
            _ = try await model.openVerifiedDocumentLink(local, from: origin,
                readerTransport: f.readerTransport, document: f.documentTransport)
        }
        precondition(f.calls.filter { $0.hasPrefix("reader-create:") }.count == allocations
            && !f.calls.contains(where: { $0.hasPrefix("verify:") }))

        let transport = f.transport
        let unsupported = AtlasProjectBrowserModel(transport: .init(create: transport.create, run: transport.run,
            cancel: transport.cancel, close: transport.close, retirementFailed: transport.retirementFailed,
            readerDomain: transport.readerDomain))
        try await unsupported.open(root: "/repo", accessLease: nil)
        precondition(unsupported.canOperate && !unsupported.canOpenVerifiedDocumentLinks)
        let current = origin.documentPreview.links!.target(id: 1)!
        await refuse("a missing verification capability created a target") {
            _ = try await unsupported.openVerifiedDocumentLink(current, from: origin,
                readerTransport: f.readerTransport, document: f.documentTransport)
        }
        precondition(f.calls.filter { $0.hasPrefix("reader-create:") }.count == allocations)
        unsupported.close(); origin.close(); model.close()
    }
    @MainActor private static func forgedVerifiedLinkReceiptsAreRefused() async throws {
        for fault in ["verify-command", "verify-authority", "verify-page", "verify-file", "verify-digest",
                      "verify-bytes", "verify-calls", "verify-call-limit", "verify-fields",
                      "link-generation", "link-id", "link-destination", "link-reader-path", "link-window"] {
            let f = ProjectBrowserFixture()
            let (model, origin, local) = try await verifiedLinkEnvironment(f)
            let original = origin.page!
            f.corrupt(fault)
            await refuse("unqualified verified-link capture was published: \(fault)") {
                _ = try await model.openVerifiedDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            await wait("invalid verified-link candidate failed to retire: \(fault)") { f.calls.contains("reader-close:102") }
            precondition(origin.page?.identity.matches(original.identity) == true
                && origin.page?.originalHex == original.originalHex && origin.documentPreview.allows(local))
            precondition(!model.busy && !model.closed && !f.calls.contains("reader-close:101") && !f.calls.contains("LABEL-OPEN"))
            origin.close(); model.close()
        }
    }
    @MainActor private static func interruptedVerifiedLinksRetireOnlyCandidates() async throws {
        for interruption in ["cancel", "reflow", "project-close"] {
            let f = ProjectBrowserFixture()
            let (model, origin, local) = try await verifiedLinkEnvironment(f)
            let original = origin.page!
            f.blockNext()
            let pending = Task {
                try await model.openVerifiedDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            await wait("verified target did not enter") { f.entered.wait(timeout: .now()) == .success }
            precondition(f.calls.contains("verify:40:101:102:1:1") && !f.calls.contains("reader-close:102"))
            switch interruption {
            case "cancel": pending.cancel()
            case "reflow":
                origin.documentPreview.prepare()
                await wait("source reflow did not finish during verified target delivery") {
                    !origin.documentPreview.busy && origin.documentPreview.page?.inventory.generation == 2
                }
            default: model.close()
            }
            f.resume.signal()
            do {
                _ = try await pending.value
                preconditionFailure("late verified target was published after \(interruption)")
            } catch {
                guard let error = error as? AtlasProjectBrowserError, case .canceled = error else {
                    preconditionFailure("verified target lost cancellation priority after \(interruption): \(error)")
                }
            }
            await wait("late verified candidate failed to retire after \(interruption)") { f.calls.contains("reader-close:102") }
            precondition(origin.page?.identity.matches(original.identity) == true
                && origin.page?.originalHex == original.originalHex && origin.canPin)
            precondition(!f.calls.contains("reader-close:101") && !f.calls.contains("LABEL-OPEN"))
            origin.close(); model.close()
        }
    }
    @MainActor private static func staleAndInterruptedDocumentLinksRetireOnlyCandidates() async throws {
        do {
            let f = ProjectBrowserFixture()
            let (model, origin, old) = try await linkEnvironment(f)
            origin.reader.documentPreview.prepareLinks()
            await wait("link-list replacement did not finish") { !origin.reader.documentPreview.busy }
            precondition(!origin.reader.documentPreview.allows(old))
            let allocations = f.calls.filter { $0.hasPrefix("reader-create:") }.count
            await refuse("old link-page token created a destination") {
                _ = try await model.openDocumentLink(old, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            precondition(f.calls.filter { $0.hasPrefix("reader-create:") }.count == allocations
                && !f.calls.contains(where: { $0.hasPrefix("link:") }))
            origin.reader.close(); model.close()
        }
        for interruption in ["cancel", "reflow", "project-close"] {
            let f = ProjectBrowserFixture()
            let (model, origin, local) = try await linkEnvironment(f)
            let original = origin.reader.page!
            f.blockNext()
            let pending = Task {
                try await model.openDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            await wait("local target transfer did not enter") { f.entered.wait(timeout: .now()) == .success }
            precondition(f.calls.contains("link:40:100:101:1:1:1:1") && !f.calls.contains("reader-close:101"))
            switch interruption {
            case "cancel": pending.cancel()
            case "reflow":
                origin.reader.documentPreview.prepare()
                await wait("origin reflow did not finish during delayed target delivery") {
                    !origin.reader.documentPreview.busy && origin.reader.documentPreview.page?.inventory.generation == 2
                }
                precondition(!origin.reader.documentPreview.allows(local))
            default: model.close()
            }
            f.resume.signal()
            do {
                _ = try await pending.value
                preconditionFailure("stale/canceled target was published after \(interruption)")
            } catch {
                guard let error = error as? AtlasProjectBrowserError, case .canceled = error else {
                    preconditionFailure("interrupted transfer lost cancellation priority: \(error)")
                }
            }
            await wait("late target candidate did not retire after \(interruption)") { f.calls.contains("reader-close:101") }
            precondition(origin.reader.page?.identity.matches(original.identity) == true
                && origin.reader.page?.originalHex == original.originalHex && origin.reader.canPin)
            precondition(!f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))
            origin.reader.close(); model.close()
        }
    }
    @MainActor private static func qualifiedHeadingOffsetStartsReaderAndHistoryAtCapturedAnchor() async throws {
        let f = ProjectBrowserFixture(fragmentStatus: "resolved")
        let (model, origin, local) = try await linkEnvironment(f)
        let original = origin.reader.page!
        let target = try await model.openDocumentLink(local, from: origin,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(target.fragment.status == .resolved && target.fragment.slug == "details")
        precondition(target.fragment.targetRange == AtlasDocumentByteRange(start: 9, end: 20))
        precondition(target.fragment.initialOriginalOffset == 9 && !target.fragment.isFallback
            && target.unappliedFragment.isEmpty)
        precondition(target.reader.page?.start == 9 && target.reader.page?.text == "## Details\n\nTarget.\n")
        precondition(target.reader.page?.originalHex == f.hex(f.headingSource.dropFirst(9))
            && target.captureSHA256 == f.headingDigest)
        precondition(f.calls.contains("reader-window-offset:101:9")
            && !f.calls.contains("reader-window-offset:101:0"))
        precondition(!target.reader.canGoBack && !target.reader.canGoForward && target.reader.offsetInput == "9")
        target.reader.offsetInput = "0"; target.reader.goToByte()
        await wait("explicit source navigation did not leave the heading") { !target.reader.busy }
        precondition(target.reader.page?.start == 0 && target.reader.canGoBack)
        target.reader.back()
        await wait("Back did not restore the service-selected heading anchor") { !target.reader.busy }
        precondition(target.reader.page?.start == 9 && target.reader.canGoForward && !target.reader.canGoBack)
        target.reader.forward()
        await wait("Forward did not restore the explicit source page") { !target.reader.busy }
        precondition(target.reader.page?.start == 0 && target.reader.canGoBack)
        target.reader.back(); await wait("second Back did not return to the heading") { !target.reader.busy }
        let link = await prepareLink(target.reader)
        precondition(link.inventory.generation == 1 && f.calls.contains("document-prepare:101:1"))
        precondition(target.reader.page?.start == 9 && target.reader.documentPreview.canNavigate)
        precondition(origin.reader.page?.identity.matches(original.identity) == true
            && origin.reader.page?.originalHex == original.originalHex && !f.calls.contains("LABEL-OPEN"))
        target.reader.close(); origin.reader.close(); model.close()
    }
    private static func sourceLineFragmentWirePolicy() {
        let valid: [(String, UInt64, UInt64)] = [
            ("L1", 1, 1), ("L42-L57", 42, 57), ("L2-L2", 2, 2),
            ("L18446744073709551615", UInt64.max, UInt64.max)
        ]
        for (slug, first, last) in valid {
            let lines = AtlasSourceLineFragment(slug)
            precondition(lines?.first == first && lines?.last == last)
        }
        for slug in ["", "L", "L0", "L01", "l2", "L2-3", "L3-L2", "L2-L0", "L2-L03", "L2-", "-L2",
                     "L2-L3-L4", "L+2", "L٢", "L2\n", "%4C2", "L18446744073709551616"] {
            precondition(AtlasSourceLineFragment(slug) == nil, "Noncanonical source line admitted: \(slug)")
        }
        func identity(_ encoding: String, path: String = "src/lib.rs", bytes: UInt64 = 300_000) -> AtlasReaderIdentity {
            .init(owner: 7, file: 1, revision: 3, capturedBytes: bytes,
                pathBytes: Array(path.utf8), encoding: encoding, displayPath: path)
        }
        let range = AtlasDocumentByteRange(start: 270_000, end: 270_006)
        for encoding in ["utf8", "utf16le", "utf16be"] {
            precondition(AtlasSourceLineFragment.admits(range, in: identity(encoding)),
                "Source-line navigation must not inherit the Markdown document byte cap")
        }
        precondition(!AtlasSourceLineFragment.admits(range, in: identity("unsupported")))
        precondition(!AtlasSourceLineFragment.admits(range, in: identity("utf8", path: "README.MD")))
        precondition(!AtlasSourceLineFragment.admits(range, in: identity("utf8", path: "docs/a.Markdown")))
        precondition(!AtlasSourceLineFragment.admits(range, in: identity("utf8", bytes: AtlasReaderLimits.captureBytes + 1)))
        precondition(!AtlasSourceLineFragment.admits(.init(start: 270_001, end: 270_006), in: identity("utf16le")))
        precondition(!AtlasSourceLineFragment.admits(.init(start: 270_000, end: 270_005), in: identity("utf16be")))
        for encoding in ["utf16le", "utf16be"] {
            precondition(AtlasSourceLineFragment.admits(.init(start: 270_000, end: 300_001),
                in: identity(encoding, bytes: 300_001)), "An incomplete final code unit remains original source content")
            precondition(!AtlasSourceLineFragment.admits(.init(start: 270_000, end: 300_001),
                in: identity(encoding, bytes: 300_003)), "Only EOF can end a line range at an incomplete code unit")
            precondition(!AtlasSourceLineFragment.admits(.init(start: 270_001, end: 300_001),
                in: identity(encoding, bytes: 300_001)))
        }
        precondition(!AtlasSourceLineFragment.admits(.init(start: 300_000, end: 300_000), in: identity("utf8")),
            "The physical-line scanner does not manufacture an empty line after the final delimiter")
        precondition(!AtlasSourceLineFragment.admits(.init(start: 299_999, end: 300_001), in: identity("utf8")))
    }
    @MainActor private static func qualifiedSourceLinesStartIndependentReaderAndHistory() async throws {
        let f = ProjectBrowserFixture(fragmentStatus: "resolved-lines")
        let (model, origin, local) = try await linkEnvironment(f)
        let original = origin.reader.page!
        let target = try await model.openDocumentLink(local, from: origin,
            readerTransport: f.readerTransport, document: f.documentTransport)
        precondition(target.fragment.status == .resolvedLines && target.fragment.slug == "L2-L3")
        precondition(target.fragment.targetRange == AtlasDocumentByteRange(start: 7, end: 21)
            && target.fragment.initialOriginalOffset == 7 && !target.fragment.isFallback)
        precondition(target.fragment.navigationDescription.contains("source lines 2–3"))
        precondition(target.reader.page?.start == 7 && target.reader.page?.text == "\r\nlet x = 7;\r\nlast\r\n")
        precondition(target.captureSHA256 == f.lineDigest && target.unappliedFragment.isEmpty)
        target.reader.offsetInput = "0"; target.reader.goToByte()
        await wait("source navigation did not leave the linked lines") { !target.reader.busy }
        target.reader.back()
        await wait("Back did not restore the captured source-line anchor") { !target.reader.busy }
        precondition(target.reader.page?.start == 7 && target.reader.canGoForward)
        precondition(origin.reader.page?.identity.matches(original.identity) == true
            && origin.reader.page?.originalHex == original.originalHex && !f.calls.contains("LABEL-OPEN"))
        model.close()
        target.reader.forward()
        await wait("source-line capture did not survive catalog closure") { !target.reader.busy }
        precondition(target.reader.page?.start == 0 && target.reader.canPin)
        target.reader.close(); origin.reader.close()

        for fault in ["link-line-slug", "link-fragment-empty-range", "link-fragment-outside",
                      "link-fragment-offset", "link-fragment-fallback-range", "link-window-zero", "link-window"] {
            let fixture = ProjectBrowserFixture(fragmentStatus: "resolved-lines")
            let (catalog, source, link) = try await linkEnvironment(fixture)
            let accepted = source.reader.page!
            fixture.corrupt(fault)
            await refuse("malformed source-line receipt published a reader: \(fault)") {
                _ = try await catalog.openDocumentLink(link, from: source,
                    readerTransport: fixture.readerTransport, document: fixture.documentTransport)
            }
            await wait("invalid source-line candidate did not retire") { fixture.calls.contains("reader-close:101") }
            precondition(source.reader.page?.identity.matches(accepted.identity) == true
                && source.reader.page?.originalHex == accepted.originalHex && source.reader.documentPreview.allows(link))
            source.reader.close(); catalog.close()
        }
    }
    @MainActor private static func typedFragmentFallbacksKeepReadableTargets() async throws {
        for status in ["none", "document-start", "missing-heading", "missing-line", "ambiguous", "limited", "unsupported", "invalid"] {
            let f = ProjectBrowserFixture(fragmentStatus: status)
            let (model, origin, local) = try await linkEnvironment(f)
            let target = try await model.openDocumentLink(local, from: origin,
                readerTransport: f.readerTransport, document: f.documentTransport)
            precondition(target.fragment.status.rawValue == status && target.fragment.targetRange == nil)
            precondition(target.fragment.initialOriginalOffset == 0 && target.reader.page?.start == 0
                && target.reader.page?.text == "captured\n")
            let hasSlug = !["none", "document-start", "invalid"].contains(status)
            precondition((target.fragment.slug != nil) == hasSlug)
            precondition(target.fragment.isFallback == !["none", "document-start"].contains(status))
            precondition(!target.fragment.navigationDescription.isEmpty && origin.reader.documentPreview.allows(local))
            target.reader.close(); origin.reader.close(); model.close()
        }
    }
    @MainActor private static func malformedQualifiedHeadingReceiptsNeverPublishTargets() async throws {
        for fault in ["link-fragment-slug", "link-fragment-fields", "link-fragment-empty-range",
                      "link-fragment-outside", "link-fragment-offset", "link-fragment-fallback-range",
                      "link-fragment-unknown", "link-window-zero", "link-window"] {
            let f = ProjectBrowserFixture(fragmentStatus: "resolved")
            let (model, origin, local) = try await linkEnvironment(f)
            let original = origin.reader.page!
            f.corrupt(fault)
            await refuse("malformed nonzero heading target was published: \(fault)") {
                _ = try await model.openDocumentLink(local, from: origin,
                    readerTransport: f.readerTransport, document: f.documentTransport)
            }
            await wait("invalid heading candidate did not retire: \(fault)") { f.calls.contains("reader-close:101") }
            precondition(origin.reader.page?.identity.matches(original.identity) == true
                && origin.reader.page?.originalHex == original.originalHex && origin.reader.documentPreview.allows(local))
            precondition(!f.calls.contains("reader-close:100") && !f.calls.contains("LABEL-OPEN"))
            origin.reader.close(); model.close()
        }
    }
}

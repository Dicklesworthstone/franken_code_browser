import Foundation
import Dispatch

/// Only foreign calls are injected. The production bounded wire decoder,
/// latest-input scheduling, recovery and retained-reader handoff are exercised.
private final class ProgressiveFinderFixture: @unchecked Sendable {
    struct Session {
        let generation: UInt64
        let query: AtlasFileQuery
        var revision: UInt64 = 1
        var replay: UInt64?
        var paused = false
    }
    let domain = UUID(), entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    let firstMatchStep: UInt64
    let completeStep: UInt64
    let repositoryRules: Bool
    let policyAware, scopeAware: Bool
    let source = Array("captured\n".utf8)
    let digest = "af9f5d825b4a9e493a23ea438db355287c4320107eb98c3542879fef26b82628"
    private let lock = NSLock()
    private var sessions: [UInt64: Session] = [:], readers: [UInt64: [UInt8]] = [:]
    private var policies: [UInt64: AtlasDiscoveryPolicy] = [:]
    private var policyOverride: AtlasDiscoveryPolicy?
    private var scopes: [UInt64: AtlasProgressiveFileScope] = [:]
    private var scopeOverride: AtlasProgressiveFileScope?
    private var nextOwner: UInt64 = 40, nextReader: UInt64 = 100
    private var fault: String?, blocked = false, evicts = false
    private var log: [String] = []
    init(firstMatchStep: UInt64 = 1, completeStep: UInt64 = 8, repositoryRules: Bool = false,
        policyAware: Bool = false, scopeAware: Bool = false) {
        self.firstMatchStep = firstMatchStep; self.completeStep = completeStep; self.repositoryRules = repositoryRules
        self.policyAware = policyAware; self.scopeAware = scopeAware
    }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    var calls: [String] { locked { log } }
    func corrupt(_ value: String) { locked { fault = value } }
    func blockNext() { locked { blocked = true } }
    func overrideScope(_ scope: AtlasProgressiveFileScope?) { locked { scopeOverride = scope } }
    func overridePolicy(_ policy: AtlasDiscoveryPolicy?) { locked { policyOverride = policy } }
    func evictSelected() { locked { evicts = true } }
    func json(_ value: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }
    func hex(_ bytes: some Sequence<UInt8>) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
    func path(_ bytes: [UInt8]) -> [String: Any] {
        ["encoding": "unix-bytes", "hex": hex(bytes), "display": String(bytes: bytes, encoding: .utf8) ?? "\\xff.rs"]
    }
    func raw(_ id: UInt64, owner: UInt64? = nil) -> [UInt8] {
        if let owner, let scope = scopes[owner] {
            switch scope {
            case .directory(let raw): return raw + Array("/file.rs".utf8)
            case .file(let raw): return raw
            case .workspace:
                if sessions[owner]?.query.text == "main.rs" { return Array("nested/main.rs".utf8) }
            }
        }
        return id == 3 || id == 20_001 ? [255, 46, 114, 115] : Array("src/file-\(id).rs".utf8)
    }
    func fileID(_ session: Session) -> UInt64 { (firstMatchStep >= 6 ? 20_001 : 3) + (evicts ? 1 : 0) }
    func row(_ id: UInt64, owner: UInt64? = nil) -> [String: Any] {
        ["file_id": String(id), "path": path(raw(id, owner: owner)), "match_kind": "filename-subsequence"]
    }
    func header(_ session: Session, owner: UInt64 = 40, command: String = "page") -> [String: Any] {
        let processed = session.revision - 1, step = processed / 16
        let searched = processed * 256, catalogued = searched + (processed == 0 ? 256 : 0)
        let terminal = step >= completeStep, found = step >= firstMatchStep
        let ids: [UInt64] = found ? (evicts ? Array(fileID(session)...(fileID(session) + 255)) : [fileID(session)]) : []
        let hits = ids.map { row($0, owner: owner) }
        let matches = found ? UInt64(evicts ? 257 : 1) : 0
        var out: [String: Any] = ["schema": "fcb.file-finder-session/1", "status": "ok", "command": command, "owner": String(owner),
            "query_generation": String(session.generation), "revision": String(session.revision),
            "query_hex": hex(session.query.text.utf8), "mode": session.query.mode.wire,
            "case": session.query.matchCase ? "sensitive" : "unicode-lowercase", "key_version": "1",
            "identity_scope": "retained-query-session", "ordering": "ranked-observed-paths",
            "policy": "product-defaults/no-rule-files-v1", "source_payload_read": command == "open-reader",
            "discovery_source_bytes_read": "0", "discovery_source_read_calls": "0",
            "state": terminal ? "complete" : (session.paused ? "paused" : "searching"),
            "more": !terminal, "paused": !terminal && session.paused,
            "discovery_complete": terminal, "search_complete": terminal, "pending_batch": processed == 0,
            "truncated": matches > UInt64(hits.count), "catalogued_files": String(catalogued),
            "searched_files": String(searched), "matches_seen": String(matches),
            "files_examined": String(searched), "candidates_examined": String(searched),
            "work_units": String(searched * 10), "retained_hits": String(hits.count),
            "retained_path_bytes": String(ids.reduce(0) { $0 + raw($1, owner: owner).count }),
            "processed_batches": String(processed),
            "replay_after_revision": session.replay.map { String($0) as Any } ?? NSNull(),
            "limits": ["max_results": "256", "max_path_bytes": "2048", "max_retained_path_bytes": "524288",
                "max_batches_per_advance": "16", "response_bytes": "4194304"],
            "discovery": ["files": String(catalogued), "directories": String(processed + 1),
                "excluded_entries": "0", "symlinks_not_followed": "0", "special_objects": "0", "unavailable": "0",
                "cycles": "0", "path_limited": "0", "depth_limited": "0", "queue_refused": "0"],
            "hits": hits]
        if let scoped = scopes[owner] {
            out["path_basis"] = "project-root"
            out["discovery_file"] = NSNull(); out["discovery_directory"] = NSNull()
            switch scopeOverride ?? scoped {
            case .workspace: out["discovery_scope"] = "workspace"
            case .directory(let raw): out["discovery_scope"] = "directory"; out["discovery_directory"] = path(raw)
            case .file(let raw): out["discovery_scope"] = "file"; out["discovery_file"] = path(raw)
            }
        }
        if repositoryRules {
            out["policy"] = "repository-rules-v1"; out["rule_files_enabled"] = true
            out["rule_policy"] = ruleEvidence(complete: terminal)
        }
        if let selected = policies[owner] {
            let policy = policyOverride ?? selected
            out["policy"] = policy.wireName; out["rule_files_enabled"] = !policy.includesExcluded
            out["rule_policy"] = policy.includesExcluded ? NSNull() : ruleEvidence(complete: terminal) as Any
        }
        return out
    }
    func ruleEvidence(complete: Bool) -> [String: Any] {
        ["observed_rules_complete": true, "scope_complete": complete,
         "configuration_bytes_read": "11", "configuration_read_calls": "2", "configuration_checks": "4",
         "files_read": "1", "files_loaded": "1", "rules_loaded": "1", "compiled_admission_bytes": "1024",
         "match_steps": "37", "failed_files": "0", "unresolved_paths": "0", "diagnostics_omitted": "0",
         "limits": ["max_file_bytes": "16384", "max_total_bytes": "65536", "max_files": "256",
            "max_checks": "32768", "max_read_calls": "65536", "max_rules": "1024",
            "max_pattern_bytes": "512", "max_compiled_bytes": "16777216",
            "max_match_steps": "1000000", "max_total_match_steps": "64000000"],
         "diagnostics": []]
    }
    private func readerHeader(_ owner: UInt64, raw: [UInt8], command: String) -> [String: Any] {
        ["schema": "fcb.reader-session/1", "status": "ok", "command": command, "owner": String(owner),
            "file_id": "1", "source_revision": "1", "captured_bytes": String(source.count), "encoding": "utf8",
            "path": path(raw), "capture_origin": "host-supplied", "capture_sha256": digest,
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
    private var policyOpen: AtlasProgressiveFileTransport.OpenWithPolicy? {
        guard policyAware else { return nil }
        return { [self] owner, root, generation, query, policy in
            locked { policies[owner] = policy; log.append("policy:\(owner):\(policy.rawValue)") }
            return transport.run(owner, .open(root: root, generation: generation, query: query))
        }
    }
    private var scopedOpen: AtlasProgressiveFileTransport.OpenScoped? {
        guard scopeAware else { return nil }
        return { [self] owner, root, generation, query, policy, scope in
            locked { policies[owner] = policy; scopes[owner] = scope }
            return transport.run(owner, .open(root: root, generation: generation, query: query))
        }
    }
    var transport: AtlasProgressiveFileTransport {
        AtlasProgressiveFileTransport(create: { [self] in locked {
            let id = nextOwner; nextOwner += 1; log.append("create:\(id)"); return id
        } }, run: { [self] owner, request in
            precondition(!Thread.isMainThread)
            switch request {
            case .advance, .openReader:
                if locked({ let value = blocked; blocked = false; return value }) {
                    entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success)
                }
            default: break
            }
            return locked {
                switch request {
                case .open(_, let generation, let query):
                    let session = Session(generation: generation, query: query); sessions[owner] = session
                    log.append("open:\(owner):\(query.text):\(query.mode.wire):\(query.matchCase)")
                    if fault == "open-lost" { fault = nil; return nil }
                    if fault == "open-recovery-lost" { fault = "info-lost"; return nil }
                    return json(header(session, owner: owner))
                case .info:
                    guard let session = sessions[owner] else { return nil }
                    log.append("info:\(owner)")
                    if fault == "info-lost" { fault = nil; return nil }
                    var out = header(session, owner: owner, command: "info")
                    if fault == "info-query" { fault = nil; out["query_hex"] = hex("other".utf8) }
                    if fault == "info-regress" {
                        fault = nil
                        var old = session; old.revision = 1; old.replay = nil
                        out = header(old, owner: owner, command: "info")
                    }
                    return json(out)
                case .page(let generation, let revision):
                    guard let session = sessions[owner], session.generation == generation, session.revision == revision else { return nil }
                    log.append("page:\(owner):\(revision)")
                    return json(header(session, owner: owner))
                case .advance(let generation, let after, let batches):
                    guard var session = sessions[owner], session.generation == generation, batches == 16 else { return nil }
                    if session.replay == after, after < session.revision {
                        log.append("replay:\(owner):\(after)"); return json(header(session, owner: owner))
                    }
                    guard after == session.revision else { return nil }
                    session.revision += 16; session.replay = after; session.paused = false; sessions[owner] = session
                    log.append("advance:\(owner):\(after)")
                    if fault == "advance-lost" { fault = nil; return nil }
                    return json(header(session, owner: owner))
                case .stop(let generation):
                    guard var session = sessions[owner], session.generation == generation else { return nil }
                    session.paused = true; sessions[owner] = session; log.append("stop:\(owner)")
                    return json(header(session, owner: owner, command: "stop"))
                case .openReader(let reader, let generation, let revision, let file, let bytes):
                    guard let session = sessions[owner], session.generation == generation, session.revision == revision,
                          file == fileID(session), bytes == AtlasReaderLimits.captureBytes else { return nil }
                    log.append("capture:\(owner):\(revision):\(file)")
                    if let code = fault, ["CLI_INPUT_LIMIT", "CLI_SOURCE_CHANGED", "foreign-limit"].contains(code) {
                        fault = nil
                        return json(["schema": "fcb.file-finder-session/1", "status": "error",
                            "owner": String(code == "foreign-limit" ? owner + 1 : owner),
                            "error": ["code": code == "foreign-limit" ? "CLI_INPUT_LIMIT" : code]])
                    }
                    let raw = raw(file, owner: owner); readers[reader] = raw
                    var out = header(session, owner: owner, command: "open-reader")
                    out.removeValue(forKey: "hits")
                    out["selection"] = row(file, owner: owner); out["reader_owner"] = String(reader)
                    out["source_observation"] = "new-capture-after-metadata-selection"
                    out["source_bytes_read"] = String(source.count); out["source_read_calls"] = "1"
                    var nested = readerInfo(reader, raw: raw)
                    if let fault {
                        self.fault = nil
                        switch fault {
                        case "lost": return nil
                        case "revision": out["revision"] = String(revision + 1)
                        case "generation": out["query_generation"] = String(generation + 1)
                        case "query": out["query_hex"] = hex("other".utf8)
                        case "mode": out["mode"] = "exact"
                        case "case": out["case"] = "sensitive"
                        case "selection": out["selection"] = row(file + 1)
                        case "source-read": out["source_payload_read"] = false
                        case "policy": out["policy"] = "other-policy"
                        case "rule-evidence":
                            var rules = out["rule_policy"] as! [String: Any]
                            rules["configuration_bytes_read"] = "12"; out["rule_policy"] = rules
                        case "observation": out["source_observation"] = "metadata-snapshot"
                        case "reader-path": nested["path"] = path(Array("other.rs".utf8))
                        case "reader-generation": nested["accepted_query_generation"] = "1"
                        default: preconditionFailure("unknown finder capture fault")
                        }
                    }
                    out["reader"] = nested; out["window"] = window(reader, raw: raw, start: 0, limit: 16_384)
                    return json(out)
                }
            }
        }, cancel: { [self] owner in locked { log.append("cancel:\(owner)") }; return true },
        close: { [self] owner in locked { sessions.removeValue(forKey: owner); log.append("close:\(owner)") }; return true },
        retirementFailed: { fatalError("finder retirement failed") }, readerDomain: domain, openWithPolicy: policyOpen, openScoped: scopedOpen)
    }
    var readerTransport: AtlasReaderTransport {
        AtlasReaderTransport(create: { [self] in locked {
            let id = nextReader; nextReader += 1; log.append("reader-create:\(id)"); return id
        } }, open: { [self] _, _, _ in locked { log.append("LABEL-OPEN") }; return nil },
        window: { [self] owner, start, limit in locked {
            guard let raw = readers[owner] else { return nil }
            return json(window(owner, raw: raw, start: start, limit: limit))
        } }, lines: { _, _, _, _ in nil }, position: { [self] owner, line, column, kind, limit in locked {
            guard let raw = readers[owner], line == 1, (1...8).contains(column), kind == 1 else { return nil }
            var out = window(owner, raw: raw, start: 0, limit: limit)
            out["command"] = "position"
            out["position"] = ["line": "1", "column": String(column), "column_kind": "unicode_scalar",
                "original_offset": String(column - 1), "window_utf8_offset": String(column - 1)]
            return json(out)
        } }, cancel: { _ in true },
        close: { [self] owner in locked { readers.removeValue(forKey: owner); log.append("reader-close:\(owner)") }; return true },
        retirementFailed: { fatalError("reader retirement failed") },
        fork: { [self] source, destination in locked {
            guard source != destination, let raw = readers[source], readers[destination] == nil else { return nil }
            readers[destination] = raw
            return json(readerInfo(destination, raw: raw))
        } }, comparison: .init(domain: domain, compare: { _, _, _, _, _ in nil }))
    }
}

@main private enum AtlasProgressiveFileFinderTests {
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<3000 { if ready() { return }; try? await Task.sleep(nanoseconds: 1_000_000) }
        preconditionFailure(message)
    }
    private static func reject(_ message: String, _ operation: () throws -> Void) {
        do { try operation(); preconditionFailure(message) } catch { }
    }
    @MainActor private static func started(_ fixture: ProgressiveFinderFixture) async -> AtlasProgressiveQuickOpenModel {
        let model = AtlasProgressiveQuickOpenModel(transport: fixture.transport)
        model.bind(root: "/repo", accessLease: nil); model.text = "rs"; model.submit()
        await wait("finder did not produce its first usable results") { !model.busy }
        precondition(model.isCurrent && model.canOpen)
        return model
    }
    @MainActor static func main() async throws {
        try boundedWireAndCoverage()
        try repositoryRuleEvidence()
        try await autoProgressStopRecoveryAndSelection()
        await editsCoalesceAndRevokeOldRows()
        await discoveryPolicyReplacesAndRecovers()
        try await scopeReplacesAndVerifiesRawResults()
        await pastedPositionsReuseDiscoveryAndNavigateCapturedBytes()
        await largeFilesOpenInRanges()
        await exactRawCaptureAndForgedReceipts()
        await ruleAwareCaptureReceipts()
        await closeDrainsGrantAndCapture()
        print("Progressive Quick Open wire, late results, selection, recovery, raw-reader and grant-lifetime regressions passed.")
    }
    private static func repositoryRuleEvidence() throws {
        let fixture = ProgressiveFinderFixture(repositoryRules: true)
        let query = try AtlasFileQuery(text: "rs")
        let session = ProgressiveFinderFixture.Session(generation: 1, query: query)
        let initial = fixture.header(session)
        let accepted = try AtlasProgressiveFileReport.decode(fixture.json(initial), owner: 40,
            generation: 1, query: query, command: "page")
        precondition(accepted.policy.evidence?.filesLoaded == 1 && accepted.policy.evidence?.configurationBytesRead == 11)
        precondition(accepted.summary.contains("Repository ignore rules"))
        for fault in ["missing-evidence", "disabled", "scope", "complete", "bytes", "calls", "checks", "files",
                      "rules", "work", "limits", "diagnostics", "traversal", "counter-format"] {
            var bad = initial, rules = fixture.ruleEvidence(complete: false)
            switch fault {
            case "missing-evidence": bad.removeValue(forKey: "rule_policy")
            case "disabled": bad["rule_files_enabled"] = false
            case "scope": rules["scope_complete"] = true
            case "complete": rules["failed_files"] = "1"
            case "bytes": rules["configuration_bytes_read"] = "65537"
            case "calls": rules["configuration_read_calls"] = "65537"
            case "checks": rules["configuration_checks"] = "32769"
            case "files": rules["files_loaded"] = "2"
            case "rules": rules["rules_loaded"] = "1025"
            case "work": rules["match_steps"] = "64000001"
            case "limits":
                var limits = rules["limits"] as! [String: String]; limits["max_total_bytes"] = "65537"; rules["limits"] = limits
            case "diagnostics":
                let diagnostic: [String: Any] = ["path": fixture.path(Array(".gitignore".utf8)), "code": "RULE_READ_FAILED"]
                rules["diagnostics"] = Array(repeating: diagnostic, count: 33)
            case "traversal":
                rules["observed_rules_complete"] = false; rules["failed_files"] = "1"
                let diagnostic: [String: Any] = ["path": fixture.path(Array("../.gitignore".utf8)), "code": "RULE_READ_FAILED"]
                rules["diagnostics"] = [diagnostic]
            default: rules["configuration_bytes_read"] = "011"
            }
            if fault != "missing-evidence" { bad["rule_policy"] = rules }
            reject("forged repository-policy evidence admitted: \(fault)") {
                _ = try AtlasProgressiveFileReport.decode(fixture.json(bad), owner: 40, generation: 1, query: query, command: "page")
            }
        }
        var terminal = session; terminal.revision = 129; terminal.replay = 113
        var partial = fixture.header(terminal), rules = fixture.ruleEvidence(complete: false)
        rules["observed_rules_complete"] = false; rules["failed_files"] = "1"
        let diagnostic: [String: Any] = ["path": fixture.path(Array("nested/.gitignore".utf8)), "code": "RULE_UNSUPPORTED_PATTERN"]
        rules["diagnostics"] = [diagnostic]
        partial["rule_policy"] = rules; partial["state"] = "partial"
        partial["discovery_complete"] = false; partial["search_complete"] = false
        var discovery = partial["discovery"] as! [String: String]; discovery["unavailable"] = "1"; partial["discovery"] = discovery
        let report = try AtlasProgressiveFileReport.decode(fixture.json(partial), owner: 40, generation: 1, query: query, command: "page")
        precondition(!report.complete && report.summary.contains("nested/.gitignore: unsupported ignore pattern"))
    }
    private static func boundedWireAndCoverage() throws {
        let fixture = ProgressiveFinderFixture()
        let query = try AtlasFileQuery(text: "rs")
        let session = ProgressiveFinderFixture.Session(generation: 1, query: query)
        var initial = fixture.header(session)
        // Discovery can finish before the last batch has been ranked.
        initial["discovery_complete"] = true
        let pending = try AtlasProgressiveFileReport.decode(fixture.json(initial), owner: 40,
            generation: 1, query: query, command: "page", revision: 1)
        precondition(pending.pending && pending.more && pending.discoveryComplete && !pending.complete && pending.rows.isEmpty)
        for key in ["owner", "query_generation", "query_hex", "mode", "case", "revision",
                    "processed_batches", "source_payload_read", "searched_files", "retained_hits", "hits"] {
            var bad = initial
            switch key {
            case "owner": bad[key] = "41"
            case "query_generation": bad[key] = "2"
            case "query_hex": bad[key] = fixture.hex("other".utf8)
            case "mode": bad[key] = "exact"
            case "case": bad[key] = "sensitive"
            case "revision": bad[key] = "0"
            case "processed_batches": bad[key] = "1"
            case "source_payload_read": bad[key] = true
            case "searched_files": bad[key] = "257"
            case "retained_hits": bad[key] = "1"
            default: bad[key] = Array(repeating: fixture.row(3), count: 257)
            }
            reject("forged finder snapshot admitted: \(key)") {
                _ = try AtlasProgressiveFileReport.decode(fixture.json(bad), owner: 40, generation: 1, query: query, command: "page")
            }
        }
        var terminal = session; terminal.revision = 129; terminal.replay = 113
        var complete = fixture.header(terminal)
        var discovery = complete["discovery"] as! [String: String]; discovery["unavailable"] = "1"
        complete["discovery"] = discovery
        reject("complete search hid omitted paths") {
            _ = try AtlasProgressiveFileReport.decode(fixture.json(complete), owner: 40, generation: 1, query: query, command: "page")
        }
        complete["state"] = "partial"; complete["search_complete"] = false; complete["discovery_complete"] = false
        let partial = try AtlasProgressiveFileReport.decode(fixture.json(complete), owner: 40, generation: 1, query: query, command: "page")
        precondition(!partial.more && !partial.complete && partial.omissionCount == 1)
        let failure = fixture.json(["schema": "fcb.file-finder-session/1", "status": "error", "owner": "40",
            "error": ["code": "FILE_FINDER_HANDLE_STALE"]])
        do {
            _ = try AtlasProgressiveFileWire.admit(failure, owner: 40, command: "page")
            preconditionFailure("engine error accepted as a success")
        } catch AtlasProgressiveFileError.engine(let code) { precondition(code == "FILE_FINDER_HANDLE_STALE") }
    }
    @MainActor private static func autoProgressStopRecoveryAndSelection() async throws {
        let late = ProgressiveFinderFixture(firstMatchStep: 6)
        let model = await started(late)
        precondition(model.report!.searched > 20_000 && model.report?.rows.first?.id == 20_001)
        precondition(late.calls.filter { $0.hasPrefix("advance:") }.count == 6)
        let selected = model.selected!
        late.corrupt("advance-lost"); model.continueSearch()
        await wait("lost advanced result did not recover") { !model.busy }
        precondition(model.report?.revision == 113 && model.selected == selected)
        precondition(late.calls.filter { $0 == "advance:40:97" }.count == 1 && late.calls.contains("page:40:113"))
        model.close()

        let stopped = ProgressiveFinderFixture(firstMatchStep: 3)
        let paused = AtlasProgressiveQuickOpenModel(transport: stopped.transport)
        paused.bind(root: "/repo", accessLease: nil); stopped.blockNext(); paused.text = "rs"; paused.submit()
        await wait("automatic advance did not enter") { stopped.entered.wait(timeout: .now()) == .success }
        paused.stop(); stopped.resume.signal()
        await wait("stopped entered work did not drain") { !paused.busy }
        precondition(paused.report?.paused == true && paused.report?.revision == 17 && paused.canContinue)
        paused.continueSearch()
        await wait("resumed empty search did not reach useful matches") { !paused.busy }
        precondition(paused.report?.revision == 49 && paused.canOpen)
        paused.close()

        let evicting = ProgressiveFinderFixture(), selectedModel = await started(evicting)
        let old = selectedModel.selected!
        evicting.evictSelected(); selectedModel.continueSearch()
        await wait("new ranking did not arrive") { !selectedModel.busy }
        precondition(selectedModel.report?.rows.first?.id != old.file && selectedModel.selected == nil && !selectedModel.canOpen)
        precondition(selectedModel.notice.contains("Choose a result"))
        selectedModel.close()

        let stale = ProgressiveFinderFixture(), staleModel = await started(stale)
        stale.corrupt("info-regress"); staleModel.reload()
        await wait("stale progress recovery did not finish") { !staleModel.busy }
        precondition(staleModel.report == nil && !staleModel.canOpen && !stale.calls.contains("page:40:1"))
        staleModel.close()

        let failed = ProgressiveFinderFixture(), recovered = AtlasProgressiveQuickOpenModel(transport: failed.transport)
        recovered.bind(root: "/repo", accessLease: nil); failed.corrupt("open-recovery-lost"); recovered.text = "rs"; recovered.submit()
        await wait("failed initial reply did not drain") { !recovered.busy }
        precondition(recovered.report == nil && recovered.canReload)
        recovered.reload(); await wait("manual initial recovery failed") { !recovered.busy }
        precondition(recovered.report?.revision == 1 && recovered.canContinue)
        precondition(failed.calls.filter { $0.hasPrefix("open:") }.count == 1 && !failed.calls.contains(where: { $0.hasPrefix("advance:") }))
        failed.corrupt("info-query"); recovered.reload()
        await wait("wrong-query recovery did not drain") { !recovered.busy }
        precondition(recovered.report == nil && !recovered.canOpen)
        recovered.close()
    }
    @MainActor private static func editsCoalesceAndRevokeOldRows() async {
        let fixture = ProgressiveFinderFixture(), model = await started(fixture)
        let old = model.selected!
        fixture.blockNext(); model.continueSearch()
        await wait("old search did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        model.text = "old"; model.mode = .exact; model.matchCase = true; model.text = "new"
        precondition(model.report == nil && model.selected == nil && !model.canOpen)
        fixture.resume.signal()
        await wait("latest replacement did not finish") { !model.busy }
        precondition(model.report?.query.text == "new" && model.report?.query.mode == .exact && model.report?.query.matchCase == true)
        precondition(fixture.calls.filter { $0.hasPrefix("open:") }.count == 2)
        precondition(model.selected?.owner != old.owner && model.selected?.generation == old.generation)
        model.selected = old
        model.openSelected(readerTransport: fixture.readerTransport) { _ in preconditionFailure("stale owner opened a reader") }
        precondition(!model.canOpen && !fixture.calls.contains(where: { $0.hasPrefix("reader-create:") }))
        model.text = ""
        precondition(model.report == nil && !model.canOpen)
        model.close()
    }
    @MainActor private static func discoveryPolicyReplacesAndRecovers() async {
        let fixture = ProgressiveFinderFixture(policyAware: true), model = await started(fixture)
        let original = model.selected!
        precondition(model.supportsDiscoveryPolicy && model.discoveryPolicy == .repositoryRules)
        fixture.blockNext(); model.continueSearch()
        await wait("old-policy finder did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        model.discoveryPolicy = .includeExcluded
        precondition(model.report == nil && model.selected == nil && !model.canOpen)
        fixture.resume.signal()
        await wait("included-policy finder did not finish") { !model.busy }
        precondition(model.isCurrent && model.canOpen && model.selected?.owner != original.owner
            && model.report?.policy.name == AtlasDiscoveryPolicy.includeExcluded.wireName
            && fixture.calls.filter { $0.hasPrefix("open:") }.count == 2
            && fixture.calls.contains("policy:41:1"))
        model.selected = original
        model.openSelected(readerTransport: fixture.readerTransport) { _ in preconditionFailure("Prior-policy row opened") }
        precondition(!model.canOpen && !fixture.calls.contains(where: { $0.hasPrefix("reader-create:") }))

        fixture.overridePolicy(.repositoryRules)
        model.reload(); await wait("mismatched finder recovery did not finish") { !model.busy }
        precondition(model.report == nil && !model.canOpen && model.discoveryPolicy == .includeExcluded)
        fixture.overridePolicy(nil)
        model.reload(); await wait("included finder recovery did not finish") { !model.busy }
        precondition(model.isCurrent && model.report?.policy.name == AtlasDiscoveryPolicy.includeExcluded.wireName)
        model.close()

        let legacyFixture = ProgressiveFinderFixture(), legacy = await started(legacyFixture)
        legacy.discoveryPolicy = .includeExcluded
        await wait("unsupported finder policy did not finish") { !legacy.busy }
        precondition(!legacy.supportsDiscoveryPolicy && !legacy.canOpen && legacy.report == nil
            && legacyFixture.calls.filter { $0.hasPrefix("open:") }.count == 1)
        legacy.close()
    }
    @MainActor private static func scopeReplacesAndVerifiesRawResults() async throws {
        let fixture = ProgressiveFinderFixture(scopeAware: true), model = await started(fixture)
        let original = model.selected
        fixture.blockNext(); model.continueSearch()
        await wait("workspace discovery did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        model.folder = "./src/"; model.area = .folder
        precondition(model.selected == nil && !model.canOpen)
        fixture.resume.signal()
        await wait("folder search did not replace workspace") { !model.busy }
        let directory = AtlasProgressiveFileScope.directory(Array("src".utf8))
        precondition(model.report?.scope == directory && model.report?.rows.first?.path == "src/file.rs"
            && model.selected != original && model.canOpen)
        precondition(!directory.contains(Array("src-old/file.rs".utf8)) && !directory.contains(Array("src".utf8)))

        // Normalizing a diagnostic's grant prefix must retain the distinction
        // between its root-level file and a workspace match with the same name.
        model.area = .project
        for qualified in ["/repo/main.rs:17", "./main.rs:17"] {
            model.text = "main.rs:17"
            await wait("bare diagnostic did not search the workspace") { !model.busy }
            precondition(model.report?.scope == .workspace && model.report?.rows.first?.path == "nested/main.rs")
            let workspaceOwner = model.report?.owner
            model.text = qualified
            await wait("qualified diagnostic did not replace workspace scope") { !model.busy }
            precondition(model.report?.scope == .file(Array("main.rs".utf8)) &&
                model.report?.rows.first?.path == "main.rs" && model.report?.owner != workspaceOwner &&
                model.destination.position == .init(line: 17, column: 1))
        }
        // Same basename and needle, but a different raw path creates a new session.
        let prefix = String(repeating: "long_component_for_diagnostics/", count: 10)
        model.text = "/repo/" + prefix + "one/file.rs:1:3"
        await wait("long diagnostic did not open scoped discovery") { !model.busy }
        let first = model.selected
        precondition(model.report?.query.text == "file.rs" && model.report?.query.mode == .exact &&
            model.report?.scope == .file(Array((prefix + "one/file.rs").utf8)))
        model.text = "/repo/" + prefix + "two/file.rs:1:3"
        await wait("same-basename diagnostic did not replace scope") { !model.busy }
        let path = Array((prefix + "two/file.rs").utf8)
        precondition(first != model.selected && model.report?.scope == .file(path) && model.canOpen)
        let calls = fixture.calls
        model.text = "/repo/" + prefix + "two/file.rs:1:4"
        precondition(model.canOpen && fixture.calls == calls)
        fixture.overrideScope(.workspace)
        model.openSelected(readerTransport: fixture.readerTransport) { _ in preconditionFailure("foreign-scope capture delivered") }
        await wait("scope-mismatched reader did not drain") { !model.busy }
        model.reload(); await wait("scope-mismatched reload did not drain") { !model.busy }
        precondition(model.report == nil && !model.canOpen)
        fixture.overrideScope(nil)
        model.reload(); await wait("correct scope did not recover") { !model.busy }
        guard let report = model.report, let row = report.rows.first else {
            preconditionFailure("correct scope failed to restore its result")
        }
        model.selected = report.selection(row.id)
        var capture: AtlasProgressiveFileCapture?
        model.openSelected(readerTransport: fixture.readerTransport) { capture = $0 }
        await wait("scoped capture failed") { !model.busy && capture?.reader.busy == false }
        precondition(capture?.reader.page?.identity.pathBytes == path &&
            capture?.reader.page?.position?.originalOffset == 3)
        guard let reader = capture?.reader else { preconditionFailure("scoped reader unavailable") }
        let pinned = try await reader.fork()
        reader.close()
        precondition(pinned.page?.identity.pathBytes == path && pinned.page?.position?.originalOffset == 3)
        pinned.close()
        model.area = .file
        let deepestDirectory = Array(repeating: "d", count: 31).joined(separator: "/")
        model.text = deepestDirectory + "/file.rs"
        await wait("depth-32 file did not open") { !model.busy }
        precondition(model.canOpen && model.report?.scope == .file(Array(model.text.utf8)))
        for invalid in [deepestDirectory + "/d/file.rs", "../outside.rs"] {
            model.text = invalid
            await wait("invalid exact path did not drain") { !model.busy }
            precondition(!model.canOpen && model.report == nil)
        }
        model.folder = deepestDirectory; model.area = .folder; model.text = "rs"
        await wait("depth-31 folder did not open") { !model.busy }
        precondition(model.canOpen && model.report?.scope == .directory(Array(deepestDirectory.utf8)))
        model.folder += "/d"
        await wait("excessive folder depth did not drain") { !model.busy }
        precondition(!model.canOpen && model.report == nil)
        model.close()
    }

    @MainActor private static func pastedPositionsReuseDiscoveryAndNavigateCapturedBytes() async {
        let nested = AtlasQuickOpenInput("dir:one/file:18446744073709551615:3", literal: false, root: "/repo")
        precondition(nested.filename == "dir:one/file" && nested.position == .init(line: UInt64.max, column: 3))
        let outside = AtlasQuickOpenInput("/repository/file:4", literal: false, root: "/repo")
        precondition(outside.filename == "/repository/file")
        let literal = AtlasQuickOpenInput("notes:12:5", literal: true, root: "/repo")
        precondition(literal.filename == "notes:12:5" && literal.position == nil)
        let fixture = ProgressiveFinderFixture(), model = await started(fixture)
        let original = model.selected
        let calls = fixture.calls
        for text in ["rs:", "rs:0", "rs:1:", "rs:18446744073709551616"] {
            model.text = text
            precondition(model.isCurrent && model.destination.invalidPosition && !model.canOpen)
            precondition(model.selected == original && fixture.calls == calls)
        }
        model.text = "/repo/rs:7"
        precondition(model.destination.position == .init(line: 7, column: 1))
        model.text = "./rs:1:4"
        precondition(model.canOpen && model.selected == original && fixture.calls == calls)
        var capture: AtlasProgressiveFileCapture?
        model.openSelected(readerTransport: fixture.readerTransport) {
            precondition(!$0.reader.busy, "Workspace history must be able to adopt the capture")
            capture = $0
        }
        await wait("capture with a location did not finish") { !model.busy }
        model.close()
        guard let capture else { preconditionFailure("no captured reader delivered") }
        await wait("retained reader did not resolve the column") { !capture.reader.busy }
        precondition(capture.reader.page?.position?.originalOffset == 3)
        precondition(capture.reader.page?.identity.pathBytes == fixture.raw(3))
        precondition(!fixture.calls.contains("LABEL-OPEN"))
        capture.reader.close()

        let other = await started(fixture)
        other.text = "rs:12"
        fixture.blockNext()
        other.openSelected(readerTransport: fixture.readerTransport) { _ in preconditionFailure("old position delivered") }
        await wait("capture did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        other.text = "rs:13"
        fixture.resume.signal()
        await wait("superseded location did not drain") { !other.busy }
        precondition(other.isCurrent && other.canOpen)
        other.literalFilename = true
        await wait("literal filename did not replace query") { !other.busy }
        precondition(other.report?.query.text == "rs:13" && other.destination.position == nil)
        other.close()
    }
    @MainActor private static func largeFilesOpenInRanges() async {
        let fixture = ProgressiveFinderFixture(scopeAware: true), model = await started(fixture)
        @MainActor func refuseCapture(_ code: String, expectPath: [UInt8], grant: Bool) async {
            fixture.corrupt(code)
            var attempts = 0
            let selected = model.selected, revision = model.report?.revision
            model.openSelected(readerTransport: fixture.readerTransport, openRanges: { row, position in
                attempts += 1
                precondition(model.selected == selected && model.report?.revision == revision &&
                    model.report?.row(selected!)?.matches(row) == true)
                precondition(row.rawPath == expectPath && position == .init(line: 37, column: 9))
                return grant
            }) { _ in preconditionFailure("failed capture delivered as a retained reader") }
            await wait("capture refusal did not drain") { !model.busy }
            precondition(attempts == (code == "CLI_INPUT_LIMIT" ? 1 : 0))
            precondition(model.notice.contains("on-disk ranges") == (attempts == 1 && grant))
        }

        model.text = "rs:37:9"
        await refuseCapture("CLI_INPUT_LIMIT", expectPath: [255, 46, 114, 115], grant: true)
        model.text = "/repo/nested/target.rs:37:9"
        await wait("qualified diagnostic did not find its file") { !model.busy }
        let target = Array("nested/target.rs".utf8)
        precondition(model.report?.scope == .file(target))
        await refuseCapture("CLI_INPUT_LIMIT", expectPath: target, grant: true)
        await refuseCapture("CLI_INPUT_LIMIT", expectPath: target, grant: false)
        for fault in ["CLI_SOURCE_CHANGED", "foreign-limit", "revision", "lost"] {
            await refuseCapture(fault, expectPath: target, grant: true)
        }

        for change in ["position", "path", "selection", "stop", "close"] {
            let fixture = ProgressiveFinderFixture(scopeAware: true), model = await started(fixture)
            model.text = "/repo/one/main.rs:37:9"
            await wait("selected diagnostic did not open") { !model.busy }
            fixture.corrupt("CLI_INPUT_LIMIT"); fixture.blockNext()
            model.openSelected(readerTransport: fixture.readerTransport, openRanges: { _, _ in
                preconditionFailure("stale location opened current ranges after \(change)")
            }) { _ in preconditionFailure("oversized file delivered as a capture") }
            await wait("selected capture did not enter") { fixture.entered.wait(timeout: .now()) == .success }
            switch change {
            case "position": model.text = "/repo/one/main.rs:37:10"
            case "path": model.text = "/repo/two/main.rs:37:9"
            case "selection": model.selected = nil
            case "stop": model.stop()
            default: model.close()
            }
            fixture.resume.signal()
            await wait("superseded selection did not drain") { !model.busy && fixture.calls.contains("reader-close:100") }
            precondition(!fixture.calls.contains("LABEL-OPEN"))
            model.close()
        }
        precondition(!fixture.calls.contains("LABEL-OPEN")); model.close()
    }

    @MainActor private static func exactRawCaptureAndForgedReceipts() async {
        let fixture = ProgressiveFinderFixture(), model = await started(fixture)
        var capture: AtlasProgressiveFileCapture?
        model.openSelected(readerTransport: fixture.readerTransport) { capture = $0 }
        await wait("raw path capture did not finish") { !model.busy }
        precondition(capture != nil && capture?.file.path == nil && capture?.reader.page?.identity.pathBytes == [255, 46, 114, 115])
        model.close()
        precondition(capture?.reader.canPin == true && capture?.reader.canRefresh == false)
        capture?.reader.offsetInput = "4"; capture?.reader.goToByte()
        await wait("reader could not navigate after finder closure") { capture?.reader.busy == false }
        precondition(capture?.reader.page?.text == "ured\n" && !fixture.calls.contains("LABEL-OPEN"))
        capture?.reader.close()
        for fault in ["revision", "generation", "query", "mode", "case", "selection", "source-read",
                      "observation", "reader-path", "reader-generation", "policy", "lost"] {
            let fixture = ProgressiveFinderFixture(), model = await started(fixture)
            fixture.corrupt(fault)
            model.openSelected(readerTransport: fixture.readerTransport) { _ in preconditionFailure("forged reader receipt admitted: \(fault)") }
            await wait("forged reader did not retire") { !model.busy && fixture.calls.contains("reader-close:100") }
            precondition(!fixture.calls.contains("LABEL-OPEN"))
            model.close()
        }
    }
    @MainActor private static func ruleAwareCaptureReceipts() async {
        let fixture = ProgressiveFinderFixture(repositoryRules: true), model = await started(fixture)
        precondition(model.report?.policy.evidence?.filesLoaded == 1)
        var capture: AtlasProgressiveFileCapture?
        model.openSelected(readerTransport: fixture.readerTransport) { capture = $0 }
        await wait("rule-aware source capture did not finish") { !model.busy }
        precondition(capture?.reader.page?.text == "captured\n")
        precondition(!fixture.calls.contains("LABEL-OPEN"))
        model.close(); capture?.reader.close()

        // Both receipts are individually well-formed; different configuration
        // evidence must still fail the selected report's identity check.
        let changed = ProgressiveFinderFixture(repositoryRules: true), protected = await started(changed)
        changed.corrupt("rule-evidence")
        protected.openSelected(readerTransport: changed.readerTransport) { _ in
            preconditionFailure("source handoff accepted different rule evidence than its selected result")
        }
        await wait("changed-rule receipt did not retire its reader") {
            !protected.busy && changed.calls.contains("reader-close:100")
        }
        precondition(!changed.calls.contains("LABEL-OPEN")); protected.close()
    }
    @MainActor private static func closeDrainsGrantAndCapture() async {
        final class Grant { }
        let fixture = ProgressiveFinderFixture(), model = AtlasProgressiveQuickOpenModel(transport: fixture.transport)
        var grant: Grant? = Grant(); weak var observed = grant
        model.bind(root: "/repo", accessLease: grant); grant = nil
        model.text = "rs"; model.submit()
        await wait("grant-backed search did not finish") { !model.busy }
        fixture.blockNext()
        model.openSelected(readerTransport: fixture.readerTransport) { _ in preconditionFailure("closed finder published a late reader") }
        await wait("reader handoff did not enter") { fixture.entered.wait(timeout: .now()) == .success }
        model.close()
        precondition(observed != nil && !fixture.calls.contains("close:40"))
        fixture.resume.signal()
        await wait("closed finder/reader did not retire") {
            fixture.calls.contains("close:40") && fixture.calls.contains("reader-close:100") && observed == nil
        }
        precondition(model.closed && model.report == nil && !fixture.calls.contains("LABEL-OPEN"))
    }
}

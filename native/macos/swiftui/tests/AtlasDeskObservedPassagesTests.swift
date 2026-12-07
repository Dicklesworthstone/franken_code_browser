import Foundation
import Dispatch

/// Exercises the real native model/decoders and observed-reader lifetime
/// adapter. This injected transport does not qualify Rust persistence or Mac UI.
private final class ObservedDeskFixture: @unchecked Sendable {
    private struct Input {
        let observation: AtlasObservedReaderObservation
        let originalRange: AtlasObservedByteRange
        let text: String?
        let originalHex: String
        let containsReplacements: Bool?
        let kind: AtlasDeskPassageKind
    }
    let owner: UInt64 = 0x8000000000000011
    let domain = UUID()
    let supportsBytes: Bool
    private let lock = NSLock()
    private var revision: UInt64 = 0, attempt: UInt64 = 0, nextPassage: UInt64 = 1
    private var observation: [String: Any]?
    private var input: Input?
    private var passages: [[String: Any]] = []
    private var checkpoint: [[String: Any]]?
    private var lost = false, failedReads = 0, calls = 0
    private var exports = 0, lostExportResponse = false
    private var lastExport: String?
    private var gate: ObservedReaderGate?
    init(supportsBytes: Bool = true) { self.supportsBytes = supportsBytes }
    var mutationCount: Int { locked { calls } }
    var exportCount: Int { locked { exports } }
    var lastExportJSON: String? { locked { lastExport } }
    func loseNextExportReply() { locked { lostExportResponse = true } }
    func loseReply(stateFailures: Int = 0) { locked { lost = true; failedReads = stateFailures } }
    func blockNextKeep(_ gate: ObservedReaderGate) { locked { self.gate = gate } }
    func configure(_ selected: AtlasObservedReaderSelection) {
        configure(Input(observation: selected.observation, originalRange: selected.originalRange,
            text: selected.text, originalHex: selected.originalHex,
            containsReplacements: selected.containsReplacements, kind: .text))
    }
    func configureBytes(_ selected: AtlasObservedReaderByteSelection, originalHex: String) throws {
        configure(Input(observation: selected.observation,
            originalRange: try AtlasObservedByteRange(start: selected.start, end: selected.end),
            text: nil, originalHex: originalHex, containsReplacements: nil, kind: .bytes))
    }
    private func configure(_ selected: Input) {
        locked {
            input = selected
            let o = selected.observation
            observation = ["observation": "1", "origin_owner": String(o.identity.owner),
                "origin_file": String(o.identity.file), "origin_observation": String(o.id),
                "path": o.identity.displayPath, "path_hex": ObservedReaderFixture.hex(o.identity.path),
                "encoding": o.request.encoding.rawValue, "consistency": o.consistency,
                "extent_sha256": o.extentSHA256, "captured_range": ObservedReaderFixture.range(o.capturedRange.start, o.capturedRange.end),
                "observed_length": String(o.observedLength), "final_observed_length": o.finalObservedLength.map(String.init) as Any? ?? NSNull(),
                "capture_kind": "observed-extent", "whole_file_immutable": false, "source_reopened": false,
                "requested_capture_range": ObservedReaderFixture.range(o.requestedCapture.start, o.requestedCapture.end),
                "requested_capture_filled": o.captureFilled]
        }
    }
    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock(); defer { lock.unlock() }; return try body()
    }
    private func encode(_ object: [String: Any]) -> String { try! ObservedReaderFixture.encode(object) }
    private func header(_ command: String) -> [String: Any] {
        ["schema": "fcb.reading-desk/1", "status": "ok", "command": command, "owner": String(owner),
         "model_revision": String(revision), "last_attempt": String(attempt),
         "additional_source_bytes_read": "0", "native_presented": false]
    }
    func snapshot() -> String { locked { encode(state()) } }
    private func state() -> [String: Any] {
        var out = header("state")
        out["panes"] = [String](); out["bookmarks"] = [String](); out["active_pane"] = NSNull()
        out["retained_sources"] = passages.isEmpty ? "0" : "1"
        out["retained_source_bytes"] = passages.isEmpty ? "0" : String(input!.observation.capturedRange.count)
        out["can_go_back"] = false; out["can_go_forward"] = false
        out["persistence"] = "explicit-checkpoint"; out["autosave"] = false
        out["observations"] = passages.isEmpty ? [] : [observation!]
        out["observed_passages"] = passages
        return out
    }
    private func exportSourcePack(_ limits: AtlasDeskSourcePackLimits) -> String? {
        exports += 1
        var selectedBytes: UInt64 = 0, exported: UInt64 = 0
        for _ in passages {
            let count = input!.originalRange.count
            if count <= limits.sourceBytes - selectedBytes {
                selectedBytes += count; exported += 1
            }
        }
        var out = header("export")
        out["pack_schema"] = "fcb.desk-source-pack/2"
        out["effect"] = "complete-file-and-parent-sync-requested"
        out["bytes_written"] = "4096"; out["export_bytes"] = "4096"; out["export_scalars"] = "4096"
        out["export_digest"] = String(repeating: "c", count: 64)
        out["budgets"] = ["source_bytes": String(limits.sourceBytes),
            "output_bytes": String(limits.outputBytes), "output_scalars": String(limits.outputScalars)]
        out["coverage"] = ["total_bookmarks": "0", "total_observed_passages": String(passages.count),
            "exported_selections": String(exported), "omitted_no_selection": "0",
            "omitted_source_limit": String(UInt64(passages.count) - exported),
            "omitted_output_limit": "0", "selected_original_bytes": String(selectedBytes)]
        out["completeness_scope"] = "all-bookmarked-selections-and-observed-passages"
        out["observed_passages_included"] = true; out["excluded_observed_passages"] = "0"
        out["complete"] = exported == UInt64(passages.count)
        out["contains_source_payloads"] = selectedBytes > 0
        out["contains_personal_labels"] = true; out["contains_user_text"] = true
        out["redacted"] = false; out["encrypted"] = false; out["overwritten"] = false
        out["live_roots_accessed"] = false; out["power_loss_qualified"] = false; out["error"] = NSNull()
        lastExport = encode(out)
        if lostExportResponse { lostExportResponse = false; return nil }
        return lastExport
    }
    private func mutationReply() -> String? {
        calls += 1
        if lost { lost = false; return nil }
        return encode(state())
    }
    private func admits(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64) -> Bool {
        guard h == owner, revision == self.revision, attempt > self.attempt else { return false }
        self.attempt = attempt
        return true
    }
    private func keep(_ h: UInt64, _ expected: UInt64, _ next: UInt64, _ reader: UInt64,
        _ id: UInt64, _ start: UInt64, _ end: UInt64, kind: AtlasDeskPassageKind) -> String? {
        let block = locked { () -> ObservedReaderGate? in
            let current = gate; gate = nil; return current
        }
        block?.wait()
        return locked {
            guard admits(h, expected, next), let input, reader == input.observation.identity.owner,
                  id == input.observation.id, start == input.originalRange.start, end == input.originalRange.end,
                  kind == input.kind else { return nil }
            passages.append(["passage": String(nextPassage), "observation": "1", "update_sequence": "1",
                "label": "Kept passage", "body": "", "selection": ObservedReaderFixture.range(start, end),
                "passage_kind": kind.rawValue])
            nextPassage += 1; revision = next
            return mutationReply()
        }
    }
    var transport: AtlasReadingDeskTransport {
        AtlasReadingDeskTransport(create: { [self] in owner }, run: { [self] handle, request in
            locked {
                precondition(handle == owner)
                switch request {
                case .start: return encode(state())
                case .state:
                    if failedReads > 0 { failedReads -= 1; return nil }
                    return encode(state())
                case .save(let expected, _, let bytes):
                    precondition(expected == revision && bytes == input!.observation.capturedRange.count)
                    checkpoint = passages
                    var out = header("save")
                    out["effect"] = "complete-file-and-parent-sync-requested"
                    out["bytes_written"] = "1024"; out["checkpoint_bytes"] = "1024"
                    out["source_bytes"] = String(bytes); out["checkpoint_digest"] = String(repeating: "b", count: 64)
                    out["contains_source_payloads"] = true; out["contains_personal_labels"] = true
                    out["encrypted"] = false; out["overwritten"] = false; out["error"] = NSNull()
                    return encode(out)
                case .exportSourcePack(let expected, _, let limits):
                    precondition(expected == revision)
                    return exportSourcePack(limits)
                case .restore(let expected, let next, _):
                    guard admits(handle, expected, next), let checkpoint else { return nil }
                    passages = checkpoint.map { old in
                        var fresh = old; fresh["passage"] = String(nextPassage); nextPassage += 1
                        return fresh
                    }
                    revision = next
                    return mutationReply()
                default: return nil
                }
            }
        }, cancel: { _ in true }, close: { _ in true }, retirementFailed: { },
        observed: .init(domain: domain, keep: { [self] h, expected, next, reader, id, start, end in
            keep(h, expected, next, reader, id, start, end, kind: .text)
        }, read: { [self] h, expected, id in
            locked {
                guard h == owner, expected == revision, let input,
                      let passage = passages.first(where: { $0["passage"] as? String == String(id) }) else { return nil }
                var out = header("observed-passage")
                out["observation"] = observation!; out["passage"] = passage
                out["passage_kind"] = input.kind.rawValue
                out["text"] = input.text as Any? ?? NSNull(); out["original_hex"] = input.originalHex
                out["contains_replacements"] = input.containsReplacements as Any? ?? NSNull()
                out["text_unavailable_reason"] = input.kind == .bytes ? "original-bytes" as Any : NSNull()
                out["capture_kind"] = "observed-extent"; out["whole_file_immutable"] = false; out["source_reopened"] = false
                return encode(out)
            }
        }, edit: { [self] h, expected, next, id, sequence, label, body in
            locked {
                guard admits(h, expected, next),
                      let index = passages.firstIndex(where: { $0["passage"] as? String == String(id) }),
                      passages[index]["update_sequence"] as? String == String(sequence) else { return nil }
                passages[index]["label"] = label; passages[index]["body"] = body
                passages[index]["update_sequence"] = String(sequence + 1); revision = next
                return mutationReply()
            }
        }, forget: { [self] h, expected, next, id, sequence in
            locked {
                guard admits(h, expected, next),
                      let index = passages.firstIndex(where: { $0["passage"] as? String == String(id) }),
                      passages[index]["update_sequence"] as? String == String(sequence) else { return nil }
                passages.remove(at: index); revision = next
                return mutationReply()
            }
        }, keepBytes: supportsBytes ? { [self] h, expected, next, reader, id, start, end in
            keep(h, expected, next, reader, id, start, end, kind: .bytes)
        } : nil))
    }
}

@main private enum AtlasDeskObservedPassagesTests {
    @MainActor private static func wait(_ label: String, _ ready: () -> Bool) async {
        for _ in 0..<4000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure("Timed out: " + label)
    }
    private static func rejects(_ work: () throws -> Void) {
        do { try work(); preconditionFailure("Accepted invalid observed passage") }
        catch { }
    }
    @MainActor private static func rawPassage() async throws {
        let probe = ObservedReaderProbe(), fixture = ObservedDeskFixture(), base = probe.transport
        let transport = AtlasObservedReaderTransport(create: base.create, open: base.open, info: base.info,
            window: { owner, request, flag in
                let json = try base.window(owner, request, flag)!
                var object = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
                object["byte_window"] = ["original_range": object["visible_range"]!, "original_hex": object["original_hex"]!,
                    "next_offset": object["next_offset"]!]
                return try ObservedReaderFixture.encode(object)
            }, retained: base.retained, copy: base.copy, cancel: base.cancel, close: base.close,
            retirementFailed: base.retirementFailed, resolveSelection: base.resolveSelection, domain: fixture.domain)
        let reader = AtlasObservedReaderModel(transport: transport), desk = AtlasReadingDeskModel(transport: fixture.transport)
        reader.pageBytes = 4
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.rs".utf8))
        reader.open(.init(input: input, project: UUID(), access: nil))
        await wait("byte selection source") { reader.page != nil && !reader.busy }
        reader.updateTextSelection(source: reader.source!, navigation: reader.navigation, range: NSRange(location: 0, length: 3))
        await wait("fixture origin") { reader.selectionForRetention != nil }
        let sample = reader.selectionForRetention!
        precondition(reader.selectOriginalBytes(start: sample.originalRange.start, end: sample.originalRange.end,
            navigation: reader.navigation, observation: sample.observation))
        let selected = reader.currentByteSelection!, reads = probe.windowOffsets.count
        try fixture.configureBytes(selected, originalHex: sample.originalHex)
        precondition(!desk.keepObservedBytes(reader: reader, selectionID: UUID()) && reader.selectionForRetention == nil)
        fixture.loseReply()
        precondition(desk.keepObservedBytes(reader: reader, selectionID: selected.id))
        await wait("byte-only import reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
        reader.close()
        let state = desk.state!, passage = state.observedPassages[0]
        precondition(passage.kind == .bytes && fixture.mutationCount == 1 && probe.windowOffsets.count == reads && probe.copyCount == 0)
        let target = AtlasDeskObservedTarget(state: state, passage: passage)!
        let page = try await desk.readObservedPassage(target)
        precondition(page.originalHex == sample.originalHex && page.text == nil && page.containsReplacements == nil)
        precondition(page.withLocationText.contains("original-hex"))
        let reply = fixture.transport.observed!.read(fixture.owner, state.revision, passage.id)!
        let document = try JSONSerialization.jsonObject(with: Data(reply.utf8)) as! [String: Any]
        let substitutions: [(String, Any)] = [("text", sample.text), ("contains_replacements", false),
            ("passage_kind", "decoded-text"), ("text_unavailable_reason", "changed"), ("original_hex", "ff")]
        for (key, forged) in substitutions {
            var changed = document; changed[key] = forged
            rejects { _ = try AtlasDeskObservedPage.decode(ObservedReaderFixture.encode(changed), state: state, target: target) }
        }
        desk.close()
    }

    @MainActor static func main() async throws {
        try await rawPassage()
        let probe = ObservedReaderProbe(), fixture = ObservedDeskFixture()
        var sourceTransport = probe.transport; sourceTransport.domain = fixture.domain
        let source = AtlasObservedReaderModel(transport: sourceTransport); source.pageBytes = 4
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.rs".utf8))
        source.open(.init(input: input, project: UUID(), access: nil))
        await wait("open") { source.page != nil && !source.busy }
        source.observe(offset: (1 << 33) + 4)
        await wait("large offset") { source.page?.visibleRange.start == (1 << 33) + 4 && !source.busy }
        source.updateTextSelection(source: source.source!, navigation: source.navigation, range: NSRange(location: 0, length: 3))
        await wait("resolved source selection") { source.selectionForRetention != nil }
        fixture.configure(source.selectionForRetention!)
        let desk = AtlasReadingDeskModel(transport: fixture.transport)
        let foreignDesk = AtlasReadingDeskModel(transport: ObservedDeskFixture().transport)
        precondition(!foreignDesk.canKeepObserved(reader: source), "Handle numbers from another transport are not capabilities")
        foreignDesk.close()
        fixture.loseReply()
        let reads = probe.windowOffsets.count
        precondition(desk.keepObserved(reader: source))
        await wait("lost import receipt reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
        precondition(fixture.mutationCount == 1 && desk.state!.panes.isEmpty && desk.page == nil)
        precondition(desk.hasUnsavedContents && desk.canSaveCheckpoint && desk.closeSnapshot.requiresReview)
        precondition(desk.state!.retainedSources == 1 && probe.windowOffsets.count == reads)
        let state = desk.state!, passage = state.observedPassages[0]
        let target = AtlasDeskObservedTarget(state: state, passage: passage)!
        let page = try await desk.readObservedPassage(target)
        precondition(page.text == "old" && page.originalHex == "6f6c64")
        precondition(page.target.passage.selection.start > UInt64(UInt32.max))
        precondition(page.withLocationText.contains("\"whole_file_immutable\":false"))
        precondition(page.withLocationText.contains(String(passage.selection.start)))
        precondition(passage.kind == .text && page.byteWindow == nil)
        try legacyTextPages(state: state, target: target, fixture: fixture)

        // Saved provenance and labels are counted bytes, not fresh C path or
        // label arguments. Embedded NUL from a valid checkpoint survives read.
        var savedNUL = try JSONSerialization.jsonObject(with: Data(fixture.snapshot().utf8)) as! [String: Any]
        var savedObservations = savedNUL["observations"] as! [[String: Any]]
        savedObservations[0]["path_hex"] = "6f726967696e616c2fff002e7273"
        savedObservations[0]["path"] = "original/\\xff\\0.rs"
        savedNUL["observations"] = savedObservations
        var savedPassages = savedNUL["observed_passages"] as! [[String: Any]]
        savedPassages[0]["label"] = "Question\0"
        savedNUL["observed_passages"] = savedPassages
        let admittedNUL = try AtlasDeskState.decode(ObservedReaderFixture.encode(savedNUL), handle: fixture.owner)
        precondition(admittedNUL.observedPassages[0].label.utf8.last == 0)
        precondition(admittedNUL.observations[0].pathHex == "6f726967696e616c2fff002e7273")

        var wrong = try JSONSerialization.jsonObject(with: Data(fixture.snapshot().utf8)) as! [String: Any]
        var changed = wrong["observed_passages"] as! [[String: Any]]
        changed[0]["selection"] = ObservedReaderFixture.range(0, 3); wrong["observed_passages"] = changed
        rejects { _ = try AtlasDeskState.decode(ObservedReaderFixture.encode(wrong), handle: fixture.owner) }
        wrong = try JSONSerialization.jsonObject(with: Data(fixture.snapshot().utf8)) as! [String: Any]
        wrong["observations"] = NSNull()
        rejects { _ = try AtlasDeskState.decode(ObservedReaderFixture.encode(wrong), handle: fixture.owner) }
        wrong.removeValue(forKey: "observations")
        rejects { _ = try AtlasDeskState.decode(ObservedReaderFixture.encode(wrong), handle: fixture.owner) }
        // Legal full desks can exceed the old 4 MiB JSON framing allowance
        // after escaped paths and full notes are encoded. Non-state receipts
        // still use the smaller bound, and origin ordinals may repeat after restore.
        var large = try JSONSerialization.jsonObject(with: Data(fixture.snapshot().utf8)) as! [String: Any]
        let originalObservation = (large["observations"] as! [[String: Any]])[0]
        let originalPassage = (large["observed_passages"] as! [[String: Any]])[0]
        large["observations"] = (1...32).map { id -> [String: Any] in
            var row = originalObservation; row["observation"] = String(id)
            row["path_hex"] = String(repeating: "ff", count: 16_384)
            row["path"] = String(repeating: "\\xff", count: 16_384)
            return row
        }
        large["observed_passages"] = (1...32).map { id -> [String: Any] in
            var row = originalPassage; row["passage"] = String(id); row["observation"] = String(id)
            row["body"] = String(repeating: "\0", count: 16_384)
            return row
        }
        large["retained_sources"] = "32"
        large["retained_source_bytes"] = String(state.retainedBytes * 32)
        let largeJSON = try ObservedReaderFixture.encode(large)
        precondition(largeJSON.utf8.count > AtlasDeskWire.maximumNonStateResponseBytes
            && largeJSON.utf8.count < AtlasDeskWire.maximumResponseBytes)
        let fullDesk = try AtlasDeskState.decode(largeJSON, handle: fixture.owner)
        precondition(fullDesk.annotationCount == 32 && fullDesk.observations.count == 32)
        large["command"] = "observed-passage"
        rejects { _ = try AtlasDeskWire.admit(ObservedReaderFixture.encode(large), handle: fixture.owner, command: "observed-passage") }

        // A saved passage remains readable after the originating reader closes.
        source.close()
        await wait("source retired") { probe.closedCount == probe.createCount }
        let reread = try await desk.readObservedPassage(target)
        precondition(reread.text == page.text && reread.originalHex == page.originalHex)
        let draft = AtlasDeskObservedNoteDraft(target: target)
        desk.registerNoteDraft(draft.id) { [weak draft] in draft?.closeProtectionRevision }
        draft.label = "Investigate original bytes"; draft.body = "First line\r\nNUL:\0 emoji:😀 e\u{301}"
        precondition(!desk.closeSnapshot.drafts.isEmpty)
        fixture.loseReply()
        let savedFirst = await draft.save(in: desk)
        precondition(savedFirst, "A lost edit reply resolves from accepted state without replay")
        precondition(fixture.mutationCount == 2 && draft.pending == nil && !draft.hasUnsavedChanges)
        precondition(draft.target.passage.updateSequence == 2 && draft.target.passage.body.utf8.elementsEqual(draft.body.utf8))
        precondition(!target.isCurrent(in: desk.state), "Old note versions cannot authorize edits, copies or forgetting")
        desk.forgetObservedPassage(target)
        precondition(fixture.mutationCount == 2)

        // An ambiguous edit preserves draft text until state can be read again.
        draft.body += "\nNew evidence"
        fixture.loseReply(stateFailures: 1)
        let savedUnconfirmed = await draft.save(in: desk)
        precondition(!savedUnconfirmed)
        precondition(draft.pending != nil && draft.hasUnsavedChanges && desk.hasUnverifiedChanges)
        let edits = fixture.mutationCount
        let resolved = await draft.checkSavedState(in: desk)
        precondition(resolved)
        precondition(fixture.mutationCount == edits && draft.pending == nil)
        desk.unregisterNoteDraft(draft.id)

        desk.save(path: "/chosen/observed.fcbdesk", accessLease: nil)
        await wait("checkpoint saved") { !desk.busy }
        precondition(desk.lastSave?.succeeded == true && !desk.hasUnsavedContents)
        let savedTarget = draft.target
        fixture.loseReply()
        desk.forgetObservedPassage(savedTarget)
        await wait("forgot passage") { !desk.busy }
        precondition(desk.state?.observedPassages.isEmpty == true && desk.state?.retainedSources == 0)
        precondition(desk.hasUnsavedContents)
        desk.restore(path: "/chosen/observed.fcbdesk", accessLease: nil)
        await wait("restored observed checkpoint") { !desk.busy }
        precondition(!desk.hasUnsavedContents && desk.hasCheckpointContents && desk.state?.panes.isEmpty == true)
        let restored = AtlasDeskObservedTarget(state: desk.state!, passage: desk.state!.observedPassages[0])!
        precondition(restored.id != savedTarget.id && !savedTarget.isCurrent(in: desk.state))
        let restoredPage = try await desk.readObservedPassage(restored)
        precondition(restoredPage.text == page.text && restored.passage.body == draft.body)
        // An old review must not authorize an export after notes or retained
        // identities changed. A fresh review can share a restored observed-only
        // desk after the original reader has completely retired.
        desk.exportSourcePack(AtlasDeskSourcePackTarget(state: state),
            limits: .init(sourceBytes: 64 * 1024), path: "/chosen/stale.json", accessLease: nil)
        precondition(fixture.exportCount == 0 && desk.notice.contains("changed after export review"))
        let readsBeforeExport = probe.windowOffsets.count, mutationsBeforeExport = fixture.mutationCount
        try await observedExports(desk, fixture: fixture)
        precondition(probe.windowOffsets.count == readsBeforeExport && fixture.mutationCount == mutationsBeforeExport)
        precondition(!desk.hasUnsavedContents, "Sharing does not change or checkpoint personal work")
        desk.close()

        // Closing the source while its transfer is in flight cannot retire its
        // handle before return. Desk reconciles the possibly committed import.
        let racingProbe = ObservedReaderProbe(), racingFixture = ObservedDeskFixture()
        var racingTransport = racingProbe.transport; racingTransport.domain = racingFixture.domain
        let racingSource = AtlasObservedReaderModel(transport: racingTransport); racingSource.pageBytes = 4
        racingSource.open(.init(input: input, project: UUID(), access: nil))
        await wait("racing open") { racingSource.page != nil && !racingSource.busy }
        racingSource.updateTextSelection(source: racingSource.source!, navigation: racingSource.navigation,
            range: NSRange(location: 0, length: 3))
        await wait("racing selection") { racingSource.selectionForRetention != nil }
        racingFixture.configure(racingSource.selectionForRetention!)
        let racingDesk = AtlasReadingDeskModel(transport: racingFixture.transport), gate = ObservedReaderGate()
        racingFixture.blockNextKeep(gate)
        precondition(racingDesk.keepObserved(reader: racingSource))
        await wait("entered import") { gate.entered }
        racingSource.close()
        precondition(racingProbe.closedCount == 0, "The observation owner survives an entered foreign call")
        gate.release()
        await wait("closed-source import reconciled") { !racingDesk.busy && racingDesk.state?.observedPassages.count == 1 }
        precondition(racingFixture.mutationCount == 1)
        await wait("racing source retired") { racingProbe.closedCount == 1 }
        racingDesk.close()
        try await originalBytePassages()
        print("Observed passage native model, provenance, note, export and lifecycle regressions passed")
    }

    private static func legacyTextPages(state: AtlasDeskState, target: AtlasDeskObservedTarget,
        fixture: ObservedDeskFixture) throws {
        let json = fixture.transport.observed!.read(state.owner, state.revision, target.id)!
        var wire = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        var passage = wire["passage"] as! [String: Any]
        passage.removeValue(forKey: "passage_kind")
        wire["passage"] = passage
        wire.removeValue(forKey: "passage_kind"); wire.removeValue(forKey: "text_unavailable_reason")
        let page = try AtlasDeskObservedPage.decode(ObservedReaderFixture.encode(wire), state: state, target: target)
        precondition(page.text == "old" && page.containsReplacements == false && page.byteWindow == nil,
            "Legacy text passages retain strict decoded-text semantics without a new discriminator")
        wire["text"] = NSNull(); wire["contains_replacements"] = NSNull()
        rejects { _ = try AtlasDeskObservedPage.decode(ObservedReaderFixture.encode(wire), state: state, target: target) }
    }

    private static func byteWindow(_ json: String?) throws -> String? {
        guard let json else { return nil }
        var wire = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        guard wire["status"] as? String == "ok" else { return json }
        let range = wire["requested_visible_range"] as! [String: String]
        let originalHex = wire["original_hex"] as! String
        wire["byte_window"] = ["original_range": range, "original_hex": originalHex,
            "next_offset": wire["next_offset"]!] as [String: Any]
        if range["start"] == "0" && originalHex == "efbbbf0a" {
            wire["visible_range"] = ObservedReaderFixture.range(3, 4)
            wire["text"] = "\n"; wire["original_hex"] = "0a"; wire["boundaries_adjusted"] = true
        }
        return try ObservedReaderFixture.encode(wire)
    }

    private static func byteTransport(_ probe: ObservedReaderProbe, domain: UUID) -> AtlasObservedReaderTransport {
        let base = probe.transport
        return .init(create: base.create, open: base.open, info: base.info,
            window: { owner, request, flag in try byteWindow(base.window(owner, request, flag)) },
            retained: { owner, id in try byteWindow(base.retained(owner, id)) }, copy: base.copy,
            cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed, domain: domain)
    }

    @MainActor private static func originalBytePassages() async throws {
        let probe = ObservedReaderProbe(firstUTF8WindowBytes: [0xef, 0xbb, 0xbf, 0x0a])
        let fixture = ObservedDeskFixture()
        let source = AtlasObservedReaderModel(transport: byteTransport(probe, domain: fixture.domain))
        source.pageBytes = 4
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("binary.bin".utf8))
        source.open(.init(input: input, project: UUID(), access: nil))
        await wait("byte source opened") { !source.busy && source.page != nil }
        let initial = source.page!, navigation = source.navigation
        precondition(initial.visibleRange.start == 3 && initial.byteWindow?.start == 0)
        precondition(source.selectOriginalBytes(start: 1, end: 2, navigation: navigation,
            observation: initial.observation))
        let obsolete = source.byteSelectionForRetention!
        precondition(source.selectionForRetention == nil && !source.canCopySelection,
            "A partial BOM selection never obtains Unicode selection authority")
        let desk = AtlasReadingDeskModel(transport: fixture.transport)
        precondition(desk.canKeepObservedBytes(reader: source, selectionID: obsolete.id))

        // The numeric handles and domain are identical; only the additive byte
        // import capability is withheld by this earlier host connection.
        let base = fixture.transport, observed = base.observed!
        let legacy = AtlasReadingDeskModel(transport: .init(create: base.create, run: base.run,
            cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed,
            observed: .init(domain: observed.domain, keep: observed.keep, read: observed.read,
                edit: observed.edit, forget: observed.forget)))
        precondition(!legacy.canKeepObservedBytes(reader: source)
            && !legacy.keepObservedBytes(reader: source, selectionID: obsolete.id)
            && fixture.mutationCount == 0, "Missing raw import capability never falls back to a text import")
        legacy.close()
        let foreign = AtlasReadingDeskModel(transport: ObservedDeskFixture().transport)
        precondition(!foreign.canKeepObservedBytes(reader: source))
        foreign.close()

        precondition(source.selectOriginalBytes(start: 0, end: 1, navigation: navigation,
            observation: initial.observation))
        precondition(!desk.keepObservedBytes(reader: source, selectionID: obsolete.id) && fixture.mutationCount == 0,
            "A delayed Keep click cannot borrow a later selection in the same observation")
        precondition(source.selectOriginalBytes(start: 1, end: 2, navigation: navigation,
            observation: initial.observation))
        let selected = source.byteSelectionForRetention!
        try fixture.configureBytes(selected, originalHex: source.selectedOriginalHex(selectionID: selected.id)!)
        let reads = probe.windowOffsets.count
        fixture.loseReply()
        precondition(desk.keepObservedBytes(reader: source, selectionID: selected.id))
        await wait("raw lost import reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
        precondition(fixture.mutationCount == 1 && probe.windowOffsets.count == reads && probe.selectionCount == 0,
            "Keeping raw bytes uses the retained owner without a reread, Unicode resolution or duplicate mutation")
        let state = desk.state!, target = AtlasDeskObservedTarget(state: state, passage: state.observedPassages[0])!
        let page = try await desk.readObservedPassage(target)
        precondition(target.passage.kind == .bytes && page.isOriginalBytes
            && page.text == nil && page.containsReplacements == nil && page.originalHex == "bb")
        precondition(page.byteWindow?.start == 1 && page.byteWindow?.end == 2
            && page.byteWindow?.row(at: 0)?.bytes == [0xbb])
        precondition(page.withLocationText.contains("\"passage_kind\":\"original-bytes\"")
            && page.withLocationText.contains("\"copy_domain\":\"original-bytes-hex\"")
            && page.withLocationText.hasSuffix("\n\nbb"))
        try rawWireAdmission(state: state, target: target, fixture: fixture)

        source.observe(offset: 4)
        await wait("replacement byte observation") { !source.busy && source.page?.observation.id != initial.observation.id }
        precondition(!desk.canKeepObservedBytes(reader: source, selectionID: selected.id)
            && source.byteSelectionForRetention == nil)
        source.close()
        await wait("raw source retired") { probe.closedCount == 1 }
        let offline = try await desk.readObservedPassage(target)
        precondition(offline.originalHex == "bb" && offline.text == nil,
            "Original-byte passages remain readable after source replacement and closure")
        let draft = AtlasDeskObservedNoteDraft(target: target)
        draft.label = "Partial BOM evidence"; draft.body = "Retain byte BB exactly.\nNote with NUL:\0 and emoji:😀"
        fixture.loseReply()
        let saved = await draft.save(in: desk)
        precondition(saved && fixture.mutationCount == 2 && draft.target.passage.kind == .bytes)
        try noteKindCannotChange(state: desk.state!, target: draft.target)
        desk.save(path: "/chosen/raw.fcbdesk", accessLease: nil)
        await wait("raw checkpoint saved") { !desk.busy }
        precondition(desk.lastSave?.succeeded == true)
        desk.forgetObservedPassage(draft.target)
        await wait("raw passage forgotten") { !desk.busy }
        desk.restore(path: "/chosen/raw.fcbdesk", accessLease: nil)
        await wait("raw checkpoint restored") { !desk.busy }
        let restored = AtlasDeskObservedTarget(state: desk.state!, passage: desk.state!.observedPassages[0])!
        let restoredPage = try await desk.readObservedPassage(restored)
        precondition(restored.passage.kind == .bytes && restored.passage.body == draft.body
            && restoredPage.text == nil && restoredPage.originalHex == "bb" && !draft.target.isCurrent(in: desk.state))
        desk.exportSourcePack(AtlasDeskSourcePackTarget(state: desk.state!), limits: .init(sourceBytes: 64 * 1024),
            path: "/chosen/raw.json", accessLease: nil)
        await wait("raw source-pack receipt") { !desk.busy }
        precondition(desk.lastExport?.succeeded == true && desk.lastExport?.selectedBytes == 1
            && desk.lastExport?.includedObservedPassages == 1)
        desk.close()
        try await rawCloseDuringKeep(input: input)
    }

    private static func rawWireAdmission(state: AtlasDeskState, target: AtlasDeskObservedTarget,
        fixture: ObservedDeskFixture) throws {
        let json = fixture.transport.observed!.read(state.owner, state.revision, target.id)!
        let accepted = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        for (key, value) in [("text", "" as Any), ("text", "�" as Any),
            ("contains_replacements", false as Any), ("contains_replacements", true as Any),
            ("text_unavailable_reason", NSNull()), ("text_unavailable_reason", "unsupported-encoding" as Any),
            ("passage_kind", "decoded-text" as Any), ("passage_kind", NSNull()),
            ("original_hex", "BB" as Any), ("original_hex", "b" as Any)] {
            var wrong = accepted; wrong[key] = value
            rejects { _ = try AtlasDeskObservedPage.decode(ObservedReaderFixture.encode(wrong), state: state, target: target) }
        }
        for key in ["text", "contains_replacements", "text_unavailable_reason", "passage_kind"] {
            var wrong = accepted; wrong.removeValue(forKey: key)
            rejects { _ = try AtlasDeskObservedPage.decode(ObservedReaderFixture.encode(wrong), state: state, target: target) }
        }
        for kind in [NSNull(), "decoded-text" as Any, "unknown" as Any] {
            var wrong = accepted, row = wrong["passage"] as! [String: Any]
            row["passage_kind"] = kind; wrong["passage"] = row
            rejects { _ = try AtlasDeskObservedPage.decode(ObservedReaderFixture.encode(wrong), state: state, target: target) }
        }
    }

    private static func noteKindCannotChange(state: AtlasDeskState, target: AtlasDeskObservedTarget) throws {
        let attempt = state.lastAttempt + 1
        let submission = try AtlasDeskObservedNoteSubmission(target: target, state: state, attempt: attempt,
            label: "New label", body: "New note")
        // The apparent accepted edit matches every existing field but changes
        // the source domain. It must remain uncertain, never become success.
        var object: [String: Any] = ["schema": "fcb.reading-desk/1", "status": "ok", "command": "state",
            "owner": String(state.owner), "model_revision": String(attempt), "last_attempt": String(attempt),
            "panes": [String](), "bookmarks": [String](), "active_pane": NSNull(),
            "retained_sources": "1", "retained_source_bytes": String(state.retainedBytes),
            "can_go_back": false, "can_go_forward": false, "persistence": "explicit-checkpoint", "autosave": false,
            "additional_source_bytes_read": "0", "native_presented": false]
        let o = target.observation
        object["observations"] = [["observation": String(o.id), "origin_owner": String(o.originOwner),
            "origin_file": String(o.originFile), "origin_observation": String(o.originObservation),
            "path": o.path, "path_hex": o.pathHex, "encoding": o.encoding, "consistency": o.consistency,
            "extent_sha256": o.extentSHA256, "captured_range": ObservedReaderFixture.range(o.capturedRange.start, o.capturedRange.end),
            "observed_length": String(o.observedLength), "final_observed_length": o.finalObservedLength.map(String.init) as Any? ?? NSNull(),
            "capture_kind": "observed-extent", "whole_file_immutable": false, "source_reopened": false]] as [[String: Any]]
        object["observed_passages"] = [["passage": String(target.id), "observation": String(o.id),
            "update_sequence": String(target.passage.updateSequence + 1), "label": submission.label, "body": submission.body,
            "selection": ObservedReaderFixture.range(target.passage.selection.start, target.passage.selection.end),
            "passage_kind": "decoded-text"]] as [[String: Any]]
        let changed = try AtlasDeskState.decode(ObservedReaderFixture.encode(object), handle: state.owner)
        guard case .unconfirmed = submission.outcome(in: changed) else {
            preconditionFailure("A note-edit reply changed raw passage semantics")
        }
    }

    @MainActor private static func rawCloseDuringKeep(input: AtlasObservedReaderInput) async throws {
        let probe = ObservedReaderProbe(firstUTF8WindowBytes: [0xff, 0x00, 0x0d, 0x0a])
        let fixture = ObservedDeskFixture(), gate = ObservedReaderGate()
        let source = AtlasObservedReaderModel(transport: byteTransport(probe, domain: fixture.domain))
        source.pageBytes = 4; source.open(.init(input: input, project: UUID(), access: nil))
        await wait("malformed-byte source open") { !source.busy && source.page != nil }
        precondition(source.selectOriginalBytes(start: 0, end: 2, navigation: source.navigation,
            observation: source.page!.observation))
        let selected = source.byteSelectionForRetention!
        try fixture.configureBytes(selected, originalHex: "ff00")
        let desk = AtlasReadingDeskModel(transport: fixture.transport)
        fixture.blockNextKeep(gate)
        precondition(desk.keepObservedBytes(reader: source, selectionID: selected.id))
        await wait("raw import entered") { gate.entered }
        precondition(source.byteSelectionForRetention == nil, "Pending transfer disables repeated imports")
        source.close()
        precondition(probe.closedCount == 0, "Entered byte transfers retain their source owner through close")
        gate.release()
        await wait("closed raw import reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
        precondition(fixture.mutationCount == 1 && desk.state!.observedPassages[0].kind == .bytes)
        await wait("closed raw source retired") { probe.closedCount == 1 }
        let target = AtlasDeskObservedTarget(state: desk.state!, passage: desk.state!.observedPassages[0])!
        let page = try await desk.readObservedPassage(target)
        precondition(page.originalHex == "ff00" && page.text == nil && page.byteWindow?.count == 2)
        desk.close()
    }

    @MainActor private static func observedExports(_ desk: AtlasReadingDeskModel,
        fixture: ObservedDeskFixture) async throws {
        let review = AtlasDeskSourcePackTarget(state: desk.state!)
        let limits = AtlasDeskSourcePackLimits(sourceBytes: 64 * 1024)
        precondition(review.selectionCount == 1 && review.state.bookmarks.isEmpty)
        desk.exportSourcePack(review, limits: limits, path: "/chosen/observed.json", accessLease: nil)
        await wait("observed export") { !desk.busy }
        precondition(fixture.exportCount == 1 && desk.lastExport?.succeeded == true)
        precondition(desk.lastExport?.complete == true && desk.lastExport?.selectedBytes == 3)
        precondition(desk.lastExport?.includedObservedPassages == 1 && desk.lastExport?.excludedObservedPassages == 0)
        precondition(desk.notice.contains("only the selected bytes"))
        let accepted = try JSONSerialization.jsonObject(with: Data(fixture.lastExportJSON!.utf8)) as! [String: Any]
        func rejectsExport(_ object: [String: Any]) {
            rejects { _ = try AtlasDeskSourcePackReceipt.decode(ObservedReaderFixture.encode(object),
                target: review, limits: limits) }
        }
        var invalid = accepted
        invalid["pack_schema"] = "fcb.desk-source-pack/1"; rejectsExport(invalid)
        invalid = accepted; invalid["observed_passages_included"] = false; rejectsExport(invalid)
        invalid = accepted; invalid["excluded_observed_passages"] = "1"; rejectsExport(invalid)
        invalid = accepted; invalid["completeness_scope"] = "all-bookmarked-selections"; rejectsExport(invalid)
        invalid = accepted; invalid.removeValue(forKey: "completeness_scope"); rejectsExport(invalid)
        var coverage = accepted["coverage"] as! [String: Any]
        coverage.removeValue(forKey: "total_observed_passages")
        invalid = accepted; invalid["coverage"] = coverage; rejectsExport(invalid)
        coverage = accepted["coverage"] as! [String: Any]; coverage["total_observed_passages"] = "2"
        invalid = accepted; invalid["coverage"] = coverage; rejectsExport(invalid)
        coverage = accepted["coverage"] as! [String: Any]; coverage["selected_original_bytes"] = "4"
        invalid = accepted; invalid["coverage"] = coverage; rejectsExport(invalid)
        coverage = accepted["coverage"] as! [String: Any]; coverage["omitted_no_selection"] = "1"
        invalid = accepted; invalid["coverage"] = coverage; rejectsExport(invalid)
        coverage = accepted["coverage"] as! [String: Any]; coverage["exported_selections"] = "18446744073709551615"
        invalid = accepted; invalid["coverage"] = coverage; rejectsExport(invalid)

        // Earlier hosts remain interpretable only with an explicit disclosure
        // that observed passages and their notes were excluded.
        var legacy = accepted
        legacy["pack_schema"] = "fcb.desk-source-pack/1"
        legacy["coverage"] = ["total_bookmarks": "0", "exported_selections": "0", "omitted_no_selection": "0",
            "omitted_source_limit": "0", "omitted_output_limit": "0", "selected_original_bytes": "0"]
        legacy["observed_passages_included"] = false; legacy["excluded_observed_passages"] = "1"
        legacy["completeness_scope"] = "all-bookmarked-selections"; legacy["contains_source_payloads"] = false
        let old = try AtlasDeskSourcePackReceipt.decode(ObservedReaderFixture.encode(legacy), target: review, limits: limits)
        precondition(old.succeeded && old.includedObservedPassages == 0 && old.excludedObservedPassages == 1)
        precondition(old.message.contains("Excluded 1 observed passages"))
        legacy.removeValue(forKey: "observed_passages_included")
        legacy.removeValue(forKey: "excluded_observed_passages"); rejectsExport(legacy)

        // An admission failure still describes the reviewed observed snapshot,
        // with zero output and no claim that its source payload was exported.
        var refused = accepted
        refused["status"] = "error"; refused["effect"] = "none"
        refused["bytes_written"] = "0"; refused["export_bytes"] = "0"; refused["export_scalars"] = "0"
        refused["export_digest"] = NSNull(); refused["complete"] = false
        refused["contains_source_payloads"] = false; refused["error"] = ["code": "OUTPUT_LIMIT"]
        refused["coverage"] = ["total_bookmarks": "0", "total_observed_passages": "1",
            "exported_selections": "0", "omitted_no_selection": "0", "omitted_source_limit": "0",
            "omitted_output_limit": "0", "selected_original_bytes": "0"]
        let failure = try AtlasDeskSourcePackReceipt.decode(ObservedReaderFixture.encode(refused), target: review, limits: limits)
        precondition(!failure.succeeded && failure.written == 0 && failure.includedObservedPassages == 1)

        desk.exportSourcePack(review, limits: .init(sourceBytes: 0), path: "/chosen/notes-only.json", accessLease: nil)
        await wait("observed omission receipt") { !desk.busy }
        precondition(fixture.exportCount == 2 && desk.lastExport?.succeeded == true && desk.lastExport?.complete == false)
        precondition(desk.lastExport?.selectedBytes == 0 && desk.lastExport?.omittedSourceLimit == 1)
        precondition(desk.notice.contains("full notes and provenance"))

        fixture.loseNextExportReply()
        desk.exportSourcePack(review, limits: limits, path: "/chosen/lost-observed-reply.json", accessLease: nil)
        await wait("lost observed export reply") { !desk.busy }
        precondition(fixture.exportCount == 3 && desk.lastExport == nil)
        precondition(desk.notice.contains("Inspect it before retrying"), "A lost write reply must never trigger replay")
    }
}

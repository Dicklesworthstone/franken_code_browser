import Foundation
import Dispatch

/// Injects the archive service boundary. Production request admission, strict
/// wire decoding, draft review and model reconciliation remain under test.
private final class SavedTrailContextFixture: @unchecked Sendable {
    let trail = SavedTrailFixture()
    let resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var plans: [UInt64: AtlasSavedTrailContextRequest] = [:]
    private var attempts: [UInt64: UInt64] = [:]
    private var writeAttempts: [UInt64: UInt64] = [:]
    private var receipts: [UInt64: (UInt64, String)] = [:]
    private var preparations: [AtlasSavedTrailContextRequest] = []
    private var publications: [AtlasSavedTrailContextWriteRequest] = []
    private var lookups: [UInt64] = []
    private var fault: String?
    private var loseInfo = false
    private var omitInfo = false
    private var loseReceipts = false
    private var blocked: String?
    private var entered = false
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    var requests: [AtlasSavedTrailContextRequest] { locked { preparations } }
    var writes: [AtlasSavedTrailContextWriteRequest] { locked { publications } }
    var receiptReads: [UInt64] { locked { lookups } }
    var didEnter: Bool { locked { entered } }
    func next(_ fault: String) { locked { self.fault = fault } }
    func restore() { locked { loseReceipts = false; loseInfo = false; omitInfo = false } }
    func block(_ operation: String) { locked { blocked = operation; entered = false } }
    private func enter(_ operation: String) {
        precondition(!Thread.isMainThread)
        let pause = locked { let pause = blocked == operation; if pause { blocked = nil; entered = true }; return pause }
        if pause { precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
    }
    var saved: AtlasSavedTransport {
        let inner = trail.saved
        return AtlasSavedTransport(create: inner.create, run: { [self] owner, request in
            let response = inner.run(owner, request)
            switch request {
            case .open, .info:
                return locked {
                    if case .open = request {
                        plans[owner] = nil; attempts[owner] = 0; writeAttempts[owner] = 0; receipts[owner] = nil
                    }
                    if case .info = request, loseInfo { loseInfo = false; return nil }
                    guard let response else { return nil }
                    var out = trail.object(response)
                    if !omitInfo {
                        out["accepted_trail_context_generation"] = plans[owner].map { String($0.generation) as Any } ?? NSNull()
                        out["last_trail_context_attempt"] = String(attempts[owner] ?? 0)
                    }
                    out["last_trail_write_attempt"] = String(writeAttempts[owner] ?? 0)
                    out["last_trail_write_operation"] = receipts[owner].map { String($0.0) as Any } ?? NSNull()
                    return trail.base.encode(out)
                }
            default: return response
            }
        }, cancel: inner.cancel, close: inner.close, retirementFailed: inner.retirementFailed, readerDomain: inner.readerDomain)
    }
    func plan(_ request: AtlasSavedTrailContextRequest, replay: Bool = false, attempt: UInt64? = nil,
        status: String = "complete", selectionOnly: Bool = false) -> [String: Any] {
        let member = request.selection.member, range = request.selection.range
        func candidate(_ id: UInt64, _ start: UInt64, _ end: UInt64, _ label: String, _ evidence: String,
            _ rationale: String, _ distance: UInt64) -> [String: Any] {
            ["id": String(id), "required": id == 1, "original_range": ["start": String(start), "end": String(end)],
                "reference_bytes": String(end - start), "label": label, "evidence_level": evidence,
                "rationale": rationale, "distance_bytes": String(distance)]
        }
        var candidates = [candidate(1, range.start, range.end, "Your exact selection", "explicit-user-selection",
            "Explicit original-byte selection in the captured source.", 0)]
        if !selectionOnly {
            candidates.append(candidate(2, 200, 209, "Nearby e\u{301} declaration", "heuristic-outline-candidate",
                "Heuristic declaration candidate in this exact capture; no binding claim.", 0))
            candidates.append(candidate(3, 0, 32, "Earlier declaration", "heuristic-outline-candidate",
                "Nearby declaration candidate from bounded lexical extraction.", range.start > 32 ? range.start - 32 : 0))
        }
        let bytes = candidates.reduce(UInt64(0)) { $0 + UInt64($1["reference_bytes"] as! String)! }
        var out = trail.base.header(request.identity.owner, replay ? "trail-context-page" : "trail-context")
        out.merge(["context_generation": String(request.generation), "accepted_trail_context_generation": String(request.generation),
            "last_trail_context_attempt": String(attempt ?? request.generation), "member": String(member.id),
            "file_id": String(member.file), "source_revision": String(member.file),
            "path": trail.base.path(member.path.bytes, member.path.display), "source_digest": member.digest!,
            "source_bytes": String(member.observedBytes), "selection": ["start": String(range.start), "end": String(range.end)],
            "max_candidates": String(request.maxCandidates), "max_source_bytes": String(request.maxSourceBytes),
            "max_reference_bytes": String(request.maxReferenceBytes), "candidate_count": String(candidates.count),
            "reference_bytes": String(bytes), "source_verified": true, "member_bytes_read": String(member.observedBytes),
            "member_read_calls": member.observedBytes == 0 ? "0" : "1", "retained_source_payload_bytes": "0",
            "live_source_reopened": false, "archive_path_reopened": false, "semantic_complete": false,
            "scope": "selected-saved-member", "extraction_status": status, "context_complete": status == "complete" && selectionOnly,
            "readiness": "verified-capture", "selection_policy": "explicit-review-required",
            "reference_byte_basis": "sum-of-original-ranges-including-overlap", "scalar_count": NSNull(), "token_count": NSNull(),
            "extracted_candidates": selectionOnly ? "0" : "4", "duplicate_ranges": selectionOnly ? "0" : "1",
            "omitted_candidate_limit": selectionOnly ? "0" : "1", "omitted_label_limit": "0",
            "omitted_categories": ["cross-source-relationships", "markdown-section-bodies"], "candidates": candidates]) { _, new in new }
        return out
    }
    func receipt(_ request: AtlasSavedTrailContextWriteRequest, partial: Bool = false) -> [String: Any] {
        let selection = request.plan.request.selection, member = selection.member
        let rows: [[String: Any]] = request.selected.map {
            ["id": String($0.id), "original_range": ["start": String($0.range.start), "end": String($0.range.end)],
                "rationale": $0.required ? request.rationale : $0.rationale, "evidence_level": $0.evidenceLevel]
        }
        var out = trail.base.header(request.identity.owner, "trail-context-write")
        out.merge(["operation": String(request.operation), "last_trail_write_attempt": String(request.operation),
            "context_generation": String(request.plan.generation), "selected_mask": String(request.selectedMask),
            "destination": trail.base.path(Array(request.destination.utf8), request.destination),
            "mode": request.parent == nil ? "new" : "append", "parent_generation": request.parent.map { String($0.generation) as Any } ?? NSNull(),
            "parent_digest": request.parent.map { $0.digest as Any } ?? NSNull(), "parent_items": String(request.parent?.items ?? 0),
            "member": String(member.id), "file_id": String(member.file), "source_revision": String(member.file),
            "path": trail.base.path(member.path.bytes, member.path.display), "source_digest": member.digest!,
            "source_bytes": String(member.observedBytes), "selection": ["start": String(selection.range.start), "end": String(selection.range.end)],
            "title": request.title, "rationale": request.rationale, "selected_candidates": rows,
            "saved_evidence_level": "explicit-user-selection", "selection_policy": "explicit-reviewed-candidate-mask",
            "added_items": String(rows.count), "added_reference_bytes": String(request.addedReferenceBytes),
            "source_verified": true, "member_bytes_read": String(member.observedBytes), "member_read_calls": "1",
            "trail_bytes": "4096", "bytes_written": partial ? "16" : "4096", "trail_digest": String(repeating: "d", count: 64),
            "total_items": String(request.totalItems), "reference_bytes": String(request.referenceBytes),
            "effect": partial ? "destination-created-incomplete" : "complete-file-and-parent-sync-requested",
            "complete_artifact": !partial, "attach_eligible": !partial, "archive_path_reopened": false,
            "live_source_reopened": false, "source_payload_embedded": false, "trail_attached": false,
            "accepted_trail_unchanged": true, "accepted_query_unchanged": true, "source_derived_sensitive": true,
            "encrypted": false, "overwritten": false, "power_loss_qualified": false, "truncated": false,
            "error": partial ? ["code": "WRITE_INTERRUPTED", "next_action": "Inspect the selected destination."] as Any : NSNull()]) { _, new in new }
        if partial { out["status"] = "error" }
        return out
    }
    var transport: AtlasSavedTrailTransport {
        let inner = trail.trails
        return AtlasSavedTrailTransport(run: inner.run,
            write: { _, _ in preconditionFailure("context review used the single-visit writer") },
            writeReceipt: { [self] owner, operation in
                precondition(!Thread.isMainThread)
                return locked {
                    lookups.append(operation)
                    guard !loseReceipts, let value = receipts[owner], value.0 == operation else { return nil }
                    return value.1
                }
            }, prepareContext: { [self] owner, request, _ in
                enter("prepare")
                return locked {
                    precondition(owner == request.identity.owner && request.generation > (attempts[owner] ?? 0))
                    preparations.append(request); attempts[owner] = request.generation
                    let failure = fault; fault = nil
                    if failure == "prepare-rejected" { return nil }
                    plans[owner] = request
                    if failure == "prepare-info-lost" { loseInfo = true; return nil }
                    if failure == "prepare-info-missing" { omitInfo = true; return nil }
                    if failure == "prepare-lost" { return nil }
                    return trail.base.encode(plan(request))
                }
            }, contextPage: { [self] owner, generation in
                precondition(!Thread.isMainThread)
                return locked {
                    guard let request = plans[owner], request.generation == generation else { return nil }
                    return trail.base.encode(plan(request, replay: true, attempt: attempts[owner]))
                }
            }, writeContext: { [self] owner, request, _ in
                enter("write")
                return locked {
                    precondition(owner == request.identity.owner && request.operation > (writeAttempts[owner] ?? 0))
                    precondition(plans[owner]?.generation == request.plan.generation)
                    publications.append(request); writeAttempts[owner] = request.operation
                    let failure = fault; fault = nil
                    let result = trail.base.encode(receipt(request, partial: failure == "write-partial"))
                    receipts[owner] = (request.operation, result)
                    if failure == "write-unknown" { loseReceipts = true; return nil }
                    return failure == "write-lost" ? nil : result
                }
            })
    }
}

enum AtlasSavedTrailContextTests {
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<2000 { if ready() { return }; try? await Task.sleep(nanoseconds: 1_000_000) }
        preconditionFailure(message)
    }
    private static func reject(_ work: () throws -> Void) {
        do { try work(); preconditionFailure("invalid contextual trail was accepted") } catch { }
    }
    @MainActor static func run() async throws {
        let fixture = SavedTrailContextFixture(), base = fixture.trail.base
        let model = AtlasSavedRepositoryModel(transport: fixture.saved, trails: fixture.transport)
        model.open(path: "/saved/context.fcbs", accessLease: nil)
        await wait("context archive") { !model.busy }
        let source = try await model.openMember(model.members!.items[1], from: model.info!.identity,
            readerTransport: base.readerTransport())
        precondition(source.reader.selectOriginalBytes(start: 202, end: 208))
        let draft = try model.trailContextDraft(from: source)
        precondition(source.reader.selectOriginalBytes(start: 0, end: 1))
        precondition(draft.selection.range.start == 202 && draft.selection.range.end == 208,
            "new reader selection retargeted the frozen contextual draft")
        fixture.next("prepare-lost")
        let request = model.prepareTrailContext(from: source, selection: draft.selection)!
        draft.begin(request); await wait("lost context reply recovered") { !model.busy }
        draft.accept(model.trailContextPlan)
        let plan = draft.plan!
        precondition(model.trailContextIsCurrent && plan.candidates.count == 3 && draft.selectedMask == 1)
        precondition(request.maxSourceBytes == 32 * 1024 * 1024 && request.maxCandidates == 16 && request.maxReferenceBytes == 256 * 1024)
        precondition(plan.referenceBytes == 47 && draft.selectedBytes == 6 && plan.omittedCandidateLimit == 1)
        draft.select(plan.candidates[1], included: true); draft.select(plan.candidates[2], included: true)
        precondition(draft.selectedMask == 7 && draft.selectedCount == 3 && draft.selectedBytes == 47)
        draft.select(plan.candidates[0], included: false); precondition(draft.selectedMask == 7)
        precondition(model.previewTrailContext(plan.candidates[1], plan: plan, from: source))
        await wait("context range preview") { !source.reader.busy }
        precondition(source.reader.currentByteSelection?.start == 200 && source.reader.currentByteSelection?.end == 209)
        precondition(draft.selection.range.start == 202 && draft.selectedMask == 7,
            "reading an optional candidate changed the original review")

        let decode: ([String: Any]) throws -> AtlasSavedTrailContextPlan = {
            try AtlasSavedTrailContextPlan.decode(base.encode($0), request: request)
        }
        for (key, value) in [("owner", "0" as Any), ("context_generation", "2"), ("accepted_trail_context_generation", "2"),
            ("last_trail_context_attempt", "0"), ("source_digest", String(repeating: "f", count: 64)),
            ("source_verified", false), ("member_bytes_read", "208"), ("candidate_count", "2"), ("reference_bytes", "46"),
            ("semantic_complete", true), ("context_complete", true), ("scope", "live-root"), ("live_source_reopened", true),
            ("retained_source_payload_bytes", "209"), ("omitted_categories", ["markdown-section-bodies"])] {
            var invalid = fixture.plan(request); invalid[key] = value; reject { _ = try decode(invalid) }
        }
        for (key, value) in [("id", "1" as Any), ("required", true), ("evidence_level", "compiler-proven"),
            ("reference_bytes", "8"), ("original_range", ["start": "209", "end": "210"]),
            ("label", String(repeating: "x", count: 1025))] {
            var invalid = fixture.plan(request), rows = invalid["candidates"] as! [[String: Any]]
            rows[1][key] = value; invalid["candidates"] = rows; reject { _ = try decode(invalid) }
        }
        var duplicate = fixture.plan(request), duplicateRows = duplicate["candidates"] as! [[String: Any]]
        duplicateRows[2]["original_range"] = duplicateRows[1]["original_range"]
        duplicateRows[2]["reference_bytes"] = "9"; duplicate["candidates"] = duplicateRows; duplicate["reference_bytes"] = "24"
        reject { _ = try decode(duplicate) }
        let limited = try AtlasSavedTrailContextRequest(selection: draft.selection, generation: 99,
            maxReferenceBytes: 6)
        let limitedPlan = try AtlasSavedTrailContextPlan.decode(base.encode(fixture.plan(limited)), request: limited)
        reject { _ = try AtlasSavedTrailContextWriteRequest(plan: limitedPlan, operation: 1, selectedMask: 3,
            parent: nil, title: "", rationale: "", destination: "/out.fcbt") }
        let sourceLimited = try AtlasSavedTrailContextRequest(selection: draft.selection, generation: 99, maxSourceBytes: 208)
        reject { _ = try AtlasSavedTrailContextPlan.decode(base.encode(fixture.plan(sourceLimited)), request: sourceLimited) }
        for mask: UInt64 in [0, 2, 9, UInt64.max] {
            reject { _ = try AtlasSavedTrailContextWriteRequest(plan: plan, operation: 1, selectedMask: mask,
                parent: nil, title: "", rationale: "", destination: "/out.fcbt") }
        }
        for status in ["source-limit", "unsupported-language", "unsupported-encoding", "extraction-limited", "capability-unavailable",
            "invalid-provenance", "extraction-failed", "resource-limited"] {
            let only = try decode(fixture.plan(request, status: status, selectionOnly: true))
            precondition(!only.contextComplete && only.candidates.count == 1 && only.referenceBytes == 6)
        }
        let eof = try AtlasSavedTrailSelection(identity: source.archiveIdentity!, member: source.member,
            readerIdentity: source.reader.page!.identity, start: 209, end: 209)
        let bookmark = try AtlasSavedTrailContextRequest(selection: eof, generation: 90, maxReferenceBytes: 0)
        let bookmarkPlan = try AtlasSavedTrailContextPlan.decode(base.encode(fixture.plan(bookmark, selectionOnly: true)), request: bookmark)
        let bookmarkWrite = try AtlasSavedTrailContextWriteRequest(plan: bookmarkPlan, operation: 1, selectedMask: 1,
            parent: nil, title: "EOF", rationale: "", destination: "/bookmark.fcbt")
        precondition(bookmarkWrite.addedReferenceBytes == 0 && bookmarkWrite.totalItems == 1)
        let utf16 = try await model.openMember(model.members!.items[2], from: model.info!.identity,
            readerTransport: base.readerTransport())
        let utf16Selection = try AtlasSavedTrailSelection(identity: utf16.archiveIdentity!, member: utf16.member,
            readerIdentity: utf16.reader.page!.identity, start: 406, end: 414)
        let utf16Request = try AtlasSavedTrailContextRequest(selection: utf16Selection, generation: 91)
        let utf16Plan = try AtlasSavedTrailContextPlan.decode(base.encode(fixture.plan(utf16Request,
            status: "unsupported-encoding", selectionOnly: true)), request: utf16Request)
        precondition(utf16Plan.candidates[0].range.start == 406 && utf16Plan.referenceBytes == 8,
            "UTF-16 original bytes became UTF-8 or character offsets")
        utf16.reader.close()

        draft.title = "e\u{301}\0trail"; draft.rationale = "why\0é\r\n"
        fixture.next("write-lost")
        let written = model.writeTrailContext(from: source, plan: plan, selectedMask: draft.selectedMask, parent: nil,
            title: draft.title, rationale: draft.rationale, destination: "/saved/context-new.fcbt", accessLease: nil)!
        draft.submitted(written); await wait("context write receipt recovered") { !model.busy }
        draft.accept(model.trailContextWriteReceipt)
        precondition(draft.receipt?.succeeded == true && draft.closeProtectionRevision == nil)
        precondition(fixture.writes.count == 1 && fixture.receiptReads == [written.operation] && model.trailPage == nil)
        precondition(written.selected.map(\.id) == [1, 2, 3] && written.referenceBytes == 47)
        let receiptDecode: ([String: Any]) throws -> AtlasSavedTrailContextWriteReceipt = {
            try AtlasSavedTrailContextWriteReceipt.decode(base.encode($0), request: written)
        }
        for (key, value) in [("context_generation", "2" as Any), ("selected_mask", "1"), ("added_items", "1"),
            ("added_reference_bytes", "46"), ("total_items", "1"), ("source_verified", false), ("rationale", "changed"),
            ("source_payload_embedded", true), ("trail_attached", true), ("overwritten", true)] {
            var invalid = fixture.receipt(written); invalid[key] = value; reject { _ = try receiptDecode(invalid) }
        }
        var forged = fixture.receipt(written), forgedRows = forged["selected_candidates"] as! [[String: Any]]
        forgedRows[1]["rationale"] = "Compiler-proven relevance"; forged["selected_candidates"] = forgedRows
        reject { _ = try receiptDecode(forged) }
        let partialReceipt = try receiptDecode(fixture.receipt(written, partial: true))
        precondition(partialReceipt.effect == .incomplete)
        draft.select(plan.candidates[1], included: false); precondition(draft.closeProtectionRevision != nil)

        fixture.next("prepare-info-lost")
        let lost = model.prepareTrailContext(from: source, selection: draft.selection)!
        draft.begin(lost); await wait("lost preparation and info") { !model.busy }
        precondition(!model.trailContextIsCurrent && draft.validation(in: model) != nil)
        model.reloadTrailContext(); await wait("explicit context recovery") { !model.busy }
        draft.accept(model.trailContextPlan)
        precondition(model.trailContextIsCurrent && draft.plan?.generation == lost.generation && draft.selectedMask == 1)
        fixture.next("prepare-info-missing")
        let missing = model.prepareTrailContext(from: source, selection: draft.selection)!
        draft.begin(missing); await wait("missing context authority") { !model.busy }
        precondition(!model.trailContextIsCurrent && model.info?.trailContextStateKnown == false,
            "cached accepted state authorized a plan after fresh metadata omitted its authority")
        fixture.restore(); model.reloadTrailContext(); await wait("restore context metadata") { !model.busy }
        draft.accept(model.trailContextPlan)
        precondition(model.trailContextIsCurrent && draft.plan?.generation == missing.generation)
        fixture.next("prepare-rejected")
        let rejected = model.prepareTrailContext(from: source, selection: draft.selection)!
        draft.begin(rejected); await wait("rejected new context") { !model.busy }
        precondition(!model.trailContextIsCurrent && draft.validation(in: model) != nil)
        precondition(model.writeTrailContext(from: source, plan: plan, selectedMask: 1, parent: nil,
            title: "Stale", rationale: "", destination: "/stale-plan.fcbt", accessLease: nil) == nil)

        fixture.block("prepare")
        let cancelPrepare = model.prepareTrailContext(from: source, selection: draft.selection)!
        draft.begin(cancelPrepare); await wait("context extraction entered") { fixture.didEnter }
        model.cancel(); fixture.resume.signal(); await wait("canceled context drained") { !model.busy }
        draft.accept(model.trailContextPlan)
        precondition(model.trailContextIsCurrent && draft.plan?.generation == cancelPrepare.generation,
            "late accepted preparation was lost instead of reconciled")

        final class Grant { }
        var grant: Grant? = Grant(); weak var weakGrant = grant
        fixture.block("write")
        _ = model.writeTrailContext(from: source, plan: draft.plan!, selectedMask: 1, parent: nil,
            title: "Cancel", rationale: "Keep the selected bytes", destination: "/saved/context-cancel.fcbt", accessLease: grant)
        grant = nil; await wait("context writer entered") { fixture.didEnter }
        model.cancel(); precondition(weakGrant != nil && model.trailWriteCancellationRequested)
        fixture.resume.signal(); await wait("context writer drained") { !model.busy }
        await wait("context destination grant drained") { weakGrant == nil }
        precondition(model.trailContextWriteReceipt?.succeeded == true && fixture.writes.count == 2)

        fixture.next("write-unknown")
        _ = model.writeTrailContext(from: source, plan: draft.plan!, selectedMask: 1, parent: nil,
            title: "Unknown", rationale: "Review retained", destination: "/saved/context-unknown.fcbt", accessLease: nil)
        await wait("unknown context write") { !model.busy }
        precondition(!model.trailWriteOutcomeKnown && fixture.writes.count == 3)
        precondition(model.writeTrailContext(from: source, plan: draft.plan!, selectedMask: 1, parent: nil,
            title: "Unknown", rationale: "Review retained", destination: "/saved/context-unknown.fcbt", accessLease: nil) == nil)
        fixture.restore(); model.reloadTrailWriteReceipt(); await wait("recover context write") { !model.busy }
        precondition(model.trailWriteOutcomeKnown && fixture.writes.count == 3)

        model.attachTrail(path: "/saved/parent.fcbt", accessLease: nil); await wait("context parent") { !model.busy }
        let parent = AtlasSavedTrailParent(model.trailPage!)
        let append = model.writeTrailContext(from: source, plan: draft.plan!, selectedMask: 3, parent: parent,
            title: parent.title, rationale: "Append reviewed", destination: "/saved/context-child.fcbt", accessLease: nil)!
        await wait("context append") { !model.busy }
        precondition(append.totalItems == parent.items + 2 && append.referenceBytes == parent.referenceBytes + 15)
        model.attachTrail(path: "/saved/replaced.fcbt", accessLease: nil); await wait("context replaced parent") { !model.busy }
        precondition(model.writeTrailContext(from: source, plan: draft.plan!, selectedMask: 1, parent: parent,
            title: parent.title, rationale: "Stale", destination: "/saved/context-stale.fcbt", accessLease: nil) == nil)
        precondition(fixture.writes.count == 4 && !base.calls.contains("LIVE-OPEN"))
        source.reader.close(); model.close()
        print("Contextual trail review: exact plan admission, explicit masks, budgets, immutable parents, cancellation and no-replay receipts passed")
    }
}

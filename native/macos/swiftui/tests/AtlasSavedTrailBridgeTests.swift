import Foundation

@_silgen_name("fixture_saved_trail_mode") private func mode(_ value: Int32)
@_silgen_name("fixture_saved_trail_count") private func count(_ index: UInt64) -> UInt64

@main private enum AtlasSavedTrailBridgeTests {
    static func main() throws {
        let transport = AtlasSavedTrailTransport.native
        let owner = UInt64.max - 10, generation = UInt64.max - 9, reader = UInt64.max - 8
        let path = "/trail-e\u{301}.fcbt"
        let requests: [AtlasSavedTrailRequest] = [
            .attach(generation: generation, path: path), .page(generation: generation, start: 1000, limit: 24),
            .detach(generation: generation), .openReader(reader: reader, generation: generation, item: 1023)]
        for request in requests { precondition(transport.run(owner, request) == "{}") }
        precondition((0..<4).allSatisfy { count(UInt64($0)) == 1 } && count(4) == 4)
        for path in ["relative.fcbt", "/nul\0.fcbt", "/" + String(repeating: "x", count: 16_384)] {
            precondition(transport.run(owner, .attach(generation: generation, path: path)) == nil)
        }
        let invalid: [AtlasSavedTrailRequest] = [
            .attach(generation: 0, path: path), .page(generation: 0, start: 1000, limit: 24),
            .page(generation: generation, start: 1025, limit: 1), .page(generation: generation, start: 0, limit: 33),
            .page(generation: generation, start: 0, limit: 0), .detach(generation: 0),
            .openReader(reader: owner, generation: generation, item: 0),
            .openReader(reader: 0, generation: generation, item: 0),
            .openReader(reader: reader, generation: 0, item: 0),
            .openReader(reader: reader, generation: generation, item: 1024)]
        for request in invalid { precondition(transport.run(owner, request) == nil) }
        for request in requests { precondition(transport.run(0, request) == nil) }
        precondition((0..<4).allSatisfy { count(UInt64($0)) == 1 } && count(4) == 4,
            "invalid input crossed the foreign boundary")
        mode(1)
        for request in requests { precondition(transport.run(owner, request) == nil) }
        precondition(count(4) == 4, "null response must not be freed")
        for invalidMode in [Int32(2), 3, 4] {
            mode(invalidMode)
            for request in requests { precondition(transport.run(owner, request) == nil) }
        }
        precondition(count(4) == 16, "all nonnull rejected responses must be freed exactly once")
        let fixture = SavedRepositoryFixture(searchVectors: true)
        let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: Data(fixture.encode(fixture.header(owner, "info")).utf8))
        let member = try JSONDecoder().decode(AtlasSavedMember.self, from: Data(fixture.encode(fixture.memberObject(1)).utf8))
        let readerIdentity = AtlasReaderIdentity(owner: reader, file: 1, revision: 1, capturedBytes: 209,
            pathBytes: fixture.rawPath, encoding: "utf8", displayPath: member.path.display)
        let selection = try AtlasSavedTrailSelection(identity: identity, member: member,
            readerIdentity: readerIdentity, start: 202, end: 208)
        let point = try AtlasSavedTrailSelection(identity: identity, member: member,
            readerIdentity: readerIdentity, start: 209, end: 209)
        let title = "e\u{301}\0T", rationale = "why\0é\n", destination = "/write-e\u{301}.fcbt"
        let parent = AtlasSavedTrailParent(AtlasSavedTrailPage(identity: identity, generation: generation, lastAttempt: generation,
            digest: String(repeating: "a", count: 64), path: member.path, title: title, parentDigest: nil,
            total: 1, referenceBytes: 5, retainedBytes: 512, ready: 1, unavailable: 0, readCalls: 1,
            start: 0, limit: 32, items: [], next: nil))
        let new = try AtlasSavedTrailWriteRequest(selection: selection, operation: .max, parent: nil,
            title: title, rationale: rationale, destination: destination)
        let append = try AtlasSavedTrailWriteRequest(selection: point, operation: .max - 1, parent: parent,
            title: title, rationale: rationale, destination: destination)
        let empty = try AtlasSavedTrailWriteRequest(selection: selection, operation: .max - 2, parent: nil,
            title: "", rationale: "", destination: destination)
        mode(0)
        for request in [new, append, empty] { precondition(transport.write!(owner, request) == "{}") }
        precondition(transport.writeReceipt!(owner, .max) == "{}" && count(5) == 3 && count(6) == 1 && count(4) == 20)
        precondition(transport.write!(0, new) == nil && transport.write!(owner - 1, new) == nil)
        precondition(transport.writeReceipt!(0, .max) == nil && transport.writeReceipt!(owner, 0) == nil)
        precondition(count(5) == 3 && count(6) == 1)
        mode(1)
        precondition(transport.write!(owner, new) == nil && transport.writeReceipt!(owner, .max) == nil && count(4) == 20)
        for invalidMode in [Int32(2), 3, 4] {
            mode(invalidMode)
            precondition(transport.write!(owner, new) == nil && transport.writeReceipt!(owner, .max) == nil)
        }
        precondition(count(4) == 26, "every nonnull write response must be freed exactly once")
        let export = try AtlasSavedTrailExportRequest(trail: parent, operation: .max,
            destination: "/pack-e\u{301}.json", limits: AtlasSavedTrailExportLimits(selectedBytes: 4 * 1024 * 1024))
        mode(0)
        precondition(transport.export!(owner, export) == "{}" && transport.exportReceipt!(owner, .max) == "{}")
        precondition(count(7) == 1 && count(8) == 1 && count(4) == 28)
        precondition(transport.export!(0, export) == nil && transport.export!(owner - 1, export) == nil)
        precondition(transport.exportReceipt!(0, .max) == nil && transport.exportReceipt!(owner, 0) == nil)
        mode(1)
        precondition(transport.export!(owner, export) == nil && transport.exportReceipt!(owner, .max) == nil && count(4) == 28)
        for invalidMode in [Int32(2), 3, 4] {
            mode(invalidMode)
            precondition(transport.export!(owner, export) == nil && transport.exportReceipt!(owner, .max) == nil)
        }
        precondition(count(4) == 34, "every nonnull export response must be freed exactly once")
        let mixed = try AtlasSavedTrailExportRequest(trail: parent, operation: .max,
            destination: export.destination, limits: export.limits, additionalArchives: ["/extra-e\u{301}.fcbs", "/extra-é.fcbs"])
        let maximum = try AtlasSavedTrailExportRequest(trail: parent, operation: .max,
            destination: export.destination, limits: export.limits, additionalArchives: (0..<7).map { "/extra-\($0).fcbs" })
        let beforeMixed = count(9), beforeFreed = count(4), beforeLegacy = count(7)
        mode(0)
        for request in [mixed, maximum, export] {
            precondition(transport.exportWithArchives!(owner, request, AtlasSearchCancellation()) == "{}")
        }
        precondition(count(9) == beforeMixed + 3 && count(4) == beforeFreed + 3)
        precondition(transport.export!(owner, mixed) == nil && count(7) == beforeLegacy,
            "legacy export silently discarded selected archive authority")
        precondition(transport.exportWithArchives!(0, mixed, AtlasSearchCancellation()) == nil)
        precondition(transport.exportWithArchives!(owner - 1, mixed, AtlasSearchCancellation()) == nil)
        let canceled = AtlasSearchCancellation(); canceled.cancel()
        precondition(transport.exportWithArchives!(owner, mixed, canceled) == nil && count(9) == beforeMixed + 3,
            "cancellation before entry reached the foreign writer")
        mode(1)
        precondition(transport.exportWithArchives!(owner, mixed, AtlasSearchCancellation()) == nil)
        precondition(count(4) == beforeFreed + 3)
        for invalidMode in [Int32(2), 3, 4] {
            mode(invalidMode)
            precondition(transport.exportWithArchives!(owner, mixed, AtlasSearchCancellation()) == nil)
        }
        precondition(count(9) == beforeMixed + 7 && count(4) == beforeFreed + 6,
            "every nonnull mixed export response must be freed exactly once")
        let otherEntry = try JSONDecoder().decode(AtlasSavedTrailEntry.self, from: Data(fixture.encode([
            "item": "0", "archive_digest": String(repeating: "e", count: 64), "source_digest": member.digest!,
            "source_bytes": String(member.observedBytes), "path": fixture.path(member.path.bytes, member.path.display),
            "original_range": ["start": "202", "end": "208"], "rationale": "Visit another saved revision",
            "evidence": "explicit-user-selection", "readiness": "other-archive",
            "member": NSNull(), "file_id": NSNull(), "source_revision": NSNull()
        ]).utf8))
        let visit = try AtlasSavedTrailArchiveReaderRequest(trail: parent, entry: otherEntry, path: "/visit-e\u{301}.fcbs")
        let beforeVisits = count(10), beforeVisitFrees = count(4)
        mode(0)
        precondition(transport.openArchiveReader!(owner, reader, visit, AtlasSearchCancellation()) == "{}")
        precondition(count(10) == beforeVisits + 1 && count(4) == beforeVisitFrees + 1)
        for (saved, destination) in [(UInt64(0), reader), (owner - 1, reader), (owner, UInt64(0)), (owner, owner)] {
            precondition(transport.openArchiveReader!(saved, destination, visit, AtlasSearchCancellation()) == nil)
        }
        precondition(transport.openArchiveReader!(owner, reader, visit, canceled) == nil && count(10) == beforeVisits + 1)
        mode(1)
        precondition(transport.openArchiveReader!(owner, reader, visit, AtlasSearchCancellation()) == nil)
        precondition(count(4) == beforeVisitFrees + 1)
        for invalidMode in [Int32(2), 3, 4] {
            mode(invalidMode)
            precondition(transport.openArchiveReader!(owner, reader, visit, AtlasSearchCancellation()) == nil)
        }
        precondition(count(10) == beforeVisits + 5 && count(4) == beforeVisitFrees + 4)
        // Full-width operation/parent IDs, typed zero-based ordinals, embedded
        // NUL and decomposed UTF-8 text all survive the edit's length-delimited ABI.
        let editParent = AtlasSavedTrailParent(AtlasSavedTrailPage(identity: identity, generation: generation, lastAttempt: generation,
            digest: parent.digest, path: member.path, title: title, parentDigest: nil,
            total: 1024, referenceBytes: 6, retainedBytes: 512, ready: 0, unavailable: 1024, readCalls: 1,
            start: 0, limit: 32, items: [otherEntry], next: 32))
        let edits: [AtlasSavedTrailEdit] = [.rename(title), .rationale(item: 0, text: rationale),
            .move(item: 0, to: 1023), .remove(item: 0), .rename("")]
        let editRequests = try edits.map {
            try AtlasSavedTrailEditRequest(operation: .max, parent: editParent, entry: $0.item == nil ? nil : otherEntry,
                edit: $0, destination: "/edit-e\u{301}.fcbt")
        }
        let beforeEdits = count(11), beforeEditFrees = count(4)
        mode(0)
        for request in editRequests {
            precondition(transport.edit!(owner, request, AtlasSearchCancellation()) == "{}")
        }
        precondition(count(11) == beforeEdits + 5 && count(4) == beforeEditFrees + 5)
        let editRequest = editRequests[0]
        precondition(transport.edit!(0, editRequest, AtlasSearchCancellation()) == nil)
        precondition(transport.edit!(owner - 1, editRequest, AtlasSearchCancellation()) == nil)
        precondition(transport.edit!(owner, editRequest, canceled) == nil && count(11) == beforeEdits + 5)
        mode(1)
        precondition(transport.edit!(owner, editRequest, AtlasSearchCancellation()) == nil && count(4) == beforeEditFrees + 5)
        for invalidMode in [Int32(2), 3, 4] {
            mode(invalidMode)
            precondition(transport.edit!(owner, editRequest, AtlasSearchCancellation()) == nil)
        }
        precondition(count(11) == beforeEdits + 9 && count(4) == beforeEditFrees + 8,
            "every nonnull edit response must be freed exactly once")
        let contextRequest = try AtlasSavedTrailContextRequest(selection: selection, generation: generation, maxCandidates: 32)
        var contextObject = fixture.header(owner, "trail-context")
        let contextRows: [[String: Any]] = (1...32).map { index in
            let start = index == 1 ? UInt64(202) : UInt64(index - 2), end = index == 1 ? UInt64(208) : UInt64(index - 1)
            return ["id": String(index), "required": index == 1,
                "original_range": ["start": String(start), "end": String(end)], "reference_bytes": String(end - start),
                "label": "Visit \(index)", "rationale": "Reviewed exact capture range.",
                "evidence_level": index == 1 ? "explicit-user-selection" : "heuristic-outline-candidate",
                "distance_bytes": index == 1 ? "0" : String(202 - end)]
        }
        contextObject.merge(["context_generation": String(generation), "accepted_trail_context_generation": String(generation),
            "last_trail_context_attempt": String(generation), "member": "1", "file_id": "2", "source_revision": "2",
            "path": fixture.path(member.path.bytes, member.path.display), "source_digest": member.digest!, "source_bytes": "209",
            "selection": ["start": "202", "end": "208"], "max_candidates": "32", "max_source_bytes": "33554432",
            "max_reference_bytes": "262144", "candidate_count": "32", "reference_bytes": "37", "source_verified": true,
            "member_bytes_read": "209", "member_read_calls": "1", "retained_source_payload_bytes": "0",
            "live_source_reopened": false, "archive_path_reopened": false, "semantic_complete": false,
            "scope": "selected-saved-member", "readiness": "verified-capture", "selection_policy": "explicit-review-required",
            "reference_byte_basis": "sum-of-original-ranges-including-overlap", "scalar_count": NSNull(), "token_count": NSNull(),
            "extraction_status": "complete", "context_complete": true, "extracted_candidates": "31", "duplicate_ranges": "0",
            "omitted_candidate_limit": "0", "omitted_label_limit": "0",
            "omitted_categories": ["cross-source-relationships", "markdown-section-bodies"], "candidates": contextRows]) { _, new in new }
        let contextPlan = try AtlasSavedTrailContextPlan.decode(fixture.encode(contextObject), request: contextRequest)
        let contextNew = try AtlasSavedTrailContextWriteRequest(plan: contextPlan, operation: .max, selectedMask: 2_147_483_649,
            parent: nil, title: title, rationale: rationale, destination: "/context-e\u{301}.fcbt")
        let contextAppend = try AtlasSavedTrailContextWriteRequest(plan: contextPlan, operation: .max - 1, selectedMask: 2_147_483_649,
            parent: parent, title: title, rationale: rationale, destination: contextNew.destination)
        let beforeContextFrees = count(4)
        mode(0)
        precondition(transport.prepareContext!(owner, contextRequest, AtlasSearchCancellation()) == "{}")
        precondition(transport.contextPage!(owner, generation) == "{}")
        precondition(transport.writeContext!(owner, contextNew, AtlasSearchCancellation()) == "{}")
        precondition(transport.writeContext!(owner, contextAppend, AtlasSearchCancellation()) == "{}")
        precondition(count(12) == 1 && count(13) == 1 && count(14) == 2 && count(4) == beforeContextFrees + 4)
        for invalidOwner in [UInt64(0), owner - 1] {
            precondition(transport.prepareContext!(invalidOwner, contextRequest, AtlasSearchCancellation()) == nil)
            precondition(transport.writeContext!(invalidOwner, contextNew, AtlasSearchCancellation()) == nil)
        }
        precondition(transport.prepareContext!(owner, contextRequest, canceled) == nil)
        precondition(transport.writeContext!(owner, contextNew, canceled) == nil)
        precondition(transport.contextPage!(0, generation) == nil && transport.contextPage!(owner, 0) == nil)
        precondition(count(12) == 1 && count(13) == 1 && count(14) == 2)
        for invalidMode in [Int32(1), 2, 3, 4] {
            mode(invalidMode)
            precondition(transport.prepareContext!(owner, contextRequest, AtlasSearchCancellation()) == nil)
            precondition(transport.contextPage!(owner, generation) == nil)
            precondition(transport.writeContext!(owner, contextNew, AtlasSearchCancellation()) == nil)
        }
        precondition(count(12) == 5 && count(13) == 5 && count(14) == 6 && count(4) == beforeContextFrees + 13,
            "contextual transport lost response ownership or truncated its 32-bit review mask")
        print("Saved trail public-header ABI, full-width IDs, exact archive visits and edits, cancellation and response ownership fixtures passed")
    }
}

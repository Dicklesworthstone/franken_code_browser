import Foundation
import Observation

@MainActor extension AtlasPagedReaderModel {
    /// A trail stores a reference into a verified capture. Reuse the reader's
    /// readiness and exact-selection checks without the Desk payload budget.
    var canAuthorSavedTrailReference: Bool {
        canPin && (!hasTextSelectionIntent || textSelection != nil)
    }
}

/// Frozen disclosure authority for one exact archived selection. Reader IDs
/// qualify the originating capture; archived member IDs are a separate domain.
struct AtlasSavedTrailSelection: Sendable {
    let identity: AtlasSavedIdentity
    let member: AtlasSavedMember
    let readerIdentity: AtlasReaderIdentity
    let range: AtlasSavedTrailRange
    init(identity: AtlasSavedIdentity, member: AtlasSavedMember,
        readerIdentity: AtlasReaderIdentity, start: UInt64, end: UInt64) throws {
        guard member.captured, member.id < identity.members, let digest = member.digest, AtlasSavedWire.digest(digest),
              readerIdentity.owner != identity.owner, readerIdentity.pathBytes == member.path.bytes,
              readerIdentity.capturedBytes == member.observedBytes, start <= end, end <= member.observedBytes else {
            throw AtlasSavedError.invalidInput
        }
        self.identity = identity; self.member = member; self.readerIdentity = readerIdentity
        range = try AtlasSavedTrailRange(start: start, end: end)
    }
}

struct AtlasSavedTrailParent: Sendable {
    let identity: AtlasSavedIdentity
    let generation: UInt64
    let digest, title: String
    let items, referenceBytes: UInt64
    init(_ page: AtlasSavedTrailPage) {
        identity = page.identity; generation = page.generation; digest = page.digest
        title = page.title; items = page.total; referenceBytes = page.referenceBytes
    }
    func matches(_ page: AtlasSavedTrailPage) -> Bool {
        identity == page.identity && generation == page.generation && digest == page.digest &&
            title.utf8.elementsEqual(page.title.utf8) && items == page.total && referenceBytes == page.referenceBytes
    }
}

struct AtlasSavedTrailWriteRequest: Sendable {
    let selection: AtlasSavedTrailSelection
    let operation: UInt64
    let parent: AtlasSavedTrailParent?
    let title, rationale, destination: String
    var identity: AtlasSavedIdentity { selection.identity }
    var totalItems: UInt64 { (parent?.items ?? 0) + 1 }
    var referenceBytes: UInt64 { (parent?.referenceBytes ?? 0) + (selection.range.end - selection.range.start) }
    init(selection: AtlasSavedTrailSelection, operation: UInt64, parent: AtlasSavedTrailParent?,
        title: String, rationale: String, destination: String) throws {
        let (_, overflow) = (parent?.referenceBytes ?? 0)
            .addingReportingOverflow(selection.range.end - selection.range.start)
        guard operation > 0, AtlasSavedIndexBuildRequest.validDestination(destination),
              title.utf8.count <= 256, rationale.utf8.count <= 4096, !overflow else { throw AtlasSavedError.invalidInput }
        if let parent {
            guard parent.identity == selection.identity, parent.generation > 0, AtlasSavedWire.digest(parent.digest),
                  parent.items < 1024, title.utf8.elementsEqual(parent.title.utf8) else { throw AtlasSavedError.invalidInput }
        }
        self.selection = selection; self.operation = operation; self.parent = parent
        self.title = title; self.rationale = rationale; self.destination = destination
    }
}

/// The receipt describes the actual create-only write, including a canceled
/// operation which left a complete file. Reading it never repeats publication.
struct AtlasSavedTrailWriteReceipt: Sendable {
    let identity: AtlasSavedIdentity
    let operation: UInt64
    let destination: AtlasSavedPath
    let effect: AtlasSavedIndexBuildEffect
    let succeeded, sourceVerified, completeArtifact: Bool
    let trailBytes, bytesWritten, memberBytes, memberCalls: UInt64
    let digest: String?
    let totalItems, referenceBytes: UInt64?
    let errorCode, nextAction: String?

    var message: String {
        if succeeded { return "Saved a new reading trail. It contains exact source references and rationale. Open that file explicitly to follow or extend it." }
        let code = errorCode ?? "unknown outcome"
        switch effect {
        case .none: return "No new trail file was created (\(code)). Your draft remains available; choose a new filename for an explicit retry."
        case .incomplete: return "An incomplete trail remains at the selected destination (\(code)). Inspect it before retrying and choose a different new filename."
        case .fileSyncUnconfirmed: return "Complete trail bytes were written, but file synchronization was not confirmed (\(code)). The destination can be inspected explicitly."
        case .fileSyncRequested: return "Complete trail bytes were written and file synchronization was requested (\(code)). The destination can be inspected explicitly."
        case .fileAndParentSyncRequested: return "The completed trail and its parent directory were synchronized, but the operation reported \(code). The destination can be inspected explicitly."
        }
    }

    static func decode(_ json: String?, request: AtlasSavedTrailWriteRequest) throws -> Self {
        guard let json, !json.isEmpty, json.utf8.count <= 256 * 1024 else { throw AtlasSavedError.unavailable }
        do {
            let data = Data(json.utf8)
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: data)
            let selection = request.selection, member = selection.member
            guard identity == request.identity, w.schema == "fcb.saved-repository/1", w.command == "trail-write",
                  w.status == "ok" || w.status == "error", w.operation.value == request.operation,
                  w.last_trail_write_attempt.value == request.operation,
                  w.destination.bytes == Array(request.destination.utf8),
                  w.mode == (request.parent == nil ? "new" : "append"),
                  w.parent_generation.value?.value == request.parent?.generation,
                  w.parent_digest.value == request.parent?.digest, w.parent_items.value == (request.parent?.items ?? 0),
                  w.member.value == member.id, w.file_id.value == member.file, w.source_revision.value == member.file,
                  w.path.bytes == member.path.bytes, w.source_digest == member.digest,
                  w.source_bytes.value == member.observedBytes, w.selection == selection.range,
                  w.title.utf8.elementsEqual(request.title.utf8), w.rationale.utf8.elementsEqual(request.rationale.utf8),
                  !w.archive_path_reopened, !w.live_source_reopened, !w.source_payload_embedded,
                  !w.trail_attached, w.accepted_trail_unchanged, w.accepted_query_unchanged,
                  w.source_derived_sensitive, !w.encrypted, !w.overwritten, !w.power_loss_qualified, !w.truncated,
                  w.trail_bytes.value <= 4 * 1024 * 1024, w.bytes_written.value <= w.trail_bytes.value,
                  w.member_bytes_read.value <= member.observedBytes, w.member_read_calls.value <= 1_048_576 else {
                throw AtlasSavedError.invalidResponse
            }
            let succeeded = w.status == "ok", error = w.error.value
            guard succeeded == (error == nil), !succeeded ||
                    w.effect == .fileSyncRequested || w.effect == .fileAndParentSyncRequested else {
                throw AtlasSavedError.invalidResponse
            }
            if let error {
                guard !error.code.isEmpty, error.code.utf8.count <= 512,
                      error.code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }),
                      !error.next_action.isEmpty, error.next_action.utf8.count <= 4096,
                      error.next_action.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasSavedError.invalidResponse
                }
            }
            if w.source_verified {
                guard w.member_bytes_read.value == member.observedBytes,
                      (member.observedBytes == 0 && w.member_read_calls.value == 0) ||
                        (member.observedBytes > 0 && w.member_read_calls.value > 0) else { throw AtlasSavedError.invalidResponse }
            }
            let digest = w.trail_digest.value, items = w.total_items.value?.value, references = w.reference_bytes.value?.value
            if w.trail_bytes.value == 0 {
                guard digest == nil, items == nil, references == nil else { throw AtlasSavedError.invalidResponse }
            } else {
                guard w.source_verified, let digest, AtlasSavedWire.digest(digest),
                      items == request.totalItems, references == request.referenceBytes else { throw AtlasSavedError.invalidResponse }
            }
            guard w.effect != .none || w.bytes_written.value == 0,
                  w.effect == .none || (w.trail_bytes.value > 0 && digest != nil),
                  !w.effect.completeFile || (w.trail_bytes.value > 0 && w.bytes_written.value == w.trail_bytes.value),
                  w.complete_artifact == w.effect.completeFile, w.attach_eligible == w.complete_artifact,
                  !succeeded || (w.source_verified && w.complete_artifact) else { throw AtlasSavedError.invalidResponse }
            return Self(identity: identity, operation: request.operation, destination: w.destination, effect: w.effect,
                succeeded: succeeded, sourceVerified: w.source_verified, completeArtifact: w.complete_artifact,
                trailBytes: w.trail_bytes.value, bytesWritten: w.bytes_written.value,
                memberBytes: w.member_bytes_read.value, memberCalls: w.member_read_calls.value,
                digest: digest, totalItems: items, referenceBytes: references, errorCode: error?.code, nextAction: error?.next_action)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    private struct Failure: Decodable { let code, next_action: String }
    private struct Wire: Decodable {
        let schema, status, command, mode: String
        let operation, last_trail_write_attempt: AtlasSavedNumber
        let destination: AtlasSavedPath
        let parent_generation: AtlasSavedSearchOptional<AtlasSavedNumber>
        let parent_digest: AtlasSavedSearchOptional<String>
        let parent_items, member, file_id, source_revision: AtlasSavedNumber
        let path: AtlasSavedPath
        let source_digest: String
        let source_bytes: AtlasSavedNumber
        let selection: AtlasSavedTrailRange
        let title, rationale: String
        let source_verified: Bool
        let member_bytes_read, member_read_calls: AtlasSavedNumber
        let trail_bytes, bytes_written: AtlasSavedNumber
        let trail_digest: AtlasSavedSearchOptional<String>
        let total_items, reference_bytes: AtlasSavedSearchOptional<AtlasSavedNumber>
        let effect: AtlasSavedIndexBuildEffect
        let complete_artifact, attach_eligible: Bool
        let archive_path_reopened, live_source_reopened, source_payload_embedded, trail_attached: Bool
        let accepted_trail_unchanged, accepted_query_unchanged, source_derived_sensitive: Bool
        let encrypted, overwritten, power_loss_qualified, truncated: Bool
        let error: AtlasSavedSearchOptional<Failure>
    }
}

struct AtlasSavedTrailPreset: Identifiable {
    let id, label: String
    let range: AtlasSavedTrailRange
}

/// A draft owns its exact captured source and text while the user selects a
/// destination. Rejected writes and uncertain replies never erase that text.
@Observable @MainActor final class AtlasSavedTrailDraft: Identifiable {
    let id = UUID()
    let source: AtlasSavedReaderCapture
    let identity: AtlasSavedIdentity
    let readerIdentity: AtlasReaderIdentity
    let parent: AtlasSavedTrailParent?
    let presets: [AtlasSavedTrailPreset]
    var append: Bool { didSet { revision = UUID() } }
    var title = "Reading trail" { didSet { revision = UUID() } }
    var rationale = "" { didSet { revision = UUID() } }
    var startInput: String { didSet { revision = UUID() } }
    var endInput: String { didSet { revision = UUID() } }
    private(set) var submission: AtlasSavedTrailWriteRequest?
    private(set) var receipt: AtlasSavedTrailWriteReceipt?
    private var revision = UUID()

    init(source: AtlasSavedReaderCapture, parent: AtlasSavedTrailParent?) throws {
        guard let identity = source.archiveIdentity, let page = source.reader.page,
              source.reader.canAuthorSavedTrailReference, source.reader.retainedCaptureSHA256 == source.member.digest,
              page.identity.pathBytes == source.member.path.bytes,
              page.identity.capturedBytes == source.member.observedBytes else { throw AtlasSavedError.unavailable }
        self.source = source; self.identity = identity; readerIdentity = page.identity; self.parent = parent
        append = parent != nil
        var presets: [AtlasSavedTrailPreset] = []
        var initialRationale = ""
        func add(_ id: String, _ label: String, _ start: UInt64, _ end: UInt64) throws {
            guard start <= end, end <= source.member.observedBytes else { throw AtlasSavedError.invalidResponse }
            presets.append(.init(id: id, label: label, range: try .init(start: start, end: end)))
        }
        if let selected = source.reader.currentByteSelection {
            // A range may extend beyond this materialized page or split a
            // source scalar. Keep its original-byte endpoints; creating a
            // trail reference does not decode or copy the selected payload.
            try add("bytes", "Selected original byte range", selected.start, selected.end)
        }
        if source.reader.hasTextSelectionIntent {
            guard !source.reader.resolvingTextSelection, let selected = source.reader.textSelection,
                  selected.identity.matches(page.identity), selected.pageStart == page.start, selected.pageEnd == page.end else {
                throw AtlasSavedError.unavailable
            }
            try add("text", "Selected text", selected.originalStart, selected.originalEnd)
        }
        if source.reader.findIsCurrent, let selected = page.selection, source.reader.matchHex != nil {
            try add("find", "Current Find result", selected.target.start, selected.target.end)
        } else if source.reader.outlineIsCurrent, let selected = page.symbolSelection, source.reader.symbolHex != nil {
            let range = selected.target.symbol.selectedRange
            try add("outline", "Current declaration", range.start, range.end)
        } else if source.reader.referencesAreCurrent, let selected = page.referenceSelection, source.reader.referenceHex != nil {
            let range = selected.target.occurrence.range
            try add("occurrence", "Current occurrence", range.start, range.end)
        }
        if let match = source.match, source.canUseMatch { try add("saved-match", "Saved search match", match.start, match.end) }
        else if case .trail(_, _, let entry) = source.origin, source.canUseTrailRange {
            try add("saved-trail", "Saved trail range", entry.range.start, entry.range.end)
            initialRationale = entry.rationale
        } else if case .importLink(_, let link, .evidence) = source.origin {
            try add("import", "Import statement", link.evidence.start, link.evidence.end)
        } else if case .structureHit(_, _, _, _, let item, _) = source.origin {
            try add("saved-structure", "Saved declaration", item.hit.start, item.hit.end)
        }
        try add("page", "Current source page", page.start, page.end)
        try add("file", "Whole captured file", 0, source.member.observedBytes)
        try add("point", "Bookmark at page start", page.start, page.start)
        self.presets = presets
        let initial = presets[0].range
        startInput = String(initial.start); endInput = String(initial.end)
        rationale = initialRationale
    }
    var effectiveTitle: String { append ? parent?.title ?? title : title }
    var selectedParent: AtlasSavedTrailParent? { append ? parent : nil }
    var range: AtlasSavedTrailRange? {
        guard let start = AtlasReaderWire.integer(startInput), let end = AtlasReaderWire.integer(endInput),
              start <= end, end <= source.member.observedBytes else { return nil }
        return try? .init(start: start, end: end)
    }
    var closeProtectionRevision: UUID? {
        if let submission, receipt?.operation == submission.operation, receipt?.succeeded == true,
           matchesForm(submission) { return nil }
        return revision
    }
    func choose(_ preset: AtlasSavedTrailPreset) { startInput = String(preset.range.start); endInput = String(preset.range.end) }
    func validation(in model: AtlasSavedRepositoryModel) -> String? {
        guard model.canAuthorTrail(from: source), source.reader.page?.identity.matches(readerIdentity) == true else {
            return "Keep the original saved archive and source reader open to write this trail. Your draft is preserved."
        }
        guard range != nil else { return "Enter a half-open original-byte range within 0…\(source.member.observedBytes). Equal endpoints create a point bookmark." }
        if effectiveTitle.utf8.count > 256 { return "The title exceeds 256 UTF-8 bytes." }
        if rationale.utf8.count > 4096 { return "The rationale exceeds 4,096 UTF-8 bytes. Your full text remains in this draft." }
        if append {
            guard let parent, model.trailIsCurrent, let current = model.trailPage, parent.matches(current) else {
                return "The attached trail changed. Choose New trail to keep this draft, or reopen the editor for the current attachment."
            }
            if parent.items >= 1024 { return "The attached trail already has 1,024 items. Start a new trail; prior visits are never dropped." }
            if let range, parent.referenceBytes.addingReportingOverflow(range.end - range.start).overflow {
                return "The appended trail would overflow its original-byte count. Start a new trail."
            }
        }
        return nil
    }
    func selection() throws -> AtlasSavedTrailSelection {
        guard let range else { throw AtlasSavedError.invalidInput }
        return try .init(identity: identity, member: source.member, readerIdentity: readerIdentity, start: range.start, end: range.end)
    }
    func submitted(_ request: AtlasSavedTrailWriteRequest) { submission = request; receipt = nil; revision = UUID() }
    func accept(_ receipt: AtlasSavedTrailWriteReceipt?) {
        guard let receipt, receipt.operation == submission?.operation, receipt.identity == identity else { return }
        self.receipt = receipt; revision = UUID()
    }
    private func matchesForm(_ request: AtlasSavedTrailWriteRequest) -> Bool {
        request.selection.range == range && request.parent?.generation == selectedParent?.generation &&
            request.parent?.digest == selectedParent?.digest && request.title.utf8.elementsEqual(effectiveTitle.utf8) &&
            request.rationale.utf8.elementsEqual(rationale.utf8)
    }
}

/// One explicit revision of the attached trail. The host edits its retained
/// canonical document; native pages never stand in for the full item inventory.
enum AtlasSavedTrailEditKind: UInt32, Sendable {
    case rename = 0, rationale = 1, move = 2, remove = 3
    var label: String {
        switch self {
        case .rename: return "Rename reading trail"
        case .rationale: return "Edit visit rationale"
        case .move: return "Move trail visit"
        case .remove: return "Remove trail visit"
        }
    }
    var wireName: String {
        switch self {
        case .rename: return "rename"
        case .rationale: return "set-rationale"
        case .move: return "move"
        case .remove: return "remove"
        }
    }
}
enum AtlasSavedTrailEdit: Sendable {
    case rename(String)
    case rationale(item: UInt64, text: String)
    case move(item: UInt64, to: UInt64)
    case remove(item: UInt64)
    var kind: AtlasSavedTrailEditKind {
        switch self {
        case .rename: return .rename
        case .rationale: return .rationale
        case .move: return .move
        case .remove: return .remove
        }
    }
    var item: UInt64? {
        switch self {
        case .rename: return nil
        case .rationale(let item, _), .move(let item, _), .remove(let item): return item
        }
    }
    var position: UInt64? { if case .move(_, let to) = self { return to }; return nil }
    var text: String {
        switch self {
        case .rename(let title), .rationale(_, let title): return title
        case .move, .remove: return ""
        }
    }
    func matches(_ other: Self) -> Bool {
        kind == other.kind && item == other.item && position == other.position && text.utf8.elementsEqual(other.text.utf8)
    }
}
struct AtlasSavedTrailEditRequest: Sendable {
    let operation: UInt64
    let parent: AtlasSavedTrailParent
    let entry: AtlasSavedTrailEntry?
    let edit: AtlasSavedTrailEdit
    let destination: String
    let totalItems, referenceBytes: UInt64
    var identity: AtlasSavedIdentity { parent.identity }
    var title: String { edit.kind == .rename ? edit.text : parent.title }

    init(operation: UInt64, parent: AtlasSavedTrailParent, entry: AtlasSavedTrailEntry?,
        edit: AtlasSavedTrailEdit, destination: String) throws {
        guard operation > 0, parent.generation > 0, AtlasSavedWire.digest(parent.digest),
              parent.items <= 1024, parent.title.utf8.count <= 256,
              AtlasSavedIndexBuildRequest.validDestination(destination) else { throw AtlasSavedError.invalidInput }
        if let item = edit.item {
            guard let entry, entry.id == item, item < parent.items else { throw AtlasSavedError.invalidInput }
            try entry.validate(in: parent.identity)
        } else if entry != nil { throw AtlasSavedError.invalidInput }
        switch edit {
        case .rename(let title):
            guard title.utf8.count <= 256 else { throw AtlasSavedError.invalidInput }
        case .rationale(_, let rationale):
            guard rationale.utf8.count <= 4096 else { throw AtlasSavedError.invalidInput }
        case .move(_, let to):
            guard to < parent.items else { throw AtlasSavedError.invalidInput }
        case .remove: break
        }
        let removedBytes = edit.kind == .remove ? entry!.range.end - entry!.range.start : 0
        guard removedBytes <= parent.referenceBytes else { throw AtlasSavedError.invalidInput }
        self.operation = operation; self.parent = parent; self.entry = entry; self.edit = edit; self.destination = destination
        totalItems = parent.items - (edit.kind == .remove ? 1 : 0)
        referenceBytes = parent.referenceBytes - removedBytes
    }
}

/// Edit receipts share the create/append operation clock and retained receipt
/// endpoint. They prove a metadata-only transformation without claiming source
/// verification, reopening archives, or changing the accepted attachment.
struct AtlasSavedTrailEditReceipt: Sendable {
    let identity: AtlasSavedIdentity
    let operation: UInt64
    let destination: AtlasSavedPath
    let effect: AtlasSavedIndexBuildEffect
    let succeeded, completeArtifact: Bool
    let trailBytes, bytesWritten: UInt64
    let digest: String?
    let totalItems, referenceBytes: UInt64?
    let errorCode, nextAction: String?
    var message: String {
        if succeeded { return "Saved the edited reading trail to a new file. Open that file explicitly to follow it or make another edit." }
        let code = errorCode ?? "unknown outcome"
        switch effect {
        case .none: return "No edited trail file was created (\(code)). Your draft remains available; choose a new filename for an explicit retry."
        case .incomplete: return "An incomplete edited trail remains at the destination (\(code)). Inspect it and choose a different new filename."
        case .fileSyncUnconfirmed: return "Complete edited trail bytes were written, but synchronization was not confirmed (\(code)). Inspect the destination explicitly."
        case .fileSyncRequested: return "Complete edited trail bytes were written and file synchronization was requested (\(code)). Inspect the destination explicitly."
        case .fileAndParentSyncRequested: return "The edited trail and its parent directory were synchronized, but the operation reported \(code). Inspect the destination explicitly."
        }
    }
    static func decode(_ json: String?, request: AtlasSavedTrailEditRequest) throws -> Self {
        guard let json, !json.isEmpty, json.utf8.count <= 256 * 1024 else { throw AtlasSavedError.unavailable }
        do {
            let data = Data(json.utf8)
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: data)
            guard identity == request.identity, w.schema == "fcb.saved-repository/1", w.command == "trail-edit",
                  w.status == "ok" || w.status == "error", w.mode == "edit",
                  w.operation.value == request.operation, w.last_trail_write_attempt.value == request.operation,
                  w.destination.bytes == Array(request.destination.utf8),
                  w.parent_generation.value == request.parent.generation, w.parent_digest == request.parent.digest,
                  w.parent_items.value == request.parent.items, w.title.utf8.elementsEqual(request.title.utf8),
                  w.edit.kind == request.edit.kind.wireName, w.edit.ordinal.value?.value == request.edit.item,
                  w.edit.destination_ordinal.value?.value == request.edit.position,
                  sameText(w.edit.title.value, request.edit.kind == .rename ? request.edit.text : nil),
                  sameText(w.edit.rationale.value, request.edit.kind == .rationale ? request.edit.text : nil),
                  !w.source_verified, w.source_anchors_unchanged, w.member_bytes_read.value == 0, w.member_read_calls.value == 0,
                  !w.archive_path_reopened, !w.live_source_reopened, !w.source_payload_embedded,
                  !w.trail_attached, w.accepted_trail_unchanged, w.accepted_query_unchanged,
                  w.source_derived_sensitive, !w.encrypted, !w.overwritten, !w.power_loss_qualified, !w.truncated,
                  w.trail_bytes.value <= 4 * 1024 * 1024, w.bytes_written.value <= w.trail_bytes.value else {
                throw AtlasSavedError.invalidResponse
            }
            let succeeded = w.status == "ok", error = w.error.value
            guard succeeded == (error == nil), !succeeded ||
                    w.effect == .fileSyncRequested || w.effect == .fileAndParentSyncRequested else {
                throw AtlasSavedError.invalidResponse
            }
            if let error {
                guard !error.code.isEmpty, error.code.utf8.count <= 512,
                      error.code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }),
                      !error.next_action.isEmpty, error.next_action.utf8.count <= 4096,
                      error.next_action.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasSavedError.invalidResponse
                }
            }
            let digest = w.trail_digest.value, items = w.total_items.value?.value, references = w.reference_bytes.value?.value
            if w.trail_bytes.value == 0 {
                guard digest == nil, items == nil, references == nil else { throw AtlasSavedError.invalidResponse }
            } else {
                guard let digest, AtlasSavedWire.digest(digest), items == request.totalItems,
                      references == request.referenceBytes else { throw AtlasSavedError.invalidResponse }
            }
            guard w.effect != .none || w.bytes_written.value == 0,
                  w.effect == .none || (w.trail_bytes.value > 0 && digest != nil),
                  !w.effect.completeFile || (w.trail_bytes.value > 0 && w.bytes_written.value == w.trail_bytes.value),
                  w.complete_artifact == w.effect.completeFile, w.attach_eligible == w.complete_artifact,
                  !succeeded || w.complete_artifact else { throw AtlasSavedError.invalidResponse }
            return Self(identity: identity, operation: request.operation, destination: w.destination, effect: w.effect,
                succeeded: succeeded, completeArtifact: w.complete_artifact, trailBytes: w.trail_bytes.value,
                bytesWritten: w.bytes_written.value, digest: digest, totalItems: items, referenceBytes: references,
                errorCode: error?.code, nextAction: error?.next_action)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    private static func sameText(_ actual: String?, _ expected: String?) -> Bool {
        switch (actual, expected) {
        case (nil, nil): return true
        case (let actual?, let expected?): return actual.utf8.elementsEqual(expected.utf8)
        default: return false
        }
    }
    private struct Failure: Decodable { let code, next_action: String }
    private struct Edit: Decodable {
        let kind: String
        let ordinal, destination_ordinal: AtlasSavedSearchOptional<AtlasSavedNumber>
        let title, rationale: AtlasSavedSearchOptional<String>
    }
    private struct Wire: Decodable {
        let schema, status, command, mode, title: String
        let operation, last_trail_write_attempt, parent_generation, parent_items: AtlasSavedNumber
        let destination: AtlasSavedPath
        let parent_digest: String
        let edit: Edit
        let source_verified, source_anchors_unchanged: Bool
        let member_bytes_read, member_read_calls, trail_bytes, bytes_written: AtlasSavedNumber
        let trail_digest: AtlasSavedSearchOptional<String>
        let total_items, reference_bytes: AtlasSavedSearchOptional<AtlasSavedNumber>
        let effect: AtlasSavedIndexBuildEffect
        let complete_artifact, attach_eligible: Bool
        let archive_path_reopened, live_source_reopened, source_payload_embedded, trail_attached: Bool
        let accepted_trail_unchanged, accepted_query_unchanged, source_derived_sensitive: Bool
        let encrypted, overwritten, power_loss_qualified, truncated: Bool
        let error: AtlasSavedSearchOptional<Failure>
    }
}

@Observable @MainActor final class AtlasSavedTrailEditDraft: Identifiable {
    let id = UUID()
    let parent: AtlasSavedTrailParent
    let entry: AtlasSavedTrailEntry?
    let kind: AtlasSavedTrailEditKind
    var text: String { didSet { revision = UUID() } }
    var positionInput: String { didSet { revision = UUID() } }
    private(set) var submission: AtlasSavedTrailEditRequest?
    private(set) var receipt: AtlasSavedTrailEditReceipt?
    private var revision = UUID()

    init(page: AtlasSavedTrailPage, entry: AtlasSavedTrailEntry?, kind: AtlasSavedTrailEditKind) throws {
        if kind == .rename {
            guard entry == nil else { throw AtlasSavedError.invalidInput }
        } else {
            guard let entry, page.items.contains(where: { $0.matches(entry) }) else { throw AtlasSavedError.invalidInput }
        }
        parent = AtlasSavedTrailParent(page); self.entry = entry; self.kind = kind
        text = kind == .rename ? page.title : entry?.rationale ?? ""
        positionInput = String((entry?.id ?? 0) + 1)
    }
    func edit() throws -> AtlasSavedTrailEdit {
        switch kind {
        case .rename: return .rename(text)
        case .rationale:
            guard let entry else { throw AtlasSavedError.invalidInput }
            return .rationale(item: entry.id, text: text)
        case .move:
            guard let entry, let position = AtlasReaderWire.integer(positionInput), position > 0,
                  position <= parent.items else { throw AtlasSavedError.invalidInput }
            return .move(item: entry.id, to: position - 1)
        case .remove:
            guard let entry else { throw AtlasSavedError.invalidInput }
            return .remove(item: entry.id)
        }
    }
    var closeProtectionRevision: UUID? {
        if let submission, receipt?.operation == submission.operation, receipt?.succeeded == true,
           let edit = try? edit(), submission.edit.matches(edit) { return nil }
        return revision
    }
    func validation(in model: AtlasSavedRepositoryModel) -> String? {
        guard model.trailIsCurrent, let current = model.trailPage, parent.matches(current) else {
            return "The attached trail changed. Your draft is preserved; reopen the editor for the current trail before saving."
        }
        guard model.canEditTrail else { return "Keep this saved archive open and wait for the current operation to finish. Your draft is preserved." }
        if kind == .rename && text.utf8.count > 256 { return "The title exceeds 256 UTF-8 bytes. Your full text remains in this draft." }
        if kind == .rationale && text.utf8.count > 4096 { return "The rationale exceeds 4,096 UTF-8 bytes. Your full text remains in this draft." }
        if (try? edit()) == nil { return "Enter the visit's final position from 1 through \(parent.items)." }
        return nil
    }
    func submitted(_ request: AtlasSavedTrailEditRequest) { submission = request; receipt = nil; revision = UUID() }
    func accept(_ receipt: AtlasSavedTrailEditReceipt?) {
        guard let receipt, receipt.operation == submission?.operation, receipt.identity == parent.identity else { return }
        self.receipt = receipt; revision = UUID()
    }
}

/// Context suggestions are qualified source ranges, never generated claims
/// about behavior. Only the reviewed rows become explicit FCBT selections.
struct AtlasSavedTrailContextRequest: Sendable {
    let selection: AtlasSavedTrailSelection
    let generation, maxCandidates, maxSourceBytes, maxReferenceBytes: UInt64
    var identity: AtlasSavedIdentity { selection.identity }
    init(selection: AtlasSavedTrailSelection, generation: UInt64, maxCandidates: UInt64 = 16,
        maxSourceBytes: UInt64 = 32 * 1024 * 1024, maxReferenceBytes: UInt64 = 256 * 1024) throws {
        guard generation > 0, (1...32).contains(maxCandidates), (1...32 * 1024 * 1024).contains(maxSourceBytes),
              maxReferenceBytes <= 64 * 1024 * 1024,
              selection.range.end - selection.range.start <= maxReferenceBytes else { throw AtlasSavedError.invalidInput }
        self.selection = selection; self.generation = generation; self.maxCandidates = maxCandidates
        self.maxSourceBytes = maxSourceBytes; self.maxReferenceBytes = maxReferenceBytes
    }
}

struct AtlasSavedTrailContextCandidate: Decodable, Sendable, Identifiable {
    let id, referenceBytes, distanceBytes: UInt64
    let required: Bool
    let range: AtlasSavedTrailRange
    let label, evidenceLevel, rationale: String
    var mask: UInt64 { UInt64(1) << (id - 1) }
    var evidenceLabel: String {
        switch evidenceLevel {
        case "explicit-user-selection": return "Explicit selection"
        case "heuristic-outline-candidate": return "Heuristic declaration"
        case "fmd-heading": return "Markdown heading"
        default: return evidenceLevel
        }
    }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasSavedNumber.self, forKey: .id).value
        referenceBytes = try c.decode(AtlasSavedNumber.self, forKey: .reference_bytes).value
        distanceBytes = try c.decode(AtlasSavedNumber.self, forKey: .distance_bytes).value
        required = try c.decode(Bool.self, forKey: .required)
        range = try c.decode(AtlasSavedTrailRange.self, forKey: .original_range)
        label = try c.decode(String.self, forKey: .label)
        evidenceLevel = try c.decode(String.self, forKey: .evidence_level)
        rationale = try c.decode(String.self, forKey: .rationale)
        guard (1...32).contains(id), referenceBytes == range.end - range.start,
              label.utf8.count <= 1024, rationale.utf8.count <= 256,
              ["explicit-user-selection", "heuristic-outline-candidate", "fmd-heading"].contains(evidenceLevel) else {
            throw AtlasSavedError.invalidResponse
        }
    }
    enum CodingKeys: CodingKey { case id, required, original_range, reference_bytes, label, evidence_level, rationale, distance_bytes }
}

enum AtlasSavedTrailContextStatus: String, Decodable, Sendable {
    case complete, sourceLimit = "source-limit", unsupportedLanguage = "unsupported-language"
    case unsupportedEncoding = "unsupported-encoding", extractionLimited = "extraction-limited"
    case capabilityUnavailable = "capability-unavailable", invalidProvenance = "invalid-provenance"
    case extractionFailed = "extraction-failed", resourceLimited = "resource-limited"
    var label: String {
        switch self {
        case .complete: return "Completed the admitted source extraction"
        case .sourceLimit: return "Source exceeds the contextual analysis allowance"
        case .unsupportedLanguage: return "No qualified declaration extractor for this source"
        case .unsupportedEncoding: return "The source encoding is unavailable to this extractor"
        case .extractionLimited: return "Declaration extraction reached its work allowance"
        case .capabilityUnavailable: return "Context extraction is unavailable in this build"
        case .invalidProvenance: return "Context ranges could not establish exact provenance"
        case .extractionFailed: return "Context extraction failed; the explicit selection remains available"
        case .resourceLimited: return "Context extraction could not obtain its memory allowance"
        }
    }
}

struct AtlasSavedTrailContextPlan: Sendable {
    let request: AtlasSavedTrailContextRequest
    let lastAttempt, referenceBytes, memberBytesRead, memberReadCalls: UInt64
    let status: AtlasSavedTrailContextStatus
    let contextComplete: Bool
    let extractedCandidates, duplicateRanges, omittedCandidateLimit, omittedLabelLimit: UInt64
    let omittedCategories: [String]
    let candidates: [AtlasSavedTrailContextCandidate]
    var generation: UInt64 { request.generation }
    var identity: AtlasSavedIdentity { request.identity }
    var validMask: UInt64 { (UInt64(1) << UInt64(candidates.count)) - 1 }
    func selected(_ mask: UInt64) throws -> [AtlasSavedTrailContextCandidate] {
        guard mask & 1 == 1, mask & ~validMask == 0 else { throw AtlasSavedError.invalidInput }
        return candidates.filter { mask & $0.mask != 0 }
    }
    func referenceBytes(for mask: UInt64) throws -> UInt64 {
        var sum: UInt64 = 0
        for candidate in try selected(mask) {
            let addition = sum.addingReportingOverflow(candidate.referenceBytes)
            guard !addition.overflow else { throw AtlasSavedError.invalidInput }
            sum = addition.partialValue
        }
        return sum
    }

    static func decode(_ json: String?, request: AtlasSavedTrailContextRequest, replay: Bool = false) throws -> Self {
        let data = try AtlasSavedWire.admit(json, handle: request.identity.owner,
            command: replay ? "trail-context-page" : "trail-context", identity: request.identity)
        struct Wire: Decodable {
            let context_generation, accepted_trail_context_generation, last_trail_context_attempt: AtlasSavedNumber
            let member, file_id, source_revision, source_bytes: AtlasSavedNumber
            let path: AtlasSavedPath
            let source_digest: String
            let selection: AtlasSavedTrailRange
            let max_candidates, max_source_bytes, max_reference_bytes, candidate_count, reference_bytes: AtlasSavedNumber
            let source_verified: Bool
            let member_bytes_read, member_read_calls, retained_source_payload_bytes: AtlasSavedNumber
            let live_source_reopened, archive_path_reopened, semantic_complete: Bool
            let scope, readiness, selection_policy, reference_byte_basis: String
            let scalar_count, token_count: AtlasSavedSearchOptional<AtlasSavedNumber>
            let extraction_status: AtlasSavedTrailContextStatus
            let context_complete: Bool
            let extracted_candidates, duplicate_ranges, omitted_candidate_limit, omitted_label_limit: AtlasSavedNumber
            let omitted_categories: [String]
            let candidates: [AtlasSavedTrailContextCandidate]
        }
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data), selection = request.selection, member = selection.member
            guard w.context_generation.value == request.generation,
                  w.accepted_trail_context_generation.value == request.generation,
                  w.last_trail_context_attempt.value >= request.generation,
                  replay || w.last_trail_context_attempt.value == request.generation,
                  w.member.value == member.id, w.file_id.value == member.file, w.source_revision.value == member.file,
                  w.source_bytes.value == member.observedBytes, member.observedBytes <= request.maxSourceBytes,
                  w.path.bytes == member.path.bytes,
                  w.source_digest == member.digest, w.selection == selection.range,
                  w.max_candidates.value == request.maxCandidates, w.max_source_bytes.value == request.maxSourceBytes,
                  w.max_reference_bytes.value == request.maxReferenceBytes,
                  !w.candidates.isEmpty, UInt64(w.candidates.count) <= request.maxCandidates,
                  w.candidate_count.value == UInt64(w.candidates.count), w.source_verified,
                  w.member_bytes_read.value == member.observedBytes,
                  (member.observedBytes == 0 && w.member_read_calls.value == 0) ||
                    (member.observedBytes > 0 && (1...1_048_576).contains(w.member_read_calls.value)),
                  w.retained_source_payload_bytes.value == 0, !w.live_source_reopened, !w.archive_path_reopened,
                  !w.semantic_complete, w.scope == "selected-saved-member",
                  w.readiness == "verified-capture", w.selection_policy == "explicit-review-required",
                  w.reference_byte_basis == "sum-of-original-ranges-including-overlap",
                  w.scalar_count.value == nil, w.token_count.value == nil,
                  w.omitted_categories == ["cross-source-relationships", "markdown-section-bodies"],
                  w.context_complete == (w.extraction_status == .complete &&
                    w.omitted_candidate_limit.value == 0 && w.omitted_label_limit.value == 0),
                  w.extracted_candidates.value <= 4096, w.duplicate_ranges.value <= 4096,
                  w.omitted_candidate_limit.value <= 4096, w.omitted_label_limit.value <= 4096 else {
                throw AtlasSavedError.invalidResponse
            }
            var references: UInt64 = 0
            var ranges: Set<String> = []
            for (index, candidate) in w.candidates.enumerated() {
                guard candidate.id == UInt64(index + 1), candidate.required == (index == 0),
                      candidate.range.end <= member.observedBytes,
                      ranges.insert("\(candidate.range.start):\(candidate.range.end)").inserted else { throw AtlasSavedError.invalidResponse }
                if index == 0 {
                    guard candidate.range == selection.range, candidate.distanceBytes == 0,
                          candidate.evidenceLevel == "explicit-user-selection" else { throw AtlasSavedError.invalidResponse }
                } else {
                    guard candidate.range.start < candidate.range.end,
                          candidate.evidenceLevel != "explicit-user-selection" else { throw AtlasSavedError.invalidResponse }
                }
                let addition = references.addingReportingOverflow(candidate.referenceBytes)
                guard !addition.overflow else { throw AtlasSavedError.invalidResponse }
                references = addition.partialValue
            }
            guard references == w.reference_bytes.value else { throw AtlasSavedError.invalidResponse }
            return Self(request: request, lastAttempt: w.last_trail_context_attempt.value,
                referenceBytes: references, memberBytesRead: w.member_bytes_read.value, memberReadCalls: w.member_read_calls.value,
                status: w.extraction_status, contextComplete: w.context_complete,
                extractedCandidates: w.extracted_candidates.value, duplicateRanges: w.duplicate_ranges.value,
                omittedCandidateLimit: w.omitted_candidate_limit.value, omittedLabelLimit: w.omitted_label_limit.value,
                omittedCategories: w.omitted_categories, candidates: w.candidates)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
}

struct AtlasSavedTrailContextWriteRequest: Sendable {
    let plan: AtlasSavedTrailContextPlan
    let operation, selectedMask, addedReferenceBytes, referenceBytes, totalItems: UInt64
    let parent: AtlasSavedTrailParent?
    let title, rationale, destination: String
    let selected: [AtlasSavedTrailContextCandidate]
    var identity: AtlasSavedIdentity { plan.identity }
    init(plan: AtlasSavedTrailContextPlan, operation: UInt64, selectedMask: UInt64,
        parent: AtlasSavedTrailParent?, title: String, rationale: String, destination: String) throws {
        let selected = try plan.selected(selectedMask)
        let added = try plan.referenceBytes(for: selectedMask)
        let sum = (parent?.referenceBytes ?? 0).addingReportingOverflow(added)
        let total = (parent?.items ?? 0).addingReportingOverflow(UInt64(selected.count))
        guard operation > 0, title.utf8.count <= 256, rationale.utf8.count <= 4096,
              AtlasSavedIndexBuildRequest.validDestination(destination), !sum.overflow, !total.overflow,
              total.partialValue <= 1024, added <= plan.request.maxReferenceBytes else { throw AtlasSavedError.invalidInput }
        if let parent {
            guard parent.identity == plan.identity, parent.generation > 0, AtlasSavedWire.digest(parent.digest),
                  parent.title.utf8.elementsEqual(title.utf8) else { throw AtlasSavedError.invalidInput }
        }
        self.plan = plan; self.operation = operation; self.selectedMask = selectedMask; self.parent = parent
        self.title = title; self.rationale = rationale; self.destination = destination; self.selected = selected
        addedReferenceBytes = added; referenceBytes = sum.partialValue; totalItems = total.partialValue
    }
}

/// One effect receipt for the reviewed batch. Candidate identity and rationale
/// are checked again; a successful unrelated write cannot clear this draft.
struct AtlasSavedTrailContextWriteReceipt: Sendable {
    let identity: AtlasSavedIdentity
    let operation: UInt64
    let destination: AtlasSavedPath
    let effect: AtlasSavedIndexBuildEffect
    let succeeded, sourceVerified, completeArtifact: Bool
    let trailBytes, bytesWritten, memberBytes, memberCalls: UInt64
    let digest: String?
    let totalItems, referenceBytes: UInt64?
    let errorCode, nextAction: String?
    var message: String {
        if succeeded { return "Saved the reviewed contextual trail. Open the new file to follow its exact source visits." }
        let code = errorCode ?? "unknown outcome"
        switch effect {
        case .none: return "No new trail was created (\(code)). The reviewed choices remain in this draft."
        case .incomplete: return "An incomplete trail remains at the destination (\(code)). Inspect it and choose a different filename for another write."
        case .fileSyncUnconfirmed: return "Complete trail bytes were written, but synchronization is unconfirmed (\(code)). Inspect the selected file explicitly."
        case .fileSyncRequested: return "Complete trail bytes were written and synchronization was requested (\(code)). Inspect the selected file explicitly."
        case .fileAndParentSyncRequested: return "The completed trail and its parent were synchronized, but the writer reported \(code). Inspect the selected file explicitly."
        }
    }
    static func decode(_ json: String?, request: AtlasSavedTrailContextWriteRequest) throws -> Self {
        guard let json, !json.isEmpty, json.utf8.count <= 256 * 1024 else { throw AtlasSavedError.unavailable }
        struct Selected: Decodable {
            let id: AtlasSavedNumber
            let original_range: AtlasSavedTrailRange
            let rationale, evidence_level: String
        }
        struct Failure: Decodable { let code, next_action: String }
        struct Wire: Decodable {
            let schema, status, command, mode: String
            let operation, last_trail_write_attempt, context_generation, selected_mask: AtlasSavedNumber
            let destination: AtlasSavedPath
            let parent_generation: AtlasSavedSearchOptional<AtlasSavedNumber>
            let parent_digest: AtlasSavedSearchOptional<String>
            let parent_items, member, file_id, source_revision, source_bytes: AtlasSavedNumber
            let path: AtlasSavedPath
            let source_digest: String
            let selection: AtlasSavedTrailRange
            let title, rationale, saved_evidence_level, selection_policy: String
            let selected_candidates: [Selected]
            let added_items, added_reference_bytes: AtlasSavedNumber
            let source_verified: Bool
            let member_bytes_read, member_read_calls, trail_bytes, bytes_written: AtlasSavedNumber
            let trail_digest: AtlasSavedSearchOptional<String>
            let total_items, reference_bytes: AtlasSavedSearchOptional<AtlasSavedNumber>
            let effect: AtlasSavedIndexBuildEffect
            let complete_artifact, attach_eligible, archive_path_reopened, live_source_reopened: Bool
            let source_payload_embedded, trail_attached, accepted_trail_unchanged, accepted_query_unchanged: Bool
            let source_derived_sensitive, encrypted, overwritten, power_loss_qualified, truncated: Bool
            let error: AtlasSavedSearchOptional<Failure>
        }
        do {
            let data = Data(json.utf8), w = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: data)
            let selection = request.plan.request.selection, member = selection.member
            guard identity == request.identity, w.schema == "fcb.saved-repository/1", w.command == "trail-context-write",
                  w.status == "ok" || w.status == "error", w.operation.value == request.operation,
                  w.last_trail_write_attempt.value == request.operation,
                  w.context_generation.value == request.plan.generation, w.selected_mask.value == request.selectedMask,
                  w.destination.bytes == Array(request.destination.utf8), w.mode == (request.parent == nil ? "new" : "append"),
                  w.parent_generation.value?.value == request.parent?.generation,
                  w.parent_digest.value == request.parent?.digest, w.parent_items.value == (request.parent?.items ?? 0),
                  w.member.value == member.id, w.file_id.value == member.file, w.source_revision.value == member.file,
                  w.path.bytes == member.path.bytes, w.source_digest == member.digest,
                  w.source_bytes.value == member.observedBytes, w.selection == selection.range,
                  w.title.utf8.elementsEqual(request.title.utf8), w.rationale.utf8.elementsEqual(request.rationale.utf8),
                  w.saved_evidence_level == "explicit-user-selection", w.selection_policy == "explicit-reviewed-candidate-mask",
                  w.added_items.value == UInt64(request.selected.count), w.added_reference_bytes.value == request.addedReferenceBytes,
                  w.selected_candidates.count == request.selected.count,
                  !w.archive_path_reopened, !w.live_source_reopened, !w.source_payload_embedded,
                  !w.trail_attached, w.accepted_trail_unchanged, w.accepted_query_unchanged,
                  w.source_derived_sensitive, !w.encrypted, !w.overwritten, !w.power_loss_qualified, !w.truncated,
                  w.trail_bytes.value <= 4 * 1024 * 1024, w.bytes_written.value <= w.trail_bytes.value,
                  w.member_bytes_read.value <= member.observedBytes, w.member_read_calls.value <= 1_048_576 else {
                throw AtlasSavedError.invalidResponse
            }
            for (actual, expected) in zip(w.selected_candidates, request.selected) {
                let rationale = expected.required ? request.rationale : expected.rationale
                guard actual.id.value == expected.id, actual.original_range == expected.range,
                      actual.evidence_level == expected.evidenceLevel,
                      actual.rationale.utf8.elementsEqual(rationale.utf8) else { throw AtlasSavedError.invalidResponse }
            }
            let succeeded = w.status == "ok", error = w.error.value
            guard succeeded == (error == nil), !succeeded ||
                    w.effect == .fileSyncRequested || w.effect == .fileAndParentSyncRequested else {
                throw AtlasSavedError.invalidResponse
            }
            if let error {
                guard !error.code.isEmpty, error.code.utf8.count <= 512,
                      error.code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }),
                      !error.next_action.isEmpty, error.next_action.utf8.count <= 4096,
                      error.next_action.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasSavedError.invalidResponse
                }
            }
            if w.source_verified {
                guard w.member_bytes_read.value == member.observedBytes,
                      (member.observedBytes == 0 && w.member_read_calls.value == 0) ||
                        (member.observedBytes > 0 && w.member_read_calls.value > 0) else { throw AtlasSavedError.invalidResponse }
            }
            let digest = w.trail_digest.value, items = w.total_items.value?.value, references = w.reference_bytes.value?.value
            if w.trail_bytes.value == 0 {
                guard digest == nil, items == nil, references == nil else { throw AtlasSavedError.invalidResponse }
            } else {
                guard w.source_verified, let digest, AtlasSavedWire.digest(digest), items == request.totalItems,
                      references == request.referenceBytes else { throw AtlasSavedError.invalidResponse }
            }
            guard w.effect != .none || w.bytes_written.value == 0,
                  w.effect == .none || (w.trail_bytes.value > 0 && digest != nil),
                  !w.effect.completeFile || (w.trail_bytes.value > 0 && w.bytes_written.value == w.trail_bytes.value),
                  w.complete_artifact == w.effect.completeFile, w.attach_eligible == w.complete_artifact,
                  !succeeded || (w.source_verified && w.complete_artifact) else { throw AtlasSavedError.invalidResponse }
            return Self(identity: identity, operation: request.operation, destination: w.destination, effect: w.effect,
                succeeded: succeeded, sourceVerified: w.source_verified, completeArtifact: w.complete_artifact,
                trailBytes: w.trail_bytes.value, bytesWritten: w.bytes_written.value,
                memberBytes: w.member_bytes_read.value, memberCalls: w.member_read_calls.value,
                digest: digest, totalItems: items, referenceBytes: references, errorCode: error?.code, nextAction: error?.next_action)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
}

/// The sheet freezes the reader selection before background extraction. Only
/// the user's explicit review adds optional rows; no row is silently dropped.
@Observable @MainActor final class AtlasSavedTrailContextDraft: Identifiable {
    let id = UUID()
    let source: AtlasSavedReaderCapture
    let selection: AtlasSavedTrailSelection
    let parent: AtlasSavedTrailParent?
    var append: Bool { didSet { revision = UUID() } }
    var title = "Contextual reading trail" { didSet { revision = UUID() } }
    var rationale: String { didSet { revision = UUID() } }
    private(set) var selectedMask: UInt64 = 1
    private(set) var preparation: AtlasSavedTrailContextRequest?
    private(set) var plan: AtlasSavedTrailContextPlan?
    private(set) var submission: AtlasSavedTrailContextWriteRequest?
    private(set) var receipt: AtlasSavedTrailContextWriteReceipt?
    private var revision = UUID()
    init(source: AtlasSavedReaderCapture, parent: AtlasSavedTrailParent?) throws {
        let seed = try AtlasSavedTrailDraft(source: source, parent: parent)
        self.source = source; selection = try seed.selection(); self.parent = parent
        append = parent != nil; rationale = seed.rationale
    }
    var selectedParent: AtlasSavedTrailParent? { append ? parent : nil }
    var effectiveTitle: String { append ? parent?.title ?? title : title }
    var selectedBytes: UInt64? { try? plan?.referenceBytes(for: selectedMask) }
    var selectedCount: Int { (try? plan?.selected(selectedMask).count) ?? 0 }
    var closeProtectionRevision: UUID? {
        if let submission, receipt?.operation == submission.operation, receipt?.succeeded == true, matches(submission) { return nil }
        return revision
    }
    func begin(_ request: AtlasSavedTrailContextRequest) {
        preparation = request; revision = UUID()
    }
    func accept(_ plan: AtlasSavedTrailContextPlan?) {
        guard let plan, plan.generation == preparation?.generation, plan.identity == selection.identity,
              plan.request.selection.range == selection.range else { return }
        if self.plan?.generation != plan.generation { selectedMask = 1 }
        self.plan = plan; revision = UUID()
    }
    func select(_ candidate: AtlasSavedTrailContextCandidate, included: Bool) {
        guard plan?.candidates.contains(where: { $0.id == candidate.id && $0.range == candidate.range }) == true,
              !candidate.required else { return }
        if included { selectedMask |= candidate.mask } else { selectedMask &= ~candidate.mask }
        revision = UUID()
    }
    func validation(in model: AtlasSavedRepositoryModel) -> String? {
        guard model.canWriteTrailContext(from: source), let plan,
              model.trailContextIsCurrent, model.trailContextPlan?.generation == plan.generation,
              plan.generation == preparation?.generation,
              source.reader.page?.identity.matches(selection.readerIdentity) == true else {
            return "Keep this saved source open and prepare a verified contextual plan before saving. Your choices remain in this draft."
        }
        guard effectiveTitle.utf8.count <= 256 else { return "The title exceeds 256 UTF-8 bytes." }
        guard rationale.utf8.count <= 4096 else { return "The selection rationale exceeds 4,096 UTF-8 bytes." }
        guard let bytes = selectedBytes, bytes <= plan.request.maxReferenceBytes else {
            return "The reviewed ranges exceed the \(plan.request.maxReferenceBytes)-byte allowance. Deselect optional visits; each overlapping range counts in full."
        }
        if append {
            guard let parent, model.trailIsCurrent, let current = model.trailPage, parent.matches(current) else {
                return "The attached trail changed. Choose New trail or reopen this editor for the current parent."
            }
            if parent.items > 1024 - UInt64(selectedCount) { return "These visits would exceed the trail's 1,024-item limit. Choose New trail." }
            if parent.referenceBytes.addingReportingOverflow(bytes).overflow { return "The combined trail's byte count would overflow. Choose New trail." }
        }
        return nil
    }
    func submitted(_ request: AtlasSavedTrailContextWriteRequest) { submission = request; receipt = nil; revision = UUID() }
    func accept(_ receipt: AtlasSavedTrailContextWriteReceipt?) {
        guard let receipt, receipt.operation == submission?.operation, receipt.identity == selection.identity else { return }
        self.receipt = receipt; revision = UUID()
    }
    func matches(_ request: AtlasSavedTrailContextWriteRequest) -> Bool {
        request.plan.generation == plan?.generation && request.selectedMask == selectedMask &&
            request.parent?.generation == selectedParent?.generation && request.parent?.digest == selectedParent?.digest &&
            request.title.utf8.elementsEqual(effectiveTitle.utf8) && request.rationale.utf8.elementsEqual(rationale.utf8)
    }
}

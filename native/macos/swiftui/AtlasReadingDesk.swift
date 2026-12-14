import Foundation

enum AtlasReadingDeskError: Error, Sendable {
    case unavailable, invalidInput, invalidNote, staleNote, staleReattachment, staleExport, invalidResponse, canceled, engine(String)
    var message: String {
        switch self {
        case .unavailable: return "The reading desk could not admit this operation."
        case .invalidInput: return "Choose a valid file, byte range or bookmark label (up to 256 UTF-8 bytes)."
        case .invalidNote: return "Use a nonempty label up to 256 UTF-8 bytes without NUL, and note text up to 16 KiB."
        case .staleNote: return "The original source range or saved note version has changed. Your draft is preserved; reopen the current note or choose a current range before saving."
        case .staleReattachment: return "The saved note or selected destination changed after confirmation. Select the current range and review the reattachment again."
        case .staleExport: return "The reading desk changed after export review. Review the current bookmarks, notes and source budget before exporting again. No export request was sent."
        case .invalidResponse: return "The reading desk response could not be verified. Reload its accepted state before continuing."
        case .canceled: return "The operation was canceled before its next request began."
        case .engine(let code): return "Reading desk operation unavailable (\(code))."
        }
    }
}

struct AtlasDeskNumber: Decodable, Sendable {
    let value: UInt64
    init(from decoder: Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        guard !text.isEmpty, text.utf8.count <= 20,
              text.utf8.allSatisfy({ (48...57).contains($0) }),
              text == "0" || !text.hasPrefix("0"), let value = UInt64(text) else {
            throw AtlasReadingDeskError.invalidResponse
        }
        self.value = value
    }
}

struct AtlasDeskRange: Decodable, Sendable, Equatable {
    let start: UInt64
    let end: UInt64
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        start = try c.decode(AtlasDeskNumber.self, forKey: .start).value
        end = try c.decode(AtlasDeskNumber.self, forKey: .end).value
        guard start <= end, end <= 4 * 1024 * 1024 else { throw AtlasReadingDeskError.invalidResponse }
    }
    enum CodingKeys: CodingKey { case start, end }
}

struct AtlasDeskLocation: Decodable, Sendable, Equatable {
    let file: UInt64
    let revision: UInt64
    let offset: UInt64
    let selection: AtlasDeskRange?
    init(file: UInt64, revision: UInt64, offset: UInt64, selection: AtlasDeskRange?) {
        self.file = file; self.revision = revision; self.offset = offset; self.selection = selection
    }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        file = try c.decode(AtlasDeskNumber.self, forKey: .file_id).value
        revision = try c.decode(AtlasDeskNumber.self, forKey: .source_revision).value
        offset = try c.decode(AtlasDeskNumber.self, forKey: .offset).value
        guard c.contains(.selection) else { throw AtlasReadingDeskError.invalidResponse }
        selection = try c.decodeIfPresent(AtlasDeskRange.self, forKey: .selection)
        guard file > 0, revision > 0, offset <= 4 * 1024 * 1024 else { throw AtlasReadingDeskError.invalidResponse }
    }
    enum CodingKeys: CodingKey { case file_id, source_revision, offset, selection }
}

struct AtlasDeskPane: Decodable, Sendable, Identifiable {
    let id: UInt64
    let label: String
    let pinned: Bool
    let location: AtlasDeskLocation
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasDeskNumber.self, forKey: .pane).value
        label = try c.decode(String.self, forKey: .label)
        pinned = try c.decode(Bool.self, forKey: .pinned)
        location = try AtlasDeskLocation(from: decoder)
        guard id > 0, !label.isEmpty, label.utf8.count <= 16_384 else { throw AtlasReadingDeskError.invalidResponse }
    }
    enum CodingKeys: CodingKey { case pane, label, pinned }
}

struct AtlasDeskBookmark: Decodable, Sendable, Identifiable {
    let id: UInt64
    let label: String
    let body: String
    let updateSequence: UInt64
    let location: AtlasDeskLocation
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasDeskNumber.self, forKey: .bookmark).value
        label = try c.decode(String.self, forKey: .label)
        body = try c.decode(String.self, forKey: .body)
        updateSequence = try c.decode(AtlasDeskNumber.self, forKey: .update_sequence).value
        location = try AtlasDeskLocation(from: decoder)
        guard id > 0, !label.isEmpty, label.utf8.count <= 256,
              body.utf8.count <= 16_384, updateSequence > 0 else { throw AtlasReadingDeskError.invalidResponse }
    }
    enum CodingKeys: CodingKey { case bookmark, label, body, update_sequence }
}

/// An editor owns this exact source anchor and note version. Navigation,
/// checkpoint replacement and another edit cannot silently retarget its draft.
struct AtlasDeskNoteTarget: Sendable {
    enum Kind: Sendable { case create(pane: UInt64), edit(bookmark: UInt64, sequence: UInt64) }
    let owner: UInt64
    let location: AtlasDeskLocation
    let kind: Kind

    init(state: AtlasDeskState, pane: AtlasDeskPane) {
        owner = state.owner; location = pane.location; kind = .create(pane: pane.id)
    }
    init(state: AtlasDeskState, bookmark: AtlasDeskBookmark) {
        self.init(owner: state.owner, bookmark: bookmark)
    }
    init(owner: UInt64, bookmark: AtlasDeskBookmark) {
        self.owner = owner; location = bookmark.location
        kind = .edit(bookmark: bookmark.id, sequence: bookmark.updateSequence)
    }
    var isNew: Bool { if case .create = kind { return true }; return false }
    func isCurrent(in state: AtlasDeskState?) -> Bool {
        guard let state, state.owner == owner else { return false }
        switch kind {
        case .create(let pane): return state.panes.first(where: { $0.id == pane })?.location == location
        case .edit(let bookmark, let sequence):
            guard let current = state.bookmarks.first(where: { $0.id == bookmark }) else { return false }
            return current.location == location && current.updateSequence == sequence
        }
    }
    static func validText(label: String, body: String) -> Bool {
        !label.isEmpty && label.utf8.count <= 256 && !label.utf8.contains(0) && body.utf8.count <= 16_384
    }
}

/// Retain the issued operation when its reply and reconciliation are both
/// unavailable. Checking its outcome sends only a state request, never a retry.
struct AtlasDeskNoteSubmission: Sendable {
    let target: AtlasDeskNoteTarget
    let attempt: UInt64
    let baseRevision: UInt64
    let priorBookmarks: Set<UInt64>
    let label: String
    let body: String

    init(target: AtlasDeskNoteTarget, state: AtlasDeskState, attempt: UInt64, label: String, body: String) throws {
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
        guard AtlasDeskNoteTarget.validText(label: label, body: body), attempt > state.lastAttempt,
              !target.isNew || state.annotationCount < 32 else { throw AtlasReadingDeskError.invalidNote }
        if case .edit(_, let sequence) = target.kind, sequence == UInt64.max { throw AtlasReadingDeskError.unavailable }
        self.target = target; self.attempt = attempt; baseRevision = state.revision
        priorBookmarks = Set(state.bookmarks.map(\.id)); self.label = label; self.body = body
    }
    var request: AtlasDeskRequest {
        switch target.kind {
        case .create(let pane):
            return .annotate(revision: baseRevision, attempt: attempt, pane: pane, label: label, body: body)
        case .edit(let bookmark, _):
            return .editBookmark(revision: baseRevision, attempt: attempt, bookmark: bookmark, label: label, body: body)
        }
    }
    func outcome(in state: AtlasDeskState) -> AtlasDeskNoteOutcome {
        guard state.owner == target.owner, state.revision >= baseRevision else { return .unconfirmed(self) }
        // The foreign request has drained before reconciliation. A revision
        // below this attempt proves that this note mutation did not commit.
        if state.revision < attempt { return .notAccepted }
        guard state.revision == attempt, state.lastAttempt >= attempt else { return .unconfirmed(self) }
        let mark: AtlasDeskBookmark?
        switch target.kind {
        case .create:
            let added = state.bookmarks.filter { !priorBookmarks.contains($0.id) }
            guard added.count == 1, state.bookmarks.count == priorBookmarks.count + 1,
                  priorBookmarks.isSubset(of: Set(state.bookmarks.map(\.id))), added[0].updateSequence == 1 else {
                return .unconfirmed(self)
            }
            mark = added[0]
        case .edit(let bookmark, let sequence):
            guard sequence < UInt64.max, Set(state.bookmarks.map(\.id)) == priorBookmarks else { return .unconfirmed(self) }
            mark = state.bookmarks.first { $0.id == bookmark && $0.updateSequence == sequence + 1 }
        }
        guard let mark, mark.location == target.location,
              mark.label.utf8.elementsEqual(label.utf8), mark.body.utf8.elementsEqual(body.utf8) else {
            return .unconfirmed(self)
        }
        return .accepted(mark)
    }
}

enum AtlasDeskNoteOutcome: Sendable {
    case accepted(AtlasDeskBookmark)
    case notAccepted
    case unconfirmed(AtlasDeskNoteSubmission)
}


/// A deliberate destination freezes both the note version and the selected
/// captured range. The engine compares original bytes; matching lengths here
/// only make a useful candidate and never establish source identity.
struct AtlasDeskReattachment: Sendable {
    let owner: UInt64
    let baseRevision: UInt64
    let bookmark: AtlasDeskBookmark
    let pane: AtlasDeskPane
    let priorBookmarks: Set<UInt64>
    let destination: AtlasDeskLocation
    private let requiresSelectedRange: Bool
    private let priorActivePane: UInt64?

    init?(state: AtlasDeskState, bookmark: AtlasDeskBookmark, pane: AtlasDeskPane) {
        guard let old = bookmark.location.selection, let selected = pane.location.selection,
              old.start < old.end, selected.start < selected.end,
              old.end - old.start == selected.end - selected.start,
              bookmark.updateSequence < UInt64.max, bookmark.location != pane.location else { return nil }
        owner = state.owner; baseRevision = state.revision
        self.bookmark = bookmark; self.pane = pane
        priorBookmarks = Set(state.bookmarks.map(\.id))
        destination = pane.location; requiresSelectedRange = true; priorActivePane = state.activePane
        guard isCurrent(in: state) else { return nil }
    }
    init?(proposal: AtlasDeskReattachmentProposal) {
        guard proposal.outcome == .mapped || proposal.outcome == .relocated, let range = proposal.targetRange,
              proposal.target.bookmark.updateSequence < UInt64.max else { return nil }
        self.init(target: proposal.target, range: range)
    }
    init?(page: AtlasDeskBookmarkCopies, range: AtlasDeskRange) {
        guard page.copies.contains(where: { $0.range == range }) else { return nil }
        self.init(target: page.target, range: range)
    }
    private init?(target: AtlasDeskComparisonTarget, range: AtlasDeskRange) {
        let state = target.state
        if target.bookmark.location.file == target.pane.location.file,
           target.bookmark.location.revision == target.pane.location.revision,
           target.bookmark.location.selection == range { return nil }
        owner = state.owner; baseRevision = state.revision
        bookmark = target.bookmark; pane = target.pane
        priorBookmarks = Set(state.bookmarks.map(\.id)); priorActivePane = state.activePane
        destination = AtlasDeskLocation(file: pane.location.file, revision: pane.location.revision,
            offset: range.start, selection: range)
        requiresSelectedRange = false
        guard isCurrent(in: state) else { return nil }
    }
    func isCurrent(in state: AtlasDeskState?) -> Bool {
        guard let state, state.owner == owner, state.revision == baseRevision,
              (!requiresSelectedRange || state.activePane == pane.id),
              state.panes.first(where: { $0.id == pane.id })?.location == pane.location,
              let current = state.bookmarks.first(where: { $0.id == bookmark.id }) else { return false }
        return current.location == bookmark.location && current.updateSequence == bookmark.updateSequence
            && current.label.utf8.elementsEqual(bookmark.label.utf8)
            && current.body.utf8.elementsEqual(bookmark.body.utf8)
    }
    func request(attempt: UInt64) -> AtlasDeskRequest {
        if requiresSelectedRange {
            return .apply(revision: baseRevision, attempt: attempt, kind: 12, subject: bookmark.id,
                start: pane.id, end: bookmark.updateSequence, label: "")
        }
        // A guided destination is explicit and independent of the pane's
        // current selection. One engine transaction compares and moves it.
        return .reattachRange(revision: baseRevision, attempt: attempt, bookmark: bookmark.id,
            sequence: bookmark.updateSequence, pane: pane.id, file: destination.file,
            sourceRevision: destination.revision, start: destination.selection!.start, end: destination.selection!.end)
    }
    func outcome(in state: AtlasDeskState, attempt: UInt64) -> AtlasDeskReattachmentOutcome {
        guard state.owner == owner, state.revision >= baseRevision, attempt > baseRevision else { return .unconfirmed }
        // Called only after the mutation has drained. A lower accepted revision
        // proves nonacceptance; an advanced or unrelated state is not a receipt.
        if state.revision < attempt { return .notAccepted }
        guard state.revision == attempt, state.lastAttempt >= attempt,
              Set(state.bookmarks.map(\.id)) == priorBookmarks,
              let current = state.bookmarks.first(where: { $0.id == bookmark.id }),
              current.updateSequence == bookmark.updateSequence + 1,
              current.location == destination,
              current.label.utf8.elementsEqual(bookmark.label.utf8),
              current.body.utf8.elementsEqual(bookmark.body.utf8) else { return .unconfirmed }
        if !requiresSelectedRange {
            guard state.activePane == priorActivePane,
                  state.panes.first(where: { $0.id == pane.id })?.location == pane.location else { return .unconfirmed }
        }
        return .accepted
    }
}

enum AtlasDeskReattachmentOutcome: Sendable {
    case accepted, notAccepted, unconfirmed
}

/// Absolute offsets of one saved observation. Only the range's length is
/// bounded; a passage from a multi-gigabyte file must keep its original origin.
struct AtlasDeskObservedRange: Decodable, Sendable, Equatable {
    let start, end: UInt64
    var count: UInt64 { end - start }
    init(start: UInt64, end: UInt64) throws {
        guard start <= end else { throw AtlasReadingDeskError.invalidInput }
        self.start = start; self.end = end
    }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        start = try c.decode(AtlasDeskNumber.self, forKey: .start).value
        end = try c.decode(AtlasDeskNumber.self, forKey: .end).value
        guard start <= end else { throw AtlasReadingDeskError.invalidResponse }
    }
    enum CodingKeys: CodingKey { case start, end }
}

struct AtlasDeskObservation: Decodable, Sendable, Identifiable, Equatable {
    let id, originOwner, originFile, originObservation: UInt64
    let path, pathHex, encoding, consistency, extentSHA256: String
    let capturedRange: AtlasDeskObservedRange
    let observedLength: UInt64
    let finalObservedLength: UInt64?
    static let maximumBytes: UInt64 = 1024 * 1024
    static let maximumSelectionBytes: UInt64 = 256 * 1024
    static let encodings = ["utf8", "utf16le", "utf16be", "unselected"]
    static let consistencies = ["host-supplied-sequence", "unchanged-metadata-not-atomic",
        "changed-during-read", "short-read", "metadata-unavailable"]

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasDeskNumber.self, forKey: .observation).value
        originOwner = try c.decode(AtlasDeskNumber.self, forKey: .origin_owner).value
        originFile = try c.decode(AtlasDeskNumber.self, forKey: .origin_file).value
        originObservation = try c.decode(AtlasDeskNumber.self, forKey: .origin_observation).value
        path = try c.decode(String.self, forKey: .path)
        pathHex = try c.decode(String.self, forKey: .path_hex)
        encoding = try c.decode(String.self, forKey: .encoding)
        consistency = try c.decode(String.self, forKey: .consistency)
        extentSHA256 = try c.decode(String.self, forKey: .extent_sha256)
        capturedRange = try c.decode(AtlasDeskObservedRange.self, forKey: .captured_range)
        observedLength = try c.decode(AtlasDeskNumber.self, forKey: .observed_length).value
        finalObservedLength = try c.decode(AtlasDeskPresentOptional<AtlasDeskNumber>.self,
            forKey: .final_observed_length).value?.value
        guard try c.decode(String.self, forKey: .capture_kind) == "observed-extent",
              try c.decode(Bool.self, forKey: .whole_file_immutable) == false,
              try c.decode(Bool.self, forKey: .source_reopened) == false else {
            throw AtlasReadingDeskError.invalidResponse
        }
        guard id > 0, originOwner > 0, originFile > 0, originObservation > 0,
              Self.validPath(pathHex), !path.isEmpty, path.utf8.count <= 7 * 16_384,
              Self.encodings.contains(encoding), Self.consistencies.contains(consistency),
              capturedRange.count > 0, capturedRange.count <= Self.maximumBytes,
              capturedRange.end <= observedLength,
              Self.validHex(extentSHA256, bytes: 32) else { throw AtlasReadingDeskError.invalidResponse }
    }
    enum CodingKeys: CodingKey {
        case observation, origin_owner, origin_file, origin_observation, path, path_hex,
             encoding, consistency, extent_sha256, captured_range, observed_length, final_observed_length,
             capture_kind, whole_file_immutable, source_reopened
    }
    static func validHex(_ text: String, bytes: UInt64) -> Bool {
        bytes <= maximumBytes && text.utf8.count == Int(bytes * 2)
            && text.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }
    static func validPath(_ hex: String) -> Bool {
        // Saved provenance is an arbitrary byte label, including NUL. It is
        // never interpreted as a live pathname; reader inputs have separate
        // filesystem authority and path validation before an import.
        !hex.isEmpty && hex.utf8.count <= 32_768 && hex.utf8.count.isMultiple(of: 2)
            && validHex(hex, bytes: UInt64(hex.utf8.count / 2))
    }
}

enum AtlasDeskPassageKind: String, Decodable, Sendable {
    case text = "decoded-text"
    case bytes = "original-bytes"
}

struct AtlasDeskObservedPassage: Decodable, Sendable, Identifiable {
    let id, observation, updateSequence: UInt64
    let label, body: String
    let selection: AtlasDeskObservedRange
    let kind: AtlasDeskPassageKind
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasDeskNumber.self, forKey: .passage).value
        observation = try c.decode(AtlasDeskNumber.self, forKey: .observation).value
        updateSequence = try c.decode(AtlasDeskNumber.self, forKey: .update_sequence).value
        label = try c.decode(String.self, forKey: .label)
        body = try c.decode(String.self, forKey: .body)
        selection = try c.decode(AtlasDeskObservedRange.self, forKey: .selection)
        // Earlier checkpoints predate raw passages. A missing discriminator
        // preserves their strict decoded-text contract; null is never legacy.
        kind = c.contains(.passage_kind)
            ? try c.decode(AtlasDeskPassageKind.self, forKey: .passage_kind) : .text
        guard id > 0, observation > 0, updateSequence > 0,
              !label.isEmpty, label.utf8.count <= 256, body.utf8.count <= 16_384,
              selection.count > 0, selection.count <= AtlasDeskObservation.maximumSelectionBytes else {
            throw AtlasReadingDeskError.invalidResponse
        }
    }
    enum CodingKeys: CodingKey { case passage, observation, update_sequence, label, body, selection, passage_kind }
    func matches(_ other: Self) -> Bool {
        id == other.id && observation == other.observation && updateSequence == other.updateSequence
            && kind == other.kind && selection == other.selection && label.utf8.elementsEqual(other.label.utf8)
            && body.utf8.elementsEqual(other.body.utf8)
    }
}

/// Immutable provenance supplied by an already resolved native selection. It
/// authorizes no pathname: the separate lifetime callback supplies its owner.
struct AtlasDeskObservedImport: Sendable {
    let originOwner, originFile, originObservation: UInt64
    let pathHex, encoding, consistency, extentSHA256: String
    let capturedRange, selection: AtlasDeskObservedRange
    let observedLength: UInt64
    let finalObservedLength: UInt64?
    let kind: AtlasDeskPassageKind

    init(originOwner: UInt64, originFile: UInt64, originObservation: UInt64,
         pathHex: String, encoding: String, consistency: String, extentSHA256: String,
         capturedRange: AtlasDeskObservedRange, selection: AtlasDeskObservedRange,
         observedLength: UInt64, finalObservedLength: UInt64?,
         kind: AtlasDeskPassageKind = .text) {
        self.originOwner = originOwner; self.originFile = originFile; self.originObservation = originObservation
        self.pathHex = pathHex; self.encoding = encoding; self.consistency = consistency
        self.extentSHA256 = extentSHA256; self.capturedRange = capturedRange; self.selection = selection
        self.observedLength = observedLength; self.finalObservedLength = finalObservedLength; self.kind = kind
    }

    var isValid: Bool {
        originOwner > 0 && originFile > 0 && originObservation > 0
            && AtlasDeskObservation.validPath(pathHex)
            && AtlasDeskObservation.encodings.contains(encoding)
            && (kind == .bytes || encoding != "unselected")
            && AtlasDeskObservation.consistencies.contains(consistency)
            && AtlasDeskObservation.validHex(extentSHA256, bytes: 32)
            && capturedRange.count > 0 && capturedRange.count <= AtlasDeskObservation.maximumBytes
            && capturedRange.end <= observedLength
            && selection.count > 0 && selection.count <= AtlasDeskObservation.maximumSelectionBytes
            && selection.start >= capturedRange.start && selection.end <= capturedRange.end
    }
    func matches(_ observation: AtlasDeskObservation, passage: AtlasDeskObservedPassage) -> Bool {
        passage.observation == observation.id && passage.selection == selection && passage.kind == kind
            && observation.originOwner == originOwner && observation.originFile == originFile
            && observation.originObservation == originObservation && observation.pathHex == pathHex
            && observation.encoding == encoding && observation.consistency == consistency
            && observation.extentSHA256 == extentSHA256 && observation.capturedRange == capturedRange
            && observation.observedLength == observedLength && observation.finalObservedLength == finalObservedLength
    }
}

/// Expected evidence for a bounded excerpt of an immutable retained reader.
/// The registry capability supplies the bytes; original capture identity and
/// selection are checked again after publication, including a lost reply.
/// No copied display text or pathname can authorize the import.
struct AtlasDeskRetainedPassageImport: Sendable {
    let originOwner, originFile, originRevision, capturedBytes: UInt64
    let pathHex, encoding: String
    let selection: AtlasDeskObservedRange
    let kind: AtlasDeskPassageKind
    static let maximumCaptureBytes: UInt64 = 32 * 1024 * 1024

    init(originOwner: UInt64, originFile: UInt64, originRevision: UInt64, capturedBytes: UInt64,
         pathHex: String, encoding: String, selection: AtlasDeskObservedRange,
         kind: AtlasDeskPassageKind = .text) {
        self.originOwner = originOwner; self.originFile = originFile; self.originRevision = originRevision
        self.capturedBytes = capturedBytes; self.pathHex = pathHex; self.encoding = encoding
        self.selection = selection; self.kind = kind
    }

    var isValid: Bool {
        originOwner > 0 && originFile > 0 && originRevision > 0
            && capturedBytes <= Self.maximumCaptureBytes
            && AtlasDeskObservation.validPath(pathHex)
            && AtlasDeskObservation.encodings.contains(encoding)
            && (kind == .bytes || encoding != "unselected")
            && selection.count > 0 && selection.count <= AtlasDeskObservation.maximumSelectionBytes
            && selection.end <= capturedBytes
    }
    var capturedRange: AtlasDeskObservedRange? {
        guard isValid else { return nil }
        return try? AtlasDeskObservedRange(start: selection.start > 8 ? selection.start - 8 : 0,
            end: min(selection.end + 8, capturedBytes))
    }
    func matches(_ observation: AtlasDeskObservation, passage: AtlasDeskObservedPassage) -> Bool {
        guard let capturedRange else { return false }
        return passage.observation == observation.id && passage.selection == selection && passage.kind == kind
            && observation.originOwner == originOwner && observation.originFile == originFile
            && observation.originObservation == originRevision && observation.pathHex == pathHex
            && observation.encoding == encoding && observation.consistency == "host-supplied-sequence"
            && observation.capturedRange == capturedRange && observation.observedLength == capturedBytes
            && observation.finalObservedLength == capturedBytes
    }
}

struct AtlasDeskObservedTarget: Sendable, Identifiable {
    let owner: UInt64
    let observation: AtlasDeskObservation
    let passage: AtlasDeskObservedPassage
    var id: UInt64 { passage.id }

    init?(state: AtlasDeskState, passage: AtlasDeskObservedPassage) {
        guard let observation = state.observations.first(where: { $0.id == passage.observation }),
              passage.kind == .bytes || observation.encoding != "unselected",
              state.observedPassages.contains(where: { $0.matches(passage) }) else { return nil }
        owner = state.owner; self.observation = observation; self.passage = passage
    }
    func isCurrent(in state: AtlasDeskState?) -> Bool {
        guard let state, state.owner == owner else { return false }
        return state.observations.contains { $0 == observation }
            && state.observedPassages.contains { $0.matches(passage) }
    }
}

struct AtlasDeskObservedPage: Sendable {
    let target: AtlasDeskObservedTarget
    let text: String?
    let originalHex: String
    let containsReplacements: Bool?
    let byteWindow: AtlasByteWindow?
    let withLocationText: String

    var isOriginalBytes: Bool { target.passage.kind == .bytes }

    static func decode(_ json: String?, state: AtlasDeskState, target: AtlasDeskObservedTarget,
        command: String = "observed-passage") throws -> Self {
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: command)
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            guard wire.model_revision.value == state.revision, wire.last_attempt.value == state.lastAttempt,
                  wire.observation == target.observation, wire.passage.matches(target.passage),
                  wire.kind == target.passage.kind,
                  wire.capture_kind == "observed-extent", !wire.whole_file_immutable,
                  !wire.source_reopened, !wire.native_presented, wire.additional_source_bytes_read.value == 0,
                  AtlasDeskObservation.validHex(wire.original_hex, bytes: target.passage.selection.count) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            let byteWindow: AtlasByteWindow?
            switch wire.kind {
            case .text:
                guard let text = wire.text, let replacements = wire.contains_replacements,
                      wire.text_unavailable_reason == nil,
                      text.utf8.count <= Int(AtlasDeskObservation.maximumSelectionBytes * 3),
                      !replacements || text.unicodeScalars.contains(where: { $0.value == 0xfffd }) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                let encoded: Data?
                switch target.observation.encoding {
                case "utf8": encoded = Data(text.utf8)
                case "utf16le": encoded = text.data(using: .utf16LittleEndian)
                case "utf16be": encoded = text.data(using: .utf16BigEndian)
                default: encoded = nil
                }
                guard let encoded else { throw AtlasReadingDeskError.invalidResponse }
                let roundTrips = encoded.count == Int(target.passage.selection.count)
                    && encoded.map({ String(format: "%02x", $0) }).joined() == wire.original_hex
                guard roundTrips == !replacements else { throw AtlasReadingDeskError.invalidResponse }
                byteWindow = nil
            case .bytes:
                // A raw selection can split a BOM, scalar, surrogate or CRLF.
                // Null decoded fields are explicit; never create replacement
                // text and then present it as the saved passage's meaning.
                guard wire.text == nil, wire.contains_replacements == nil,
                      wire.text_unavailable_reason == "original-bytes" else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                byteWindow = try AtlasByteWindow(start: target.passage.selection.start,
                    end: target.passage.selection.end, originalHex: wire.original_hex, nextOffset: nil)
            }
            let observation = target.observation, range = target.passage.selection
            var provenance: [String: Any] = [
                "source": "saved-observed-passage", "capture_kind": "observed-extent", "whole_file_immutable": false,
                "passage_kind": target.passage.kind.rawValue,
                "desk_owner": String(state.owner), "passage": String(target.passage.id),
                "origin_owner": String(observation.originOwner), "origin_file": String(observation.originFile),
                "origin_observation": String(observation.originObservation),
                "path": observation.path, "path_hex": observation.pathHex,
                "encoding": observation.encoding, "consistency": observation.consistency,
                "observed_length": String(observation.observedLength),
                "captured_range": ["start": String(observation.capturedRange.start), "end": String(observation.capturedRange.end)],
                "original_range": ["start": String(range.start), "end": String(range.end)],
                "extent_sha256": observation.extentSHA256
            ]
            provenance["contains_replacements"] = wire.contains_replacements as Any? ?? NSNull()
            if wire.kind == .text { provenance["line_endings"] = "preserved" }
            else {
                provenance["copy_domain"] = "original-bytes-hex"
                provenance["representation"] = "original-hex"
            }
            provenance["final_observed_length"] = observation.finalObservedLength.map { String($0) } as Any? ?? NSNull()
            let location = String(decoding: try JSONSerialization.data(withJSONObject: provenance, options: [.sortedKeys]), as: UTF8.self)
            return Self(target: target, text: wire.text, originalHex: wire.original_hex,
                containsReplacements: wire.contains_replacements, byteWindow: byteWindow,
                withLocationText: (wire.kind == .bytes
                    ? "FCB saved original bytes (hexadecimal, original byte offsets)\n"
                    : "FCB saved observed passage (original byte offsets)\n")
                    + location + "\n\n" + (wire.text ?? wire.original_hex))
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, additional_source_bytes_read: AtlasDeskNumber
        let observation: AtlasDeskObservation
        let passage: AtlasDeskObservedPassage
        let kind: AtlasDeskPassageKind
        let text, text_unavailable_reason: String?
        let contains_replacements: Bool?
        let original_hex, capture_kind: String
        let whole_file_immutable, source_reopened, native_presented: Bool

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            model_revision = try c.decode(AtlasDeskNumber.self, forKey: .model_revision)
            last_attempt = try c.decode(AtlasDeskNumber.self, forKey: .last_attempt)
            additional_source_bytes_read = try c.decode(AtlasDeskNumber.self, forKey: .additional_source_bytes_read)
            observation = try c.decode(AtlasDeskObservation.self, forKey: .observation)
            passage = try c.decode(AtlasDeskObservedPassage.self, forKey: .passage)
            kind = c.contains(.passage_kind)
                ? try c.decode(AtlasDeskPassageKind.self, forKey: .passage_kind) : .text
            text = try c.decode(AtlasDeskPresentOptional<String>.self, forKey: .text).value
            contains_replacements = try c.decode(AtlasDeskPresentOptional<Bool>.self, forKey: .contains_replacements).value
            text_unavailable_reason = try c.decodeIfPresent(String.self, forKey: .text_unavailable_reason)
            original_hex = try c.decode(String.self, forKey: .original_hex)
            capture_kind = try c.decode(String.self, forKey: .capture_kind)
            whole_file_immutable = try c.decode(Bool.self, forKey: .whole_file_immutable)
            source_reopened = try c.decode(Bool.self, forKey: .source_reopened)
            native_presented = try c.decode(Bool.self, forKey: .native_presented)
        }
        enum CodingKeys: CodingKey {
            case model_revision, last_attempt, additional_source_bytes_read, observation, passage,
                 passage_kind, text, text_unavailable_reason, original_hex, capture_kind,
                 contains_replacements, whole_file_immutable, source_reopened, native_presented
        }
    }
}


/// A read-only lookup freezes the saved note and one already retained capture.
/// Neither its path label nor an exact byte match authorizes a live-file read.
struct AtlasDeskObservedCopiesTarget: Sendable {
    let state: AtlasDeskState
    let saved: AtlasDeskObservedTarget
    let pane: AtlasDeskPane
    let maxWork: UInt64
    static let defaultWork: UInt64 = 8 * 1024 * 1024
    static let maximumWork: UInt64 = 64 * 1024 * 1024
    static let maximumSourceBytes: UInt64 = 4 * 1024 * 1024

    init?(state: AtlasDeskState, saved: AtlasDeskObservedTarget, pane: AtlasDeskPane,
          maxWork: UInt64 = Self.defaultWork) {
        guard maxWork <= Self.maximumWork, saved.isCurrent(in: state) else { return nil }
        self.state = state; self.saved = saved; self.pane = pane; self.maxWork = maxWork
        guard isCurrent(in: state) else { return nil }
    }
    func isCurrent(in current: AtlasDeskState?) -> Bool {
        guard let current, current.owner == state.owner, current.revision == state.revision,
              current.lastAttempt == state.lastAttempt, saved.isCurrent(in: current),
              let destination = current.panes.first(where: { $0.id == pane.id }) else { return false }
        return destination.location == pane.location && destination.label.utf8.elementsEqual(pane.label.utf8)
    }
}

/// Hex is an exact, bounded prefix of the original selection. Optional text
/// names its own scalar/CRLF-safe prefix; a clipped selection is never invented.
struct AtlasDeskObservedCopyPreview: Decodable, Sendable {
    let originalRange: AtlasDeskObservedRange
    let originalHex: String
    let text: String?
    let textOriginalRange: AtlasDeskObservedRange?
    let selectionWindowUTF8Range: AtlasDeskObservedRange?
    let containsReplacements: Bool?
    static let maximumBytes: UInt64 = 4096

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        originalRange = try c.decode(AtlasDeskObservedRange.self, forKey: .original_range)
        originalHex = try c.decode(String.self, forKey: .original_hex)
        text = try c.decode(AtlasDeskPresentOptional<String>.self, forKey: .text).value
        textOriginalRange = try c.decode(AtlasDeskPresentOptional<AtlasDeskObservedRange>.self,
            forKey: .text_original_range).value
        selectionWindowUTF8Range = try c.decode(AtlasDeskPresentOptional<AtlasDeskObservedRange>.self,
            forKey: .selection_window_utf8_range).value
        containsReplacements = try c.decode(AtlasDeskPresentOptional<Bool>.self,
            forKey: .contains_replacements).value
    }
    enum CodingKeys: CodingKey {
        case original_range, original_hex, text, text_original_range, selection_window_utf8_range, contains_replacements
    }

    func validate(selected: AtlasDeskObservedRange, kind: AtlasDeskPassageKind,
                  encoding: String, selectionCompatible: Bool = true) throws {
        guard selected.count > 0,
              originalRange.start == selected.start,
              originalRange.count == min(selected.count, Self.maximumBytes),
              originalRange.end <= selected.end,
              AtlasDeskObservation.validHex(originalHex, bytes: originalRange.count) else {
            throw AtlasReadingDeskError.invalidResponse
        }
        if kind == .bytes || !selectionCompatible || text == nil {
            guard text == nil, textOriginalRange == nil, selectionWindowUTF8Range == nil,
                  containsReplacements == nil else { throw AtlasReadingDeskError.invalidResponse }
            return
        }
        guard let text, let textRange = textOriginalRange, let replacements = containsReplacements,
              textRange.start == originalRange.start, textRange.count > 0,
              textRange.end <= originalRange.end, text.utf8.count <= Int(Self.maximumBytes * 3),
              !replacements || text.unicodeScalars.contains(where: { $0.value == 0xfffd }) else {
            throw AtlasReadingDeskError.invalidResponse
        }
        let encoded: Data?, marker: String
        switch encoding {
        case "utf8": encoded = Data(text.utf8); marker = "efbbbf"
        case "utf16le": encoded = text.data(using: .utf16LittleEndian); marker = "fffe"
        case "utf16be": encoded = text.data(using: .utf16BigEndian); marker = "feff"
        default: throw AtlasReadingDeskError.invalidResponse
        }
        guard let encoded else { throw AtlasReadingDeskError.invalidResponse }
        let expectedHex = String(originalHex.prefix(Int(textRange.count * 2)))
        let encodedHex = encoded.map { String(format: "%02x", $0) }.joined()
        // The decoder may omit an encoding marker only at absolute byte zero.
        let roundTrips = encodedHex == expectedHex
            || (textRange.start == 0 && expectedHex.hasPrefix(marker)
                && encodedHex == String(expectedHex.dropFirst(marker.count)))
        guard roundTrips == !replacements else { throw AtlasReadingDeskError.invalidResponse }
        if let selection = selectionWindowUTF8Range {
            guard textRange == selected, selection.start == 0,
                  selection.end == UInt64(text.utf8.count) else {
                throw AtlasReadingDeskError.invalidResponse
            }
        }
    }
}

struct AtlasDeskObservedCopies: Sendable {
    struct Copy: Decodable, Sendable, Identifiable {
        let range: AtlasDeskObservedRange
        let selectionCompatible: Bool
        let preview: AtlasDeskObservedCopyPreview
        var id: UInt64 { range.start }
        enum CodingKeys: String, CodingKey {
            case range, preview, selectionCompatible = "selection_compatible"
        }
    }
    let target: AtlasDeskObservedCopiesTarget
    let targetSource: AtlasDeskComparisonSource
    let targetEncoding: String
    let beforePreview: AtlasDeskObservedCopyPreview
    let start, workUnits: UInt64
    let next: UInt64?
    let limited: Bool
    let copies: [Copy]

    var completeFromBeginning: Bool { start == 0 && next == nil && !limited }

    static func decode(_ json: String?, target: AtlasDeskObservedCopiesTarget, start: UInt64) throws -> Self {
        guard target.isCurrent(in: target.state), start <= AtlasDeskObservedCopiesTarget.maximumSourceBytes else {
            throw AtlasReadingDeskError.staleReattachment
        }
        let data = try AtlasDeskWire.admit(json, handle: target.state.owner, command: "observed-passage-copies")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard w.model_revision.value == target.state.revision, w.last_attempt.value == target.state.lastAttempt,
                  w.observation == target.saved.observation, w.passage.matches(target.saved.passage),
                  w.target_pane.value == target.pane.id, w.original_range == target.saved.passage.selection,
                  w.target_source.matches(target.pane.location),
                  w.target_source.label.utf8.elementsEqual(target.pane.label.utf8),
                  AtlasDeskObservation.encodings.contains(w.target_encoding),
                  w.start_byte.value == start, start <= w.target_source.bytes.value, w.copies.count <= 4,
                  w.max_work.value == target.maxWork, w.work_units.value <= target.maxWork,
                  w.coordinate_domain == "original-bytes-may-split-text",
                  w.match_semantics == "exact-bytes-not-identity-proof",
                  !w.source_reopened, !w.native_presented, w.additional_source_bytes_read.value == 0 else {
                throw AtlasReadingDeskError.invalidResponse
            }
            let selection = target.saved.passage.selection, kind = target.saved.passage.kind
            try w.before_preview.validate(selected: selection, kind: kind, encoding: target.saved.observation.encoding)
            var floor = start
            for copy in w.copies {
                guard copy.range.start >= floor, copy.range.count == selection.count,
                      copy.range.end <= w.target_source.bytes.value, w.work_units.value >= selection.count,
                      kind != .bytes || copy.selectionCompatible,
                      !copy.selectionCompatible || kind == .bytes || w.target_encoding == target.saved.observation.encoding,
                      copy.preview.originalHex.utf8.elementsEqual(w.before_preview.originalHex.utf8) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                try copy.preview.validate(selected: copy.range, kind: kind, encoding: w.target_encoding,
                    selectionCompatible: copy.selectionCompatible)
                floor = copy.range.start + 1 // Nonempty ranges end within the bounded destination.
            }
            let next = w.next_start_byte.value?.value
            if let next {
                guard next >= floor, next <= w.target_source.bytes.value,
                      selection.count <= w.target_source.bytes.value - next,
                      w.work_limited || (w.copies.count == 4 && next == floor) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            } else if w.work_limited { throw AtlasReadingDeskError.invalidResponse }
            return Self(target: target, targetSource: w.target_source, targetEncoding: w.target_encoding,
                beforePreview: w.before_preview, start: start, workUnits: w.work_units.value,
                next: next, limited: w.work_limited, copies: w.copies)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }

    private struct Wire: Decodable {
        let model_revision, last_attempt, target_pane: AtlasDeskNumber
        let observation: AtlasDeskObservation
        let passage: AtlasDeskObservedPassage
        let target_source: AtlasDeskComparisonSource
        let target_encoding: String
        let original_range: AtlasDeskObservedRange
        let before_preview: AtlasDeskObservedCopyPreview
        let start_byte, work_units, max_work, additional_source_bytes_read: AtlasDeskNumber
        let next_start_byte: AtlasDeskPresentOptional<AtlasDeskNumber>
        let work_limited, source_reopened, native_presented: Bool
        let coordinate_domain, match_semantics: String
        let copies: [Copy]
    }
}

/// A reviewed exact copy names one immutable destination and saved note
/// version. Confirmation still asks the engine to recompare the complete bytes.
struct AtlasDeskObservedReattachment: Sendable, Identifiable {
    let target: AtlasDeskObservedCopiesTarget
    let range: AtlasDeskObservedRange
    let source: AtlasDeskComparisonSource
    let encoding: String
    var id: UInt64 { range.start }

    init?(page: AtlasDeskObservedCopies, range: AtlasDeskObservedRange) {
        guard page.copies.contains(where: { $0.range == range && $0.selectionCompatible }),
              page.target.saved.passage.updateSequence < UInt64.max else { return nil }
        target = page.target; self.range = range; source = page.targetSource; encoding = page.targetEncoding
    }
    func isCurrent(in state: AtlasDeskState?) -> Bool { target.isCurrent(in: state) }
}

/// Pending confirmation survives a lost foreign reply. Resolve only by reading
/// accepted state; replaying this mutation could consume a second note version.
struct AtlasDeskObservedReattachmentSubmission: Sendable {
    let choice: AtlasDeskObservedReattachment
    let attempt: UInt64
    init(choice: AtlasDeskObservedReattachment, state: AtlasDeskState, attempt: UInt64) throws {
        guard choice.isCurrent(in: state), attempt > state.lastAttempt,
              choice.target.saved.passage.updateSequence < UInt64.max else {
            throw AtlasReadingDeskError.staleReattachment
        }
        self.choice = choice; self.attempt = attempt
    }
    func matchesRequest(_ other: Self) -> Bool {
        let a = choice, b = other.choice
        return attempt == other.attempt && a.range == b.range && a.encoding == b.encoding
            && a.target.state.owner == b.target.state.owner && a.target.state.revision == b.target.state.revision
            && a.target.state.lastAttempt == b.target.state.lastAttempt
            && a.target.saved.observation == b.target.saved.observation
            && a.target.saved.passage.matches(b.target.saved.passage)
            && a.target.pane.id == b.target.pane.id && a.target.pane.location == b.target.pane.location
            && a.target.pane.label.utf8.elementsEqual(b.target.pane.label.utf8)
            && a.source.file_id.value == b.source.file_id.value && a.source.source_revision.value == b.source.source_revision.value
            && a.source.bytes.value == b.source.bytes.value && a.source.label.utf8.elementsEqual(b.source.label.utf8)
    }
    func outcome(in state: AtlasDeskState) -> AtlasDeskObservedReattachmentOutcome {
        let base = choice.target.state, saved = choice.target.saved
        guard state.owner == base.owner, state.revision >= base.revision else { return .unconfirmed(self) }
        if state.revision < attempt { return .notAccepted }
        guard state.revision == attempt, state.lastAttempt >= attempt,
              state.observedPassages.count == base.observedPassages.count,
              let passage = state.observedPassages.first(where: { $0.id == saved.id }),
              passage.kind == saved.passage.kind, passage.selection == choice.range,
              passage.updateSequence == saved.passage.updateSequence + 1,
              passage.label.utf8.elementsEqual(saved.passage.label.utf8),
              passage.body.utf8.elementsEqual(saved.passage.body.utf8),
              base.observedPassages.filter({ $0.id != saved.id }).allSatisfy({ old in
                  state.observedPassages.contains { $0.matches(old) }
              }),
              let updated = AtlasDeskObservedTarget(state: state, passage: passage),
              !base.observations.contains(where: { $0.id == updated.observation.id }) else { return .unconfirmed(self) }
        let observation = updated.observation
        let capturedStart = choice.range.start > 8 ? choice.range.start - 8 : 0
        let capturedEnd = min(choice.range.end + 8, choice.source.bytes.value)
        let labelHex = choice.source.label.utf8.map { String(format: "%02x", $0) }.joined()
        guard observation.originOwner == state.owner,
              observation.originFile == choice.source.file_id.value,
              observation.originObservation == choice.source.source_revision.value,
              observation.pathHex == labelHex, observation.encoding == choice.encoding,
              observation.consistency == "host-supplied-sequence",
              observation.capturedRange.start == capturedStart, observation.capturedRange.end == capturedEnd,
              observation.observedLength == choice.source.bytes.value,
              observation.finalObservedLength == choice.source.bytes.value else { return .unconfirmed(self) }
        let oldStillUsed = base.observedPassages.contains { $0.id != saved.id && $0.observation == saved.observation.id }
        let retained = base.observations.filter { $0.id != saved.observation.id || oldStillUsed }
        guard state.observations.count == retained.count + 1,
              retained.allSatisfy({ old in state.observations.contains(old) }),
              state.retainedSources == base.retainedSources + (oldStillUsed ? 1 : 0),
              state.retainedBytes == base.retainedBytes + observation.capturedRange.count
                  - (oldStillUsed ? 0 : saved.observation.capturedRange.count),
              state.panes.count == base.panes.count, state.activePane == base.activePane,
              state.canBack == base.canBack, state.canForward == base.canForward,
              base.panes.allSatisfy({ old in
                  state.panes.contains { $0.id == old.id && $0.location == old.location && $0.pinned == old.pinned
                      && $0.label.utf8.elementsEqual(old.label.utf8) }
              }),
              state.bookmarks.count == base.bookmarks.count,
              base.bookmarks.allSatisfy({ old in
                  state.bookmarks.contains { $0.id == old.id && $0.location == old.location
                      && $0.updateSequence == old.updateSequence && $0.label.utf8.elementsEqual(old.label.utf8)
                      && $0.body.utf8.elementsEqual(old.body.utf8) }
              }) else { return .unconfirmed(self) }
        return .accepted(updated)
    }
}
enum AtlasDeskObservedReattachmentOutcome: Sendable {
    case accepted(AtlasDeskObservedTarget), notAccepted, unconfirmed(AtlasDeskObservedReattachmentSubmission)
}

struct AtlasDeskObservedNoteSubmission: Sendable {
    let target: AtlasDeskObservedTarget
    let attempt, baseRevision: UInt64
    let label, body: String
    init(target: AtlasDeskObservedTarget, state: AtlasDeskState, attempt: UInt64, label: String, body: String) throws {
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
        guard AtlasDeskNoteTarget.validText(label: label, body: body),
              target.passage.updateSequence < UInt64.max, attempt > state.lastAttempt else {
            throw AtlasReadingDeskError.invalidNote
        }
        self.target = target; self.attempt = attempt; baseRevision = state.revision
        self.label = label; self.body = body
    }
    func outcome(in state: AtlasDeskState) -> AtlasDeskObservedNoteOutcome {
        guard state.owner == target.owner, state.revision >= baseRevision else { return .unconfirmed(self) }
        if state.revision < attempt { return .notAccepted }
        guard state.revision == attempt, state.lastAttempt >= attempt,
              state.observations.contains(where: { $0 == target.observation }),
              let passage = state.observedPassages.first(where: { $0.id == target.passage.id }),
              passage.observation == target.passage.observation, passage.selection == target.passage.selection,
              passage.kind == target.passage.kind,
              passage.updateSequence == target.passage.updateSequence + 1,
              passage.label.utf8.elementsEqual(label.utf8), passage.body.utf8.elementsEqual(body.utf8),
              let current = AtlasDeskObservedTarget(state: state, passage: passage) else { return .unconfirmed(self) }
        return .accepted(current)
    }
}
enum AtlasDeskObservedNoteOutcome: Sendable {
    case accepted(AtlasDeskObservedTarget), notAccepted, unconfirmed(AtlasDeskObservedNoteSubmission)
}

/// A separate optional native registry capability. An observed handle from an
/// unrelated embedded transport cannot be used just because its number agrees.
struct AtlasDeskObservedTransport: Sendable {
    typealias Keep = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    typealias Copies = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    typealias Reattach = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    let domain: UUID
    let keep: Keep
    let keepBytes: Keep?
    let read: @Sendable (UInt64, UInt64, UInt64) -> String?
    let edit: @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, String, String) -> String?
    let forget: @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    let copies: Copies?
    let reattach: Reattach?

    init(domain: UUID, keep: @escaping Keep,
         read: @escaping @Sendable (UInt64, UInt64, UInt64) -> String?,
         edit: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, String, String) -> String?,
         forget: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?,
         keepBytes: Keep? = nil, copies: Copies? = nil, reattach: Reattach? = nil) {
        self.domain = domain; self.keep = keep; self.read = read
        self.edit = edit; self.forget = forget; self.keepBytes = keepBytes; self.copies = copies
        self.reattach = reattach
    }
}


/// One immutable stream result authorizes an engine-owned excerpt import.
struct AtlasDeskStreamImport: Sendable {
    let observation: AtlasDeskObservedImport
    let family, generation, revision, index: UInt64
    var isValid: Bool {
        observation.isValid && generation > 0 && index < 256
            && ((family == 0 && revision == 0) || (family == 1 && revision > 0))
    }
}

struct AtlasDeskStreamTransport: Sendable {
    typealias Keep = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    let domain: UUID
    let keep: Keep
    let keepBytes: Keep?

    init(domain: UUID, keep: @escaping Keep, keepBytes: Keep? = nil) {
        self.domain = domain; self.keep = keep; self.keepBytes = keepBytes
    }
}

struct AtlasDeskRetainedPassageTransport: Sendable {
    typealias Keep = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    let domain: UUID
    let keep: Keep
    let keepBytes: Keep?

    init(domain: UUID, keep: @escaping Keep, keepBytes: Keep? = nil) {
        self.domain = domain; self.keep = keep; self.keepBytes = keepBytes
    }
}

struct AtlasDeskState: Sendable {
    let owner: UInt64
    let revision: UInt64
    let lastAttempt: UInt64
    let panes: [AtlasDeskPane]
    let bookmarks: [AtlasDeskBookmark]
    let activePane: UInt64?
    let retainedSources: UInt64
    let retainedBytes: UInt64
    let canBack: Bool
    let canForward: Bool
    var observations: [AtlasDeskObservation] = []
    var observedPassages: [AtlasDeskObservedPassage] = []
    var acceptedCaptureQueryGeneration: UInt64? = nil
    var lastCaptureQueryAttempt: UInt64? = nil
    var acceptedPassageQueryGeneration: UInt64? = nil
    var lastPassageQueryAttempt: UInt64? = nil
    var annotationCount: Int { bookmarks.count + observedPassages.count }
    var active: AtlasDeskPane? { panes.first { $0.id == activePane } }

    static func decode(_ json: String?, handle: UInt64, acceptedAttempt: UInt64? = nil) throws -> Self {
        let data = try AtlasDeskWire.admit(json, handle: handle, command: "state")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard w.model_revision.value <= w.last_attempt.value,
                  w.panes.count <= 8, w.bookmarks.count + w.observed_passages.count <= 32,
                  Set(w.panes.map(\.id)).count == w.panes.count,
                  Set(w.bookmarks.map(\.id)).count == w.bookmarks.count,
                  Set(w.observations.map(\.id)).count == w.observations.count,
                  Set(w.observed_passages.map(\.id)).count == w.observed_passages.count,
                  w.observations.count <= 32, UInt64(w.observations.count) <= w.retained_sources.value,
                  w.observations.reduce(UInt64(0), { $0 + $1.capturedRange.count }) <= w.retained_source_bytes.value,
                  w.observed_passages.allSatisfy({ passage in
                      w.observations.contains { $0.id == passage.observation
                          && (passage.kind == .bytes || $0.encoding != "unselected")
                          && passage.selection.start >= $0.capturedRange.start
                          && passage.selection.end <= $0.capturedRange.end }
                  }),
                  w.observations.allSatisfy({ observation in
                      observation.encoding != "unselected" || w.observed_passages.contains {
                          $0.observation == observation.id && $0.kind == .bytes
                      }
                  }),
                  w.active_pane == nil || w.panes.contains(where: { $0.id == w.active_pane?.value }),
                  w.retained_sources.value <= 32, w.retained_source_bytes.value <= 32 * 1024 * 1024,
                  w.persistence == "explicit-checkpoint", !w.autosave,
                  w.additional_source_bytes_read.value == 0, !w.native_presented else {
                throw AtlasReadingDeskError.invalidResponse
            }
            if let lastQuery = w.last_capture_query_attempt?.value {
                guard w.capture_query_retains_sources == (w.accepted_capture_query_generation != nil),
                      (w.accepted_capture_query_generation?.value).map({ $0 > 0 && $0 <= lastQuery }) ?? true else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            } else if w.capture_query_retains_sources != nil || w.accepted_capture_query_generation != nil {
                throw AtlasReadingDeskError.invalidResponse
            }
            if let last = w.last_passage_query_attempt?.value {
                guard (w.accepted_passage_query_generation?.value).map({ $0 > 0 && $0 <= last }) ?? true else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            } else if w.accepted_passage_query_generation != nil { throw AtlasReadingDeskError.invalidResponse }
            if let acceptedAttempt {
                guard acceptedAttempt > 0, w.model_revision.value == acceptedAttempt,
                      w.last_attempt.value == acceptedAttempt else { throw AtlasReadingDeskError.invalidResponse }
            }
            return Self(owner: handle, revision: w.model_revision.value, lastAttempt: w.last_attempt.value,
                panes: w.panes, bookmarks: w.bookmarks, activePane: w.active_pane?.value,
                retainedSources: w.retained_sources.value, retainedBytes: w.retained_source_bytes.value,
                canBack: w.can_go_back, canForward: w.can_go_forward,
                observations: w.observations, observedPassages: w.observed_passages,
                acceptedCaptureQueryGeneration: w.accepted_capture_query_generation?.value,
                lastCaptureQueryAttempt: w.last_capture_query_attempt?.value,
                acceptedPassageQueryGeneration: w.accepted_passage_query_generation?.value,
                lastPassageQueryAttempt: w.last_passage_query_attempt?.value)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt: AtlasDeskNumber
        let panes: [AtlasDeskPane]
        let bookmarks: [AtlasDeskBookmark]
        let active_pane: AtlasDeskNumber?
        let retained_sources, retained_source_bytes: AtlasDeskNumber
        let can_go_back, can_go_forward: Bool
        let persistence: String
        let autosave, native_presented: Bool
        let additional_source_bytes_read: AtlasDeskNumber
        let observations: [AtlasDeskObservation]
        let observed_passages: [AtlasDeskObservedPassage]
        let accepted_capture_query_generation, last_capture_query_attempt: AtlasDeskNumber?
        let accepted_passage_query_generation, last_passage_query_attempt: AtlasDeskNumber?
        let capture_query_retains_sources: Bool?
        enum CodingKeys: CodingKey {
            case model_revision, last_attempt, panes, bookmarks, active_pane,
                 retained_sources, retained_source_bytes, can_go_back, can_go_forward,
                 persistence, autosave, native_presented, additional_source_bytes_read,
                 observations, observed_passages, accepted_capture_query_generation,
                 last_capture_query_attempt, capture_query_retains_sources,
                 accepted_passage_query_generation, last_passage_query_attempt
        }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            if c.contains(.last_capture_query_attempt) {
                guard c.contains(.accepted_capture_query_generation), c.contains(.capture_query_retains_sources) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            }
            accepted_capture_query_generation = try c.decodeIfPresent(AtlasDeskNumber.self, forKey: .accepted_capture_query_generation)
            last_capture_query_attempt = try c.decodeIfPresent(AtlasDeskNumber.self, forKey: .last_capture_query_attempt)
            capture_query_retains_sources = try c.decodeIfPresent(Bool.self, forKey: .capture_query_retains_sources)
            guard c.contains(.last_passage_query_attempt) == c.contains(.accepted_passage_query_generation) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            last_passage_query_attempt = c.contains(.last_passage_query_attempt)
                ? try c.decode(AtlasDeskNumber.self, forKey: .last_passage_query_attempt) : nil
            accepted_passage_query_generation = try c.decodeIfPresent(AtlasDeskNumber.self, forKey: .accepted_passage_query_generation)
            model_revision = try c.decode(AtlasDeskNumber.self, forKey: .model_revision)
            last_attempt = try c.decode(AtlasDeskNumber.self, forKey: .last_attempt)
            panes = try c.decode([AtlasDeskPane].self, forKey: .panes)
            bookmarks = try c.decode([AtlasDeskBookmark].self, forKey: .bookmarks)
            active_pane = try c.decodeIfPresent(AtlasDeskNumber.self, forKey: .active_pane)
            retained_sources = try c.decode(AtlasDeskNumber.self, forKey: .retained_sources)
            retained_source_bytes = try c.decode(AtlasDeskNumber.self, forKey: .retained_source_bytes)
            can_go_back = try c.decode(Bool.self, forKey: .can_go_back)
            can_go_forward = try c.decode(Bool.self, forKey: .can_go_forward)
            persistence = try c.decode(String.self, forKey: .persistence)
            autosave = try c.decode(Bool.self, forKey: .autosave)
            native_presented = try c.decode(Bool.self, forKey: .native_presented)
            additional_source_bytes_read = try c.decode(AtlasDeskNumber.self, forKey: .additional_source_bytes_read)
            // Old injected/embedded transports may omit both collections. A
            // present null or only one collection cannot erase saved passages.
            guard c.contains(.observations) == c.contains(.observed_passages) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            observations = c.contains(.observations) ? try c.decode([AtlasDeskObservation].self, forKey: .observations) : []
            observed_passages = c.contains(.observed_passages) ? try c.decode([AtlasDeskObservedPassage].self, forKey: .observed_passages) : []
        }
    }
}

struct AtlasDeskPage: Sendable {
    let range: AtlasDeskRange
    let text: String
    let nextOffset: UInt64?
    let firstLine: UInt64?
    let reachesEnd: Bool
    let hasReplacements: Bool

    static func decode(_ json: String?, state: AtlasDeskState, pane: AtlasDeskPane, offset: UInt64) throws -> Self {
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "window")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let location = try JSONDecoder().decode(AtlasDeskLocation.self, from: data)
            guard w.model_revision.value == state.revision, w.last_attempt.value == state.lastAttempt,
                  w.pane.value == pane.id, location == pane.location,
                  w.original_range.start <= offset, offset <= w.original_range.end,
                  w.original_range.end - w.original_range.start <= 64 * 1024,
                  w.text.utf8.count <= 256 * 1024, w.rows.count <= 1024,
                  w.text_kind == "logical-captured-text-not-shaped", w.line_semantics == "editor-rows",
                  w.additional_source_bytes_read.value == 0, !w.native_presented,
                  !w.reaches_eof || w.next_offset == nil else { throw AtlasReadingDeskError.invalidResponse }
            if let next = w.next_offset?.value {
                guard next == w.original_range.end, next > offset else { throw AtlasReadingDeskError.invalidResponse }
            }
            return Self(range: w.original_range, text: w.text, nextOffset: w.next_offset?.value,
                firstLine: w.rows.first?.line?.value, reachesEnd: w.reaches_eof, hasReplacements: w.has_replacements)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, pane: AtlasDeskNumber
        let original_range: AtlasDeskRange
        let text, text_kind, line_semantics: String
        let has_replacements, reaches_eof, native_presented: Bool
        let next_offset: AtlasDeskNumber?
        let rows: [Row]
        let additional_source_bytes_read: AtlasDeskNumber
    }
    private struct Row: Decodable { let line: AtlasDeskNumber? }
}

struct AtlasDeskSaveReceipt: Sendable {
    let effect: String
    let written: UInt64
    let checkpointBytes: UInt64
    let sourceBytes: UInt64
    let digest: String?
    let errorCode: String?
    let succeeded: Bool

    var message: String {
        if succeeded {
            return "Saved the reading desk with \(sourceBytes) original source bytes. \(written) bytes written; file and parent synchronization completed."
        }
        if effect == "none" {
            return "No checkpoint destination was created (\(errorCode ?? "unavailable")). Choose a new destination or retry the explicit save."
        }
        let stage: String
        switch effect {
        case "destination-created-incomplete": stage = "The destination contains an incomplete checkpoint."
        case "complete-file-sync-unconfirmed": stage = "The complete checkpoint was written, but file synchronization was not confirmed."
        case "complete-file-sync-requested": stage = "The complete checkpoint was written and file synchronization completed; parent synchronization was not confirmed."
        default: stage = "The checkpoint write outcome requires inspection."
        }
        return "\(written) bytes written. \(stage) Inspect the selected destination before retrying and use a new filename (\(errorCode ?? "unavailable"))."
    }

    static func decode(_ json: String?, state: AtlasDeskState) throws -> Self {
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "save", allowWriteError: true)
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let effects = ["none", "destination-created-incomplete", "complete-file-sync-unconfirmed",
                "complete-file-sync-requested", "complete-file-and-parent-sync-requested"]
            guard w.model_revision.value == state.revision, w.last_attempt.value == state.lastAttempt,
                  effects.contains(w.effect), w.bytes_written.value <= w.checkpoint_bytes.value,
                  w.checkpoint_bytes.value <= 64 * 1024 * 1024,
                  w.source_bytes.value == state.retainedBytes,
                  w.contains_source_payloads, w.contains_personal_labels, !w.encrypted, !w.overwritten,
                  !w.native_presented,
                  w.error == nil || (!w.error!.code.isEmpty && w.error!.code.utf8.count <= 512),
                  w.checkpoint_digest == nil || (w.checkpoint_digest!.utf8.count == 64 &&
                    w.checkpoint_digest!.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) })),
                  (w.status == "ok") == (w.error == nil),
                  (w.checkpoint_bytes.value == 0) == (w.checkpoint_digest == nil) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            switch w.effect {
            case "none":
                guard w.bytes_written.value == 0, w.error != nil else { throw AtlasReadingDeskError.invalidResponse }
            case "destination-created-incomplete":
                guard w.checkpoint_bytes.value > 0, w.bytes_written.value < w.checkpoint_bytes.value,
                      w.error != nil else { throw AtlasReadingDeskError.invalidResponse }
            case "complete-file-sync-unconfirmed", "complete-file-sync-requested":
                guard w.checkpoint_bytes.value > 0, w.bytes_written.value == w.checkpoint_bytes.value,
                      w.error != nil else { throw AtlasReadingDeskError.invalidResponse }
            case "complete-file-and-parent-sync-requested":
                guard w.checkpoint_bytes.value > 0, w.bytes_written.value == w.checkpoint_bytes.value,
                      w.error == nil else { throw AtlasReadingDeskError.invalidResponse }
            default: throw AtlasReadingDeskError.invalidResponse
            }
            return Self(effect: w.effect, written: w.bytes_written.value, checkpointBytes: w.checkpoint_bytes.value,
                sourceBytes: w.source_bytes.value, digest: w.checkpoint_digest, errorCode: w.error?.code,
                succeeded: w.status == "ok")
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, bytes_written, checkpoint_bytes, source_bytes: AtlasDeskNumber
        let status, effect: String
        let checkpoint_digest: String?
        let contains_source_payloads, contains_personal_labels, encrypted, overwritten, native_presented: Bool
        let error: AtlasDeskWire.Failure?
    }
}

/// A native save-panel review grants disclosure of this exact accepted desk,
/// not whichever bookmarks happen to be present after an asynchronous change.
struct AtlasDeskSourcePackTarget: Sendable {
    let state: AtlasDeskState
    func isCurrent(in current: AtlasDeskState?) -> Bool {
        current?.owner == state.owner && current?.revision == state.revision && current?.lastAttempt == state.lastAttempt
    }
    var selectionCount: Int {
        state.bookmarks.filter { $0.location.selection != nil }.count + state.observedPassages.count
    }
}

struct AtlasDeskSourcePackLimits: Sendable, Equatable {
    let sourceBytes: UInt64
    var outputBytes: UInt64 = 16 * 1024 * 1024
    var outputScalars: UInt64 = 16 * 1024 * 1024
    var isValid: Bool {
        outputBytes > 0 && outputBytes <= 16 * 1024 * 1024 && outputScalars > 0 && outputScalars <= 16 * 1024 * 1024
    }
}

struct AtlasDeskSourcePackReceipt: Sendable {
    let effect: String
    let written, exportBytes, exportScalars, selectedBytes: UInt64
    let exported, omittedNoSelection, omittedSourceLimit, omittedOutputLimit: UInt64
    let digest: String?
    let errorCode: String?
    let succeeded, complete: Bool
    var includedObservedPassages: UInt64 = 0
    var excludedObservedPassages: UInt64 = 0

    var message: String {
        if succeeded {
            let coverage = complete
                ? (includedObservedPassages > 0 ? "All bookmarked selections and observed passages are included."
                    : "All bookmarked selections are included.")
                : "Omitted source payloads: \(omittedNoSelection) without a saved selection, \(omittedSourceLimit) over the source budget and \(omittedOutputLimit) over the JSON budget. All exported records retain their labels, full notes and provenance."
            let observed = includedObservedPassages > 0
                ? " \(includedObservedPassages) observed passage records preserve original locations and observation evidence; their payloads contain only the selected bytes."
                : (excludedObservedPassages > 0
                    ? " Excluded \(excludedObservedPassages) observed passages and their notes; this host exports bookmarked captures only."
                    : "")
            return "Exported \(exported) selections (\(selectedBytes) original bytes). \(written) JSON bytes written; file and parent synchronization completed. \(coverage)\(observed)"
        }
        if effect == "none" { return "No export destination was created (\(errorCode ?? "unavailable")). Review the budget and choose a new filename." }
        let stage: String
        switch effect {
        case "destination-created-incomplete": stage = "The destination contains an incomplete source pack."
        case "complete-file-sync-unconfirmed": stage = "The complete pack was written; file synchronization was not confirmed."
        case "complete-file-sync-requested": stage = "The complete pack was written and file synchronization completed; parent synchronization was not confirmed."
        default: stage = "The export outcome requires inspection."
        }
        return "\(written) bytes written. \(stage) Inspect the destination before retrying and use a new filename (\(errorCode ?? "unavailable"))."
    }

    static func decode(_ json: String?, target: AtlasDeskSourcePackTarget, limits: AtlasDeskSourcePackLimits) throws -> Self {
        let state = target.state
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "export", allowWriteError: true)
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data), c = w.coverage
            let counts = [c.exported_selections.value, c.omitted_no_selection.value,
                c.omitted_source_limit.value, c.omitted_output_limit.value]
            let withObservations = w.pack_schema == "fcb.desk-source-pack/2"
            let bookmarks = UInt64(state.bookmarks.count), observations = UInt64(state.observedPassages.count)
            let includedObservations = withObservations ? observations : 0
            let total = bookmarks + includedObservations
            let observationCoverage: Bool
            if withObservations {
                observationCoverage = observations > 0 && c.total_observed_passages?.value == observations
                    && w.observed_passages_included == true && w.excluded_observed_passages?.value == 0
                    && w.completeness_scope == "all-bookmarked-selections-and-observed-passages"
            } else {
                // Accept earlier hosts only when the narrower coverage is
                // explicit. Legacy receipts without these fields are valid
                // solely for desks with no observed passages to omit.
                observationCoverage = (c.total_observed_passages?.value ?? 0) == 0
                    && (w.completeness_scope == nil || w.completeness_scope == "all-bookmarked-selections")
                    && ((w.observed_passages_included == nil && w.excluded_observed_passages == nil && observations == 0)
                        || (w.observed_passages_included == false && w.excluded_observed_passages?.value == observations))
            }
            guard limits.isValid, ["fcb.desk-source-pack/1", "fcb.desk-source-pack/2"].contains(w.pack_schema),
                  w.model_revision.value == state.revision, w.last_attempt.value == state.lastAttempt,
                  w.budgets.source_bytes.value == limits.sourceBytes,
                  w.budgets.output_bytes.value == limits.outputBytes, w.budgets.output_scalars.value == limits.outputScalars,
                  w.bytes_written.value <= w.export_bytes.value, w.export_bytes.value <= limits.outputBytes,
                  w.export_scalars.value <= limits.outputScalars, w.export_scalars.value <= w.export_bytes.value,
                  c.total_bookmarks.value == bookmarks, counts.allSatisfy({ $0 <= total }),
                  c.selected_original_bytes.value <= limits.sourceBytes,
                  w.contains_source_payloads == (c.selected_original_bytes.value > 0),
                  w.contains_personal_labels, w.contains_user_text, !w.redacted, !w.encrypted,
                  observationCoverage,
                  !w.overwritten, !w.live_roots_accessed, !w.native_presented, !w.power_loss_qualified,
                  w.error == nil || (!w.error!.code.isEmpty && w.error!.code.utf8.count <= 512),
                  (w.status == "ok") == (w.error == nil),
                  (w.export_bytes.value == 0) == (w.export_digest == nil),
                  w.export_digest == nil || (w.export_digest!.utf8.count == 64 &&
                    w.export_digest!.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) })) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            if w.export_bytes.value > 0 {
                let selected = state.bookmarks.compactMap { $0.location.selection }
                let observedBytes = withObservations
                    ? state.observedPassages.reduce(UInt64(0)) { $0 + $1.selection.count } : 0
                let selectedBytes = selected.reduce(observedBytes) { $0 + $1.end - $1.start }
                let selectedCount = UInt64(selected.count) + includedObservations
                guard counts.reduce(0, +) == total, w.export_scalars.value > 0,
                      c.omitted_no_selection.value == bookmarks - UInt64(selected.count),
                      c.exported_selections.value <= selectedCount,
                      c.selected_original_bytes.value <= selectedBytes,
                      c.selected_original_bytes.value <= w.export_bytes.value / 2,
                      w.complete == (c.exported_selections.value == total) else { throw AtlasReadingDeskError.invalidResponse }
            } else {
                guard counts.allSatisfy({ $0 == 0 }), c.selected_original_bytes.value == 0,
                      w.export_scalars.value == 0, !w.complete else { throw AtlasReadingDeskError.invalidResponse }
            }
            switch w.effect {
            case "none":
                guard w.bytes_written.value == 0, w.error != nil else { throw AtlasReadingDeskError.invalidResponse }
            case "destination-created-incomplete":
                guard w.export_bytes.value > 0, w.bytes_written.value < w.export_bytes.value,
                      w.error != nil else { throw AtlasReadingDeskError.invalidResponse }
            case "complete-file-sync-unconfirmed", "complete-file-sync-requested":
                guard w.export_bytes.value > 0, w.bytes_written.value == w.export_bytes.value,
                      w.error != nil else { throw AtlasReadingDeskError.invalidResponse }
            case "complete-file-and-parent-sync-requested":
                guard w.export_bytes.value > 0, w.bytes_written.value == w.export_bytes.value,
                      w.error == nil else { throw AtlasReadingDeskError.invalidResponse }
            default: throw AtlasReadingDeskError.invalidResponse
            }
            return Self(effect: w.effect, written: w.bytes_written.value, exportBytes: w.export_bytes.value,
                exportScalars: w.export_scalars.value, selectedBytes: c.selected_original_bytes.value,
                exported: c.exported_selections.value, omittedNoSelection: c.omitted_no_selection.value,
                omittedSourceLimit: c.omitted_source_limit.value, omittedOutputLimit: c.omitted_output_limit.value,
                digest: w.export_digest, errorCode: w.error?.code, succeeded: w.status == "ok", complete: w.complete,
                includedObservedPassages: includedObservations,
                excludedObservedPassages: w.excluded_observed_passages?.value ?? 0)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, bytes_written, export_bytes, export_scalars: AtlasDeskNumber
        let status, effect, pack_schema: String
        let export_digest: String?
        let budgets: Budgets
        let coverage: Coverage
        let complete, contains_source_payloads, contains_personal_labels, contains_user_text: Bool
        let redacted, encrypted, overwritten, live_roots_accessed, native_presented, power_loss_qualified: Bool
        let error: AtlasDeskWire.Failure?
        let observed_passages_included: Bool?
        let excluded_observed_passages: AtlasDeskNumber?
        let completeness_scope: String?
    }
    private struct Budgets: Decodable { let source_bytes, output_bytes, output_scalars: AtlasDeskNumber }
    private struct Coverage: Decodable {
        let total_bookmarks, exported_selections, omitted_no_selection, omitted_source_limit, omitted_output_limit, selected_original_bytes: AtlasDeskNumber
        let total_observed_passages: AtlasDeskNumber?
    }
}

enum AtlasDeskWire {
    // Full state can include 32 escaped path labels and 32 full personal notes.
    // Other receipts keep the original smaller framing allowance.
    static let maximumResponseBytes = 16 * 1024 * 1024
    static let maximumNonStateResponseBytes = 4 * 1024 * 1024
    struct Failure: Decodable { let code: String }
    private struct Header: Decodable {
        let schema, status: String
        let owner: AtlasDeskNumber
        let command: String?
        let error: Failure?
    }
    static func admit(_ json: String?, handle: UInt64, command: String, allowWriteError: Bool = false) throws -> Data {
        guard let json, !json.isEmpty, json.utf8.count <= maximumResponseBytes else { throw AtlasReadingDeskError.unavailable }
        let data = Data(json.utf8)
        let header: Header
        do { header = try JSONDecoder().decode(Header.self, from: data) }
        catch { throw AtlasReadingDeskError.invalidResponse }
        guard handle > 0, header.schema == "fcb.reading-desk/1", header.owner.value == handle,
              ["ok", "error"].contains(header.status) else { throw AtlasReadingDeskError.invalidResponse }
        let commandLimit = ["find-passages", "find-passages-next"].contains(command) ? maximumResponseBytes
            : (["find-captures", "find-captures-next"].contains(command) ? 8 * 1024 * 1024 : maximumNonStateResponseBytes)
        guard (command == "state" && header.command == "state") || data.count <= commandLimit else {
            throw AtlasReadingDeskError.invalidResponse
        }
        guard header.status != "ok" || header.error == nil else { throw AtlasReadingDeskError.invalidResponse }
        if header.status == "error", !(allowWriteError && header.command == command && ["save", "export"].contains(command)) {
            guard let code = header.error?.code, !code.isEmpty, code.utf8.count <= 512 else { throw AtlasReadingDeskError.invalidResponse }
            throw AtlasReadingDeskError.engine(code)
        }
        guard header.command == command else { throw AtlasReadingDeskError.invalidResponse }
        return data
    }
}

enum AtlasDeskRequest: Sendable {
    case start, state
    case capture(revision: UInt64, attempt: UInt64, path: String)
    case apply(revision: UInt64, attempt: UInt64, kind: UInt64, subject: UInt64, start: UInt64, end: UInt64, label: String)
    case annotate(revision: UInt64, attempt: UInt64, pane: UInt64, label: String, body: String)
    case editBookmark(revision: UInt64, attempt: UInt64, bookmark: UInt64, label: String, body: String)
    case bookmarkCopies(revision: UInt64, bookmark: UInt64, sequence: UInt64, pane: UInt64, start: UInt64, maxWork: UInt64)
    case suggestReattachment(revision: UInt64, bookmark: UInt64, sequence: UInt64, pane: UInt64,
        maxWork: UInt64, maxEdits: UInt64)
    case reattachRange(revision: UInt64, attempt: UInt64, bookmark: UInt64, sequence: UInt64, pane: UInt64,
        file: UInt64, sourceRevision: UInt64, start: UInt64, end: UInt64)
    case window(revision: UInt64, pane: UInt64, offset: UInt64)
    case keep(revision: UInt64, attempt: UInt64, reader: UInt64, start: UInt64, end: UInt64)
    case openReader(revision: UInt64, pane: UInt64, destination: UInt64)
    case restore(revision: UInt64, attempt: UInt64, path: String)
    case save(revision: UInt64, path: String, sourceBytes: UInt64)
    case exportSourcePack(revision: UInt64, path: String, limits: AtlasDeskSourcePackLimits)
}

struct AtlasReadingDeskTransport: Sendable {
    let create: @Sendable () -> UInt64
    let run: @Sendable (UInt64, AtlasDeskRequest) -> String?
    let cancel: @Sendable (UInt64) -> Bool
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    /// Explicit capability for the loaded reader registry used by import. An
    /// equal numeric handle in a different embedded transport is not authority.
    let readerDomain: UUID?
    let observed: AtlasDeskObservedTransport?
    let stream: AtlasDeskStreamTransport?
    let retainedPassage: AtlasDeskRetainedPassageTransport?
    /// Optional retained, all-open-source Find. Older embedded transports keep
    /// their existing Desk behavior without acquiring a pathname search route.
    let search: AtlasDeskSearchTransport?
    /// Independent Find over saved passage selections, including byte-only
    /// evidence. It never widens the existing open-pane search scope.
    let passageSearch: AtlasDeskPassageSearchTransport?

    init(create: @escaping @Sendable () -> UInt64,
        run: @escaping @Sendable (UInt64, AtlasDeskRequest) -> String?,
        cancel: @escaping @Sendable (UInt64) -> Bool,
        close: @escaping @Sendable (UInt64) -> Bool,
        retirementFailed: @escaping @Sendable () -> Void,
        readerDomain: UUID? = nil, observed: AtlasDeskObservedTransport? = nil,
        stream: AtlasDeskStreamTransport? = nil, retainedPassage: AtlasDeskRetainedPassageTransport? = nil,
        search: AtlasDeskSearchTransport? = nil, passageSearch: AtlasDeskPassageSearchTransport? = nil) {
        self.create = create; self.run = run; self.cancel = cancel; self.close = close
        self.retirementFailed = retirementFailed; self.readerDomain = readerDomain
        self.observed = observed; self.stream = stream; self.retainedPassage = retainedPassage
        self.search = search; self.passageSearch = passageSearch
    }
}

enum AtlasDeskSearchMode: UInt64, CaseIterable, Identifiable, Sendable {
    case literal = 0, expression = 1, identifier = 2, regex = 3
    var id: UInt64 { rawValue }
    var label: String {
        switch self { case .literal: return "Literal"; case .expression: return "Expression"; case .identifier: return "Identifier"; case .regex: return "Regex" }
    }
    var explanation: String {
        switch self {
        case .literal: return "Find decoded text in each open captured source, including overlapping matches."
        case .expression: return "Use quoted phrases, required terms and exclusions within each complete capture. Path and language filters are unavailable in this scope."
        case .identifier: return "Find whole identifier tokens, including comments and strings. Results do not establish compiler references."
        case .regex: return "Case-sensitive Regex supports character classes, alternation and repetition. Matches are leftmost, longest and nonoverlapping. Finite-width patterns search every admitted Desk capture; unbounded repetition requires at most 1 MiB in both original and decoded form. Incomplete coverage is shown below."
        }
    }
    func wireMode(caseSensitive: Bool) -> String {
        switch self {
        case .literal: return caseSensitive ? "exact-decoded-literal" : "unicode-lowercase-literal"
        case .expression: return "decoded-text-expression"
        case .identifier: return "whole-token-text-candidate"
        case .regex: return "decoded-text-regex"
        }
    }
}

enum AtlasDeskPassageSearchMode: UInt64, CaseIterable, Identifiable, Sendable {
    case text = 0, bytes = 1
    var id: UInt64 { rawValue }
    var label: String { self == .text ? "Text" : "Hex bytes" }
    var explanation: String {
        self == .text
            ? "Find decoded text within kept text selections. Byte-only passages remain outside text coverage."
            : "Find original bytes within every kept selection, including binary data and partial Unicode characters. Enter pairs such as 00 ff 61."
    }
    func wireMode(caseSensitive: Bool) -> String {
        self == .bytes ? "original-bytes" : (caseSensitive ? "exact-decoded-literal" : "unicode-lowercase-literal")
    }
}

struct AtlasDeskPassageSearchTransport: Sendable {
    let begin: @Sendable (UInt64, UInt64, UInt64, AtlasDeskPassageSearchMode, Bool, [UInt8]) -> String?
    let next: @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?
    let read: @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?
    let clear: @Sendable (UInt64, UInt64, UInt64) -> String?
    static let retainedLimit: UInt64 = 64
    static let maximumScanBytes: UInt64 = 32 * 1024 * 1024
    static let maximumQueryBytes = 1024

    /// Native hex framing only; matching and text decoding remain in Rust.
    static func payload(_ input: String, mode: AtlasDeskPassageSearchMode) -> [UInt8]? {
        if mode == .text {
            guard !input.isEmpty, input.utf8.count <= maximumQueryBytes else { return nil }
            return Array(input.utf8)
        }
        guard !input.isEmpty, input.utf8.count <= 8 * maximumQueryBytes else { return nil }
        var bytes: [UInt8] = [], high: UInt8?
        for scalar in input.utf8 {
            if [9, 10, 13, 32].contains(scalar) { continue }
            let nibble: UInt8
            switch scalar {
            case 48...57: nibble = scalar - 48
            case 65...70: nibble = scalar - 55
            case 97...102: nibble = scalar - 87
            default: return nil
            }
            if let first = high {
                guard bytes.count < maximumQueryBytes else { return nil }
                bytes.append(first * 16 + nibble); high = nil
            } else { high = nibble }
        }
        return !bytes.isEmpty && high == nil ? bytes : nil
    }
    static func hex(_ bytes: [UInt8]) -> String {
        let digits = Array("0123456789abcdef".utf8)
        return String(decoding: bytes.flatMap { [digits[Int($0 >> 4)], digits[Int($0 & 15)]] }, as: UTF8.self)
    }
}

/// A separate closed scope of saved selections. Shared observation backing is
/// not deduplicated: two saved passages retain their own notes and occurrences.
struct AtlasDeskPassageSearchPage: Sendable {
    struct Entry: Decodable, Sendable, Identifiable {
        let passage_index: AtlasDeskNumber
        let observation: AtlasDeskObservation
        let passage: AtlasDeskObservedPassage
        let state: String
        let search_complete: Bool
        let matches_seen, scanned_bytes, skipped_matches, retained_hits: AtlasDeskNumber
        var id: UInt64 { passage_index.value }
        func target(in state: AtlasDeskState) -> AtlasDeskObservedTarget? {
            guard state.observations.contains(observation) else { return nil }
            return AtlasDeskObservedTarget(state: state, passage: passage)
        }
        func sameSelection(as other: Self) -> Bool {
            id == other.id && observation == other.observation && passage.matches(other.passage)
        }
    }
    struct Hit: Decodable, Sendable, Identifiable {
        let hit, passage_index, scope_occurrence_id, passage_occurrence_id: AtlasDeskNumber
        let original_range: AtlasDeskObservedRange
        let original_hex: String
        private let matched_text: AtlasDeskPresentOptional<String>
        private let text_range: AtlasDeskPresentOptional<AtlasDeskRange>
        var id: UInt64 { hit.value }
        var text: String? { matched_text.value }
        var textRange: AtlasDeskRange? { text_range.value }
        func matches(_ other: Self) -> Bool {
            let sameText: Bool
            switch (text, other.text) {
            case (nil, nil): sameText = true
            case (let lhs?, let rhs?): sameText = lhs.utf8.elementsEqual(rhs.utf8)
            default: sameText = false
            }
            return id == other.id && passage_index.value == other.passage_index.value
                && scope_occurrence_id.value == other.scope_occurrence_id.value
                && passage_occurrence_id.value == other.passage_occurrence_id.value
                && original_range == other.original_range && original_hex == other.original_hex
                && textRange == other.textRange && sameText
        }
    }
    let owner, generation, scopeGeneration, scopeRevision: UInt64
    let mode: AtlasDeskPassageSearchMode
    let caseSensitive: Bool
    let payload: [UInt8]
    let startAfter, matchesSeen, scannedBytes: UInt64
    let nextStartAfter: UInt64?
    let complete, rowsTruncated: Bool
    let excludedPassages, unavailablePassages, unexaminedPassages: UInt64
    let entries: [Entry]
    let hits: [Hit]
    var queryDescription: String {
        mode == .bytes ? AtlasDeskPassageSearchTransport.hex(payload) : String(decoding: payload, as: UTF8.self)
    }
    var summary: String {
        let count = complete ? "\(matchesSeen) matches" : "At least \(matchesSeen) matches"
        let rows = hits.first.flatMap { first in hits.last.map { " · showing \(first.scope_occurrence_id.value)–\($0.scope_occurrence_id.value)" } } ?? ""
        let excluded = excludedPassages == 0 ? "" : " · \(excludedPassages) byte-only passages excluded from Text"
        return "\(count)\(rows) in \(entries.count) kept selections\(excluded)."
    }
    func target(for hit: Hit, in state: AtlasDeskState?) -> AtlasDeskObservedTarget? {
        guard let state, state.owner == owner, hits.contains(where: { $0.matches(hit) }),
              hit.passage_index.value < UInt64(entries.count) else { return nil }
        return entries[Int(hit.passage_index.value)].target(in: state)
    }
    func matchesKeptPassages(in state: AtlasDeskState?) -> Bool {
        guard let state, state.owner == owner, entries.count == state.observedPassages.count else { return false }
        return entries.allSatisfy { $0.target(in: state) != nil }
    }
    static func decode(_ json: String?, state: AtlasDeskState, generation: UInt64,
        mode: AtlasDeskPassageSearchMode, caseSensitive: Bool, payload: [UInt8], previous: Self? = nil) throws -> Self {
        let data = try AtlasDeskWire.admit(json, handle: state.owner,
            command: previous == nil ? "find-passages" : "find-passages-next")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let start = previous?.nextStartAfter ?? 0
            guard generation > 0, !payload.isEmpty, payload.count <= 1024,
                  w.model_revision.value == state.revision, w.last_attempt.value == state.lastAttempt,
                  w.query_generation.value == generation, w.scope_generation.value == (previous?.scopeGeneration ?? generation),
                  w.scope_model_revision.value == (previous?.scopeRevision ?? state.revision),
                  w.scope == "kept-passage-selections", w.occurrence_basis == "passage-occurrences-in-frozen-order",
                  w.mode == mode.wireMode(caseSensitive: caseSensitive), w.case_sensitive == caseSensitive,
                  mode != .bytes || caseSensitive, w.count_all_matches,
                  w.scan_input == (mode == .bytes ? "original-bytes" : "decoded-utf8"),
                  w.retained_limit.value == AtlasDeskPassageSearchTransport.retainedLimit,
                  w.max_scan_bytes.value == AtlasDeskPassageSearchTransport.maximumScanBytes,
                  w.page_start_after.value == start, w.skipped_matches.value == min(start, w.matches_seen.value),
                  w.scanned_bytes.value <= w.max_scan_bytes.value, w.passage_count.value <= 32,
                  w.passage_count.value == UInt64(w.passages.count),
                  w.retained_hits.value == UInt64(w.hits.count), w.hits.count <= 64,
                  w.search_complete == w.match_count_complete,
                  w.additional_source_bytes_read.value == 0, !w.native_presented else { throw AtlasReadingDeskError.invalidResponse }
            if mode == .text {
                guard w.needle_hex.value == nil, let needle = w.needle.value,
                      needle.utf8.elementsEqual(payload) else { throw AtlasReadingDeskError.invalidResponse }
            } else {
                guard w.needle.value == nil, w.needle_hex.value == AtlasDeskPassageSearchTransport.hex(payload) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            }
            var seen: UInt64 = 0, scanned: UInt64 = 0, skipped: UInt64 = 0, retained: UInt64 = 0
            var completed: UInt64 = 0, excluded: UInt64 = 0, unavailable: UInt64 = 0, unexamined: UInt64 = 0
            guard Set(w.passages.map { $0.passage.id }).count == w.passages.count,
                  previous.map({ $0.entries.count == w.passages.count }) ?? (w.passages.count == state.observedPassages.count) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            for (index, entry) in w.passages.enumerated() {
                let selection = entry.passage.selection
                guard entry.id == UInt64(index), entry.passage.observation == entry.observation.id,
                      entry.observation.capturedRange.start <= selection.start,
                      selection.end <= entry.observation.capturedRange.end,
                      entry.passage.kind == .bytes || entry.observation.encoding != "unselected",
                      entry.search_complete == (entry.state == "complete"),
                      entry.matches_seen.value <= selection.count * 3,
                      entry.scanned_bytes.value <= selection.count * 3,
                      entry.skipped_matches.value <= entry.matches_seen.value,
                      entry.retained_hits.value <= entry.matches_seen.value else { throw AtlasReadingDeskError.invalidResponse }
                if let previous {
                    guard entry.sameSelection(as: previous.entries[index]) else { throw AtlasReadingDeskError.invalidResponse }
                } else if entry.target(in: state) == nil || entry.passage.id != state.observedPassages[index].id {
                    throw AtlasReadingDeskError.invalidResponse
                }
                switch entry.state {
                case "complete": completed += 1
                case "excluded-byte-passage":
                    guard mode == .text, entry.passage.kind == .bytes else { throw AtlasReadingDeskError.invalidResponse }
                    excluded += 1
                case "unsupported-text":
                    guard mode == .text, entry.passage.kind == .text else { throw AtlasReadingDeskError.invalidResponse }
                    unavailable += 1
                case "scan-byte-limit": unavailable += 1
                case "unexamined": unexamined += 1
                default: throw AtlasReadingDeskError.invalidResponse
                }
                if !entry.search_complete {
                    guard entry.matches_seen.value == 0, entry.scanned_bytes.value == 0,
                          entry.skipped_matches.value == 0, entry.retained_hits.value == 0 else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                }
                if mode == .text && entry.passage.kind == .bytes && entry.state != "excluded-byte-passage" {
                    throw AtlasReadingDeskError.invalidResponse
                }
                if mode == .bytes && entry.search_complete {
                    guard entry.scanned_bytes.value == selection.count, entry.matches_seen.value <= selection.count else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                }
                seen += entry.matches_seen.value; scanned += entry.scanned_bytes.value
                skipped += entry.skipped_matches.value; retained += entry.retained_hits.value
            }
            guard seen == w.matches_seen.value, scanned == w.scanned_bytes.value,
                  skipped == w.skipped_matches.value, retained == w.retained_hits.value,
                  completed == w.complete_passages.value, excluded == w.excluded_passages.value,
                  unavailable == w.unavailable_passages.value, unexamined == w.unexamined_passages.value,
                  w.search_complete == (completed + excluded == w.passage_count.value) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            var occurrence = start
            for (index, hit) in w.hits.enumerated() {
                guard hit.id == UInt64(index), hit.passage_index.value < UInt64(w.passages.count),
                      occurrence < UInt64.max, hit.scope_occurrence_id.value == occurrence + 1,
                      hit.scope_occurrence_id.value <= seen else { throw AtlasReadingDeskError.invalidResponse }
                let entry = w.passages[Int(hit.passage_index.value)]
                let before = w.passages.prefix(Int(hit.passage_index.value)).reduce(UInt64(0)) { $0 + $1.matches_seen.value }
                let range = hit.original_range
                guard entry.search_complete, hit.passage_occurrence_id.value > 0,
                      hit.passage_occurrence_id.value <= entry.matches_seen.value,
                      hit.scope_occurrence_id.value == before + hit.passage_occurrence_id.value,
                      range.start < range.end, range.start >= entry.passage.selection.start,
                      range.end <= entry.passage.selection.end, range.end - range.start <= 12 * 1024,
                      AtlasDeskObservation.validHex(hit.original_hex, bytes: range.end - range.start) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                if mode == .bytes {
                    guard hit.text == nil, hit.textRange == nil,
                          hit.original_hex == AtlasDeskPassageSearchTransport.hex(payload) else { throw AtlasReadingDeskError.invalidResponse }
                } else {
                    guard let text = hit.text, !text.isEmpty, text.utf8.count <= 12 * 1024,
                          let textRange = hit.textRange, textRange.start < textRange.end,
                          textRange.end - textRange.start == UInt64(text.utf8.count),
                          textRange.end <= entry.passage.selection.count * 3,
                          !caseSensitive || text.utf8.elementsEqual(payload) else { throw AtlasReadingDeskError.invalidResponse }
                }
                occurrence = hit.scope_occurrence_id.value
            }
            for entry in w.passages {
                guard UInt64(w.hits.filter { $0.passage_index.value == entry.id }.count) == entry.retained_hits.value else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            }
            let end = start.addingReportingOverflow(UInt64(w.hits.count))
            let more = !end.overflow && end.partialValue < seen
            let expectedNext = more && !w.hits.isEmpty ? end.partialValue : nil
            guard w.has_more_matches == more, w.next_start_after.value?.value == expectedNext,
                  w.rows_truncated == (seen > UInt64(w.hits.count)) else { throw AtlasReadingDeskError.invalidResponse }
            return Self(owner: state.owner, generation: generation, scopeGeneration: w.scope_generation.value,
                scopeRevision: w.scope_model_revision.value, mode: mode, caseSensitive: caseSensitive,
                payload: payload, startAfter: start, matchesSeen: seen, scannedBytes: scanned,
                nextStartAfter: expectedNext, complete: w.search_complete, rowsTruncated: w.rows_truncated,
                excludedPassages: excluded, unavailablePassages: unavailable, unexaminedPassages: unexamined,
                entries: w.passages, hits: w.hits)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, query_generation, scope_generation, scope_model_revision: AtlasDeskNumber
        let scope, occurrence_basis, mode, scan_input: String
        let needle, needle_hex: AtlasDeskPresentOptional<String>
        let case_sensitive, count_all_matches: Bool
        let retained_limit, max_scan_bytes, page_start_after, skipped_matches, scanned_bytes: AtlasDeskNumber
        let matches_seen, retained_hits, passage_count, complete_passages, excluded_passages: AtlasDeskNumber
        let unavailable_passages, unexamined_passages: AtlasDeskNumber
        let next_start_after: AtlasDeskPresentOptional<AtlasDeskNumber>
        let has_more_matches, search_complete, match_count_complete, rows_truncated: Bool
        let passages: [Entry]
        let hits: [Hit]
        let additional_source_bytes_read: AtlasDeskNumber
        let native_presented: Bool
    }
}

/// A verified query hit plus the saved passage read through that accepted
/// query. Neither a row label nor an edited query draft grants read authority.
struct AtlasDeskPassageSearchFocus: Sendable {
    let page: AtlasDeskObservedPage
    let hit: AtlasDeskPassageSearchPage.Hit
    let byteWindow: AtlasByteWindow?
    let before, matched, after: String?
    static func decode(_ json: String?, state: AtlasDeskState, result: AtlasDeskPassageSearchPage,
        hit: AtlasDeskPassageSearchPage.Hit) throws -> Self {
        guard let target = result.target(for: hit, in: state) else { throw AtlasReadingDeskError.staleNote }
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "read-passage-hit")
        do {
            let receipt = try JSONDecoder().decode(Wire.self, from: data)
            guard receipt.query_generation.value == result.generation, receipt.match.matches(hit) else {
                throw AtlasReadingDeskError.invalidResponse
            }
            let page = try AtlasDeskObservedPage.decode(json, state: state, target: target, command: "read-passage-hit")
            let bytes = try AtlasByteWindow(start: target.passage.selection.start,
                end: target.passage.selection.end, originalHex: page.originalHex, nextOffset: nil)
            guard bytes.sliceHex(start: hit.original_range.start, end: hit.original_range.end) == hit.original_hex else {
                throw AtlasReadingDeskError.invalidResponse
            }
            if result.mode == .bytes {
                let lower = max(bytes.start, hit.original_range.start >= 160 ? hit.original_range.start - 160 : 0)
                let upper = hit.original_range.end + min(160, bytes.end - hit.original_range.end)
                guard let hex = bytes.sliceHex(start: lower, end: upper) else { throw AtlasReadingDeskError.invalidResponse }
                let focused = try AtlasByteWindow(start: lower, end: upper, originalHex: hex, nextOffset: nil)
                return Self(page: page, hit: hit, byteWindow: focused, before: nil, matched: nil, after: nil)
            }
            guard let text = page.text, page.containsReplacements == false,
                  let range = hit.textRange, let matched = hit.text,
                  range.end <= UInt64(text.utf8.count) else { throw AtlasReadingDeskError.invalidResponse }
            let utf8 = Array(text.utf8), start = Int(range.start), end = Int(range.end)
            guard let before = String(bytes: utf8[..<start], encoding: .utf8),
                  let actual = String(bytes: utf8[start..<end], encoding: .utf8),
                  let after = String(bytes: utf8[end...], encoding: .utf8),
                  actual.utf8.elementsEqual(matched.utf8) else { throw AtlasReadingDeskError.invalidResponse }
            let encoding: String.Encoding
            switch target.observation.encoding {
            case "utf8": encoding = .utf8
            case "utf16le": encoding = .utf16LittleEndian
            case "utf16be": encoding = .utf16BigEndian
            default: throw AtlasReadingDeskError.invalidResponse
            }
            guard let prefix = before.data(using: encoding), let selected = matched.data(using: encoding),
                  hit.original_range.start == target.passage.selection.start + UInt64(prefix.count),
                  hit.original_range.end - hit.original_range.start == UInt64(selected.count),
                  AtlasDeskPassageSearchTransport.hex(Array(selected)) == hit.original_hex else {
                throw AtlasReadingDeskError.invalidResponse
            }
            return Self(page: page, hit: hit, byteWindow: nil, before: before, matched: matched, after: after)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let query_generation: AtlasDeskNumber
        let match: AtlasDeskPassageSearchPage.Hit
    }
}

enum AtlasDeskPassageSearchClear {
    static func decode(_ json: String?, state: AtlasDeskState, generation: UInt64) throws {
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "clear-passage-query")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard w.model_revision.value == state.revision, w.last_attempt.value == state.lastAttempt,
                  w.query_generation.value == generation, w.accepted_passage_query_generation.value == nil,
                  w.additional_source_bytes_read.value == 0, !w.native_presented else { throw AtlasReadingDeskError.invalidResponse }
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, query_generation, additional_source_bytes_read: AtlasDeskNumber
        let accepted_passage_query_generation: AtlasDeskPresentOptional<AtlasDeskNumber>
        let native_presented: Bool
    }
}

/// Bounded operations on the Desk's already retained sources. A query owns a
/// frozen deduplicated source scope; its later windows never acquire live paths.
struct AtlasDeskSearchTransport: Sendable {
    let begin: @Sendable (UInt64, UInt64, UInt64, AtlasDeskSearchMode, Bool, String) -> String?
    let next: @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?
    let activate: @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    let clear: @Sendable (UInt64, UInt64, UInt64) -> String?
    let supportsRegex: Bool
    init(begin: @escaping @Sendable (UInt64, UInt64, UInt64, AtlasDeskSearchMode, Bool, String) -> String?,
        next: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?,
        activate: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?,
        clear: @escaping @Sendable (UInt64, UInt64, UInt64) -> String?, supportsRegex: Bool = false) {
        self.begin = begin; self.next = next; self.activate = activate; self.clear = clear
        self.supportsRegex = supportsRegex
    }
    static let retainedLimit: UInt64 = 64
    static let maximumScanBytes: UInt64 = 32 * 1024 * 1024
    static let maximumQueryBytes = 1024
    static let regexTransitionLimit: UInt64 = 64 * 1024 * 1024
    static let maximumRegexSourceBytes: UInt64 = 1024 * 1024
    static let maximumFiniteRegexSourceBytes: UInt64 = 32 * 1024 * 1024
    static let maximumRegexWitnessBytes: UInt64 = 16 * 1024
    static func validQuery(_ query: String) -> Bool {
        !query.isEmpty && query.utf8.count <= maximumQueryBytes
    }
}

/// Search result authority is independent of the Desk's current location and
/// notes. Every row names an exact retained source in the accepted frozen scope.
/// Swift checks the receipt and never matches or decodes source content itself.
struct AtlasDeskSearchPage: Sendable {
    /// Rust supplies the compiled width proof. Swift validates its bounded
    /// receipt and keeps the same policy across frozen-scope continuations.
    struct RegexAdmission: Sendable, Equatable {
        let strategy: String
        let maximumScalars: UInt64?
        let sourceLimit: UInt64
    }
    struct Source: Decodable, Sendable, Identifiable {
        let source_index, preferred_pane, file_id, source_revision, source_bytes: AtlasDeskNumber
        let panes: [AtlasDeskNumber]
        let label, state: String
        let search_complete, match_count_complete: Bool
        let matches_seen, scanned_bytes, scan_bytes_read, skipped_matches, retained_hits: AtlasDeskNumber
        let unsupported_at: AtlasDeskPresentOptional<AtlasDeskNumber>
        let expression_qualified: AtlasDeskPresentOptional<Bool>
        let transitions: AtlasDeskNumber?
        var id: UInt64 { source_index.value }
        var paneIDs: [UInt64] { panes.map(\.value) }
        func contains(_ pane: AtlasDeskPane) -> Bool {
            pane.location.file == file_id.value && pane.location.revision == source_revision.value
        }
        func sameCapture(as other: Self) -> Bool {
            id == other.id && preferred_pane.value == other.preferred_pane.value
                && paneIDs == other.paneIDs && file_id.value == other.file_id.value
                && source_revision.value == other.source_revision.value
                && source_bytes.value == other.source_bytes.value && label.utf8.elementsEqual(other.label.utf8)
        }
    }
    struct Hit: Decodable, Sendable, Identifiable {
        let hit, source_index, scope_occurrence_id, source_occurrence_id: AtlasDeskNumber
        let file_id, source_revision, preferred_pane: AtlasDeskNumber
        let original_range: AtlasDeskRange
        let matched_text, original_hex: String
        var id: UInt64 { hit.value }
    }
    let owner, generation, scopeGeneration, scopeRevision: UInt64
    let regexAdmission: RegexAdmission?
    let query: String
    let mode: AtlasDeskSearchMode
    let caseSensitive: Bool
    let startAfter, skipped: UInt64
    let nextStartAfter: UInt64?
    let matchesSeen: UInt64
    let complete: Bool
    let rowsTruncated: Bool
    let scannedBytes: UInt64
    let completeSources, unavailableSources, unexaminedSources: UInt64
    let sources: [Source]
    let hits: [Hit]

    var totalMatches: UInt64 { matchesSeen }
    var pageStart: UInt64 { startAfter }
    var sourceBytes: UInt64 { sources.reduce(0) { $0 + $1.source_bytes.value } }
    var summary: String {
        let count = complete ? "\(totalMatches) matches" : "At least \(totalMatches) matches"
        let rows = hits.first.flatMap { first in hits.last.map { " · showing \(first.scope_occurrence_id.value)–\($0.scope_occurrence_id.value)" } } ?? ""
        let coverage = "\(completeSources) of \(sources.count) captured sources fully searched"
        return "\(count)\(rows). \(coverage)."
    }
    func source(for hit: Hit) -> Source? {
        sources.first { $0.id == hit.source_index.value && $0.file_id.value == hit.file_id.value
            && $0.source_revision.value == hit.source_revision.value }
    }
    func livePane(for hit: Hit, in state: AtlasDeskState?) -> AtlasDeskPane? {
        guard let state, state.owner == owner, let source = source(for: hit) else { return nil }
        return state.panes.first { $0.id == source.preferred_pane.value && source.contains($0) }
            ?? state.panes.first { source.contains($0) }
    }
    func matchesOpenSources(in state: AtlasDeskState?) -> Bool {
        guard let state, state.owner == owner,
              state.panes.count == sources.reduce(0, { $0 + $1.panes.count }) else { return false }
        return sources.allSatisfy { source in
            source.paneIDs.allSatisfy { id in state.panes.contains { $0.id == id && source.contains($0) } }
        }
    }

    static func decode(_ json: String?, state: AtlasDeskState, generation: UInt64,
        query: String, mode: AtlasDeskSearchMode, caseSensitive: Bool,
        previous: Self? = nil) throws -> Self {
        let command = previous == nil ? "find-captures" : "find-captures-next"
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: command)
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let start = previous?.nextStartAfter ?? 0
            var regexAdmission: RegexAdmission?
            if mode == .expression {
                guard w.query_syntax == "fcb-bounded-expression/1", w.predicate_scope == "one-retained-capture",
                      let primary = w.primary_needle, AtlasDeskSearchTransport.validQuery(primary) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            } else if mode == .regex {
                guard caseSensitive, w.query_syntax == "fcb-bounded-regex/1",
                      w.match_policy == "leftmost-longest-nonoverlapping",
                      w.requested_mode == "regex", w.realized_mode == "decoded-text-regex",
                      w.transition_limit?.value == AtlasDeskSearchTransport.regexTransitionLimit,
                      let transitions = w.transitions, transitions.value <= AtlasDeskSearchTransport.regexTransitionLimit,
                      let strategy = w.regex_strategy, let sourceLimit = w.max_regex_source_bytes?.value,
                      w.max_match_witness_bytes?.value == AtlasDeskSearchTransport.maximumRegexWitnessBytes,
                      w.predicate_scope == nil, w.primary_needle == nil else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                let width = w.max_match_scalars?.value
                switch strategy {
                case "finite-windowed":
                    guard let width, width > 0, width < 256,
                          sourceLimit == AtlasDeskSearchTransport.maximumFiniteRegexSourceBytes else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                case "complete-capture":
                    guard width == nil, sourceLimit == AtlasDeskSearchTransport.maximumRegexSourceBytes else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                default: throw AtlasReadingDeskError.invalidResponse
                }
                regexAdmission = RegexAdmission(strategy: strategy, maximumScalars: width, sourceLimit: sourceLimit)
                if let previous, previous.regexAdmission != regexAdmission {
                    throw AtlasReadingDeskError.invalidResponse
                }
            } else if w.query_syntax != nil || w.predicate_scope != nil || w.primary_needle != nil {
                throw AtlasReadingDeskError.invalidResponse
            }
            if mode != .regex, w.match_policy != nil || w.requested_mode != nil || w.realized_mode != nil
                || w.transition_limit != nil || w.transitions != nil || w.max_regex_source_bytes != nil
                || w.max_match_witness_bytes != nil || w.regex_strategy != nil || w.max_match_scalars != nil {
                throw AtlasReadingDeskError.invalidResponse
            }
            guard generation > 0, w.query_generation.value == generation,
                  w.model_revision.value == state.revision, w.last_attempt.value == state.lastAttempt,
                  w.scope == "open-desk-captures", w.occurrence_basis == "observed-matches-in-frozen-source-order",
                  w.scope_generation.value == (previous?.scopeGeneration ?? generation),
                  w.scope_model_revision.value == (previous?.scopeRevision ?? state.revision),
                  w.needle.utf8.elementsEqual(query.utf8), AtlasDeskSearchTransport.validQuery(query),
                  w.mode == mode.wireMode(caseSensitive: caseSensitive),
                  w.case_sensitive == caseSensitive, w.count_all_matches,
                  w.retained_limit.value == AtlasDeskSearchTransport.retainedLimit,
                  w.max_scan_bytes.value == AtlasDeskSearchTransport.maximumScanBytes,
                  w.page_start_after.value == start, w.skipped_matches.value <= start,
                  w.pane_count.value <= 8, w.source_count.value <= w.pane_count.value,
                  w.source_count.value == UInt64(w.sources.count),
                  w.duplicate_panes.value == w.pane_count.value - w.source_count.value,
                  w.pane_count.value == UInt64(w.sources.reduce(0) { $0 + $1.panes.count }),
                  w.complete_sources.value <= w.source_count.value,
                  w.unavailable_sources.value <= w.source_count.value,
                  w.unexamined_sources.value <= w.source_count.value,
                  w.complete_sources.value + w.unavailable_sources.value + w.unexamined_sources.value == w.source_count.value,
                  w.search_complete == w.match_count_complete,
                  w.search_complete == (w.complete_sources.value == w.source_count.value),
                  w.hits.count <= Int(AtlasDeskSearchTransport.retainedLimit),
                  w.retained_hits.value == UInt64(w.hits.count),
                  w.scan_bytes_read.value <= w.max_scan_bytes.value,
                  w.scanned_bytes.value <= w.scan_bytes_read.value,
                  w.additional_source_bytes_read.value == 0, !w.native_presented else {
                throw AtlasReadingDeskError.invalidResponse
            }
            let sources = w.sources
            let paneIDs = sources.flatMap(\.paneIDs)
            guard Set(paneIDs).count == paneIDs.count,
                  Set(sources.map { "\($0.file_id.value):\($0.source_revision.value)" }).count == sources.count else {
                throw AtlasReadingDeskError.invalidResponse
            }
            var totalBytes: UInt64 = 0, totalSeen: UInt64 = 0, totalRead: UInt64 = 0, totalScanned: UInt64 = 0
            var totalRetained: UInt64 = 0, totalSkipped: UInt64 = 0, completeCount: UInt64 = 0
            var unavailableCount: UInt64 = 0, unexaminedCount: UInt64 = 0
            var totalTransitions: UInt64 = 0
            let states = mode == .regex
                ? ["complete-observed-input", "unsupported-text", "byte-limit", "regex-source-limit", "decoded-limit", "work-limit", "unexamined"]
                : ["complete-observed-input", "unsupported-text", "byte-limit", "read-call-limit", "short-read", "unexamined"]
            for (index, source) in sources.enumerated() {
                guard source.id == UInt64(index), source.file_id.value > 0, source.source_revision.value > 0,
                      !source.panes.isEmpty, source.panes.count <= 8, source.paneIDs.allSatisfy({ $0 > 0 }),
                      source.paneIDs.contains(source.preferred_pane.value),
                      !source.label.isEmpty, source.label.utf8.count <= 16_384,
                      source.source_bytes.value <= 4 * 1024 * 1024,
                      source.scan_bytes_read.value <= source.source_bytes.value,
                      source.scanned_bytes.value <= source.scan_bytes_read.value,
                      source.matches_seen.value <= source.source_bytes.value,
                      source.retained_hits.value <= source.matches_seen.value,
                      source.skipped_matches.value <= source.matches_seen.value,
                      source.search_complete == source.match_count_complete,
                      source.search_complete == (source.state == "complete-observed-input"),
                      states.contains(source.state),
                      source.unsupported_at.value.map({ $0.value <= source.source_bytes.value }) ?? true else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                if mode != .expression, source.expression_qualified.value != nil { throw AtlasReadingDeskError.invalidResponse }
                if mode == .regex {
                    guard let admission = regexAdmission, let transitions = source.transitions,
                          transitions.value <= AtlasDeskSearchTransport.regexTransitionLimit,
                          source.unsupported_at.value == nil,
                          source.scanned_bytes.value == source.scan_bytes_read.value,
                          source.source_bytes.value <= admission.sourceLimit
                            || source.state == "regex-source-limit" || source.state == "unexamined",
                          admission.strategy != "finite-windowed" || source.state != "decoded-limit",
                          !source.search_complete || source.scanned_bytes.value == source.source_bytes.value,
                          source.search_complete || (source.matches_seen.value == 0
                            && source.skipped_matches.value == 0 && source.retained_hits.value == 0) else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                    if ["unexamined", "regex-source-limit", "byte-limit"].contains(source.state),
                       source.scanned_bytes.value != 0 || transitions.value != 0 {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                    if source.state == "regex-source-limit",
                       source.source_bytes.value <= admission.sourceLimit {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                    totalTransitions += transitions.value
                } else if source.transitions != nil { throw AtlasReadingDeskError.invalidResponse }
                if source.state == "unexamined" {
                    guard source.scanned_bytes.value == 0, source.scan_bytes_read.value == 0,
                          source.matches_seen.value == 0, source.retained_hits.value == 0,
                          source.skipped_matches.value == 0, source.unsupported_at.value == nil,
                          source.expression_qualified.value == nil else { throw AtlasReadingDeskError.invalidResponse }
                }
                if let previous {
                    guard previous.sources.indices.contains(index), source.sameCapture(as: previous.sources[index]) else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                } else {
                    guard source.paneIDs.allSatisfy({ id in state.panes.contains { $0.id == id && source.contains($0) } }),
                          let preferred = state.panes.first(where: { $0.id == source.preferred_pane.value }),
                          source.label.utf8.elementsEqual(preferred.label.utf8) else { throw AtlasReadingDeskError.invalidResponse }
                }
                totalBytes += source.source_bytes.value; totalSeen += source.matches_seen.value
                totalRead += source.scan_bytes_read.value; totalScanned += source.scanned_bytes.value
                totalRetained += source.retained_hits.value; totalSkipped += source.skipped_matches.value
                if source.search_complete { completeCount += 1 }
                else if source.state == "unexamined" { unexaminedCount += 1 }
                else { unavailableCount += 1 }
            }
            guard totalBytes <= 32 * 1024 * 1024, totalSeen == w.matches_seen.value,
                  totalRead == w.scan_bytes_read.value, totalScanned == w.scanned_bytes.value,
                  totalRetained == w.retained_hits.value, totalSkipped == w.skipped_matches.value,
                  completeCount == w.complete_sources.value,
                  unavailableCount == w.unavailable_sources.value, unexaminedCount == w.unexamined_sources.value,
                  previous != nil || paneIDs.count == state.panes.count,
                  previous == nil || sources.count == previous!.sources.count,
                  w.skipped_matches.value == min(start, totalSeen) else { throw AtlasReadingDeskError.invalidResponse }
            if mode == .regex, totalTransitions != w.transitions?.value { throw AtlasReadingDeskError.invalidResponse }
            var lastOccurrence = start
            let witnessLimit: UInt64 = mode == .regex ? AtlasDeskSearchTransport.maximumRegexWitnessBytes : 12 * 1024
            for (index, hit) in w.hits.enumerated() {
                guard hit.id == UInt64(index), hit.source_index.value < UInt64(sources.count) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                let source = sources[Int(hit.source_index.value)]
                let bytes = hit.original_range.end - hit.original_range.start
                guard hit.file_id.value == source.file_id.value, hit.source_revision.value == source.source_revision.value,
                      hit.preferred_pane.value == source.preferred_pane.value,
                      hit.scope_occurrence_id.value == lastOccurrence + 1,
                      hit.scope_occurrence_id.value <= totalSeen,
                      hit.source_occurrence_id.value > 0, hit.source_occurrence_id.value <= source.matches_seen.value,
                      hit.original_range.start < hit.original_range.end,
                      hit.original_range.end <= source.source_bytes.value,
                      bytes <= witnessLimit, !hit.matched_text.isEmpty, hit.matched_text.utf8.count <= Int(witnessLimit),
                      hit.original_hex.utf8.count == Int(bytes * 2),
                      hit.original_hex.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                if caseSensitive && mode != .expression && mode != .regex && !hit.matched_text.utf8.elementsEqual(query.utf8) {
                    throw AtlasReadingDeskError.invalidResponse
                }
                lastOccurrence = hit.scope_occurrence_id.value
            }
            for source in sources {
                guard UInt64(w.hits.filter { $0.source_index.value == source.id }.count) == source.retained_hits.value else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            }
            let remaining = totalSeen > start + UInt64(w.hits.count)
            guard w.has_more_matches == remaining,
                  w.next_start_after.value?.value == (remaining && !w.hits.isEmpty ? start + UInt64(w.hits.count) : nil),
                  !w.rows_truncated || totalSeen > UInt64(w.hits.count) else { throw AtlasReadingDeskError.invalidResponse }
            return Self(owner: state.owner, generation: generation, scopeGeneration: w.scope_generation.value,
                scopeRevision: w.scope_model_revision.value, regexAdmission: regexAdmission,
                query: query, mode: mode, caseSensitive: caseSensitive, startAfter: start, skipped: w.skipped_matches.value, nextStartAfter: w.next_start_after.value?.value,
                matchesSeen: totalSeen, complete: w.search_complete, rowsTruncated: w.rows_truncated,
                scannedBytes: totalScanned, completeSources: w.complete_sources.value,
                unavailableSources: w.unavailable_sources.value, unexaminedSources: w.unexamined_sources.value,
                sources: sources, hits: w.hits)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, query_generation, scope_generation, scope_model_revision: AtlasDeskNumber
        let scope, occurrence_basis, mode, needle: String
        let query_syntax, predicate_scope, primary_needle: String?
        let requested_mode, realized_mode, match_policy, regex_strategy: String?
        let transition_limit, transitions, max_regex_source_bytes, max_match_witness_bytes, max_match_scalars: AtlasDeskNumber?
        let case_sensitive, count_all_matches, has_more_matches, search_complete, match_count_complete, rows_truncated: Bool
        let retained_limit, max_scan_bytes, page_start_after, skipped_matches: AtlasDeskNumber
        let next_start_after: AtlasDeskPresentOptional<AtlasDeskNumber>
        let scan_bytes_read, scanned_bytes, matches_seen, retained_hits: AtlasDeskNumber
        let pane_count, source_count, duplicate_panes, complete_sources, unavailable_sources, unexamined_sources: AtlasDeskNumber
        let sources: [Source]
        let hits: [Hit]
        let additional_source_bytes_read: AtlasDeskNumber
        let native_presented: Bool
    }
}

enum AtlasDeskSearchClear {
    static func decode(_ json: String?, state: AtlasDeskState, generation: UInt64) throws {
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "clear-capture-query")
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            guard wire.model_revision.value == state.revision, wire.last_attempt.value == state.lastAttempt,
                  wire.query_generation.value == generation, wire.accepted_capture_query_generation.value == nil,
                  wire.additional_source_bytes_read.value == 0, !wire.native_presented else {
                throw AtlasReadingDeskError.invalidResponse
            }
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, query_generation, additional_source_bytes_read: AtlasDeskNumber
        let accepted_capture_query_generation: AtlasDeskPresentOptional<AtlasDeskNumber>
        let native_presented: Bool
    }
}


/// Freeze the original note and the user-chosen destination before worker
/// comparison. The saved source may exist only through this note, with no open
/// pane. A failed comparison never changes its anchor or consumes an attempt.
struct AtlasDeskComparisonTarget: Sendable {
    let state: AtlasDeskState
    let bookmark: AtlasDeskBookmark
    let pane: AtlasDeskPane
    let maxWork: UInt64
    let maxEdits: UInt64

    init?(state: AtlasDeskState, bookmark: AtlasDeskBookmark, pane: AtlasDeskPane,
        maxWork: UInt64 = 8 * 1024 * 1024, maxEdits: UInt64 = 256) {
        guard let selected = bookmark.location.selection, selected.start < selected.end,
              bookmark.updateSequence < UInt64.max, maxWork <= 64 * 1024 * 1024, maxEdits <= 512 else { return nil }
        self.state = state; self.bookmark = bookmark; self.pane = pane
        self.maxWork = maxWork; self.maxEdits = maxEdits
        guard isCurrent(in: state) else { return nil }
    }
    func isCurrent(in current: AtlasDeskState?) -> Bool {
        guard let current, current.owner == state.owner, current.revision == state.revision,
              current.lastAttempt == state.lastAttempt,
              let saved = current.bookmarks.first(where: { $0.id == bookmark.id }),
              let target = current.panes.first(where: { $0.id == pane.id }) else { return false }
        return saved.updateSequence == bookmark.updateSequence && saved.location == bookmark.location
            && saved.label.utf8.elementsEqual(bookmark.label.utf8) && saved.body.utf8.elementsEqual(bookmark.body.utf8)
            && target.location == pane.location && target.label.utf8.elementsEqual(pane.label.utf8)
    }
    var request: AtlasDeskRequest {
        .suggestReattachment(revision: state.revision, bookmark: bookmark.id, sequence: bookmark.updateSequence,
            pane: pane.id, maxWork: maxWork, maxEdits: maxEdits)
    }
}

struct AtlasDeskPresentOptional<Value: Decodable & Sendable>: Decodable, Sendable {
    let value: Value?
    init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { value = nil } else { value = try c.decode(Value.self) }
    }
}

struct AtlasDeskComparisonSource: Decodable, Sendable {
    let file_id, source_revision, bytes: AtlasDeskNumber
    let label: String
    func matches(_ location: AtlasDeskLocation) -> Bool {
        file_id.value == location.file && source_revision.value == location.revision
            && bytes.value <= 4 * 1024 * 1024 && !label.isEmpty && label.utf8.count <= 16_384
            && location.offset <= bytes.value && (location.selection?.end ?? 0) <= bytes.value
    }
}

struct AtlasDeskReattachmentPreview: Decodable, Sendable {
    let original_range: AtlasDeskRange
    let content_start: AtlasDeskNumber
    let text, text_kind: String
    let has_replacements: Bool
    private let selection_window_utf8_range: AtlasDeskPresentOptional<AtlasDeskRange>
    var selectionRange: AtlasDeskRange? { selection_window_utf8_range.value }
    func validate(selected: AtlasDeskRange, sourceBytes: UInt64) throws {
        let anchor = max(selected.start, content_start.value)
        guard [0, 2, 3].contains(content_start.value), content_start.value <= sourceBytes,
              original_range.start <= anchor, anchor <= original_range.end,
              original_range.start < original_range.end || (anchor == sourceBytes && original_range.end == sourceBytes),
              original_range.end <= sourceBytes, original_range.end - original_range.start <= 4096,
              text.utf8.count <= 16_384, text_kind == "logical-captured-text-not-shaped" else {
            throw AtlasReadingDeskError.invalidResponse
        }
        if let range = selectionRange {
            // A nonempty original range can decode to an empty text range
            // (for example an encoding BOM). Original bytes remain authority.
            guard selected.start >= original_range.start, selected.end <= original_range.end, range.start <= range.end,
                  range.end <= UInt64(text.utf8.count) else { throw AtlasReadingDeskError.invalidResponse }
            // In a lossless UTF-8 window the source and display offsets advance
            // by the same bytes, including in a capture with a leading BOM.
            if content_start.value != 2, !has_replacements, original_range.start >= content_start.value,
               original_range.end - original_range.start == UInt64(text.utf8.count) {
                guard range.start == selected.start - original_range.start,
                      range.end == selected.end - original_range.start else { throw AtlasReadingDeskError.invalidResponse }
            }
            let bytes = Array(text.utf8)
            guard (range.start == UInt64(bytes.count) || bytes[Int(range.start)] & 0xC0 != 0x80),
                  (range.end == UInt64(bytes.count) || bytes[Int(range.end)] & 0xC0 != 0x80) else {
                throw AtlasReadingDeskError.invalidResponse
            }
        }
    }
}

struct AtlasDeskReattachmentProposal: Sendable {
    enum Outcome: String, Decodable, Sendable { case mapped, unchanged, changed, unresolved, relocated, ambiguous }
    let target: AtlasDeskComparisonTarget
    let outcome: Outcome
    let passageSearchLimited: Bool
    var canExpandBudget: Bool {
        (!complete || passageSearchLimited) && target.maxWork < 64 * 1024 * 1024
    }
    let targetRange: AtlasDeskRange?
    let complete: Bool
    let quality: String
    let workUnits: UInt64
    let beforeSource: AtlasDeskComparisonSource
    let afterSource: AtlasDeskComparisonSource
    let beforePreview: AtlasDeskReattachmentPreview
    let afterPreview: AtlasDeskReattachmentPreview?

    static func decode(_ json: String?, target: AtlasDeskComparisonTarget) throws -> Self {
        let data = try AtlasDeskWire.admit(json, handle: target.state.owner, command: "suggest-reattachment")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard target.isCurrent(in: target.state),
                  w.model_revision.value == target.state.revision, w.last_attempt.value == target.state.lastAttempt,
                  w.bookmark.value == target.bookmark.id, w.update_sequence.value == target.bookmark.updateSequence,
                  w.target_pane.value == target.pane.id, w.original_range == target.bookmark.location.selection,
                  w.original_range.start < w.original_range.end,
                  w.before_source.matches(target.bookmark.location), w.after_source.matches(target.pane.location),
                  w.after_source.label.utf8.elementsEqual(target.pane.label.utf8),
                  w.original_range.end <= w.before_source.bytes.value,
                  w.max_work.value == target.maxWork, w.work_units.value <= target.maxWork,
                  w.max_edit_distance.value == target.maxEdits, w.max_source_bytes.value == 4 * 1024 * 1024,
                  ["exact", "work-limit", "edit-limit"].contains(w.comparison_quality),
                  w.comparison_complete == (w.comparison_quality == "exact"),
                  w.coordinate_domain == "original-bytes-may-split-text",
                  w.alignment_semantics == "deterministic-not-identity-proof",
                  !w.source_reopened, !w.native_presented, w.additional_source_bytes_read.value == 0 else {
                throw AtlasReadingDeskError.invalidResponse
            }
            try w.before_preview.validate(selected: w.original_range, sourceBytes: w.before_source.bytes.value)
            let range = w.target_range.value, preview = w.after_preview.value
            // Older desk engines only reported alignment. A relocation or ambiguity
            // requires both the exact-passage outcome and its bounded work receipt.
            switch (w.passage_search, w.passage_work_units?.value) {
            case (nil, nil):
                guard w.outcome != .relocated, w.outcome != .ambiguous else { throw AtlasReadingDeskError.invalidResponse }
            case (let status?, let work?):
                guard work <= target.maxWork - w.work_units.value else { throw AtlasReadingDeskError.invalidResponse }
                switch w.outcome {
                case .relocated: guard status == "unique", work > 0, work >= w.after_source.bytes.value else { throw AtlasReadingDeskError.invalidResponse }
                case .ambiguous: guard status == "multiple", work > 0 else { throw AtlasReadingDeskError.invalidResponse }
                case .unchanged, .mapped: guard status == "not-needed", work == 0 else { throw AtlasReadingDeskError.invalidResponse }
                case .changed, .unresolved: guard status == "absent" || status == "work-limit" else { throw AtlasReadingDeskError.invalidResponse }
                }
            default: throw AtlasReadingDeskError.invalidResponse
            }
            switch w.outcome {
            case .mapped, .unchanged, .relocated:
                guard let range, let preview, range.start < range.end, range.end <= w.after_source.bytes.value,
                      range.end - range.start == w.original_range.end - w.original_range.start else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                let unchanged = target.bookmark.location.file == target.pane.location.file
                    && target.bookmark.location.revision == target.pane.location.revision && range == w.original_range
                guard (w.outcome == .unchanged) == unchanged else { throw AtlasReadingDeskError.invalidResponse }
                try preview.validate(selected: range, sourceBytes: w.after_source.bytes.value)
            case .changed, .unresolved, .ambiguous:
                guard range == nil, preview == nil, w.outcome != .unresolved || !w.comparison_complete else {
                    throw AtlasReadingDeskError.invalidResponse
                }
            }
            return Self(target: target, outcome: w.outcome, passageSearchLimited: w.passage_search == "work-limit", targetRange: range,
                complete: w.comparison_complete, quality: w.comparison_quality, workUnits: w.work_units.value + (w.passage_work_units?.value ?? 0),
                beforeSource: w.before_source, afterSource: w.after_source,
                beforePreview: w.before_preview, afterPreview: preview)
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, bookmark, update_sequence, target_pane: AtlasDeskNumber
        let outcome: Outcome
        let passage_search: String?
        let passage_work_units: AtlasDeskNumber?
        let original_range: AtlasDeskRange
        let target_range: AtlasDeskPresentOptional<AtlasDeskRange>
        let comparison_complete: Bool
        let comparison_quality, coordinate_domain, alignment_semantics: String
        let source_reopened, native_presented: Bool
        let additional_source_bytes_read, work_units, max_work, max_edit_distance, max_source_bytes: AtlasDeskNumber
        let before_source, after_source: AtlasDeskComparisonSource
        let before_preview: AtlasDeskReattachmentPreview
        let after_preview: AtlasDeskPresentOptional<AtlasDeskReattachmentPreview>
    }
}

struct AtlasDeskBookmarkCopies: Sendable {
    struct Copy: Decodable, Sendable {
        let range: AtlasDeskRange
        let preview: AtlasDeskReattachmentPreview
    }
    let target: AtlasDeskComparisonTarget
    let start: UInt64
    let next: UInt64?
    let limited: Bool
    let beforeSource, afterSource: AtlasDeskComparisonSource
    let beforePreview: AtlasDeskReattachmentPreview
    let copies: [Copy]

    static func decode(_ json: String?, target: AtlasDeskComparisonTarget, start: UInt64) throws -> Self {
        let data = try AtlasDeskWire.admit(json, handle: target.state.owner, command: "bookmark-copies")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard target.isCurrent(in: target.state), w.model_revision.value == target.state.revision,
                  w.last_attempt.value == target.state.lastAttempt, w.bookmark.value == target.bookmark.id,
                  w.update_sequence.value == target.bookmark.updateSequence, w.target_pane.value == target.pane.id,
                  w.original_range == target.bookmark.location.selection, w.original_range.start < w.original_range.end,
                  w.before_source.matches(target.bookmark.location), w.after_source.matches(target.pane.location),
                  w.after_source.label.utf8.elementsEqual(target.pane.label.utf8),
                  w.start_byte.value == start, start <= w.after_source.bytes.value, w.copies.count <= 4,
                  w.max_work.value == target.maxWork, w.work_units.value <= target.maxWork,
                  !w.native_presented, w.additional_source_bytes_read.value == 0 else { throw AtlasReadingDeskError.invalidResponse }
            try w.before_preview.validate(selected: w.original_range, sourceBytes: w.before_source.bytes.value)
            let length = w.original_range.end - w.original_range.start
            var floor = start
            for copy in w.copies {
                guard copy.range.start >= floor, copy.range.end - copy.range.start == length,
                      copy.range.end <= w.after_source.bytes.value, w.work_units.value >= length else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                try copy.preview.validate(selected: copy.range, sourceBytes: w.after_source.bytes.value)
                floor = copy.range.start + 1
            }
            let next = w.next_start_byte.value?.value
            if let next {
                guard next >= floor, next <= w.after_source.bytes.value, length <= w.after_source.bytes.value - next,
                      w.work_limited || (w.copies.count == 4 && next == floor) else { throw AtlasReadingDeskError.invalidResponse }
            } else if w.work_limited { throw AtlasReadingDeskError.invalidResponse }
            return Self(target: target, start: start, next: next, limited: w.work_limited,
                beforeSource: w.before_source, afterSource: w.after_source, beforePreview: w.before_preview, copies: w.copies)
        } catch { throw AtlasReadingDeskError.invalidResponse }
    }

    private struct Wire: Decodable {
        let model_revision, last_attempt, bookmark, update_sequence, target_pane: AtlasDeskNumber
        let original_range: AtlasDeskRange
        let before_source, after_source: AtlasDeskComparisonSource
        let before_preview: AtlasDeskReattachmentPreview
        let start_byte, work_units, max_work, additional_source_bytes_read: AtlasDeskNumber
        let next_start_byte: AtlasDeskPresentOptional<AtlasDeskNumber>
        let work_limited, native_presented: Bool
        let copies: [Copy]
    }
}

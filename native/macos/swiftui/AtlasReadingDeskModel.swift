import Foundation
import Observation
import Dispatch

/// Closing is reviewed against this exact accepted desk and these exact draft
/// edits. A nested AppKit event loop must not turn approval for older work into
/// permission to discard a newer note or a newly completed mutation.
struct AtlasDeskDraftRevision: Hashable, Sendable {
    let id: UUID
    let revision: UUID
}
struct AtlasDeskCloseSnapshot: Equatable, Sendable {
    let owner: UInt64?
    let revision: UInt64?
    let busy: Bool
    let unsavedContents: Bool
    let unverifiedChanges: Bool
    let drafts: Set<AtlasDeskDraftRevision>
    var requiresReview: Bool { busy || unsavedContents || unverifiedChanges || !drafts.isEmpty }
    static let empty = Self(owner: nil, revision: nil, busy: false, unsavedContents: false,
        unverifiedChanges: false, drafts: [])
}
private struct AtlasDeskCheckpointRevision: Equatable, Sendable {
    let owner: UInt64
    let revision: UInt64
    init(_ state: AtlasDeskState) { owner = state.owner; revision = state.revision }
}

/// Optional host-owned persistence. Merely constructing a desk or this service
/// does not inspect Application Support or create a recovery directory. Both
/// operations run on the desk's existing serial worker, after a user action.
struct AtlasDeskRecoveryService: Sendable {
    typealias Writer = @Sendable (URL) throws -> AtlasDeskSaveReceipt
    typealias Reader = @Sendable (URL) throws -> String?
    let list: @Sendable () throws -> [AtlasDeskRecoveryEntry]
    let save: @Sendable (UUID, AtlasDeskState, Writer) throws -> AtlasDeskRecoveryEntry
    let read: @Sendable (AtlasDeskRecoveryEntry, Reader) throws -> String?
    let remove: @Sendable (AtlasDeskRecoveryEntry) throws -> Void
}

/// Holds a native handle until its final worker operation drains. Closing is
/// dispatched away from the interaction thread because retained sources can be
/// released there. Immutable closures and the handle are safe to share.
final class AtlasDeskSessionLease: Sendable {
    let handle: UInt64
    let transport: AtlasReadingDeskTransport
    private static let retirement = DispatchQueue(label: "dev.frankencode.browser.desk-retirement")
    init(transport: AtlasReadingDeskTransport) throws {
        let handle = transport.create()
        guard handle != 0 else { throw AtlasReadingDeskError.unavailable }
        self.handle = handle; self.transport = transport
    }
    deinit {
        let handle = handle, transport = transport
        Self.retirement.async {
            for attempt in 0..<8 {
                if transport.close(handle) { return }
                if attempt < 7 { Thread.sleep(forTimeInterval: 0.001) }
            }
            transport.retirementFailed()
        }
    }
}

/// Native grants are lifetime-only objects on the worker; no framework method
/// is invoked through this container. The main-actor model admits one operation
/// at a time, including reconciliation and page loading, so this queue has no
/// unbounded request backlog and no competing Rust executor.
private final class AtlasDeskWorkLease: @unchecked Sendable {
    let objects: [AnyObject]
    init(_ objects: [AnyObject]) { self.objects = objects }
}
/// A reusable native epoch can only cancel work that has already entered that
/// registry. This per-operation token also revokes queued work and the next
/// mutation after asynchronous startup. It never filters an entered result.
private final class AtlasDeskCancellation: @unchecked Sendable {
    private let lock = NSLock()
    private var canceled = false
    func cancel() { lock.lock(); canceled = true; lock.unlock() }
    func check() throws {
        lock.lock(); let stopped = canceled; lock.unlock()
        if stopped { throw AtlasReadingDeskError.canceled }
    }
}
@MainActor private final class AtlasDeskIO {
    private let queue = DispatchQueue(label: "dev.frankencode.browser.reading-desk", qos: .userInitiated)
    func perform<Value: Sendable>(keepingAlive: [AnyObject], cancellation: AtlasDeskCancellation? = nil,
        _ work: @escaping @Sendable () throws -> Value) async throws -> Value {
        guard keepingAlive.count <= 3 else { throw AtlasReadingDeskError.invalidInput }
        let lifetime = AtlasDeskWorkLease(keepingAlive)
        // Deliberately no post-work cancellation filter. A save may have written
        // a file, or a mutation may have committed, before cancellation arrived.
        return try await withCheckedThrowingContinuation { continuation in
            queue.async {
                let result = withExtendedLifetime(lifetime) { Result {
                    try cancellation?.check()
                    return try work()
                } }
                continuation.resume(with: result)
            }
        }
    }
}

@Observable @MainActor final class AtlasReadingDeskModel {
    private(set) var state: AtlasDeskState?
    private(set) var page: AtlasDeskPage?
    private(set) var busy = false {
        didSet { if !busy { scheduleRecoveryIfNeeded() } }
    }
    private(set) var saving = false
    private(set) var exporting = false
    private(set) var closed = false
    private(set) var notice = "Keep exact source captures, add bookmarks and personal notes, and save your reading desk."
    private(set) var lastSave: AtlasDeskSaveReceipt?
    private(set) var lastExport: AtlasDeskSourcePackReceipt?
    private(set) var lastKeptObservedPassage: UInt64?
    private(set) var searchPage: AtlasDeskSearchPage?
    private(set) var searchInProgress = false
    private(set) var searchNotice = "Search the exact captures in open Desk panes. Duplicate panes are searched once."
    private(set) var selectedSearchHit: UInt64?
    private(set) var searchAuthorityVerified = false
    var searchQuery = ""
    var searchMode = AtlasDeskSearchMode.literal
    var searchCaseSensitive = true
    private(set) var passageSearchPage: AtlasDeskPassageSearchPage?
    private(set) var passageSearchInProgress = false
    private(set) var passageSearchAuthorityVerified = false
    private(set) var passageSearchNotice = "Find within kept selections, including passages recovered from a checkpoint."
    var passageSearchQuery = ""
    var passageSearchMode = AtlasDeskPassageSearchMode.text
    var passageSearchCaseSensitive = true
    private(set) var hasUnverifiedChanges = false
    private(set) var recoveryEnabled = false
    private(set) var recoverySaving = false
    private(set) var recoveryListing = false
    private(set) var recoveryFailed = false
    private(set) var recoveryEntries: [AtlasDeskRecoveryEntry] = []
    private(set) var lastRecovery: AtlasDeskRecoveryEntry?
    private(set) var recoveryNotice = "Automatic recovery is off. Enable it to keep local copies of this desk's captured sources and accepted notes."
    private var acceptedRevision: AtlasDeskCheckpointRevision?
    private var checkpointRevision: AtlasDeskCheckpointRevision?
    private var recoveryRevision: AtlasDeskCheckpointRevision?
    private var recoveryAttemptedRevision: AtlasDeskCheckpointRevision?
    private var acceptedContents = false
    var bookmarkLabel = ""
    var offsetInput = "0"
    var selectionEndInput = "0"
    @ObservationIgnored private let transport: AtlasReadingDeskTransport
    @ObservationIgnored private let recovery: AtlasDeskRecoveryService?
    @ObservationIgnored private let recoverySession = UUID()
    @ObservationIgnored private var recoveryTask: Task<Void, Never>?
    @ObservationIgnored private var recoveryDeferrals = 0
    @ObservationIgnored private let io = AtlasDeskIO()
    @ObservationIgnored private var session: AtlasDeskSessionLease?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var operationCancellation: AtlasDeskCancellation?
    @ObservationIgnored private var lastIssuedAttempt: UInt64 = 0
    @ObservationIgnored private var pendingObservedReattachment: AtlasDeskObservedReattachmentSubmission?
    @ObservationIgnored private var lastSearchAttempt: UInt64 = 0
    @ObservationIgnored private var lastPassageSearchAttempt: UInt64 = 0
    @ObservationIgnored private var noteDrafts: [UUID: @MainActor () -> UUID?] = [:]

    init(transport: AtlasReadingDeskTransport, recovery: AtlasDeskRecoveryService? = nil) {
        self.transport = transport; self.recovery = recovery
    }
    var canOperate: Bool { !busy && !closed }
    var readerDomain: UUID? { transport.readerDomain }
    var observedDomain: UUID? { transport.observed?.domain }
    var supportsObservedPassages: Bool { transport.observed != nil }
    var supportsObservedPassageCopies: Bool { transport.observed?.copies != nil }
    var supportsObservedPassageReattachment: Bool { transport.observed?.reattach != nil }
    var supportsObservedBytePassages: Bool { transport.observed?.keepBytes != nil }
    var supportsRetainedBytePassages: Bool { transport.observed != nil && transport.retainedPassage?.keepBytes != nil }
    var streamDomain: UUID? { transport.stream?.domain }
    var supportsStreamExcerpts: Bool { transport.stream != nil && transport.observed != nil }
    var supportsStreamByteExcerpts: Bool { transport.stream?.keepBytes != nil && transport.observed != nil }
    var supportsRecovery: Bool { recovery != nil }
    var supportsSearch: Bool { transport.search != nil }
    var searchModes: [AtlasDeskSearchMode] {
        AtlasDeskSearchMode.allCases.filter { $0 != .regex || transport.search?.supportsRegex == true }
    }
    var supportsPassageSearch: Bool { transport.passageSearch != nil && transport.observed != nil }
    var canFindKeptPassages: Bool {
        canOperate && supportsPassageSearch && state?.observedPassages.isEmpty == false
            && AtlasDeskPassageSearchTransport.payload(passageSearchQuery, mode: passageSearchMode) != nil
    }
    var canFindNextPassageWindow: Bool {
        canOperate && passageSearchAuthorityVerified && passageSearchPage?.nextStartAfter != nil
    }
    func canReadPassageSearchHit(generation: UInt64, index: UInt64) -> Bool {
        guard canOperate, passageSearchAuthorityVerified, let result = passageSearchPage,
              result.generation == generation, let hit = result.hits.first(where: { $0.id == index }) else { return false }
        return result.target(for: hit, in: state) != nil
    }
    var canFindOpenSources: Bool {
        canOperate && supportsSearch && state?.panes.isEmpty == false
            && searchModes.contains(searchMode) && AtlasDeskSearchTransport.validQuery(searchQuery)
    }
    var canFindNextWindow: Bool {
        canOperate && searchAuthorityVerified && searchPage?.nextStartAfter != nil
    }
    func canActivateSearchHit(generation: UInt64, index: UInt64) -> Bool {
        guard canOperate, searchAuthorityVerified, let result = searchPage,
              result.generation == generation, let hit = result.hits.first(where: { $0.id == index }) else { return false }
        return result.livePane(for: hit, in: state) != nil
    }
    /// A failed attempt can advance lastAttempt without changing any personal
    /// work. Only the accepted model revision participates in dirty tracking.
    var hasUnsavedContents: Bool {
        guard !closed else { return false }
        if hasUnverifiedChanges { return true }
        guard let acceptedRevision else { return false }
        if acceptedRevision == recoveryRevision { return false }
        if let checkpointRevision { return acceptedRevision != checkpointRevision }
        return acceptedContents
    }
    /// Saving another copy of an unchanged or restored checkpoint is useful,
    /// even though that desk no longer needs a close warning.
    var hasCheckpointContents: Bool { state.map(Self.containsContents) ?? false }
    var canSaveCheckpoint: Bool { canOperate && state != nil && (hasCheckpointContents || hasUnsavedContents) }
    private var needsRecoveryCopy: Bool {
        state != nil && !hasUnverifiedChanges && acceptedRevision != recoveryRevision
            && (hasCheckpointContents || hasUnsavedContents)
    }
    var canSaveRecovery: Bool { canOperate && recoveryEnabled && needsRecoveryCopy }
    var hasOpenNoteEditor: Bool { !noteDrafts.isEmpty }
    var closeSnapshot: AtlasDeskCloseSnapshot {
        guard !closed else { return .empty }
        let drafts = Set(noteDrafts.compactMap { id, readRevision in
            readRevision().map { AtlasDeskDraftRevision(id: id, revision: $0) }
        })
        return AtlasDeskCloseSnapshot(owner: acceptedRevision?.owner, revision: acceptedRevision?.revision,
            busy: busy, unsavedContents: hasUnsavedContents, unverifiedChanges: hasUnverifiedChanges, drafts: drafts)
    }
    /// The editor supplies a cheap live revision, never a copy of its text.
    /// Registration ends when the editor is explicitly dismissed or its window
    /// has passed close review; hiding the app does not dismiss the editor.
    func registerNoteDraft(_ id: UUID, revision: @escaping @MainActor () -> UUID?) { noteDrafts[id] = revision }
    func unregisterNoteDraft(_ id: UUID) { noteDrafts.removeValue(forKey: id) }

    /// A native file panel runs a nested event loop. Do not let an automatic
    /// save occupy the desk between the user's click and their chosen action.
    func withAutomaticRecoveryDeferred<Value>(_ choose: () -> Value) -> Value {
        recoveryDeferrals += 1; recoveryTask?.cancel(); recoveryTask = nil
        defer { recoveryDeferrals -= 1; scheduleRecoveryIfNeeded() }
        return choose()
    }

    /// The native view explains that these local copies contain unencrypted
    /// source and accepted notes before calling this explicit opt-in action.
    /// Consent belongs to this desk; another window does not inherit it.
    func enableRecovery() {
        guard supportsRecovery, canOperate else { return }
        recoveryEnabled = true; recoveryAttemptedRevision = nil; recoveryFailed = false
        recoveryNotice = "Automatic recovery is on for this desk. Unsubmitted note-editor drafts are not included."
        if state == nil { start() }
        else { saveRecoveryNow() }
    }
    func disableRecovery() {
        guard !closed else { return }
        recoveryEnabled = false; recoveryTask?.cancel(); recoveryTask = nil
        // Revoke queued admission without canceling an entered native write.
        if recoverySaving { operationCancellation?.cancel() }
        recoveryNotice = recoverySaving
            ? "Automatic recovery is paused. An already entered save may finish; existing copies are kept."
            : "Automatic recovery is paused. Existing copies are kept; use Save new checkpoint for later changes."
    }
    func saveRecoveryNow() {
        guard canSaveRecovery, let state else { return }
        recoveryTask?.cancel(); recoveryTask = nil
        beginRecoverySave(state)
    }
    func refreshRecoveryCopies() {
        guard canOperate, let recovery else { return }
        recoveryListing = true
        recoveryNotice = "Looking for local reading desk recovery copies…"
        perform { model, _, cancellation in
            defer { model.recoveryListing = false }
            do {
                let entries = try await model.io.perform(keepingAlive: [], cancellation: cancellation) {
                    try recovery.list()
                }
                try cancellation.check()
                guard !model.closed else { return }
                model.recoveryEntries = entries
                if let previous = model.lastRecovery, !entries.contains(previous) {
                    model.lastRecovery = nil; model.recoveryRevision = nil
                    model.recoveryAttemptedRevision = model.acceptedRevision
                    model.recoveryNotice = "This desk's saved recovery copy is no longer available. Save a new recovery copy or checkpoint before closing."
                } else {
                    model.recoveryNotice = entries.isEmpty
                        ? "No local recovery copies were found."
                        : "Choose a recovery copy to reopen its exact saved sources and notes after validation. No working-tree files will be opened."
                }
            } catch {
                if !model.closed { model.recoveryNotice = Self.recoveryMessage(error) }
            }
        }
    }
    /// Selection and replacement review are tied to the exact desk/draft state
    /// the user saw. A newer mutation cannot silently inherit that approval.
    func restoreRecovery(_ entry: AtlasDeskRecoveryEntry, replacing reviewed: AtlasDeskCloseSnapshot) {
        guard canOperate, supportsRecovery, recoveryEntries.contains(entry),
              reviewed == closeSnapshot, !hasOpenNoteEditor else {
            recoveryNotice = "The desk or its note editor changed. Review the current work before opening a recovery copy."
            return
        }
        guard entry.url.isFileURL, Self.validPath(entry.url.path), entry.canRestore else {
            recoveryNotice = "This recovery copy has no readable checkpoint payload within the size limit. You can delete it to free recovery space."
            return
        }
        mutate(restoringCheckpoint: true, recoveryEntry: entry,
            success: "Recovered the checkpoint's exact sources, notes and reading locations. Working-tree paths were not reopened.") {
            state, attempt in .restore(revision: state.revision, attempt: attempt, path: entry.url.path)
        }
    }

    /// Only the selected, revalidated immutable generation is removed. If it
    /// was this desk's recovery baseline, the desk needs persistence again.
    func removeRecovery(_ entry: AtlasDeskRecoveryEntry) {
        guard canOperate, let recovery, recoveryEntries.contains(entry) else { return }
        if lastRecovery?.id == entry.id {
            // Deletion can take effect before an error is returned. A lost
            // result must not leave close protection relying on this copy.
            lastRecovery = nil; recoveryRevision = nil
            recoveryAttemptedRevision = acceptedRevision
        }
        perform { model, _, cancellation in
            do {
                try await model.io.perform(keepingAlive: [], cancellation: cancellation) {
                    try recovery.remove(entry)
                }
                model.recoveryEntries.removeAll { $0.id == entry.id }
                model.recoveryNotice = "Deleted the selected recovery copy. Other copies are preserved."
            } catch {
                model.recoveryNotice = Self.recoveryMessage(error)
                    + " Refresh the list before trying to remove this copy again."
            }
        }
    }

    private func scheduleRecoveryIfNeeded() {
        guard !closed, recoveryEnabled, recoveryDeferrals == 0, !busy, needsRecoveryCopy,
              let state, recoveryAttemptedRevision != AtlasDeskCheckpointRevision(state) else { return }
        recoveryTask?.cancel()
        // One replaceable timer coalesces nearby navigation changes. It owns no
        // source snapshot and adds no queue backlog while a write is entered.
        recoveryTask = Task { @MainActor [weak self] in
            do { try await Task.sleep(nanoseconds: 350_000_000) }
            catch { return }
            guard let self, !Task.isCancelled else { return }
            self.recoveryTask = nil
            guard self.needsRecoveryCopy else { return }
            self.saveRecoveryNow()
        }
    }

    private func beginRecoverySave(_ savedState: AtlasDeskState) {
        guard canOperate, recoveryEnabled, let recovery, let lease = session,
              lease.handle == savedState.owner else { return }
        let version = AtlasDeskCheckpointRevision(savedState)
        guard version != recoveryRevision else { return }
        recoveryAttemptedRevision = version
        let cancellation = AtlasDeskCancellation(), transport = transport, sessionID = recoverySession
        operationCancellation = cancellation; busy = true; recoverySaving = true; recoveryFailed = false
        recoveryNotice = "Saving a local recovery copy… Keep this window open until the write finishes."
        task = Task { [self] in
            do {
                let entry = try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    try recovery.save(sessionID, savedState) { destination in
                        try cancellation.check()
                        let json = transport.run(lease.handle, .save(revision: savedState.revision,
                            path: destination.path, sourceBytes: savedState.retainedBytes))
                        let receipt = try AtlasDeskSaveReceipt.decode(json, state: savedState)
                        guard receipt.succeeded else { throw AtlasReadingDeskError.invalidResponse }
                        return receipt
                    }
                }
                guard entry.confirmed, entry.session == sessionID, entry.sourceBytes == savedState.retainedBytes else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                // Cancellation after a committed save cannot undo its effect.
                // Its receipt is still never a baseline for a newer desk state.
                lastRecovery = entry
                if acceptedRevision == version, !hasUnverifiedChanges { recoveryRevision = version }
                recoveryNotice = recoveryEnabled
                    ? "A local recovery copy keeps this accepted desk's sources and notes. Unsubmitted editor drafts are not included."
                    : "The entered recovery save completed. Automatic recovery is paused; existing copies are kept."
            } catch {
                if !recoveryEnabled, let canceled = error as? AtlasReadingDeskError, case .canceled = canceled {
                    recoveryFailed = false
                    recoveryNotice = "Automatic recovery was paused before the checkpoint write began. Existing copies are kept."
                } else {
                    recoveryFailed = true
                    recoveryNotice = Self.recoveryMessage(error)
                        + " Keep working here or save a new checkpoint. The last confirmed recovery copy is preserved."
                }
            }
            recoverySaving = false; task = nil; operationCancellation = nil; busy = false
            if closed { releaseSession() }
        }
    }
    private static func recoveryMessage(_ error: Error) -> String {
        if let error = error as? AtlasDeskRecoveryError { return error.message }
        if let error = error as? AtlasReadingDeskError { return error.message }
        return "The local recovery operation could not be confirmed."
    }
    private func acceptRecoveredCopy(_ entry: AtlasDeskRecoveryEntry, state: AtlasDeskState, storageVerified: Bool = true) {
        let version = AtlasDeskCheckpointRevision(state)
        let confirmed = entry.confirmed && storageVerified
        lastRecovery = entry; recoveryFailed = !confirmed
        recoveryRevision = confirmed ? version : nil
        if !confirmed { recoveryAttemptedRevision = version }
        recoveryNotice = confirmed
            ? "Opened the selected recovery copy. Accepted sources and notes are retained; working-tree access has not been granted."
            : storageVerified
                ? "Opened and validated an interrupted recovery copy. Save a new recovery copy or checkpoint before closing; this interrupted save is not a confirmed persistence baseline."
                : "The restored sources and notes were accepted, but the recovery file's location could not be revalidated. Save a new recovery copy or checkpoint before closing."
    }

    func start() {
        guard state == nil, canOperate else { return }
        perform { model, _, cancellation in _ = try await model.ensureStarted(cancellation) }
    }
    func reload() {
        guard canOperate else { return }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            try await model.reconcile(lease)
        }
    }
    func capture(path: String, accessLease: AnyObject?) {
        guard Self.validPath(path) else { notice = AtlasReadingDeskError.invalidInput.message; return }
        mutate(accessLease: accessLease) { state, attempt in .capture(revision: state.revision, attempt: attempt, path: path) }
    }
    /// Explicit replacement imports a verified source-bearing checkpoint. The
    /// view confirms replacement of a nonempty desk before calling this method.
    func restore(path: String, accessLease: AnyObject?) {
        guard Self.validPath(path) else { notice = AtlasReadingDeskError.invalidInput.message; return }
        mutate(accessLease: accessLease, restoringCheckpoint: true,
            success: "Opened the checkpoint’s exact saved captures and personal state. Working-tree files were not reopened.") {
            state, attempt in .restore(revision: state.revision, attempt: attempt, path: path)
        }
    }
    func apply(kind: UInt64, subject: UInt64 = 0, start: UInt64 = 0, end: UInt64 = 0, label: String = "") {
        guard kind <= 11, label.utf8.count <= 256, !label.utf8.contains(0),
              kind != 3 || !label.isEmpty else { notice = AtlasReadingDeskError.invalidInput.message; return }
        mutate { state, attempt in .apply(revision: state.revision, attempt: attempt, kind: kind,
            subject: subject, start: start, end: end, label: label) }
    }
    func bookmark() {
        guard let pane = state?.active else { return }
        apply(kind: 3, subject: pane.id, label: bookmarkLabel)
    }

    /// A new query is private until a verified response is accepted. Editing
    /// the controls does not relabel or discard the preceding result window.
    func findOpenSources() {
        guard canFindOpenSources, let search = transport.search else {
            if !AtlasDeskSearchTransport.validQuery(searchQuery) {
                searchNotice = "Enter a query of 1–1,024 UTF-8 bytes. Its whitespace and Unicode spelling are preserved."
            }
            return
        }
        let query = searchQuery, mode = searchMode, caseSensitive = searchMode == .regex || searchCaseSensitive
        runSearch { state, generation in
            let json = search.begin(state.owner, state.revision, generation, mode, caseSensitive, query)
            return try AtlasDeskSearchPage.decode(json, state: state, generation: generation,
                query: query, mode: mode, caseSensitive: caseSensitive)
        }
    }
    func findNextWindow() {
        guard canFindNextWindow, let previous = searchPage, let search = transport.search else { return }
        runSearch { state, generation in
            let json = search.next(state.owner, state.revision, previous.generation, generation)
            return try AtlasDeskSearchPage.decode(json, state: state, generation: generation,
                query: previous.query, mode: previous.mode, caseSensitive: previous.caseSensitive, previous: previous)
        }
    }
    private func runSearch(_ request: @escaping @Sendable (AtlasDeskState, UInt64) throws -> AtlasDeskSearchPage) {
        guard canOperate else { return }
        searchInProgress = true
        searchNotice = "Searching open retained sources… Existing results stay available until this query is accepted."
        perform { model, _, cancellation in
            defer { model.searchInProgress = false }
            var enteredLease: AtlasDeskSessionLease?
            do {
                let lease = try await model.ensureStarted(cancellation)
                enteredLease = lease
                guard let state = model.state, state.lastCaptureQueryAttempt != nil else {
                    throw AtlasReadingDeskError.unavailable
                }
                let generation = try model.nextSearchGeneration()
                let result = try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    try request(state, generation)
                }
                // A valid success may arrive after cancellation was requested.
                // It is the accepted host query and must not be hidden behind
                // older, now retired result authority.
                guard !model.closed, model.state?.owner == state.owner,
                      model.state?.revision == state.revision else { return }
                model.searchPage = result; model.selectedSearchHit = nil
                model.searchAuthorityVerified = true
                model.searchNotice = result.summary
                model.notice = "Find uses the Desk's retained bytes. No working-tree files were reopened."
            } catch {
                if let lease = enteredLease { await model.reconcileSearch(lease) }
                guard !model.closed else { return }
                model.searchNotice = Self.searchMessage(error)
                if model.searchPage != nil {
                    model.searchNotice += model.searchAuthorityVerified
                        ? " The previous accepted result window remains available."
                        : " The previous rows remain visible, but their navigation authority could not be confirmed. Run Find again."
                }
            }
        }
    }
    /// Selecting a row is a normal, reconciled Desk navigation mutation. The
    /// host resolves an open alias of the exact source, never a saved pathname.
    func activateSearchHit(generation: UInt64, index: UInt64) {
        guard canActivateSearchHit(generation: generation, index: index), let search = transport.search,
              let result = searchPage, let hit = result.hits.first(where: { $0.id == index }),
              let source = result.source(for: hit) else { return }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard let original = model.state, model.searchAuthorityVerified,
                  model.searchPage?.generation == generation, result.livePane(for: hit, in: original) != nil else {
                throw AtlasReadingDeskError.unavailable
            }
            let attempt = try model.nextAttempt()
            model.hasUnverifiedChanges = true
            do {
                let accepted = try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    let json = search.activate(lease.handle, original.revision, attempt, generation, index)
                    return try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: attempt)
                }
                model.installState(accepted); model.page = nil
                guard let active = accepted.active, source.contains(active),
                      active.location.offset == hit.original_range.start,
                      active.location.selection == hit.original_range else { throw AtlasReadingDeskError.invalidResponse }
                model.selectedSearchHit = index
                try await model.loadPage(lease)
                model.searchNotice = "Selected match \(hit.scope_occurrence_id.value) in \(source.label). Its exact original range is shown in the reader."
            } catch {
                await model.reconcileSearch(lease, loadSourcePage: true)
                guard !model.closed else { return }
                if let accepted = model.state, accepted.revision == attempt,
                   let active = accepted.active, source.contains(active),
                   active.location.offset == hit.original_range.start,
                   active.location.selection == hit.original_range {
                    model.selectedSearchHit = index
                    model.searchNotice = model.page == nil
                        ? "The exact match was selected, but its source page is unavailable. Reload state to retry reading it."
                        : "The exact captured match was selected."
                } else { model.searchNotice = Self.searchMessage(error) }
            }
        }
    }
    func clearSearch() {
        guard canOperate, let search = transport.search else { return }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard await model.reconcileSearch(lease), let state = model.state, state.lastCaptureQueryAttempt != nil else {
                model.searchNotice = "The accepted query could not be verified. Existing result rows are preserved."
                return
            }
            guard let generation = state.acceptedCaptureQueryGeneration else {
                model.resetSearchResults(); return
            }
            do {
                try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    let json = search.clear(lease.handle, state.revision, generation)
                    try AtlasDeskSearchClear.decode(json, state: state, generation: generation)
                }
                if !model.closed { model.resetSearchResults() }
            } catch {
                let verified = await model.reconcileSearch(lease)
                if verified && model.state?.lastCaptureQueryAttempt != nil && model.state?.acceptedCaptureQueryGeneration == nil {
                    model.resetSearchResults()
                } else { model.searchNotice = Self.searchMessage(error) }
            }
        }
    }
    private func nextSearchGeneration() throws -> UInt64 {
        let last = max(lastSearchAttempt, state?.lastCaptureQueryAttempt ?? 0)
        guard last < UInt64.max else { throw AtlasReadingDeskError.unavailable }
        lastSearchAttempt = last + 1
        return lastSearchAttempt
    }
    @discardableResult private func reconcileSearch(_ lease: AtlasDeskSessionLease, loadSourcePage: Bool = false) async -> Bool {
        guard !closed else { return false }
        let transport = transport
        let accepted: AtlasDeskState
        do {
            accepted = try await io.perform(keepingAlive: [lease]) {
                try AtlasDeskState.decode(transport.run(lease.handle, .state), handle: lease.handle)
            }
        } catch {
            searchAuthorityVerified = false
            if loadSourcePage { invalidateState() }
            return false
        }
        guard !closed else { return false }
        installState(accepted)
        searchAuthorityVerified = searchPage != nil
            && accepted.acceptedCaptureQueryGeneration == searchPage?.generation
        if loadSourcePage {
            page = nil
            // The verified mutation remains accepted even if only its page
            // cannot be delivered. Reload may retry that read without mutation.
            try? await loadPage(lease)
        }
        return true
    }
    private func resetSearchResults() {
        searchPage = nil; selectedSearchHit = nil; searchAuthorityVerified = false
        searchNotice = "Search results cleared. The query draft and retained sources remain available."
    }
    private static func searchMessage(_ error: Error) -> String {
        if let error = error as? AtlasReadingDeskError {
            if case .engine(let code) = error {
                switch code {
                case "DESK_CANCELED", "STREAM_READ_CANCELED": return "Find was canceled."
                case "DESK_NO_QUERY", "DESK_STALE_QUERY": return "These result rows no longer own the accepted Desk query. Run Find again."
                case "DESK_NO_MORE_MATCHES": return "There are no later matches in this captured scope."
                case "DESK_EXPRESSION_SCOPE_UNSUPPORTED": return "Desk expressions support text predicates within each capture. Use project search for path or language filters."
                case "REGEX_SYNTAX", "REGEX_UNSUPPORTED_SYNTAX": return "This Regex pattern uses invalid or unsupported syntax. Use character classes, grouping, alternation and repetition; lookaround and backreferences are unavailable."
                case "REGEX_NULLABLE_PATTERN", "REGEX_NULLABLE_REPETITION": return "Regex must consume text. Patterns or repeated groups that can match an empty string are unsupported."
                case "REGEX_STATE_LIMIT", "REGEX_NESTING_LIMIT": return "This Regex pattern exceeds the bounded engine's complexity limit. Simplify its groups or alternatives."
                case "DESK_REGEX_MATCH_LIMIT": return "A Regex match exceeds the 16 KiB limit for an exact retained result. Narrow the pattern; the preceding accepted results remain available."
                default: return "Find could not finish (\(code))."
                }
            }
            return error.message
        }
        return "The retained-source Find response could not be verified."
    }


    func findKeptPassages() {
        guard canFindKeptPassages, let search = transport.passageSearch,
              let payload = AtlasDeskPassageSearchTransport.payload(passageSearchQuery, mode: passageSearchMode) else {
            passageSearchNotice = passageSearchMode == .bytes
                ? "Enter 1–1,024 bytes as hexadecimal pairs, with optional spaces."
                : "Enter a text query of 1–1,024 UTF-8 bytes."
            return
        }
        let mode = passageSearchMode, caseSensitive = passageSearchMode == .bytes || passageSearchCaseSensitive
        runPassageSearch { state, generation in
            try AtlasDeskPassageSearchPage.decode(search.begin(state.owner, state.revision, generation, mode, caseSensitive, payload),
                state: state, generation: generation, mode: mode, caseSensitive: caseSensitive, payload: payload)
        }
    }
    func findNextPassageWindow() {
        guard canFindNextPassageWindow, let previous = passageSearchPage, let search = transport.passageSearch else { return }
        runPassageSearch { state, generation in
            try AtlasDeskPassageSearchPage.decode(search.next(state.owner, state.revision, previous.generation, generation),
                state: state, generation: generation, mode: previous.mode,
                caseSensitive: previous.caseSensitive, payload: previous.payload, previous: previous)
        }
    }
    private func runPassageSearch(_ request: @escaping @Sendable (AtlasDeskState, UInt64) throws -> AtlasDeskPassageSearchPage) {
        guard canOperate else { return }
        passageSearchInProgress = true
        passageSearchNotice = "Searching retained passage selections… Earlier results remain visible until acceptance."
        perform { model, _, cancellation in
            defer { model.passageSearchInProgress = false }
            var enteredLease: AtlasDeskSessionLease?
            do {
                let lease = try await model.ensureStarted(cancellation)
                enteredLease = lease
                guard let state = model.state, let last = state.lastPassageQueryAttempt else {
                    throw AtlasReadingDeskError.unavailable
                }
                let prior = max(model.lastPassageSearchAttempt, last)
                guard prior < UInt64.max else { throw AtlasReadingDeskError.unavailable }
                let generation = prior + 1
                model.lastPassageSearchAttempt = generation
                let result = try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    try request(state, generation)
                }
                guard !model.closed, model.state?.owner == state.owner, model.state?.revision == state.revision else { return }
                model.passageSearchPage = result; model.passageSearchAuthorityVerified = true
                model.passageSearchNotice = result.summary
                model.notice = "Find kept passages uses saved selections only. No source path was reopened."
            } catch {
                if let lease = enteredLease { await model.reconcilePassageSearch(lease) }
                guard !model.closed else { return }
                model.passageSearchNotice = Self.searchMessage(error)
                if model.passageSearchPage != nil && !model.passageSearchAuthorityVerified {
                    model.passageSearchNotice += " Earlier rows remain visible, but a new Find is needed before opening them."
                }
            }
        }
    }
    /// Reading a match is not a Desk mutation. The host verifies the accepted
    /// query and unchanged passage before returning its exact retained bytes.
    func readPassageSearchHit(generation: UInt64, index: UInt64) async throws -> AtlasDeskPassageSearchFocus {
        guard canReadPassageSearchHit(generation: generation, index: index), let search = transport.passageSearch,
              let result = passageSearchPage, let hit = result.hits.first(where: { $0.id == index }) else {
            throw AtlasReadingDeskError.staleNote
        }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let lease = try await ensureStarted(cancellation), transport = transport
        guard let state, result.target(for: hit, in: state) != nil else { throw AtlasReadingDeskError.staleNote }
        do {
            let focus = try await withTaskCancellationHandler(operation: {
                try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    let json = search.read(lease.handle, state.revision, generation, index)
                    try cancellation.check()
                    return try AtlasDeskPassageSearchFocus.decode(json, state: state, result: result, hit: hit)
                }
            }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
            try cancellation.check(); try Task.checkCancellation()
            guard !closed, self.state?.revision == state.revision,
                  passageSearchPage?.generation == generation, focus.page.target.isCurrent(in: self.state) else {
                throw AtlasReadingDeskError.staleNote
            }
            return focus
        } catch {
            await reconcilePassageSearch(lease)
            throw error
        }
    }
    func clearPassageSearch() {
        guard canOperate, let search = transport.passageSearch else { return }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard await model.reconcilePassageSearch(lease), let state = model.state,
                  state.lastPassageQueryAttempt != nil else {
                model.passageSearchNotice = "The accepted passage query could not be verified. Existing rows remain visible."
                return
            }
            guard let generation = state.acceptedPassageQueryGeneration else { model.resetPassageSearch(); return }
            do {
                try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    try AtlasDeskPassageSearchClear.decode(search.clear(lease.handle, state.revision, generation),
                        state: state, generation: generation)
                }
                if !model.closed { model.resetPassageSearch() }
            } catch {
                if await model.reconcilePassageSearch(lease), model.state?.lastPassageQueryAttempt != nil,
                   model.state?.acceptedPassageQueryGeneration == nil { model.resetPassageSearch() }
                else { model.passageSearchNotice = Self.searchMessage(error) }
            }
        }
    }
    @discardableResult private func reconcilePassageSearch(_ lease: AtlasDeskSessionLease) async -> Bool {
        guard !closed else { return false }
        let transport = transport
        do {
            let accepted = try await io.perform(keepingAlive: [lease]) {
                try AtlasDeskState.decode(transport.run(lease.handle, .state), handle: lease.handle)
            }
            guard !closed else { return false }
            installState(accepted)
            return true
        } catch { passageSearchAuthorityVerified = false; return false }
    }
    private func resetPassageSearch() {
        passageSearchPage = nil; passageSearchAuthorityVerified = false
        passageSearchNotice = "Kept-passage results cleared. Saved passages, notes and the query draft remain available."
    }

    /// Compare immutable retained captures on the desk's worker. The result is
    /// only review material: no navigation, note mutation or attempt is issued.
    func suggestReattachment(_ target: AtlasDeskComparisonTarget) async throws -> AtlasDeskReattachmentProposal {
        let json = try await readReattachment(target, request: target.request)
        return try AtlasDeskReattachmentProposal.decode(json, target: target)
    }

    func bookmarkCopies(_ target: AtlasDeskComparisonTarget, start: UInt64) async throws -> AtlasDeskBookmarkCopies {
        let request = AtlasDeskRequest.bookmarkCopies(revision: target.state.revision, bookmark: target.bookmark.id,
            sequence: target.bookmark.updateSequence, pane: target.pane.id, start: start, maxWork: target.maxWork)
        let json = try await readReattachment(target, request: request)
        return try AtlasDeskBookmarkCopies.decode(json, target: target, start: start)
    }

    private func readReattachment(_ target: AtlasDeskComparisonTarget, request: AtlasDeskRequest) async throws -> String? {
        guard canOperate else { throw AtlasReadingDeskError.unavailable }
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleReattachment }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let lease = try await ensureStarted(cancellation), transport = transport
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleReattachment }
        let json = try await withTaskCancellationHandler(operation: {
            try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                transport.run(lease.handle, request)
            }
        }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
        try cancellation.check()
        try Task.checkCancellation()
        guard !closed, target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleReattachment }
        return json
    }

    /// Submit the confirmed source mapping once. A lost reply triggers only a
    /// state read, so it cannot move the note twice or consume another version.
    func reattachBookmark(_ target: AtlasDeskReattachment) {
        guard target.isCurrent(in: state) else {
            notice = AtlasReadingDeskError.staleReattachment.message; return
        }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard target.isCurrent(in: model.state) else { throw AtlasReadingDeskError.staleReattachment }
            let attempt = try model.nextAttempt(), request = target.request(attempt: attempt)
            let transport = model.transport
            let accepted: AtlasDeskState
            model.hasUnverifiedChanges = true
            do {
                let json = try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    transport.run(lease.handle, request)
                }
                let receipt = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: attempt)
                guard case .accepted = target.outcome(in: receipt, attempt: attempt) else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                accepted = receipt
            } catch {
                do {
                    let json = try await model.io.perform(keepingAlive: [lease]) {
                        transport.run(lease.handle, .state)
                    }
                    accepted = try AtlasDeskState.decode(json, handle: lease.handle)
                } catch {
                    if !model.closed { model.invalidateState() }
                    model.notice = "The reattachment outcome could not be verified. Reload state to inspect the saved note before choosing another destination."
                    return
                }
            }
            guard !model.closed else { return }
            model.installState(accepted); model.page = nil
            let message: String
            switch target.outcome(in: accepted, attempt: attempt) {
            case .accepted:
                message = model.recoveryEnabled
                    ? "Reattached the saved note to the confirmed range after comparing its original bytes. Its label and text are preserved; automatic recovery will save this accepted change."
                    : "Reattached the saved note to the confirmed range after comparing its original bytes. Its label and text are preserved. Save a new checkpoint to retain this change."
            case .notAccepted:
                message = "Reattachment was not accepted. The saved note is unchanged; select a nonempty range with identical bytes and review the destination again."
            case .unconfirmed:
                model.hasUnverifiedChanges = true
                message = "The reattachment outcome remains unconfirmed. Inspect the saved note and its source range before choosing another destination."
            }
            // A page failure cannot turn a verified mapping into a failed
            // mutation or erase its accepted state.
            do { try await model.loadPage(lease); model.notice = message }
            catch { model.page = nil; model.notice = message + " The source page is unavailable; reload state to retry reading it." }
        }
    }

    /// Save only against the editor's original anchor/version. An entered
    /// mutation may commit before cancellation or a lost reply, so reconciliation
    /// decides the outcome and the caller keeps an unresolved submission.
    func saveNote(target: AtlasDeskNoteTarget, label: String, body: String) async throws -> AtlasDeskNoteOutcome {
        guard canOperate else { throw AtlasReadingDeskError.unavailable }
        guard AtlasDeskNoteTarget.validText(label: label, body: body) else { throw AtlasReadingDeskError.invalidNote }
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        do {
            let lease = try await ensureStarted(cancellation)
            try Task.checkCancellation()
            guard let state, target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
            let submission = try AtlasDeskNoteSubmission(target: target, state: state,
                attempt: nextAttempt(), label: label, body: body)
            let transport = transport
            hasUnverifiedChanges = true
            do {
                let json = try await withTaskCancellationHandler(operation: {
                    try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                        transport.run(lease.handle, submission.request)
                    }
                }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
                let accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: submission.attempt)
                let outcome = submission.outcome(in: accepted)
                guard case .accepted = outcome else { throw AtlasReadingDeskError.invalidResponse }
                await installNoteState(accepted, outcome: outcome, lease: lease)
                return outcome
            } catch {
                // Never repeat annotate/edit to guess whether it succeeded.
                return await reconcileNote(submission, lease: lease)
            }
        } catch {
            notice = (error as? AtlasReadingDeskError)?.message ?? "The note was not submitted. Your draft is preserved."
            throw error
        }
    }

    /// Resolve the exact previously issued attempt. This operation performs no
    /// note mutation and cannot turn an ambiguous create into a duplicate note.
    func resolveNote(_ submission: AtlasDeskNoteSubmission) async -> AtlasDeskNoteOutcome {
        guard canOperate, let lease = session, lease.handle == submission.target.owner else {
            notice = "The original desk session is unavailable. The note outcome remains unconfirmed; your draft is preserved."
            return .unconfirmed(submission)
        }
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let transport = transport
        return await withTaskCancellationHandler(operation: {
            await reconcileNote(submission, lease: lease, cancellation: cancellation)
        }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
    }

    private func reconcileNote(_ submission: AtlasDeskNoteSubmission, lease: AtlasDeskSessionLease,
        cancellation: AtlasDeskCancellation? = nil) async -> AtlasDeskNoteOutcome {
        let transport = transport
        do {
            let json = try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                transport.run(lease.handle, .state)
            }
            let accepted = try AtlasDeskState.decode(json, handle: lease.handle)
            let outcome = submission.outcome(in: accepted)
            await installNoteState(accepted, outcome: outcome, lease: lease)
            return outcome
        } catch {
            if !closed { invalidateState() }
            notice = "The note outcome could not be verified. Your draft is preserved. Check saved state before submitting another copy."
            return .unconfirmed(submission)
        }
    }
    private func installNoteState(_ accepted: AtlasDeskState, outcome: AtlasDeskNoteOutcome,
        lease: AtlasDeskSessionLease) async {
        guard !closed else { return }
        installState(accepted); page = nil
        let message: String
        switch outcome {
        case .accepted:
            message = recoveryEnabled
                ? "Saved the note on its exact captured source range. Automatic recovery will save this accepted text; check its status before closing the app."
                : "Saved the note on its exact captured source range. Save a new checkpoint to retain its text after closing the app."
        case .notAccepted:
            message = "The note change was not accepted. Your draft is preserved; review its label, text and original source range before saving again."
        case .unconfirmed:
            hasUnverifiedChanges = true
            message = "The note outcome remains unconfirmed. Your draft is preserved; inspect the desk before discarding it or creating another copy."
        }
        // A page delivery failure must not erase an accepted personal note or
        // invite a duplicate retry. The state receipt already proves the write.
        do { try await loadPage(lease); notice = message }
        catch { page = nil; notice = message + " The source page is unavailable; reload state to retry reading it." }
    }
    func goToOffset(select: Bool = false) {
        guard let pane = state?.active, let offset = Self.offset(offsetInput),
              let end = select ? Self.offset(selectionEndInput) : offset,
              offset <= end else { notice = AtlasReadingDeskError.invalidInput.message; return }
        apply(kind: select ? 2 : 1, subject: pane.id, start: offset, end: end)
    }
    func nextPage() {
        guard let active = state?.active, let next = page?.nextOffset else { return }
        apply(kind: 1, subject: active.id, start: next)
    }
    func save(path: String, accessLease: AnyObject?) {
        guard canOperate, Self.validPath(path) else { return }
        saving = true
        lastSave = nil
        perform(accessLease: accessLease) { model, access, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard let state = model.state else { throw AtlasReadingDeskError.unavailable }
            let request = AtlasDeskRequest.save(revision: state.revision, path: path, sourceBytes: state.retainedBytes)
            let transport = model.transport
            let json = try await model.io.perform(keepingAlive: [lease] + access, cancellation: cancellation) {
                transport.run(lease.handle, request)
            }
            do {
                let receipt = try AtlasDeskSaveReceipt.decode(json, state: state)
                model.lastSave = receipt
                if receipt.succeeded { model.checkpointRevision = AtlasDeskCheckpointRevision(state) }
                model.notice = receipt.message
            } catch {
                model.notice = "The save outcome could not be verified. The selected destination may contain a complete or partial checkpoint. Inspect it before retrying and use a new filename."
                throw error
            }
        }
    }

    /// The destination grant and exact disclosure review survive until the
    /// worker's terminal receipt. Neither cancellation nor a missing reply can
    /// automatically retry an export that may already have written a file.
    func exportSourcePack(_ target: AtlasDeskSourcePackTarget, limits: AtlasDeskSourcePackLimits,
        path: String, accessLease: AnyObject?) {
        guard canOperate, Self.validPath(path), limits.isValid else { return }
        guard target.isCurrent(in: state) else { notice = AtlasReadingDeskError.staleExport.message; return }
        saving = true; exporting = true; lastExport = nil
        perform(accessLease: accessLease) { model, access, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard target.isCurrent(in: model.state) else {
                model.notice = AtlasReadingDeskError.staleExport.message; return
            }
            let transport = model.transport
            let request = AtlasDeskRequest.exportSourcePack(revision: target.state.revision, path: path, limits: limits)
            let json = try await model.io.perform(keepingAlive: [lease] + access, cancellation: cancellation) {
                transport.run(lease.handle, request)
            }
            do {
                let receipt = try AtlasDeskSourcePackReceipt.decode(json, target: target, limits: limits)
                model.lastExport = receipt; model.notice = receipt.message
            } catch {
                model.notice = "The export outcome could not be verified. The destination may contain a complete or partial source pack. Inspect it before retrying and choose a new filename."
                throw error
            }
        }
    }

    /// Existing reader integration supplies a validated handle and retains that
    /// reader's native grant throughout the callback. The desk owns its copied
    /// source after acceptance; subsequent operations never use the source path.
    func keepCapture(start: UInt64, end: UInt64, sourceDomain: UUID,
        using source: @escaping @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String?) {
        guard let admittedDomain = readerDomain, admittedDomain == sourceDomain,
              start <= end, end <= 4 * 1024 * 1024 else { return }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard let state = model.state else { throw AtlasReadingDeskError.unavailable }
            let attempt = try model.nextAttempt()
            let transport = model.transport
            model.hasUnverifiedChanges = true
            do {
                let json = try await source { reader in
                    try cancellation.check()
                    return withExtendedLifetime(lease) {
                        transport.run(lease.handle, .keep(revision: state.revision, attempt: attempt,
                            reader: reader, start: start, end: end))
                    }
                }
                let accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: attempt)
                guard let target = accepted.active?.location, target.offset == start,
                      target.selection?.start == start, target.selection?.end == end else {
                    throw AtlasReadingDeskError.invalidResponse
                }
                model.installState(accepted)
                model.page = nil
                try await model.loadPage(lease)
                model.notice = model.recoveryEnabled
                    ? "Kept the exact captured range in the reading desk. Automatic recovery will save it; you can add bookmarks and personal notes."
                    : "Kept the exact captured range in the reading desk. Add a bookmark or personal note, then save a checkpoint to preserve it."
            } catch {
                try? await model.reconcile(lease)
                throw error
            }
        }
    }


    /// Keep an observed extent in its own collection. It never becomes a pane,
    /// a complete capture, or authority to reopen the source label.
    func keepObserved(_ target: AtlasDeskObservedImport, sourceDomain: UUID,
        using source: @escaping @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String?) {
        guard let observed = transport.observed, observed.domain == sourceDomain else { return }
        let importing: AtlasDeskObservedTransport.Keep
        switch target.kind {
        case .text: importing = observed.keep
        case .bytes:
            guard let keepBytes = observed.keepBytes else { return }
            importing = keepBytes
        }
        keepObservation(target, using: source) { desk, revision, attempt, reader in
            importing(desk, revision, attempt, reader, target.originObservation,
                target.selection.start, target.selection.end)
        }
    }

    func keepStreamExcerpt(_ target: AtlasDeskStreamImport, sourceDomain: UUID,
        using source: @escaping @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String?) {
        guard target.isValid, transport.observed != nil, let stream = transport.stream,
              stream.domain == sourceDomain else { return }
        let importing: AtlasDeskStreamTransport.Keep
        switch target.observation.kind {
        case .text: importing = stream.keep
        case .bytes:
            guard let keepBytes = stream.keepBytes else { return }
            importing = keepBytes
        }
        keepObservation(target.observation, using: source) { desk, revision, attempt, owner in
            importing(desk, revision, attempt, owner, target.family, target.generation, target.revision, target.index)
        }
    }

    func keepRetainedPassage(_ target: AtlasDeskRetainedPassageImport, sourceDomain: UUID,
        using source: @escaping @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String?) {
        guard canOperate, !hasUnverifiedChanges, target.isValid else { return }
        let unavailable = target.kind == .bytes
            ? "This reader connection cannot save original-byte passages. Its exact selection remains available in the reader."
            : "This reader connection cannot save a bounded passage. Its retained source remains open."
        guard transport.observed != nil, let retained = transport.retainedPassage,
              retained.domain == sourceDomain, readerDomain == sourceDomain else {
            notice = unavailable
            return
        }
        let importing: AtlasDeskRetainedPassageTransport.Keep
        switch target.kind {
        case .text: importing = retained.keep
        case .bytes:
            guard let keepBytes = retained.keepBytes else {
                notice = unavailable
                return
            }
            importing = keepBytes
        }
        keepPassage(originOwner: target.originOwner, using: source,
            matching: { observation, passage in target.matches(observation, passage: passage) }) {
                desk, revision, attempt, reader in
                importing(desk, revision, attempt, reader, target.selection.start, target.selection.end)
            }
    }

    /// All source registries share attempt reconciliation. Lost delivery never
    /// repeats an import that may already have added a durable passage.
    private func keepObservation(_ target: AtlasDeskObservedImport,
        using source: @escaping @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String?,
        importing: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?) {
        guard canOperate, !hasUnverifiedChanges, target.isValid else { return }
        keepPassage(originOwner: target.originOwner, using: source,
            matching: { observation, passage in target.matches(observation, passage: passage) }, importing: importing)
    }

    private func keepPassage(originOwner: UInt64,
        using source: @escaping @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String?,
        matching: @escaping @Sendable (AtlasDeskObservation, AtlasDeskObservedPassage) -> Bool,
        importing: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?) {
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard let original = model.state else { throw AtlasReadingDeskError.unavailable }
            guard original.annotationCount < 32 else {
                model.notice = "This desk already retains 32 bookmarks and observed passages. Open the desk and forget an item before keeping another passage."
                return
            }
            let previous = Set(original.observedPassages.map(\.id))
            let attempt = try model.nextAttempt()
            let transport = model.transport
            model.hasUnverifiedChanges = true
            let accepted: AtlasDeskState
            do {
                let json = try await source { reader in
                    try cancellation.check()
                    guard reader == originOwner else { throw AtlasReadingDeskError.invalidInput }
                    return withExtendedLifetime(lease) {
                        importing(lease.handle, original.revision, attempt, reader)
                    }
                }
                accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: attempt)
            } catch {
                // A source cancellation may suppress delivery after the desk
                // accepted. Read state once; never repeat this import.
                do {
                    let json = try await model.io.perform(keepingAlive: [lease]) {
                        transport.run(lease.handle, .state)
                    }
                    accepted = try AtlasDeskState.decode(json, handle: lease.handle)
                } catch {
                    if !model.closed { model.invalidateState() }
                    model.notice = "The passage's saved state could not be confirmed. Reload the reading desk before keeping another copy."
                    return
                }
            }
            guard !model.closed else { return }
            model.installState(accepted)
            let added = accepted.observedPassages.filter { !previous.contains($0.id) }
            if accepted.revision == attempt, accepted.lastAttempt >= attempt,
               added.count == 1, accepted.observedPassages.count == previous.count + 1,
               let passage = added.first, passage.updateSequence == 1, passage.body.isEmpty,
               let observation = accepted.observations.first(where: { $0.id == passage.observation }),
               matching(observation, passage) {
                model.lastKeptObservedPassage = passage.id
                model.notice = model.recoveryEnabled
                    ? "Kept the selected passage with its original byte offsets. Add a personal note in Observed passages; automatic recovery will save it."
                    : "Kept the selected passage with its original byte offsets. Add a personal note in Observed passages and save a checkpoint to retain it after closing."
            } else if accepted.revision < attempt {
                model.notice = "The passage was not kept. The accepted desk is unchanged; check its capacity and select the original source range again."
            } else {
                model.hasUnverifiedChanges = true
                model.notice = "The passage's saved state remains unconfirmed. Inspect Observed passages before keeping another copy."
            }
        }
    }

    /// Reads only retained context. A later note edit or checkpoint replacement
    /// cannot authorize a stale view or copy operation.
    func readObservedPassage(_ target: AtlasDeskObservedTarget) async throws -> AtlasDeskObservedPage {
        guard canOperate, target.isCurrent(in: state), let observed = transport.observed else {
            throw AtlasReadingDeskError.staleNote
        }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let lease = try await ensureStarted(cancellation)
        guard let original = state, target.isCurrent(in: original) else { throw AtlasReadingDeskError.staleNote }
        let transport = transport
        let page = try await withTaskCancellationHandler(operation: {
            try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                let json = observed.read(lease.handle, original.revision, target.id)
                try cancellation.check()
                return try AtlasDeskObservedPage.decode(json, state: original, target: target)
            }
        }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
        try cancellation.check()
        try Task.checkCancellation()
        guard !closed, target.isCurrent(in: state), state?.revision == original.revision else {
            throw AtlasReadingDeskError.staleNote
        }
        return page
    }

    /// Locate exact bytes in one retained capture without changing the note,
    /// reader location, selection, draft or mutation-attempt sequence.
    func observedPassageCopies(_ target: AtlasDeskObservedCopiesTarget, start: UInt64 = 0) async throws -> AtlasDeskObservedCopies {
        guard canOperate, !hasUnverifiedChanges, let copies = transport.observed?.copies else {
            throw AtlasReadingDeskError.unavailable
        }
        guard target.isCurrent(in: state), start <= AtlasDeskObservedCopiesTarget.maximumSourceBytes else {
            throw AtlasReadingDeskError.staleReattachment
        }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let lease = try await ensureStarted(cancellation), transport = transport
        guard !hasUnverifiedChanges, target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleReattachment }
        let result = try await withTaskCancellationHandler(operation: {
            try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                let json = copies(lease.handle, target.state.revision, target.saved.id,
                    target.saved.passage.updateSequence, target.pane.id, start, target.maxWork)
                try cancellation.check()
                return try AtlasDeskObservedCopies.decode(json, target: target, start: start)
            }
        }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
        try cancellation.check()
        try Task.checkCancellation()
        guard !closed, !hasUnverifiedChanges, target.isCurrent(in: state) else {
            throw AtlasReadingDeskError.staleReattachment
        }
        return result
    }

    /// Confirm one reviewed range exactly once, then reconcile any missing or
    /// canceled reply by reading state. The source engine rechecks all bytes.
    func reattachObservedPassage(_ choice: AtlasDeskObservedReattachment) async throws -> AtlasDeskObservedReattachmentOutcome {
        guard canOperate, !hasUnverifiedChanges, let reattach = transport.observed?.reattach else {
            throw AtlasReadingDeskError.unavailable
        }
        guard choice.isCurrent(in: state) else { throw AtlasReadingDeskError.staleReattachment }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let lease = try await ensureStarted(cancellation)
        guard !hasUnverifiedChanges, let original = state, choice.isCurrent(in: original) else {
            throw AtlasReadingDeskError.staleReattachment
        }
        let submission = try AtlasDeskObservedReattachmentSubmission(choice: choice,
            state: original, attempt: nextAttempt())
        let transport = transport
        pendingObservedReattachment = submission
        hasUnverifiedChanges = true
        do {
            let json = try await withTaskCancellationHandler(operation: {
                try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    reattach(lease.handle, original.revision, submission.attempt, choice.target.saved.id,
                        choice.target.saved.passage.updateSequence, choice.target.pane.id,
                        choice.source.file_id.value, choice.source.source_revision.value,
                        choice.range.start, choice.range.end)
                }
            }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
            let accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: submission.attempt)
            let outcome = submission.outcome(in: accepted)
            guard case .accepted = outcome else { throw AtlasReadingDeskError.invalidResponse }
            installObservedReattachmentState(accepted, outcome: outcome)
            return outcome
        } catch {
            return await reconcileObservedReattachment(submission, lease: lease)
        }
    }

    func resolveObservedReattachment(_ submission: AtlasDeskObservedReattachmentSubmission) async -> AtlasDeskObservedReattachmentOutcome {
        guard canOperate, let lease = session, lease.handle == submission.choice.target.state.owner else {
            notice = "The original desk is unavailable. The passage move remains unconfirmed; its pending confirmation is preserved."
            return .unconfirmed(submission)
        }
        guard let pending = pendingObservedReattachment, pending.matchesRequest(submission) else {
            notice = "This confirmation does not match the desk's pending move. Its original confirmation remains preserved."
            return .unconfirmed(submission)
        }
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let transport = transport
        return await withTaskCancellationHandler(operation: {
            await reconcileObservedReattachment(pending, lease: lease, cancellation: cancellation)
        }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
    }

    private func reconcileObservedReattachment(_ submission: AtlasDeskObservedReattachmentSubmission,
        lease: AtlasDeskSessionLease, cancellation: AtlasDeskCancellation? = nil) async -> AtlasDeskObservedReattachmentOutcome {
        let transport = transport
        do {
            let json = try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                transport.run(lease.handle, .state)
            }
            let accepted = try AtlasDeskState.decode(json, handle: lease.handle)
            let outcome = submission.outcome(in: accepted)
            installObservedReattachmentState(accepted, outcome: outcome)
            return outcome
        } catch {
            if !closed { invalidateState() }
            notice = "The passage move could not be verified. Check saved state before closing this note or confirming another move."
            return .unconfirmed(submission)
        }
    }

    private func installObservedReattachmentState(_ accepted: AtlasDeskState, outcome: AtlasDeskObservedReattachmentOutcome) {
        guard !closed else { return }
        switch outcome {
        case .accepted, .notAccepted: pendingObservedReattachment = nil
        case .unconfirmed(let submission): pendingObservedReattachment = submission
        }
        installState(accepted)
        switch outcome {
        case .accepted:
            notice = recoveryEnabled
                ? "Moved the saved passage to the confirmed captured bytes. Its note is preserved; automatic recovery will save this accepted change."
                : "Moved the saved passage to the confirmed captured bytes. Its note is preserved. Save a new checkpoint to retain this change."
        case .notAccepted:
            notice = "The passage move was not accepted. Review the saved passage and search again before choosing another destination."
        case .unconfirmed:
            hasUnverifiedChanges = true
            notice = "The passage move remains unconfirmed. Its pending confirmation is preserved; check saved state before another change."
        }
    }

    func saveObservedNote(target: AtlasDeskObservedTarget, label: String, body: String) async throws -> AtlasDeskObservedNoteOutcome {
        guard canOperate, !hasUnverifiedChanges, let observed = transport.observed else { throw AtlasReadingDeskError.unavailable }
        guard target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
        guard AtlasDeskNoteTarget.validText(label: label, body: body) else { throw AtlasReadingDeskError.invalidNote }
        try Task.checkCancellation()
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let lease = try await ensureStarted(cancellation)
        guard let state, target.isCurrent(in: state) else { throw AtlasReadingDeskError.staleNote }
        let submission = try AtlasDeskObservedNoteSubmission(target: target, state: state,
            attempt: nextAttempt(), label: label, body: body)
        let transport = transport
        hasUnverifiedChanges = true
        do {
            let json = try await withTaskCancellationHandler(operation: {
                try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    observed.edit(lease.handle, submission.baseRevision, submission.attempt,
                        target.id, target.passage.updateSequence, label, body)
                }
            }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
            let accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: submission.attempt)
            let outcome = submission.outcome(in: accepted)
            guard case .accepted = outcome else { throw AtlasReadingDeskError.invalidResponse }
            installObservedNoteState(accepted, outcome: outcome)
            return outcome
        } catch {
            return await reconcileObservedNote(submission, lease: lease)
        }
    }

    func resolveObservedNote(_ submission: AtlasDeskObservedNoteSubmission) async -> AtlasDeskObservedNoteOutcome {
        guard canOperate, let lease = session, lease.handle == submission.target.owner else {
            notice = "The original desk is unavailable. The note outcome remains unconfirmed; your draft is preserved."
            return .unconfirmed(submission)
        }
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation; busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        let transport = transport
        return await withTaskCancellationHandler(operation: {
            await reconcileObservedNote(submission, lease: lease, cancellation: cancellation)
        }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
    }

    private func reconcileObservedNote(_ submission: AtlasDeskObservedNoteSubmission, lease: AtlasDeskSessionLease,
        cancellation: AtlasDeskCancellation? = nil) async -> AtlasDeskObservedNoteOutcome {
        let transport = transport
        do {
            let json = try await io.perform(keepingAlive: [lease], cancellation: cancellation) {
                transport.run(lease.handle, .state)
            }
            let accepted = try AtlasDeskState.decode(json, handle: lease.handle)
            let outcome = submission.outcome(in: accepted)
            installObservedNoteState(accepted, outcome: outcome)
            return outcome
        } catch {
            if !closed { invalidateState() }
            notice = "The observed passage note could not be verified. Your draft is preserved. Check saved state before submitting another edit."
            return .unconfirmed(submission)
        }
    }
    private func installObservedNoteState(_ accepted: AtlasDeskState, outcome: AtlasDeskObservedNoteOutcome) {
        guard !closed else { return }
        installState(accepted)
        switch outcome {
        case .accepted:
            notice = recoveryEnabled
                ? "Saved the personal note on its exact observed passage. Automatic recovery will save this accepted text."
                : "Saved the personal note on its exact observed passage. Save a new checkpoint to retain it after closing."
        case .notAccepted:
            notice = "The note change was not accepted. Your draft is preserved; review the original passage before saving again."
        case .unconfirmed:
            hasUnverifiedChanges = true
            notice = "The note outcome remains unconfirmed. Your draft is preserved; check saved state before submitting another edit."
        }
    }

    func forgetObservedPassage(_ target: AtlasDeskObservedTarget) {
        guard canOperate, !hasUnverifiedChanges, target.isCurrent(in: state), let observed = transport.observed else { return }
        perform { model, _, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard let original = model.state, target.isCurrent(in: original) else {
                throw AtlasReadingDeskError.staleNote
            }
            let attempt = try model.nextAttempt(), transport = model.transport
            model.hasUnverifiedChanges = true
            let accepted: AtlasDeskState
            do {
                let json = try await model.io.perform(keepingAlive: [lease], cancellation: cancellation) {
                    observed.forget(lease.handle, original.revision, attempt, target.id, target.passage.updateSequence)
                }
                accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: attempt)
            } catch {
                do {
                    let json = try await model.io.perform(keepingAlive: [lease]) { transport.run(lease.handle, .state) }
                    accepted = try AtlasDeskState.decode(json, handle: lease.handle)
                } catch {
                    if !model.closed { model.invalidateState() }
                    model.notice = "Forgetting this passage could not be confirmed. Reload the desk before trying again."
                    return
                }
            }
            guard !model.closed else { return }
            model.installState(accepted)
            if accepted.revision == attempt, !accepted.observedPassages.contains(where: { $0.id == target.id }),
               accepted.observedPassages.count + 1 == original.observedPassages.count {
                model.notice = model.recoveryEnabled
                    ? "Forgot the observed passage and its personal note. Automatic recovery will save the updated desk."
                    : "Forgot the observed passage and its personal note. Save a new checkpoint to retain this change."
            } else if accepted.revision < attempt {
                model.notice = "The observed passage was not forgotten. Its saved note remains available."
            } else {
                model.hasUnverifiedChanges = true
                model.notice = "Forgetting this passage remains unconfirmed. Inspect the current observed passages before retrying."
            }
        }
    }

    /// Serialize export against desk mutations and hold its source owner until
    /// the destination reader's worker drains. The callback receives immutable
    /// state and an initializer, never a live path or an unleased source handle.
    func withRetainedPane<Value: Sendable>(_ paneID: UInt64, destinationDomain: UUID,
        prepare: @MainActor (AtlasDeskState, AtlasDeskPane,
            @escaping @Sendable (UInt64) throws -> String?) async throws -> Value) async throws -> Value {
        guard canOperate, readerDomain == destinationDomain else { throw AtlasReadingDeskError.unavailable }
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation
        busy = true
        defer {
            busy = false; operationCancellation = nil
            if closed { releaseSession() }
        }
        do {
            let lease = try await ensureStarted(cancellation)
            guard let original = state, let pane = original.panes.first(where: { $0.id == paneID }) else {
                throw AtlasReadingDeskError.unavailable
            }
            let transport = transport
            let result = try await withTaskCancellationHandler(operation: {
                try await prepare(original, pane) { destination in
                    try cancellation.check()
                    return withExtendedLifetime(lease) {
                        transport.run(lease.handle, .openReader(revision: original.revision,
                            pane: pane.id, destination: destination))
                    }
                }
            }, onCancel: { cancellation.cancel(); _ = transport.cancel(lease.handle) })
            try cancellation.check()
            try Task.checkCancellation()
            guard !closed, state?.owner == original.owner, state?.revision == original.revision,
                  state?.panes.first(where: { $0.id == paneID })?.location == pane.location else {
                throw AtlasReadingDeskError.canceled
            }
            notice = "Opened an independent reader from the desk’s exact capture. Its saved range remains unchanged until you keep a new page."
            return result
        } catch {
            notice = (error as? AtlasReadingDeskError)?.message ?? "The retained source reader could not be opened."
            throw error
        }
    }

    /// Update only the original retained pane. A checkpoint replacement or a
    /// closed pane cannot redirect an older reader's byte offsets into new data.
    @discardableResult func updateRetainedLocation(owner: UInt64, pane: UInt64, file: UInt64,
        sourceRevision: UInt64, start: UInt64, end: UInt64) -> Bool {
        guard canOperate, let state, state.owner == owner,
              let target = state.panes.first(where: { $0.id == pane }),
              target.location.file == file, target.location.revision == sourceRevision,
              start <= end, end <= 4 * 1024 * 1024 else {
            notice = "The original retained pane is no longer current. This independent reader remains available."
            return false
        }
        apply(kind: 2, subject: pane, start: start, end: end)
        return true
    }

    func cancel() {
        guard busy else { return }
        operationCancellation?.cancel()
        if let session { _ = transport.cancel(session.handle) }
        if recoverySaving { recoveryNotice = "Cancel requested. Waiting for the recovery copy's actual write outcome." }
        notice = exporting ? "Cancel requested. Waiting for the source pack’s actual write outcome."
            : saving ? "Cancel requested. Waiting for the checkpoint’s actual write outcome."
                : "Cancel requested. Reconciling the desk’s accepted state."
    }
    /// Window teardown revokes admission immediately. The in-flight task keeps
    /// handles and grants until return; even a save still delivers its receipt.
    func close() {
        guard !closed else { return }
        closed = true
        recoveryTask?.cancel(); recoveryTask = nil
        if busy { cancel() }
        else { releaseSession() }
    }

    private func mutate(accessLease: AnyObject? = nil, restoringCheckpoint: Bool = false,
        recoveryEntry: AtlasDeskRecoveryEntry? = nil, success: String? = nil,
        _ request: @escaping @MainActor (AtlasDeskState, UInt64) -> AtlasDeskRequest) {
        perform(accessLease: accessLease) { model, access, cancellation in
            let lease = try await model.ensureStarted(cancellation)
            guard let state = model.state else { throw AtlasReadingDeskError.unavailable }
            let attempt = try model.nextAttempt()
            let request = request(state, attempt), transport = model.transport, recovery = model.recovery
            var recoveryReadVerified = recoveryEntry == nil
            model.hasUnverifiedChanges = true
            do {
                let json = try await model.io.perform(keepingAlive: [lease] + access, cancellation: cancellation) {
                    if let entry = recoveryEntry {
                        guard let recovery, case .restore(let revision, let attempt, _) = request else {
                            throw AtlasReadingDeskError.invalidInput
                        }
                        return try recovery.read(entry) { destination in
                            try cancellation.check()
                            return transport.run(lease.handle, .restore(revision: revision,
                                attempt: attempt, path: destination.path))
                        }
                    }
                    return transport.run(lease.handle, request)
                }
                recoveryReadVerified = true
                let accepted = try AtlasDeskState.decode(json, handle: lease.handle, acceptedAttempt: attempt)
                model.installState(accepted, fromCheckpoint: restoringCheckpoint && recoveryEntry == nil)
                if restoringCheckpoint { model.resetSearchResults() }
                if let recoveryEntry {
                    model.acceptRecoveredCopy(recoveryEntry, state: accepted)
                }
                model.page = nil
                try await model.loadPage(lease)
                model.notice = success ?? (model.recoveryEnabled
                    ? "Reading desk updated. Automatic recovery will save this accepted state; its status appears below."
                    : "Reading desk updated. Save a new checkpoint to retain this state after closing the app.")
            } catch {
                // State may have committed before a delivery/encoding/cancel
                // error. Never replay the operation to guess its outcome.
                try? await model.reconcile(lease)
                // An accepted revision equal to this restore's unique attempt
                // proves its outcome even when the initial reply was lost.
                if restoringCheckpoint, let accepted = model.state,
                   accepted.revision == attempt, accepted.lastAttempt == attempt {
                    model.resetSearchResults()
                    if let recoveryEntry {
                        model.acceptRecoveredCopy(recoveryEntry, state: accepted, storageVerified: recoveryReadVerified)
                        model.notice = success ?? "Opened the selected recovery copy."
                        if accepted.active != nil && model.page == nil {
                            model.notice += " The source page is unavailable; reload state to retry reading it."
                        }
                        return
                    } else { model.checkpointRevision = AtlasDeskCheckpointRevision(accepted) }
                }
                if recoveryEntry != nil { model.recoveryNotice = Self.recoveryMessage(error) }
                throw error
            }
        }
    }
    private func perform(accessLease: AnyObject? = nil,
        _ work: @escaping @MainActor (AtlasReadingDeskModel, [AnyObject], AtlasDeskCancellation) async throws -> Void) {
        guard canOperate else { return }
        let cancellation = AtlasDeskCancellation()
        operationCancellation = cancellation
        busy = true
        task = Task { [self] in
            do { try await work(self, accessLease.map { [$0] } ?? [], cancellation) }
            catch {
                if let error = error as? AtlasReadingDeskError, case .canceled = error {
                    notice = exporting ? "Export canceled before the source-pack request began. No destination was created."
                        : saving ? "Save canceled before the checkpoint write began. No destination was created."
                            : error.message
                } else if !saving { notice = (error as? AtlasReadingDeskError)?.message ?? "The reading desk operation could not finish. Reload its accepted state before continuing." }
                else if !notice.contains("outcome") { notice = "The save outcome is unavailable. Inspect the selected destination before retrying; a partial or complete file may exist." }
            }
            busy = false; saving = false; exporting = false; task = nil; operationCancellation = nil
            if closed { releaseSession() }
        }
    }
    private func ensureStarted(_ cancellation: AtlasDeskCancellation) async throws -> AtlasDeskSessionLease {
        try cancellation.check()
        guard !closed else { throw AtlasReadingDeskError.unavailable }
        if let session, state != nil { return session }
        let lease: AtlasDeskSessionLease
        if let current = session { lease = current }
        else { lease = try AtlasDeskSessionLease(transport: transport); session = lease }
        let transport = transport
        let json = try await io.perform(keepingAlive: [lease], cancellation: cancellation) { transport.run(lease.handle, .start) }
        do { installState(try AtlasDeskState.decode(json, handle: lease.handle)) }
        catch {
            // Start may already have accepted before a response was lost.
            do { try await reconcile(lease) }
            catch { try cancellation.check(); throw error }
        }
        try cancellation.check()
        guard !closed else { throw AtlasReadingDeskError.unavailable }
        return lease
    }
    private func reconcile(_ lease: AtlasDeskSessionLease) async throws {
        guard !closed else { throw AtlasReadingDeskError.unavailable }
        let transport = transport
        let json = try await io.perform(keepingAlive: [lease]) { transport.run(lease.handle, .state) }
        let accepted: AtlasDeskState
        do {
            accepted = try AtlasDeskState.decode(json, handle: lease.handle)
        } catch {
            // An unverified revision must not authorize the next mutation.
            invalidateState()
            throw error
        }
        installState(accepted); page = nil
        // Page delivery is not the mutation receipt. Keep verified personal
        // state and its persistence baseline if only this read fails.
        try await loadPage(lease)
    }
    private func loadPage(_ lease: AtlasDeskSessionLease) async throws {
        guard !closed else { throw AtlasReadingDeskError.unavailable }
        guard let state, let pane = state.active else { page = nil; return }
        let transport = transport, offset = pane.location.offset
        let request = AtlasDeskRequest.window(revision: state.revision, pane: pane.id, offset: offset)
        let json = try await io.perform(keepingAlive: [lease]) { transport.run(lease.handle, request) }
        page = try AtlasDeskPage.decode(json, state: state, pane: pane, offset: offset)
        offsetInput = String(offset)
        selectionEndInput = String(pane.location.selection?.end ?? page!.range.end)
    }
    private func nextAttempt() throws -> UInt64 {
        // Any unrelated mutation could advance the revision beyond an
        // uncertain move and erase the ability to prove its exact outcome.
        // State reads and dedicated resolution never consume an attempt.
        guard pendingObservedReattachment == nil else { throw AtlasReadingDeskError.unavailable }
        let current = max(lastIssuedAttempt, state?.lastAttempt ?? 0)
        guard current < UInt64.max else { throw AtlasReadingDeskError.unavailable }
        lastIssuedAttempt = current + 1
        return lastIssuedAttempt
    }
    private func installState(_ accepted: AtlasDeskState, fromCheckpoint: Bool = false) {
        let version = AtlasDeskCheckpointRevision(accepted)
        let contents = Self.containsContents(accepted)
        if fromCheckpoint || (acceptedRevision == nil && !contents) { checkpointRevision = version }
        state = accepted; acceptedRevision = version; acceptedContents = contents
        hasUnverifiedChanges = pendingObservedReattachment != nil
        if let last = accepted.lastCaptureQueryAttempt { lastSearchAttempt = max(lastSearchAttempt, last) }
        if let last = accepted.lastPassageQueryAttempt { lastPassageSearchAttempt = max(lastPassageSearchAttempt, last) }
        passageSearchAuthorityVerified = accepted.lastPassageQueryAttempt != nil && passageSearchPage != nil
            && accepted.acceptedPassageQueryGeneration == passageSearchPage?.generation
        searchAuthorityVerified = accepted.lastCaptureQueryAttempt != nil && searchPage != nil
            && accepted.acceptedCaptureQueryGeneration == searchPage?.generation
        if let index = selectedSearchHit, let result = searchPage,
           let hit = result.hits.first(where: { $0.id == index }) {
            if let active = accepted.active, let source = result.source(for: hit), source.contains(active),
               active.location.selection == hit.original_range { }
            else { selectedSearchHit = nil }
        }
        if let kept = lastKeptObservedPassage, !accepted.observedPassages.contains(where: { $0.id == kept }) {
            lastKeptObservedPassage = nil
        }
        if recoveryEnabled, needsRecoveryCopy, recoveryAttemptedRevision != version {
            recoveryNotice = "Accepted changes are waiting for local recovery. Keep this window open until their save is confirmed."
        }
        scheduleRecoveryIfNeeded()
    }
    private func invalidateState() {
        state = nil; page = nil; hasUnverifiedChanges = true; searchAuthorityVerified = false
        passageSearchAuthorityVerified = false
    }
    private static func containsContents(_ state: AtlasDeskState) -> Bool {
        state.retainedSources > 0 || !state.panes.isEmpty || !state.bookmarks.isEmpty
            || !state.observedPassages.isEmpty || state.canBack || state.canForward
    }
    private func releaseSession() {
        page = nil; state = nil; session = nil; noteDrafts.removeAll()
        searchPage = nil; searchAuthorityVerified = false; selectedSearchHit = nil
        passageSearchPage = nil; passageSearchAuthorityVerified = false
    }
    private static func validPath(_ path: String) -> Bool {
        path.hasPrefix("/") && path.utf8.count <= 16_384 && !path.utf8.contains(0)
    }
    private static func offset(_ text: String) -> UInt64? {
        guard !text.isEmpty, text.utf8.count <= 20, text.utf8.allSatisfy({ (48...57).contains($0) }),
              let result = UInt64(text), result <= 4 * 1024 * 1024 else { return nil }
        return result
    }
}

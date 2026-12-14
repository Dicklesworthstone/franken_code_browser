import Foundation
import Observation

/// Bounded native ownership of independently forked or transferred readers. Source semantics,
/// byte admission and capture identity stay in the retained Rust reader. The
/// injected operations let lifecycle tests exercise this host without AppKit.
@Observable @MainActor final class AtlasPinnedReaders<Reader: AnyObject> {
    struct Entry: Identifiable {
        let id: UUID
        let label: String
        let reader: Reader
    }

    /// Publication can be revoked before a foreign fork returns. The attempt
    /// keeps its admission slot until that return, including across root changes.
    private final class Attempt {
        var canceled = false
    }

    // Leave room for the current reader, replacement proposals and foreign
    // operations that are still draining. Retained and observed readers keep
    // their separate registry admission; transferring a reader adds no handle.
    static var maximumPins: Int { 2 }
    private(set) var entries: [Entry] = []
    private(set) var selectedID: UUID?
    private(set) var busy = false
    private(set) var notice = ""
    @ObservationIgnored private var root: String?
    @ObservationIgnored private var accessIdentity: ObjectIdentifier?
    @ObservationIgnored private var attempt: Attempt?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private let canFork: @MainActor (Reader) -> Bool
    @ObservationIgnored private let fork: @MainActor (Reader) async throws -> Reader
    @ObservationIgnored private let retire: @MainActor (Reader) -> Void
    @ObservationIgnored private let failureMessage: @MainActor (Error) -> String

    init(canFork: @escaping @MainActor (Reader) -> Bool,
         fork: @escaping @MainActor (Reader) async throws -> Reader,
         retire: @escaping @MainActor (Reader) -> Void,
         failureMessage: @escaping @MainActor (Error) -> String = { _ in
             "The source could not be pinned. Existing readers are unchanged."
         }) {
        self.canFork = canFork
        self.fork = fork
        self.retire = retire
        self.failureMessage = failureMessage
    }
    deinit { task?.cancel() }

    var selected: Entry? { entries.first { $0.id == selectedID } }
    var canAdd: Bool { root != nil && !busy && entries.count < Self.maximumPins }
    func contains(_ reader: Reader) -> Bool { entries.contains { $0.reader === reader } }

    /// Re-enumerating one root does not replace pinned captures. A different
    /// native path is a different authority even if Swift considers the two
    /// Unicode strings canonically equivalent. Callers that supply a native
    /// grant identity also revoke pins when the grant changes at the same path.
    func bind(root next: String, accessIdentity nextAccess: ObjectIdentifier? = nil) {
        guard !next.isEmpty, next.utf8.count <= 16_384, !next.utf8.contains(0) else {
            closeAll()
            root = nil
            accessIdentity = nil
            return
        }
        if root?.utf8.elementsEqual(next.utf8) == true, accessIdentity == nextAccess { return }
        closeAll()
        root = next
        accessIdentity = nextAccess
    }

    func pin(_ reader: Reader, root expectedRoot: String, label: String) {
        guard root?.utf8.elementsEqual(expectedRoot.utf8) == true else { return }
        guard canAdd else {
            notice = busy ? "A source is already being pinned."
                : "Two sources are pinned. Close a pin before adding another."
            return
        }
        guard canFork(reader) else {
            notice = "Wait for the retained reader to finish, then pin its source."
            return
        }
        let request = Attempt()
        attempt = request
        busy = true
        notice = "Pinning the retained source…"
        let fork = fork, retire = retire
        task = Task { [weak self] in
            defer { self?.finish(request) }
            do {
                // Cancellation before the task enters must not allocate a
                // destination reader just to retire it on the next turn.
                try Task.checkCancellation()
                let child = try await fork(reader)
                guard let self, self.attempt === request, !request.canceled, !Task.isCancelled,
                      self.root?.utf8.elementsEqual(expectedRoot.utf8) == true,
                      self.entries.count < Self.maximumPins else {
                    retire(child)
                    return
                }
                let entry = Entry(id: UUID(), label: label, reader: child)
                self.entries.append(entry)
                self.selectedID = entry.id
                self.notice = "Pinned source stays available while you open other files."
            } catch {
                guard let self, self.attempt === request, !request.canceled, !Task.isCancelled else { return }
                self.notice = self.failureMessage(error)
            }
        }
    }

    /// Transfer an already accepted reader without a fork, source read or new
    /// handle. Failure leaves ownership with the caller. The caller withdraws
    /// its former presentation only after this synchronous admission succeeds.
    @discardableResult
    func adopt(_ reader: Reader, root expectedRoot: String, label: String) -> Bool {
        guard root?.utf8.elementsEqual(expectedRoot.utf8) == true,
              label.utf8.count <= 65_536, !contains(reader) else { return false }
        guard canAdd else {
            notice = busy ? "A source is already being pinned."
                : "Two sources are pinned. Close a pin before adding another."
            return false
        }
        guard canFork(reader) else {
            notice = "Wait for the reader operation and selection to finish, then pin this source."
            return false
        }
        let entry = Entry(id: UUID(), label: label, reader: reader)
        entries.append(entry)
        selectedID = entry.id
        notice = "Pinned the open reader with its accepted observations and reading position."
        return true
    }

    func select(_ id: UUID) {
        guard entries.contains(where: { $0.id == id }) else { return }
        selectedID = id
    }

    func close(_ id: UUID) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        let entry = entries.remove(at: index)
        if selectedID == id { selectedID = entries.last?.id }
        retire(entry.reader)
        notice = ""
    }

    func cancelPin() {
        guard let attempt, !attempt.canceled else { return }
        attempt.canceled = true
        task?.cancel()
        // An entered fork may ignore cancellation until its native request
        // drains. Keeping this slot prevents repeated cancel/rebind actions
        // from accumulating source captures, native grants and reader handles.
        notice = "Pinning canceled. Existing readers are unchanged."
    }

    private func finish(_ request: Attempt) {
        guard attempt === request else { return }
        attempt = nil
        task = nil
        busy = false
    }

    func closeAll() {
        cancelPin()
        let previous = entries
        entries = []
        selectedID = nil
        for entry in previous { retire(entry.reader) }
        notice = ""
    }
}

import Foundation
import Observation

/// A source locator is not an accepted capture. Restore opens and verifies each
/// candidate through the existing project reader, then transfers all candidates
/// in one synchronous publication. No pane is replaced by a partial restore.
@Observable @MainActor final class AtlasReaderArrangementRestoration<Capture: AnyObject> {
    struct Prepared {
        let arrangement: AtlasSavedReaderArrangement
        let current: Capture?
        let pins: [Capture]
    }
    private struct Scope: Equatable {
        let root: [UInt8]
        let access: ObjectIdentifier?
        init?(root: String, access: ObjectIdentifier?) {
            guard root.hasPrefix("/"), root.utf8.count <= 16_384, !root.utf8.contains(0) else { return nil }
            self.root = Array(root.utf8); self.access = access
        }
    }
    private final class Attempt { var canceled = false }
    private enum Failure: Error { case stale, aliasedCapture }

    private(set) var busy = false
    private(set) var canceling = false
    private(set) var notice = ""
    @ObservationIgnored private var scope: Scope?
    @ObservationIgnored private var attempt: Attempt?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private let retire: @MainActor (Capture) -> Void
    @ObservationIgnored private let failureMessage: @MainActor (Error) -> String

    init(retire: @escaping @MainActor (Capture) -> Void,
         failureMessage: @escaping @MainActor (Error) -> String) {
        self.retire = retire; self.failureMessage = failureMessage
    }
    deinit { task?.cancel() }

    func bind(root: String, accessIdentity: ObjectIdentifier?) {
        let next = Scope(root: root, access: accessIdentity)
        guard next != scope else { return }
        cancel()
        scope = next
        if !busy { notice = "" }
    }

    /// The currentness predicate includes the visible reader/navigation state,
    /// not just the root. A user action while I/O is suspended revokes delivery.
    /// Publication either takes every candidate or takes none and returns false.
    @discardableResult
    func restore(_ arrangement: AtlasSavedReaderArrangement, root: String, accessIdentity: ObjectIdentifier?,
        isCurrent: @escaping @MainActor () -> Bool,
        open: @escaping @MainActor (AtlasSavedReadingPlace) async throws -> Capture,
        publish: @escaping @MainActor (Prepared) -> Bool) -> Bool {
        guard !busy, let acceptedScope = scope,
              Scope(root: root, access: accessIdentity) == acceptedScope, isCurrent() else { return false }
        let request = Attempt(), retire = retire, failureMessage = failureMessage
        attempt = request; busy = true; canceling = false
        notice = "Verifying saved reader pages. The current arrangement stays available until every source is ready."
        task = Task { [weak self] in
            var candidates: [Capture] = []
            var transferred = false
            defer {
                if !transferred { for candidate in candidates { retire(candidate) } }
                self?.finish(request)
            }
            do {
                for place in arrangement.places {
                    try Task.checkCancellation()
                    guard self?.accepts(request, scope: acceptedScope) == true, isCurrent() else { throw Failure.stale }
                    let candidate = try await open(place)
                    // One owner cannot occupy two restored slots. Keep each
                    // admitted owner exactly once even after a broken provider.
                    guard !candidates.contains(where: { $0 === candidate }) else { throw Failure.aliasedCapture }
                    candidates.append(candidate)
                    try Task.checkCancellation()
                    guard self?.accepts(request, scope: acceptedScope) == true, isCurrent() else { throw Failure.stale }
                }
                let firstPin = arrangement.current == nil ? 0 : 1
                let prepared = Prepared(arrangement: arrangement,
                    current: arrangement.current == nil ? nil : candidates.first,
                    pins: Array(candidates.dropFirst(firstPin)))
                guard self?.accepts(request, scope: acceptedScope) == true, isCurrent(), publish(prepared) else {
                    throw Failure.stale
                }
                transferred = true
                self?.notice = "Restored \(arrangement.count) verified source pages and their pinned arrangement."
            } catch {
                guard let self, self.attempt === request else { return }
                if request.canceled || error is CancellationError {
                    self.notice = "Reader restoration canceled. The current readers and saved arrangement are unchanged."
                } else if let failure = error as? Failure {
                    switch failure {
                    case .stale:
                        self.notice = "The project or reading position changed during restoration. The newer readers and saved arrangement are unchanged."
                    case .aliasedCapture:
                        self.notice = "A restored source did not provide an independent reader. The current readers and saved arrangement are unchanged."
                    }
                } else {
                    self.notice = "The saved arrangement could not be restored. The current readers and saved arrangement are unchanged. "
                        + failureMessage(error)
                }
            }
        }
        return true
    }

    func cancel() {
        guard let attempt, !attempt.canceled else { return }
        attempt.canceled = true; canceling = true; task?.cancel()
        // Cancellation revokes publication immediately. An entered source open
        // retains the single attempt slot until its terminal result is retired.
        notice = "Canceling reader restoration; waiting for the current source read to finish."
    }
    func close() {
        cancel(); scope = nil
        if !busy { notice = "" }
    }

    private func accepts(_ request: Attempt, scope expected: Scope) -> Bool {
        attempt === request && !request.canceled && scope == expected
    }
    private func finish(_ request: Attempt) {
        guard attempt === request else { return }
        attempt = nil; task = nil; busy = false; canceling = false
    }
}

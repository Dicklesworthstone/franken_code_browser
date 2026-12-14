import Foundation
import Observation

extension AtlasObservedReaderComparisonInput {
    @MainActor init?(before: AtlasObservedReaderModel, after: AtlasObservedReaderModel, selections: Bool) {
        guard before !== after, let domain = before.retentionDomain, domain == after.retentionDomain,
              let old = before.comparisonSource(selection: selections),
              let new = after.comparisonSource(selection: selections) else { return nil }
        guard let value = try? Self(domain: domain, before: old, after: new) else { return nil }
        self = value
    }
}

/// One frozen pair, one accepted report, and one pending operation. Closing or
/// navigating either source cannot erase an accepted report or retarget copied
/// bytes. Refine attempts the same original observations and explicitly refuses
/// unavailable history; it never opens a path or observes another range.
@Observable @MainActor final class AtlasObservedReaderComparisonModel {
    struct Display: Sendable {
        let before, after: AtlasObservedReaderComparedPassage
    }
    let input: AtlasObservedReaderComparisonInput
    private(set) var report: AtlasObservedReaderComparisonReport?
    private(set) var display: Display?
    private(set) var selectedSpanID: UInt64?
    private(set) var busy = false
    private(set) var canceling = false
    private(set) var preparing = false
    private(set) var notice = ""
    var showsEqual = false

    @ObservationIgnored private let before: AtlasObservedReaderModel
    @ObservationIgnored private let after: AtlasObservedReaderModel
    @ObservationIgnored private let displayIO = AtlasProjectIO()
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var operation: UUID?
    @ObservationIgnored private var displayTask: Task<Void, Never>?
    @ObservationIgnored private var displayOperation = UUID()

    init(input: AtlasObservedReaderComparisonInput, before: AtlasObservedReaderModel,
         after: AtlasObservedReaderModel) {
        self.input = input; self.before = before; self.after = after
    }
    deinit { task?.cancel(); displayTask?.cancel() }

    var canCompare: Bool {
        !busy && !preparing && before.canCompareFrozen(input.before, domain: input.domain)
            && after.canCompareFrozen(input.after, domain: input.domain)
    }
    var canRefine: Bool {
        canCompare && report.map { $0.quality != "exact" && $0.limits != .detailed } == true
    }
    var selectedSpan: AtlasObservedReaderComparisonReport.Span? {
        guard let selectedSpanID else { return nil }
        return report?.spans.first { $0.id == selectedSpanID }
    }
    var changePosition: String {
        guard let report else { return "" }
        guard let selectedSpanID else { return "\(report.changes.count) changed or unresolved ranges" }
        guard let index = report.changes.firstIndex(where: { $0.id == selectedSpanID }) else { return "Equal range selected" }
        return "Change \(index + 1) of \(report.changes.count)"
    }

    func compare(refine: Bool = false) {
        guard !busy, !preparing else { return }
        guard canCompare else {
            notice = "The original observations are unavailable for another comparison. Any accepted result and its frozen bytes remain readable."
            return
        }
        if refine { guard canRefine else { return } }
        let ticket = UUID(), limits: AtlasObservedReaderComparisonLimits = refine ? .detailed : .init()
        let before = self.before, after = self.after, input = self.input
        operation = ticket; busy = true; canceling = false
        notice = refine ? "Refining the same retained passages…" : "Comparing the retained passages…"
        task = Task { [weak self] in
            defer {
                if let self, self.operation == ticket {
                    self.busy = false; self.canceling = false; self.operation = nil; self.task = nil
                }
            }
            do {
                let result = try await before.compareObservedPassages(input, with: after, limits: limits)
                guard let self, self.operation == ticket, !Task.isCancelled, !self.canceling else { return }
                self.report = result
                self.display = .init(before: result.before, after: result.after)
                self.selectedSpanID = nil
                self.notice = result.summary
            } catch {
                guard let self, self.operation == ticket, !self.canceling else { return }
                self.notice = Self.failure(error)
            }
        }
    }

    func showPassages() {
        guard !busy, !preparing, let report else { return }
        display = .init(before: report.before, after: report.after)
        selectedSpanID = nil
        notice = report.summary
    }

    /// Build both exact span presentations on a bounded worker. No reader
    /// navigation is involved, including for spans which split a text scalar.
    func select(_ spanID: UInt64) {
        guard !busy, !preparing, let report,
              let span = report.spans.first(where: { $0.id == spanID }) else { return }
        let ticket = UUID(), cancellation = AtlasSearchCancellation()
        displayOperation = ticket; preparing = true
        displayTask = Task { [weak self, displayIO] in
            defer {
                if let self, self.displayOperation == ticket {
                    self.preparing = false; self.displayTask = nil
                }
            }
            do {
                let result = try await displayIO.perform(cancellation: cancellation) {
                    try Display(before: report.before.portion(span.before), after: report.after.portion(span.after))
                }
                guard let self, self.displayOperation == ticket, !Task.isCancelled,
                      self.report?.generation == report.generation else { return }
                self.display = result; self.selectedSpanID = span.id
                self.notice = self.changePosition + " · " + span.label
            } catch {
                guard let self, self.displayOperation == ticket, !Task.isCancelled else { return }
                self.notice = "The selected range could not be prepared. The accepted comparison remains readable."
            }
        }
    }

    private func adjacentChange(backwards: Bool) -> AtlasObservedReaderComparisonReport.Span? {
        guard let report else { return nil }
        guard let selectedSpanID else { return backwards ? report.changes.last : report.changes.first }
        return backwards ? report.changes.last(where: { $0.id < selectedSpanID })
            : report.changes.first(where: { $0.id > selectedSpanID })
    }
    func canMoveChange(backwards: Bool) -> Bool { !busy && !preparing && adjacentChange(backwards: backwards) != nil }
    func moveChange(backwards: Bool) {
        guard let next = adjacentChange(backwards: backwards) else { return }
        select(next.id)
    }

    func cancel() {
        if busy, !canceling {
            canceling = true; task?.cancel()
            notice = "Comparison canceled. Any accepted result remains readable while pending work drains."
        }
        if preparing {
            displayTask?.cancel(); displayIO.cancel()
        }
    }

    func close() { cancel() }

    private static func failure(_ error: Error) -> String {
        if error is CancellationError { return "Comparison canceled. Any accepted result and its frozen bytes remain readable." }
        if let observed = error as? AtlasObservedReaderError {
            switch observed {
            case .engine(let code):
                return "The retained observations could not be compared (\(code)). Any accepted comparison remains readable; no replacement observation was requested."
            case .invalidResponse:
                return "The comparison response could not be verified. Any accepted comparison and its frozen bytes remain readable."
            case .canceled:
                return "Comparison canceled. Any accepted result and its frozen bytes remain readable."
            case .invalidInput, .unavailable:
                return "The original observations are unavailable for comparison. Any accepted result remains readable."
            }
        }
        return "The retained passages could not be compared. Any accepted comparison and its frozen bytes remain readable."
    }
}

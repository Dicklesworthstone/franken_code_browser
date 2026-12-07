import Foundation
import Observation

/// One explicit current-file observation beside an independently retained old
/// capture. Cancellation keeps the preparation slot until native work drains;
/// repeated cancel/retry cannot accumulate hidden readers or access grants.
@Observable @MainActor final class AtlasReaderCurrentComparisonModel {
    @MainActor struct Pair: Identifiable {
        let id = UUID()
        let before: AtlasPagedReaderModel
        let after: AtlasPagedReaderModel
        let input: AtlasReaderComparisonInput?
        func close() { before.close(); after.close() }
    }
    private(set) var pair: Pair?
    private(set) var scope: AtlasReaderCurrentComparisonScope = .wholeFile
    private(set) var busy = false
    private(set) var canceling = false
    private(set) var notice = ""
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var operation: UUID?

    deinit { task?.cancel() }

    func prepare(from source: AtlasPagedReaderModel, scope: AtlasReaderCurrentComparisonScope = .wholeFile) {
        guard !busy, pair == nil else { return }
        self.scope = scope
        guard scope.isAvailable(from: source) else {
            notice = scope == .wholeFile
                ? "This source has no current-file comparison available. Both captures must fit within 4 MiB."
                : "This source has no current-page comparison available. It needs an authorized current file and bounded passage comparison; each complete capture must fit within 32 MiB."
            return
        }
        let ticket = UUID()
        operation = ticket
        busy = true; canceling = false
        notice = "Keeping the retained source and capturing the current file…"
        task = Task { [weak self] in
            defer {
                if let self, self.operation == ticket {
                    self.busy = false; self.canceling = false
                    self.task = nil; self.operation = nil
                }
            }
            do {
                let captured = try await source.captureCurrentComparison(scope: scope)
                guard let self, self.operation == ticket, !Task.isCancelled else {
                    captured.before.close(); captured.after.close()
                    return
                }
                self.pair = Pair(before: captured.before, after: captured.after, input: captured.input)
                self.notice = "The two captured sources are ready. The original reader is unchanged."
            } catch {
                guard let self, self.operation == ticket, !self.canceling else { return }
                self.notice = "Current-file comparison could not be opened. The original reader is unchanged. "
                    + ((error as? AtlasReaderError)?.message ?? AtlasReaderError.unavailable.message)
            }
        }
    }

    func cancel() {
        guard busy, !canceling else { return }
        canceling = true
        task?.cancel()
        notice = "Current-file comparison canceled. The original reader is unchanged; pending work is draining."
    }

    func close() {
        cancel()
        pair?.close(); pair = nil
        if !busy { notice = "" }
    }
}

extension AtlasReaderComparisonInput {
    /// Freeze the complete selected byte intervals at invocation, including
    /// off-page endpoints and explicit empty ranges. Delayed sheet creation
    /// and subsequent edits to either selection cannot retarget this input.
    @MainActor init?(selectionsIn before: AtlasPagedReaderModel, and after: AtlasPagedReaderModel) {
        guard before !== after, before.canCompareRanges, after.canCompareRanges,
              let domain = before.retainedRegistryDomain, domain == after.retainedRegistryDomain,
              let old = before.page?.identity, let new = after.page?.identity,
              let first = before.selectedOriginalRange, let second = after.selectedOriginalRange else { return nil }
        let ranges = AtlasReaderComparisonRanges(before: .init(start: first.start, end: first.end),
            after: .init(start: second.start, end: second.end))
        guard ranges.isValid(before: old, after: new) else { return nil }
        self.init(before: old, after: new, ranges: ranges)
    }
}

/// One explicit comparison request and one accepted bounded report. The two
/// readers remain independently owned by their pin host; no source or search
/// state is swapped when a comparison fails, is canceled, or exceeds its budget.
@Observable @MainActor final class AtlasReaderComparisonModel {
    private(set) var report: AtlasReaderComparisonReport?
    private(set) var busy = false
    private(set) var notice = ""
    private(set) var selectedSpanID: UInt64?
    var showsEqual = false
    private struct Previous {
        let report: AtlasReaderComparisonReport
        let selectedSpanID: UInt64?
        let showsEqual: Bool
    }
    private enum Publication {
        case replace, retry
        case inspect(Previous)
    }
    private var previousReports: [Previous] = []
    var canReturnToComparison: Bool { !busy && !previousReports.isEmpty }
    private static let detailedLimits = AtlasReaderComparisonLimits(editDistance: 512, work: 64 * 1024 * 1024)
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var operation = UUID()
    @ObservationIgnored private var sources: (AtlasReaderIdentity, AtlasReaderIdentity)?
    @ObservationIgnored private var pendingNavigation: (
        before: AtlasPagedReaderModel, after: AtlasPagedReaderModel,
        beforeTarget: AtlasReaderComparisonNavigation, afterTarget: AtlasReaderComparisonNavigation)?

    deinit { task?.cancel() }

    func compare(before: AtlasPagedReaderModel, after: AtlasPagedReaderModel, refine: Bool = false) {
        if refine {
            guard canRefine(before: before, after: after), let report else { return }
            let input = report.ranges.map { AtlasReaderComparisonInput(
                before: report.before, after: report.after, ranges: $0) }
            start(before: before, after: after, input: input,
                limits: Self.detailedLimits, publication: .retry)
        } else { start(before: before, after: after, input: nil, limits: .init()) }
    }

    func compareVisiblePages(before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) {
        guard before.canCompareRanges, after.canCompareRanges, let old = before.page, let new = after.page else {
            notice = "Wait for both retained pages to finish before comparing passages."
            return
        }
        comparePassages(.init(before: old, after: new), before: before, after: after)
    }

    func comparePassages(_ input: AtlasReaderComparisonInput,
                         before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) {
        start(before: before, after: after, input: input, limits: .init())
    }

    func canRefine(before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) -> Bool {
        guard !busy, let report, report.matches(before: before.page?.identity, after: after.page?.identity) else { return false }
        return report.ranges == nil ? before.canCompare && after.canCompare
            : before.canCompareRanges && after.canCompareRanges
    }

    private func spanInput(_ spanID: UInt64, generation: UInt64, portion: AtlasReaderComparisonReport.SpanPortion,
                           before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) -> AtlasReaderComparisonInput? {
        guard !busy, previousReports.count < 8, before !== after, before.canCompareRanges, after.canCompareRanges,
              let domain = before.retainedRegistryDomain, domain == after.retainedRegistryDomain,
              let report, report.generation == generation, report.matches(before: before.page?.identity, after: after.page?.identity),
              report.beforeSHA256 == before.retainedCaptureSHA256, report.afterSHA256 == after.retainedCaptureSHA256,
              spanID < UInt64(report.spans.count),
              let ranges = report.spans[Int(spanID)].refinementRanges(portion),
              ranges.isValid(before: report.before, after: report.after) else { return nil }
        let current = report.ranges ?? .init(before: .init(start: 0, end: report.before.capturedBytes),
            after: .init(start: 0, end: report.after.capturedBytes))
        guard ranges != current || report.limits != Self.detailedLimits else { return nil }
        return .init(before: report.before, after: report.after, ranges: ranges)
    }

    func canInspect(_ spanID: UInt64, generation: UInt64, portion: AtlasReaderComparisonReport.SpanPortion,
                    before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) -> Bool {
        spanInput(spanID, generation: generation, portion: portion, before: before, after: after) != nil
    }

    func inspect(_ spanID: UInt64, generation: UInt64, portion: AtlasReaderComparisonReport.SpanPortion,
                 before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) {
        guard let report, let input = spanInput(spanID, generation: generation, portion: portion,
                before: before, after: after) else { return }
        let parent = Previous(report: report, selectedSpanID: selectedSpanID, showsEqual: showsEqual)
        start(before: before, after: after, input: input, limits: Self.detailedLimits, publication: .inspect(parent))
    }

    func returnToComparison(before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) {
        guard canReturnToComparison, let parent = previousReports.last,
              parent.report.matches(before: before.page?.identity, after: after.page?.identity),
              parent.report.beforeSHA256 == before.retainedCaptureSHA256,
              parent.report.afterSHA256 == after.retainedCaptureSHA256 else { return }
        previousReports.removeLast()
        report = parent.report; showsEqual = parent.showsEqual
        // Keep the parent's pair highlight only if both readers still show it.
        // Returning from a detail never moves an independently navigated reader.
        selectedSpanID = parent.selectedSpanID.flatMap { id -> UInt64? in
            guard id < UInt64(parent.report.spans.count) else { return nil }
            let span = parent.report.spans[Int(id)]
            return before.currentComparisonSelection?.range == span.before
                && after.currentComparisonSelection?.range == span.after ? id : nil
        }
        notice = parent.report.summary
    }

    private func start(before: AtlasPagedReaderModel, after: AtlasPagedReaderModel,
                       input: AtlasReaderComparisonInput?, limits: AtlasReaderComparisonLimits,
                       publication: Publication = .replace) {
        guard !busy, before !== after,
              (input == nil ? before.canCompare && after.canCompare : before.canCompareRanges && after.canCompareRanges),
              let beforeIdentity = before.page?.identity, let afterIdentity = after.page?.identity else {
            notice = "Wait for both retained readers to finish before comparing."
            return
        }
        if let input {
            guard input.matches(before: beforeIdentity, after: afterIdentity),
                  input.ranges.isValid(before: beforeIdentity, after: afterIdentity) else {
                notice = "The selected passages no longer match the retained sources."
                return
            }
        }
        task?.cancel()
        let ticket = UUID()
        operation = ticket
        sources = (beforeIdentity, afterIdentity)
        busy = true
        notice = input == nil ? "Comparing the two retained captures…" : "Comparing the selected retained passages…"
        task = Task { [weak self] in
            do {
                let result = try await before.compare(with: after, limits: limits, ranges: input?.ranges)
                guard let self, self.operation == ticket, !Task.isCancelled else { return }
                guard result.matches(before: before.page?.identity, after: after.page?.identity) else {
                    throw AtlasReaderError.canceled
                }
                switch publication {
                case .replace: self.previousReports.removeAll()
                case .retry: break
                case .inspect(let parent):
                    guard self.report?.generation == parent.report.generation,
                          result.beforeSHA256 == parent.report.beforeSHA256,
                          result.afterSHA256 == parent.report.afterSHA256 else { throw AtlasReaderError.invalidResponse }
                    self.previousReports.append(parent)
                }
                self.report = result
                self.selectedSpanID = nil
                self.busy = false
                self.task = nil
                self.notice = result.summary
            } catch {
                guard let self, self.operation == ticket, !Task.isCancelled else { return }
                self.busy = false
                self.task = nil
                self.notice = (error as? AtlasReaderError)?.message ?? "The retained captures could not be compared."
            }
        }
    }

    var selectedSpan: AtlasReaderComparisonReport.Span? {
        guard let selectedSpanID else { return nil }
        return report?.spans.first { $0.id == selectedSpanID }
    }

    var changePosition: String {
        guard let report else { return "" }
        let changes = report.changes
        guard let selectedSpanID else { return "\(changes.count) changed or unresolved ranges" }
        guard let index = changes.firstIndex(where: { $0.id == selectedSpanID }) else { return "Equal range selected" }
        return "Change \(index + 1) of \(changes.count)"
    }

    func canMoveChange(backwards: Bool) -> Bool { !busy && adjacentChange(backwards: backwards) != nil }

    private func adjacentChange(backwards: Bool) -> AtlasReaderComparisonReport.Span? {
        guard let report else { return nil }
        guard let selectedSpanID else { return backwards ? report.changes.last : report.changes.first }
        return backwards ? report.changes.last(where: { $0.id < selectedSpanID })
            : report.changes.first(where: { $0.id > selectedSpanID })
    }

    func moveChange(backwards: Bool, before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) {
        guard let span = adjacentChange(backwards: backwards) else { return }
        open(spanID: span.id, before: before, after: after)
    }

    /// Stage both bounded windows before changing either reader. Failure or
    /// cancellation preserves the accepted pages, selection and change ordinal.
    func open(spanID: UInt64, before: AtlasPagedReaderModel, after: AtlasPagedReaderModel) {
        guard !busy, let report, report.matches(before: before.page?.identity, after: after.page?.identity),
              let span = report.spans.first(where: { $0.id == spanID }), before !== after else { return }
        let beforeTarget: AtlasReaderComparisonNavigation
        do { beforeTarget = try before.beginComparedRange(span.before, identity: report.before) }
        catch { notice = "Wait for both retained readers to finish before opening a change."; return }
        let afterTarget: AtlasReaderComparisonNavigation
        do { afterTarget = try after.beginComparedRange(span.after, identity: report.after) }
        catch {
            before.cancelComparedRange(beforeTarget)
            notice = "Wait for both retained readers to finish before opening a change."
            return
        }
        let ticket = UUID()
        operation = ticket
        busy = true
        pendingNavigation = (before, after, beforeTarget, afterTarget)
        notice = "Opening both sides of \(span.label.lowercased())…"
        task = Task { [weak self] in
            do {
                let old = try await before.prepareComparedRange(beforeTarget)
                let new = try await after.prepareComparedRange(afterTarget)
                guard let self, self.operation == ticket, !Task.isCancelled,
                      self.report?.generation == report.generation,
                      report.matches(before: before.page?.identity, after: after.page?.identity),
                      before.canCommitComparedRange(old), after.canCommitComparedRange(new) else {
                    throw AtlasReaderError.canceled
                }
                // Validation and both installations run without an await.
                guard before.commitComparedRange(old), after.commitComparedRange(new) else {
                    throw AtlasReaderError.canceled
                }
                self.selectedSpanID = span.id
                self.pendingNavigation = nil
                self.busy = false
                self.task = nil
                self.notice = self.changePosition + " · " + span.label
            } catch {
                before.cancelComparedRange(beforeTarget)
                after.cancelComparedRange(afterTarget)
                guard let self, self.operation == ticket, !Task.isCancelled else { return }
                self.pendingNavigation = nil
                self.busy = false
                self.task = nil
                self.notice = "The change was not opened. "
                    + ((error as? AtlasReaderError)?.message ?? "Both retained readers remain available.")
            }
        }
    }

    func validate(before: AtlasReaderIdentity?, after: AtlasReaderIdentity?) {
        guard let sources else { return }
        guard before.map({ sources.0.matches($0) }) == true,
              after.map({ sources.1.matches($0) }) == true else {
            cancel()
            report = nil
            selectedSpanID = nil
            self.sources = nil
            previousReports.removeAll()
            notice = "A retained source changed or closed. Compare the current retained captures to continue."
            return
        }
    }

    func cancel() {
        operation = UUID()
        task?.cancel()
        task = nil
        if let pending = pendingNavigation {
            pending.before.cancelComparedRange(pending.beforeTarget)
            pending.after.cancelComparedRange(pending.afterTarget)
        }
        pendingNavigation = nil
        busy = false
        notice = "Comparison canceled. The retained readers remain available."
    }

    func close() {
        cancel()
        report = nil
        selectedSpanID = nil
        sources = nil
        previousReports.removeAll()
        notice = ""
    }
}

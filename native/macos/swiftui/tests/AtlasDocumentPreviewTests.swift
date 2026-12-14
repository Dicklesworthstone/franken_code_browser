// Presentation tests use the actual preview model and production value types.
// The injected coordinator operation returns typed fixtures, never fake proof
// of Markdown parsing, Swift-to-Rust ABI execution, or native presentation.
import Foundation

@MainActor private final class Fixture {
    var requests: [AtlasReaderDocumentRequest] = []
    var cancels = 0
    var revocations = 0
    var held = false
    var holdDisplay = false
    var holdFindWindow = false
    var findTotal: UInt64 = 130
    var findStartLine: UInt64 = 17
    var findOffsets: [UInt64]?
    var rowText: [UInt64: String] = [:]
    var renderedBytes: UInt64 = 16384
    var totalHeadings: UInt64 = 130
    var exactSourceRows = false
    var sourceMatchesTarget = false
    var externalDestination = "https://example.invalid/docs?q=a%20b#section"
    var failure: AtlasReaderError?
    var pending: [(CheckedContinuation<AtlasReaderDocumentResult, Error>, AtlasReaderDocumentResult)] = []
    var generation: UInt64 = 0
    var identity = Fixture.identity()
    var inventory: AtlasReaderDocumentInventory?
    var displayInventory: AtlasDocumentDisplayInventory?
    var totalDisplayItems: UInt64 = 385
    var providesPreviousDisplayCursor = false
    var qualifiedDisplaySources = true
    var unmappedDisplayItems: Set<UInt64> = []
    var totalLines: UInt64 = 1024
    var unmappedRows: Set<UInt64> = []
    var lastSourceAnchor: UInt64? {
        guard let request = requests.last, case .fromSource(let offset) = request else { return nil }
        return offset
    }

    static func identity(owner: UInt64 = 1, revision: UInt64 = 1,
                         bytes: UInt64 = 64000, encoding: String = "utf8", path: String = "/repo/readme.md") -> AtlasReaderIdentity {
        .init(owner: owner, file: 1, revision: revision, capturedBytes: bytes,
              pathBytes: Array(path.utf8), encoding: encoding, displayPath: path)
    }
    func model(supported: Bool = true, richSupported: Bool = false, findSupported: Bool = true) -> AtlasDocumentPreviewModel {
        AtlasDocumentPreviewModel(supported: supported, richSupported: richSupported, findSupported: findSupported, execute: { try await self.execute($0) },
            cancel: { self.cancels += 1 }, revoke: { self.revocations += 1 })
    }
    func execute(_ request: AtlasReaderDocumentRequest) async throws -> AtlasReaderDocumentResult {
        requests.append(request)
        if let failure { self.failure = nil; throw failure }
        let value = try response(request)
        let displayRequest: Bool
        switch request {
        case .prepareDisplay, .displayPage, .displayFromSource: displayRequest = true
        default: displayRequest = false
        }
        let findWindow: Bool
        if case .findMatch = request { findWindow = true } else { findWindow = false }
        if held || (holdDisplay && displayRequest) || (holdFindWindow && findWindow) {
            return try await withCheckedThrowingContinuation { pending.append(($0, value)) }
        }
        return value
    }
    func release(_ index: Int = 0, replacement: AtlasReaderDocumentResult? = nil) {
        let (continuation, value) = pending.remove(at: index)
        continuation.resume(returning: replacement ?? value)
    }
    func reject(_ error: AtlasReaderError, at index: Int = 0) {
        let (continuation, _) = pending.remove(at: index)
        continuation.resume(throwing: error)
    }
    func response(_ request: AtlasReaderDocumentRequest) throws -> AtlasReaderDocumentResult {
        if case .prepare(let width) = request {
            generation += 1
            displayInventory = nil
            inventory = .init(identity: identity, generation: generation, width: width,
                totalLines: totalLines, totalHeadings: totalHeadings, renderedBytes: renderedBytes, sourceBase: identity.encoding == "utf8" ? 3 : 2)
            return .prepared(page(first: 0), headings(first: 0))
        }
        switch request {
        case .window(let first): return .page(page(first: first))
        case .find(let needle, let first): return .matches(matches(needle: needle, first: first))
        case .findMatch(let target): return .page(page(first: target.match.firstLine))
        case .headings(let first): return .headings(headings(first: first))
        case .heading(let target): return .page(page(first: target.heading.renderedOffset / 16))
        case .fromSource(let offset):
            if exactSourceRows {
                return .page(page(first: offset == identity.capturedBytes ? totalLines : min(totalLines, (max(3, offset) - 3) / 8)))
            }
            return .page(page(first: offset == identity.capturedBytes ? totalLines : (offset == 3 ? 0 : 128)))
        case .source(let target):
            let original = sourceMatchesTarget ? target.line.enclosingOriginal! : .init(start: 3, end: 7)
            return .source(.init(target: target, visible: .init(start: original.start, end: original.end + 1), text: "# hi\n",
                originalHex: "232068690a", enclosingOriginal: original,
                selectionUTF8: .init(start: 0, end: 4), selectedHex: "23206869"))
        case .copy(let target, let mode):
            let value: String = switch mode {
            case .renderedText: target.line.text
            case .enclosingMarkdown: "23206869"
            case .enclosingMarkdownText: "# hi"
            }
            return .copy(.init(target: target, enclosingOriginal: target.line.enclosingOriginal!,
                mode: mode, value: value))
        case .prepareLinks: return .links(links(first: 0))
        case .links(let first): return .links(links(first: first))
        case .link(let target):
            return .link(.init(target: target, page: target.link.kind.navigatesWithinCapture
                ? page(first: target.link.kind == .start ? 0 : 256) : nil))
        case .prepareDisplay(let width):
            guard let inventory else { throw AtlasReaderError.invalidInput }
            displayInventory = .init(document: inventory, width: width,
                bounds: .init(x: 0, y: 0, width: Double(width), height: Double(totalDisplayItems) * 20),
                totalItems: totalDisplayItems, unresolvedImages: (totalDisplayItems + 1) / 2,
                qualifiedSources: qualifiedDisplaySources, fonts: [])
            return .display(display(first: 0), fonts: [])
        case .displayPage(let first): return .display(display(first: first), fonts: nil)
        case .displayFromSource(let offset):
            let first = offset == identity.capturedBytes ? totalDisplayItems : min(totalDisplayItems, (max(3, offset) - 3) / 16)
            return .display(display(first: first), fonts: nil)
        case .displayCopy(let target, let mode):
            guard mode == .renderedText else { throw AtlasReaderError.invalidInput }
            return .displayCopy(.init(target: target, mode: mode, value: target.selectedText))
        case .prepare: throw AtlasReaderError.invalidInput
        }
    }
    /// Typed lifecycle fixtures contain only images/vectors and zero font
    /// resources. They exercise publication and source anchors without claiming
    /// to supply native fonts, shaped text, parser output or rendering proof.
    func display(first: UInt64) -> AtlasDocumentDisplayPage {
        let inventory = displayInventory!, end = min(totalDisplayItems, first + AtlasDocumentDisplayLimits.pageItems)
        let items = (first..<end).map { index -> AtlasDocumentDisplayItem in
            let original = unmappedDisplayItems.contains(index) ? nil : AtlasDocumentByteRange(start: 3 + index * 16, end: 7 + index * 16)
            let content: AtlasDocumentDisplayItem.Content = index.isMultiple(of: 2)
                ? .image(alt: "Retained image \(index)") : .vector(shape: "horizontal-rule", role: "rule", stroke: 1)
            return .init(id: index, bounds: .init(x: 0, y: Double(index) * 20, width: 120, height: 18),
                original: original, content: content)
        }
        let previous = providesPreviousDisplayCursor && first > 0
            ? first - min(first, AtlasDocumentDisplayLimits.pageItems) : nil
        return .init(id: UUID(), inventory: inventory, first: first, items: items,
            next: end < totalDisplayItems ? end : nil, previous: previous)
    }
    func matches(needle: String, first: UInt64) -> AtlasReaderDocumentMatches {
        let inventory = inventory!, total = findOffsets.map { UInt64($0.count) } ?? findTotal
        let end = min(first + AtlasReaderDocumentLimits.findMatches, total)
        let rows = (first..<end).map { index in
            let offset = findOffsets?[Int(index)] ?? (totalLines == 0 ? index : index * 2)
            return AtlasReaderDocumentMatch(id: index + 1,
                rendered: .init(start: offset, end: offset + UInt64(needle.utf8.count)),
                firstLine: totalLines == 0 ? 0 : min(totalLines - 1, findStartLine + index))
        }
        return .init(id: UUID(), inventory: inventory, needle: needle, first: first,
            rows: rows, total: total, next: end < total ? end : nil)
    }
    func links(first: UInt64) -> AtlasReaderDocumentLinks {
        let inventory = inventory!, total: UInt64 = 130, end = min(total, first + 64)
        let rows = (first..<end).map { index -> AtlasReaderDocumentLink in
            let kind: AtlasReaderDocumentLinkKind
            switch index {
            case 1: kind = .start
            case 2: kind = .local
            case 3: kind = .external
            case 4: kind = .unsupported
            default: kind = .heading
            }
            let destination: String
            switch kind {
            case .heading: destination = "#heading"
            case .start: destination = "#"
            case .local: destination = "guide.md#setup"
            case .external: destination = externalDestination
            case .unsupported: destination = "javascript:alert(1)"
            }
            return .init(id: index + 1, blockIndex: 0, evidence: .init(start: 0, end: identity.capturedBytes),
                destination: destination, display: destination, kind: kind, fragment: kind == .heading ? "heading" : nil)
        }
        return .init(id: UUID(), inventory: inventory, first: first, rows: rows, next: end < total ? end : nil,
            total: total, seen: total, diagnostics: 0, truncated: false, complete: true)
    }
    func page(first: UInt64) -> AtlasReaderDocumentPage {
        let inventory = inventory!
        let end = min(inventory.totalLines, first + 64)
        var lines: [AtlasReaderDocumentLine] = []
        for row in first..<end {
            let rendered = AtlasDocumentByteRange(start: row * 16, end: row * 16 + 15)
            let original = AtlasDocumentByteRange(start: 3 + row * 8, end: 7 + row * 8)
            lines.append(AtlasReaderDocumentLine(id: row, text: rowText[row] ?? "Row \(row)",
                rendered: rendered, enclosingOriginal: unmappedRows.contains(row) ? nil : original))
        }
        return .init(id: UUID(), inventory: inventory, first: first, lines: lines,
            next: end < inventory.totalLines ? end : nil, wholeDocumentVisible: first == 0 && end == inventory.totalLines)
    }
    func headings(first: UInt64) -> AtlasReaderDocumentHeadings {
        let inventory = inventory!, end = min(inventory.totalHeadings, first + 64)
        let rows = (first..<end).map { row in
            AtlasReaderDocumentHeading(slug: "section-\(row)", title: "Heading \(row)",
                renderedOffset: row * 16, original: .init(start: 3 + row * 8, end: 7 + row * 8))
        }
        return .init(id: UUID(), inventory: inventory, first: first, rows: rows,
            next: end < inventory.totalHeadings ? end : nil)
    }
}

@main private enum AtlasDocumentPreviewTests {
    @MainActor private static var checks = 0
    @MainActor private static func check(_ value: @autoclosure () -> Bool, _ message: String) {
        precondition(value(), message)
        checks += 1
    }
    @MainActor private static func wait(_ condition: () -> Bool) async {
        for _ in 0..<1000 {
            if condition() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure("Timed out waiting for model operation")
    }
    @MainActor private static func settle() async {
        for _ in 0..<10 { await Task.yield() }
        try? await Task.sleep(nanoseconds: 2_000_000)
    }
    @MainActor private static func ready(_ fixture: Fixture, _ model: AtlasDocumentPreviewModel) async {
        model.bind(identity: fixture.identity, sourceOffset: 0)
        model.prepare()
        await wait { !model.busy }
        check(model.authorized && model.page != nil, "Preparation publishes the retained document")
    }

    @MainActor static func main() async throws {
        do {
            let f = Fixture(), m = f.model()
            check(f.requests.isEmpty && !m.canPrepare, "Construction is inert without a capture")
            m.bind(identity: f.identity, sourceOffset: 0)
            check(f.requests.isEmpty && m.canPrepare, "Binding source does not parse it")
            m.widthInput = "03"; m.prepare()
            check(f.requests.isEmpty && !m.busy, "Noncanonical width is refused before execution")
            m.widthInput = "513"; m.prepare()
            check(f.requests.isEmpty && !m.busy, "Width cap is enforced")
            m.widthInput = "96"; await ready(f, m)
            check(m.page?.lines.count == 64 && m.headings?.rows.count == 64, "Only bounded flow/heading pages retained")
            check(m.coverage.contains("not native shaped") && m.coverage.contains("enclosing Markdown"), "Coverage states actual representation")
            let target = m.page!.target(at: 0)!
            m.next(); await wait { !m.busy }
            check(m.page?.first == 64 && m.canBack, "Next follows engine pagination")
            check(!m.allows(target), "Old row cannot activate in a replacement page")
            m.back(); await wait { !m.busy }
            check(m.page?.first == 0 && !m.canBack, "Back restores prior flow location")
            check(!m.allows(target), "Back does not resurrect an old page token")
            m.lineInput = "129"; m.goToLine(); await wait { !m.busy }
            check(m.page?.first == 128, "Human flow rows are one-based")
            let requests = f.requests.count
            for invalid in ["0", "0129", "-1", "1025", "18446744073709551616"] {
                m.lineInput = invalid; m.goToLine()
            }
            check(f.requests.count == requests && m.page?.first == 128, "Invalid row input cannot disturb accepted page")
            m.bind(identity: f.identity, sourceOffset: 0); m.fromSource(); await wait { !m.busy }
            if case .fromSource(let offset) = f.requests.last! { check(offset == 3, "Source synchronization skips the UTF-8 BOM") }
            else { preconditionFailure("Missing source anchor") }
            m.bind(identity: f.identity, sourceOffset: 512); m.fromSource(); await wait { !m.busy }
            if case .fromSource(let offset) = f.requests.last! { check(offset == 512, "Same capture paging updates synchronization anchor") }
            else { preconditionFailure("Missing updated source anchor") }
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let old = m.headings!.target(slug: "section-0")!
            m.nextHeadings(); await wait { !m.busy }
            check(m.headings?.first == 64 && m.canHeadingsBack, "Headings page without source recapture")
            let count = f.requests.count
            m.openHeading(old)
            check(f.requests.count == count, "Old heading page cannot authorize a jump")
            let target = m.headings!.target(slug: "section-70")!
            m.openHeading(target); await wait { !m.busy }
            check(m.page?.first == 70, "Canonical upstream heading target drives navigation")
            m.nextHeadings(); await wait { !m.busy }
            check(m.headings?.rows.count == 2 && !m.canHeadingsNext, "Final short heading page is not treated as missing content")
            m.previousHeadings(); await wait { !m.busy }
            check(m.headings?.first == 64, "Heading history is independent of document history")
            m.back(); await wait { !m.busy }
            check(m.page?.first == 0, "Heading jumps participate in flow history")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let target = m.page!.target(at: 0)!
            m.showSource(target); await wait { !m.busy }
            check(m.source?.selectedHex == "23206869", "Source action keeps original Markdown evidence")
            check(m.source?.selectionUTF8 == .init(start: 0, end: 4), "Source context retains its independent selection map")
            var copies: [String] = []
            m.copy(target, mode: .renderedText) { copies.append($0); return true }
            await wait { !m.busy }
            check(copies == ["Row 0"] && m.notice == "Copied rendered row text.", "Rendered copy delivers text, not markup")
            m.copy(target, mode: .enclosingMarkdown) { copies.append($0); return true }
            await wait { !m.busy }
            check(copies == ["Row 0", "23206869"] && m.notice.contains("original Markdown bytes as hex"), "Original copy is explicit lossless hex")
            m.copy(target, mode: .enclosingMarkdownText) { copies.append($0); return true }
            await wait { !m.busy }
            check(copies == ["Row 0", "23206869", "# hi"] && m.notice == "Copied enclosing Markdown source text.",
                  "Source-text copy places actual captured markup on the clipboard")
            m.copy(target, mode: .renderedText) { _ in false }; await wait { !m.busy }
            check(m.notice == "Clipboard write failed.", "Failed clipboard writes are not success")
            m.next(); await wait { !m.busy }
            check(m.source == nil, "New flow page retires prior source context")
            let count = f.requests.count
            m.copy(target, mode: .renderedText) { _ in preconditionFailure("Stale row copied") }
            check(f.requests.count == count, "Stale copy is refused before worker submission")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let page = m.page!, target = page.target(at: 0)!
            f.held = true
            m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 1 }
            check(!m.authorized && m.page?.id == page.id && !m.allows(target), "Pending reflow leaves old text read-only")
            let cancellations = f.cancels
            m.widthInput = "0"; m.prepare()
            check(f.cancels == cancellations && m.busy, "Invalid replacement cannot cancel an admitted reflow")
            m.cancel(); f.release(); await settle()
            check(!m.busy && !m.authorized && m.page?.id == page.id, "Canceled reflow cannot reactivate old document")
            f.held = false; m.widthInput = "72"; m.prepare(); await wait { !m.busy }
            check(m.authorized && m.page?.inventory.width == 72, "Retry reflow establishes a fresh generation")
            f.failure = .engine("DOCUMENT_SOURCE_LIMIT")
            m.prepare(); await wait { !m.busy }
            check(!m.authorized && m.notice.contains("DOCUMENT_SOURCE_LIMIT"), "Engine refusal is visible and old preview stays read-only")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            f.held = true
            let before = m.page!.id
            m.next(); await wait { f.pending.count == 1 }
            m.cancel(silent: true); f.release(); await settle()
            check(m.page?.id == before && !m.busy && !m.authorized && m.canLocateSource,
                  "Canceled page cannot replace current flow or retain its old action token")
            m.fromSource(); await wait { f.pending.count == 1 }
            f.release(); await wait { !m.busy }
            check(m.authorized && m.page?.id != before && m.page?.first == 0 && f.generation == 1,
                  "Explicit source recovery renews the canceled page before retrying navigation")
            m.next(); await wait { f.pending.count == 1 }
            f.release(); await wait { !m.busy }
            check(m.page?.first == 64, "Canceled navigation can be retried")
            var writes = 0
            let target = m.page!.target(at: 64)!
            m.copy(target, mode: .renderedText) { _ in writes += 1; return true }
            await wait { f.pending.count == 1 }
            m.close(); f.release(); await settle()
            check(writes == 0 && m.page == nil, "Close suppresses delayed clipboard side effects")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            f.held = true
            let old = m.page!.target(at: 0)!
            m.showSource(old); await wait { f.pending.count == 1 }
            m.bind(identity: Fixture.identity(revision: 2), sourceOffset: 0)
            f.release(); await settle()
            check(m.page == nil && m.source == nil && !m.authorized, "Replaced capture cannot receive old source mapping")
            check(m.canPrepare && !m.allows(old), "New capture admits preparation, not old target authority")
            f.held = false; f.identity = Fixture.identity(revision: 2)
            m.prepare(); await wait { !m.busy }
            check(m.page?.inventory.identity.revision == 2, "New capture is used by subsequent preview")
            m.bind(identity: Fixture.identity(revision: 2, path: "/repo/re\u{301}adme.md"), sourceOffset: 0)
            check(m.page == nil, "Changed raw path revokes document even with equal counters")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            f.held = true
            m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 1 }
            m.widthInput = "100"; m.prepare(); await wait { f.pending.count == 2 }
            f.held = false
            f.release(1); await wait { !m.busy }
            let accepted = m.page!.id
            f.release(); await settle()
            check(m.page?.id == accepted && m.page?.inventory.width == 100, "Out-of-order old reflow cannot replace newest page")
        }
        do {
            for (encoding, bytes) in [("unsupported", UInt64(100)),
                                      ("utf8", AtlasReaderDocumentLimits.sourceBytes + 1)] {
                let f = Fixture(), m = f.model()
                m.bind(identity: Fixture.identity(bytes: bytes, encoding: encoding), sourceOffset: 0)
                m.prepare()
                check(!m.canPrepare && !m.busy && f.requests.isEmpty, "Unsupported preview does not read/parse or destroy source")
                check(!m.notice.isEmpty, "Preview admission failure has a visible reason")
            }
            let f = Fixture(), m = f.model(supported: false)
            m.bind(identity: f.identity, sourceOffset: 0); m.prepare()
            check(!m.canPrepare && f.requests.isEmpty, "Source-only host remains inert")
        }
        do {
            let f = Fixture()
            var model: AtlasDocumentPreviewModel? = f.model()
            await ready(f, model!)
            f.held = true
            model!.next(); await wait { f.pending.count == 1 }
            weak var weakModel = model
            model = nil
            check(weakModel == nil, "Pending task must not keep dismissed preview alive")
            f.release(); await settle()
        }
        do {
            let f1 = Fixture(), f2 = Fixture(), m1 = f1.model(), m2 = f2.model()
            f2.identity = Fixture.identity(owner: 2)
            await ready(f1, m1); await ready(f2, m2)
            let second = m2.page!.id
            m1.close()
            check(m2.page?.id == second && m2.authorized, "Closing one preview leaves another host independent")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let target = m.page!.target(at: 0)!
            f.held = true
            var writes = 0
            m.copy(target, mode: .renderedText) { _ in writes += 1; return true }
            await wait { f.pending.count == 1 }
            let wrong = AtlasReaderDocumentCopy(target: target, enclosingOriginal: .init(start: 3, end: 7),
                mode: .enclosingMarkdown, value: "23206869")
            f.release(replacement: .copy(wrong)); await wait { !m.busy }
            check(writes == 0 && m.notice == AtlasReaderError.invalidResponse.message,
                  "Wrong copy domain cannot reach the clipboard callback")
            m.copy(target, mode: .enclosingMarkdownText) { _ in writes += 1; return true }
            await wait { f.pending.count == 1 }
            let shifted = AtlasReaderDocumentCopy(target: target, enclosingOriginal: .init(start: 4, end: 8),
                mode: .enclosingMarkdownText, value: "# hi")
            f.release(replacement: .copy(shifted)); await wait { !m.busy }
            check(writes == 0 && m.notice == AtlasReaderError.invalidResponse.message,
                  "Source text from a different block cannot reach the clipboard")
            m.copy(target, mode: .enclosingMarkdownText) { _ in writes += 1; return true }
            await wait { f.pending.count == 1 }
            m.cancel(); f.release(); await settle()
            check(writes == 0, "A canceled Markdown source copy cannot write later")
            f.held = false
            m.copy(target, mode: .renderedText) { _ in m.close(); return true }
            await wait { !m.busy }; await settle()
            check(m.page == nil && m.notice.isEmpty, "Reentrant clipboard close cannot republish an old success message")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            for line in 2...131 {
                m.lineInput = String(line); m.goToLine(); await wait { !m.busy }
            }
            for _ in 0..<128 { m.back(); await wait { !m.busy } }
            check(!m.canBack && m.page?.first == 2, "Flow history retains at most 128 locations")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let page = m.page!, target = page.target(at: 0)!
            var navigations = 0
            f.held = true
            m.showSource(target, navigate: { _ in navigations += 1 })
            await wait { f.pending.count == 1 }
            // This current-capture slice is internally coherent, but names
            // only "hi" while the row advertised the enclosing "# hi" block.
            // The production model must retain its exact region equality gate.
            let differentRegion = AtlasReaderDocumentSource(target: target,
                visible: .init(start: 3, end: 8), text: "# hi\n", originalHex: "232068690a",
                enclosingOriginal: .init(start: 5, end: 7),
                selectionUTF8: .init(start: 2, end: 4), selectedHex: "6869")
            f.release(replacement: .source(differentRegion)); await wait { !m.busy }
            check(navigations == 0 && m.source == nil && m.sourceOffset(for: target, reader: f.identity) == nil,
                  "A different enclosing region cannot reach source navigation")
            check(m.page?.id == page.id && m.authorized && m.notice == AtlasReaderError.invalidResponse.message,
                  "Rejected source correspondence leaves rendered reading available")
            m.showSource(target, navigate: { received in
                check(received == target, "Source callback retains its exact current row target")
                navigations += 1
            })
            await wait { f.pending.count == 1 }
            f.release(); await wait { !m.busy }
            check(navigations == 1 && m.source?.enclosingOriginal == target.line.enclosingOriginal
                  && m.sourceOffset(for: target, reader: f.identity) == 3,
                  "The matching enclosing-block receipt enables source navigation")
        }
        await preferredPresentation()
        await anchoredPreparation()
        await documentLinks()
        await externalWebLinks()
        await styledWheelPaging()
        await styledPredecessor()
        await styledLifecycle()
        await styledDeliveries()
        await sourceFollowing()
        await styledNavigationTransactions()
        await logicalNavigationAuthority()
        await styledSourceAuthority()
        await returnToCurrentSource()
        await styledLocationHistory()
        await documentFind()
        await documentFindHighlights()
        await styledDocumentFind()
        for encoding in ["utf16le", "utf16be"] {
            let f = Fixture(); f.identity = Fixture.identity(encoding: encoding)
            let m = f.model()
            m.bind(identity: f.identity, sourceOffset: 0)
            check(m.canPrepare && m.unavailableReason == nil, "BOM-marked UTF-16 admits Markdown preview")
            m.prepare(); await wait { !m.busy }
            check(m.page?.inventory.sourceBase == 2 && m.page?.inventory.identity.encoding == encoding,
                  "UTF-16 preview keeps the correct BOM and captured source identity")
            m.fromSource()
            await wait { !m.busy }
            check(f.lastSourceAnchor == 2, "Follow source starts after the original UTF-16 BOM")
            m.close()
        }
        print("AtlasDocumentPreviewTests: \(checks) checks passed")
    }

    @MainActor private static func preferredPresentation() async {
        do {
            var preference = AtlasMarkdownPreviewPreference()
            let first = UUID(), second = UUID(), path = Array("docs/README.MD".utf8)
            preference.activate(first)
            check(preference.request(for: first, path: path, active: true) == nil,
                  "Construction and source activation do not implicitly enable Markdown")
            preference.toggle()
            let request = preference.request(for: first, path: path, active: true)!
            preference.activate(first)
            check(preference.request(for: first, path: path, active: true) == request,
                  "Repeated presentation of the same visit retains its one-shot request")
            check(preference.request(for: first, path: path, active: false) == nil
                  && preference.request(for: second, path: path, active: true) == nil,
                  "Hidden history and another reader cannot receive the active visit's command")
            for accepted in ["readme.md", "guide.markdown", "notes.MDOWN", "sub/a.Md"] {
                check(AtlasMarkdownPreviewPreference.isMarkdown(Array(accepted.utf8)),
                      "Supported raw Markdown extension remains eligible")
            }
            for refused in ["main.swift", "notes.md.old", "folder.md/file", "notes.mḋ", "notes.md/"] {
                check(!AtlasMarkdownPreviewPreference.isMarkdown(Array(refused.utf8)),
                      "A different extension or Markdown-looking parent cannot select preview")
            }
            check(AtlasMarkdownPreviewPreference.isMarkdown([0xff, 47] + path),
                  "A display-label decoder is not required to classify raw retained Markdown paths")
            check(!AtlasMarkdownPreviewPreference.isMarkdown(Array(repeating: 120, count: 16_385)),
                  "Extension classification is bounded even for invalid host input")
            preference.activate(second)
            let other = preference.request(for: second, path: path, active: true)!
            check(other != request && preference.request(for: first, path: path, active: true) == nil,
                  "A replacement visit withdraws the old request and owns a new one")
            preference.activate(first)
            check(preference.request(for: first, path: path, active: true) != request,
                  "Deliberate Back navigation is a fresh activation, not a SwiftUI repaint")
            preference.showSource()
            check(!preference.enabled && preference.request(for: first, path: path, active: true) == nil,
                  "Source explicitly withdraws the window default")
            preference.toggle()
            let resumed = preference.request(for: first, path: path, active: true)!
            check(resumed != request, "A later explicit preview command can reopen an accepted visit")
            preference.activate(nil)
            check(preference.request(for: first, path: path, active: true) == nil,
                  "Closing the owning visit withdraws its preview authority")
        }
        do {
            let f = Fixture(), m = f.model(), request = UUID()
            check(!m.presentPreferred(request) && f.requests.isEmpty,
                  "A preference has no source authority before a capture is bound")
            m.bind(identity: f.identity, sourceOffset: 0)
            check(m.presentPreferred(request), "A bound active reader admits its first preview command")
            check(!m.presentPreferred(request), "Repeated view updates cannot enqueue duplicate preparation")
            await wait { !m.busy }
            let page = m.page!
            check(f.requests.count == 1 && m.authorized,
                  "The active reader prepares through the actual retained document operation once")
            m.bind(identity: f.identity, sourceOffset: 512)
            check(!m.presentPreferred(request) && m.page?.id == page.id && f.requests.count == 1,
                  "Same-capture source paging and view recreation preserve accepted preview state")
            check(m.presentPreferred(UUID()) && m.page?.id == page.id && f.requests.count == 1,
                  "An explicit warm reopen reuses the same captured flow without parsing or rereading")
            let target = page.target(at: 0)!
            m.showSource(target)
            await wait { !m.busy }
            check(m.sourceOffset(for: target, reader: f.identity) == 3,
                  "Source return uses the selected region's verified original-byte anchor")
            m.cancel(silent: true)
            check(m.sourceOffset(for: target, reader: f.identity) == 3
                  && m.sourceOffset(for: target, reader: Fixture.identity(owner: 2)) == nil,
                  "Closing the sheet preserves a current anchor but cannot lend it to another reader")
            let before = f.requests.count
            check(m.presentPreferred(UUID()) && f.requests.count == before
                  && m.source?.target == target && m.page?.id == page.id,
                  "Warm preview preserves its selected region and document history")
            m.next(); await wait { !m.busy }
            check(m.sourceOffset(for: target, reader: f.identity) == nil,
                  "A region from an older preview page cannot move the current source")
        }
        do {
            let f = Fixture(), m = f.model(), request = UUID()
            m.bind(identity: f.identity, sourceOffset: 0)
            f.held = true
            check(m.presentPreferred(request), "Initial pending preference is admitted")
            await wait { f.pending.count == 1 }
            m.cancel(silent: true)
            f.release(); await settle()
            check(m.page == nil && !m.busy && !m.authorized,
                  "Leaving the active source cannot publish a late prepared preview")
            check(!m.presentPreferred(request) && f.requests.count == 1,
                  "A canceled automatic presentation does not restart on a later redraw")
            f.held = false
            check(m.presentPreferred(UUID()), "A new explicit request may retry canceled preparation")
            await wait { !m.busy }
            check(m.authorized && f.requests.count == 2, "Retry enters the production prepare route once")
        }
        do {
            let f = Fixture(), m = f.model()
            m.bind(identity: f.identity, sourceOffset: 0)
            f.held = true
            m.prepare()
            await wait { f.pending.count == 1 }
            let request = UUID()
            check(m.presentPreferred(request, alreadyPresented: true) && f.requests.count == 1 && m.busy,
                  "Returning to an existing split acknowledges the default without replacing its pending work")
            m.cancel(silent: true)
            f.release(); await settle()
            check(!m.presentPreferred(request) && f.requests.count == 1,
                  "Hiding an existing split cannot reopen a modal from the already satisfied default")
            let next = UUID()
            check(m.presentPreferred(next, alreadyPresented: true) && !m.busy && f.requests.count == 1,
                  "A retained canceled split stays canceled when visited again")
            check(!m.presentPreferred(next), "Closing a canceled split cannot implicitly retry its preparation")
        }
        do {
            let f = Fixture(), m = f.model(), request = UUID()
            m.bind(identity: f.identity, sourceOffset: 0)
            f.held = true
            check(m.presentPreferred(request), "Old capture starts a bounded preparation")
            await wait { f.pending.count == 1 }
            f.identity = Fixture.identity(revision: 2)
            m.bind(identity: f.identity, sourceOffset: 0)
            f.held = false
            check(m.presentPreferred(request), "New capture cannot inherit the old request's consumption")
            await wait { !m.busy }
            let accepted = m.page!
            f.release(); await settle()
            check(m.page?.id == accepted.id && m.page?.inventory.identity.revision == 2,
                  "A delayed old-capture reply cannot replace the new retained Markdown")
        }
        do {
            for (encoding, bytes) in [("unsupported", UInt64(100)),
                                       ("utf8", AtlasReaderDocumentLimits.sourceBytes + 1)] {
                let f = Fixture(), m = f.model(), request = UUID()
                m.bind(identity: Fixture.identity(bytes: bytes, encoding: encoding), sourceOffset: 0)
                check(m.presentPreferred(request) && f.requests.isEmpty && !m.busy,
                      "An unsupported capture shows its existing limitation without source work")
                check(m.unavailableReason != nil && !m.presentPreferred(request),
                      "Unavailable preview remains explicit and does not loop on view updates")
            }
        }
    }

    @MainActor private static func styledWheelPaging() async {
        var paging = AtlasDocumentWheelPaging()
        func wheel(_ delta: Double, x: Double = 0, top: Bool = false, bottom: Bool = false,
                   previous: Bool = true, next: Bool = true, begin: Bool = false,
                   phased: Bool = true, inertia: Bool = false) -> AtlasDocumentPageTurn? {
            paging.turn(deltaX: x, deltaY: delta, atTop: top, atBottom: bottom,
                canPrevious: previous, canNext: next, beginsGesture: begin, phased: phased, inertial: inertia)
        }
        check(wheel(-5, begin: true) == nil && wheel(-4, x: 5, bottom: true) == nil,
              "Interior and predominantly horizontal movement stay in the native scroll view")
        check(wheel(-5, bottom: true) == .next && wheel(-5, bottom: true) == nil,
              "A held trackpad gesture cannot drain short pages")
        check(wheel(-8, bottom: true, begin: true, inertia: true) == nil,
              "A momentum event never requests a page")
        check(wheel(4, top: true, begin: true) == .previous && wheel(-5, top: true) == nil,
              "A new upward gesture can turn exactly once from the top")
        check(wheel(1, top: true, previous: false, phased: false) == nil
              && wheel(-1, bottom: true, next: false, phased: false) == nil,
              "Unavailable boundaries never request work")
        check(wheel(-1, bottom: true, phased: false) == .next && wheel(-1, bottom: true, phased: false) == .next,
              "Separate phase-less mouse wheel ticks need no gesture reset")

        let f = Fixture(), m = f.model(richSupported: true)
        f.providesPreviousDisplayCursor = true
        await ready(f, m)
        let first = m.displayPage!
        check(!m.turnDisplayPage(.previous, from: first.id), "The document start has no previous page")
        f.holdDisplay = true
        check(m.turnDisplayPage(.next, from: first.id), "The visible edge requests one bounded shaped window")
        check(!m.turnDisplayPage(.next, from: first.id), "Repeated input cannot replace an in-flight request")
        await wait { f.pending.count == 1 }
        check(m.displayPage?.id == first.id && m.wheelArrival(for: first.id) == nil,
              "The accepted viewport stays put while its successor is loading")
        f.release(); await wait { !m.busy }
        let second = m.displayPage!
        check(second.first == first.next && m.wheelArrival(for: second.id) == .next
              && !m.turnDisplayPage(.previous, from: first.id), "Only the accepted successor can issue a new turn")
        check(m.turnDisplayPage(.previous, from: second.id), "The previous boundary is available")
        await wait { f.pending.count == 1 }
        f.reject(.unavailable); await wait { !m.busy }
        check(m.displayPage?.id == second.id && m.canDisplayBack,
              "A failed predecessor keeps the reader and its retryable cursor")
        f.holdDisplay = false
        check(m.turnDisplayPage(.previous, from: second.id), "A deliberate retry can recover the prior page")
        await wait { !m.busy }
        check(m.displayPage?.first == first.first && m.wheelArrival(for: m.displayPage!.id) == .previous,
              "Backward wheel arrival is anchored at the bottom of the accepted predecessor")
        m.nextDisplay(); await wait { !m.busy }
        check(m.wheelArrival(for: m.displayPage!.id) == nil, "Toolbar navigation uses its ordinary page-start placement")
    }

    @MainActor private static func styledPredecessor() async {
        let f = Fixture(), m = f.model(richSupported: true)
        f.exactSourceRows = true; f.providesPreviousDisplayCursor = true
        // Begin in the middle of the natural 0..<128 page, with no turn history.
        m.bind(identity: f.identity, sourceOffset: 1027)
        m.prepare(); await wait { !m.busy }
        check(m.displayPage?.first == 64 && m.canDisplayBack, "A deep source jump can read backward immediately")
        m.previousDisplay(); await wait { !m.busy }
        check(m.displayPage?.first == 0 && m.displayPage?.items.count == 64 && m.displayPage?.next == 64
              && !m.canDisplayBack, "The predecessor stops immediately before the jumped-to element")
        m.nextDisplay(); await wait { !m.busy }
        check(m.displayPage?.first == 64 && m.canDisplayBack, "A forward turn returns to that same element")
        let current = m.displayPage!
        f.holdDisplay = true; m.previousDisplay(); await wait { f.pending.count == 1 }
        let empty = AtlasDocumentDisplayPage(id: UUID(), inventory: current.inventory, first: 0,
            items: [], next: 0)
        f.release(replacement: .display(empty, fonts: nil)); await wait { !m.busy }
        check(m.displayPage?.id == current.id && m.canDisplayBack,
              "A truncated predecessor cannot replace the accepted page or consume its history")
    }

    @MainActor private static func styledLifecycle() async {
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.exactSourceRows = true; f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 1027)
            m.prepare(); await wait { f.pending.count == 1 }
            let logical = m.page!
            check(logical.first == 128 && m.authorized && m.busy && m.displayPage == nil,
                  "Automatic typography preparation keeps the resolved logical source page available")
            if case .prepareDisplay(let width) = f.requests.last! { check(width == 768, "Styled width derives from accepted logical width") }
            else { preconditionFailure("Missing automatic display preparation") }
            f.release(); await wait { f.pending.count == 1 }
            if case .displayFromSource(let offset) = f.requests.last! { check(offset == 1027, "Styled preparation restores the accepted source block") }
            else { preconditionFailure("Missing styled source restoration") }
            check(m.displayPage == nil && !m.showsStyled && m.page?.id == logical.id,
                  "The styled start page cannot flash before source restoration succeeds")
            f.release(); await wait { !m.busy }
            check(m.showsStyled && m.displayPage?.first == 64 && m.displayPage?.items.count == 128
                  && m.displayFonts.isEmpty && !m.canDisplayBack && m.canDisplayNext,
                  "A bounded image/vector page publishes after restoration without synthetic font resources")
            check(m.coverage.contains("placeholders") && m.coverage.contains("enclosing Markdown blocks"),
                  "Styled coverage keeps image and source-mapping limits explicit")
            f.holdDisplay = false
            let oldDisplay = m.displayPage!, oldItem = oldDisplay.items[0]
            m.nextDisplay(); await wait { !m.busy }
            check(m.displayPage?.first == 192 && m.canDisplayBack && m.page?.id == logical.id && !m.canBack,
                  "Styled pagination follows item cursors without borrowing logical row history")
            check(!m.allowsDisplayItem(oldItem, pageID: oldDisplay.id), "A prior styled page cannot authorize source actions")
            m.previousDisplay(); await wait { !m.busy }
            check(m.displayPage?.first == 64 && !m.canDisplayBack
                  && !m.allowsDisplayItem(oldItem, pageID: oldDisplay.id),
                  "Styled back restores location without reviving an old page token")
            m.nextDisplay(); await wait { !m.busy }
            m.bind(identity: f.identity, sourceOffset: 9000)
            m.widthInput = "80"; m.prepare(); await wait { !m.busy }
            let sourceAnchors = f.requests.compactMap { request -> UInt64? in
                if case .fromSource(let offset) = request { return offset }; return nil
            }
            check(sourceAnchors.last == 3075 && m.page?.first == 384 && m.displayPage?.first == 192,
                  "Width reflow follows the visible styled block rather than the old logical row or another pane's anchor")
            check(m.showsStyled && m.page?.inventory.width == 80 && m.displayPage?.inventory.width == 640
                  && m.displayPage?.inventory.document.generation == m.page?.inventory.generation && !m.canDisplayBack,
                  "Reflow replaces both coordinate domains together and retires old styled history")
            m.selectStyled(false); await wait { !m.busy }
            check(!m.showsStyled && m.page?.first == 384 && m.displayPage == nil && !m.canDisplayBack,
                  "Switching to Text resolves the visible styled source block and retires its stale display location")
            m.selectStyled(true); await wait { !m.busy }
            check(m.showsStyled && m.displayPage?.first == 192,
                  "Switching back to Styled restores the current Text source block")
            m.lineInput = "257"; m.goToLine(); await wait { !m.busy }
            check(m.page?.first == 256 && m.showsStyled && m.displayPage?.first == 128,
                  "Logical row navigation restores the corresponding styled block without changing presentation")
            let callsBeforeStyled = f.requests.count
            m.selectStyled(true); await wait { !m.busy }
            check(m.displayPage?.first == 128 && f.requests.count == callsBeforeStyled,
                  "An already synchronized styled page needs no preparation")
            m.prepareLinks(); await wait { !m.busy }
            m.openLink(m.links!.target(id: 2)!); await wait { !m.busy }
            check(m.page?.first == 0 && m.displayPage?.first == 0 && m.showsStyled && !m.canDisplayBack,
                  "Document-link navigation remaps the retained styled layout and retires only its old page history")
            m.selectStyled(true); await wait { !m.busy }
            let sourcePage = m.displayPage!, sourceItem = sourcePage.items[0]
            var sourceTargets: [AtlasReaderDocumentTarget] = []
            m.showDisplaySource(sourceItem, pageID: sourcePage.id) { sourceTargets.append($0) }
            await wait { !m.busy }
            check(sourceTargets.count == 1 && sourceTargets[0].line.enclosingOriginal == sourceItem.original
                  && m.sourceOffset(for: sourceTargets[0], reader: f.identity) == 3,
                  "A current styled element resolves through the logical source map before source navigation")
            for _ in 0..<3 { m.nextDisplay(); await wait { !m.busy } }
            check(m.displayPage?.first == 384 && m.displayPage?.items.count == 1 && !m.canDisplayNext,
                  "The final short styled page is bounded and ends item navigation")
            let calls = f.requests.count
            m.showDisplaySource(sourceItem, pageID: sourcePage.id) { _ in preconditionFailure("Old styled item navigated") }
            check(f.requests.count == calls, "An obsolete styled page cannot submit source work")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.unmappedDisplayItems = Set(0..<128)
            await ready(f, m)
            let page = m.page!, calls = f.requests.count, revocations = f.revocations
            m.widthInput = "80"; m.prepare()
            check(m.showsStyled && m.authorized && !m.busy && f.requests.count == calls && f.revocations == revocations,
                  "Unmapped styled content refuses width reflow before revoking the accepted document")
            m.selectStyled(false)
            check(!m.showsStyled && m.page?.id == page.id && m.canNavigate && f.requests.count == calls
                  && m.notice.contains("no mapped source region"),
                  "Unmapped Styled-to-Text navigation keeps the prior logical location and explains the fallback")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let calls = f.requests.count
            m.selectStyled(true)
            check(!m.showsStyled && m.displayPage == nil && m.authorized && f.requests.count == calls,
                  "A host without rich transport remains a working logical preview without rich requests")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 0); m.prepare()
            await wait { f.pending.count == 1 }
            f.reject(.engine("DOCUMENT_DISPLAY_SHAPING_UNSUPPORTED")); await wait { !m.busy }
            check(m.authorized && m.page?.first == 0 && m.displayPage == nil && !m.showsStyled
                  && m.notice.contains("Text preview and the exact source remain available"),
                  "Unsupported typography falls back to the accepted logical document without losing source access")
            m.next(); await wait { !m.busy }
            f.holdDisplay = false; m.selectStyled(true); await wait { !m.busy }
            check(m.page?.first == 64 && m.showsStyled && m.displayPage?.first == 32,
                  "Logical navigation and an explicit styled retry still work after a typography refusal")
        }
    }

    @MainActor private static func sourceFollowing() async {
        do {
            let f = Fixture(), m = f.model()
            f.exactSourceRows = true
            await ready(f, m)
            let generation = m.page!.inventory.generation, calls = f.requests.count
            m.setSourceFollowing(true)
            for anchor in [UInt64(515), 1027, 2051] { m.bind(identity: f.identity, sourceOffset: anchor) }
            check(f.requests.count == calls && !m.busy,
                  "Accepted source anchors only queue work until the source owner releases its worker")
            m.followSourceIfNeeded(); await wait { !m.busy }
            check(f.lastSourceAnchor == 2051 && m.page?.first == 256
                  && m.page?.inventory.generation == generation && f.generation == 1,
                  "One source-follow request consumes the latest exact anchor without preparing or reflowing")
            let followed = f.requests.count
            m.followSourceIfNeeded(); await settle()
            check(f.requests.count == followed, "An accepted anchor cannot trigger an idle retry loop")

            m.bind(identity: f.identity, sourceOffset: 4099)
            m.openHeading(m.headings!.target(slug: "section-5")!); await wait { !m.busy }
            let manual = f.requests.count
            m.followSourceIfNeeded(); await settle()
            check(m.page?.first == 5 && f.requests.count == manual,
                  "A deliberate heading action supersedes an older queued source anchor")
            m.setSourceFollowing(false); m.bind(identity: f.identity, sourceOffset: 1027)
            m.followSourceIfNeeded(); await settle()
            check(m.page?.first == 5 && f.requests.count == manual,
                  "Disabling Follow source keeps the panes independent")
            m.setSourceFollowing(true); m.followSourceIfNeeded(); await wait { !m.busy }
            check(m.page?.first == 128 && f.lastSourceAnchor == 1027,
                  "Re-enabling Follow source uses the current capture's latest anchor")
        }
        do {
            let f = Fixture(), m = f.model()
            f.exactSourceRows = true
            await ready(f, m)
            m.didBecomeIdle = { [weak m] in m?.followSourceIfNeeded() }
            m.setSourceFollowing(true)
            f.held = true; m.next(); await wait { f.pending.count == 1 }
            for anchor in [UInt64(1027), 2051, 3075] { m.bind(identity: f.identity, sourceOffset: anchor) }
            let calls = f.requests.count
            m.followSourceIfNeeded()
            check(f.requests.count == calls && f.cancels == 0,
                  "Queuing source navigation does not cancel an active deliberate preview operation")
            f.held = false; f.release(); await wait { !m.busy && m.page?.first == 384 }
            check(f.lastSourceAnchor == 3075 && f.requests.count == calls + 1,
                  "The idle callback drains only the latest source anchor after the existing operation")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.setSourceFollowing(true); m.followSourceIfNeeded(); await wait { !m.busy }
            let target = m.page!.target(at: 0)!
            var navigations = 0
            m.showSource(target) { received in
                navigations += 1
                m.bind(identity: f.identity, sourceOffset: received.line.enclosingOriginal!.start)
            }
            await wait { !m.busy }
            let calls = f.requests.count
            m.followSourceIfNeeded(); await settle()
            check(navigations == 1 && f.requests.count == calls && m.source?.target == target,
                  "A preview-to-source action consumes its echo without remapping or a navigation loop")
        }
        for closing in [false, true] {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let accepted = m.page!.id
            m.setSourceFollowing(true); m.bind(identity: f.identity, sourceOffset: 1027)
            f.held = true; m.followSourceIfNeeded(); await wait { f.pending.count == 1 }
            if closing { m.close() } else { m.setSourceFollowing(false) }
            let calls = f.requests.count
            f.release(); await settle(); m.followSourceIfNeeded(); await settle()
            check(!m.busy && !m.followsSource && f.requests.count == calls
                  && (closing ? m.page == nil : m.page?.id == accepted),
                  "Close and Follow source disable withdraw pending work and reject its late publication")
            check(!m.authorized && (closing ? !m.canLocateSource : m.canLocateSource),
                  "Canceled automatic Text following cannot reactivate old logical row tokens and can recover without reflow")
        }
    }

    @MainActor private static func styledLocationHistory() async {
        let f = Fixture(), m = f.model(richSupported: true)
        await ready(f, m)
        m.prepareLinks(); await wait { !m.busy }
        m.nextDisplay(); await wait { !m.busy }
        let origin = m.displayPage!
        check(origin.first == 128 && m.page?.first == 0 && !m.canGoBackInStyled,
              "Reading the next shaped page updates the current location without creating a jump")
        m.openLink(m.links!.target(id: 2)!); await wait { !m.busy }
        let start = m.displayPage!
        check(start.first == 0 && m.page?.first == 0 && m.canGoBackInStyled,
              "A same-document start link records the visible shaped origin even on the same logical row")

        f.holdDisplay = true
        m.backInStyled(); await wait { f.pending.count == 1 }
        check(m.displayPage?.id == start.id && !m.authorized,
              "History withdraws row actions until both replacement windows validate")
        // A page from the same layout with the wrong element cursor cannot
        // consume Back or resurrect the old action tokens.
        f.release(replacement: .display(f.display(first: 1), fonts: nil)); await wait { !m.busy }
        check(m.displayPage?.id == start.id && m.canGoBackInStyled && !m.canGoForwardInStyled,
              "A wrong display page leaves the same history move available for retry")
        m.backInStyled(); await wait { f.pending.count == 1 }
        m.cancel(silent: true); f.release(); await settle()
        check(m.displayPage?.id == start.id && m.canGoBackInStyled,
              "Canceled history cannot publish a late shaped page")
        f.holdDisplay = false
        m.backInStyled(); await wait { !m.busy }
        check(m.authorized && m.page?.first == 0 && m.displayPage?.first == origin.first
              && m.displayPage?.id != origin.id && m.canGoForwardInStyled && !m.canGoBackInStyled,
              "Back restores the exact shaped page under a fresh page token")
        m.forwardInStyled(); await wait { !m.busy }
        check(m.displayPage?.first == start.first && m.canGoBackInStyled,
              "Forward restores the followed link destination")
        m.backInStyled(); await wait { !m.busy }
        m.openHeading(m.headings!.target(slug: "section-5")!); await wait { !m.busy }
        check(m.page?.first == 5 && m.displayPage?.first == 2 && !m.canGoForwardInStyled,
              "A new heading starts a branch and discards the abandoned Forward destination")
        m.backInStyled(); await wait { !m.busy }
        check(m.page?.first == 0 && m.displayPage?.first == origin.first && f.generation == 1,
              "Heading Back restores logical and shaped cursors without document reflow")
        m.widthInput = "80"; m.prepare(); await wait { !m.busy }
        check(m.showsStyled && !m.canGoBackInStyled && !m.canGoForwardInStyled,
              "Reflow retires the earlier layout's styled positions")
    }

    @MainActor private static func logicalNavigationAuthority() async {
        for action in ["next", "heading", "source", "link"] {
            for interruption in ["cancel", "invalid"] {
                let f = Fixture(), m = f.model()
                f.exactSourceRows = true
                await ready(f, m)
                m.prepareLinks(); await wait { !m.busy }
                let previous = m.page!, row = previous.target(at: previous.first)!
                let heading = m.headings!.target(slug: "section-17")!
                let link = m.links!.target(id: 1)!, generation = f.generation
                m.showSource(row); await wait { !m.busy }
                check(m.source != nil, "The old logical page begins with a verified source receipt")
                f.held = true
                switch action {
                case "next": m.next()
                case "heading": m.openHeading(heading)
                case "source":
                    m.bind(identity: f.identity, sourceOffset: 1027); m.fromSource()
                case "link": m.openLink(link)
                default: preconditionFailure("Unknown navigation fixture")
                }
                await wait { f.pending.count == 1 }
                // The fixture computes the replacement before holding delivery,
                // exposing the interval in which the worker may retire its old
                // logical page while the view still displays the accepted page.
                let replacement: AtlasReaderDocumentPage
                switch f.pending[0].1 {
                case .page(let page): replacement = page
                case .link(let activation):
                    guard let page = activation.page else { preconditionFailure("Missing link page") }
                    replacement = page
                default: preconditionFailure("Navigation did not produce a logical page")
                }
                check(replacement.id != previous.id && replacement.inventory.matches(previous.inventory),
                      "Delayed navigation has a replacement token in the same retained layout")
                check(m.page?.id == previous.id && !m.authorized && m.source == nil && !m.allows(row),
                      "Text navigation retires source actions before replacement delivery")
                if interruption == "cancel" {
                    m.cancel(silent: true); f.release(); await settle()
                } else {
                    let foreign = Fixture()
                    foreign.identity = Fixture.identity(owner: 99)
                    _ = try! foreign.response(.prepare(width: 96))
                    let foreignPage = foreign.page(first: replacement.first)
                    f.release(replacement: action == "link"
                        ? .link(.init(target: link, page: foreignPage)) : .page(foreignPage))
                    await wait { !m.busy }
                    check(m.notice == AtlasReaderError.invalidResponse.message,
                          "A foreign navigation response reports its identity mismatch")
                }
                check(!m.busy && !m.authorized && m.canLocateSource && m.page?.id == previous.id
                      && m.source == nil && m.coverage.contains("read-only"),
                      "Interrupted Text navigation retains readable pixels and an explicit recovery route")
                let calls = f.requests.count
                m.copy(row, mode: .renderedText) { _ in preconditionFailure("A retired row copied") }
                m.showSource(row) { _ in preconditionFailure("A retired row navigated to source") }
                m.openHeading(heading); m.openLink(link); m.next(); m.back(); m.forward()
                check(f.requests.count == calls && !m.allows(row) && !m.allows(link)
                      && m.sourceOffset(for: row, reader: f.identity) == nil,
                      "Canceled or rejected logical navigation cannot submit stale row or link actions")

                f.held = false
                m.bind(identity: f.identity, sourceOffset: 0); m.fromSource(); await wait { !m.busy }
                let recovered = m.page!, current = recovered.target(at: recovered.first)!
                check(m.authorized && recovered.first == previous.first && recovered.id != previous.id
                      && f.generation == generation && !m.canBack && !m.canForward && !m.allows(row),
                      "Source recovery issues a fresh page without reflow or committing the interrupted destination")
                var copies = 0
                m.copy(current, mode: .renderedText) { value in
                    check(value == current.line.text, "Fresh copy uses the recovered row")
                    copies += 1
                    return true
                }
                await wait { !m.busy }
                var navigations = 0
                m.showSource(current) { target in
                    check(target == current && !m.busy && m.sourceOffset(for: target, reader: f.identity) == 3,
                          "Fresh source navigation runs after the recovered page and receipt validate")
                    navigations += 1
                }
                await wait { !m.busy }
                check(copies == 1 && navigations == 1,
                      "A recovered Text page restores working copy and source navigation exactly once")
            }
        }
    }

    @MainActor private static func styledSourceAuthority() async {
        for interruption in ["cancel", "invalid", "success", "cancel-source"] {
            let f = Fixture(), m = f.model(richSupported: true)
            f.exactSourceRows = true
            await ready(f, m)
            let previous = m.page!, row = previous.target(at: previous.first)!
            let display = m.displayPage!, item = display.items[0], generation = f.generation
            m.showSource(row); await wait { !m.busy }
            f.held = true
            var navigations: [AtlasReaderDocumentTarget] = []
            m.showDisplaySource(item, pageID: display.id) { target in
                check(!m.busy && m.authorized && m.page?.target(at: target.line.id) == target
                      && target.pageID != row.pageID && target.line.enclosingOriginal == item.original,
                      "Styled source callback uses the newly validated logical page after worker release")
                navigations.append(target)
            }
            await wait { f.pending.count == 1 }
            guard case .page(let replacement) = f.pending[0].1 else {
                preconditionFailure("Styled source lookup did not produce a logical page")
            }
            check(replacement.id != previous.id && m.page?.id == previous.id
                  && m.displayPage?.id == display.id && !m.authorized && m.source == nil,
                  "Styled source lookup preserves display pixels while retiring its prior logical source token")
            if interruption == "cancel" || interruption == "invalid" {
                if interruption == "cancel" {
                    m.cancel(silent: true); f.release(); await settle()
                } else {
                    let foreign = Fixture()
                    foreign.identity = Fixture.identity(owner: 99)
                    _ = try! foreign.response(.prepare(width: 96))
                    f.release(replacement: .page(foreign.page(first: 0))); await wait { !m.busy }
                }
                let calls = f.requests.count
                m.showDisplaySource(item, pageID: display.id) { _ in
                    preconditionFailure("A retired styled source action delivered")
                }
                m.copy(row, mode: .renderedText) { _ in preconditionFailure("A retired styled row copied") }
                check(navigations.isEmpty && m.page?.id == previous.id && m.displayPage?.id == display.id
                      && !m.authorized && m.canLocateSource && f.requests.count == calls,
                      "A canceled or rejected styled lookup cannot start its source stage or reuse the old logical page")
                f.held = false
                m.fromSource(); await wait { !m.busy }
                let recoveredDisplay = m.displayPage!, recoveredItem = recoveredDisplay.items[0]
                check(m.authorized && m.page?.id != previous.id && f.generation == generation && m.showsStyled,
                      "Styled source recovery restores both page domains without reparsing")
                m.showDisplaySource(recoveredItem, pageID: recoveredDisplay.id) { target in
                    check(!m.busy && m.sourceOffset(for: target, reader: f.identity) == 3,
                          "Recovered styled source navigation has a verified source receipt")
                    navigations.append(target)
                }
                await wait { !m.busy }
                check(navigations.count == 1, "Recovered styled source navigation delivers exactly once")
            } else {
                f.release(); await wait { f.pending.count == 1 }
                guard case .source(let current) = f.requests.last! else {
                    preconditionFailure("Validated styled lookup did not request source context")
                }
                check(m.authorized && m.page?.id == replacement.id && m.displayPage?.id == display.id
                      && current.pageID == replacement.id && navigations.isEmpty,
                      "Only the newly accepted logical page may begin styled source context")
                if interruption == "cancel-source" {
                    m.cancel(silent: true); f.release(); await settle()
                    check(m.authorized && m.canNavigate && m.page?.id == replacement.id
                          && m.source == nil && navigations.isEmpty && !m.allows(row),
                          "Canceling source context suppresses its callback without revoking the fresh logical page")
                } else {
                    f.release(); await wait { !m.busy }
                    check(navigations == [current] && m.source?.target == current && !m.allows(row),
                          "Styled source navigation publishes exactly one fresh qualified callback")
                }
            }
        }
    }

    @MainActor private static func returnToCurrentSource() async {
        for destination in ["heading", "find", "logical-page", "styled-page", "styled-selection"] {
            let styled = destination.hasPrefix("styled")
            let f = Fixture(), m = f.model(richSupported: styled)
            f.exactSourceRows = true; f.sourceMatchesTarget = true
            await ready(f, m)
            let expected: UInt64
            switch destination {
            case "heading":
                m.openHeading(m.headings!.target(slug: "section-12")!)
                await wait { !m.busy }
                expected = 3 + 12 * 8
            case "find":
                f.findStartLine = 37; m.findInput = "Row"; m.find()
                await wait { !m.busy }
                expected = 3 + 37 * 8
            case "logical-page":
                f.unmappedRows = [64]; m.next()
                await wait { !m.busy }
                expected = 3 + 65 * 8
            case "styled-page":
                // The previous display page's source context must not steal
                // the destination after shaped pagination.
                m.showSource(m.page!.target(at: 0)!)
                await wait { !m.busy }
                m.nextDisplay(); await wait { !m.busy }
                expected = 3 + 128 * 16
                check(m.page?.first == 0 && m.source?.enclosingOriginal.start == 3,
                      "Logical position and old source context differ from the current styled page")
            default:
                let display = m.displayPage!, selected = display.items[10]
                m.showDisplaySource(selected, pageID: display.id)
                await wait { !m.busy }
                expected = selected.original!.start
                check(m.source?.enclosingOriginal == selected.original && m.displayPage?.first == 0,
                      "An explicit source block remains selected within this styled page")
            }
            let previous = m.page!, display = m.displayPage?.id
            let calls = f.requests.count, generation = f.generation
            var received: [AtlasReaderDocumentTarget] = []
            check(m.returnToSource { target in
                check(!m.busy && m.authorized && m.page?.target(at: target.line.id) == target,
                      "Return waits for both worker stages and preview publication to drain")
                check(m.sourceOffset(for: target, reader: f.identity) == expected,
                      "Return preserves the captured original-byte block, not a rendered offset")
                check(m.sourceOffset(for: target, reader: Fixture.identity(owner: 99)) == nil,
                      "A return target cannot navigate another source owner")
                received.append(target)
            }, "A mapped preview admits source return")
            await wait { !m.busy }
            check(received.count == 1 && m.source?.target == received.first && m.page?.id != previous.id,
                  "Heading, Find and page navigation return through one fresh source receipt")
            check(f.requests.count == calls + 2 && f.generation == generation && m.displayPage?.id == display,
                  "Return remaps source and reads context without reflow or replacing styled pixels")
            if case .fromSource(let offset) = f.requests[calls] {
                check(offset == expected, "Return chooses the current or explicitly selected preview block")
            } else { preconditionFailure("Source return did not resolve its original-byte anchor") }
        }

        for atSourceStage in [false, true] {
            for interruption in ["cancel", "replace"] {
                let f = Fixture(), m = f.model(richSupported: true)
                f.exactSourceRows = true; f.sourceMatchesTarget = true
                await ready(f, m)
                m.nextDisplay(); await wait { !m.busy }
                let accepted = m.page!, display = m.displayPage!.id
                f.held = true
                var navigations = 0
                check(m.returnToSource { _ in navigations += 1 }, "Return admits both worker boundaries")
                await wait { f.pending.count == 1 }
                if atSourceStage {
                    f.release(); await wait { f.pending.count == 1 }
                    guard case .source = f.requests.last! else {
                        preconditionFailure("Return did not reach source context")
                    }
                }
                check(m.page?.id == accepted.id && m.displayPage?.id == display && m.source == nil && !m.authorized,
                      "Neither return stage publishes a partially resolved location")
                let calls = f.requests.count
                if interruption == "cancel" { m.cancel() }
                else { m.bind(identity: Fixture.identity(revision: 2), sourceOffset: 0) }
                f.release(); await settle()
                check(navigations == 0 && !m.busy && f.requests.count == calls,
                      "Canceled or replaced returns cannot navigate, dismiss or start another stage")
                if interruption == "cancel" {
                    check(m.page?.id == accepted.id && m.displayPage?.id == display && m.source == nil
                          && !m.authorized && m.canLocateSource,
                          "Canceled return preserves preview pixels with retired source actions")
                    check(!m.returnToSource { _ in preconditionFailure("Canceled return navigated") },
                          "Source can exit unchanged after cancellation instead of trapping the reader")
                    f.held = false
                    m.fromSource(); await wait { !m.busy }
                    check(m.returnToSource { _ in navigations += 1 }, "Restoring source permits a new return")
                    await wait { !m.busy }
                    check(navigations == 1, "A recovered page returns exactly once")
                } else {
                    check(m.page == nil && m.displayPage == nil && m.source == nil && !m.authorized,
                          "A late return cannot revive a replaced capture")
                }
            }
        }

        for failure in ["wrong-page", "foreign-page", "wrong-region", "context-error"] {
            let f = Fixture(), m = f.model()
            f.exactSourceRows = true; f.sourceMatchesTarget = true
            await ready(f, m)
            m.next(); await wait { !m.busy }
            let accepted = m.page!
            f.held = true
            var navigations = 0
            check(m.returnToSource { _ in navigations += 1 }, "Receipt validation uses the production return action")
            await wait { f.pending.count == 1 }
            if failure == "wrong-page" {
                f.release(replacement: .page(f.page(first: 0)))
            } else if failure == "foreign-page" {
                let foreign = Fixture()
                foreign.identity = Fixture.identity(owner: 99)
                _ = try! foreign.response(.prepare(width: 96))
                f.release(replacement: .page(foreign.page(first: 64)))
            } else {
                f.release(); await wait { f.pending.count == 1 }
                if failure == "context-error" { f.reject(.unavailable) }
                else {
                    guard case .source(let source) = f.pending[0].1 else {
                        preconditionFailure("Return did not request source context")
                    }
                    let wrong = AtlasReaderDocumentSource(target: source.target, visible: source.visible,
                        text: source.text, originalHex: source.originalHex,
                        enclosingOriginal: .init(start: source.enclosingOriginal.start + 1, end: source.enclosingOriginal.end),
                        selectionUTF8: source.selectionUTF8, selectedHex: source.selectedHex)
                    f.release(replacement: .source(wrong))
                }
            }
            await wait { !m.busy }
            check(navigations == 0 && m.page?.id == accepted.id && m.source == nil && !m.authorized
                  && !m.notice.isEmpty,
                  "Foreign, wrong-block and failed receipts preserve the old page and cannot navigate")
            if failure.hasSuffix("page") {
                guard case .fromSource = f.requests.last! else {
                    preconditionFailure("An invalid remap started source context acquisition")
                }
            }
        }

        do {
            let f = Fixture(), m = f.model()
            f.exactSourceRows = true; f.sourceMatchesTarget = true
            check(!m.returnToSource { _ in preconditionFailure("Unprepared preview navigated") },
                  "An unprepared preview can return to its unchanged source reader")
            await ready(f, m)
            f.held = true
            var navigations = 0
            check(m.returnToSource { _ in navigations += 1 }, "Return admits one bounded transaction")
            await wait { f.pending.count == 1 }
            check(!m.returnToSource { _ in navigations += 1 }, "A second exit does not replace pending return")
            m.cancel(silent: true); f.release(); await settle()
            check(navigations == 0, "Explicit exit can cancel return without delayed navigation")
        }
        do {
            let f = Fixture(), m = f.model()
            f.unmappedRows = Set(0..<64)
            await ready(f, m)
            let calls = f.requests.count, page = m.page!.id
            check(!m.returnToSource { _ in preconditionFailure("Unmapped preview navigated") }
                  && f.requests.count == calls && m.page?.id == page && m.authorized,
                  "Unmapped preview exits unchanged without inventing an anchor")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.qualifiedDisplaySources = false
            await ready(f, m)
            let calls = f.requests.count
            check(!m.returnToSource { _ in preconditionFailure("Unqualified styled source navigated") }
                  && f.requests.count == calls,
                  "Unqualified styled geometry cannot supply a source-return anchor")
        }
        do {
            let f = Fixture(), m = f.model()
            f.exactSourceRows = true; f.sourceMatchesTarget = true
            await ready(f, m)
            var navigations = 0
            check(m.returnToSource { _ in navigations += 1; m.close() }, "Return admits reentrant source handoff")
            await wait { !m.busy }; await settle()
            check(navigations == 1 && m.page == nil && m.source == nil && m.notice.isEmpty,
                  "Closing during handoff cannot cause a second publication or revive state")
        }
    }

    @MainActor private static func styledNavigationTransactions() async {
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.exactSourceRows = true
            m.bind(identity: f.identity, sourceOffset: 1027); m.prepare()
            await wait { !m.busy }
            m.didBecomeIdle = { [weak m] in m?.followSourceIfNeeded() }
            m.nextDisplay(); await wait { !m.busy }
            check(m.displayPage?.first == 192 && m.displayPage?.items.first?.original?.start == 3075,
                  "The reflow fixture starts at a styled block different from its pending source target")
            m.bind(identity: f.identity, sourceOffset: 2051)
            f.held = true; m.widthInput = "80"; m.prepare()
            await wait { f.pending.count == 1 }
            m.setSourceFollowing(true)
            f.held = false; f.release()
            await wait { !m.busy && m.page?.first == 256 }
            let typographyPrepares = f.requests.filter { if case .prepareDisplay = $0 { true } else { false } }.count
            let sourceAnchors = f.requests.compactMap { request -> UInt64? in
                if case .fromSource(let offset) = request { return offset }; return nil
            }
            check(m.showsStyled && m.displayPage?.first == 128 && sourceAnchors.suffix(2).elementsEqual([3075, 2051])
                  && f.generation == 2 && typographyPrepares == 2,
                  "Enabling follow during reflow survives internally chained typography preparation and reaches the current source")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.exactSourceRows = true
            await ready(f, m)
            let logical = m.page!, display = m.displayPage!, generation = f.generation
            let target = logical.target(at: logical.first)!
            f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 1027); m.fromSource()
            await wait { f.pending.count == 1 }
            check(m.busy && !m.authorized && m.page?.id == logical.id && m.displayPage?.id == display.id,
                  "Styled navigation retains old pixels read-only until both source maps validate")
            let calls = f.requests.count
            m.copy(target, mode: .renderedText) { _ in preconditionFailure("Old logical token copied during remap") }
            check(f.requests.count == calls, "A two-stage navigation withdraws old row action authority immediately")
            f.release(); await wait { !m.busy }
            check(m.authorized && m.showsStyled && m.page?.first == 128 && m.displayPage?.first == 64
                  && m.displayPage?.inventory.matches(display.inventory) == true && f.generation == generation,
                  "Source navigation atomically publishes matching logical and styled pages from the existing layout")

            let acceptedPage = m.page!, acceptedDisplay = m.displayPage!
            m.bind(identity: f.identity, sourceOffset: 2051); m.fromSource()
            await wait { f.pending.count == 1 }
            f.reject(.invalidResponse); await wait { !m.busy }
            check(m.page?.id == acceptedPage.id && m.displayPage?.id == acceptedDisplay.id && m.showsStyled
                  && !m.authorized && m.canLocateSource && !m.canBack && m.coverage.contains("read-only"),
                  "A failed styled remap cannot publish half a navigation or reuse the coordinator's retired logical token")
            f.holdDisplay = false; m.fromSource(); await wait { !m.busy }
            check(m.authorized && m.showsStyled && m.page?.first == 256 && m.displayPage?.first == 128
                  && f.generation == generation,
                  "An explicit source-anchor retry restores action authority without reflow")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.exactSourceRows = true
            await ready(f, m)
            m.setSourceFollowing(true); f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 1027); m.followSourceIfNeeded()
            await wait { f.pending.count == 1 }
            m.bind(identity: f.identity, sourceOffset: 2051)
            m.bind(identity: f.identity, sourceOffset: 3075); m.followSourceIfNeeded()
            await wait { f.pending.count == 2 }
            f.release(1); await wait { !m.busy }
            let accepted = m.displayPage!.id
            check(m.page?.first == 384 && m.displayPage?.first == 192 && m.authorized && m.showsStyled,
                  "Rapid source updates recover from a canceled styled remap using only the latest anchor")
            let calls = f.requests.count
            f.release(); await settle(); m.followSourceIfNeeded(); await settle()
            check(m.displayPage?.id == accepted && f.requests.count == calls && f.generation == 1,
                  "A late earlier styled response cannot replace the latest source location or restart work")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            await ready(f, m)
            m.setSourceFollowing(true); f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 1027); m.followSourceIfNeeded()
            await wait { f.pending.count == 1 }
            let calls = f.requests.count
            m.bind(identity: Fixture.identity(revision: 2), sourceOffset: 2051)
            f.release(); await settle(); m.followSourceIfNeeded(); await settle()
            check(m.page == nil && m.displayPage == nil && !m.authorized && !m.canLocateSource
                  && f.requests.count == calls,
                  "Capture replacement drops the old mapping, pending anchor and recovery authority")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.qualifiedDisplaySources = false
            await ready(f, m)
            let calls = f.requests.count, logical = m.page!.id, display = m.displayPage!.id
            m.bind(identity: f.identity, sourceOffset: 1027); m.fromSource()
            check(f.requests.count == calls && m.authorized && m.page?.id == logical && m.displayPage?.id == display
                  && m.notice.contains("no qualified source mapping"),
                  "An unqualified styled layout refuses guessed synchronization without changing the accepted pages")
        }
    }

    @MainActor private static func styledDeliveries() async {
        for resolving in [false, true] {
            let f = Fixture(), m = f.model(richSupported: true)
            f.exactSourceRows = true; f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 1027); m.prepare()
            await wait { f.pending.count == 1 }
            if resolving { f.release(); await wait { f.pending.count == 1 } }
            let calls = f.requests.count, logical = m.page!.id
            m.cancel(); f.release(); await settle()
            check(m.page?.id == logical && m.authorized && !m.busy && m.displayPage == nil && !m.showsStyled
                  && f.requests.count == calls,
                  "Cancellation at either rich preparation stage suppresses delayed publication and unstarted restoration")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 0); m.prepare()
            await wait { f.pending.count == 1 }
            m.cancel(); m.selectStyled(true); await wait { f.pending.count == 2 }
            f.release(1); await wait { !m.busy }
            let accepted = m.displayPage!
            f.release(); await settle()
            check(m.displayPage?.id == accepted.id && m.showsStyled,
                  "A late canceled rich preparation cannot replace a newer accepted display")
            m.nextDisplay(); await wait { f.pending.count == 1 }
            m.cancel(); f.release(); await settle()
            check(m.displayPage?.id == accepted.id && !m.canDisplayBack && m.canDisplayNext,
                  "Canceled styled pagination preserves both accepted content and item history")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            await ready(f, m)
            f.holdDisplay = true
            m.nextDisplay(); await wait { f.pending.count == 1 }
            m.bind(identity: Fixture.identity(revision: 2), sourceOffset: 512)
            f.release(); await settle()
            check(m.page == nil && m.displayPage == nil && m.displayFonts.isEmpty && !m.authorized && !m.busy,
                  "A delayed rich page cannot revive a replaced capture")
        }
        for foreignCapture in [false, true] {
            let f = Fixture(), m = f.model(richSupported: true), foreign = Fixture()
            await ready(f, m)
            let accepted = m.displayPage!, logical = m.page!.id
            foreign.identity = foreignCapture ? Fixture.identity(owner: 99) : f.identity
            foreign.generation = foreignCapture ? 0 : 10
            _ = try! foreign.response(.prepare(width: 96))
            _ = try! foreign.response(.prepareDisplay(width: 768))
            f.holdDisplay = true
            m.nextDisplay(); await wait { f.pending.count == 1 }
            f.release(replacement: .display(foreign.display(first: 128), fonts: nil))
            await wait { !m.busy }
            check(m.displayPage?.id == accepted.id && m.page?.id == logical && m.authorized
                  && !m.canDisplayBack && m.notice == AtlasReaderError.invalidResponse.message,
                  "A foreign capture or generation cannot replace a styled page or advance its history")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true), foreign = Fixture()
            f.exactSourceRows = true; f.holdDisplay = true
            m.bind(identity: f.identity, sourceOffset: 1027); m.prepare()
            await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 }
            foreign.generation = 10
            _ = try! foreign.response(.prepare(width: 96))
            _ = try! foreign.response(.prepareDisplay(width: 768))
            f.release(replacement: .display(foreign.display(first: 64), fonts: nil))
            await wait { !m.busy }
            check(m.page?.first == 128 && m.authorized && m.displayPage == nil && !m.showsStyled
                  && m.notice.contains(AtlasReaderError.invalidResponse.message),
                  "A foreign source-restoration generation cannot publish a rich page after a valid preparation")
        }
    }

    @MainActor private static func anchoredPreparation() async {
        do {
            let f = Fixture(), m = f.model()
            m.bind(identity: f.identity, sourceOffset: 512)
            f.held = true
            m.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 512 }
            check(m.page == nil && m.headings == nil && m.busy && !m.authorized,
                  "Initial preparation cannot publish the first page before resolving the source reader anchor")
            f.release(); await wait { !m.busy }
            check(m.page?.first == 128 && m.lineInput == "129" && m.authorized && !m.canBack,
                  "Initial preview follows the accepted source anchor without adding a spurious start-page history entry")
        }
        do {
            let f = Fixture(), m = f.model()
            f.unmappedRows = [64, 65]
            await ready(f, m)
            m.next(); await wait { !m.busy }
            let previous = m.page!, headings = m.headings!, target = previous.target(at: 66)!
            m.bind(identity: f.identity, sourceOffset: 5000)
            f.held = true
            m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 531 }
            check(m.page?.id == previous.id && m.headings?.id == headings.id && m.lineInput == "65"
                  && !m.authorized && !m.allows(target),
                  "Pending restoration retains the old page and skips generated rows when selecting its source anchor")
            f.release(); await wait { !m.busy }
            check(m.page?.first == 128 && m.page?.inventory.width == 80 && m.lineInput == "129"
                  && m.authorized && !m.canBack && !m.canForward,
                  "Reflow publishes the engine-resolved block position and retires obsolete flow-row history")
            check(!m.allows(target), "Old mapped rows cannot regain authority after source-anchored reflow")
        }
        do {
            let f = Fixture(), m = f.model()
            f.unmappedRows = Set(0..<64)
            m.bind(identity: f.identity, sourceOffset: 2)
            m.prepare(); await wait { !m.busy }
            check(m.authorized && f.requests.count == 1,
                  "An initial source start or BOM uses the known first page even when leading rows are unmapped")
            let before = m.page!, requests = f.requests.count, revocations = f.revocations
            m.widthInput = "80"; m.prepare()
            check(m.page?.id == before.id && m.authorized && !m.busy && f.requests.count == requests
                  && f.revocations == revocations && m.notice.contains("no mapped source region"),
                  "An all-generated page refuses unanchored reflow before disturbing accepted state")
            m.next(); await wait { !m.busy }
            m.prepare(); await wait { !m.busy }
            check(m.authorized && f.lastSourceAnchor == 515 && m.page?.inventory.width == 80,
                  "Moving to a mapped preview page makes anchored reflow available")
        }
        do {
            let f = Fixture(), m = f.model()
            m.bind(identity: f.identity, sourceOffset: UInt64.max)
            m.prepare(); await wait { !m.busy }
            check(f.lastSourceAnchor == f.identity.capturedBytes && m.page?.first == 1024 && m.page?.lines.isEmpty == true,
                  "A source EOF anchor is clamped to the retained capture and preserves the valid empty window")
            m.bind(identity: f.identity, sourceOffset: 0)
            f.totalLines = 2048
            m.widthInput = "80"; m.prepare(); await wait { !m.busy }
            check(f.lastSourceAnchor == f.identity.capturedBytes && m.page?.first == 2048 && m.authorized,
                  "Reflow restores EOF using source bytes rather than the old row count or another source-pane location")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.next(); await wait { !m.busy }
            let previous = m.page!, target = previous.target(at: 64)!
            f.held = true
            m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 515 }
            m.cancel()
            let requests = f.requests.count
            m.copy(target, mode: .renderedText) { _ in preconditionFailure("Canceled reflow copied an old row") }
            m.next(); m.back(); m.forward()
            f.release(); await settle()
            check(m.page?.id == previous.id && m.lineInput == "65" && !m.authorized && !m.busy
                  && f.requests.count == requests,
                  "Canceled anchor restoration preserves the accepted page and refuses its old navigation/copy authority")
            f.held = false
            m.bind(identity: f.identity, sourceOffset: 9000)
            m.widthInput = "72"; m.prepare(); await wait { !m.busy }
            check(m.authorized && f.lastSourceAnchor == 515 && m.page?.inventory.width == 72,
                  "Retry derives its anchor from the last accepted preview even while that page is read-only")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.next(); await wait { !m.busy }
            let previous = m.page!, headings = m.headings!
            f.held = true
            m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 515 }
            f.reject(.engine("DOCUMENT_INVALID_RANGE")); await wait { !m.busy }
            check(m.page?.id == previous.id && m.headings?.id == headings.id && m.lineInput == "65"
                  && !m.authorized && m.notice.contains("DOCUMENT_INVALID_RANGE"),
                  "An inaccessible source anchor reports failure without publishing the prepared start page")
        }
        for foreignCapture in [false, true] {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.next(); await wait { !m.busy }
            let previous = m.page!
            let foreign = Fixture()
            foreign.identity = Fixture.identity(owner: 99)
            foreign.generation = 1
            _ = try! foreign.response(.prepare(width: 96))
            f.held = true
            m.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 515 }
            f.release(replacement: .page(foreignCapture ? foreign.page(first: 128) : previous))
            await wait { !m.busy }
            check(m.page?.id == previous.id && m.lineInput == "65" && !m.authorized
                  && m.notice == AtlasReaderError.invalidResponse.message,
                  "Restoration rejects a wrong capture or old generation even when its page is otherwise coherent")
        }
        do {
            let f = Fixture(), m = f.model(), foreign = Fixture()
            foreign.identity = Fixture.identity(owner: 99)
            let response = try! foreign.response(.prepare(width: 96))
            m.bind(identity: f.identity, sourceOffset: 512)
            f.held = true
            m.prepare(); await wait { f.pending.count == 1 }
            f.release(replacement: response); await wait { !m.busy }
            check(m.page == nil && !m.authorized && f.requests.count == 1
                  && m.notice == AtlasReaderError.invalidResponse.message,
                  "A mismatched prepared capture is refused before submitting its source anchor")
        }
        for resolving in [false, true] {
            let f = Fixture(), m = f.model()
            m.bind(identity: f.identity, sourceOffset: 512)
            f.held = true
            m.prepare(); await wait { f.pending.count == 1 }
            if resolving {
                f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 512 }
            }
            let replacement = Fixture.identity(revision: 2)
            m.bind(identity: replacement, sourceOffset: 777)
            f.release(); await settle()
            check(m.page == nil && m.headings == nil && !m.authorized && !m.busy
                  && f.requests.count == (resolving ? 2 : 1),
                  "Replacing the capture at either stage suppresses stale publication and any unstarted anchor request")
            f.identity = replacement; f.held = false
            m.prepare(); await wait { !m.busy }
            check(m.authorized && m.page?.inventory.identity.revision == 2 && f.lastSourceAnchor == 777,
                  "A replacement capture follows its own source anchor")
        }
        do {
            let f = Fixture(), m = f.model()
            m.bind(identity: f.identity, sourceOffset: 512)
            f.held = true
            m.prepare(); await wait { f.pending.count == 1 }
            m.bind(identity: f.identity, sourceOffset: 9000)
            m.prepare(); await wait { f.pending.count == 2 }
            f.release(); await settle()
            check(f.requests.count == 2, "A superseded initial preparation cannot start its source lookup")
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 9000 }
            f.release(); await wait { !m.busy }
            check(m.authorized && m.page?.inventory.generation == 2,
                  "A replacement initial preparation captures the current source-reader position")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.next(); await wait { !m.busy }
            f.held = true
            m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 515 }
            m.bind(identity: f.identity, sourceOffset: 9000)
            m.widthInput = "100"; m.prepare(); await wait { f.pending.count == 2 }
            f.release(1); await wait { f.pending.count == 2 && f.lastSourceAnchor == 515 }
            f.release(1); await wait { !m.busy }
            let accepted = m.page!
            f.release(); await settle()
            check(m.authorized && m.page?.id == accepted.id && accepted.inventory.width == 100,
                  "A late first restoration cannot replace the latest width or displace the accepted source anchor")
        }
        do {
            let f = Fixture()
            var model: AtlasDocumentPreviewModel? = f.model()
            await ready(f, model!)
            f.held = true
            model!.widthInput = "80"; model!.prepare(); await wait { f.pending.count == 1 }
            f.release(); await wait { f.pending.count == 1 && f.lastSourceAnchor == 3 }
            weak var weakModel = model
            model = nil
            check(weakModel == nil, "The second-stage source lookup cannot retain a dismissed preview model")
            f.release(); await settle()
        }
        do {
            let f = Fixture(), m = f.model()
            f.exactSourceRows = true
            await ready(f, m)
            m.next(); await wait { !m.busy }
            m.next(); await wait { !m.busy }
            m.back(); await wait { !m.busy }
            let previous = m.page!, generation = f.generation
            m.bind(identity: f.identity, sourceOffset: previous.lines[0].enclosingOriginal!.start)
            f.failure = .engine("DOCUMENT_INVALID_RANGE")
            m.forward(); await wait { !m.busy }
            check(m.page?.id == previous.id && !m.authorized && !m.canBack && !m.canForward && m.canLocateSource,
                  "A failed navigation retains history while withdrawing its uncertain logical page token")
            m.fromSource(); await wait { !m.busy }
            let recovered = m.page!
            check(recovered.first == previous.first && recovered.id != previous.id && m.canBack && m.canForward,
                  "Source recovery at the accepted location preserves both history directions")
            f.held = true
            m.back(); await wait { f.pending.count == 1 }
            m.cancel(); f.release(); await settle()
            check(m.page?.id == recovered.id && !m.authorized && !m.canBack && !m.canForward && m.canLocateSource,
                  "A canceled navigation leaves accepted pixels readable with source-based recovery")
            f.held = false; m.fromSource(); await wait { !m.busy }
            check(m.page?.first == previous.first && m.canBack && m.canForward && f.generation == generation,
                  "Recovering a canceled history move preserves both destinations without reflow")
            m.forward(); await wait { !m.busy }
            check(m.page?.first == 128, "Recovery preserves the original Forward destination")
            m.back(); await wait { !m.busy }
            m.back(); await wait { !m.busy }
            check(m.page?.first == 0 && !m.canBack && m.canForward,
                  "Failure and cancellation neither consume nor duplicate Back history")
        }
    }

    @MainActor private static func externalWebLinks() async {
        // The real URL policy is exercised without opening a browser or making
        // a network request. Native OS handoff remains a physical-Mac lane.
        let allowed = [
            "https://example.invalid/docs?q=a%20b#section", "http://localhost:8080/",
            "HTTPS://example.invalid/path", "https://[::1]:8443/guide",
            "https://xn--bcher-kva.example/guide", "https://example.invalid/文档?q=é",
            "https://example.invalid/%252e%252e?value=%252f",
        ]
        for destination in allowed {
            check(AtlasExternalWebLink(destination) != nil, "A supported web destination was refused: \(destination)")
        }
        let prefix = "https://example.invalid/"
        let boundary = prefix + String(repeating: "a", count: AtlasReaderDocumentLimits.destinationBytes - prefix.utf8.count)
        check(AtlasExternalWebLink(boundary) != nil && AtlasExternalWebLink(boundary + "a") == nil,
              "The URL byte allowance must include the complete destination")
        let escaped = "https://example.invalid/a%2Fb?q=%252f#part%202"
        check(AtlasExternalWebLink(escaped)?.url.absoluteString == escaped,
              "The OS must receive original percent escapes, not a second decoded interpretation")
        for destination in [
            "", "../guide.md", "file:///tmp/source", "file://remote/path", "javascript:alert(1)",
            "mailto:test@example.invalid", "ftp://example.invalid/file", "//example.invalid/path",
            "https:example.invalid/path", "https:///path", "https://", "https://example.invalid:",
            "https://user@example.invalid/", "https://user:secret@example.invalid/", "https://@example.invalid/",
            "https://example.invalid%40other.invalid/", "https://%65xample.invalid/", "https://例子.invalid/",
            "https://example.invalid:65536/", "https://example.invalid:0/", "https://example.invalid:-1/",
            " https://example.invalid", "https://example.invalid ", "https://example.invalid/a b",
            "https://example.invalid/\nforged", "https://example.invalid/%0a", "https://example.invalid/%0D%0a",
            "https://example.invalid/%00", "https://example.invalid/\u{202e}txt", "https://example.invalid/%E2%80%AEtxt",
            "https://example.invalid/\u{2066}x", "https://example.invalid/%C2%85", "https://example.invalid/%E2%80%A8",
            "https://example.invalid/\\other", "https://example.invalid/%5cother", "https://example.invalid/%",
            "https://example.invalid/%0", "https://example.invalid/%GG", "https://example.invalid/%FF",
        ] {
            check(AtlasExternalWebLink(destination) == nil, "An unsafe or ambiguous destination reached URL admission")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 4)!, previous = m.page!
            var opened: [String] = []
            m.openLink(target); await wait { !m.busy }
            check(opened.isEmpty && m.notice.contains("No browser"), "Ordinary classification must remain inert")
            check(m.canOpenExternalLink(target), "A retained HTTP(S) target should enable the explicit action")
            f.held = true
            m.openExternalLink(target) { link in
                check(!m.busy && m.allows(target), "Browser callback ran before worker drain or after revocation")
                opened.append(link.url.absoluteString); return true
            }
            await wait { f.pending.count == 1 }
            m.openExternalLink(target) { _ in opened.append("duplicate"); return true }
            await settle()
            check(opened.isEmpty && f.pending.count == 1, "Handoff preceded verification or a second click queued a duplicate")
            f.release(); await wait { !m.busy }; await settle()
            check(opened == [f.externalDestination] && m.page?.id == previous.id && !m.canBack,
                  "Explicit web handoff must preserve source and navigation while passing the verified URL once")
            check(m.notice == "Sent the link to your default browser.", "Successful OS acceptance was not reported")
            f.held = false
            f.failure = .engine("DOCUMENT_STALE_GENERATION")
            m.openExternalLink(target) { _ in opened.append("failed verification"); return true }
            await wait { !m.busy }
            check(opened == [f.externalDestination] && m.notice.contains("DOCUMENT_STALE_GENERATION"),
                  "Failed retained-link verification still invoked the browser adapter")
            m.openExternalLink(target) { _ in false }; await wait { !m.busy }
            check(m.notice.contains("could not open") && m.page?.id == previous.id,
                  "OS refusal must remain visible without replacing the source")
            m.openExternalLink(target) { _ in m.close(); return true }; await wait { !m.busy }; await settle()
            check(m.page == nil && m.links == nil && m.notice.isEmpty,
                  "A reentrant browser adapter revived a closed preview")
        }
        for interruption in ["cancel", "reflow", "rebind", "close", "reload"] {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 4)!
            var opens = 0
            f.held = true
            m.openExternalLink(target) { _ in opens += 1; return true }
            await wait { f.pending.count == 1 }
            switch interruption {
            case "cancel": m.cancel()
            case "reflow": m.widthInput = "80"; m.prepare(); await wait { f.pending.count == 2 }
            case "rebind": m.bind(identity: Fixture.identity(revision: 2), sourceOffset: 0)
            case "reload": m.cancel(silent: true); m.prepareLinks(); await wait { f.pending.count == 2 }
            default: m.close()
            }
            f.held = false
            while !f.pending.isEmpty { f.release() }
            await settle(); await wait { !m.busy }
            check(opens == 0, "A \(interruption) preview still delivered a delayed browser action")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 4)!, requests = f.requests.count
            var opens = 0
            for id: UInt64 in [1, 2, 3, 5] {
                m.openExternalLink(m.links!.target(id: id)!) { _ in opens += 1; return true }
            }
            check(f.requests.count == requests && opens == 0, "Another link classification acquired web authority")
            m.nextLinks(); await wait { !m.busy }
            let pagedRequests = f.requests.count
            m.openExternalLink(target) { _ in opens += 1; return true }
            check(f.requests.count == pagedRequests && opens == 0, "An obsolete link-page target reached the worker")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 4)!, before = m.page!
            var opens = 0
            f.held = true
            m.openExternalLink(target) { _ in opens += 1; return true }
            await wait { f.pending.count == 1 }
            let substituted = AtlasReaderDocumentLinkTarget(inventory: target.inventory,
                pageID: UUID(), link: target.link)
            f.release(replacement: .link(.init(target: substituted, page: nil)))
            await wait { !m.busy }
            check(opens == 0 && m.page?.id == before.id && m.notice == AtlasReaderError.invalidResponse.message,
                  "A mismatched verified response reached the browser")
            m.openExternalLink(target) { _ in opens += 1; return true }
            await wait { f.pending.count == 1 }
            f.release(replacement: .link(.init(target: target, page: f.page(first: 256))))
            await wait { !m.busy }
            check(opens == 0 && m.page?.id == before.id,
                  "A source-navigation response acquired external handoff authority")
        }
        for destination in ["javascript:alert(1)", "https://user:secret@example.invalid/", "https://example.invalid/%0a"] {
            let f = Fixture(), m = f.model()
            f.externalDestination = destination
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 4)!, requests = f.requests.count
            var opens = 0
            check(!m.canOpenExternalLink(target), "Classification alone enabled an unsafe external action")
            m.openExternalLink(target) { _ in opens += 1; return true }
            check(opens == 0 && f.requests.count == requests && m.notice.contains("Only absolute HTTP"),
                  "A disallowed address reached the worker or OS adapter")
        }
    }

    @MainActor private static func documentFindHighlights() async {
        func line(_ id: UInt64, _ text: String, _ start: UInt64, _ end: UInt64,
                  block: AtlasDocumentByteRange? = nil) -> AtlasReaderDocumentLine {
            .init(id: id, text: text, rendered: .init(start: start, end: end), enclosingOriginal: block)
        }
        func page(_ lines: [AtlasReaderDocumentLine], generation: UInt64 = 1) -> AtlasReaderDocumentPage {
            let inventory = AtlasReaderDocumentInventory(identity: Fixture.identity(), generation: generation,
                width: 96, totalLines: (lines.last?.id ?? 0) + 1, totalHeadings: 0,
                renderedBytes: max(1024, lines.map(\.rendered.end).max() ?? 0), sourceBase: 3)
            return .init(id: UUID(), inventory: inventory, first: lines.first?.id ?? 0, lines: lines,
                next: nil, wholeDocumentVisible: false)
        }
        func target(_ page: AtlasReaderDocumentPage, _ needle: String, _ start: UInt64,
                    _ end: UInt64, id: UInt64 = 1) -> AtlasReaderDocumentMatchTarget {
            .init(inventory: page.inventory, pageID: UUID(), needle: needle,
                match: .init(id: id, rendered: .init(start: start, end: end), firstLine: page.first))
        }
        func highlight(_ page: AtlasReaderDocumentPage, _ target: AtlasReaderDocumentMatchTarget,
                       _ row: Int = 0) -> NSRange? {
            AtlasRenderedFindHighlight.range(in: page.lines[row], page: page, target: target)
        }
        do {
            let block = AtlasDocumentByteRange(start: 3, end: 31)
            let first = line(0, "bold", 0, 5, block: block)
            let p = page([first, line(1, "phrase", 5, 11, block: block)])
            check(AtlasRenderedFindHighlight.enclosingBlock(in: p, target: target(p, "bold phrase", 0, 11)) == block,
                  "A wrapped match can reveal one verified enclosing block")
            let other = page([first, line(1, "phrase", 5, 11, block: .init(start: 31, end: 52))])
            check(AtlasRenderedFindHighlight.enclosingBlock(in: other, target: target(other, "bold phrase", 0, 11)) == nil,
                  "A cross-block match never selects an approximate styled block")
            check(AtlasRenderedFindHighlight.enclosingBlock(in: p, target: target(p, " ", 4, 5)) == nil
                  && AtlasRenderedFindHighlight.enclosingBlock(in: p, target: target(p, "bold phrase!", 0, 12)) == nil,
                  "Trimmed-only matches and matches continuing outside the page remain in Text")
        }
        do {
            let p = page([line(0, "hit then hit", 0, 12)])
            check(highlight(p, target(p, "hit", 9, 12, id: 2)) == NSRange(location: 9, length: 3),
                "Only the selected repeated occurrence receives a highlight")
            check(highlight(p, target(p, "hit", 0, 3)) == NSRange(location: 0, length: 3),
                "Selecting an earlier occurrence moves the exact text decoration")
        }
        do {
            let p = page([line(0, "bold", 0, 5), line(1, "phrase", 5, 11)])
            let hit = target(p, "bold phrase", 0, 11)
            check(highlight(p, hit) == NSRange(location: 0, length: 4)
                    && highlight(p, hit, 1) == NSRange(location: 0, length: 6),
                "A wrapped phrase highlights both visible segments without inventing its trimmed space")
            let later = AtlasReaderDocumentPage(id: UUID(), inventory: p.inventory, first: 1,
                lines: [p.lines[1]], next: nil, wholeDocumentVisible: false)
            check(highlight(later, hit) == NSRange(location: 0, length: 6),
                "A later page can display the remaining segment of a match that began on the previous page")
            check(highlight(p, target(p, " ", 4, 5)) == nil
                    && highlight(p, target(p, " ", 4, 5), 1) == nil,
                "Layout trailing whitespace does not highlight an adjacent character")
        }
        do {
            let p = page([line(0, "left", 0, 4), line(1, "right", 5, 10), line(2, "", 10, 11)])
            let hit = target(p, "ft\nri", 2, 7)
            check(highlight(p, hit) == NSRange(location: 2, length: 2)
                    && highlight(p, hit, 1) == NSRange(location: 0, length: 2),
                "Visible portions of a match spanning a rendered separator remain exact")
            let separator = target(p, "\n", 4, 5)
            check(p.lines.indices.allSatisfy { highlight(p, separator, $0) == nil },
                "A separator-only match keeps its context without a false visible highlight")
            check(highlight(p, target(p, "\n", 10, 11), 2) == nil,
                "The blank-row placeholder is not part of the rendered match")
        }
        do {
            let p = page([line(0, "π😀 café e\u{301}!", 0, 17)])
            check(highlight(p, target(p, "café e\u{301}", 7, 16)) == NSRange(location: 4, length: 7),
                "UTF-8 coordinates become bounded UTF-16 text attributes after a non-BMP prefix")
            check(highlight(p, target(p, "\u{301}", 14, 16)) == NSRange(location: 10, length: 1),
                "A combining scalar retains its own exact text coordinate")
            check(highlight(p, target(p, "cafe\u{301}", 7, 13)) == nil,
                "Canonical equivalence cannot replace the selected query bytes")
            check(highlight(p, target(p, "x", 3, 4)) == nil,
                "A forged scalar-interior range cannot produce a highlight")
        }
        do {
            let accepted = line(0, "cafe\u{301}", 0, 6), substituted = line(0, "café", 0, 6)
            let p = page([accepted])
            check(accepted.text == substituted.text && !accepted.text.utf8.elementsEqual(substituted.text.utf8),
                "The membership negative control has canonically equal text with distinct original bytes")
            check(AtlasRenderedFindHighlight.range(in: substituted, page: p,
                target: target(p, "café", 0, 5)) == nil,
                "A canonically equivalent forged row cannot replace the accepted page's actual UTF-8 text")
            check(highlight(p, target(p, "cafe\u{301}", 0, 6)) == NSRange(location: 0, length: 5),
                "The accepted decomposed spelling still receives its exact text highlight")
        }
        do {
            let p = page([line(0, "needle", 0, 6)]), hit = target(page([line(0, "needle", 0, 6)]), "needle", 0, 6)
            check(highlight(p, hit) == NSRange(location: 0, length: 6),
                "Independent response pages can agree on the same immutable logical inventory")
            let replacement = page(p.lines, generation: 2)
            check(highlight(replacement, hit) == nil, "A replacement layout cannot borrow an old match range")
            check(AtlasRenderedFindHighlight.range(in: line(0, "other!", 0, 6), page: p, target: hit) == nil,
                "A row absent from the accepted page cannot borrow its identity")
            for invalid in [target(p, "need", 0, 6), target(p, "noodle", 0, 6),
                            target(p, "", 0, 0), target(p, "needle", 2, 1),
                            target(p, "needle", UInt64.max - 6, UInt64.max)] {
                check(highlight(p, invalid) == nil, "Invalid range, query, or visible bytes received a highlight")
            }
            let long = page([line(0, String(repeating: "a", count: 1025), 0, 1025)])
            check(highlight(long, target(long, String(repeating: "a", count: 1024), 0, 1024))
                    == NSRange(location: 0, length: 1024)
                    && highlight(long, target(long, String(repeating: "a", count: 1025), 0, 1025)) == nil,
                "The inclusive query-byte allowance also bounds highlight matching work")
            let clipped = page([line(0, "needle", 0, 5)])
            check(highlight(clipped, target(clipped, "needle", 0, 6)) == nil,
                "Visible text wider than its claimed rendered range is refused")
            let large = page([line(0, String(repeating: "a", count: 256 * 1024 + 1), 0, 256 * 1024 + 1)])
            check(highlight(large, target(large, "a", 0, 1)) == nil, "Decoration cannot enlarge the row text budget")
            // Pure coordinate arithmetic only: the production Find decoder
            // separately enforces its much smaller document scan allowance.
            let high = page([line(0, "needle", UInt64.max - 6, UInt64.max)])
            check(highlight(high, target(high, "needle", UInt64.max - 6, UInt64.max)) == NSRange(location: 0, length: 6),
                "Global full-width offsets are subtracted before conversion to native local indices")
        }
        func fixture() -> Fixture {
            let f = Fixture()
            f.exactSourceRows = true
            f.findOffsets = [279, 295, 311]
            f.rowText = [17: "Row 17 needle", 18: "Row 18 needle", 19: "Row 19 needle"]
            return f
        }
        do {
            let f = fixture(), m = f.model(richSupported: true)
            await ready(f, m)
            m.findInput = "needle"; m.find(); await wait { !m.busy }
            let first = m.page!, row = first.lines[0]
            check(!m.showsStyled && m.findHighlight(for: row, pageID: first.id) == NSRange(location: 7, length: 6),
                "Find opens Text with the selected occurrence visibly identified")
            check(m.findHighlight(for: first.lines[1], pageID: first.id) == nil,
                "Another identical phrase on this page is not the selected occurrence")
            m.nextFind(); await wait { !m.busy }
            let second = m.page!
            check(m.selectedFindID == 2
                    && m.findHighlight(for: second.lines[0], pageID: second.id) == NSRange(location: 7, length: 6),
                "Next match moves both the logical page and its selected highlight")
            check(m.findHighlight(for: row, pageID: first.id) == nil
                    && m.findHighlight(for: second.lines[0], pageID: first.id) == nil,
                "An old view token cannot lend its match decoration to a replacement page")
            m.widthInput = "80"; m.prepare(); await wait { !m.busy }
            check(m.findResults == nil && m.showsStyled && m.findHighlight(for: row, pageID: first.id) == nil,
                "Reflow revokes old matches and restores the user's Styled preference after temporary Text Find")
            m.selectStyled(false); await wait { !m.busy }
            m.find(); await wait { !m.busy }
            m.widthInput = "88"; m.prepare(); await wait { !m.busy }
            check(!m.showsStyled, "An explicit Text choice remains Text after Find and reflow")
        }
        do {
            let f = fixture(), m = f.model()
            await ready(f, m)
            m.findInput = "needle"; m.find(); await wait { !m.busy }
            let prior = m.page!, row = prior.lines[0]
            f.holdFindWindow = true; m.nextFind(); await wait { f.pending.count == 1 }
            check(m.findHighlight(for: row, pageID: prior.id) == nil,
                "Pending match navigation cannot leave an old highlight authorized")
            m.cancel(); f.release(); await settle()
            check(m.page?.id == prior.id && m.findHighlight(for: row, pageID: prior.id) == nil,
                "A canceled late context page cannot publish its match decoration")
            f.holdFindWindow = false; m.find(); await wait { !m.busy }
            let recovered = m.page!
            check(m.findHighlight(for: recovered.lines[0], pageID: recovered.id) == NSRange(location: 7, length: 6),
                "A fresh Find restores a verified highlight after canceled context navigation")
            f.held = true; m.find(); await wait { f.pending.count == 1 }
            m.findInput = "different"; f.release(); await settle()
            check(m.findResults == nil && m.findHighlight(for: recovered.lines[0], pageID: recovered.id) == nil,
                "Editing the query revokes both accepted and late Find decorations")
            m.bind(identity: Fixture.identity(revision: 2), sourceOffset: 0)
            check(m.findHighlight(for: recovered.lines[0], pageID: recovered.id) == nil,
                "Replacing the capture cannot reuse a prior rendered range")
            m.close()
            check(m.page == nil && m.findResults == nil, "Closing releases the Find presentation state")
        }
    }

    @MainActor private static func styledDocumentFind() async {
        let f = Fixture(), m = f.model(richSupported: true)
        f.findStartLine = 18; f.findOffsets = [295, 311]
        f.rowText = [18: "Row 18 needle", 19: "Row 19 needle"]
        await ready(f, m)
        let departure = m.displayPage!, initialCount = f.requests.count
        m.findInput = "needle"; m.find(); await wait { !m.busy }
        let text = m.page!, styled = m.displayPage!, block = text.lines[0].enclosingOriginal
        check(m.showsStyled && styled.first == 9 && block != nil
              && m.styledFindBlock(on: styled) == block && m.styledFindBlock(on: departure) == nil,
              "Find from Styled opens the shared source block and retires the old view token")
        check(f.requests.count == initialCount + 3 && m.canGoBackInStyled
              && m.findHighlight(for: text.lines[0], pageID: text.id) == nil,
              "The retained layout is remapped with one request and keeps the previous reading location")
        let requests = f.requests.count
        m.showExactFindMatch()
        check(!m.showsStyled && m.page?.id == text.id && m.selectedFindID == 1
              && m.findHighlight(for: text.lines[0], pageID: text.id) == NSRange(location: 7, length: 6)
              && f.requests.count == requests, "Exact Text reuses the same selected occurrence and accepted logical page")
        m.showStyledFindBlock(); await wait { !m.busy }
        m.backInStyled(); await wait { !m.busy }
        check(m.displayPage?.first == departure.first && m.canShowExactFindMatch,
              "Styled Back returns to the location before the Find jump")
        m.showExactFindMatch(); await wait { !m.busy }
        check(!m.showsStyled && m.page?.first == 18 && m.selectedFindID == 1,
              "Returning from a different logical page reopens the selected occurrence")
        m.showStyledFindBlock(); await wait { !m.busy }
        m.nextFind(); await wait { !m.busy }
        let fallback = m.page!
        check(!m.showsStyled && m.selectedFindID == 2 && fallback.first == 19
              && m.findHighlight(for: fallback.lines[0], pageID: fallback.id) == NSRange(location: 7, length: 6),
              "A shaped response naming a different original block preserves the exact Text result")

        m.selectStyled(true); await wait { !m.busy }
        f.holdDisplay = true
        m.find(); await wait { f.pending.count == 1 }
        check(!m.showsStyled && m.selectedFindID == 1, "The exact context is available before typography returns")
        f.reject(.unavailable); await wait { !m.busy }
        check(!m.showsStyled && m.canShowStyledFindBlock && m.notice.contains("exact match in Text"),
              "A worker failure keeps the exact context and allows a deliberate retry")
        m.showStyledFindBlock(); await wait { f.pending.count == 1 }
        m.findInput = "different"; f.release(); await settle()
        check(m.findResults == nil && !m.showsStyled && !m.busy && !m.canShowStyledFindBlock,
              "Editing the query cancels an in-flight styled reveal and revokes its marker")
    }

    @MainActor private static func documentFind() async {
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            await ready(f, m)
            check(m.showsStyled, "Find fixture begins with the accepted styled preview")
            let prior = m.page!, oldRow = prior.target(at: 0)!
            m.findInput = "bold line"; m.find(); await wait { !m.busy }
            check(m.findResults?.rows.count == 128 && m.findResults?.total == 130 && m.selectedFindID == 1,
                  "Find keeps one bounded page and the complete count")
            check(m.page?.first == 17 && !m.showsStyled && m.canBack && !m.allows(oldRow),
                  "Successful Find opens Text context and retires the previous row token")
            let oldMatch = m.findResults!.target(id: 128)!
            m.openFindMatch(oldMatch); await wait { !m.busy }
            check(m.selectedFindID == 128 && m.page?.first == 144, "An accepted Find target navigates by its flow context")
            m.nextFind(); await wait { !m.busy }
            check(m.findResults?.first == 128 && m.findResults?.rows.count == 2 && m.selectedFindID == 129,
                  "Next match fetches the next bounded match page")
            check(!m.allowsFind(oldMatch), "Pagination revived an old Find page UUID")
            m.previousFind(); await wait { !m.busy }
            check(m.findResults?.first == 0 && m.selectedFindID == 128 && m.page?.first == 144,
                  "Previous match loads its preceding match page")
            let current = m.findResults!.target(id: 128)!, calls = f.requests.count
            m.findInput = "other"
            check(m.findResults == nil && m.selectedFindID == nil && !m.allowsFind(current),
                  "Query editing synchronously revokes accepted match targets")
            m.openFindMatch(current)
            check(f.requests.count == calls, "An edited query reused an old match token")
        }
        do {
            let f = Fixture(), m = f.model(richSupported: true)
            await ready(f, m)
            let previous = m.page!
            f.findTotal = 0; m.findInput = "absent"; m.find(); await wait { !m.busy }
            check(m.findResults?.total == 0 && m.selectedFindID == nil && m.page?.id == previous.id && m.showsStyled,
                  "Zero matches preserve the accepted document and its presentation")
            check(m.findStatus.contains("No matches") && !m.canNextFind && !m.canPreviousFind && m.authorized,
                  "Empty Find reports a complete zero without navigation authority")
        }
        do {
            let f = Fixture()
            f.totalLines = 0; f.totalHeadings = 0; f.findTotal = 2; f.renderedBytes = 2
            let m = f.model()
            await ready(f, m)
            m.findInput = "\n"; m.find(); await wait { !m.busy }
            check(m.findResults?.total == 2 && m.page?.lines.isEmpty == true && m.page?.first == 0,
                  "Rendered separators in a zero-flow document keep their count and empty context")
            check(m.findStatus.contains("no displayed flow row"), "Empty context was mislabeled as no match")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let previous = m.page!
            f.held = true; m.findInput = "Café"; m.find()
            await wait { f.pending.count == 1 }
            m.findInput = "Cafe\u{301}"
            check(!m.busy && m.findResults == nil && m.page?.id == previous.id && m.authorized,
                  "Byte-distinct canonical-equivalent edit cancels Find without replacing the source page")
            f.release(); await settle()
            check(m.findResults == nil && f.requests.count == 2, "Canceled Find launched match navigation")
            m.find(); await wait { f.pending.count == 1 }
            let accepted = f.matches(needle: "Cafe\u{301}", first: 0)
            let wrongEcho = AtlasReaderDocumentMatches(id: accepted.id, inventory: accepted.inventory,
                needle: "Café", first: accepted.first, rows: accepted.rows, total: accepted.total, next: accepted.next)
            f.release(replacement: .matches(wrongEcho)); await wait { !m.busy }
            check(m.page?.id == previous.id && m.findResults == nil && m.notice == AtlasReaderError.invalidResponse.message,
                  "Canonical-equivalent typed query echo gained authority")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let previous = m.page!
            f.holdFindWindow = true; m.findInput = "line"; m.find()
            await wait { f.pending.count == 1 }
            check(!m.authorized && m.page?.id == previous.id, "Pending context navigation must retain read-only old pixels")
            m.findInput = "replacement"
            check(!m.busy && m.canFind && !m.authorized && m.findResults == nil,
                  "Canceled match navigation cannot prevent a fresh retained-text Find")
            f.release(); await settle()
            check(m.page?.id == previous.id && m.findResults == nil, "Canceled context window replaced the page")
            f.holdFindWindow = false; f.findTotal = 0
            m.find(); await wait { !m.busy }
            check(m.findResults?.total == 0 && m.page?.id == previous.id && !m.authorized && m.canFind,
                  "A zero-hit retry must preserve read-only row authority and allow another Find")
            f.findTotal = 2; m.findInput = "recovery"; m.find(); await wait { !m.busy }
            check(m.authorized && m.selectedFindID == 1 && m.page?.first == 17,
                  "A successful fresh Find recovers from canceled context navigation without reflow")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.findInput = "line"; m.find(); await wait { !m.busy }
            let prior = m.page!, target = m.findResults!.target(id: 2)!
            f.failure = .engine("DOCUMENT_WINDOW_REFUSED")
            m.openFindMatch(target); await wait { !m.busy }
            check(m.page?.id == prior.id && !m.authorized && m.canFind,
                  "Failed match navigation preserves pixels and a fresh Find route")
            m.findInput = "retry"; m.find(); await wait { !m.busy }
            check(m.authorized && m.selectedFindID == 1, "Fresh Find did not recover a failed match navigation")
            let beforeReflow = m.findResults!.target(id: 1)!
            m.widthInput = "80"; m.prepare(); await wait { !m.busy }
            check(m.findResults == nil && !m.allowsFind(beforeReflow), "Reflow retained stale Find targets")
            m.find(); await wait { !m.busy }
            let old = m.findResults!.target(id: 1)!
            m.close()
            check(m.findInput.isEmpty && m.findResults == nil && !m.allowsFind(old), "Close retained rendered Find state")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let previous = m.page!
            f.held = true; m.findInput = "first"; m.find(); await wait { f.pending.count == 1 }
            m.findInput = "second"; m.find(); await wait { f.pending.count == 2 }
            f.release(0); await settle()
            check(m.busy && m.findResults == nil && m.page?.id == previous.id, "Old query completion replaced a newer operation")
            f.held = false; f.release(); await wait { !m.busy }
            check(m.findResults?.needle == "second" && m.selectedFindID == 1, "New query did not own the accepted page")
        }
        do {
            let f = Fixture(), m = f.model(findSupported: false)
            await ready(f, m)
            let calls = f.requests.count
            m.findInput = "line"; m.find()
            check(!m.canFind && f.requests.count == calls, "Optional Find capability caused unsupported foreign work")
        }
        do {
            let f = Fixture()
            f.renderedBytes = AtlasReaderDocumentLimits.findScanBytes + 1
            let m = f.model()
            await ready(f, m)
            let previous = m.page!, calls = f.requests.count
            m.findInput = "line"; m.find()
            check(!m.canFind && f.requests.count == calls && m.page?.id == previous.id && m.findStatus.contains("16 MiB"),
                  "Over-budget Find should retain the readable preview")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let calls = f.requests.count
            for needle in ["", "\0", String(repeating: "é", count: 513)] {
                m.findInput = needle; m.find()
            }
            check(f.requests.count == calls && m.authorized, "Invalid Find input disturbed the accepted document")
        }
    }

    @MainActor private static func documentLinks() async {
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            let page = m.page!
            m.prepareLinks(); await wait { !m.busy }
            check(m.links?.rows.count == 64 && m.page?.id == page.id && m.canLinksNext,
                  "Loading links does not replace the flow or claim full list visibility")
            check(m.linkCoverage.contains("130 parsed occurrences") && m.linkCoverage.contains("not an inline span"),
                  "Link evidence and completeness are explicit")
            let old = m.links!.target(id: 1)!
            m.nextLinks(); await wait { !m.busy }
            check(m.links?.first == 64 && m.canLinksBack, "Link occurrences have independent pagination")
            let calls = f.requests.count
            m.openLink(old)
            check(f.requests.count == calls, "A stale link-list row reached the worker")
            m.nextLinks(); await wait { !m.busy }
            check(m.links?.rows.count == 2 && !m.canLinksNext, "Short final link page remains complete")
            m.previousLinks(); await wait { !m.busy }
            m.previousLinks(); await wait { !m.busy }
            check(m.links?.first == 0 && !m.allows(old), "Back does not resurrect an old link-page token")
            let heading = m.links!.target(id: 1)!
            m.openLink(heading); await wait { !m.busy }
            check(m.page?.first == 256 && m.canBack, "Parsed heading activation enters navigation history")
            m.back(); await wait { !m.busy }
            check(m.page?.first == 0 && m.canForward, "Back restores the page before a heading link")
            m.forward(); await wait { !m.busy }
            let start = m.links!.target(id: 2)!
            m.openLink(start); await wait { !m.busy }
            check(m.page?.first == 0 && m.canBack, "The document-start link navigates without a heading slug")
            m.widthInput = "80"; m.prepare(); await wait { !m.busy }
            check(m.links == nil && !m.allows(heading), "Reflow revokes link targets together with rendered rows")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let before = m.page!, target = m.links!.target(id: 1)!
            f.failure = .engine("DOCUMENT_HEADING_MISSING")
            m.openLink(target); await wait { !m.busy }
            check(m.page?.id == before.id && !m.authorized && m.canLocateSource
                  && !m.canBack && m.notice.contains("DOCUMENT_HEADING_MISSING"),
                  "A missing heading preserves readable pixels and recovery without reusing uncertain row authority")
            m.fromSource(); await wait { !m.busy }
            let recovered = m.page!
            check(m.authorized && recovered.first == before.first && recovered.id != before.id && f.generation == 1,
                  "A rejected same-document link recovers with a fresh page token without reflow")
            for id: UInt64 in [3, 4, 5] {
                let calls = f.requests.count
                m.openLink(m.links!.target(id: id)!); await wait { !m.busy }
                check(m.page?.id == recovered.id && m.authorized && !m.canBack
                      && f.requests.count == calls + 1 && !m.notice.isEmpty,
                      "Local/external/unsupported verification executes without retiring the unchanged logical page")
            }
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 3)!
            var navigations = 0
            f.held = true
            m.openLink(target, openLocal: { _ in navigations += 1 })
            await wait { f.pending.count == 1 }
            m.cancel(); f.release(); await settle()
            check(navigations == 0 && !m.busy, "Canceled local-link classification delivered a later host callback")
            m.openLink(target, openLocal: { received in
                check(received == target && !m.busy, "Host callback lost the qualified row or ran before worker release")
                navigations += 1
                m.close()
            })
            await wait { f.pending.count == 1 }
            f.release(); await wait { !m.busy }; await settle()
            check(navigations == 1 && m.page == nil && m.links == nil && m.notice.isEmpty,
                  "Reentrant local navigation republished closed preview state")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            m.prepareLinks(); await wait { !m.busy }
            let target = m.links!.target(id: 1)!, previous = m.page!
            f.held = true
            m.openLink(target); await wait { f.pending.count == 1 }
            let foreign = Fixture()
            foreign.identity = Fixture.identity(owner: 99)
            _ = try! foreign.response(.prepare(width: 96))
            f.release(replacement: .link(.init(target: target, page: foreign.page(first: 256))))
            await wait { !m.busy }
            check(m.page?.id == previous.id && !m.authorized && m.canLocateSource
                  && !m.canBack && m.notice == AtlasReaderError.invalidResponse.message,
                  "A foreign capture cannot replace source or retain old row authority through link activation")
            f.held = false; m.fromSource(); await wait { !m.busy }
            check(m.authorized && m.page?.first == previous.first && m.page?.id != previous.id && f.generation == 1,
                  "Source recovery renews logical authority before another same-document link")
            f.held = true
            m.openLink(target); await wait { f.pending.count == 1 }
            m.bind(identity: Fixture.identity(owner: 2), sourceOffset: 0)
            f.release(); await settle()
            check(m.page == nil && m.links == nil && !m.authorized,
                  "A delayed link revived an old capture after replacement")
        }
        do {
            let f = Fixture(), m = f.model()
            await ready(f, m)
            f.held = true
            m.prepareLinks(); await wait { f.pending.count == 1 }
            let complete = f.links(first: 0)
            let partial = AtlasReaderDocumentLinks(id: UUID(), inventory: complete.inventory, first: 0,
                rows: complete.rows, next: complete.next, total: complete.total, seen: 150,
                diagnostics: 2, truncated: true, complete: false)
            f.release(replacement: .links(partial)); await wait { !m.busy }
            check(m.linkCoverage.contains("incomplete") && m.linkCoverage.contains("2 parser diagnostics")
                  && m.linkCoverage.contains("omitted"), "Partial extraction was presented as complete navigation")
            let target = m.links!.target(id: 1)!
            m.prepareLinks(); await wait { f.pending.count == 1 }
            check(m.links == nil && !m.allows(target), "Link reprepare left old rows active while foreign work ran")
            m.cancel(); f.release(); await settle()
            check(m.links == nil, "Canceled link inventory revived its prior authority")
        }
    }
}

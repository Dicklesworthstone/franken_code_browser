import SwiftUI
import AppKit
import CoreText

/// Native drawing of the supplied glyph IDs. The engine owns all wrapping,
/// shaping, layout and source correspondence. Selection is bounded to one
/// displayed run and uses its supplied cluster carets, including ligatures.
@MainActor struct AtlasDocumentDisplayView: View {
    let page: AtlasDocumentDisplayPage
    let fonts: [AtlasDocumentDisplayFont]
    let enabled: Bool
    var canPrevious = false
    var canNext = false
    var arrival: AtlasDocumentPageTurn?
    var findBlock: AtlasDocumentByteRange?
    var turnPage: ((AtlasDocumentPageTurn) -> Bool)?
    let copySelection: (AtlasDocumentDisplaySelectionTarget, AtlasReaderDocumentCopyMode) -> Void
    let openSource: (AtlasDocumentDisplayItem) -> Void
    @State private var selected: AtlasDocumentDisplaySelectionTarget?
    @AtlasAppearance private var appearance

    private var currentSelection: AtlasDocumentDisplaySelectionTarget? {
        guard let selected,
              page.selectionTarget(itemIndex: selected.itemIndex, range: selected.rendered) == selected else { return nil }
        return selected
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(findBlock == nil ? "Drag to select within one text run. ⌘A selects that run; ⌘C copies reading text."
                    : "Marked elements belong to the Markdown block containing this match.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Menu("Copy selection") {
                    if let target = currentSelection {
                        Button("Copy selected reading text") { copySelection(target, .renderedText) }
                        if target.enclosingOriginal != nil {
                            Button("Copy enclosing Markdown block") { copySelection(target, .enclosingMarkdownText) }
                        }
                    }
                }
                .disabled(!enabled || currentSelection == nil)
                .accessibilityHint("Copies selected text from one displayed run. Markdown copy includes the entire enclosing block.")
                Menu("Show source") {
                    ForEach(page.items.filter { $0.original != nil && $0.readingText != nil }) { item in
                        Button(String((item.readingText ?? "").prefix(90))) { openSource(item) }
                    }
                }
                .disabled(!enabled || !page.inventory.qualifiedSources)
                .accessibilityLabel("Show the enclosing Markdown for a displayed element")
            }.padding(8)
            DisplayScrollCanvas(page: page, fonts: fonts, palette: appearance,
                enabled: enabled, canPrevious: canPrevious, canNext: canNext,
                arrival: arrival, findBlock: findBlock, turnPage: turnPage,
                selectionChanged: { selected = $0 }, copySelection: copySelection, openSource: openSource)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityRepresentation {
                    VStack(alignment: .leading) {
                        if let selection = currentSelection {
                            Text(verbatim: selection.selectedText).accessibilityLabel("Selected reading text")
                                .accessibilityValue(selection.selectedText)
                            Button("Copy selected reading text") { copySelection(selection, .renderedText) }
                                .disabled(!enabled)
                        }
                        ForEach(page.items) { item in
                            if let text = item.readingText {
                                if let target = page.selectionTarget(itemIndex: item.id) {
                                    Text(verbatim: text)
                                    Button("Copy this text run") { copySelection(target, .renderedText) }
                                        .disabled(!enabled).accessibilityHint("Copies the complete displayed text run")
                                    if target.enclosingOriginal != nil {
                                        Button("Copy enclosing Markdown block") { copySelection(target, .enclosingMarkdownText) }
                                            .disabled(!enabled)
                                    }
                                }
                                if item.original != nil {
                                    Button("Show Markdown: " + String(text.prefix(90))) { openSource(item) }
                                        .disabled(!enabled)
                                        .accessibilityHint(item.original == findBlock
                                            ? "In the block containing the selected Find match. Shows the enclosing Markdown."
                                            : "Shows the enclosing captured Markdown")
                                } else if item.textMap == nil { Text(verbatim: text) }
                            }
                        }
                    }
                }
        }
        .onChange(of: page.id) { _, _ in selected = nil }
    }
}

@MainActor private struct DisplayScrollCanvas: NSViewRepresentable {
    let page: AtlasDocumentDisplayPage
    let fonts: [AtlasDocumentDisplayFont]
    let palette: AtlasAppearancePalette
    let enabled: Bool
    let canPrevious, canNext: Bool
    let arrival: AtlasDocumentPageTurn?
    let findBlock: AtlasDocumentByteRange?
    let turnPage: ((AtlasDocumentPageTurn) -> Bool)?
    let selectionChanged: (AtlasDocumentDisplaySelectionTarget?) -> Void
    let copySelection: (AtlasDocumentDisplaySelectionTarget, AtlasReaderDocumentCopyMode) -> Void
    let openSource: (AtlasDocumentDisplayItem) -> Void

    func makeNSView(context: Context) -> DocumentScrollView {
        let scroll = DocumentScrollView()
        scroll.hasHorizontalScroller = true
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = scroll.canvas
        return scroll
    }

    func updateNSView(_ scroll: DocumentScrollView, context: Context) {
        scroll.backgroundColor = palette.background.nsColor
        scroll.canPrevious = canPrevious && enabled
        scroll.canNext = canNext && enabled
        scroll.turnPage = turnPage
        scroll.canvas.install(page, fonts: fonts, palette: palette, enabled: enabled,
            findBlock: findBlock, selectionChanged: selectionChanged, copySelection: copySelection,
            openSource: openSource)
        scroll.installGeometry(page, arrival: arrival)
    }
}

@MainActor private final class DocumentScrollView: NSScrollView {
    let canvas = DisplayCanvasView(frame: .zero)
    var canPrevious = false
    var canNext = false
    var turnPage: ((AtlasDocumentPageTurn) -> Bool)?
    private var paging = AtlasDocumentWheelPaging()
    private var pageID: UUID?
    private var landing: (x: CGFloat, bottom: Bool)?

    func installGeometry(_ page: AtlasDocumentDisplayPage, arrival: AtlasDocumentPageTurn?) {
        guard pageID != page.id else { return }
        pageID = page.id
        // Capture the horizontal reading position before changing document
        // size. Clipping, image completion and appearance changes within a
        // page must never reset the reader's scroll position.
        landing = (arrival == nil ? 0 : contentView.bounds.minX, arrival == .previous)
        canvas.setFrameSize(NSSize(width: max(160, page.inventory.bounds.width) + 32,
            height: max(48, page.bottom - page.top) + 32))
        needsLayout = true
    }

    override func layout() {
        super.layout()
        guard let landing, contentView.bounds.height > 0 else { return }
        self.landing = nil
        let viewport = contentView.bounds.size
        let origin = CGPoint(x: landing.x,
            y: landing.bottom ? max(0, canvas.bounds.height - viewport.height) : 0)
        let destination = contentView.constrainBoundsRect(CGRect(origin: origin, size: viewport))
        contentView.scroll(to: destination.origin)
        reflectScrolledClipView(contentView)
    }

    override func scrollWheel(with event: NSEvent) {
        guard let turnPage,
              event.modifierFlags.intersection([.command, .control, .option, .shift]).isEmpty,
              event.phase.intersection([.ended, .cancelled, .mayBegin]).isEmpty else {
            super.scrollWheel(with: event)
            return
        }
        let visible = contentView.documentVisibleRect
        let turn = paging.turn(deltaX: Double(event.scrollingDeltaX), deltaY: Double(event.scrollingDeltaY),
            atTop: visible.minY <= canvas.bounds.minY + 0.5,
            atBottom: visible.maxY >= canvas.bounds.maxY - 0.5,
            canPrevious: canPrevious, canNext: canNext, beginsGesture: event.phase.contains(.began),
            phased: !event.phase.isEmpty, inertial: !event.momentumPhase.isEmpty)
        if let turn, turnPage(turn) { return }
        super.scrollWheel(with: event)
    }
}

@MainActor private final class DisplayCanvasView: NSView {
    private struct FontKey: Hashable { let index: UInt64; let size: Double }
    private struct GlyphBatch {
        let font: CTFont
        let origin: CGPoint
        let glyphs: [CGGlyph]
        let positions: [CGPoint]
        let role: String
    }
    private enum Drawing {
        case glyphs(GlyphBatch)
        case vector(AtlasDocumentDisplayRect, shape: String, role: String, stroke: Double)
        case image(AtlasDocumentDisplayRect, label: CTLine)
        case raster(AtlasDocumentDisplayRect, resource: AtlasDocumentDisplayImage)
    }
    private var page: AtlasDocumentDisplayPage?
    private var drawings: [Drawing] = []
    private var palette = AtlasAppearancePalette.light
    private var enabled = false
    private var selection: AtlasDocumentDisplaySelection?
    private var dragging = false
    private var findBlock: AtlasDocumentByteRange?
    private var openSource: ((AtlasDocumentDisplayItem) -> Void)?
    private var selectionChanged: ((AtlasDocumentDisplaySelectionTarget?) -> Void)?
    private var copySelection: ((AtlasDocumentDisplaySelectionTarget, AtlasReaderDocumentCopyMode) -> Void)?
    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    func install(_ page: AtlasDocumentDisplayPage, fonts: [AtlasDocumentDisplayFont],
                 palette: AtlasAppearancePalette, enabled: Bool, findBlock: AtlasDocumentByteRange?,
                 selectionChanged: @escaping (AtlasDocumentDisplaySelectionTarget?) -> Void,
                 copySelection: @escaping (AtlasDocumentDisplaySelectionTarget, AtlasReaderDocumentCopyMode) -> Void,
                 openSource: @escaping (AtlasDocumentDisplayItem) -> Void) {
        self.findBlock = findBlock
        let newPage = self.page?.id != page.id
        let changed = newPage || self.page?.imageRevision != page.imageRevision
        self.page = page; self.palette = palette; self.enabled = enabled; self.openSource = openSource
        self.selectionChanged = selectionChanged; self.copySelection = copySelection
        if newPage { selection = nil; dragging = false }
        if !enabled { dragging = false }
        if changed {
            drawings = []
            var nativeFonts: [FontKey: CTFont] = [:]
            func font(_ index: UInt64, size: Double) -> CTFont? {
                let key = FontKey(index: index, size: size)
                if let cached = nativeFonts[key] { return cached }
                guard let source = fonts.first(where: { $0.index == index }) else { return nil }
                let result = CTFontCreateWithGraphicsFont(source.face, CGFloat(size), nil, nil)
                nativeFonts[key] = result
                return result
            }
            for item in page.items {
                switch item.content {
                case .text(_, let role, let size, let glyphs):
                    guard let first = glyphs.first, let baseFont = font(first.font, size: size) else { continue }
                    let ascent = Double(CTFontGetAscent(baseFont)), descent = Double(CTFontGetDescent(baseFont))
                    // Upstream supplies a top-left line box. Its shaped offsets
                    // are relative to a typographic baseline, with positive Y up.
                    let origin = CGPoint(x: item.bounds.x,
                        y: item.bounds.y + (item.bounds.height - ascent - descent) / 2 + ascent)
                    var start = 0
                    while start < glyphs.count {
                        let index = glyphs[start].font
                        var end = start + 1
                        while end < glyphs.count && glyphs[end].font == index { end += 1 }
                        if let face = font(index, size: size) {
                            let run = glyphs[start..<end]
                            drawings.append(.glyphs(.init(font: face, origin: origin,
                                glyphs: run.map(\.id), positions: run.map { CGPoint(x: $0.x, y: $0.y) }, role: role)))
                        }
                        start = end
                    }
                case .vector(let shape, let role, let stroke):
                    drawings.append(.vector(item.bounds, shape: shape, role: role, stroke: stroke))
                case .image(let alt):
                    if let image = page.image(for: item) {
                        // Keep the wrapper, not a borrowed CGImage. Its bounded
                        // pixel reservation survives drawing and retires off-thread.
                        drawings.append(.raster(item.bounds, resource: image))
                        continue
                    }
                    // Placeholder decoration is prepared once, never shaped
                    // during scrolling. Full alt text remains accessible.
                    let label = alt.isEmpty ? "Image unavailable" : "Image: " + String(alt.prefix(512))
                    let text = NSAttributedString(string: label, attributes: [
                        .font: NSFont.systemFont(ofSize: 12),
                        NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true
                    ])
                    drawings.append(.image(item.bounds, label: CTLineCreateWithAttributedString(text)))
                case .anchor: break
                }
            }
        }
        window?.invalidateCursorRects(for: self)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext, let page else { return }
        context.setFillColor(palette.background.cgColor)
        context.fill(bounds)
        context.saveGState()
        context.translateBy(x: 16 - page.inventory.bounds.x, y: 16 - page.top)
        if let selection, let item = selectedItem, let map = item.textMap {
            context.setFillColor(palette.selection.nsColor.withAlphaComponent(palette.increasedContrast ? 0.5 : 0.28).cgColor)
            for box in map.rects(for: selection.range, in: item.bounds) { context.fill(rectangle(box)) }
        }
        for drawing in drawings {
            switch drawing {
            case .glyphs(let run):
                context.saveGState()
                context.setFillColor(color(run.role).cgColor)
                context.translateBy(x: run.origin.x, y: run.origin.y)
                context.scaleBy(x: 1, y: -1)
                // Core Graphics does not save/restore textMatrix with gstate.
                context.textMatrix = .identity
                CTFontDrawGlyphs(run.font, run.glyphs, run.positions, run.glyphs.count, context)
                context.restoreGState()
            case .vector(let box, let shape, let role, let stroke):
                drawVector(box, shape: shape, role: role, stroke: stroke, context: context)
            case .raster(let box, let resource):
                resource.draw(in: context, slot: box)
            case .image(let box, let label):
                let rect = rectangle(box)
                context.saveGState()
                context.setStrokeColor(color("muted").cgColor)
                context.setLineDash(phase: 0, lengths: [5, 4])
                context.stroke(rect.insetBy(dx: 0.5, dy: 0.5))
                context.restoreGState()
                context.saveGState()
                context.clip(to: rect.insetBy(dx: 6, dy: 4))
                context.setFillColor(color("muted").cgColor)
                context.translateBy(x: rect.minX + 6, y: rect.midY + 4)
                context.scaleBy(x: 1, y: -1)
                context.textMatrix = .identity
                context.textPosition = .zero
                CTLineDraw(label, context)
                context.restoreGState()
            }
        }
        if let findBlock {
            // A margin mark labels block-level evidence without painting a
            // guessed glyph range. Image pixels and text remain unobscured.
            context.setFillColor(palette.search.cgColor)
            for item in page.items where item.original == findBlock && item.bounds.width > 0 && item.bounds.height > 0 {
                context.fill(CGRect(x: page.inventory.bounds.x - 8, y: item.bounds.y,
                    width: palette.increasedContrast ? 4 : 2, height: max(2, item.bounds.height)))
            }
        }
        if let selection, let item = selectedItem, let map = item.textMap,
           selection.anchor == selection.focus, let x = map.x(at: selection.focus), window?.firstResponder === self {
            context.setStrokeColor(palette.selection.cgColor)
            context.setLineWidth(palette.increasedContrast ? 2 : 1)
            context.move(to: CGPoint(x: item.bounds.x + x, y: item.bounds.y))
            context.addLine(to: CGPoint(x: item.bounds.x + x, y: item.bounds.maxY))
            context.strokePath()
        }
        context.restoreGState()
    }
    private func rectangle(_ rect: AtlasDocumentDisplayRect) -> CGRect {
        CGRect(x: rect.x, y: rect.y, width: rect.width, height: rect.height)
    }
    private func color(_ role: String) -> AtlasAppearanceColor {
        switch role {
        case "link": palette.color("type")
        case "muted", "quote", "rule", "border", "table-border": palette.color("comment")
        default: palette.color(role)
        }
    }
    private func drawVector(_ box: AtlasDocumentDisplayRect, shape: String, role: String,
                            stroke: Double, context: CGContext) {
        let rect = rectangle(box)
        context.saveGState()
        context.setStrokeColor(color(role).cgColor)
        context.setLineWidth(max(palette.increasedContrast ? 1.5 : 0.5, stroke))
        switch shape {
        case "horizontal-rule":
            context.move(to: CGPoint(x: rect.minX, y: rect.midY))
            context.addLine(to: CGPoint(x: rect.maxX, y: rect.midY))
        case "quote-accent":
            context.move(to: CGPoint(x: rect.midX, y: rect.minY))
            context.addLine(to: CGPoint(x: rect.midX, y: rect.maxY))
        case "checkbox-check":
            context.move(to: CGPoint(x: rect.minX, y: rect.midY))
            context.addLine(to: CGPoint(x: rect.midX, y: rect.maxY))
            context.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        default: context.addRect(rect)
        }
        context.strokePath()
        context.restoreGState()
    }
    private var selectedItem: AtlasDocumentDisplayItem? {
        guard let selection else { return nil }
        return page?.items.first { $0.id == selection.itemIndex }
    }
    private var target: AtlasDocumentDisplaySelectionTarget? {
        guard let selection else { return nil }
        return page?.selectionTarget(itemIndex: selection.itemIndex, range: selection.range)
    }
    private func publishSelection() {
        needsDisplay = true
        selectionChanged?(target)
    }
    private func documentPoint(_ event: NSEvent) -> CGPoint? {
        guard let page else { return nil }
        let point = convert(event.locationInWindow, from: nil)
        return CGPoint(x: point.x - 16 + page.inventory.bounds.x, y: point.y - 16 + page.top)
    }
    private func textItem(at point: CGPoint) -> AtlasDocumentDisplayItem? {
        page?.items.reversed().first { $0.textMap != nil && rectangle($0.bounds).contains(point) }
    }
    override func becomeFirstResponder() -> Bool {
        if selection == nil, let item = page?.items.first(where: { ($0.textMap?.end ?? 0) > 0 }) {
            selection = .init(itemIndex: item.id, anchor: 0, focus: 0)
        }
        needsDisplay = true
        return true
    }
    override func resignFirstResponder() -> Bool { needsDisplay = true; return true }
    override func resetCursorRects() {
        guard enabled, let page else { return }
        for item in page.items where item.textMap != nil {
            addCursorRect(rectangle(item.bounds).offsetBy(dx: 16 - page.inventory.bounds.x, dy: 16 - page.top), cursor: .iBeam)
        }
    }
    override func mouseDown(with event: NSEvent) {
        guard enabled, let point = documentPoint(event) else { return }
        window?.makeFirstResponder(self)
        guard let item = textItem(at: point), let map = item.textMap else {
            selection = nil; publishSelection()
            if let item = page?.items.reversed().first(where: {
                $0.original != nil && $0.readingText != nil && rectangle($0.bounds).contains(point)
            }) { openSource?(item) }
            return
        }
        let caret = map.caret(nearest: point.x - item.bounds.x)
        if event.clickCount > 1 {
            selection = .init(itemIndex: item.id, anchor: 0, focus: map.end)
        } else if event.modifierFlags.contains(.shift), var previous = selection, previous.itemIndex == item.id {
            previous.focus = caret; selection = previous
        } else { selection = .init(itemIndex: item.id, anchor: caret, focus: caret) }
        dragging = event.clickCount == 1
        publishSelection()
    }
    override func mouseDragged(with event: NSEvent) {
        guard enabled, dragging, var selection, let item = selectedItem, let map = item.textMap,
              let point = documentPoint(event) else { return }
        selection.focus = point.y < item.bounds.y ? 0 : point.y > item.bounds.maxY ? map.end
            : map.caret(nearest: point.x - item.bounds.x)
        self.selection = selection
        publishSelection()
        autoscroll(with: event)
    }
    override func mouseUp(with event: NSEvent) { dragging = false }

    @objc(copy:) private func copyReadingText(_ sender: Any?) {
        guard enabled, let target else { return }
        copySelection?(target, .renderedText)
    }
    @objc private func copyMarkdownBlock(_ sender: Any?) {
        guard enabled, let target, target.enclosingOriginal != nil else { return }
        copySelection?(target, .enclosingMarkdownText)
    }
    @objc private func showMarkdownBlock(_ sender: Any?) {
        guard enabled, let item = selectedItem, item.original != nil else { return }
        openSource?(item)
    }
    @objc(selectAll:) private func selectCurrentRun(_ sender: Any?) {
        guard enabled, let item = selectedItem ?? page?.items.first(where: { ($0.textMap?.end ?? 0) > 0 }),
              let map = item.textMap else { return }
        selection = .init(itemIndex: item.id, anchor: 0, focus: map.end)
        publishSelection()
    }
    override func menu(for event: NSEvent) -> NSMenu? {
        guard enabled, let point = documentPoint(event), let item = textItem(at: point), let map = item.textMap else { return nil }
        window?.makeFirstResponder(self)
        if selection?.itemIndex != item.id || target == nil {
            selection = .init(itemIndex: item.id, anchor: 0, focus: map.end)
            publishSelection()
        }
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ title: String, _ action: Selector, enabled: Bool = true) {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self; item.isEnabled = enabled; menu.addItem(item)
        }
        add("Copy selected reading text", #selector(copyReadingText(_:)), enabled: target != nil)
        add("Select this text run", #selector(selectCurrentRun(_:)))
        if item.original != nil {
            menu.addItem(.separator())
            add("Copy enclosing Markdown block", #selector(copyMarkdownBlock(_:)), enabled: target != nil)
            add("Show enclosing Markdown block", #selector(showMarkdownBlock(_:)))
        }
        return menu
    }
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self, enabled, event.modifierFlags.contains(.command),
              !event.modifierFlags.contains(.control), !event.modifierFlags.contains(.option) else {
            return super.performKeyEquivalent(with: event)
        }
        switch event.charactersIgnoringModifiers?.lowercased() {
        case "c": copyReadingText(nil); return true
        case "a": selectCurrentRun(nil); return true
        default: return super.performKeyEquivalent(with: event)
        }
    }
    override func keyDown(with event: NSEvent) {
        guard enabled, var selection, let item = selectedItem, let map = item.textMap,
              event.modifierFlags.intersection([.control, .option]).isEmpty else {
            super.keyDown(with: event); return
        }
        let extending = event.modifierFlags.contains(.shift)
        switch event.keyCode {
        case 123, 124, 115, 119:
            let forward = event.keyCode == 124 || event.keyCode == 119
            if event.modifierFlags.contains(.command) || event.keyCode == 115 || event.keyCode == 119 {
                selection.focus = forward ? map.end : 0
            } else if !extending, selection.anchor != selection.focus {
                selection.focus = forward ? selection.range.end : selection.range.start
            } else { selection.focus = map.adjacent(to: selection.focus, forward: forward) }
            if !extending { selection.anchor = selection.focus }
            self.selection = selection
        case 125, 126:
            // Move focus between displayed runs; extending a selection never
            // invents joins or source mappings across separate runs.
            guard !extending, let page else { return }
            let runs = page.items.filter { ($0.textMap?.end ?? 0) > 0 }
            guard let index = runs.firstIndex(where: { $0.id == item.id }) else { return }
            let next = event.keyCode == 125 ? index + 1 : index - 1
            guard runs.indices.contains(next) else { return }
            self.selection = .init(itemIndex: runs[next].id, anchor: 0, focus: 0)
        case 36: showMarkdownBlock(nil); return
        case 53: self.selection = nil
        default: super.keyDown(with: event); return
        }
        publishSelection()
        if let item = selectedItem, let page {
            scrollToVisible(rectangle(item.bounds).offsetBy(dx: 16 - page.inventory.bounds.x, dy: 16 - page.top))
        }
    }
}

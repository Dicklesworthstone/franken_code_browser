import AppKit
import Foundation

/// Native text-system tests. This requires a physical Mac and exercises the
/// production field editor; it does not qualify an entire application release.
@MainActor @main struct AtlasProjectSearchFieldTests {
    struct Edit {
        let text: String
        let composing: Bool
        let revision: UUID
    }

    @MainActor final class Fixture {
        let window: NSWindow
        let field = AtlasProjectSearchTextField(frame: NSRect(x: 12, y: 70, width: 340, height: 24))
        let other = NSTextField(frame: NSRect(x: 12, y: 24, width: 340, height: 24))
        var revision = UUID()
        var query: String
        var edits: [Edit] = []
        var focus: [Bool] = []
        var events: [String] = []
        var submits = 0
        var cancels = 0
        var configuring = false
        var didEdit: ((String, Bool) -> Void)?

        init(_ query: String = "", focused: Bool = true) {
            self.query = query
            window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 380, height: 120),
                styleMask: [.titled, .closable], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            let content = NSView(frame: NSRect(x: 0, y: 0, width: 380, height: 120))
            window.contentView = content
            content.addSubview(field)
            content.addSubview(other)
            other.isEditable = true
            other.isSelectable = true
            configure(focused: focused)
        }

        var editor: AtlasProjectSearchEditor {
            guard let editor = field.currentEditor() as? AtlasProjectSearchEditor else {
                expect(false, "fixture must use the production custom field editor")
                fatalError("unreachable")
            }
            return editor
        }

        func configure(focused: Bool = true, enabled: Bool = true) {
            configuring = true
            defer { configuring = false }
            field.configure(text: query, revision: revision, placeholder: "Search",
                focused: focused, enabled: enabled,
                edit: { [weak self] text, composing, revision in
                    guard let self else { return }
                    expect(!self.configuring, "presentation updates cannot synchronously publish edits")
                    self.edits.append(Edit(text: text, composing: composing, revision: revision))
                    self.events.append("edit")
                    if !composing, revision == self.revision { self.query = text }
                    self.didEdit?(text, composing)
                },
                focusChanged: { [weak self] focused in
                    guard let self else { return }
                    expect(!self.configuring, "presentation updates cannot synchronously publish focus")
                    self.focus.append(focused)
                },
                submit: { [weak self] in
                    self?.submits += 1
                    self?.events.append("submit")
                },
                cancel: { [weak self] in self?.cancels += 1 })
        }

        func close() {
            field.detach()
            window.close()
        }
    }

    static func main() async {
        _ = NSApplication.shared
        await compositionCommitsAtomically()
        await nativeReplacementPreservesExactUnicode()
        await presentationUpdatesPreserveDraftAndSelection()
        await returnAndEscapeRespectComposition()
        await replacementRetiresOldEditor()
        await disablingAndDetachingRetireDrafts()
        await nativeFocusTracksEditingSessions()
        await windowsKeepIndependentEditors()
        await reentrantReplacementCannotRestoreOldText()
        print("AtlasProjectSearchField: 9 native composition, focus, Unicode and ownership scenarios passed")
    }

    static func expect(_ condition: @autoclosure () -> Bool, _ message: String) {
        if !condition() {
            FileHandle.standardError.write(Data(("FAIL AtlasProjectSearchField: " + message + "\n").utf8))
            exit(1)
        }
    }

    static func settle() async {
        // Drain the bounded MainActor relay and responder reconciliation.
        for _ in 0..<4 { await Task.yield() }
    }

    static func mark(_ editor: NSTextView, _ text: String) {
        editor.setMarkedText(text, selectedRange: NSRange(location: text.utf16.count, length: 0),
            replacementRange: NSRange(location: NSNotFound, length: 0))
    }

    static func compositionCommitsAtomically() async {
        let fixture = Fixture("old")
        defer { fixture.close() }
        let editor = fixture.editor
        mark(editor, "に")
        mark(editor, "日本")
        expect(editor.hasMarkedText(), "native editor must retain a marked draft")
        expect(fixture.query == "old", "marked drafts cannot replace the committed query")
        expect(fixture.edits.count == 2 && fixture.edits.allSatisfy(\.composing),
            "each native marked edit publishes only its completed composing state")
        editor.unmarkText()
        expect(fixture.edits.count == 3 && fixture.edits.last?.composing == false,
            "unmarking unchanged text must publish the commit exactly once")
        expect(fixture.query.utf8.elementsEqual("日本".utf8), "commit preserves the candidate's exact bytes")
        await settle()
    }

    static func nativeReplacementPreservesExactUnicode() async {
        let fixture = Fixture("é")
        defer { fixture.close() }
        fixture.editor.insertText("e\u{301}", replacementRange: NSRange(location: NSNotFound, length: 0))
        expect(fixture.query.utf8.elementsEqual("e\u{301}".utf8),
            "canonical equivalence cannot suppress a byte-distinct committed query")
        fixture.query = "before 😀 after"
        fixture.revision = UUID()
        fixture.configure()
        let editor = fixture.editor
        editor.setSelectedRange(NSRange(location: 7, length: 2))
        mark(editor, "に")
        expect(editor.string == "before に after", "composition replaces the selected native UTF-16 range")
        editor.insertText("日本", replacementRange: NSRange(location: NSNotFound, length: 0))
        expect(fixture.query == "before 日本 after" && fixture.edits.last?.composing == false,
            "native insertion commits a replacement without losing surrounding query text")
        await settle()
    }

    static func presentationUpdatesPreserveDraftAndSelection() async {
        let fixture = Fixture("base")
        defer { fixture.close() }
        let editor = fixture.editor
        mark(editor, "draft")
        let marked = editor.markedRange()
        let selection = editor.selectedRange()
        fixture.configure()
        expect(fixture.editor === editor && editor.hasMarkedText(), "presentation updates preserve the active input context")
        expect(editor.string == "draft" && editor.markedRange() == marked && editor.selectedRange() == selection,
            "presentation updates cannot overwrite the draft or move its selection")
        editor.unmarkText()
        editor.setSelectedRange(NSRange(location: 1, length: 2))
        fixture.configure()
        expect(editor.selectedRange() == NSRange(location: 1, length: 2),
            "an already focused field is not repeatedly selected-all")
        await settle()
    }

    static func returnAndEscapeRespectComposition() async {
        let fixture = Fixture()
        defer { fixture.close() }
        mark(fixture.editor, "候補")
        fixture.field.submitQuery(fixture.field)
        expect(fixture.submits == 0, "an action cannot submit marked text")
        fixture.editor.cancelOperation(nil)
        expect(fixture.cancels == 0, "Escape while composing belongs to the native candidate")
        if fixture.editor.hasMarkedText() { fixture.editor.unmarkText() }
        fixture.editor.cancelOperation(nil)
        expect(fixture.cancels == 1, "Escape outside composition reaches workspace cancellation")

        mark(fixture.editor, "確定")
        fixture.editor.insertNewline(nil)
        expect(fixture.submits == 0, "Return beginning in marked text cannot submit a workspace search")
        if fixture.editor.hasMarkedText() { fixture.editor.unmarkText() }
        fixture.editor.insertNewline(nil)
        expect(fixture.submits == 1 && fixture.events.last == "submit",
            "native Return submits once after the committed edit callback")
        await settle()
        let actualFocus = fixture.window.firstResponder === fixture.field
            || fixture.window.firstResponder === fixture.field.currentEditor()
        expect(fixture.focus.last == actualFocus && actualFocus,
            "Return reports the field's actual native reselection")
    }

    static func replacementRetiresOldEditor() async {
        let fixture = Fixture("base")
        defer { fixture.close() }
        let old = fixture.editor
        mark(old, "unfinished")
        fixture.revision = UUID()
        fixture.configure()
        let replacement = fixture.editor
        let count = fixture.edits.count
        expect(replacement !== old && !replacement.hasMarkedText() && replacement.string == "base",
            "even a same-value programmatic replacement retires composition")
        old.unmarkText()
        old.insertText("late", replacementRange: NSRange(location: 0, length: old.string.utf16.count))
        expect(fixture.edits.count == count && fixture.query == "base" && replacement.string == "base",
            "retired input contexts cannot overwrite a programmatic replacement")
        await settle()
    }

    static func disablingAndDetachingRetireDrafts() async {
        let disabled = Fixture("committed")
        defer { disabled.close() }
        let oldDisabled = disabled.editor
        mark(oldDisabled, "draft")
        disabled.configure(focused: false, enabled: false)
        await settle()
        expect(disabled.edits.last?.composing == false && disabled.query == "committed",
            "disabling retires composition with the existing committed query")
        let disabledCount = disabled.edits.count
        oldDisabled.unmarkText()
        expect(disabled.edits.count == disabledCount, "disabled editors cannot publish late commits")

        let detached = Fixture("retained")
        defer { detached.close() }
        let oldDetached = detached.editor
        mark(oldDetached, "discarded")
        detached.field.detach()
        await settle()
        expect(detached.edits.last?.composing == false && detached.query == "retained",
            "dismantling retires composition without adopting a draft")
        let detachedCount = detached.edits.count
        oldDetached.unmarkText()
        oldDetached.insertText("late", replacementRange: NSRange(location: NSNotFound, length: 0))
        expect(detached.edits.count == detachedCount && detached.focus.last == false,
            "a dismantled editor cannot deliver edits or reclaim native focus")
    }

    static func nativeFocusTracksEditingSessions() async {
        let fixture = Fixture("query", focused: false)
        defer { fixture.close() }
        fixture.field.selectText(nil)
        let first = fixture.editor
        fixture.configure(focused: false)
        expect(fixture.editor === first, "an unacknowledged native focus is not a request to resign")
        await settle()
        expect(fixture.focus.last == true, "native focus before typing must reach the workspace")
        fixture.other.selectText(nil)
        await settle()
        expect(fixture.focus.last == false, "leaving an unedited field must release workspace focus")
        expect(!(fixture.other.currentEditor() is AtlasProjectSearchEditor),
            "ordinary controls retain AppKit's normal field editor")
        fixture.field.selectText(nil)
        let second = fixture.editor
        expect(second !== first, "a new editing session cannot revive an old input context")
        let count = fixture.edits.count
        first.insertText("late", replacementRange: NSRange(location: NSNotFound, length: 0))
        expect(fixture.edits.count == count, "callbacks from a previous focus session are ignored")
        mark(second, "candidate")
        fixture.other.selectText(nil)
        await settle()
        expect(fixture.edits.last?.composing == false && fixture.focus.last == false,
            "leaving a marked field must finish or retire its composition")
        let finalCount = fixture.edits.count
        second.unmarkText()
        expect(fixture.edits.count == finalCount, "a focus-lost composition cannot later publish")
    }

    static func windowsKeepIndependentEditors() async {
        let left = Fixture("left"), right = Fixture("right")
        defer { left.close(); right.close() }
        expect(left.editor !== right.editor, "separate windows have separate input contexts")
        left.editor.insertText("only-left", replacementRange: NSRange(location: NSNotFound, length: 0))
        let negative = CommandLine.arguments.contains("--negative-control")
        expect(negative ? right.query == "only-left" : left.query == "only-left",
            "native edits belong only to their owning window")
        expect(right.query == "right" && right.edits.isEmpty, "another window's query remains unchanged")
        await settle()
    }

    static func reentrantReplacementCannotRestoreOldText() async {
        let fixture = Fixture("base")
        defer { fixture.close() }
        let old = fixture.editor
        mark(old, "candidate")
        fixture.didEdit = { _, composing in
            guard !composing else { return }
            fixture.didEdit = nil
            fixture.query = "replacement"
            fixture.revision = UUID()
            fixture.configure()
        }
        fixture.field.textDidEndEditing(Notification(name: NSText.didEndEditingNotification, object: old))
        expect(fixture.editor !== old && fixture.editor.string == "replacement" && fixture.query == "replacement",
            "a synchronous replacement during commit cannot be undone by the retired end-edit notification")

        let submitter = Fixture("original")
        defer { submitter.close() }
        submitter.editor.string = "awaiting-notification"
        submitter.didEdit = { _, composing in
            guard !composing else { return }
            submitter.didEdit = nil
            submitter.query = "new intent"
            submitter.revision = UUID()
            submitter.configure()
        }
        submitter.field.submitQuery(submitter.field)
        expect(submitter.query == "new intent" && submitter.submits == 0,
            "a submit retired by its own edit callback cannot run the replacement query")
        await settle()
    }
}

import AppKit
import SwiftUI

/// Observe the whole native input operation, including unmarking an unchanged
/// string. AppKit can notify text changes before its marked range is final.
@MainActor final class AtlasProjectSearchEditor: NSTextView {
    fileprivate weak var inputOwner: AtlasProjectSearchTextField?
    fileprivate var inputRevision: UUID?
    fileprivate var inputDepth = 0
    fileprivate var acceptingMarkedReturn = false

    override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        if accepted { inputOwner?.beganResponding(self) }
        return accepted
    }

    override func resignFirstResponder() -> Bool {
        let accepted = super.resignFirstResponder()
        if accepted { inputOwner?.endedResponding(self) }
        return accepted
    }

    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        inputDepth += 1
        defer { finishInput() }
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
    }

    override func insertText(_ string: Any, replacementRange: NSRange) {
        inputDepth += 1
        defer { finishInput() }
        super.insertText(string, replacementRange: replacementRange)
    }

    override func unmarkText() {
        inputDepth += 1
        defer { finishInput() }
        super.unmarkText()
    }

    override func didChangeText() {
        super.didChangeText()
        if inputDepth == 0 { inputOwner?.receive(self) }
    }

    override func insertNewline(_ sender: Any?) {
        acceptingMarkedReturn = hasMarkedText()
        defer { acceptingMarkedReturn = false }
        super.insertNewline(sender)
    }

    override func cancelOperation(_ sender: Any?) {
        if !hasMarkedText(), inputOwner?.cancel(from: self) == true { return }
        super.cancelOperation(sender)
    }

    private func finishInput() {
        inputDepth -= 1
        if inputDepth == 0 { inputOwner?.receive(self) }
    }
}

@MainActor final class AtlasProjectSearchCell: NSTextFieldCell {
    override var wantsNotificationForMarkedText: Bool { true }

    override func fieldEditor(for controlView: NSView) -> NSTextView? {
        (controlView as? AtlasProjectSearchTextField)?.editingView()
    }
}

/// The field owns its draft; the SwiftUI value is only the committed query.
/// A replacement revision retires the old editor before installing new text.
@MainActor final class AtlasProjectSearchTextField: NSTextField {
    private var revision: UUID?
    private var committedText = ""
    private var editor: AtlasProjectSearchEditor?
    private weak var endingEditor: AtlasProjectSearchEditor?
    private var active = false
    private var suppressNative = false
    private var updatingPresentation = false
    private var pendingEdit: (text: String, composing: Bool, revision: UUID)?
    private var pendingFocus: (value: Bool, revision: UUID)?
    private var relayScheduled = false
    private var requestedFocus = false
    private var pendingFocusRequest = false
    private var reportedFocus = false
    private var lastText = ""
    private var lastComposing = false
    private var onEdit: ((String, Bool, UUID) -> Void)?
    private var onFocusChanged: ((Bool) -> Void)?
    private var onSubmit: (() -> Void)?
    private var onCancel: (() -> Void)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        cell = AtlasProjectSearchCell(textCell: "")
        isEditable = true
        isSelectable = true
        isBezeled = true
        bezelStyle = .roundedBezel
        usesSingleLineMode = true
        sendsActionOnEndEditing = false
        font = .systemFont(ofSize: NSFont.systemFontSize)
        target = self
        action = #selector(submitQuery(_:))
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    required init?(coder: NSCoder) { return nil }

    func configure(text: String, revision: UUID, placeholder: String, focused: Bool,
                   enabled: Bool, edit: @escaping (String, Bool, UUID) -> Void,
                   focusChanged: @escaping (Bool) -> Void,
                   submit: @escaping () -> Void, cancel: @escaping () -> Void) {
        let wasUpdating = updatingPresentation
        updatingPresentation = true
        defer { updatingPresentation = wasUpdating }
        onEdit = edit
        onFocusChanged = focusChanged
        onSubmit = submit
        onCancel = cancel
        active = true
        let replaced = self.revision != revision
        let focusRequested = focused && !requestedFocus
        let focusReleased = !focused && requestedFocus
        let wasEnabled = isEnabled
        committedText = text
        if replaced {
            retireEditor(aborting: true)
            self.revision = revision
            lastText = text
            lastComposing = false
        }

        suppressNative = true
        // Unrelated updates must not reset selection or an in-progress IME.
        if replaced || editor?.hasMarkedText() != true {
            let displayed = (currentEditor() as? NSTextView)?.string ?? stringValue
            if !displayed.utf8.elementsEqual(text.utf8) {
                stringValue = text
                if let current = currentEditor() as? NSTextView {
                    current.string = text
                    current.setSelectedRange(NSRange(location: text.utf16.count, length: 0))
                }
            }
        }
        placeholderString = placeholder
        setAccessibilityLabel(placeholder)
        isEnabled = enabled
        suppressNative = false
        requestedFocus = focused

        if !enabled {
            let wasComposing = lastComposing
            retireEditor(aborting: true)
            stringValue = committedText
            if wasComposing { publish(committedText, composing: false) }
            reportFocus(false)
            pendingFocusRequest = false
            return
        }
        if focused && (replaced || focusRequested || !wasEnabled) { pendingFocusRequest = true }
        if !focused {
            pendingFocusRequest = false
            if (focusReleased || replaced) && ownsFirstResponder { _ = window?.makeFirstResponder(nil) }
        } else {
            applyFocusRequest()
        }
        reportFocus(ownsFirstResponder)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        applyFocusRequest()
    }

    func detach() {
        let finalEdit = lastComposing ? onEdit : nil
        let finalFocus = reportedFocus ? onFocusChanged : nil
        let finalText = committedText
        let finalRevision = revision
        retireEditor(aborting: true)
        stringValue = finalText
        active = false
        pendingFocus = nil
        pendingEdit = nil
        pendingFocusRequest = false
        onEdit = nil
        onFocusChanged = nil
        onSubmit = nil
        onCancel = nil
        target = nil
        // Dismantling can run inside a SwiftUI update. The captured revision
        // lets the parent reject this final retirement after a replacement.
        Task { @MainActor in
            if let finalRevision { finalEdit?(finalText, false, finalRevision) }
            finalFocus?(false)
        }
    }

    fileprivate func editingView() -> NSTextView? {
        guard active, isEnabled, let revision else { return nil }
        if let editor { return editor }
        let editor = AtlasProjectSearchEditor(frame: .zero)
        editor.isFieldEditor = true
        editor.isRichText = false
        editor.allowsUndo = true
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.isAutomaticTextReplacementEnabled = false
        editor.inputOwner = self
        editor.inputRevision = revision
        self.editor = editor
        return editor
    }

    fileprivate func beganResponding(_ candidate: AtlasProjectSearchEditor) {
        guard !suppressNative, owns(candidate), isEnabled else { return }
        reportFocus(true)
    }

    fileprivate func endedResponding(_ candidate: AtlasProjectSearchEditor) {
        // Before the first edit there may be no end-edit notification. Wait
        // until NSWindow has installed the next responder; Return may reselect
        // this field synchronously. The session check rejects retired callbacks.
        Task { @MainActor [weak self, weak candidate] in
            guard let self, let candidate, self.owns(candidate) else { return }
            if !self.ownsFirstResponder {
                let wasComposing = self.lastComposing
                let committed = self.committedText
                self.retireEditor(aborting: false)
                if wasComposing {
                    // If AppKit never delivered an end-edit notification,
                    // withdraw the unconfirmed draft instead of leaving the
                    // workspace permanently in composition.
                    self.stringValue = committed
                    self.publish(committed, composing: false)
                }
            }
            self.reportFocus(self.ownsFirstResponder)
        }
    }

    fileprivate func receive(_ candidate: AtlasProjectSearchEditor) {
        guard !suppressNative, accepts(candidate), candidate.inputDepth == 0 else { return }
        publish(candidate.string, composing: candidate.hasMarkedText())
    }

    fileprivate func cancel(from candidate: AtlasProjectSearchEditor) -> Bool {
        guard !suppressNative, accepts(candidate), !candidate.hasMarkedText() else { return false }
        onCancel?()
        return true
    }

    private func owns(_ candidate: AtlasProjectSearchEditor) -> Bool {
        active && editor === candidate && candidate.inputOwner === self
            && candidate.inputRevision == revision
    }

    private func accepts(_ candidate: AtlasProjectSearchEditor) -> Bool {
        guard owns(candidate), isEnabled, !isHiddenOrHasHiddenAncestor,
              currentEditor() === candidate, let window,
              window.firstResponder === candidate || window.firstResponder === self,
              window.attachedSheet == nil,
              NSApp.modalWindow == nil || NSApp.modalWindow === window else { return false }
        return true
    }

    private var ownsFirstResponder: Bool {
        guard let window else { return false }
        if window.firstResponder === self { return true }
        guard let editor, currentEditor() === editor else { return false }
        return window.firstResponder === editor
    }

    private func applyFocusRequest() {
        guard active, pendingFocusRequest, requestedFocus, isEnabled, !isHiddenOrHasHiddenAncestor,
              let window, window.attachedSheet == nil,
              NSApp.modalWindow == nil || NSApp.modalWindow === window else { return }
        if !ownsFirstResponder { selectText(nil) }
        if ownsFirstResponder {
            pendingFocusRequest = false
            reportFocus(true)
        }
    }

    private func reportFocus(_ value: Bool) {
        guard active, !suppressNative, reportedFocus != value, let revision else { return }
        reportedFocus = value
        pendingFocus = (value, revision)
        scheduleRelay()
    }

    private func scheduleRelay() {
        guard !relayScheduled else { return }
        relayScheduled = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.relayScheduled = false
            let edit = self.pendingEdit
            let focus = self.pendingFocus
            self.pendingEdit = nil
            self.pendingFocus = nil
            guard self.active else { return }
            if let edit, edit.revision == self.revision {
                self.onEdit?(edit.text, edit.composing, edit.revision)
            }
            if self.active, let focus, focus.revision == self.revision,
               focus.value == self.reportedFocus {
                self.onFocusChanged?(focus.value)
            }
        }
    }

    private func retireEditor(aborting: Bool) {
        let wasSuppressed = suppressNative
        suppressNative = true
        let old = editor
        editor = nil
        old?.inputOwner = nil
        old?.inputRevision = nil
        if aborting { _ = abortEditing() }
        suppressNative = wasSuppressed
    }

    private func publish(_ text: String, composing: Bool) {
        guard active, let revision,
              composing != lastComposing || !lastText.utf8.elementsEqual(text.utf8) else { return }
        lastText = text
        lastComposing = composing
        if !composing { committedText = text }
        if updatingPresentation {
            pendingEdit = (text, composing, revision)
            scheduleRelay()
        } else {
            pendingEdit = nil
            onEdit?(text, composing, revision)
        }
    }

    override func textDidBeginEditing(_ notification: Notification) {
        guard !suppressNative, let candidate = notification.object as? AtlasProjectSearchEditor,
              owns(candidate) else { return }
        super.textDidBeginEditing(notification)
        if accepts(candidate) { reportFocus(true) }
    }

    override func textDidChange(_ notification: Notification) {
        guard let candidate = notification.object as? AtlasProjectSearchEditor,
              owns(candidate) else { return }
        super.textDidChange(notification)
        receive(candidate)
    }

    override func textDidEndEditing(_ notification: Notification) {
        guard !suppressNative, let candidate = notification.object as? AtlasProjectSearchEditor,
              owns(candidate) else { return }
        let previousEndingEditor = endingEditor
        endingEditor = candidate
        defer { endingEditor = previousEndingEditor }
        // NSTextField handles Return after posting the end-edit notification.
        // Publish the final value first, then inspect focus after its action and
        // native reselection. A synchronous submit may retire this revision.
        publish(candidate.string, composing: false)
        guard owns(candidate) else { return }
        super.textDidEndEditing(notification)
        guard owns(candidate) else { return }
        let focused = ownsFirstResponder
        if !focused { retireEditor(aborting: false) }
        reportFocus(focused)
    }

    @objc func submitQuery(_ sender: NSTextField) {
        guard sender === self, active, isEnabled, !suppressNative,
              !isHiddenOrHasHiddenAncestor, let window, window.attachedSheet == nil,
              NSApp.modalWindow == nil || NSApp.modalWindow === window,
              let candidate = editor, owns(candidate),
              accepts(candidate) || endingEditor === candidate,
              !candidate.hasMarkedText(), !candidate.acceptingMarkedReturn,
              candidate.inputDepth == 0 else { return }
        let submittedRevision = revision
        publish(candidate.string, composing: false)
        guard owns(candidate), revision == submittedRevision else { return }
        onSubmit?()
    }

}

@MainActor struct AtlasProjectSearchField: NSViewRepresentable {
    let text: String
    let revision: UUID
    let placeholder: String
    let focused: Bool
    let edit: (String, Bool, UUID) -> Void
    let focusChanged: (Bool) -> Void
    let submit: () -> Void
    let cancel: () -> Void

    func makeNSView(context: Context) -> AtlasProjectSearchTextField {
        AtlasProjectSearchTextField(frame: .zero)
    }

    func updateNSView(_ field: AtlasProjectSearchTextField, context: Context) {
        field.configure(text: text, revision: revision, placeholder: placeholder,
            focused: focused, enabled: context.environment.isEnabled, edit: edit,
            focusChanged: focusChanged, submit: submit, cancel: cancel)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: AtlasProjectSearchTextField,
                     context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 190, height: nsView.intrinsicContentSize.height)
    }

    static func dismantleNSView(_ field: AtlasProjectSearchTextField, coordinator: ()) {
        field.detach()
    }
}

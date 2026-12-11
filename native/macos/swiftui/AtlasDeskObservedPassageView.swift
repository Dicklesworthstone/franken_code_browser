import SwiftUI
import AppKit

@MainActor struct AtlasDeskObservedPassageView: View {
    @Bindable var model: AtlasReadingDeskModel
    @Bindable var draft: AtlasDeskObservedNoteDraft
    @Environment(\.dismiss) private var dismiss
    @State private var page: AtlasDeskObservedPage?
    @State private var byteSelection: Range<UInt64>?
    @State private var command: Task<Void, Never>?
    @State private var notice = ""
    @State private var confirmDiscard = false
    @State private var confirmForget = false
    @State private var locatingPassage: AtlasDeskObservedTarget?

    private var currentPage: AtlasDeskObservedPage? {
        guard let page, page.target.passage.matches(draft.target.passage),
              page.target.isCurrent(in: model.state) else { return nil }
        return page
    }
    private var currentFocus: AtlasDeskPassageSearchFocus? {
        guard let focus = draft.searchFocus, focus.page.target.isCurrent(in: model.state),
              focus.page.target.passage.matches(draft.target.passage) else { return nil }
        return focus
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(draft.target.passage.kind == .bytes ? "Saved original bytes" : "Saved observed passage")
                    .font(.title2.weight(.semibold))
                Spacer()
                Button("Done") {
                    guard !draft.blocksDismissal else { return }
                    if draft.hasUnsavedChanges { confirmDiscard = true } else { dismiss() }
                }.keyboardShortcut(.cancelAction).disabled(command != nil || draft.blocksDismissal)
            }
            provenance
            if let focus = currentFocus {
                Text("Find match \(focus.hit.scope_occurrence_id.value) · original bytes \(focus.hit.original_range.start)..<\(focus.hit.original_range.end)")
                    .font(.caption.weight(.semibold)).textSelection(.enabled)
                if let matched = focus.matched {
                    Text(verbatim: matched).font(.system(.callout, design: .monospaced)).foregroundStyle(Color.accentColor)
                        .lineLimit(4).textSelection(.enabled)
                }
            }
            if let page = currentPage {
                if let window = currentFocus?.byteWindow ?? page.byteWindow {
                    AtlasHexReaderView(window: window, selection: byteSelection,
                        isEnabled: model.canOperate && command == nil,
                        onSelect: { start, end in
                            guard page.target.isCurrent(in: model.state),
                                  currentPage?.target.passage.matches(page.target.passage) == true,
                                  window.start <= start, start < end, end <= window.end else { return }
                            byteSelection = start..<end
                        }, onCopy: { start, end in
                            guard model.canOperate, command == nil,
                                  page.target.isCurrent(in: model.state),
                                  currentPage?.target.passage.matches(page.target.passage) == true,
                                  byteSelection == (start..<end),
                                  let hex = window.sliceHex(start: start, end: end) else { return }
                            publish(hex, message: "Copied \(end - start) saved original bytes as hexadecimal.")
                        })
                        .id("\(page.target.owner):\(page.target.id):\(page.target.passage.updateSequence)")
                        .frame(minHeight: 180, idealHeight: 260, maxHeight: 360)
                    Text(page.isOriginalBytes
                        ? "This passage preserves original bytes. No text decoding was applied, including at partial characters or malformed bytes."
                        : "Hex shows the original bytes around the search match. The saved text passage and its note keep their original kind and selection.")
                        .font(.caption).foregroundStyle(.secondary)
                } else if let text = page.text {
                    ScrollView([.horizontal, .vertical]) {
                        passageText(text).font(.system(size: 12, design: .monospaced))
                            .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .topLeading).padding(10)
                    }
                    .frame(minHeight: 150, idealHeight: 240, maxHeight: 360)
                    .background(Color(nsColor: .textBackgroundColor))
                    .accessibilityLabel("Saved observed source text")
                }
                if page.containsReplacements == true {
                    Text("Decoded text contains replacement characters. Copy original hex to preserve the exact selected bytes.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            } else {
                HStack {
                    Text(command == nil ? "The saved passage is not loaded." : "Reading retained passage…")
                    Spacer()
                    Button("Read saved passage") { load() }
                        .disabled(command != nil || !model.canOperate || !draft.target.isCurrent(in: model.state))
                }.frame(minHeight: 100)
            }
            HStack {
                Menu("Copy passage") {
                    if currentPage?.text != nil { Button("Copy exact text") { copy(.text) } }
                    Button(currentPage?.isOriginalBytes == true ? "Copy original hex with location" : "Copy text with location") {
                        copy(.location)
                    }
                    Button("Copy original hex") { copy(.hex) }
                }.disabled(currentPage == nil || command != nil || !model.canOperate)
                Text("Other file ranges remain unknown. This saved passage never reopens its source path.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Divider()
            if model.supportsObservedPassageCopies {
                HStack {
                    Button("Find passage in another capture…") { locatingPassage = draft.target }
                        .disabled(command != nil || !model.canOperate || model.hasUnverifiedChanges
                            || draft.pendingReattachment != nil || !draft.target.isCurrent(in: model.state))
                    Text("Inspect exact matches in a retained source while keeping your note draft.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            HStack {
                Text("Passage label").font(.headline)
                Spacer()
                Text("\(draft.label.utf8.count) / 256 UTF-8 bytes").font(.caption).foregroundStyle(.secondary)
            }
            TextField("Why keep this passage?", text: $draft.label)
                .disabled(draft.saving || draft.pending != nil || draft.pendingReattachment != nil)
            HStack {
                Text("Personal note").font(.headline)
                Spacer()
                Text("\(draft.body.utf8.count) / 16,384 UTF-8 bytes").font(.caption).foregroundStyle(.secondary)
            }
            TextEditor(text: $draft.body).font(.body).frame(minHeight: 120, idealHeight: 170)
                .accessibilityLabel("Observed passage personal note")
                .disabled(draft.saving || draft.pending != nil || draft.pendingReattachment != nil)
            if !draft.message.isEmpty { Text(draft.message).font(.caption).textSelection(.enabled) }
            else if let problem = draft.validation(in: model) {
                Text(problem).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            }
            if !notice.isEmpty { Text(notice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
            Text("Checkpoints and automatic recovery include this passage, its retained context and accepted note. Source packs include the selected original bytes and full note; saved text selections also include readable text when available.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Button("Forget passage…", role: .destructive) { confirmForget = true }
                    .disabled(command != nil || !model.canOperate || model.hasUnverifiedChanges
                        || !draft.target.isCurrent(in: model.state) || draft.pending != nil || draft.pendingReattachment != nil)
                Button("Copy note text") { publish(draft.body, message: "Copied the full draft note.") }
                    .disabled(draft.body.isEmpty)
                Spacer()
                if draft.saving {
                    ProgressView().controlSize(.small)
                    Button("Cancel request", action: model.cancel)
                } else if draft.pending != nil || draft.pendingReattachment != nil {
                    Button("Check saved state") { save(check: true) }
                        .disabled(command != nil || !model.canOperate)
                } else {
                    Button("Keep note in desk") { save(check: false) }
                        .keyboardShortcut(.return, modifiers: .command)
                        .disabled(command != nil || !draft.canSave(in: model))
                }
            }
        }
        .padding(20).frame(minWidth: 760, idealWidth: 940, minHeight: 700, idealHeight: 850)
        .interactiveDismissDisabled()
        .sheet(item: $locatingPassage, onDismiss: {
            if currentPage == nil { load() }
        }) { target in
            AtlasDeskObservedCopiesView(model: model, draft: draft, saved: target)
        }
        .onAppear {
            model.registerNoteDraft(draft.id) { [weak draft] in draft?.closeProtectionRevision }
            load()
        }
        .onDisappear {
            model.unregisterNoteDraft(draft.id)
            command?.cancel()
            if draft.saving { model.cancel() }
        }
        .alert("Discard this note draft?", isPresented: $confirmDiscard) {
            Button("Keep editing", role: .cancel) { }
            Button("Discard draft", role: .destructive) {
                guard !draft.blocksDismissal else { return }
                dismiss()
            }
        } message: {
            Text("The accepted passage remains in the reading desk. Unsaved edits in this editor will be discarded. If a save outcome is unconfirmed, check saved state before closing.")
        }
        .alert("Forget this observed passage?", isPresented: $confirmForget) {
            Button("Cancel", role: .cancel) { }
            Button("Forget passage", role: .destructive) {
                guard model.canOperate, !model.hasUnverifiedChanges, draft.target.isCurrent(in: model.state),
                      draft.pending == nil, draft.pendingReattachment == nil else { return }
                model.forgetObservedPassage(draft.target); dismiss()
            }
        } message: {
            Text("Remove “\(draft.target.passage.label)” and its saved personal note from this desk? Unsaved edits in this editor will also be discarded. Other passages that share its observed bytes are preserved.")
        }
    }

    private var provenance: some View {
        let observation = draft.target.observation, selected = draft.target.passage.selection
        return VStack(alignment: .leading, spacing: 3) {
            Text(verbatim: observation.path).font(.headline).lineLimit(2)
            Text("Original bytes \(selected.start)..<\(selected.end) · \(selected.count) selected bytes")
            Text("Retained context \(observation.capturedRange.start)..<\(observation.capturedRange.end) · \(draft.target.passage.kind == .bytes ? "original bytes; encoding not applied" : observation.encoding) · \(consistency(observation.consistency))")
            Text("Observed file length \(observation.observedLength) bytes\(observation.finalObservedLength.map { " · final observed length \($0)" } ?? "")")
            Text("Extent SHA-256: \(observation.extentSHA256)").font(.system(.caption2, design: .monospaced))
        }.font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
    }
    private func consistency(_ value: String) -> String {
        switch value {
        case "host-supplied-sequence": return "supplied byte sequence"
        case "unchanged-metadata-not-atomic": return "metadata unchanged; observation was not atomic"
        case "changed-during-read": return "file changed while reading"
        case "short-read": return "read ended before the requested range"
        default: return "metadata unavailable"
        }
    }
    private func load() {
        guard command == nil, model.canOperate else { return }
        if let focus = currentFocus {
            page = focus.page
            byteSelection = focus.byteWindow == nil ? nil : focus.hit.original_range.start..<focus.hit.original_range.end
            notice = "Opened the accepted search match in its exact saved passage."
            return
        }
        command = Task {
            do {
                page = try await model.readObservedPassage(draft.target)
                byteSelection = nil
                notice = ""
            }
            catch {
                page = nil; byteSelection = nil
                notice = (error as? AtlasReadingDeskError)?.message ?? "The saved passage could not be read. Its note and original bytes remain in the desk."
            }
            command = nil
        }
    }
    private func passageText(_ text: String) -> Text {
        guard let focus = currentFocus, let before = focus.before, let matched = focus.matched, let after = focus.after else {
            return Text(verbatim: text)
        }
        return Text(verbatim: before) + Text(verbatim: matched).bold().foregroundColor(.accentColor) + Text(verbatim: after)
    }
    private func save(check: Bool) {
        guard command == nil else { return }
        command = Task {
            let accepted: Bool
            if check { accepted = await draft.checkSavedState(in: model) }
            else { accepted = await draft.save(in: model) }
            command = nil
            if accepted { page = nil; load() }
        }
    }
    private enum CopyKind: Equatable { case text, location, hex }
    private func copy(_ kind: CopyKind) {
        guard let page = currentPage, model.canOperate else { return }
        let value: String
        switch kind {
        case .text:
            guard let text = page.text else { return }
            value = text
        case .location: value = page.withLocationText
        case .hex: value = page.originalHex
        }
        guard page.target.isCurrent(in: model.state) else { return }
        publish(value, message: page.isOriginalBytes || kind == .hex
            ? "Copied exact saved original bytes as hexadecimal\(kind == .location ? " with location and provenance" : "")."
            : "Copied the saved passage with its original line endings.")
    }
    private func publish(_ value: String, message: String) {
        let board = NSPasteboard.general, version = NSPasteboard.general.changeCount
        switch AtlasReaderSelectionClipboard.publish(value, to: board, expectedChangeCount: version) {
        case .copied: notice = message
        case .tooLarge: notice = "This copy exceeds the clipboard allowance. The saved passage and note remain available."
        case .changed: notice = "Another app changed the clipboard before copying. Try Copy again."
        case .failed: notice = "The clipboard did not accept this copy. The original remains in the reading desk."
        }
    }
}


/// Discovery remains read-only. Only an explicit reviewed confirmation moves
/// the saved anchor, and its pending outcome belongs to the surrounding draft.
@MainActor private struct AtlasDeskObservedCopiesView: View {
    @Bindable var model: AtlasReadingDeskModel
    @Bindable var draft: AtlasDeskObservedNoteDraft
    let saved: AtlasDeskObservedTarget
    @Environment(\.dismiss) private var dismiss
    @State private var paneID: UInt64?
    @State private var workBudget = AtlasDeskObservedCopiesTarget.defaultWork
    @State private var result: AtlasDeskObservedCopies?
    @State private var matchesSeen: UInt64 = 0
    @State private var command: Task<Void, Never>?
    @State private var notice = ""
    @State private var confirmation: AtlasDeskObservedReattachment?

    private var currentResult: AtlasDeskObservedCopies? {
        guard let result, result.target.isCurrent(in: model.state), result.target.pane.id == paneID else { return nil }
        return result
    }
    private var available: Bool {
        model.canOperate && !model.hasUnverifiedChanges && command == nil && !draft.saving
            && draft.pendingReattachment == nil && saved.isCurrent(in: model.state)
    }
    private var destination: AtlasDeskPane? {
        model.state?.panes.first(where: { $0.id == paneID })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Find passage in another capture").font(.title2.weight(.semibold))
                Spacer()
                Button("Done") {
                    guard !draft.blocksDismissal else { return }
                    dismiss()
                }.keyboardShortcut(.cancelAction).disabled(command != nil || draft.blocksDismissal)
            }
            Text(verbatim: saved.passage.label).font(.headline).textSelection(.enabled)
            Text("Search exact saved bytes in a source already open in this Reading Desk. Matching bytes alone do not establish that a file or passage is the same.")
                .font(.callout).foregroundStyle(.secondary)
            HStack {
                Picker("Destination", selection: $paneID) {
                    Text("Choose a retained source").tag(Optional<UInt64>.none)
                    ForEach(model.state?.panes ?? []) { pane in
                        Text(verbatim: "\(pane.label) · pane \(pane.id)").tag(Optional(pane.id))
                    }
                }.disabled(command != nil || draft.pendingReattachment != nil)
                Button("Find exact copies") { search(start: 0, continuing: false) }
                    .disabled(!available || destination == nil)
            }
            HStack {
                Picker("Search work", selection: $workBudget) {
                    ForEach([8, 16, 32, 64], id: \.self) { units in
                        Text("\(units) MiB").tag(UInt64(units) * 1024 * 1024)
                    }
                }.frame(maxWidth: 240).disabled(command != nil || draft.pendingReattachment != nil)
                Text("Up to four copies per page; overlapping copies are included.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                if command != nil {
                    ProgressView().controlSize(.small)
                    Button(draft.saving ? "Cancel request" : "Cancel search") { command?.cancel(); model.cancel() }
                }
            }
            if let pending = draft.pendingReattachment {
                GroupBox("Unconfirmed passage move") {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(verbatim: pending.choice.source.label).font(.headline)
                        Text("Confirmed destination bytes \(pending.choice.range.start)..<\(pending.choice.range.end)")
                        Text("The move may already be saved. Check its accepted state before closing this note or making another change.")
                            .font(.caption).foregroundStyle(.secondary)
                        Button("Check saved state") { checkPending() }
                            .disabled(command != nil || !model.canOperate)
                    }.frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                }
            } else if draft.hasTextChanges && model.supportsObservedPassageReattachment {
                Text("Your unsaved note edits stay in this editor through a move. Confirmation preserves the note text already accepted by the desk; save your draft separately when ready.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if draft.pendingReattachment == nil {
                if model.state?.panes.isEmpty == true {
                    Text("Keep or open a complete source in the Reading Desk, then choose it here. Destinations admit up to 4 MiB of retained source.")
                        .foregroundStyle(.secondary)
                } else if !saved.isCurrent(in: model.state) {
                    Text("The saved passage changed. Close this search and reopen the current note before choosing a destination.")
                        .foregroundStyle(.secondary)
                } else if result != nil && currentResult == nil {
                    Text("The Reading Desk changed. Search again to inspect candidates for its current retained sources.")
                        .foregroundStyle(.secondary)
                }
            }
            if let result = currentResult {
                coverage(result)
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        GroupBox("Saved passage · original bytes \(saved.passage.selection.start)..<\(saved.passage.selection.end)") {
                            AtlasDeskObservedCopyPreviewView(preview: result.beforePreview,
                                selection: saved.passage.selection, encoding: saved.observation.encoding)
                        }
                        ForEach(result.copies) { candidate in
                            GroupBox("Exact copy · original bytes \(candidate.range.start)..<\(candidate.range.end)") {
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(candidate.selectionCompatible
                                        ? (saved.passage.kind == .bytes
                                            ? "Compatible with the saved original-byte selection."
                                            : "Compatible with the saved text selection and destination encoding.")
                                        : "The bytes match, but this destination cannot preserve the saved text selection's encoding or character boundaries.")
                                        .font(.caption).foregroundStyle(candidate.selectionCompatible ? Color.secondary : Color.orange)
                                    AtlasDeskObservedCopyPreviewView(preview: candidate.preview,
                                        selection: candidate.range, encoding: result.targetEncoding)
                                    if model.supportsObservedPassageReattachment {
                                        Button("Move passage here…") {
                                            guard draft.canReattach(in: model), result.target.isCurrent(in: model.state) else { return }
                                            confirmation = AtlasDeskObservedReattachment(page: result, range: candidate.range)
                                        }.disabled(!available || !draft.canReattach(in: model) || !candidate.selectionCompatible)
                                    }
                                }.frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                    }.padding(.trailing, 4)
                }
                HStack {
                    Text("Examined from byte \(result.start) · \(result.workUnits) / \(result.target.maxWork) work units")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    if let next = result.next {
                        if result.limited && workBudget < AtlasDeskObservedCopiesTarget.maximumWork {
                            Button("Increase work and continue") {
                                workBudget = min(workBudget * 2, AtlasDeskObservedCopiesTarget.maximumWork)
                                search(start: next, continuing: true)
                            }.disabled(!available)
                        }
                        Button(result.limited && next == result.start ? "Retry with selected work" : "Next copies") {
                            search(start: next, continuing: true)
                        }.disabled(!available)
                    }
                }
            } else if draft.pendingReattachment == nil {
                Spacer(minLength: 20)
                Text(command == nil ? "Choose a destination to inspect matching captured passages." : "Searching retained bytes…")
                    .frame(maxWidth: .infinity).foregroundStyle(.secondary)
                Spacer(minLength: 20)
            }
            if !notice.isEmpty { Text(notice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
            Text("Search uses retained bytes only. A confirmed move preserves the personal note and never reopens either source path.")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(20).frame(minWidth: 760, idealWidth: 940, minHeight: 620, idealHeight: 850)
        .interactiveDismissDisabled()
        .alert("Move this saved passage?", isPresented: Binding(
            get: { confirmation != nil }, set: { if !$0 { confirmation = nil } }), presenting: confirmation) { choice in
            Button("Cancel", role: .cancel) { }
            Button("Move saved passage") { confirm(choice) }
        } message: { choice in
            Text("Move “\(saved.passage.label)” from original bytes \(saved.passage.selection.start)..<\(saved.passage.selection.end) to bytes \(choice.range.start)..<\(choice.range.end) in “\(choice.source.label)”? The engine checks the complete original bytes again. Its saved note text and passage kind are preserved. Unsaved edits stay in this editor for a separate save. Identical bytes alone do not prove file continuity.")
        }
        .onChange(of: paneID) { _, _ in result = nil; matchesSeen = 0; notice = "" }
        .onDisappear { command?.cancel() }
    }

    @ViewBuilder private func coverage(_ result: AtlasDeskObservedCopies) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(verbatim: result.targetSource.label).font(.headline).textSelection(.enabled)
            Text("\(result.targetSource.bytes.value) retained bytes · \(result.targetEncoding) · source \(result.targetSource.file_id.value), capture \(result.targetSource.source_revision.value)")
                .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            if result.next != nil {
                Text("\(matchesSeen) exact \(matchesSeen == 1 ? "copy" : "copies") found so far. More candidate positions remain; this search does not establish uniqueness.")
                    .font(.callout)
                if result.limited {
                    Text("The work allowance ended before the remaining positions were checked. Continue from the reported position or increase the work allowance.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            } else if matchesSeen == 0 {
                Text("No exact copy was found in this complete destination capture. The original saved evidence remains available.")
                    .font(.callout)
            } else if matchesSeen == 1 {
                Text("One exact copy was found after searching this complete destination capture. Its identity still requires your review.")
                    .font(.callout)
            } else {
                Text("\(matchesSeen) exact copies were found in this complete destination capture. These bytes identify several possible locations.")
                    .font(.callout)
            }
            if result.copies.isEmpty && result.next != nil {
                Text("No copies on this result page.").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func search(start: UInt64, continuing: Bool) {
        guard available, let state = model.state, let pane = destination else { return }
        let base: AtlasDeskState
        let prior: UInt64
        if continuing {
            guard let current = currentResult, current.next == start else { return }
            base = current.target.state; prior = matchesSeen
        } else { base = state; prior = 0 }
        guard let target = AtlasDeskObservedCopiesTarget(state: base, saved: saved, pane: pane, maxWork: workBudget) else {
            notice = AtlasReadingDeskError.staleReattachment.message; return
        }
        command = Task {
            do {
                let accepted = try await model.observedPassageCopies(target, start: start)
                result = accepted
                matchesSeen = prior + UInt64(accepted.copies.count)
                notice = ""
            } catch {
                notice = (error as? AtlasReadingDeskError)?.message
                    ?? "The search did not finish. The accepted result page and note draft remain available."
            }
            command = nil
        }
    }

    private func confirm(_ choice: AtlasDeskObservedReattachment) {
        guard command == nil, draft.canReattach(in: model), choice.isCurrent(in: model.state) else {
            notice = AtlasReadingDeskError.staleReattachment.message; return
        }
        command = Task {
            let accepted = await draft.reattach(choice, in: model)
            notice = draft.message
            command = nil
            if accepted { dismiss() }
        }
    }

    private func checkPending() {
        guard command == nil, model.canOperate, draft.pendingReattachment != nil else { return }
        command = Task {
            let accepted = await draft.checkSavedState(in: model)
            notice = draft.message
            command = nil
            if accepted { dismiss() }
        }
    }
}

@MainActor private struct AtlasDeskObservedCopyPreviewView: View {
    let preview: AtlasDeskObservedCopyPreview
    let selection: AtlasDeskObservedRange
    let encoding: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(preview.originalRange.count < selection.count
                ? "Preview: first \(preview.originalRange.count) of \(selection.count) selected original bytes."
                : "\(selection.count) selected original bytes.")
                .font(.caption).foregroundStyle(.secondary)
            if let text = preview.text, let range = preview.textOriginalRange {
                Text("Decoded \(encoding) preview · original bytes \(range.start)..<\(range.end)")
                    .font(.caption).foregroundStyle(.secondary)
                ScrollView([.horizontal, .vertical]) {
                    Text(verbatim: text).font(.system(size: 12, design: .monospaced))
                        .textSelection(.enabled).fixedSize(horizontal: true, vertical: false)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(8)
                }.frame(minHeight: 60, idealHeight: 110, maxHeight: 150)
                    .background(Color(nsColor: .textBackgroundColor))
                if preview.containsReplacements == true {
                    Text("Text contains replacement characters; original hex preserves the exact bytes.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if preview.selectionWindowUTF8Range == nil {
                    Text("This bounded text preview does not represent the complete selected range.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            } else {
                Text("Original bytes are available below; this preview has no decoded text.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            DisclosureGroup("Original bytes (hex) · \(preview.originalRange.start)..<\(preview.originalRange.end)") {
                ScrollView([.horizontal, .vertical]) {
                    Text(verbatim: hexLines).font(.system(size: 11, design: .monospaced))
                        .textSelection(.enabled).fixedSize(horizontal: true, vertical: false)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(8)
                }.frame(minHeight: 50, idealHeight: 100, maxHeight: 150)
            }.font(.caption)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private var hexLines: String {
        let bytes = Array(preview.originalHex.utf8)
        return stride(from: 0, to: bytes.count, by: 32).map { start in
            let end = min(start + 32, bytes.count)
            let hex = stride(from: start, to: end, by: 2).map { index in
                String(decoding: bytes[index..<index + 2], as: UTF8.self)
            }.joined(separator: " ")
            return "\(preview.originalRange.start + UInt64(start / 2)): \(hex)"
        }.joined(separator: "\n")
    }
}

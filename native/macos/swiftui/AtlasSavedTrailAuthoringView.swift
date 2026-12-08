import SwiftUI
import AppKit

/// The saved source and optional parent trail stay frozen while a user writes
/// the rationale and chooses a new output file. A write never changes the
/// attached trail or silently republishes after an uncertain reply.
@MainActor struct AtlasSavedTrailAuthoringView: View {
    @Bindable var model: AtlasSavedRepositoryModel
    @Bindable var desk: AtlasReadingDeskModel
    @Bindable var draft: AtlasSavedTrailDraft
    @Environment(\.dismiss) private var dismiss
    @State private var panelNotice = ""
    @State private var choosingDestination = false

    private var writing: Bool {
        model.trailWriteInProgress && model.trailWriteRequest?.operation == draft.submission?.operation
    }
    private var canSave: Bool { !choosingDestination && !writing && draft.validation(in: model) == nil }
    private var currentOperation: Bool {
        draft.submission != nil && model.trailWriteRequest?.operation == draft.submission?.operation &&
            model.trailWriteRequest?.identity == draft.identity
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Label("Add to reading trail", systemImage: "list.number").font(.title2.weight(.semibold))
                Spacer()
                Button(draft.closeProtectionRevision == nil ? "Done" : "Discard draft") { dismiss() }
                    .disabled(writing || choosingDestination).keyboardShortcut(.cancelAction)
            }
            Text(verbatim: draft.source.member.path.display).font(.headline).lineLimit(2).textSelection(.enabled)
            Text("Saved archive \(draft.identity.digest)\nCaptured source \(draft.source.member.digest ?? "")")
                .font(.caption2.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)

            VStack(alignment: .leading, spacing: 10) {
                Picker("Trail", selection: $draft.append) {
                    Text("New trail").tag(false)
                    if draft.parent != nil { Text("Append to attached trail").tag(true) }
                }.pickerStyle(.segmented)
                if draft.append, let parent = draft.parent {
                    Text(verbatim: parent.title.isEmpty ? "Untitled trail" : parent.title).font(.headline)
                    Text("Adds item \(parent.items + 1) after all \(parent.items) existing items, keeping their order and notes. The result is a new file with the attached trail as its parent.")
                        .font(.caption).foregroundStyle(.secondary)
                } else {
                    TextField("Trail title", text: $draft.title).textFieldStyle(.roundedBorder)
                        .accessibilityLabel("New reading trail title, maximum 256 UTF-8 bytes")
                    Text("\(draft.title.utf8.count) / 256 title bytes").font(.caption2).foregroundStyle(.secondary)
                }
                HStack {
                    Text("Original byte range").font(.callout.weight(.semibold))
                    Spacer()
                    Menu("Use source range") {
                        ForEach(draft.presets) { preset in
                            Button("\(preset.label): \(preset.range.start)..<\(preset.range.end)") { draft.choose(preset) }
                        }
                    }.controlSize(.small)
                }
                HStack {
                    TextField("Start", text: $draft.startInput).accessibilityLabel("Original byte range start")
                    Text("..<").font(.body.monospaced())
                    TextField("End", text: $draft.endInput).accessibilityLabel("Original byte range end, exclusive")
                    Text("of \(draft.source.member.observedBytes) bytes").font(.caption).foregroundStyle(.secondary)
                }.textFieldStyle(.roundedBorder)
                Text("The range uses original source bytes. Equal endpoints create a bookmark; 0..<\(draft.source.member.observedBytes) retains the whole-file reference. No source payload is copied into the trail.")
                    .font(.caption).foregroundStyle(.secondary)
                HStack {
                    Text("Why this source matters").font(.callout.weight(.semibold))
                    Spacer()
                    Text("\(draft.rationale.utf8.count) / 4,096 UTF-8 bytes").font(.caption2).foregroundStyle(.secondary)
                }
                TextEditor(text: $draft.rationale).font(.body)
                    .frame(minHeight: 120, idealHeight: 160)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(Color.secondary.opacity(0.35)))
                    .accessibilityLabel("Reading trail rationale, optional, maximum 4096 UTF-8 bytes")
            }.disabled(writing || choosingDestination)

            if !writing, let validation = draft.validation(in: model) {
                Text(validation).font(.caption).foregroundStyle(.orange).textSelection(.enabled)
            }
            if !panelNotice.isEmpty {
                Text(verbatim: panelNotice).font(.caption).foregroundStyle(.orange).textSelection(.enabled)
            }
            if let submitted = draft.submission {
                Divider()
                Text("Destination: \(String(reflecting: submitted.destination))")
                    .font(.caption).lineLimit(2).textSelection(.enabled)
                if currentOperation {
                    Text(verbatim: model.trailWriteNotice).font(.caption)
                        .foregroundStyle(model.trailWriteOutcomeKnown ? Color.secondary : Color.orange)
                        .textSelection(.enabled)
                }
                if let receipt = draft.receipt {
                    Text("\(receipt.bytesWritten) bytes written · \(receipt.effect.rawValue)")
                        .font(.caption2).foregroundStyle(.secondary).textSelection(.enabled)
                    if let digest = receipt.digest {
                        Text("Trail SHA-256: \(digest)").font(.caption2.monospaced()).textSelection(.enabled)
                    }
                }
            }
            HStack {
                Button("Copy rationale") {
                    NSPasteboard.general.clearContents()
                    panelNotice = NSPasteboard.general.setString(draft.rationale, forType: .string)
                        ? "Copied the full rationale." : "The clipboard could not accept the rationale. Your draft is unchanged."
                }.disabled(draft.rationale.isEmpty)
                if currentOperation {
                    Button("Reload write receipt", action: model.reloadTrailWriteReceipt).disabled(!model.canOperate)
                }
                Spacer()
                if writing {
                    ProgressView().controlSize(.small)
                    Button("Cancel write", action: model.cancel).disabled(model.trailWriteCancellationRequested)
                } else {
                    Button("Save new trail file…", action: chooseDestination).disabled(!canSave)
                        .keyboardShortcut(.defaultAction)
                }
            }.controlSize(.small)
            Text("The new FCBT file contains source paths, digests, ranges and your text without encryption. After saving, use Open reading trail to follow it. Existing trail files are never replaced.")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(18).frame(minWidth: 620, idealWidth: 760, minHeight: 600)
        .interactiveDismissDisabled()
        .onAppear {
            draft.accept(model.trailWriteReceipt)
            desk.registerNoteDraft(draft.id) { [weak draft] in draft?.closeProtectionRevision }
        }
        .onChange(of: model.trailWriteReceipt?.operation) { _, _ in draft.accept(model.trailWriteReceipt) }
        .onDisappear {
            desk.unregisterNoteDraft(draft.id)
            if writing { model.cancel() }
        }
    }

    private func chooseDestination() {
        guard canSave, let selection = try? draft.selection() else { return }
        let parent = draft.selectedParent, title = draft.effectiveTitle, rationale = draft.rationale
        choosingDestination = true
        defer { choosingDestination = false }
        let panel = NSSavePanel()
        panel.title = "Save a new FCBT reading trail"
        panel.message = "Create a new file containing the reviewed original-byte reference and rationale. Choose a new filename; an existing file will not be overwritten."
        panel.nameFieldStringValue = "ReadingTrail.fcbt"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        guard draft.validation(in: model) == nil, draft.range == selection.range,
              draft.effectiveTitle.utf8.elementsEqual(title.utf8), draft.rationale.utf8.elementsEqual(rationale.utf8),
              draft.selectedParent?.generation == parent?.generation, draft.selectedParent?.digest == parent?.digest else {
            panelNotice = "The reviewed source, range or parent changed while choosing a file. Review this draft before saving again."
            return
        }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard let path = access.nativePath else {
            panelNotice = "The selected filename cannot be represented exactly by the native save interface. Your draft remains available."
            return
        }
        guard let request = model.writeTrail(from: draft.source, selection: selection, parent: parent,
            title: title, rationale: rationale, destination: path, accessLease: access) else {
            panelNotice = model.trailWriteNotice; return
        }
        panelNotice = ""; draft.submitted(request)
    }
}

/// A bounded source review precedes the explicit file destination. The shared
/// host supplies ranges and qualifications; native code never extracts them.
@MainActor struct AtlasSavedTrailContextView: View {
    @Bindable var model: AtlasSavedRepositoryModel
    @Bindable var desk: AtlasReadingDeskModel
    @Bindable var draft: AtlasSavedTrailContextDraft
    @Environment(\.dismiss) private var dismiss
    @State private var choosingDestination = false
    @State private var panelNotice = ""
    @State private var previewCandidate: AtlasSavedTrailContextCandidate?
    private var preparing: Bool {
        model.trailContextPreparing && model.trailContextRequest?.generation == draft.preparation?.generation
    }
    private var currentWrite: Bool {
        draft.submission != nil && model.trailContextWriteRequest?.operation == draft.submission?.operation &&
            model.trailContextWriteRequest?.identity == draft.selection.identity
    }
    private var writing: Bool { currentWrite && model.trailWriteInProgress }
    private var rowsCurrent: Bool {
        !preparing && model.trailContextIsCurrent && draft.plan?.generation == model.trailContextPlan?.generation &&
            draft.plan?.generation == draft.preparation?.generation
    }
    private var canSave: Bool { !choosingDestination && !writing && draft.validation(in: model) == nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("Build contextual reading trail", systemImage: "list.number").font(.title2.weight(.semibold))
                Spacer()
                Button(draft.closeProtectionRevision == nil ? "Done" : "Discard draft") { dismiss() }
                    .disabled(preparing || writing || choosingDestination).keyboardShortcut(.cancelAction)
            }
            Text(verbatim: draft.source.member.path.display).font(.headline).lineLimit(2).textSelection(.enabled)
            Text("Selected original bytes \(draft.selection.range.start)..<\(draft.selection.range.end) · captured source \(draft.source.member.digest ?? "")")
                .font(.caption2.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)
            Text("Your selection stays first. Review nearby declarations or Markdown headings and choose the visits to retain. These are qualified source suggestions; they make no claims about program behavior.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Button(draft.plan == nil ? "Prepare candidates" : "Rebuild candidates", action: prepare)
                    .disabled(!model.canPrepareTrailContext(from: draft.source) || choosingDestination)
                Button("Reload accepted plan", action: model.reloadTrailContext)
                    .disabled(!model.canOperate || draft.preparation == nil || choosingDestination)
                if preparing {
                    ProgressView().controlSize(.small)
                    Button("Cancel preparation", action: model.cancel)
                }
                Spacer()
            }.controlSize(.small)
            Text(verbatim: model.trailContextNotice).font(.caption)
                .foregroundStyle(rowsCurrent ? Color.secondary : Color.orange).textSelection(.enabled)
            if let plan = draft.plan {
                contextSummary(plan)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(plan.candidates) { candidate in candidateRow(candidate) }
                    }
                }.frame(minHeight: 140, idealHeight: 240, maxHeight: 320)
                Text("\(draft.selectedCount) reviewed visits · \(draft.selectedBytes ?? 0) / \(plan.request.maxReferenceBytes) original reference bytes. Overlapping ranges count in full. Export text and its headers have separate byte and Unicode-scalar limits.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            form.disabled(writing || choosingDestination)
            if !writing, let validation = draft.validation(in: model) {
                Text(validation).font(.caption).foregroundStyle(.orange).textSelection(.enabled)
            }
            if !panelNotice.isEmpty { Text(verbatim: panelNotice).font(.caption).foregroundStyle(.orange) }
            if let request = draft.submission {
                Text("Destination: \(String(reflecting: request.destination))").font(.caption).lineLimit(2).textSelection(.enabled)
                if currentWrite {
                    Text(verbatim: model.trailWriteNotice).font(.caption)
                        .foregroundStyle(model.trailWriteOutcomeKnown ? Color.secondary : Color.orange).textSelection(.enabled)
                }
                if let receipt = draft.receipt {
                    Text("\(receipt.bytesWritten) bytes written · \(receipt.effect.rawValue)").font(.caption2).foregroundStyle(.secondary)
                }
            }
            HStack {
                if currentWrite {
                    Button("Reload write receipt", action: model.reloadTrailWriteReceipt).disabled(!model.canOperate)
                }
                Spacer()
                if writing {
                    ProgressView().controlSize(.small)
                    Button("Cancel write", action: model.cancel).disabled(model.trailWriteCancellationRequested)
                } else {
                    Button("Save reviewed trail…", action: chooseDestination).disabled(!canSave).keyboardShortcut(.defaultAction)
                }
            }.controlSize(.small)
            Text("The new FCBT file contains paths, digests, reviewed byte ranges and rationale without encryption. Optional qualifications remain in their notes. Open the new trail explicitly to follow it; existing files are never replaced.")
                .font(.caption2).foregroundStyle(.secondary)
        }
        .padding(18).frame(minWidth: 660, idealWidth: 800, minHeight: 650)
        .interactiveDismissDisabled()
        .sheet(item: $previewCandidate) { candidate in
            AtlasSavedTrailContextPreview(reader: draft.source.reader, candidate: candidate)
        }
        .onAppear {
            desk.registerNoteDraft(draft.id) { [weak draft] in draft?.closeProtectionRevision }
            draft.accept(model.trailContextPlan); draft.accept(model.trailContextWriteReceipt)
            if draft.preparation == nil { prepare() }
        }
        .onChange(of: model.trailContextPlan?.generation) { _, _ in draft.accept(model.trailContextPlan) }
        .onChange(of: model.trailContextWriteReceipt?.operation) { _, _ in draft.accept(model.trailContextWriteReceipt) }
        .onDisappear {
            desk.unregisterNoteDraft(draft.id)
            if preparing || writing { model.cancel() }
        }
    }
    private var form: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("Trail", selection: $draft.append) {
                Text("New trail").tag(false)
                if draft.parent != nil { Text("Append to attached trail").tag(true) }
            }.pickerStyle(.segmented)
            if draft.append, let parent = draft.parent {
                Text("Append \(draft.selectedCount) reviewed visits after \(parent.items) existing visits in \(parent.title.isEmpty ? "Untitled trail" : parent.title).")
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                TextField("Trail title", text: $draft.title).textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Contextual reading trail title, maximum 256 UTF-8 bytes")
            }
            HStack {
                Text("Why your selection matters").font(.callout.weight(.semibold))
                Spacer()
                Text("\(draft.rationale.utf8.count) / 4,096 UTF-8 bytes").font(.caption2).foregroundStyle(.secondary)
            }
            TextEditor(text: $draft.rationale).font(.body).frame(minHeight: 70, idealHeight: 90, maxHeight: 120)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(Color.secondary.opacity(0.35)))
                .accessibilityLabel("Rationale for the explicit source selection")
        }
    }
    private func contextSummary(_ plan: AtlasSavedTrailContextPlan) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(plan.status.label).font(.caption.weight(.semibold))
            Text("\(plan.extractedCandidates) extracted candidates · \(plan.duplicateRanges) duplicate ranges removed · \(plan.omittedCandidateLimit) omitted by row limit · \(plan.omittedLabelLimit) omitted by label limit")
                .font(.caption2).foregroundStyle(.secondary)
            Text("Scope: this captured member. Cross-source relationships and Markdown section bodies are omitted. The 32 MiB member-verification allowance is separate from the extractors’ smaller work limits.")
                .font(.caption2).foregroundStyle(.secondary)
        }
    }
    private func candidateRow(_ candidate: AtlasSavedTrailContextCandidate) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Toggle("Include visit \(candidate.id)", isOn: Binding(
                get: { draft.selectedMask & candidate.mask != 0 },
                set: { draft.select(candidate, included: $0) }))
                .labelsHidden().disabled(candidate.required || !rowsCurrent || writing || choosingDestination)
                .accessibilityLabel(candidate.required ? "Required explicit selection" : "Include \(candidate.label)")
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: candidate.label).font(.callout.weight(.semibold)).textSelection(.enabled)
                Text("\(candidate.range.label) · \(candidate.referenceBytes) reference bytes · \(candidate.evidenceLabel)")
                    .font(.caption2.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)
                Text(verbatim: candidate.rationale).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                Button("Read this exact range") {
                    guard let plan = draft.plan,
                          model.previewTrailContext(candidate, plan: plan, from: draft.source) else {
                        panelNotice = "The original capture or accepted plan is unavailable. Reload the plan before opening this visit."; return
                    }
                    previewCandidate = candidate
                }.controlSize(.small)
                    .disabled(!rowsCurrent || writing || choosingDestination || !draft.source.reader.canSelectOriginalBytes)
            }
        }
        .padding(8).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.secondary.opacity(0.07), in: RoundedRectangle(cornerRadius: 6))
    }
    private func prepare() {
        guard let request = model.prepareTrailContext(from: draft.source, selection: draft.selection) else {
            panelNotice = model.trailContextNotice; return
        }
        panelNotice = ""; draft.begin(request)
    }
    private func chooseDestination() {
        guard canSave, let plan = draft.plan else { return }
        let mask = draft.selectedMask, parent = draft.selectedParent, title = draft.effectiveTitle, rationale = draft.rationale
        choosingDestination = true
        defer { choosingDestination = false }
        let panel = NSSavePanel()
        panel.title = "Save a reviewed contextual trail"
        panel.message = "Create a new file containing the reviewed source visits and rationale. Choose a new filename."
        panel.nameFieldStringValue = "ContextualReadingTrail.fcbt"; panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        guard draft.validation(in: model) == nil, draft.plan?.generation == plan.generation, draft.selectedMask == mask,
              draft.effectiveTitle.utf8.elementsEqual(title.utf8), draft.rationale.utf8.elementsEqual(rationale.utf8),
              draft.selectedParent?.generation == parent?.generation, draft.selectedParent?.digest == parent?.digest else {
            panelNotice = "The plan, reviewed choices or parent changed while choosing a file. Review the draft before saving again."
            return
        }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard let path = access.nativePath else {
            panelNotice = "The selected filename cannot be represented exactly. Your review remains available."; return
        }
        guard let request = model.writeTrailContext(from: draft.source, plan: plan, selectedMask: mask,
            parent: parent, title: title, rationale: rationale, destination: path, accessLease: access) else {
            panelNotice = model.trailWriteNotice; return
        }
        panelNotice = ""; draft.submitted(request)
    }
}

@MainActor private struct AtlasSavedTrailContextPreview: View {
    let reader: AtlasPagedReaderModel
    let candidate: AtlasSavedTrailContextCandidate
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text(verbatim: candidate.label).font(.headline).textSelection(.enabled)
                    Text(candidate.range.label).font(.caption.monospaced()).textSelection(.enabled)
                    Text(verbatim: candidate.rationale).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Button("Return to review") { dismiss() }.keyboardShortcut(.cancelAction)
            }.padding(12)
            AtlasPagedSourceView(model: reader)
            Text("This reader uses the already retained capture. Your draft’s original selection and reviewed visits remain frozen while you inspect it.")
                .font(.caption).foregroundStyle(.secondary).padding(12)
        }.frame(minWidth: 900, idealWidth: 1120, minHeight: 620, idealHeight: 760)
    }
}


/// A single edit saves a new child revision. The frozen parent and visit remain
/// reviewable even if the accepted attachment changes while a panel is open.
@MainActor struct AtlasSavedTrailEditView: View {
    @Bindable var model: AtlasSavedRepositoryModel
    @Bindable var desk: AtlasReadingDeskModel
    @Bindable var draft: AtlasSavedTrailEditDraft
    @Environment(\.dismiss) private var dismiss
    @State private var panelNotice = ""
    @State private var choosingDestination = false
    private var currentOperation: Bool {
        draft.submission != nil && model.trailEditRequest?.operation == draft.submission?.operation &&
            model.trailEditRequest?.identity == draft.parent.identity
    }
    private var writing: Bool { currentOperation && model.trailWriteInProgress }
    private var canSave: Bool { !choosingDestination && !writing && draft.validation(in: model) == nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Label(draft.kind.label, systemImage: "list.number").font(.title2.weight(.semibold))
                Spacer()
                Button(draft.closeProtectionRevision == nil ? "Done" : "Discard draft") { dismiss() }
                    .disabled(writing || choosingDestination).keyboardShortcut(.cancelAction)
            }
            Text(verbatim: draft.parent.title.isEmpty ? "Untitled trail" : draft.parent.title).font(.headline)
            Text("\(draft.parent.items) ordered visits · parent \(draft.parent.digest)")
                .font(.caption2.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)
            if let entry = draft.entry {
                Text("Visit \(entry.id + 1): \(entry.path.display)").font(.callout.weight(.semibold)).textSelection(.enabled)
                Text(entry.range.label).font(.caption.monospaced()).textSelection(.enabled)
                Text(entry.readiness.label).font(.caption).foregroundStyle(.secondary)
            }
            VStack(alignment: .leading, spacing: 10) {
                switch draft.kind {
                case .rename:
                    TextField("Trail title", text: $draft.text).textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Reading trail title, maximum 256 UTF-8 bytes")
                    Text("\(draft.text.utf8.count) / 256 title bytes").font(.caption2).foregroundStyle(.secondary)
                case .rationale:
                    HStack {
                        Text("Why this visit matters").font(.callout.weight(.semibold))
                        Spacer()
                        Text("\(draft.text.utf8.count) / 4,096 UTF-8 bytes").font(.caption2).foregroundStyle(.secondary)
                    }
                    TextEditor(text: $draft.text).font(.body).frame(minHeight: 120, idealHeight: 180)
                        .overlay(RoundedRectangle(cornerRadius: 5).stroke(Color.secondary.opacity(0.35)))
                        .accessibilityLabel("Visit rationale, optional, maximum 4096 UTF-8 bytes")
                case .move:
                    HStack {
                        Text("Final position")
                        TextField("Position", text: $draft.positionInput).textFieldStyle(.roundedBorder).frame(width: 100)
                            .accessibilityLabel("Final visit position, from 1 through \(draft.parent.items)")
                        Text("of \(draft.parent.items)").foregroundStyle(.secondary)
                    }
                    Text("The selected visit takes this position in the saved result. Every other visit keeps its relative order.")
                        .font(.caption).foregroundStyle(.secondary)
                case .remove:
                    Text("The saved result removes visit \((draft.entry?.id ?? 0) + 1) and its rationale.")
                    Text(draft.parent.items == 1 ? "The result is an empty trail with the same title."
                        : "The other \(draft.parent.items - 1) visits keep their exact references, rationale and relative order.")
                        .font(.caption).foregroundStyle(.secondary)
                    if let entry = draft.entry, !entry.rationale.isEmpty {
                        ScrollView { Text(verbatim: entry.rationale).frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled) }
                            .frame(maxHeight: 150)
                    }
                }
            }.disabled(writing || choosingDestination)
            Text("This saves one reviewed edit as a new FCBT file. All other visits are preserved, including visits on other pages or from other archives. No source files need to be opened.")
                .font(.caption).foregroundStyle(.secondary)
            if !writing, let validation = draft.validation(in: model) {
                Text(validation).font(.caption).foregroundStyle(.orange).textSelection(.enabled)
            }
            if !panelNotice.isEmpty { Text(verbatim: panelNotice).font(.caption).foregroundStyle(.orange).textSelection(.enabled) }
            if let submitted = draft.submission {
                Divider()
                Text("Destination: \(String(reflecting: submitted.destination))").font(.caption).lineLimit(2).textSelection(.enabled)
                if currentOperation {
                    Text(verbatim: model.trailWriteNotice).font(.caption)
                        .foregroundStyle(model.trailWriteOutcomeKnown ? Color.secondary : Color.orange).textSelection(.enabled)
                }
                if let receipt = draft.receipt {
                    Text("\(receipt.bytesWritten) bytes written · \(receipt.effect.rawValue)")
                        .font(.caption2).foregroundStyle(.secondary).textSelection(.enabled)
                    if let digest = receipt.digest {
                        Text("Trail SHA-256: \(digest)").font(.caption2.monospaced()).textSelection(.enabled)
                    }
                }
            }
            Spacer(minLength: 0)
            HStack {
                if draft.kind == .rename || draft.kind == .rationale {
                    Button("Copy draft text") {
                        NSPasteboard.general.clearContents()
                        panelNotice = NSPasteboard.general.setString(draft.text, forType: .string)
                            ? "Copied the full draft text." : "The clipboard could not accept the text. Your draft remains available."
                    }.disabled(draft.text.isEmpty)
                }
                if currentOperation {
                    Button("Reload write receipt", action: model.reloadTrailWriteReceipt).disabled(!model.canOperate)
                }
                Spacer()
                if writing {
                    ProgressView().controlSize(.small)
                    Button("Cancel write", action: model.cancel).disabled(model.trailWriteCancellationRequested)
                } else {
                    Button("Save edited trail as…", action: chooseDestination).disabled(!canSave).keyboardShortcut(.defaultAction)
                }
            }.controlSize(.small)
            Text("The new file includes source references and notes without encryption. Open reading trail loads the saved result when you choose it.")
                .font(.caption).foregroundStyle(.secondary)
        }.padding(18).frame(minWidth: 620, idealWidth: 760, minHeight: 480)
        .interactiveDismissDisabled()
        .onAppear {
            draft.accept(model.trailEditReceipt)
            desk.registerNoteDraft(draft.id) { [weak draft] in draft?.closeProtectionRevision }
        }
        .onChange(of: model.trailEditReceipt?.operation) { _, _ in draft.accept(model.trailEditReceipt) }
        .onDisappear {
            desk.unregisterNoteDraft(draft.id)
            if writing { model.cancel() }
        }
    }
    private func chooseDestination() {
        guard canSave, let edit = try? draft.edit() else { return }
        choosingDestination = true
        defer { choosingDestination = false }
        let panel = NSSavePanel()
        panel.title = "Save an edited FCBT reading trail"
        panel.message = "Create a new file containing this reviewed edit. Choose a new filename; an existing file will not be overwritten."
        panel.nameFieldStringValue = "EditedReadingTrail.fcbt"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        guard draft.validation(in: model) == nil, let reviewed = try? draft.edit(), reviewed.matches(edit) else {
            panelNotice = "The reviewed edit or parent changed while choosing a file. Review this draft before saving again."
            return
        }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard let path = access.nativePath else {
            panelNotice = "The selected filename cannot be represented exactly by the native save interface. Your draft remains available."
            return
        }
        guard let request = model.editTrail(parent: draft.parent, entry: draft.entry, edit: edit, destination: path, accessLease: access) else {
            panelNotice = model.trailWriteNotice; return
        }
        panelNotice = ""; draft.submitted(request)
    }
}

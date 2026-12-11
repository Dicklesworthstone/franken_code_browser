import SwiftUI
import AppKit

@MainActor struct AtlasWorkspaceStreamView: View {
    let presentation: AtlasWorkspaceStreamPresentation
    let desk: AtlasReadingDeskModel
    @State private var model: AtlasWorkspaceStreamModel
    @State private var copyNotice = ""
    @State private var keptExcerpt: AtlasDeskStreamImport?
    @State private var priorPassages: Set<UInt64> = []
    @State private var observedDraft: AtlasDeskObservedNoteDraft?
    @Environment(\.dismiss) private var dismiss
    @FocusState private var queryFocused: Bool

    init(presentation: AtlasWorkspaceStreamPresentation, desk: AtlasReadingDeskModel) {
        self.presentation = presentation; self.desk = desk; _model = State(initialValue: presentation.model)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("Search large project files", systemImage: "doc.text.magnifyingglass").font(.headline)
                Spacer()
                Button(presentation.source.pathScope.isVisible ? "Refresh file catalog" : "Reset search",
                    action: model.refreshCatalog).disabled(!model.canRefresh)
                    .help("Release this search's results and prepare a fresh discovery within the current search scope")
                Button("Done") { presentation.close(); dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(verbatim: "Project: " + String(reflecting: presentation.source.root))
                .font(.system(.caption, design: .monospaced)).textSelection(.enabled).lineLimit(2)
            Text(verbatim: "Search scope: " + presentation.source.scopeDescription)
                .font(.callout).textSelection(.enabled).lineLimit(3)
            Text("Search text, original bytes, expressions, whole identifiers or finite-length Regex in the selected location and file types, including large files. No per-file byte cap applies; the total byte budget limits the scan.")
                .font(.caption).foregroundStyle(.secondary)
            Text(presentation.source.pathScope.isVisible
                ? "This sheet keeps the displayed files and file-type selection fixed. Discovery uses the same file or folder focus and ignore policy as the atlas; missing requested paths are reported as incomplete coverage."
                : "This sheet keeps the sidebar's location and file-type selection fixed. Discovery continues beyond the atlas file limit under the selected exclusion policy. The total file count remains unknown until discovery finishes.")
                .font(.caption).foregroundStyle(.secondary)
            if model.supportsDiscoveryPolicy {
                HStack(alignment: .top, spacing: 10) {
                    Toggle("Include ignored files", isOn: Binding(
                        get: { model.discoveryPolicy.includesExcluded },
                        set: { model.discoveryPolicy = $0 ? .includeExcluded : .repositoryRules }))
                        .toggleStyle(.checkbox)
                        .help("Apply this discovery policy to the next search. Existing results become read-only; the atlas and other searches are unchanged.")
                    Text(model.discoveryPolicy.includesExcluded
                        ? "Includes ignored and generated files within the selected location and file types. These files consume the same total scan budget."
                        : "Applies repository ignore rules and default exclusions. Excluded source does not consume the scan budget.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            HStack(spacing: 8) {
                Picker("Search mode", selection: $model.mode) {
                    ForEach(AtlasWorkspaceStreamMode.allCases) { mode in Text(mode.label).tag(mode) }
                }.frame(width: 180)
                TextField(model.mode.queryPrompt, text: $model.queryText).textFieldStyle(.roundedBorder)
                    .focused($queryFocused).onSubmit { if model.canSearch { model.search() } }
                    .accessibilityLabel(model.mode.label + " query in the selected search scope")
                Picker("Total bytes", selection: $model.scanBytes) {
                    Text("256 MiB").tag(UInt64(256 * 1024 * 1024))
                    Text("1 GiB").tag(UInt64(1024 * 1024 * 1024))
                    Text("4 GiB").tag(UInt64(4 * 1024 * 1024 * 1024))
                }.frame(width: 200)
                Button(model.searching ? "Restart search" : "Search", action: model.search)
                    .disabled(!model.canSearch).keyboardShortcut(.defaultAction)
                if model.busy {
                    ProgressView().controlSize(.small)
                    if model.canStopAndKeep || model.stopping {
                        Button(model.stopping ? "Stopping…" : "Stop and keep matches", action: model.stopAndKeep)
                            .disabled(!model.canStopAndKeep)
                            .help(model.mode == .expression
                                ? "Keep matches from completed expression observations; the unfinished file cannot prove all required and excluded terms"
                                : "Keep proved matches from completed files and the unfinished file's observed prefix. Stop does not imply end of input.")
                    }
                    Button(model.searching ? "Cancel and discard" : "Cancel", action: model.cancel)
                }
            }
            HStack(spacing: 8) {
                if model.canPause || model.pausing {
                    Button(model.pausing ? "Pausing…" : "Pause search", action: model.pause)
                        .disabled(!model.canPause)
                        .help("Keep the unfinished file and discovery cursor so Continue resumes without restarting the scan")
                    Text("Pause to browse every retained match or keep an excerpt, then continue this search.")
                        .font(.caption).foregroundStyle(.secondary)
                } else if model.canContinue {
                    Button("Continue search", action: model.resume)
                    Button("Stop and keep matches", action: model.stopAndKeep)
                        .disabled(!model.canStopAndKeep)
                        .help(model.mode == .expression
                            ? "Keep completed expression observations; omit unconfirmed matches from the unfinished file"
                            : "Keep proved matches already read from the unfinished file, without reading its remaining input")
                    Text("Paused with the same query and unfinished file. Continue uses the remaining scan budget.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            HStack(spacing: 8) {
                if model.mode != .hexBytes {
                    if model.supportsExplicitEncoding {
                        Picker("Text encoding", selection: $model.encoding) {
                            ForEach(AtlasWorkspaceStreamEncoding.allCases) { encoding in
                                Text(encoding.label).tag(encoding)
                            }
                        }.frame(width: 210)
                            .help("Auto detects UTF-8 and BOM-declared UTF-16. Choose a decoder explicitly for files without a BOM. Changing it makes previous results read-only; press Search to start a new observation.")
                    } else {
                        Text("Encoding: Auto (BOM)").font(.caption).foregroundStyle(.secondary)
                            .help("This frozen atlas-file search supports UTF-8 and BOM-declared UTF-16. Choose Workspace, Folder or File scope to select an explicit decoder.")
                    }
                    if model.mode == .regex {
                        Text("Case-sensitive Regex").font(.caption).foregroundStyle(.secondary)
                    } else {
                        Toggle("Match case", isOn: Binding(get: { model.caseSensitive },
                            set: { model.caseSensitive = $0 })).toggleStyle(.checkbox)
                            .help("When off, use Unicode lowercase matching while retaining the original spelling and byte ranges")
                    }
                }
                Toggle("Count all matches", isOn: Binding(get: { model.effectiveCountAllMatches },
                    set: { model.countAllMatches = $0 })).toggleStyle(.checkbox)
                    .disabled(model.mode == .expression)
                    .help(model.mode == .expression
                        ? "Expressions must finish each file observation to verify required and excluded terms. Counting stays on within the byte and read-call limits."
                        : "Continue counting beyond the retained result window, within the selected byte and read-call limits")
                Text(model.mode == .expression
                    ? "Expressions finish each file observation and count primary matches; each scan retains up to 256 results. Stop remains available."
                    : model.effectiveCountAllMatches
                        ? "Scan past the result limit; keep up to 256 results per scan. Counts are exact only when the search completes."
                        : "The search stops when the result limit is reached.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if model.mode == .regex {
                HStack(alignment: .top, spacing: 10) {
                    Picker("Regex work", selection: $model.regexWork) {
                        Text("64 Mi units").tag(AtlasWorkspaceStreamLimits.regexWork)
                        Text("256 Mi units").tag(UInt64(256 * 1024 * 1024))
                        Text("1 Gi units").tag(AtlasWorkspaceStreamLimits.maximumRegexWork)
                    }.frame(width: 235)
                        .help("Bounds matcher instructions and comparisons across the whole search, separately from file I/O. Continue uses the same remaining allowance.")
                    Text("Use bounded counts such as {1,80}, alternatives, groups, classes, word boundaries and m/s flags. Patterns require a finite maximum match length, with up to 255 matched scalars. Unbounded *, + and {m,} remain available in Search project Regex. Counts and highlights use the exact retained match, which can differ in length for each result.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            } else if model.mode == .hexBytes {
                Text("Enter complete hexadecimal byte pairs, with optional spaces or newlines between pairs (1–1024 bytes). Matches can include NUL, BOMs, malformed text or partial character encodings. Results keep exact bytes and do not claim a text spelling.")
                    .font(.caption).foregroundStyle(.secondary)
            } else if model.mode == .occurrences {
                Text("Occurrences match one complete identifier with the selected case policy, including comments and literals. ASCII letters, digits, _ and $ are token characters; an identifier cannot start with an ASCII digit. Non-ASCII runs use conservative boundaries. These are text candidates, without compiler resolution.")
                    .font(.caption).foregroundStyle(.secondary)
            } else if model.mode == .expression {
                Text("Use literal terms, quoted phrases, -excluded terms, path: and lang: filters. The first positive literal supplies matches and highlights. Every required or excluded term is checked through the end of the same file observation before that file supplies hits. Choose Regex for a regular-expression pattern.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            HStack {
                if let catalog = model.catalog {
                    Text(catalog.progressive
                        ? "Progressive project discovery · each search observes current files again"
                        : "\(catalog.files) catalogued files · \(catalog.discoveryComplete ? "discovery complete within this scope" : "discovery incomplete")")
                        .font(.caption).foregroundStyle(.secondary)
                } else {
                    Text(model.opening ? "Discovering project files…" : "No accepted file catalog")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Text(model.mode == .hexBytes ? "Up to 256 retained results · exact original bytes" : model.mode == .occurrences
                    ? "Up to 256 retained results · whole-identifier text candidates"
                    : model.mode == .expression
                        ? "Up to 256 retained results · primary literal matches"
                        : model.mode == .regex ? "Up to 256 retained results · exact Regex match witnesses"
                        : "Up to 256 retained results · literal text")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let progress = model.progress {
                VStack(alignment: .leading, spacing: 4) {
                    if progress.summary.discoveryMore || progress.summary.pendingCataloguedFiles > 0 {
                        ProgressView("Discovering and searching project files…")
                        Text("\(progress.summary.cataloguedFiles) files discovered so far; \(progress.summary.pendingCataloguedFiles) await scope admission.")
                            .font(.caption).foregroundStyle(.secondary)
                    } else {
                        ProgressView(value: Double(progress.summary.examinedFiles),
                            total: Double(max(1, progress.summary.searchedFiles)))
                    }
                    Text("Examined \(progress.summary.examinedFiles) of \(progress.summary.searchedFiles) search-eligible files · \(progress.summary.excludedFiles) excluded by location/type · read \(progress.summary.payloadBytes) bytes in \(progress.summary.readCalls) calls")
                        .font(.caption).foregroundStyle(.secondary)
                    if let expression = progress.summary.expression {
                        Text("Expression path/language filters excluded \(expression.excludedFiles) of \(progress.summary.eligibleFiles) location/type-eligible files.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    if let regex = progress.summary.regex {
                        Text("Regex work: \(regex.transitions) of \(regex.maximumWork) units across all files")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Text(model.mode == .expression
                        ? "Matches from completed expression observations appear below. The unfinished file contributes byte progress; its matches remain unconfirmed."
                        : "Matches from finalized files appear below. The unfinished file contributes byte progress; Stop also keeps matches already proved in its observed prefix.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .accessibilityElement(children: .combine)
            }
            Divider()
            HSplitView {
                results.frame(minWidth: 340, idealWidth: 450, maxWidth: .infinity, maxHeight: .infinity)
                selectedMatch.frame(minWidth: 340, idealWidth: 480, maxWidth: .infinity, maxHeight: .infinity)
            }
            Divider()
            Text(model.notice).font(.caption).textSelection(.enabled)
            if !copyNotice.isEmpty { Text(copyNotice).font(.caption).foregroundStyle(.secondary) }
            if let keptExcerpt {
                HStack {
                    Text(desk.notice).font(.caption).textSelection(.enabled)
                    Spacer()
                    Button("Read kept excerpt or add note…") {
                        if let target = desk.keptStreamExcerpt(keptExcerpt, excluding: priorPassages) {
                            observedDraft = AtlasDeskObservedNoteDraft(target: target)
                        }
                    }.disabled(desk.keptStreamExcerpt(keptExcerpt, excluding: priorPassages) == nil)
                }
            }
            if let coverage = model.coverage {
                Text(coverage).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            }
        }
        .padding(14).frame(minWidth: 920, idealWidth: 1140, minHeight: 700, idealHeight: 840)
        .onAppear { presentation.start(); queryFocused = true }
        .onDisappear { presentation.close() }
        .onChange(of: model.queryText) { _, _ in copyNotice = "" }
        .onChange(of: model.scanBytes) { _, _ in copyNotice = "" }
        .onChange(of: model.regexWork) { _, _ in copyNotice = "" }
        .onChange(of: model.countAllMatches) { _, _ in copyNotice = "" }
        .onChange(of: model.caseSensitive) { _, _ in copyNotice = "" }
        .onChange(of: model.mode) { _, _ in copyNotice = "" }
        .onChange(of: model.displayedWitness?.target) { _, _ in copyNotice = "" }
        .sheet(item: Binding(get: { model.currentContext }, set: { if $0 == nil { model.closeContext() } })) { context in
            AtlasObservedReaderView(presentation: context, desk: desk)
        }
        .sheet(item: $observedDraft) { draft in
            AtlasDeskObservedPassageView(model: desk, draft: draft)
        }
    }

    @ViewBuilder private var results: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(model.progress?.countLabel ?? model.report?.summary.countLabel ?? "Results")
                    .font(.subheadline.weight(.semibold))
                Spacer()
                Button("Clear", action: model.clear).disabled(model.report == nil)
            }
            if let accepted = model.progress?.summary ?? model.report?.summary {
                Text(verbatim: accepted.request.mode.label + " query: " + accepted.request.needle)
                    .font(.system(.caption, design: .monospaced)).textSelection(.enabled).lineLimit(3)
            }
            if let report = model.report,
               report.summary.pageHasMoreMatches || report.summary.request.pageStartAfter > 0 {
                HStack {
                    Button("Scan earlier matches", action: model.scanEarlier).disabled(!model.canScanEarlier)
                    Button("Scan later matches", action: model.scanLater).disabled(!model.canScanLater)
                }
                Text(report.summary.identity.progressive
                    ? "Each window discovers and scans current files again. Files and discovery order may have changed; the new results replace the previous observation."
                    : "Each window scans current files again. Files may have changed; the new results replace the previous observation.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let progress = model.progress {
                Text("Select a match to inspect its finalized file observation while the search continues.")
                    .font(.caption).foregroundStyle(.secondary)
                if progress.page.hits.isEmpty {
                    ContentUnavailableView("No finalized-file matches yet", systemImage: "magnifyingglass",
                        description: Text("The search is still running. Unfinished and unexamined contents may contain matches."))
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 6) {
                            ForEach(progress.page.hits) { hit in
                                resultButton(.init(identity: progress.summary.identity, hit: hit),
                                    selected: model.previewTarget, enabled: true)
                            }
                        }
                    }
                    if progress.summary.retainedHits > UInt64(progress.page.hits.count) {
                        Text("Showing \(progress.page.hits.count) matches from this window. All \(progress.summary.retainedHits) retained matches become available when the scan pauses or stops.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
            } else if let report = model.report {
                if !model.reportAuthorized {
                    Text("Previous results are read-only. Search again to select or open them.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if report.hits.isEmpty {
                    ContentUnavailableView("No retained matches", systemImage: "magnifyingglass",
                        description: Text(report.summary.complete
                            ? "No matches were found in the observed contents of the eligible files in this scope."
                            : "This partial search cannot establish that the unsearched or unavailable contents have no matches."))
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 6) {
                            ForEach(report.hits) { hit in
                                resultButton(report.target(for: hit), selected: model.witness?.target,
                                    enabled: model.canSelect)
                            }
                        }
                    }
                }
            } else {
                ContentUnavailableView(model.busy ? "Searching…" : "Search the project catalog",
                    systemImage: "doc.text.magnifyingglass",
                    description: Text("Enter a query and press Search. Matching files appear during the scan; Stop keeps the matches proved so far."))
            }
            Spacer(minLength: 0)
        }.padding(.trailing, 8)
    }

    private func resultButton(_ target: AtlasWorkspaceStreamTarget, selected: AtlasWorkspaceStreamTarget?,
                              enabled: Bool) -> some View {
        Button { model.select(target) } label: {
            hitDescription(target.hit)
                .frame(maxWidth: .infinity, alignment: .leading).padding(8)
                .background(selected == target ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.06))
                .clipShape(RoundedRectangle(cornerRadius: 5))
        }
        .buttonStyle(.plain).disabled(!enabled)
        .accessibilityLabel("Match \(target.hit.index + 1), \(target.hit.displayPath), original bytes \(target.hit.range.start) to \(target.hit.range.end)")
    }

    private func hitDescription(_ hit: AtlasWorkspaceStreamHit) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(verbatim: hit.displayPath).lineLimit(2).font(.system(.body, design: .monospaced))
            Text("Bytes \(hit.range.start)..<\(hit.range.end) · \(hit.encodingLabel)")
                .font(.caption).foregroundStyle(.secondary)
            if let context = hit.context, let parts = context.parts {
                (Text(verbatim: parts.before) + Text(verbatim: parts.match).bold().underline()
                    + Text(verbatim: parts.after))
                    .font(.system(.caption, design: .monospaced)).lineLimit(3)
            }
            if !hit.complete {
                Text("Partial file observation · \(hit.state) · \(hit.consistency)")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var selectedMatch: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let witness = model.displayedWitness, let summary = model.progress?.summary ?? model.report?.summary {
                Text(witness.isRaw ? "Retained matching bytes" : witness.context == nil ? "Retained literal" : "Retained search excerpt")
                    .font(.subheadline.weight(.semibold))
                Text(verbatim: witness.target.hit.displayPath).font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled).lineLimit(3)
                Text("Original bytes \(witness.target.hit.range.start)..<\(witness.target.hit.range.end) · \(witness.target.hit.encodingLabel)")
                    .font(.caption).foregroundStyle(.secondary)
                if let context = witness.context {
                    Text("The match and this bounded excerpt were retained from the same source read. Selecting or copying them does not reopen the file.")
                        .font(.caption).foregroundStyle(.secondary)
                    Text("Excerpt bytes \(context.originalRange.start)..<\(context.originalRange.end) · "
                        + (context.complete ? "requested excerpt complete" : "partial excerpt; the scan stopped before all following bytes were available"))
                        .font(.caption).foregroundStyle(.secondary)
                    if let textRange = context.textRange, context.displayText != nil,
                       textRange != context.originalRange {
                        Text("Displayed text covers bytes \(textRange.start)..<\(textRange.end). Edge bytes remain available in the original hex.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                } else {
                    Text("Only this exact matching text and its original bytes were retained. Surrounding source and a whole-file snapshot were not captured.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let expression = summary.expression {
                    Text(verbatim: "Expression: " + expression.query).font(.caption).textSelection(.enabled)
                    Text("This is a primary-literal match from a file observation that satisfied the expression. Other predicates were checked across that same file observation.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let regex = summary.regex {
                    Text(verbatim: "Regex: " + regex.pattern).font(.caption).textSelection(.enabled)
                    Text("This exact match was verified in its original file observation. File anchors, word boundaries and longest-match decisions remain tied to that search.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                ScrollView([.horizontal, .vertical]) {
                    VStack(alignment: .leading, spacing: 8) {
                        if let context = witness.context, let parts = context.parts {
                            (Text(verbatim: parts.before) + Text(verbatim: parts.match).bold().underline()
                                + Text(verbatim: parts.after))
                                .font(.system(.body, design: .monospaced)).textSelection(.enabled)
                        } else {
                            Text(verbatim: witness.isRaw ? witness.originalHex : witness.text).font(.system(.body, design: .monospaced))
                                .textSelection(.enabled)
                            if let context = witness.context {
                                Text(witness.isRaw
                                    ? "This query retained original bytes without selecting a text decoder. Surrounding captured bytes are shown as hex."
                                    : "A lossless text excerpt is unavailable at these captured boundaries. The retained original bytes are shown below.")
                                    .font(.caption).foregroundStyle(.secondary)
                                Text(verbatim: context.originalHex).font(.system(.caption, design: .monospaced))
                                    .textSelection(.enabled)
                            }
                        }
                    }.frame(maxWidth: .infinity, alignment: .topLeading)
                }.frame(minHeight: 100, maxHeight: .infinity)
                HStack {
                    if !witness.isRaw { Button("Copy match") { copy(witness, hex: false) } }
                    Button("Copy original hex") { copy(witness, hex: true) }
                }
                if let context = witness.context {
                    HStack {
                        Button("Copy excerpt") { copyExcerpt(witness, hex: false) }
                            .disabled(context.displayText == nil)
                        Button("Copy excerpt hex") { copyExcerpt(witness, hex: true) }
                    }
                }
                Button("Keep captured excerpt") {
                    let previous = Set(desk.state?.observedPassages.map(\.id) ?? [])
                    if let target = desk.keepStreamExcerpt(reader: model) {
                        priorPassages = previous; keptExcerpt = target
                    }
                }.disabled(!desk.canKeepStreamExcerpt(reader: model))
                    .help("Keep the lossless captured excerpt with its original byte locations, then read it or add a note. Unseen source remains unknown; no file is reopened.")
                Button("Keep captured bytes") {
                    let previous = Set(desk.state?.observedPassages.map(\.id) ?? [])
                    if let target = desk.keepStreamExcerpt(reader: model, kind: .bytes) {
                        priorPassages = previous; keptExcerpt = target
                    }
                }.disabled(!desk.canKeepStreamExcerpt(reader: model, kind: .bytes))
                    .help("Keep every original byte in the retained context, including binary or malformed input, without selecting a decoder or reopening the source. Add a note or save a checkpoint in the Desk.")
                Button("Read current context") { model.readCurrentContext(transport: .native) }
                    .disabled(!model.canReadCurrentContext)
                Text(witness.isRaw
                    ? "Opens the current pathname as a separate observation with an explicit UTF-8 display. The original bytes are compared independently of text boundaries; no text highlight is invented. Bytes outside the decoded page remain unverified."
                    : "Explicitly opens the current canonical pathname under this project's access grant. The retained match must agree with the newly read original bytes before a highlight is applied.")
                    .font(.caption).foregroundStyle(.secondary)
                if summary.expression != nil {
                    Text("Current context rechecks only these primary literal bytes. It does not recheck the expression's other required or excluded terms against the current file.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if summary.regex != nil {
                    Text("Current context rechecks only the retained match bytes. It does not recheck Regex anchors, word boundaries or longest-match alternatives against the changed file.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            } else if let selected = model.previewTarget {
                hitDescription(selected.hit).textSelection(.enabled)
                if let context = selected.hit.context {
                    Text(verbatim: context.originalHex).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                }
                Text("The selected match will open when the scan pauses or finishes. Pause preserves the remaining search; stopping ends it.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer(minLength: 0)
            } else {
                ContentUnavailableView("Select a retained match", systemImage: "text.magnifyingglass",
                    description: Text("Select a result to inspect its captured match and any retained surrounding excerpt. Current context is a separate explicit read."))
                Spacer(minLength: 0)
            }
        }.padding(.leading, 10)
    }

    private func copy(_ witness: AtlasWorkspaceStreamWitness, hex: Bool) {
        guard !model.closed, model.displayedWitness?.target == witness.target, hex || !witness.isRaw else { return }
        NSPasteboard.general.clearContents()
        if NSPasteboard.general.setString(hex ? witness.originalHex : witness.text, forType: .string) {
            copyNotice = hex ? "Copied exact retained original bytes as hex; no file was reread."
                : "Copied exact retained matching text; no file was reread."
        } else { copyNotice = "The pasteboard did not accept the retained match." }
    }

    private func copyExcerpt(_ witness: AtlasWorkspaceStreamWitness, hex: Bool) {
        guard !model.closed, model.displayedWitness?.target == witness.target, let context = witness.context,
              let contents = hex ? context.originalHex : context.displayText else { return }
        NSPasteboard.general.clearContents()
        if NSPasteboard.general.setString(contents, forType: .string) {
            copyNotice = hex ? "Copied the retained excerpt's original bytes as hex; no file was reread."
                : "Copied the displayed retained excerpt with its original line endings; no file was reread."
        } else { copyNotice = "The pasteboard did not accept the retained excerpt." }
    }
}

import Foundation

/// A retained desk location and a fresh reader are separate identity domains.
/// This decoder validates their explicit transfer receipt before any page is
/// admitted by the ordinary reader. It never resolves the label as a live path.
enum AtlasDeskReaderTransfer {
    static func readerJSON(_ json: String?, state: AtlasDeskState, pane: AtlasDeskPane,
                           destination: UInt64) throws -> String {
        let data = try AtlasDeskWire.admit(json, handle: state.owner, command: "open-reader")
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let location = try JSONDecoder().decode(AtlasDeskLocation.self, from: data)
            guard wire.model_revision.value == state.revision, wire.last_attempt.value == state.lastAttempt,
                  wire.pane.value == pane.id, location == pane.location,
                  wire.label.utf8.elementsEqual(pane.label.utf8),
                  wire.captured_bytes.value <= AtlasReaderLimits.transferBytes,
                  wire.captured_bytes.value <= state.retainedBytes,
                  location.offset <= wire.captured_bytes.value,
                  location.selection == nil || location.selection!.end <= wire.captured_bytes.value,
                  wire.additional_source_bytes_read.value == 0, !wire.native_presented, !wire.source_reopened,
                  state.panes.contains(where: { $0.id == pane.id && $0.location == pane.location
                    && $0.label.utf8.elementsEqual(pane.label.utf8) }),
                  let object = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let reader = object["reader"] as? [String: Any] else {
                throw AtlasReadingDeskError.invalidResponse
            }
            let encoded = try JSONSerialization.data(withJSONObject: reader, options: [.sortedKeys])
            guard let nested = String(data: encoded, encoding: .utf8) else { throw AtlasReadingDeskError.invalidResponse }
            let info = try AtlasReaderInfo.decodeRetainedInitialization(nested, handle: destination, label: pane.label)
            guard info.identity.capturedBytes == wire.captured_bytes.value else { throw AtlasReadingDeskError.invalidResponse }
            return nested
        } catch let error as AtlasReadingDeskError { throw error }
        catch { throw AtlasReadingDeskError.invalidResponse }
    }
    private struct Wire: Decodable {
        let model_revision, last_attempt, pane, captured_bytes, additional_source_bytes_read: AtlasDeskNumber
        let label: String
        let native_presented, source_reopened: Bool
    }
}

/// One independent reader of the original retained pane. Navigation does not
/// mutate the desk until an explicit user action validates the original source
/// association again. Closing/replacing the desk leaves this capture readable.
@MainActor final class AtlasDeskReaderCapture: Identifiable {
    let id = UUID()
    let reader: AtlasPagedReaderModel
    let owner: UInt64
    let pane: AtlasDeskPane
    let identity: AtlasReaderIdentity
    init(reader: AtlasPagedReaderModel, owner: UInt64, pane: AtlasDeskPane, identity: AtlasReaderIdentity) {
        self.reader = reader; self.owner = owner; self.pane = pane; self.identity = identity
    }

    func canUpdate(_ desk: AtlasReadingDeskModel) -> Bool {
        // Updating an already retained pane accepts point and cross-page
        // locations independently of the bounded passage-import limit.
        guard desk.canOperate, reader.canPin, let current = reader.page,
              let selected = reader.rangeForReadingDesk, selected.start <= selected.end,
              selected.end <= current.identity.capturedBytes,
              current.identity.matches(identity), desk.state?.owner == owner,
              let original = desk.state?.panes.first(where: { $0.id == pane.id }) else { return false }
        return original.location.file == pane.location.file && original.location.revision == pane.location.revision
    }

    /// User selections are resolved through the retained Rust source map.
    /// Pending or refused native intent never silently becomes a whole page.
    @discardableResult func keepCurrentPage(in desk: AtlasReadingDeskModel) -> Bool {
        guard canUpdate(desk), let selected = reader.rangeForReadingDesk else { return false }
        return desk.updateRetainedLocation(owner: owner, pane: pane.id, file: pane.location.file,
            sourceRevision: pane.location.revision, start: selected.start, end: selected.end)
    }

    /// Restore both parts of the saved location. The original range is
    /// metadata, so even a selection spanning several pages stays intact.
    @discardableResult func returnToSavedLocation() -> Bool {
        reader.restoreOriginalLocation(identity: identity, offset: pane.location.offset,
            selection: pane.location.selection.map { (start: $0.start, end: $0.end) })
    }
}

extension AtlasReadingDeskModel {
    /// The destination has no source/root grant and can never acquire one from
    /// the checkpoint's label. Every failure closes even a late-initialized
    /// destination; the exporting desk's operation holds its own lease to drain.
    func openReader(pane paneID: UInt64, transport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasDeskReaderCapture {
        guard let domain = readerDomain, transport.comparison?.domain == domain else {
            throw AtlasReadingDeskError.unavailable
        }
        let reader = AtlasPagedReaderModel(transport: transport, search: search, outline: outline, document: document)
        do {
            return try await withRetainedPane(paneID, destinationDomain: domain) { state, pane, initialize in
                try await reader.openRetained(label: pane.label, offset: pane.location.offset, registryDomain: domain) { destination in
                    try AtlasDeskReaderTransfer.readerJSON(initialize(destination), state: state, pane: pane, destination: destination)
                }
                guard let page = reader.page else { throw AtlasReadingDeskError.invalidResponse }
                if let selection = pane.location.selection {
                    guard reader.selectOriginalBytes(start: selection.start, end: selection.end) else {
                        throw AtlasReadingDeskError.invalidResponse
                    }
                }
                return AtlasDeskReaderCapture(reader: reader, owner: state.owner, pane: pane, identity: page.identity)
            }
        } catch { reader.close(); throw error }
    }

    /// Keep the exact original range the user saw, including a retained search
    /// or supplied capture. Source replacement while the desk starts revokes
    /// this intent; it cannot silently import the replacement capture instead.
    func keep(reader: AtlasPagedReaderModel) {
        guard canOperate, reader.canKeep, let original = reader.page, let source = reader.source,
              let selected = reader.rangeForReadingDesk,
              let expectedDomain = readerDomain, reader.retainedRegistryDomain == expectedDomain else { return }
        let navigation = reader.navigation
        let selectionID = reader.textSelection?.id
        let byteSelectionID = reader.currentByteSelection?.id
        let hadNativeIntent = reader.hasTextSelectionIntent
        let retain: @MainActor (@escaping @Sendable (UInt64) throws -> String?) async throws -> String? = { work in
            guard let current = reader.page, current.identity.matches(original.identity), reader.canKeep,
                  current.start == original.start, current.end == original.end,
                  reader.source === source, reader.navigation == navigation,
                  reader.textSelection?.id == selectionID,
                  reader.currentByteSelection?.id == byteSelectionID,
                  reader.hasTextSelectionIntent == hadNativeIntent,
                  let currentSelection = reader.rangeForReadingDesk,
                  currentSelection.start == selected.start, currentSelection.end == selected.end,
                  reader.retainedRegistryDomain == expectedDomain else {
                throw AtlasReadingDeskError.unavailable
            }
            return try await reader.withRetainedReader(work)
        }
        if byteSelectionID != nil || original.identity.capturedBytes > AtlasReaderLimits.transferBytes {
            guard let range = try? AtlasDeskObservedRange(start: selected.start, end: selected.end) else { return }
            let identity = original.identity
            let target = AtlasDeskRetainedPassageImport(originOwner: identity.owner, originFile: identity.file,
                originRevision: identity.revision, capturedBytes: identity.capturedBytes,
                pathHex: identity.pathBytes.map { String(format: "%02x", $0) }.joined(),
                encoding: identity.encoding, selection: range, kind: byteSelectionID == nil ? .text : .bytes)
            keepRetainedPassage(target, sourceDomain: expectedDomain, using: retain)
        } else {
            keepCapture(start: selected.start, end: selected.end, sourceDomain: expectedDomain, using: retain)
        }
    }
}

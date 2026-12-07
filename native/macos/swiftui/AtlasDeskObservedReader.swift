import Foundation

/// Exact selections cross registries only through a currently leased reader.
/// An extent never enters the complete-capture reader/pane transfer path.
extension AtlasReadingDeskModel {
    private func canKeepFromObserved(_ reader: AtlasObservedReaderModel) -> Bool {
        canOperate && !hasUnverifiedChanges && supportsObservedPassages && (state?.annotationCount ?? 0) < 32
            && observedDomain == reader.retentionDomain && reader.retentionDomain != nil
    }

    func canKeepObserved(reader: AtlasObservedReaderModel) -> Bool {
        canKeepFromObserved(reader) && reader.selectionForRetention != nil
    }

    func canKeepObservedBytes(reader: AtlasObservedReaderModel, selectionID: UUID) -> Bool {
        canKeepFromObserved(reader) && supportsObservedBytePassages && reader.canCopy
            && reader.currentByteSelection?.id == selectionID
    }

    @discardableResult func keepObservedBytes(reader: AtlasObservedReaderModel, selectionID: UUID) -> Bool {
        guard canKeepObservedBytes(reader: reader, selectionID: selectionID),
              let selected = reader.currentByteSelection else { return false }
        return keepObservedSelection(reader, id: selected.id, observation: selected.observation,
            start: selected.start, end: selected.end, kind: .bytes)
    }

    @discardableResult func keepObserved(reader: AtlasObservedReaderModel) -> Bool {
        guard canKeepObserved(reader: reader), let selected = reader.selectionForRetention else { return false }
        return keepObservedSelection(reader, id: selected.id, observation: selected.observation,
            start: selected.originalRange.start, end: selected.originalRange.end, kind: .text)
    }

    private func keepObservedSelection(_ reader: AtlasObservedReaderModel, id: UUID,
        observation: AtlasObservedReaderObservation, start: UInt64, end: UInt64, kind: AtlasDeskPassageKind) -> Bool {
        let identity = observation.identity
        guard let domain = reader.retentionDomain,
              let captured = try? AtlasDeskObservedRange(start: observation.capturedRange.start, end: observation.capturedRange.end),
              let range = try? AtlasDeskObservedRange(start: start, end: end) else { return false }
        let target = AtlasDeskObservedImport(originOwner: identity.owner, originFile: identity.file,
            originObservation: observation.id, pathHex: AtlasObservedReaderWire.hex(identity.path),
            encoding: observation.request.encoding.rawValue, consistency: observation.consistency,
            extentSHA256: observation.extentSHA256, capturedRange: captured, selection: range,
            observedLength: observation.observedLength, finalObservedLength: observation.finalObservedLength, kind: kind)
        guard target.isValid else { return false }
        keepObserved(target, sourceDomain: domain) { work in
            guard reader.retentionDomain == domain else { throw AtlasReadingDeskError.unavailable }
            return try await reader.withRetainedObservation(selectionID: id,
                observation: observation, originalBytes: kind == .bytes, work)
        }
        return true
    }
}

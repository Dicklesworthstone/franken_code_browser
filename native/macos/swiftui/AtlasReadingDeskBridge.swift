import Foundation

@_silgen_name("fcb_desk_checkpoint_verify_fd") private func fcb_desk_checkpoint_verify_fd(
    _ descriptor: Int32, _ bytes: UInt64, _ digest: UnsafePointer<UInt8>?) -> UInt8

private func verifyDeskRecoveryIntegrity(_ descriptor: Int32, _ bytes: UInt64, _ digest: [UInt8]) throws {
    guard digest.count == 32, digest.withUnsafeBufferPointer({
        fcb_desk_checkpoint_verify_fd(descriptor, bytes, $0.baseAddress)
    }) == 1 else { throw AtlasDeskRecoveryError.invalidCheckpoint }
}

// Native I/O wiring stays beside the other bridge bindings. The model/storage
// suites supply their own explicit verifier and do not silently accept trailers.
extension AtlasDeskRecoveryService {
    static let local = Self(list: {
        try AtlasDeskRecoveryStore.applicationSupport(verifyIntegrity: verifyDeskRecoveryIntegrity).list()
    }, save: { session, state, write in
        try AtlasDeskRecoveryStore.applicationSupport(verifyIntegrity: verifyDeskRecoveryIntegrity).save(session: session, owner: state.owner,
            revision: state.revision, sourceBytes: state.retainedBytes, write: write)
    }, read: { entry, read in
        try AtlasDeskRecoveryStore.applicationSupport(verifyIntegrity: verifyDeskRecoveryIntegrity).withCheckpoint(entry, read: read)
    }, remove: { entry in
        try AtlasDeskRecoveryStore.applicationSupport(verifyIntegrity: verifyDeskRecoveryIntegrity).remove(entry)
    })
}

@_silgen_name("fcb_desk_create") private func fcb_desk_create() -> UInt64
@_silgen_name("fcb_desk_start") private func fcb_desk_start(_ h: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_state") private func fcb_desk_state(_ h: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_open") private func fcb_desk_open(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64, _ path: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_apply") private func fcb_desk_apply(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64, _ kind: UInt64,
    _ subject: UInt64, _ start: UInt64, _ end: UInt64, _ label: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_annotate") private func fcb_desk_annotate(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64,
    _ pane: UInt64, _ label: UnsafePointer<CChar>?, _ body: UnsafePointer<UInt8>?, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_edit_bookmark") private func fcb_desk_edit_bookmark(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64,
    _ bookmark: UInt64, _ label: UnsafePointer<CChar>?, _ body: UnsafePointer<UInt8>?, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_bookmark_copies") private func fcb_desk_bookmark_copies(_ h: UInt64, _ revision: UInt64,
    _ bookmark: UInt64, _ sequence: UInt64, _ pane: UInt64, _ start: UInt64, _ work: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_suggest_reattachment") private func fcb_desk_suggest_reattachment(_ h: UInt64, _ revision: UInt64,
    _ bookmark: UInt64, _ sequence: UInt64, _ pane: UInt64, _ work: UInt64, _ edits: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_reattach_range") private func fcb_desk_reattach_range(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64,
    _ bookmark: UInt64, _ sequence: UInt64, _ pane: UInt64, _ file: UInt64, _ sourceRevision: UInt64,
    _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_window") private func fcb_desk_window(_ h: UInt64, _ revision: UInt64, _ pane: UInt64, _ offset: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_reader") private func fcb_desk_import_reader(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64,
    _ reader: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_reader_passage") private func fcb_desk_import_reader_passage(_ h: UInt64,
    _ revision: UInt64, _ attempt: UInt64, _ reader: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_reader_byte_passage") private func fcb_desk_import_reader_byte_passage(_ h: UInt64,
    _ revision: UInt64, _ attempt: UInt64, _ reader: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_observation") private func fcb_desk_import_observation(_ h: UInt64, _ revision: UInt64,
    _ attempt: UInt64, _ reader: UInt64, _ observation: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_observation_bytes") private func fcb_desk_import_observation_bytes(_ h: UInt64, _ revision: UInt64,
    _ attempt: UInt64, _ reader: UInt64, _ observation: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_stream_excerpt") private func fcb_desk_import_stream_excerpt(_ h: UInt64,
    _ revision: UInt64, _ attempt: UInt64, _ stream: UInt64, _ family: UInt64, _ generation: UInt64,
    _ queryRevision: UInt64, _ index: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_import_stream_byte_excerpt") private func fcb_desk_import_stream_byte_excerpt(_ h: UInt64,
    _ revision: UInt64, _ attempt: UInt64, _ stream: UInt64, _ family: UInt64, _ generation: UInt64,
    _ queryRevision: UInt64, _ index: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_observed_passage") private func fcb_desk_observed_passage(_ h: UInt64, _ revision: UInt64,
    _ passage: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_observed_passage_copies") private func fcb_desk_observed_passage_copies(
    _ h: UInt64, _ revision: UInt64, _ passage: UInt64, _ sequence: UInt64,
    _ pane: UInt64, _ start: UInt64, _ work: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_reattach_observed_passage_range") private func fcb_desk_reattach_observed_passage_range(
    _ h: UInt64, _ revision: UInt64, _ attempt: UInt64, _ passage: UInt64, _ sequence: UInt64,
    _ pane: UInt64, _ file: UInt64, _ sourceRevision: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_edit_observed_passage") private func fcb_desk_edit_observed_passage(_ h: UInt64, _ revision: UInt64,
    _ attempt: UInt64, _ passage: UInt64, _ sequence: UInt64, _ label: UnsafePointer<CChar>?,
    _ body: UnsafePointer<UInt8>?, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_forget_observed_passage") private func fcb_desk_forget_observed_passage(_ h: UInt64,
    _ revision: UInt64, _ attempt: UInt64, _ passage: UInt64, _ sequence: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_open_reader") private func fcb_desk_open_reader(_ h: UInt64, _ revision: UInt64,
    _ pane: UInt64, _ destination: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_find_captures") private func fcb_desk_find_captures(_ h: UInt64, _ revision: UInt64,
    _ generation: UInt64, _ mode: UInt64, _ flags: UInt64, _ startAfter: UInt64,
    _ maxMatches: UInt64, _ maxScanBytes: UInt64, _ query: UnsafePointer<UInt8>?,
    _ queryBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_find_captures_next") private func fcb_desk_find_captures_next(_ h: UInt64,
    _ revision: UInt64, _ acceptedGeneration: UInt64, _ generation: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_activate_capture_hit") private func fcb_desk_activate_capture_hit(_ h: UInt64,
    _ revision: UInt64, _ attempt: UInt64, _ generation: UInt64, _ index: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_clear_capture_query") private func fcb_desk_clear_capture_query(_ h: UInt64,
    _ revision: UInt64, _ generation: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_find_passages") private func fcb_desk_find_passages(_ h: UInt64, _ revision: UInt64,
    _ generation: UInt64, _ flags: UInt64, _ startAfter: UInt64, _ maxMatches: UInt64,
    _ maxScanBytes: UInt64, _ query: UnsafePointer<UInt8>?, _ queryBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_find_passages_bytes") private func fcb_desk_find_passages_bytes(_ h: UInt64, _ revision: UInt64,
    _ generation: UInt64, _ startAfter: UInt64, _ maxMatches: UInt64, _ maxScanBytes: UInt64,
    _ query: UnsafePointer<UInt8>?, _ queryBytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_find_passages_next") private func fcb_desk_find_passages_next(_ h: UInt64,
    _ revision: UInt64, _ accepted: UInt64, _ generation: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_read_passage_hit") private func fcb_desk_read_passage_hit(_ h: UInt64,
    _ revision: UInt64, _ generation: UInt64, _ index: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_clear_passage_query") private func fcb_desk_clear_passage_query(_ h: UInt64,
    _ revision: UInt64, _ generation: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_restore") private func fcb_desk_restore(_ h: UInt64, _ revision: UInt64, _ attempt: UInt64, _ path: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_save") private func fcb_desk_save(_ h: UInt64, _ revision: UInt64, _ path: UnsafePointer<CChar>?, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_export") private func fcb_desk_export(_ h: UInt64, _ revision: UInt64, _ path: UnsafePointer<CChar>?,
    _ sourceBytes: UInt64, _ outputBytes: UInt64, _ outputScalars: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_desk_cancel") private func fcb_desk_cancel(_ h: UInt64) -> UInt8
@_silgen_name("fcb_desk_close") private func fcb_desk_close(_ h: UInt64) -> UInt8
@_silgen_name("fcb_free_string") private func deskFreeString(_ pointer: UnsafeMutablePointer<CChar>?)

extension AtlasReadingDeskTransport {
    static let native = Self(create: { fcb_desk_create() }, run: { handle, request in
        func pathAllowed(_ path: String) -> Bool {
            !path.isEmpty && path.utf8.count <= 16_384 && !path.utf8.contains(0)
        }
        switch request {
        case .start: return take(fcb_desk_start(handle))
        case .state: return take(fcb_desk_state(handle))
        case .capture(let revision, let attempt, let path):
            guard pathAllowed(path) else { return nil }
            return path.withCString { take(fcb_desk_open(handle, revision, attempt, $0)) }
        case .apply(let revision, let attempt, let kind, let subject, let start, let end, let label):
            guard label.utf8.count <= 256, !label.utf8.contains(0) else { return nil }
            return label.withCString { take(fcb_desk_apply(handle, revision, attempt, kind, subject, start, end, $0)) }
        case .annotate(let revision, let attempt, let pane, let label, let body):
            guard AtlasDeskNoteTarget.validText(label: label, body: body) else { return nil }
            return label.withCString { labelPointer in
                // Counted original UTF-8 preserves embedded NUL and multiline
                // note text; only the label uses the legacy C-string contract.
                Array(body.utf8).withUnsafeBufferPointer { bytes in
                    take(fcb_desk_annotate(handle, revision, attempt, pane,
                        labelPointer, bytes.baseAddress, UInt64(bytes.count)))
                }
            }
        case .editBookmark(let revision, let attempt, let bookmark, let label, let body):
            guard AtlasDeskNoteTarget.validText(label: label, body: body) else { return nil }
            return label.withCString { labelPointer in
                Array(body.utf8).withUnsafeBufferPointer { bytes in
                    take(fcb_desk_edit_bookmark(handle, revision, attempt, bookmark,
                        labelPointer, bytes.baseAddress, UInt64(bytes.count)))
                }
            }
        case .window(let revision, let pane, let offset):
            return take(fcb_desk_window(handle, revision, pane, offset, 64 * 1024))
        case .bookmarkCopies(let revision, let bookmark, let sequence, let pane, let start, let work):
            guard start <= 4 * 1024 * 1024, work <= 64 * 1024 * 1024 else { return nil }
            return take(fcb_desk_bookmark_copies(handle, revision, bookmark, sequence, pane, start, work))
        case .suggestReattachment(let revision, let bookmark, let sequence, let pane, let work, let edits):
            guard work <= 64 * 1024 * 1024, edits <= 512 else { return nil }
            return take(fcb_desk_suggest_reattachment(handle, revision, bookmark, sequence, pane, work, edits))
        case .reattachRange(let revision, let attempt, let bookmark, let sequence, let pane,
            let file, let sourceRevision, let start, let end):
            guard start < end, end <= 4 * 1024 * 1024 else { return nil }
            return take(fcb_desk_reattach_range(handle, revision, attempt, bookmark, sequence, pane,
                file, sourceRevision, start, end))
        case .keep(let revision, let attempt, let reader, let start, let end):
            return take(fcb_desk_import_reader(handle, revision, attempt, reader, start, end))
        case .openReader(let revision, let pane, let destination):
            return take(fcb_desk_open_reader(handle, revision, pane, destination))
        case .restore(let revision, let attempt, let path):
            guard pathAllowed(path) else { return nil }
            return path.withCString { take(fcb_desk_restore(handle, revision, attempt, $0)) }
        case .save(let revision, let path, let bytes):
            guard pathAllowed(path) else { return nil }
            return path.withCString { take(fcb_desk_save(handle, revision, $0, bytes)) }
        case .exportSourcePack(let revision, let path, let limits):
            guard pathAllowed(path), limits.isValid else { return nil }
            return path.withCString { take(fcb_desk_export(handle, revision, $0,
                limits.sourceBytes, limits.outputBytes, limits.outputScalars)) }
        }
    }, cancel: { fcb_desk_cancel($0) == 1 }, close: { fcb_desk_close($0) == 1 }, retirementFailed: {
        try? FileHandle.standardError.write(contentsOf: Data("FCB_DESK_RETIREMENT_UNAVAILABLE\n".utf8))
    }, readerDomain: AtlasReaderTransport.native.comparison?.domain,
       observed: AtlasDeskObservedTransport(domain: AtlasObservedReaderTransport.nativeDomain,
        keep: { handle, revision, attempt, reader, observation, start, end in
            guard reader > 0, observation > 0, start < end,
                  end - start <= AtlasDeskObservation.maximumSelectionBytes else { return nil }
            return take(fcb_desk_import_observation(handle, revision, attempt, reader, observation, start, end))
        }, read: { handle, revision, passage in
            take(fcb_desk_observed_passage(handle, revision, passage))
        }, edit: { handle, revision, attempt, passage, sequence, label, body in
            guard AtlasDeskNoteTarget.validText(label: label, body: body) else { return nil }
            return label.withCString { labelPointer in
                Array(body.utf8).withUnsafeBufferPointer { bytes in
                    take(fcb_desk_edit_observed_passage(handle, revision, attempt, passage,
                        sequence, labelPointer, bytes.baseAddress, UInt64(bytes.count)))
                }
            }
        }, forget: { handle, revision, attempt, passage, sequence in
            take(fcb_desk_forget_observed_passage(handle, revision, attempt, passage, sequence))
        }, keepBytes: { handle, revision, attempt, reader, observation, start, end in
            guard reader > 0, observation > 0, start < end,
                  end - start <= AtlasDeskObservation.maximumSelectionBytes else { return nil }
            return take(fcb_desk_import_observation_bytes(handle, revision, attempt, reader, observation, start, end))
        }, copies: { handle, revision, passage, sequence, pane, start, work in
            guard passage > 0, sequence > 0, pane > 0,
                  start <= AtlasDeskObservedCopiesTarget.maximumSourceBytes,
                  work <= AtlasDeskObservedCopiesTarget.maximumWork else { return nil }
            return take(fcb_desk_observed_passage_copies(handle, revision, passage, sequence, pane, start, work))
        }, reattach: { handle, revision, attempt, passage, sequence, pane, file, sourceRevision, start, end in
            guard attempt > revision, passage > 0, sequence > 0, sequence < UInt64.max,
                  pane > 0, file > 0, sourceRevision > 0,
                  start < end, end <= AtlasDeskObservedCopiesTarget.maximumSourceBytes,
                  end - start <= AtlasDeskObservation.maximumSelectionBytes else { return nil }
            return take(fcb_desk_reattach_observed_passage_range(handle, revision, attempt,
                passage, sequence, pane, file, sourceRevision, start, end))
        }), stream: AtlasDeskStreamTransport(domain: AtlasWorkspaceStreamTransport.nativeDomain,
        keep: { handle, revision, attempt, owner, family, generation, queryRevision, index in
            guard owner > 0, generation > 0, index < 256,
                  (family == 0 && queryRevision == 0) || (family == 1 && queryRevision > 0) else { return nil }
            return take(fcb_desk_import_stream_excerpt(handle, revision, attempt, owner,
                family, generation, queryRevision, index))
        }, keepBytes: { handle, revision, attempt, owner, family, generation, queryRevision, index in
            guard owner > 0, generation > 0, index < 256,
                  (family == 0 && queryRevision == 0) || (family == 1 && queryRevision > 0) else { return nil }
            return take(fcb_desk_import_stream_byte_excerpt(handle, revision, attempt, owner,
                family, generation, queryRevision, index))
        }), retainedPassage: AtlasReaderTransport.native.comparison.map { comparison in
            AtlasDeskRetainedPassageTransport(domain: comparison.domain,
                keep: { handle, revision, attempt, reader, start, end in
                    guard reader > 0, start < end, end <= AtlasDeskRetainedPassageImport.maximumCaptureBytes,
                          end - start <= AtlasDeskObservation.maximumSelectionBytes else { return nil }
                    return take(fcb_desk_import_reader_passage(handle, revision, attempt, reader, start, end))
                }, keepBytes: { handle, revision, attempt, reader, start, end in
                    guard reader > 0, start < end, end <= AtlasDeskRetainedPassageImport.maximumCaptureBytes,
                          end - start <= AtlasDeskObservation.maximumSelectionBytes else { return nil }
                    return take(fcb_desk_import_reader_byte_passage(handle, revision, attempt, reader, start, end))
                })
        }, search: AtlasDeskSearchTransport(begin: { handle, revision, generation, mode, caseSensitive, query in
            guard generation > 0, AtlasDeskSearchTransport.validQuery(query), mode != .regex || caseSensitive else { return nil }
            return Array(query.utf8).withUnsafeBufferPointer { bytes in
                take(fcb_desk_find_captures(handle, revision, generation, mode.rawValue,
                    caseSensitive ? 2 : 3, 0, AtlasDeskSearchTransport.retainedLimit,
                    AtlasDeskSearchTransport.maximumScanBytes, bytes.baseAddress, UInt64(bytes.count)))
            }
        }, next: { handle, revision, accepted, generation in
            guard accepted > 0, generation > accepted else { return nil }
            return take(fcb_desk_find_captures_next(handle, revision, accepted, generation))
        }, activate: { handle, revision, attempt, generation, index in
            guard attempt > revision, generation > 0, index < AtlasDeskSearchTransport.retainedLimit else { return nil }
            return take(fcb_desk_activate_capture_hit(handle, revision, attempt, generation, index))
        }, clear: { handle, revision, generation in
            guard generation > 0 else { return nil }
            return take(fcb_desk_clear_capture_query(handle, revision, generation))
        }, supportsRegex: true), passageSearch: AtlasDeskPassageSearchTransport(begin: { handle, revision, generation, mode, caseSensitive, query in
            guard generation > 0, !query.isEmpty, query.count <= AtlasDeskPassageSearchTransport.maximumQueryBytes,
                  mode != .bytes || caseSensitive,
                  mode == .bytes || String(data: Data(query), encoding: .utf8) != nil else { return nil }
            return query.withUnsafeBufferPointer { bytes in
                if mode == .bytes {
                    return take(fcb_desk_find_passages_bytes(handle, revision, generation, 0,
                        AtlasDeskPassageSearchTransport.retainedLimit, AtlasDeskPassageSearchTransport.maximumScanBytes,
                        bytes.baseAddress, UInt64(bytes.count)))
                }
                return take(fcb_desk_find_passages(handle, revision, generation, caseSensitive ? 0 : 1, 0,
                    AtlasDeskPassageSearchTransport.retainedLimit, AtlasDeskPassageSearchTransport.maximumScanBytes,
                    bytes.baseAddress, UInt64(bytes.count)))
            }
        }, next: { handle, revision, accepted, generation in
            guard accepted > 0, generation > accepted else { return nil }
            return take(fcb_desk_find_passages_next(handle, revision, accepted, generation))
        }, read: { handle, revision, generation, index in
            guard generation > 0, index < AtlasDeskPassageSearchTransport.retainedLimit else { return nil }
            return take(fcb_desk_read_passage_hit(handle, revision, generation, index))
        }, clear: { handle, revision, generation in
            guard generation > 0 else { return nil }
            return take(fcb_desk_clear_passage_query(handle, revision, generation))
        }))

    private static func take(_ pointer: UnsafeMutablePointer<CChar>?) -> String? {
        guard let pointer else { return nil }
        defer { deskFreeString(pointer) }
        // The producer owns and terminates its allocation. Admit its bounded
        // framing before making a native copy; reject malformed UTF-8 instead
        // of replacing bytes in a response carrying source coordinates.
        var length = 0
        while length <= AtlasDeskWire.maximumResponseBytes && pointer[length] != 0 { length += 1 }
        guard length > 0, length <= AtlasDeskWire.maximumResponseBytes else { return nil }
        return String(data: Data(bytes: pointer, count: length), encoding: .utf8)
    }
}

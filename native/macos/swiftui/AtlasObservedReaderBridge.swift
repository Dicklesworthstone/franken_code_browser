import Foundation

private typealias ObservedReaderPoll = @convention(c) (UnsafeMutableRawPointer?) -> Int32
@_silgen_name("fcb_observed_reader_create") private func observedReaderCreate() -> UInt64
@_silgen_name("fcb_observed_reader_open") private func observedReaderOpen(
    _ handle: UInt64, _ root: UnsafePointer<CChar>?, _ relativeHex: UnsafePointer<CChar>?,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_open_file") private func observedReaderOpenFile(
    _ handle: UInt64, _ absoluteHex: UnsafePointer<CChar>?,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_info") private func observedReaderInfo(_ handle: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_window") private func observedReaderWindow(
    _ handle: UInt64, _ offset: UInt64, _ bytes: UInt64, _ encoding: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_tail") private func observedReaderTail(
    _ handle: UInt64, _ bytes: UInt64, _ encoding: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_retained") private func observedReaderRetained(
    _ handle: UInt64, _ observation: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_lines") private func observedReaderLines(
    _ handle: UInt64, _ firstLine: UInt64, _ lines: UInt64, _ maximumBytes: UInt64,
    _ maximumScanBytes: UInt64, _ encoding: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_position") private func observedReaderPosition(
    _ handle: UInt64, _ line: UInt64, _ column: UInt64, _ columnKind: UInt64,
    _ maximumBytes: UInt64, _ maximumScanBytes: UInt64, _ encoding: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_copy") private func observedReaderCopy(
    _ handle: UInt64, _ observation: UInt64, _ start: UInt64, _ end: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_resolve_selection") private func observedReaderResolveSelection(
    _ handle: UInt64, _ observation: UInt64, _ utf8Start: UInt64, _ utf8End: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find_mode") private func observedReaderFindMode(
    _ handle: UInt64, _ generation: UInt64, _ needle: UnsafePointer<CChar>?, _ encoding: UInt64,
    _ mode: UInt64, _ caseSensitive: UInt64, _ countAllMatches: UInt64,
    _ maximumMatches: UInt64, _ maximumScanBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find_page") private func observedReaderFindPage(
    _ handle: UInt64, _ generation: UInt64, _ needle: UnsafePointer<CChar>?, _ encoding: UInt64,
    _ mode: UInt64, _ caseSensitive: UInt64, _ countAllMatches: UInt64, _ startAfter: UInt64,
    _ maximumMatches: UInt64, _ maximumScanBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find") private func observedReaderFind(
    _ handle: UInt64, _ generation: UInt64, _ needle: UnsafePointer<CChar>?, _ encoding: UInt64,
    _ maximumMatches: UInt64, _ maximumScanBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find_counted") private func observedReaderFindCounted(
    _ handle: UInt64, _ generation: UInt64, _ needle: UnsafePointer<CChar>?, _ encoding: UInt64,
    _ maximumMatches: UInt64, _ maximumScanBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find_matching") private func observedReaderFindMatching(
    _ handle: UInt64, _ generation: UInt64, _ needle: UnsafePointer<CChar>?, _ encoding: UInt64,
    _ caseSensitive: UInt64, _ countAllMatches: UInt64, _ maximumMatches: UInt64, _ maximumScanBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find_bytes_page") private func observedReaderFindBytesPage(
    _ handle: UInt64, _ generation: UInt64, _ needle: UnsafePointer<UInt8>?, _ needleBytes: UInt64,
    _ encoding: UInt64, _ countAllMatches: UInt64, _ startAfter: UInt64,
    _ maximumMatches: UInt64, _ maximumScanBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_find_regex_page") private func observedReaderFindRegexPage(
    _ handle: UInt64, _ generation: UInt64, _ pattern: UnsafePointer<CChar>?, _ encoding: UInt64,
    _ countAllMatches: UInt64, _ startAfter: UInt64, _ maximumMatches: UInt64,
    _ maximumScanBytes: UInt64, _ maximumTransitions: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_search_hit") private func observedReaderSearchHit(
    _ handle: UInt64, _ generation: UInt64, _ index: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_search_excerpt") private func observedReaderSearchExcerpt(
    _ handle: UInt64, _ generation: UInt64, _ index: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_observe_hit") private func observedReaderObserveHit(
    _ handle: UInt64, _ generation: UInt64, _ index: UInt64, _ contextBytes: UInt64, _ windowBytes: UInt64,
    _ poll: ObservedReaderPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_compare_ranges") private func observedReaderCompareRanges(
    _ beforeOwner: UInt64, _ beforeObservation: UInt64, _ beforeStart: UInt64, _ beforeEnd: UInt64,
    _ afterOwner: UInt64, _ afterObservation: UInt64, _ afterStart: UInt64, _ afterEnd: UInt64,
    _ generation: UInt64, _ maxEditDistance: UInt64, _ maxWork: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_observed_reader_cancel") private func observedReaderCancel(_ handle: UInt64) -> UInt8
@_silgen_name("fcb_observed_reader_close") private func observedReaderClose(_ handle: UInt64) -> UInt8
@_silgen_name("fcb_free_string") private func observedReaderFree(_ pointer: UnsafeMutablePointer<CChar>?)

extension AtlasObservedReaderTransport {
    static let native = Self(
        create: { observedReaderCreate() },
        open: { handle, input, cancellation in
            try observedReaderPolling(cancellation) { poll, context in
                switch input.route {
                case .selectedFile:
                    return input.absoluteHex.withCString { absolute in
                        observedReaderOpenFile(handle, absolute, poll, context)
                    }
                case .project:
                    return input.root.withCString { root in
                        input.relativeHex.withCString { relative in
                            observedReaderOpen(handle, root, relative, poll, context)
                        }
                    }
                }
            }
        },
        info: { try observedReaderTake(observedReaderInfo($0)) },
        window: { handle, request, cancellation in
            try observedReaderPolling(cancellation) { poll, context in
                observedReaderWindow(handle, request.offset, request.bytes, request.encoding.abi, poll, context)
            }
        },
        retained: { try observedReaderTake(observedReaderRetained($0, $1)) },
        copy: { try observedReaderTake(observedReaderCopy($0, $1, $2, $3)) },
        cancel: { observedReaderCancel($0) != 0 }, close: { observedReaderClose($0) != 0 },
        retirementFailed: { NSLog("Observed range reader retirement could not be confirmed") },
        search: .init(find: { handle, request, cancellation in
            guard request.pageStartAfter == 0, request.mode != .hexBytes, request.mode != .regex else {
                throw AtlasObservedReaderError.invalidInput
            }
            return try observedReaderPolling(cancellation) { poll, context in
                request.needle.withCString { needle in
                    if request.mode != .text {
                        return observedReaderFindMode(handle, request.generation, needle, request.encoding.abi,
                            request.mode.abi, request.caseSensitive ? 1 : 0, request.countAllMatches ? 1 : 0,
                            request.maximumMatches, request.maximumScanBytes, poll, context)
                    }
                    if !request.caseSensitive {
                        return observedReaderFindMatching(handle, request.generation, needle, request.encoding.abi,
                            0, request.countAllMatches ? 1 : 0, request.maximumMatches, request.maximumScanBytes, poll, context)
                    }
                    if request.countAllMatches {
                        return observedReaderFindCounted(handle, request.generation, needle, request.encoding.abi,
                            request.maximumMatches, request.maximumScanBytes, poll, context)
                    }
                    return observedReaderFind(handle, request.generation, needle, request.encoding.abi,
                        request.maximumMatches, request.maximumScanBytes, poll, context)
                }
            }
        }, hit: { try observedReaderTake(observedReaderSearchHit($0, $1, $2)) },
        observeHit: { handle, witness, request, cancellation in
            let target = witness.target, range = witness.target.hit.range
            let byteOnly = witness.mode == .hexBytes
            let boundarySlack: UInt64 = byteOnly ? 0 : 8
            guard target.identity.owner == handle, target.generation > 0,
                  target.hit.index < AtlasObservedReaderSearchLimits.matches,
                  request.encoding == witness.encoding, request.offset <= range.start,
                  range.count > 0, request.bytes >= 4, request.bytes >= boundarySlack,
                  range.count <= request.bytes - boundarySlack else {
                throw AtlasObservedReaderError.invalidInput
            }
            let prefix = range.start - request.offset
            // Raw pages retain exact bytes with no scalar boundary padding.
            // Text requests keep their decoder/token boundary requirements.
            if byteOnly {
                guard prefix <= request.bytes - range.count else { throw AtlasObservedReaderError.invalidInput }
            } else if witness.mode == .occurrences {
                guard request.bytes >= 24, range.count <= request.bytes - 24,
                      prefix >= min(range.start, 8), prefix <= request.bytes - range.count - 16 else {
                    throw AtlasObservedReaderError.invalidInput
                }
            } else {
                guard prefix <= request.bytes - range.count - 8 else { throw AtlasObservedReaderError.invalidInput }
            }
            return try observedReaderPolling(cancellation) { poll, context in
                observedReaderObserveHit(handle, target.generation, target.hit.index, prefix, request.bytes, poll, context)
            }
        }, findPage: { handle, request, cancellation in
            guard request.mode != .hexBytes, request.mode != .regex else { throw AtlasObservedReaderError.invalidInput }
            return try observedReaderPolling(cancellation) { poll, context in
                request.needle.withCString { needle in
                    observedReaderFindPage(handle, request.generation, needle, request.encoding.abi,
                        request.mode.abi, request.caseSensitive ? 1 : 0,
                        request.countAllMatches ? 1 : 0, request.pageStartAfter,
                        request.maximumMatches, request.maximumScanBytes, poll, context)
                }
            }
        }, openExcerpt: { handle, witness, cancellation in
            let target = witness.target
            guard target.identity.owner == handle, target.generation > 0,
                  target.hit.index < AtlasObservedReaderSearchLimits.matches,
                  let context = witness.context, witness.mode == .hexBytes || context.textRange != nil,
                  context.containsWitness(witness.originalHex, at: target.hit.range) else {
                throw AtlasObservedReaderError.invalidInput
            }
            return try observedReaderPolling(cancellation) { poll, context in
                observedReaderSearchExcerpt(handle, target.generation, target.hit.index, poll, context)
            }
        }, findBytesPage: { handle, request, cancellation in
            guard request.mode == .hexBytes, request.caseSensitive,
                  let bytes = request.rawNeedle, !bytes.isEmpty, bytes.count <= 1024 else {
                throw AtlasObservedReaderError.invalidInput
            }
            return try observedReaderPolling(cancellation) { poll, context in
                bytes.withUnsafeBufferPointer { buffer in
                    observedReaderFindBytesPage(handle, request.generation, buffer.baseAddress,
                        UInt64(buffer.count), request.encoding.abi, request.countAllMatches ? 1 : 0,
                        request.pageStartAfter, request.maximumMatches, request.maximumScanBytes, poll, context)
                }
            }
        }, findRegexPage: { handle, request, cancellation in
            guard request.mode == .regex, request.caseSensitive, request.rawNeedle == nil else {
                throw AtlasObservedReaderError.invalidInput
            }
            return try observedReaderPolling(cancellation) { poll, context in
                request.needle.withCString { pattern in
                    observedReaderFindRegexPage(handle, request.generation, pattern, request.encoding.abi,
                        request.countAllMatches ? 1 : 0, request.pageStartAfter, request.maximumMatches,
                        request.maximumScanBytes, request.maximumRegexWork, poll, context)
                }
            }
        }), lines: { handle, request, cancellation in
            try observedReaderPolling(cancellation) { poll, context in
                observedReaderLines(handle, request.firstLine, request.lines, request.maximumSelectedBytes,
                    request.maximumScanBytes, request.encoding.abi, poll, context)
            }
        }, position: { handle, request, cancellation in
            try observedReaderPolling(cancellation) { poll, context in
                observedReaderPosition(handle, request.line, request.column, request.kind.abi,
                    request.maximumSelectedBytes, request.maximumScanBytes, request.encoding.abi, poll, context)
            }
        }, resolveSelection: { try observedReaderTake(observedReaderResolveSelection($0, $1, $2, $3)) },
        tail: { handle, request, cancellation in
            try observedReaderPolling(cancellation) { poll, context in
                observedReaderTail(handle, request.bytes, request.encoding.abi, poll, context)
            }
        }, domain: nativeDomain, compareRanges: { request in
            let before = request.input.before, after = request.input.after
            guard request.input.domain == nativeDomain, request.generation > 0 else {
                throw AtlasObservedReaderError.invalidInput
            }
            try request.limits.validate()
            return try observedReaderTake(observedReaderCompareRanges(
                before.observation.identity.owner, before.observation.id, before.range.start, before.range.end,
                after.observation.identity.owner, after.observation.id, after.range.start, after.range.end,
                request.generation, request.limits.edits, request.limits.work))
        })
}

private func observedReaderPolling(_ cancellation: AtlasSearchCancellation,
    _ call: (ObservedReaderPoll, UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar>?) throws -> String? {
    guard !cancellation.isCanceled else { throw AtlasObservedReaderError.canceled }
    let poll: ObservedReaderPoll = { context in
        guard let context else { return 1 }
        return Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().isCanceled ? 1 : 0
    }
    return try withExtendedLifetime(cancellation) {
        let result = try observedReaderTake(call(poll, Unmanaged.passUnretained(cancellation).toOpaque()))
        // Read-only observations carry no external write effect. Obsolete
        // replies are freed and suppressed without substituting new live bytes.
        guard !cancellation.isCanceled else { throw AtlasObservedReaderError.canceled }
        return result
    }
}

private func observedReaderTake(_ pointer: UnsafeMutablePointer<CChar>?) throws -> String? {
    guard let pointer else { return nil }
    defer { observedReaderFree(pointer) }
    let count = strnlen(pointer, AtlasObservedReaderLimits.responseBytes + 1)
    guard count <= AtlasObservedReaderLimits.responseBytes,
          let text = String(data: Data(bytes: pointer, count: count), encoding: .utf8) else {
        throw AtlasObservedReaderError.invalidResponse
    }
    return text
}

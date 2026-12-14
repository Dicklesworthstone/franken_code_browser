import Foundation

private typealias IndexPoll = @convention(c) (UnsafeMutableRawPointer?) -> Int32
@_silgen_name("fcb_atlas_create") private func indexedCreate() -> UInt64
@_silgen_name("fcb_atlas_open_cancelable") private func indexedOpen(_ h: UInt64, _ root: UnsafePointer<CChar>?,
    _ files: UInt64, _ poll: IndexPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_open_with_policy_cancelable") private func indexedOpenWithPolicy(
    _ h: UInt64, _ root: UnsafePointer<CChar>?, _ files: UInt64, _ policy: UInt64,
    _ poll: IndexPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_open_directory_with_policy_cancelable")
private func indexedOpenDirectory(_ h: UInt64, _ root: UnsafePointer<CChar>?,
    _ directory: UnsafePointer<UInt8>?, _ directoryLength: UInt64, _ files: UInt64, _ policy: UInt64,
    _ poll: IndexPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_open_file_with_policy_cancelable")
private func indexedOpenFile(_ h: UInt64, _ root: UnsafePointer<CChar>?,
    _ file: UnsafePointer<UInt8>?, _ fileLength: UInt64, _ files: UInt64, _ policy: UInt64,
    _ poll: IndexPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_index_begin") private func indexedBuildBegin(_ h: UInt64, _ g: UInt64,
    _ files: UInt64, _ fileBytes: UInt64, _ sourceBytes: UInt64, _ grams: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_index_begin_scoped") private func indexedScopedBuildBegin(_ h: UInt64, _ g: UInt64,
    _ files: UInt64, _ fileBytes: UInt64, _ sourceBytes: UInt64, _ grams: UInt64,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_index_step_cancelable") private func indexedBuildStep(_ h: UInt64, _ g: UInt64,
    _ poll: IndexPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin") private func indexedQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_scoped") private func indexedScopedQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_step_cancelable") private func indexedQueryStep(_ h: UInt64, _ g: UInt64,
    _ poll: IndexPoll?, _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_path_scoped") private func indexedPathScopedQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_matching") private func indexedMatchingQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_expression")
private func indexedExpressionQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_counted_matching")
private func indexedCountedQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_counted_expression")
private func indexedCountedExpressionQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_regex")
private func indexedRegexQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ pattern: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ skip: UInt64,
    _ hits: UInt64, _ bytes: UInt64, _ transitions: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_indexed_begin_window")
private func indexedWindowQueryBegin(_ h: UInt64, _ g: UInt64, _ index: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ expression: UInt64, _ countAll: UInt64, _ skip: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_search_page") private func indexedPage(_ h: UInt64, _ g: UInt64,
    _ start: UInt64, _ count: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_structure_indexed_begin") private func indexedStructureQueryBegin(
    _ h: UInt64, _ g: UInt64, _ index: UInt64, _ mode: UInt64, _ nameMode: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_structure_indexed_begin_window") private func indexedStructureWindowQueryBegin(
    _ h: UInt64, _ g: UInt64, _ index: UInt64, _ mode: UInt64, _ nameMode: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ countAll: UInt64, _ skip: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_structure_indexed_begin_matching") private func indexedMatchingStructureQueryBegin(
    _ h: UInt64, _ g: UInt64, _ index: UInt64, _ mode: UInt64, _ nameMode: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_structure_indexed_begin_window_matching") private func indexedMatchingStructureWindowQueryBegin(
    _ h: UInt64, _ g: UInt64, _ index: UInt64, _ mode: UInt64, _ nameMode: UInt64,
    _ text: UnsafePointer<CChar>?, _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ caseSensitive: UInt64, _ countAll: UInt64, _ skip: UInt64,
    _ hits: UInt64, _ bytes: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_index_open_reader") private func indexedReader(_ h: UInt64, _ reader: UInt64,
    _ index: UInt64, _ file: UInt64, _ revision: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_atlas_close") private func indexedClose(_ h: UInt64) -> UInt8
@_silgen_name("fcb_free_string") private func indexedFree(_ p: UnsafeMutablePointer<CChar>?)

extension AtlasIndexedSearchTransport {
    static let native = Self(create: { indexedCreate() }, open: { h, root, flag in
        // Keep one metadata universe across scope edits. Source capture applies
        // the initial selected scope before its 4096-file/32 MiB limits.
        try polling(flag) { poll, context in root.withCString { indexedOpen(h, $0, UInt64(AtlasSearchPathScope.maximumVisibleFiles), poll, context) } }
    }, indexBegin: { h, g in try take(indexedBuildBegin(h, g, 4096, 32 * 1024 * 1024, 32 * 1024 * 1024, 2 * 1024 * 1024)) },
    indexStep: { h, g, flag in try polling(flag) { indexedBuildStep(h, g, $0, $1) } },
    queryBegin: { h, g, index, query in try query.withCString { try take(indexedQueryBegin(h, g, index, $0, 1000, 32 * 1024 * 1024)) } },
    queryStep: { h, g, flag in try polling(flag) { indexedQueryStep(h, g, $0, $1) } },
    page: { try take(indexedPage($0, $1, $2, $3)) }, sourceReader: { try take(indexedReader($0, $1, $2, $3, $4)) },
    close: { indexedClose($0) != 0 }, retirementFailed: {
        FileHandle.standardError.write(Data("ATLAS_INDEX_RETIREMENT_FAILED\n".utf8))
    }, scopedQueryBegin: { h, g, index, query, scope in
        try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try take(indexedScopedQueryBegin(h, g, index, text, extensions, filenames, 1000, 32 * 1024 * 1024))
            }
        }
    }, pathScopedQueryBegin: { h, g, index, query, scope, pathScope in
        try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedPathScopedQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, 1000, 32 * 1024 * 1024))
                }
            }
        }
    }, matchingQueryBegin: { h, g, index, query, scope, pathScope, caseSensitive in
        try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedMatchingQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, caseSensitive ? 1 : 0, 1000, 32 * 1024 * 1024))
                }
            }
        }
    }, scopedIndexBegin: { h, g, scope, pathScope in
        try scope.withCStrings { extensions, filenames in
            try pathScope.withCString { kind, path in
                try take(indexedScopedBuildBegin(h, g, 4096, 32 * 1024 * 1024, 32 * 1024 * 1024,
                    2 * 1024 * 1024, extensions, filenames, kind, path))
            }
        }
    }, expressionQueryBegin: { h, g, index, query, scope, pathScope, caseSensitive in
        try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedExpressionQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, caseSensitive ? 1 : 0, 1000, AtlasSearchExpression.scanLimit))
                }
            }
        }
    }, countedQueryBegin: { h, g, index, query, scope, pathScope, caseSensitive in
        try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedCountedQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, caseSensitive ? 1 : 0, 1000, 32 * 1024 * 1024))
                }
            }
        }
    }, countedExpressionQueryBegin: { h, g, index, query, scope, pathScope, caseSensitive in
        try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedCountedExpressionQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, caseSensitive ? 1 : 0, 1000, AtlasSearchExpression.scanLimit))
                }
            }
        }
    }, regexQueryBegin: { h, g, index, pattern, scope, pathScope, skip in
        guard AtlasSearchRegex.validPattern(pattern), skip <= 32 * 1024 * 1024 else {
            throw AtlasSearchError.invalidRequest
        }
        return try pattern.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedRegexQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, skip, AtlasSearchRegex.windowCapacity, 32 * 1024 * 1024,
                        AtlasSearchRegex.transitionLimit))
                }
            }
        }
    }, structureQueryBegin: { h, g, index, mode, nameMode, query, scope, pathScope in
        guard !mode.isTextual else { throw AtlasSearchError.invalidRequest }
        return try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedStructureQueryBegin(h, g, index, mode.code, mode.effectiveNameMode(nameMode).code,
                        text, extensions, filenames, kind, path, 1000, 32 * 1024 * 1024))
                }
            }
        }
    }, windowQueryBegin: { h, g, index, query, scope, pathScope, caseSensitive, expression, countAll, skip in
        guard skip <= 32 * 1024 * 1024 else { throw AtlasSearchError.invalidRequest }
        return try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedWindowQueryBegin(h, g, index, text, extensions, filenames,
                        kind, path, caseSensitive ? 1 : 0, expression ? 1 : 0, countAll ? 1 : 0,
                        skip, AtlasSearchResultWindow.capacity,
                        expression ? AtlasSearchExpression.scanLimit : 32 * 1024 * 1024))
                }
            }
        }
    }, structureWindowQueryBegin: { h, g, index, mode, nameMode, query, scope, pathScope, countAll, skip in
        guard !mode.isTextual, skip <= 32 * 1024 * 1024 else { throw AtlasSearchError.invalidRequest }
        return try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedStructureWindowQueryBegin(h, g, index, mode.code, mode.effectiveNameMode(nameMode).code,
                        text, extensions, filenames, kind, path, countAll ? 1 : 0, skip,
                        AtlasSearchResultWindow.capacity, 32 * 1024 * 1024))
                }
            }
        }
    }, matchingStructureQueryBegin: { h, g, index, mode, nameMode, query, scope, pathScope, caseSensitive in
        guard !mode.isTextual else { throw AtlasSearchError.invalidRequest }
        return try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedMatchingStructureQueryBegin(h, g, index, mode.code, mode.effectiveNameMode(nameMode).code,
                        text, extensions, filenames, kind, path, caseSensitive ? 1 : 0, 1000, 32 * 1024 * 1024))
                }
            }
        }
    }, matchingStructureWindowQueryBegin: { h, g, index, mode, nameMode, query, scope, pathScope, caseSensitive, countAll, skip in
        guard !mode.isTextual,
              skip <= 32 * 1024 * 1024 else { throw AtlasSearchError.invalidRequest }
        return try query.withCString { text in
            try scope.withCStrings { extensions, filenames in
                try pathScope.withCString { kind, path in
                    try take(indexedMatchingStructureWindowQueryBegin(h, g, index, mode.code, mode.effectiveNameMode(nameMode).code,
                        text, extensions, filenames, kind, path, caseSensitive ? 1 : 0, countAll ? 1 : 0, skip,
                        AtlasSearchResultWindow.capacity, 32 * 1024 * 1024))
                }
            }
        }
    }, openWithPolicy: { h, root, policy, flag in
        try polling(flag) { poll, context in
            root.withCString { indexedOpenWithPolicy(h, $0, UInt64(AtlasSearchPathScope.maximumVisibleFiles),
                policy.rawValue, poll, context) }
        }
    }, openDirectoryWithPolicy: { h, root, catalog, policy, flag in
        guard catalog.kind == .directory else { throw AtlasSearchError.invalidCatalogScope }
        return try polling(flag) { poll, context in
            root.withCString { rootPointer in
                catalog.directory.withUnsafeBufferPointer { directory in
                    indexedOpenDirectory(h, rootPointer, directory.baseAddress, UInt64(directory.count),
                        UInt64(AtlasSearchPathScope.maximumVisibleFiles), policy.rawValue, poll, context)
                }
            }
        }
    }, openFileWithPolicy: { h, root, catalog, policy, flag in
        guard catalog.kind == .file else { throw AtlasSearchError.invalidCatalogScope }
        return try polling(flag) { poll, context in
            root.withCString { rootPointer in
                catalog.file.withUnsafeBufferPointer { file in
                    indexedOpenFile(h, rootPointer, file.baseAddress, UInt64(file.count),
                        1, policy.rawValue, poll, context)
                }
            }
        }
    })

    private static func polling(_ flag: AtlasSearchCancellation,
        call: (IndexPoll, UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar>?) throws -> String? {
        if flag.isCanceled { throw AtlasSearchError.canceled }
        let poll: IndexPoll = { context in
            guard let context else { return 1 }
            return Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().isCanceled ? 1 : 0
        }
        return try withExtendedLifetime(flag) {
            let pointer = call(poll, Unmanaged.passUnretained(flag).toOpaque())
            // take owns the allocation even when cancellation races its return.
            let result = try take(pointer)
            if flag.isCanceled { throw AtlasSearchError.canceled }
            return result
        }
    }
    private static func take(_ pointer: UnsafeMutablePointer<CChar>?) throws -> String? {
        guard let pointer else { return nil }
        defer { indexedFree(pointer) }
        let count = strnlen(pointer, 8 * 1024 * 1024 + 1)
        guard count <= 8 * 1024 * 1024,
              let text = String(data: Data(bytes: pointer, count: count), encoding: .utf8) else {
            throw AtlasSearchError.invalidResponse
        }
        return text
    }
}

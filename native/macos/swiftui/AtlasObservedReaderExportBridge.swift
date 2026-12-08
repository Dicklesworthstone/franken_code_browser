import Foundation

private typealias ObservedExportPoll = @convention(c) (UnsafeMutableRawPointer?) -> Int32
@_silgen_name("fcb_observed_reader_export_range_cancelable")
private func observedExportRange(_ handle: UInt64, _ start: UInt64, _ end: UInt64,
    _ destination: UnsafePointer<CChar>?, _ poll: ObservedExportPoll?,
    _ context: UnsafeMutableRawPointer?) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_free_string") private func observedExportFree(_ pointer: UnsafeMutablePointer<CChar>?)

extension AtlasObservedReaderExportTransport {
    static let native = Self(domain: AtlasObservedReaderTransport.nativeDomain) { handle, request, cancellation in
        guard !cancellation.isCanceled else { throw AtlasObservedReaderExportError.notStarted }
        let poll: ObservedExportPoll = { context in
            guard let context else { return 1 }
            return Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().isCanceled ? 1 : 0
        }
        return try withExtendedLifetime(cancellation) {
            let pointer = request.destination.withCString {
                observedExportRange(handle, request.target.start, request.target.end, $0,
                    poll, Unmanaged.passUnretained(cancellation).toOpaque())
            }
            guard let pointer else { return nil }
            defer { observedExportFree(pointer) }
            let count = strnlen(pointer, AtlasObservedReaderExportReceipt.maximumResponseBytes + 1)
            guard count > 0, count <= AtlasObservedReaderExportReceipt.maximumResponseBytes,
                  let text = String(data: Data(bytes: pointer, count: count), encoding: .utf8) else {
                throw AtlasObservedReaderExportError.unverifiedOutcome
            }
            return text // No post-call cancellation filter after filesystem effects.
        }
    }
}

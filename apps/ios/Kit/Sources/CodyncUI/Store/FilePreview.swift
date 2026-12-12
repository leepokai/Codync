import CodyncKit
import Foundation
import Observation
import PDFKit

/// One opening of a shared file's preview: reads it whole into memory (size and SHA-256 checked, never written to
/// disk) and turns it into what the viewer shows.
@MainActor @Observable
final class FilePreview {
    enum Content {
        case pdf(PDFDocument)
        case text(String)
    }

    enum State {
        case loading(Int64)
        case ready(Content)
        /// The bytes arrived but can't be shown: damaged or locked PDF, text that isn't UTF-8.
        case unshowable
        case failed(String)
    }

    private(set) var state = State.loading(0)

    /// `read` hands over the whole checked file, reporting the bytes received so far; cancelled with the view's task.
    func load(_ kind: SharedFile.Preview,
              read: (_ progress: @escaping @Sendable (Int64) async -> Void) async throws -> Data) async {
        state = .loading(0)
        do {
            let data = try await read { [weak self] received in await self?.received(received) }
            try Task.checkCancellation()
            let content = Self.content(kind, data)
            state = content.map(State.ready) ?? .unshowable
            Analytics.shared.capture(.filePreviewOpened(kind, content == nil ? .content : nil))
        } catch {
            guard !Task.isCancelled else { return }
            state = .failed(error.localizedDescription)
            Analytics.shared.capture(.filePreviewOpened(kind, .load))
        }
    }

    private func received(_ bytes: Int64) {
        if case .loading = state { state = .loading(bytes) }
    }

    /// The file's own bytes decide, not its name.
    static func content(_ kind: SharedFile.Preview, _ data: Data) -> Content? {
        switch kind {
        case .pdf:
            guard data.starts(with: Data("%PDF-".utf8)), let document = PDFDocument(data: data),
                  !document.isLocked, document.pageCount > 0 else { return nil }
            return .pdf(document)
        case .text:
            return String(data: data, encoding: .utf8).map(Content.text)
        }
    }
}

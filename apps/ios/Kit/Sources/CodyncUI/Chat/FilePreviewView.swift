import CodyncKit
import PDFKit
import SwiftUI
import UIKit

/// A shared PDF or text file to read in the app.
struct FilePreviewing: Identifiable {
    let file: SharedFile
    let entryId: String
    let botId: String
    var id: String { "\(entryId)/\(file.id)" }
}

/// Opens a file in the viewer of the screen showing it (`filePreviewer`).
struct OpenFileAction: Sendable {
    let action: @MainActor @Sendable (FilePreviewing) -> Void

    @MainActor func callAsFunction(_ previewing: FilePreviewing) { action(previewing) }
}

extension EnvironmentValues {
    @Entry var openFile = OpenFileAction { _ in }
}

extension View {
    /// Shows the files opened inside this view (`openFile`) in one sheet the screen owns, like `imageViewer`.
    func filePreviewer(_ previewing: Binding<FilePreviewing?>) -> some View {
        environment(\.openFile, OpenFileAction { previewing.wrappedValue = $0 })
            .codyncSheet(item: previewing) { FilePreviewView(previewing: $0) }
    }
}

/// A shared file full size: a PDF's pages, or a text file's source. The header's button saves it, as on its card.
/// Closing the sheet cancels the transfer and drops the bytes.
struct FilePreviewView: View {
    let previewing: FilePreviewing
    @Environment(BotStore.self) private var model
    @State private var preview = FilePreview()
    @State private var attempt = 0

    private var file: SharedFile { previewing.file }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader { Text(verbatim: file.name) } trailing: {
                ViewerDownloadButton(file: file, entryId: previewing.entryId, botId: previewing.botId)
            }
            ViewerDownloadStatus(file: file)
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Palette.background)
        .task(id: attempt) { await load() }
        // A download of this chat that finishes while the file is open shares from here.
        .fileExportSheet(model, botId: previewing.botId)
    }

    @ViewBuilder private var content: some View {
        switch preview.state {
        case .loading(let received):
            VStack(spacing: Space.s12) {
                Spinner(size: 20)
                Text(FileDownloadCard.detail(.downloading(received), size: file.size))
                    .font(.caption).foregroundStyle(Palette.secondary)
            }
        case .ready(.pdf(let document)):
            PDFPages(document: document).ignoresSafeArea(edges: .bottom)
        case .ready(.text(let text)):
            SourceText(text: text).ignoresSafeArea(edges: .bottom)
        case .unshowable:
            // `toggle` cancels a download that is running, as the header's button does.
            notice("Can't preview this file here", detail: nil,
                   action: FileDownloadCard.action(model.fileDownloads.states[file.id])) {
                Motion.animate {
                    model.fileDownloads.toggle(client: model.client, entryId: previewing.entryId, botId: previewing.botId,
                                               file: file)
                }
            }
        case .failed(let message):
            notice("Couldn't open the file", detail: message, action: "Retry") { attempt += 1 }
        }
    }

    private func notice(_ title: String, detail: String?, action: String, perform: @escaping () -> Void) -> some View {
        VStack(spacing: Space.s8) {
            Text(L10n.tr(title)).font(.headline).foregroundStyle(Palette.text)
            if let detail {
                Text(L10n.tr(detail)).font(.subheadline).foregroundStyle(Palette.secondary).textSelection(.enabled)
            }
            Button(L10n.tr(action), action: perform).buttonStyle(SecondaryButtonStyle()).padding(.top, Space.s8)
        }
        .multilineTextAlignment(.center)
        .padding(Space.s24)
    }

    private func load() async {
        guard let kind = file.preview else { return }
        let client = model.client, entryId = previewing.entryId, file = file
        await preview.load(kind) { progress in
            guard let client else { throw PreviewOffline() }
            return try await FileDownload().data(client: client, entryId: entryId, file: file, progress: progress)
        }
    }
}

private struct PreviewOffline: LocalizedError {
    var errorDescription: String? { "Connect to this computer to preview the file." }
}

/// PDFKit's own reader: scrolls, pinches and selects. Its links open nothing: the file isn't trusted.
private struct PDFPages: UIViewRepresentable {
    let document: PDFDocument

    func makeCoordinator() -> Links { Links() }

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.backgroundColor = .clear
        view.delegate = context.coordinator
        view.document = document
        view.autoScales = true
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {}

    final class Links: NSObject, PDFViewDelegate {
        /// Implementing it replaces PDFKit's own opening of the link.
        func pdfViewWillClick(onLink sender: PDFView, with url: URL) {}
    }
}

/// A file's source, never rendered: a text view lays out only what is on screen, so a 1 MiB file stays smooth.
private struct SourceText: UIViewRepresentable {
    let text: String

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.backgroundColor = .clear
        view.textColor = UIColor(Palette.text)
        view.font = UIFontMetrics(forTextStyle: .footnote)
            // design-value-ok: `.footnote` in monospace, which UIKit has no text style for
            .scaledFont(for: .monospacedSystemFont(ofSize: 13, weight: .regular))
        view.adjustsFontForContentSizeCategory = true
        // The text container keeps some room of its own at each end of a line.
        let side = Space.s16 - view.textContainer.lineFragmentPadding
        view.textContainerInset = UIEdgeInsets(top: Space.s12, left: side, bottom: Space.s12, right: side)
        view.text = text
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {}
}

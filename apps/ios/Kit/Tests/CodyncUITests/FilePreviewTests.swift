import CodyncKit
import Foundation
import PDFKit
import Testing
@testable import CodyncUI

private func shared(_ name: String, preview: SharedFile.Preview?, playsInChat: Bool = false) -> SharedFile {
    SharedFile(id: "f", name: name, size: 9, sha256: String(repeating: "0", count: 64),
               playsInChat: playsInChat, preview: preview)
}

@Test @MainActor func previewableFileLeadsWithPreviewAndOthersAsBefore() {
    #expect(FileDownloadCard.lead(shared("a.pdf", preview: .pdf)) == .preview)
    #expect(FileDownloadCard.lead(shared("a.md", preview: .text)) == .preview)
    #expect(FileDownloadCard.lead(shared("a.zip", preview: nil)) == .download)
    #expect(FileDownloadCard.lead(shared("a.png", preview: nil)) == .view)
    #expect(FileDownloadCard.lead(shared("a.m4a", preview: nil, playsInChat: true)) == .play)
}

@Test @MainActor func previewShowsOnlyContentThatMatchesItsKind() {
    #expect(FilePreview.content(.text, Data("<script>".utf8)) != nil)
    #expect(FilePreview.content(.text, Data([0xFF, 0xFE, 0x00])) == nil)
    #expect(FilePreview.content(.pdf, Data("not a pdf".utf8)) == nil)
    #expect(FilePreview.content(.pdf, Data("%PDF-1.4 cut off".utf8)) == nil)
}

@Test @MainActor func previewLoadsAndReportsAFailedTransfer() async {
    let preview = FilePreview()
    await preview.load(.text) { progress in
        await progress(2)
        return Data("hi".utf8)
    }
    guard case .ready(.text("hi")) = preview.state else {
        Issue.record("the text should be ready")
        return
    }
    await preview.load(.text) { _ in throw FileDownloadError.integrity }
    guard case .failed = preview.state else {
        Issue.record("a broken transfer should fail")
        return
    }
}

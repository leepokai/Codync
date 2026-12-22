import Foundation
import Testing
import UIKit
@testable import CodyncUI

/// A 1×1 GIF, the kind a bot shares.
private let gif = Data(base64Encoded: "R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==")!

private func written(_ data: Data, name: String) throws -> URL {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let url = directory.appendingPathComponent(name)
    try data.write(to: url)
    return url
}

@MainActor @Test func downloadedPictureOffersSaveImageWithItsOwnBytes() throws {
    let url = try written(gif, name: "dance.gif")
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let items = FileExportItems.items(url)
    let controller = UIActivityViewController(activityItems: [], applicationActivities: nil)
    // One item: two would make the sheet offer "Save 2 Images" and save the picture twice.
    #expect(items.count == 1)
    let picture = try #require(items.first as? ExportPicture)
    // An image placeholder is what makes iOS list Save Image; Photos gets the GIF's own bytes, so it stays animated.
    #expect(picture.activityViewControllerPlaceholderItem(controller) is UIImage)
    #expect(picture.activityViewController(controller, itemForActivityType: .saveToCameraRoll) as? Data == gif)
    // Every other destination gets the file.
    #expect(picture.activityViewController(controller, itemForActivityType: .airDrop) as? URL == url)
    #expect(picture.activityViewController(controller, itemForActivityType: nil) as? URL == url)
    // The sheet's header names the file and shows the picture.
    let header = try #require(picture.activityViewControllerLinkMetadata(controller))
    #expect(header.title == "dance.gif")
    #expect(header.imageProvider != nil)
}

@MainActor @Test func downloadedDocumentIsSharedAsItsFile() throws {
    let url = try written(Data("notes".utf8), name: "notes.txt")
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let items = FileExportItems.items(url)
    #expect(items.count == 1)
    #expect(items.first as? URL == url)
}

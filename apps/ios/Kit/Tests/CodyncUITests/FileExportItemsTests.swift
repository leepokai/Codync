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
    let file = try #require(items.first as? ExportFile)
    let photo = try #require(items.last as? ExportPhoto)
    // An image item is what makes iOS list Save Image; Photos gets the GIF's own bytes, so it stays animated.
    #expect(photo.activityViewControllerPlaceholderItem(controller) is UIImage)
    #expect(photo.activityViewController(controller, itemForActivityType: .saveToCameraRoll) as? Data == gif)
    #expect(file.activityViewController(controller, itemForActivityType: .saveToCameraRoll) == nil)
    // Every other destination gets the file, once.
    #expect(file.activityViewController(controller, itemForActivityType: .airDrop) as? URL == url)
    #expect(photo.activityViewController(controller, itemForActivityType: .airDrop) == nil)
}

@MainActor @Test func downloadedDocumentIsSharedAsItsFile() throws {
    let url = try written(Data("notes".utf8), name: "notes.txt")
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let items = FileExportItems.items(url)
    #expect(items.count == 1)
    #expect(items.first as? URL == url)
}

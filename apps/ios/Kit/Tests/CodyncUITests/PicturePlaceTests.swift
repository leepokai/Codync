import Foundation
import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

private func png(width: CGFloat, height: CGFloat) -> Data {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    return UIGraphicsImageRenderer(size: CGSize(width: width, height: height), format: format).pngData { drawing in
        UIColor.systemTeal.setFill()
        drawing.fill(CGRect(x: 0, y: 0, width: width, height: height))
    }
}

/// How large a chat's row draws `file`, before and once its picture is there.
@MainActor private func rowSizes(of file: CodyncKit.Attachment, holding bytes: Data) async throws -> (before: CGSize, after: CGSize) {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let cached = try #require(BotStore.attachmentCache(file.id))
    try FileManager.default.createDirectory(at: cached.deletingLastPathComponent(), withIntermediateDirectories: true)
    try bytes.write(to: cached)
    defer { try? FileManager.default.removeItem(at: cached) }
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in FakeRemote(.connecting) }
    let source = ImageSource.sent(file, botId: "b1")
    let host = UIHostingController(rootView: AttachmentImage(source, maxPixels: ChatPictures.rowPixels)
        .frame(maxWidth: 220, maxHeight: 280).environment(store))
    // The window's safe area is no part of the row.
    host.safeAreaRegions = []
    let room = CGSize(width: 361, height: CGFloat.greatestFiniteMagnitude)
    let before = host.sizeThatFits(in: room)
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 393, height: 700))
    window.rootViewController = host
    window.isHidden = false
    host.view.layoutIfNeeded()
    #expect(await until { ChatPictures.shared.image(of: source) != nil })
    host.view.layoutIfNeeded()
    return (before, host.sizeThatFits(in: room))
}

@MainActor @Test func aPictureKeepsItsRowsHeightAsItLoads() async throws {
    // The message says the size: a picture this phone never showed.
    let said = CodyncKit.Attachment(id: UUID().uuidString, name: "chart.png", size: 1, width: 1206, height: 2622)
    let sizes = try await rowSizes(of: said, holding: png(width: 1206, height: 2622))
    #expect(abs(sizes.before.height - 280) < 1)
    #expect(sizes.before == sizes.after)

    // An older computer says none, but the file is on this phone.
    let known = CodyncKit.Attachment(id: UUID().uuidString, name: "wide.png", size: 1)
    let wide = try await rowSizes(of: known, holding: png(width: 1600, height: 900))
    #expect(abs(wide.before.height - 220 * 900 / 1600) < 1)
    #expect(wide.before == wide.after)
}

@MainActor @Test func aPictureFetchedOutsideTheChatHasItsPlaceThere() throws {
    let id = UUID().uuidString
    let source = ImageSource.sent(CodyncKit.Attachment(id: id, name: "chart.png", size: 1), botId: "b1")
    #expect(ChatPictures.shared.size(of: source) == nil)
    let cached = try #require(BotStore.attachmentCache(id))
    try FileManager.default.createDirectory(at: cached.deletingLastPathComponent(), withIntermediateDirectories: true)
    try png(width: 1600, height: 900).write(to: cached)
    defer { try? FileManager.default.removeItem(at: cached) }
    // The Library showed it.
    ChatPictures.shared.fetched(source)
    #expect(ChatPictures.shared.size(of: source) == CGSize(width: 1600, height: 900))
}

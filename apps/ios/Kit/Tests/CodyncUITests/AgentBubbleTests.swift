import SwiftUI
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A bot's reply keeps its bubble, light and dark, a long one folded inside it too.
@MainActor @Test(arguments: [ColorScheme.light, .dark], [false, true])
func aReplySitsInItsBubble(scheme: ColorScheme, foldable: Bool) throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in FakeRemote(.connecting) }
    defer { store.retire() }
    var data = EntryData(text: "Checked the connection. The saved route works.")
    data.final = true
    data.foldable = foldable
    let entry = Entry(id: "e", seq: 1, botId: "b", rev: 1, kind: "agent", turn: 1, data: data, createdAt: 0, updatedAt: 0)
    let renderer = ImageRenderer(content: AgentBubble(entry: entry).frame(width: 390).environment(store).environment(\.colorScheme, scheme))
    let image = try #require(renderer.cgImage)

    // Between the bubble's edge and its words, halfway down.
    let fill = UIColor(Palette.bubbleAgent).resolvedColor(with: UITraitCollection(userInterfaceStyle: UIUserInterfaceStyle(scheme)))
    #expect(try color(of: image, x: 5, y: image.height / 2) == fill.cgColor.components?.map { UInt8(($0 * 255).rounded()) })
}

/// The pixel at (`x`, `y`) of `image`, as 8-bit sRGB.
private func color(of image: CGImage, x: Int, y: Int) throws -> [UInt8] {
    var pixel = [UInt8](repeating: 0, count: 4)
    let context = try #require(CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                         space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(image, in: CGRect(x: -x, y: y - image.height + 1, width: image.width, height: image.height))
    return pixel
}

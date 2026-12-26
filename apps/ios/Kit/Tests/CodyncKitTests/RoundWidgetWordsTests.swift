import CoreGraphics
import SwiftUI
import Testing
@testable import CodyncKit

/// iOS cuts a round Lock Screen widget to its circle (68, 72 or 76 points wide), so its words stay inside that in every language.
@MainActor @Test(arguments: AppLanguage.allCases.map(\.rawValue), [68, 72, 76])
func roundWidgetKeepsItsWordsInsideTheCircle(language: String, side: Int) throws {
    let preference = try #require(AppLanguage(rawValue: language))
    for word in ["Needs you", "Need you", "Working", "Bots", "Usage"] {
        let said = L10n.tr(word, preference: preference, systemIsChinese: false)
        let renderer = ImageRenderer(content: RoundWidgetCount(figure: "8", word: said)
            .frame(width: CGFloat(side), height: CGFloat(side)).foregroundStyle(Color.white))
        renderer.scale = 2
        #expect(try inkOutsideCircle(#require(renderer.cgImage)) == 0, "\(said) is cut off at \(side) points")
    }
}

/// How many drawn pixels of a square picture lie outside the circle in it.
private func inkOutsideCircle(_ image: CGImage) throws -> Int {
    let side = image.width
    var pixels = [UInt8](repeating: 0, count: side * side)
    try pixels.withUnsafeMutableBytes { bytes in
        let context = try #require(CGContext(data: bytes.baseAddress, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side,
                                             space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
    }
    let radius = Double(side) / 2
    return pixels.indices.count(where: { index in
        let (x, y) = (Double(index % side) + 0.5 - radius, Double(index / side) + 0.5 - radius)
        return pixels[index] > 60 && x * x + y * y > radius * radius
    })
}

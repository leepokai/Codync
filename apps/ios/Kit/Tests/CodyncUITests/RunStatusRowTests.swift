import SwiftUI
import Testing
@testable import CodyncUI

/// The Switch back row over a model panel's list is as wide as the model rows (8 points from each side) and keeps a gap
/// under it, so its fill never touches the one on the model in use (#1177).
@MainActor @Test func theSwitchBackRowIsAsWideAsTheModelRowsAndStaysClearOfThem() throws {
    let row = RunStatusRow(text: "Kimi Code · Signed out", back: {})
    let image = try #require(ImageRenderer(content: row.frame(width: 390)).cgImage)
    func drawn(x: Int, y: Int) throws -> Bool { try color(of: image, x: x, y: y)[3] > 0 }

    let middle = image.height / 2
    #expect(try !drawn(x: 6, y: middle))
    #expect(try drawn(x: 10, y: middle))
    #expect(try drawn(x: 379, y: middle))
    #expect(try !drawn(x: 383, y: middle))
    // The gap over the list, and the row right above it.
    #expect(try !drawn(x: 195, y: image.height - 4))
    #expect(try drawn(x: 195, y: image.height - 12))
}

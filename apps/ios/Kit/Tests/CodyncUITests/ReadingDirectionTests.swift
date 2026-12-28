import SwiftUI
import Testing
@testable import CodyncUI

/// The Android test (`ReadingDirectionTest`) has the same cases.
@Test(arguments: [
    ("Hello, world", LayoutDirection.leftToRight),
    ("مرحبا Codync", .rightToLeft),
    ("שלום", .rightToLeft),
    ("Codync مرحبا", .leftToRight),
    ("**1.** مرحبا", .rightToLeft),
    ("`npm test` يشغّل الاختبارات", .rightToLeft),
    ("``npm test`` مرحبا", .rightToLeft),
    ("``a ` b`` مرحبا", .rightToLeft),
    ("\\`مرحبا\\` Codync", .rightToLeft),
    ("` مرحبا", .rightToLeft),
    ("` Codync مرحبا", .leftToRight),
    ("```\nnpm test\n```\nمرحبا", .rightToLeft),
    ("你好", .leftToRight),
    ("2026 🎉", .leftToRight),
    ("", .leftToRight),
])
func aTextReadsTheWayItsFirstLetterDoes(text: String, direction: LayoutDirection) {
    #expect(ReadingDirection.of(text) == direction)
}

@Test func eachBlockOfAReplyReadsItsOwnWay() {
    let blocks = MarkdownBlocks.parse("مرحبا\n\n- قائمة\n\nIn English\n\n```\nمرحبا\n```\n\n| اسم | Size |\n|---|---|\n| a | 1 |")
    #expect(blocks.map(\.direction) == [.rightToLeft, .rightToLeft, .leftToRight, .leftToRight, .rightToLeft])
}

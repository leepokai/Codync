import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// What the measuring of the screens' texts calls cut (docs/guides/ui-screenshots.md#text-that-fits).
@MainActor struct TextRulerTests {
    /// Scrolling brings the rest of it into view, whether or not the row clips what runs out of it.
    @Test(arguments: [false, true]) func aRowThatScrollsCutsNothing(unclipped: Bool) async {
        #expect(await problems(with: ScrollView(.horizontal) { longText }.scrollClipDisabled(unclipped)).isEmpty)
    }

    @Test func aTextWiderThanABoxThatDoesNotScrollIsCut() async {
        #expect(await problems(with: longText.frame(width: 200, alignment: .leading).clipped()).contains { $0.contains("is cut off by") })
    }

    private var longText: some View { Text(verbatim: "One line of words, far too long for a phone to show at once").fixedSize() }

    /// What is wrong with the texts of `view` on a phone 320 points wide, once it is drawn.
    private func problems(with view: some View) async -> [String] {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 568))
        window.rootViewController = UIHostingController(rootView: view)
        window.isHidden = false
        defer { window.isHidden = true }
        var found: [String] = []
        #expect(await until {
            found = TextRuler([window], text: .large).problems
            return !found.contains { $0.hasPrefix("no text was found") }
        })
        return found
    }
}

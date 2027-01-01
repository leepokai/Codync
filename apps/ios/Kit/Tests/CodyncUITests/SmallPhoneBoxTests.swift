import SwiftUI
import Testing
import UIKit
@testable import CodyncUI

/// What a message box does with the little room a small phone's keyboard leaves it (docs/guides/composer.md#on-a-small-phone).
@MainActor struct SmallPhoneBoxTests {
    private let eightLines = (1...8).map { "Line \($0) of what it should do" }.joined(separator: "\n")

    @Test func theLineBeingTypedStaysInViewAsAListOpensOverIt() async throws {
        let box = try await ShownBox(bot: "idle", screen: CGSize(width: 375, height: 330))
        await box.becomesRoom(of: ["Scout", "Pacer", "Reviewer"])
        box.draft = eightLines
        box.showChat()
        let field = try #require(await box.field())
        field.becomeFirstResponder()
        field.selectedRange = NSRange(location: eightLines.utf16.count, length: 0)
        let whole = field.bounds.height

        field.insertText(" @")
        #expect(await until { field.bounds.height < whole - 24 }, "the list takes more than a line's room")
        let buttons = { box.buttons.map(\.minY).min() ?? 0 }
        #expect(await until { field.caretLine.map { $0.maxY <= buttons() } == true }, "the line lies over the buttons")
    }

    /// With the largest text a line and the buttons take more than half of the room.
    @Test func waitingMessagesLeaveTheBoxItsLineAndItsButtons() async throws {
        func endOfButtons(waiting: Int) async throws -> CGFloat {
            let box = try await ShownBox(bot: "working", screen: CGSize(width: 375, height: 250))
            box.draft = eightLines
            box.showChat(waiting: waiting, text: .accessibility5)
            _ = try #require(await box.field())
            return try #require(box.buttons.map(\.maxY).max())
        }
        let alone = try await endOfButtons(waiting: 0), under = try await endOfButtons(waiting: 7)
        #expect(abs(under - alone) < 1, "the buttons are no nearer to the keyboard")
    }
}

private extension UITextView {
    /// Where the line being typed lies on the screen.
    var caretLine: CGRect? { selectedTextRange.map { convert(caretRect(for: $0.end), to: nil) } }
}

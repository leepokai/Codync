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
        await box.settles()
        let whole = field.bounds.height

        field.insertText(" @")
        #expect(await until { field.bounds.height < whole - 24 }, "the list takes more than a line's room")
        await box.settles()
        let line = try #require(field.caretLine), buttons = try #require(box.buttons.map(\.minY).min())
        #expect(line.maxY <= buttons, "the line went under the end of the field")
    }

    /// With the largest text a line and the buttons take more than half of the room.
    @Test func waitingMessagesLeaveTheBoxItsLineAndItsButtons() async throws {
        let room = CGSize(width: 375, height: 230)
        let box = try await ShownBox(bot: "working", screen: room)
        box.draft = eightLines
        box.showChat(waiting: 7, text: .accessibility5)
        _ = try #require(await box.field())
        await box.settles()
        let end = try #require(box.buttons.map(\.maxY).max())
        #expect(end < room.height, "the buttons go on under the keyboard")
    }

    @Test func aBoxThatGrowsShowsAllItsLines() async throws {
        let box = try await ShownBox(bot: "idle")
        box.showChat()
        let field = try #require(await box.field())
        field.becomeFirstResponder()
        let line = field.bounds.height

        field.insertText("One\nTwo\nThree")
        #expect(await until { field.bounds.height > line + 40 }, "the box has three lines")
        #expect(await until { field.contentOffset.y == 0 }, "the first line is scrolled away")
    }
}

private extension UITextView {
    /// Where the line being typed lies on the screen.
    var caretLine: CGRect? { selectedTextRange.map { convert(caretRect(for: $0.end), to: nil) } }
}

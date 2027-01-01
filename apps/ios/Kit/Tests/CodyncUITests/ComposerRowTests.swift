import CoreGraphics
import Testing
@testable import CodyncUI

/// The row under a message box's text: the microphone with its engine menu, and the one button that stops, calls and sends.
@MainActor struct ComposerRowTests {
    /// A finger on its way to the menu lands on the button beside it if that grows as the reply ends, and starts a call.
    @Test func theDictationKeysStayWhicheverButtonEndsTheRow() async throws {
        let box = try await ShownBox(bot: "working")
        box.showChat()
        let keys = try #require(await box.row(endingIn: .circle)).keys
        func stay(beside button: Row.Button, _ state: Comment) async {
            let row = await box.row(endingIn: button)
            #expect(row?.keys == keys, state)
        }

        await box.bot(is: "idle")
        await stay(beside: .call, "Call, once the reply ended")
        box.draft = "And the tests"
        await stay(beside: .circle, "Send")
        box.draft = ""
        await stay(beside: .call, "Call, the box empty again")
        box.showChat(inCall: true)
        await stay(beside: .circle, "Send, as none can start while a call is on")
    }

    /// The box over an artifact never calls: its Send lies as near the menu as the chat's Call does.
    @Test func aBoxThatNeverCallsKeepsNoRoomForTheCallButton() async throws {
        let box = try await ShownBox(bot: "idle")
        box.showChat()
        let chat = try #require(await box.row(endingIn: .call))
        box.showArtifact(draft: "Add a chart")
        let artifact = try #require(await box.row(endingIn: .circle))
        #expect(artifact.gap == chat.gap)
    }
}

/// A row as it is drawn, in points from the screen's left: the microphone's shape with its menu, and the button's.
private struct Row {
    /// How wide the button is: a circle, or the longer shape that calls.
    enum Button: CGFloat {
        case circle = 34, call = 46
    }

    let keys, button: ClosedRange<CGFloat>

    var gap: CGFloat { button.lowerBound - keys.upperBound }
    var buttonWidth: CGFloat { (button.upperBound - button.lowerBound).rounded() }
}

private extension ShownBox {
    /// The row once `button` ends it, or nil when that never comes.
    func row(endingIn button: Row.Button) async -> Row? {
        await until { self.row?.buttonWidth == button.rawValue } ? row : nil
    }

    private var row: Row? {
        // The + is a circle of the same size, at the row's other end.
        let shapes = buttons.map { $0.minX...$0.maxX }.sorted { $0.lowerBound < $1.lowerBound }.suffix(2)
        return shapes.count == 2 ? Row(keys: shapes.first!, button: shapes.last!) : nil
    }
}

import CoreGraphics
import Testing
@testable import CodyncUI

/// A message box's words and its row: the microphone with its engine menu, and the one button that stops, calls and sends.
@MainActor struct ComposerRowTests {
    @Test func theWordsShareTheButtonsRowUntilTheBoxIsWrittenIn() async throws {
        let box = try await ShownBox(bot: "idle")
        box.showChat()
        let rest = try #require(await box.row(endingIn: .call))
        let low = box.height
        #expect(try #require(box.words).upperBound <= rest.keys.lowerBound, "beside the microphone")

        box.takesKeyboard(true)
        #expect(await until { box.height == low + 38 }, "tapped, it has a row more")
        let written = try #require(await box.row(endingIn: .call))
        #expect(await until { (box.words?.upperBound ?? 0) > written.keys.lowerBound }, "over the microphone")
        #expect(written.keys.upperBound == rest.keys.upperBound, "which hasn't moved")

        box.takesKeyboard(false)
        #expect(await until { box.height == low }, "left with nothing in it")
        box.draft = "And the tests\nof the other two\nand the third"
        #expect(await until { box.typed == box.draft })
        await box.settles()
        #expect(box.height == low, "its words wait on one line")
        box.takesKeyboard(true)
        #expect(await until { box.height > low + 60 }, "whole again")
    }

    /// The model panel takes the keyboard, and a box that folded behind it would jump twice.
    @Test func whatIsOpenedFromTheBoxLeavesItAsItIs() async throws {
        let box = try await ShownBox(bot: "idle")
        let opening = BoxOpening()
        box.showNewThread(opening: opening)
        #expect(await until { box.words != nil })
        #expect(!opening.showsChoices, "at rest")
        box.takesKeyboard(true)
        #expect(await until { opening.isOpen && opening.showsChoices }, "written in")

        box.showNewThread(opening: opening, panel: true)
        #expect(await until { opening.isHeld })
        box.takesKeyboard(false)
        await box.settles()
        #expect(opening.isOpen && opening.showsChoices, "behind the panel")

        box.showNewThread(opening: opening)
        #expect(await until { !opening.isHeld && box.writes }, "on with the writing")
        #expect(opening.isOpen)
    }

    /// Nobody sends without seeing the folder and the model.
    @Test func aNewThreadsChoicesStayWithItsUnsentWords() async throws {
        let box = try await ShownBox(bot: "idle")
        let opening = BoxOpening()
        box.showNewThread(opening: opening)
        #expect(await until { box.words != nil })
        box.draft = "And the tests"
        #expect(await until { opening.showsChoices })
        #expect(!opening.isOpen)
        box.draft = ""
        #expect(await until { !opening.showsChoices })
    }

    @Test func aNewThreadsBoxOpensAsAChatsDoes() async throws {
        let box = try await ShownBox(bot: "idle")
        box.showNewThread()
        #expect(await until { box.words != nil })
        await box.settles()
        let low = box.height
        box.takesKeyboard(true)
        #expect(await until { box.height == low + 38 }, "its model has a row")
        box.draft = "And the tests"
        #expect(await until { box.typed == "And the tests" })
        box.takesKeyboard(false)
        #expect(await until { box.height == low }, "its words wait on one line")
    }

    /// A finger on its way to the menu lands on the button beside it if that grows as the reply ends, and starts a call.
    @Test func theDictationKeysStayWhicheverButtonEndsTheRow() async throws {
        let box = try await ShownBox(bot: "working")
        box.showChat()
        let alone = try #require(await box.row(endingIn: .circle)).keys
        box.takesKeyboard(true)
        #expect(await until { (box.row?.keys.lowerBound ?? alone.lowerBound) < alone.lowerBound }, "the menu beside the microphone")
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
private struct Row: Equatable {
    /// How wide the button is: a circle, or the longer shape that calls.
    enum Button: CGFloat {
        case circle = 34, call = 46
    }

    let keys, button: ClosedRange<CGFloat>

    var gap: CGFloat { button.lowerBound - keys.upperBound }
    var buttonWidth: CGFloat { (button.upperBound - button.lowerBound).rounded() }
}

private extension ShownBox {
    /// The row once `button` ends it and it holds still, or nil when that never comes.
    func row(endingIn button: Row.Button) async -> Row? {
        var seen: Row?
        var alike = 0
        return await until {
            let row = self.row
            // Some frames alike: a box that changes shape takes its row along.
            alike = row == seen ? alike + 1 : 0
            seen = row
            return row?.buttonWidth == button.rawValue && alike == 5
        } ? seen : nil
    }

    /// The row as it is drawn now.
    var row: Row? {
        // The + is a circle of the same size, at the row's other end.
        let shapes = buttons.map { $0.minX...$0.maxX }.sorted { $0.lowerBound < $1.lowerBound }.suffix(2)
        return shapes.count == 2 ? Row(keys: shapes.first!, button: shapes.last!) : nil
    }
}

import Testing
@testable import CodyncUI

@Test func dialogAnswersShareOneRowWhileTheyFit() {
    // Cancel and a short answer in the 284 of a phone card: equal halves.
    #expect(DialogButtons.row([83, 110], width: 284, spacing: 8) == [138, 138])
    // "Delete group chat" is wider than half but fits beside Cancel: each its own width plus half of what's left.
    #expect(DialogButtons.row([83, 165], width: 284, spacing: 8) == [97, 179])
    // "Delete bot and its conversation" doesn't fit beside Cancel: they stack.
    #expect(DialogButtons.row([83, 260], width: 284, spacing: 8) == nil)
    #expect(DialogButtons.row([], width: 284, spacing: 8) == nil)
}

@Test func stackedDialogAnswersPutCancelLast() {
    #expect(DialogButtons.stackOrder(2, cancelFirst: true) == [1, 0])
    #expect(DialogButtons.stackOrder(3, cancelFirst: true) == [1, 2, 0])
    #expect(DialogButtons.stackOrder(2, cancelFirst: false) == [0, 1])
    #expect(DialogButtons.stackOrder(1, cancelFirst: true) == [0])
}

@Test func aDialogsActionIsTheSameButtonEachTimeItIsBuilt() {
    // The screen behind renders again while a finger is on Save, which reads by then: a button that isn't the same one
    // would take its place, and the tap would be lost.
    #expect(DialogAction("Save", enabled: false) {}.id == DialogAction("Save") {}.id)
    #expect(DialogAction("Rewind") {}.id != DialogAction("Rewind with folder") {}.id)
    // The tasks that may give way: a title with a clock in it, and two of one name.
    #expect(DialogAction("Fix it · 0:01", id: "a") {}.id == DialogAction("Fix it · 0:02", id: "a") {}.id)
    #expect(DialogAction("Fix it · 0:01", id: "a") {}.id != DialogAction("Fix it · 0:01", id: "b") {}.id)
}

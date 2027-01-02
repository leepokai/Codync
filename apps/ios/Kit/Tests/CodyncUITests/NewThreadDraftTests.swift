import Foundation
import Testing
@testable import CodyncUI

private let box = "thread/new"

@MainActor private func withTwoComputers(_ body: (_ laptop: BotStore, _ mini: BotStore) -> Void) {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let laptop = BotStore(computer: randomComputer("Laptop"), storage: storage) { _ in FakeRemote(.connecting) }
    let mini = BotStore(computer: randomComputer("Mini"), storage: storage) { _ in FakeRemote(.connecting) }
    defer { laptop.retire(); mini.retire() }
    body(laptop, mini)
}

@MainActor @Test func aNewThreadsWordsGoAlongToAnotherComputerAndItsOwnWait() {
    withTwoComputers { laptop, mini in
        mini.setComposerDraft("Update the notes", for: box)
        laptop.moveComposerDraft(box, to: mini)
        #expect(mini.composerDraft(for: box) == "Update the notes", "no words to take along")
        laptop.setComposerDraft("Fix the tests", for: box)
        laptop.moveComposerDraft(box, to: mini)
        #expect(mini.composerDraft(for: box) == "Fix the tests" && laptop.composerDraft(for: box) == "Update the notes")
        mini.moveComposerDraft(box, to: laptop)
        #expect(mini.composerDraft(for: box) == "Update the notes" && laptop.composerDraft(for: box) == "Fix the tests")
    }
}

@MainActor @Test func aSentNewThreadEmptiesItsBoxButKeepsOtherWordsPutThereMeanwhile() {
    withTwoComputers { laptop, mini in
        laptop.setComposerDraft("Fix the tests", for: box)
        laptop.clearComposerDraft(box, sent: "Fix the tests")
        #expect(laptop.composerDraft(for: box).isEmpty)
        // The page went on to the other computer before the answer came: that one's own words wait in this box.
        laptop.setComposerDraft("Fix the tests", for: box)
        mini.setComposerDraft("Update the notes", for: box)
        laptop.moveComposerDraft(box, to: mini)
        laptop.clearComposerDraft(box, sent: "Fix the tests")
        #expect(laptop.composerDraft(for: box) == "Update the notes")
    }
}

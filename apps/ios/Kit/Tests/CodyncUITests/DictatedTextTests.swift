import Testing
@testable import CodyncUI

/// What becomes of the box when the user changes it between two sets of words: `typed` is the box as they leave it after
/// "Fix it" and the words "in the", `next` how the words "in the parser" find it, `discarded` what the bar's X leaves.
/// Android's `DictatedTextTest` and the desktop's `dictated-text.test.ts` hold the same cases.
@Test(arguments: [
    (typed: "Fix it in the", next: "Fix it in the parser", discarded: "Fix it"),
    // After the words, before them, and into the draft.
    (typed: "Fix it in the today", next: "Fix it in the parser today", discarded: "Fix it today"),
    (typed: "Please Fix it in the", next: "Please Fix it in the parser", discarded: "Please Fix it"),
    (typed: "Fix this in the", next: "Fix this in the parser", discarded: "Fix this"),
    // Into the words: it goes after them, where the next ones don't write over it.
    (typed: "Fix it in X the", next: "Fix it in the parserX ", discarded: "Fix it X "),
    // On both sides of them at once, also when the user's own text holds the same words.
    (typed: "Please Fix it in the today", next: "Please Fix it in the parser today", discarded: "Please Fix it today"),
    (typed: "Fix this in the today", next: "Fix this in the parser today", discarded: "Fix this today"),
    (typed: "See in the log: Fix it in the today", next: "See in the log: Fix it in the parser today", discarded: "See in the log: Fix it today"),
    // Out of the draft, where what is left looks like the words' start.
    (typed: "Fix in the", next: "Fix in the parser", discarded: "Fix"),
    // All of it gone, or replaced (a queued message brought back).
    (typed: "", next: "in the parser", discarded: ""),
    (typed: "Never mind", next: "Never mind in the parser", discarded: "Never mind"),
    (typed: "What in the world", next: "What in the world in the parser", discarded: "What in the world"),
]) func theUsersOwnTextStays(typed: String, next: String, discarded: String) {
    var text = DictatedText(after: "Fix it")
    #expect(text.heard("in the", in: "Fix it") == "Fix it in the")
    #expect(text.discarded(from: typed) == discarded)
    #expect(text.heard("in the parser", in: typed) == next)
    #expect(text.discarded(from: next) == discarded)
}

/// Before the first words, what is typed is the draft they go after; a blank draft goes as they come.
@Test(arguments: [("", "", "one", ""), ("", "Look", "Look one", "Look"), ("\n", "\n", "one", "")])
func wordsGoAfterTheDraft(draft: String, typed: String, heard: String, discarded: String) {
    var text = DictatedText(after: draft)
    #expect(text.heard("one", in: typed) == heard)
    #expect(text.discarded(from: heard) == discarded)
}

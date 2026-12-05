import Testing
@testable import CodyncKit

/// The message box after a rewind: the rewound text first, and an unsent draft kept after it.
@Suite struct RewoundTests {
    @Test func aRewindKeepsAnUnsentDraftAfterTheRewoundText() {
        let done = Rewound(text: "fix the build", folder: .kept)
        #expect(done.refilled(keeping: "") == "fix the build")
        #expect(done.refilled(keeping: "  \n") == "fix the build")
        #expect(done.refilled(keeping: " and the tests \n") == "fix the build\n\nand the tests")
        #expect(Rewound(text: "", folder: .kept).refilled(keeping: "half typed") == "half typed")
    }
}

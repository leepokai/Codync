import Testing
@testable import CodyncKit

struct FoldedKeysTests {
    /// The settings hold what an earlier version kept.
    @Test func aSectionFoldsAndOpensByItself() {
        var keys = FoldedKeys(rawValue: "bot.agent,bot.limits")
        #expect(keys["bot.limits"] && !keys["group.limits"])
        keys["group.limits"] = true
        keys["bot.limits"] = false
        #expect(keys.rawValue == "bot.agent,group.limits")
        #expect(keys["bot.agent"] && keys["group.limits"] && !keys["bot.limits"])
    }

    @Test func aSectionWithoutAKeyNeverFolds() {
        var keys = FoldedKeys()
        keys[nil] = true
        #expect(!keys[nil] && keys.rawValue.isEmpty)
    }
}

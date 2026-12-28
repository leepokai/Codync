import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// #786: a save keeps the bot's own command on the agent it already runs.
@Suite struct BotDraftCommandTests {
    private let command = "/opt/hermes -p work acp"

    private func hermes() throws -> Bot {
        try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b1","backend":"hermes","command":"/opt/hermes -p work acp"}"#.utf8))
    }

    @Test func aSaveOnTheBotsOwnBuiltInAgentKeepsItsCommand() throws {
        let bot = try hermes()
        #expect(BotDraft(bot).normalized(saved: bot).command == command)
    }

    @Test func aCommandTypedUnderCustomIsDroppedWhenTheBotsOwnAgentIsPickedAgain() throws {
        let bot = try hermes()
        var draft = BotDraft(bot)
        draft.command = "my-agent --acp"
        #expect(draft.normalized(saved: bot).command == command)
        var plain = bot
        plain.command = nil
        #expect(draft.normalized(saved: plain).command == nil)
    }

    @Test func anotherBuiltInAgentDropsTheOldOnesCommand() throws {
        let bot = try hermes()
        var draft = BotDraft(bot)
        draft.backend = "claude"
        #expect(draft.normalized(saved: bot).command == nil)
        #expect(BotDraft(bot).normalized(saved: nil).command == nil, "a new bot")
    }

    @Test func aCustomAgentKeepsItsCommand() throws {
        let bot = try hermes()
        var draft = BotDraft(bot)
        draft.backend = "custom"
        #expect(draft.normalized(saved: bot).command == command)
    }
}

import Foundation
import Testing
@testable import CodyncKit

/// A settings save must never carry the pause flag its form loaded: another device may have paused the bot since, and
/// saving a name or a model would put the loaded value back. `HostClient.pauseBot` sends the flag alone.
@Test func aSettingsSaveNeverCarriesThePauseFlag() throws {
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"B","paused":true}"#.utf8))
    #expect(bot.paused == true, "the bot still says it is paused, which the switch reads")
    let saved = try JSONEncoder().encode(BotDraft(bot))
    let keys = try #require(try JSONSerialization.jsonObject(with: saved) as? [String: Any])
    #expect(keys["paused"] == nil, "a settings save carries no pause flag")
    #expect(keys["name"] as? String == "B")
}

import Foundation
import Testing
@testable import CodyncKit

/// Answers every call with `{}` and keeps the last body.
private actor Recorder: HostTransport {
    private(set) var body = Data()

    func call(_ method: String, body: Data, timeout: TimeInterval) async throws -> Data {
        self.body = body
        return Data("{}".utf8)
    }

    nonisolated func stream(_ request: HostStreamRequest) -> AsyncThrowingStream<Data, Error> { AsyncThrowingStream { $0.finish() } }
    nonisolated func states() -> AsyncStream<LinkState> { AsyncStream { $0.finish() } }
}

private func object(_ data: Data) throws -> [String: Any] {
    try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
}

@Test func registeringADeviceSendsItsLevel() async throws {
    let recorder = Recorder()
    try await HostClient(transport: recorder).registerDevice(ticket: "t", relay: "r", name: "iPhone", pushKey: nil, ctx: "local", level: .needed)
    #expect(try object(await recorder.body)["level"] as? String == "needed")
}

@Test func savingABotSendsItsLevelAndNullToFollowTheDevice() throws {
    var bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","notificationLevel":"important"}"#.utf8))
    #expect(bot.notificationLevel == .important)
    #expect(try object(JSONEncoder().encode(BotUpdate(draft: BotDraft(bot))))["notificationLevel"] as? String == "important")
    bot.notificationLevel = nil
    #expect(try object(JSONEncoder().encode(BotUpdate(draft: BotDraft(bot))))["notificationLevel"] is NSNull)
}

@Test func onlyOffAndAllFitASwitchSoAPickedLevelKeepsItsMenu() {
    #expect(NotificationLevel.allCases.filter(\.fitsSwitch) == [.off, .all])
}

@Test func aComputerSaysWhetherItHasLevels() throws {
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","notificationLevel":"a-newer-level"}"#.utf8))
    #expect(bot.notificationLevel == .all)
    let hello = try JSONDecoder().decode(Hello.self, from: Data(#"{"hostId":"h","name":"Desk","version":"2","os":"macos","backends":[],"rev":0,"notificationLevels":true}"#.utf8))
    #expect(hello.notificationLevels == true)
}

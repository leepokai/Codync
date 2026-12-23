import Foundation
import Testing
@testable import CodyncKit

@Test func decisionNoticeKeepsLegacyPermissionOptionsDecodable() throws {
    // A decoder with the old known fields must still accept a choice notice.
    struct LegacyData: Decodable {
        var text: String?
        var options: [PermissionOption]?
    }
    let wire = Data(#"{"decision":true,"text":"Ship?\n1. Ship\n2. Wait","question":"Ship?","choices":["Ship","Wait"],"recommended":1,"status":"pending","selected":null}"#.utf8)
    let legacy = try JSONDecoder().decode(LegacyData.self, from: wire)
    #expect(legacy.options == nil)
    #expect(legacy.text?.contains("2. Wait") == true)
    let current = try JSONDecoder().decode(EntryData.self, from: wire)
    #expect(current.decision == true)
    #expect(current.choices == ["Ship", "Wait"])
    #expect(current.recommended == 1)
    #expect(current.options == nil)
}

@Test func olderHostNoticesStillDecodeWithoutDecisionFields() throws {
    let data = try JSONDecoder().decode(EntryData.self, from: Data(#"{"text":"Renamed the bot"}"#.utf8))
    #expect(data.decision == nil)
    #expect(data.choices == nil)
}

@Test func aCardAnsweredForTheUserSaysSo() throws {
    let decode = { (json: String) in try JSONDecoder().decode(EntryData.self, from: Data(json.utf8)) }
    let forUser = try decode(#"{"decision":true,"status":"answered","selected":"B","forUser":{"message":"m1"}}"#)
    #expect(forUser.decisionOutcome == "B · \(L10n.tr("Answered for you"))")
    let pressed = try decode(#"{"decision":true,"status":"answered","selected":"B"}"#)
    #expect(pressed.decisionOutcome == "B")
    #expect(pressed.answerWaits == nil)
}

/// Whatever the reason the computer gives, one this app doesn't know included: the card only says that the answer waits.
@Test func aCardWhoseAnswerWaitsKeepsItsOutcome() throws {
    let waits = try JSONDecoder().decode(EntryData.self, from: Data(#"{"decision":true,"status":"answered","selected":"B","answerWaits":"later"}"#.utf8))
    #expect(waits.answerWaits != nil)
    #expect(waits.decisionOutcome == "B")
}

/// The last host's card, whose question the agent asked again after a restart, points to its new card.
@Test func aCardAskedAgainAfterARestartSaysSo() throws {
    let decode = { (json: String) in try JSONDecoder().decode(EntryData.self, from: Data(json.utf8)) }
    let again = try decode(#"{"decision":true,"status":"expired","askedAgain":true}"#)
    #expect(again.decisionOutcome == L10n.tr("Asked again below"))
    let expired = try decode(#"{"decision":true,"status":"expired"}"#)
    #expect(expired.decisionOutcome == L10n.tr("No answer — the bot moved on"))
}

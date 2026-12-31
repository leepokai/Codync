import Foundation
import Testing
@testable import CodyncKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private let row = #"{"id":"g","kind":"group","members":["r"],"lastMessage":"Secret plan","ownedBy":{"computer":"laptop","reach":"away","group":"g1"},"# +
    #""remoteMembers":[{"id":"ada@studio","name":"Ada","about":"Tests","avatarColor":"green","avatarShape":"cat","computer":"studio","state":"pending"}]}"#

@Test func aGroupSaysWhichComputerHasItAndHowItsBotsElsewhereStand() throws {
    let group = try decode(Bot.self, row)
    #expect(group.memberCount == 2)
    #expect(group.ownedBy?.unreadable { $0 }?.hasPrefix("laptop has this group and is away.") == true)
    let ada = try #require(group.remoteMembers.first)
    #expect(ada.bot.face.name == "Ada" && ada.bot.face.description == "Tests" && ada.bot.face.avatarShape == "cat")
    #expect(ada.line { $0 } == "Allow it on studio")
    // As the cache keeps it: who is in it, and nothing said there.
    let kept = try JSONDecoder().decode(Bot.self, from: JSONEncoder().encode(group.kept))
    #expect(kept.remoteMembers == group.remoteMembers && kept.ownedBy == group.ownedBy)
    #expect(kept.lastMessage == nil)
}

@Test func aStateOrReachThisAppDoesNotKnowNeverHidesTheGroup() throws {
    let group = try decode(Bot.self, #"{"id":"g","kind":"group","ownedBy":{"computer":"laptop","reach":"napping","group":"g1"},"remoteMembers":[{"id":"ada@studio","state":"odd"}]}"#)
    #expect(group.ownedBy?.reach == .connecting)
    #expect(group.remoteMembers.first?.state == .asking)
    #expect(group.remoteMembers.first?.bot.computer == "studio")
}

@Test func candidatesAreListedByTheirComputer() throws {
    let bots = try decode([GroupCandidate].self, #"[{"id":"a@one","computer":"one"},{"id":"b@two","computer":"two","cloud":true,"online":true},{"id":"c@one","computer":"one"}]"#)
    let grouped = GroupCandidate.byComputer(bots)
    #expect(grouped.map(\.computer) == ["one", "two"])
    #expect(grouped.first?.bots.map(\.id) == ["a@one", "c@one"])
    #expect(grouped.last?.bots.first?.cloud == true)
}

/// Whatever the bots do: the computer that has the group has yet to get it.
@Test func whatWaitsForAnotherComputerShowsAboveTheBoxUntilThatOneHasIt() throws {
    func entry(_ id: String, _ json: String) throws -> Entry {
        Entry(id: id, seq: 1, botId: "g", rev: 1, kind: "user", turn: 1, data: try decode(EntryData.self, json), createdAt: 1, updatedAt: 1)
    }
    let entries = [try entry("said", #"{"status":"sent"}"#), try entry("waits", #"{"status":"queued","waitsFor":"laptop"}"#),
                   try entry("refused", #"{"status":"failed","waitsFor":"laptop","error":"No"}"#),
                   try entry("taken", #"{"status":"queued","waitsFor":"laptop","removed":true}"#)]
    #expect(entries.queue(working: false).map(\.id) == ["waits", "refused"])
    #expect(entries.hidingQueue(working: false).map(\.id) == ["said", "taken"])
}

@Test func aMentionNamesAnotherComputersBotByAddressOnlyWhereItsNameIsTaken() throws {
    let bots = try decode([Bot].self, #"[{"id":"r","name":"Rex"},{"id":"rex@desk","name":"rex"},{"id":"ada@studio","name":"Ada"}]"#)
    #expect(bots.map(bots.mention) == ["Rex", "rex@desk", "Ada"])
}

@Test func aGroupAskingForABotHereIsAnsweredWithAllowAndDecline() throws {
    #expect(try decode(EntryData.self, #"{"actionKind":"groupJoin"}"#).isGrantRequest)
}

@Test func aGroupIsSentWithBotsOfOtherComputersOnlyWhereItTakesThem() throws {
    let ada = try decode(GroupCandidate.self, #"{"id":"ada@studio","name":"Ada"}"#).bot
    let sent = try JSONSerialization.jsonObject(with: JSONEncoder().encode(GroupDraft(name: "G", members: ["r"], remote: [ada]))) as? [String: Any]
    #expect(sent?["remoteMembers"] as? [[String: String]] == [["id": "ada@studio"]])
    let without = try JSONSerialization.jsonObject(with: JSONEncoder().encode(GroupDraft(name: "G", members: ["r"]))) as? [String: Any]
    #expect(without?["remoteMembers"] == nil)
}

@Test func aGroupsNameIsSentOnOneLine() {
    #expect(GroupDraft(name: "Sprint\nplanning\n", members: ["r"]).name == "Sprint planning")
}

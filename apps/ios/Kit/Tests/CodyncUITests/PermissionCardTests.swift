import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Suite struct PermissionCardTests {
    private let options = [
        PermissionOption(optionId: "once", name: "Yes", kind: "allow_once"),
        PermissionOption(optionId: "session", name: " Always allow `create_issue` ", kind: "allow_always"),
        PermissionOption(optionId: "forever", name: "Always allow for all sessions", kind: "allow_always"),
        PermissionOption(optionId: "deny", name: "No", kind: "reject_once"),
        PermissionOption(optionId: "never", name: "   ", kind: "reject_always"),
    ]

    private func answered(_ selected: String, status: String = "answered") -> EntryData {
        var data = EntryData()
        data.status = status
        data.selected = selected
        data.options = options
        return data
    }

    private func entry(_ data: EntryData) -> Entry {
        Entry(id: "p", seq: 1, botId: "b1", rev: 1, kind: "permission", turn: 1, data: data, createdAt: 0, updatedAt: 0)
    }

    @Test func optionsReadAsTheAgentNamedThem() {
        #expect(options.map(Request.optionLabel) == [
            "Yes", "Always allow `create_issue`", "Always allow for all sessions", "No", L10n.tr("Never"),
        ])
    }

    @Test func settledCardShowsTheChosenOptionsName() {
        #expect(Request.outcome(answered("session")) == "Always allow `create_issue`")
        #expect(Request.outcome(answered("once")) == "Yes")
        #expect(Request.outcome(answered("never")) == L10n.tr("Never allowed"))
        #expect(Request.outcome(answered("gone")) == L10n.tr("Answered"))
    }

    /// Codync's own kind: the name the host sends is for apps that don't know it.
    @Test func aNetworkCardReadsInTheAppsWords() {
        let conversation = PermissionOption(optionId: "conversation", name: "As named", kind: "allow_conversation")
        #expect(Request.optionLabel(conversation) == L10n.tr("Allow for this conversation"))
        var data = answered("conversation")
        data.options = [conversation]
        data.network = NetworkRequest(host: "registry.npmjs.org", bot: "Shop")
        #expect(Request.outcome(data) == L10n.tr("Allowed for this conversation"))
        #expect(Request.words(data).name == L10n.fill(L10n.tr("Connect to {host}"), ["host": "registry.npmjs.org"]))
    }

    @Test func settledRunsFoldOnlyForTheSameNamedOption() {
        #expect(Request.ending(entry(answered("session"))) == Request.ending(entry(answered("session"))))
        #expect(Request.ending(entry(answered("session"))) != Request.ending(entry(answered("forever"))))
        #expect(Request.ending(entry(answered("session", status: "pending"))) == nil)
    }

    @Test func aCardAskedAgainDoesntFoldWithAPlainlyExpiredOne() {
        var expired = EntryData()
        expired.status = "expired"
        var again = expired
        again.askedAgain = true
        #expect(Request.ending(entry(again)) != Request.ending(entry(expired)))
        #expect(Request.outcome(again) == L10n.tr("Asked again below"))
    }
}

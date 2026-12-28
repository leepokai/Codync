import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

/// A catalog row reads Added from what's installed now, so a removal shows Add again at once.
@MainActor @Test func catalogRowsReadAddedFromTheInstalledLists() throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: ""), storage: storage) { _ in FakeRemote(.connecting) }
    defer { store.retire() }
    let github = "io.github.github/github-mcp-server"
    let skill = try decode(MarketSkill.self, #"{"source":"doc_coauthoring","installedId":"doc-coauthoring","name":"Doc","description":""}"#)
    // A host before 2.56.2 sends no id: the lowercased folder.
    let older = try decode(MarketSkill.self, #"{"source":"PDF","name":"PDF","description":""}"#)
    #expect(older.installedSkillId == "pdf")

    store.installedConnectors = [try decode(InstalledConnector.self, #"{"id":"github","name":"GitHub","description":"","registryName":"io.github.github/github-mcp-server","kind":"local","keys":[]}"#)]
    store.installedSkills = [InstalledSkill(id: "doc-coauthoring", name: "Doc", description: "", source: "anthropics/skills", path: "")]
    #expect(store.hasConnector(registryName: github))
    #expect(store.hasSkill(skill))

    store.installedConnectors = []
    store.installedSkills = []
    #expect(!store.hasConnector(registryName: github))
    #expect(!store.hasSkill(skill))
}

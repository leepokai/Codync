import CodyncKit
import Foundation
import Observation

/// What the More tab's search asks its computer: the skills to add, once, and the registry's connectors for the words.
/// What the computer couldn't answer while it was away is asked again once it can be reached.
@Observable @MainActor final class MoreAnswers {
    let connectors = ConnectorCatalog<MarketConnector>()
    /// The computer's skills; nil until it answered.
    private var listed: [MarketSkill]?
    private var skillsError: String?
    /// The words the registry answered for: before that, nothing found may only mean it wasn't asked yet.
    private var answered: String?

    var skills: [MarketSkill] { listed ?? [] }
    var error: String? { skillsError ?? connectors.error }

    func waits(for words: String) -> Bool { answered != words }

    func loadSkills(fetch: @MainActor () async throws -> [MarketSkill]) async {
        guard listed == nil else { return }
        skillsError = nil
        do { listed = try await fetch() } catch { if !Task.isCancelled { skillsError = error.localizedDescription } }
    }

    /// Asks for `words` once typing pauses. What was found for them stays when the computer goes away.
    func search(_ words: String, online: Bool, fetch: ConnectorCatalog<MarketConnector>.Fetch) async {
        guard answered != words || (online && connectors.error != nil) else { return }
        answered = nil
        guard (try? await Task.sleep(for: .milliseconds(300))) != nil else { return }
        await connectors.load(search: words, fetch: fetch)
        if !Task.isCancelled { answered = words }
    }
}

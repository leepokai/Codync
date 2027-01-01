import CodyncKit
import Foundation
import Observation

/// What the More tab's search asks its computer: the skills to add, once, and the registry's connectors for the words.
/// What couldn't be answered is asked again on the next `search` or `loadSkills` for it: once the computer can be reached
/// again, and on Try again.
@Observable @MainActor final class MoreAnswers {
    private let catalog = ConnectorCatalog<MarketConnector>()
    /// The computer's skills; nil until it answered.
    private var listed: [MarketSkill]?
    private var skillsError: String?
    /// The words the registry answered for: what it found for others is no result of these.
    private var answered: String?

    var skills: [MarketSkill] { listed ?? [] }
    /// Why something couldn't be answered: the skills, or a page of the registry.
    var error: String? { skillsError ?? catalog.error }
    /// The registry's next page; nil at the end, and when asking for that page failed.
    var next: String? { catalog.error == nil ? catalog.cursor : nil }

    func connectors(for words: String) -> [MarketConnector] { answered == words ? catalog.items.items : [] }

    /// Whether something is still asked for `words`: until then, nothing found may only mean it isn't known yet.
    func waits(for words: String) -> Bool { answered != words || (listed == nil && skillsError == nil) }

    /// What to record when a search for `words` is closed with nothing opened from it. `found`: it has results.
    func closing(_ words: String, found: Bool, online: Bool) -> AnalyticsEvent {
        if !waits(for: words), error != nil { return .moreSearched(.failed, error: online ? .catalog : .unreachable) }
        return .moreSearched(found ? .left : .nothing)
    }

    func loadSkills(fetch: @MainActor () async throws -> [MarketSkill]) async {
        guard listed == nil else { return }
        skillsError = nil
        do { listed = try await fetch() } catch { if !Task.isCancelled { skillsError = error.localizedDescription } }
    }

    /// Asks for `words` once typing pauses; asked for them before, only for the page that failed. What was found for them
    /// stays when the computer goes away.
    func search(_ words: String, fetch: ConnectorCatalog<MarketConnector>.Fetch) async {
        if answered == words {
            guard catalog.error != nil else { return }
            if catalog.hasMore { return await loadMore(fetch: fetch) }
        }
        answered = nil
        guard (try? await Task.sleep(for: .milliseconds(300))) != nil else { return }
        await catalog.load(search: words, fetch: fetch)
        if !Task.isCancelled { answered = words }
    }

    func loadMore(fetch: ConnectorCatalog<MarketConnector>.Fetch) async { await catalog.loadMore(fetch: fetch) }
}

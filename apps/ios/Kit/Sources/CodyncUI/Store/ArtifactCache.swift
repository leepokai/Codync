import CodyncKit
import Foundation

/// One computer's artifacts: their details by id (from `library`, `readArtifact` and the `artifact` events), the
/// versions their cards announced, and the HTML of the ones shown with the version it is, read again once a newer one
/// is known.
struct ArtifactCache {
    struct HTML: Equatable {
        let updatedAt: Int64
        let sha256: String
        let text: String
    }

    struct Version: Equatable {
        let updatedAt: Int64
        let sha256: String?
    }

    private struct History {
        var seen: Set<Int64> = []
        var checkedStream: UUID?
        var pending: UUID?
    }

    enum Update { case accepted, ignored, titleRevisionRegressed }

    private(set) var details: [String: Artifact] = [:]
    private(set) var html: [String: HTML] = [:]
    private var streams: [String: UUID] = [:]
    private var announced: [String: (card: ArtifactRef, stream: UUID)] = [:]
    private var history: [String: History] = [:]
    var failures: [String: String] = [:]
    var reading: Set<String> = []

    /// A fresh stream can describe a restored backup, even when its global cursor hasn't rewound.
    @discardableResult mutating func upsert(_ artifact: Artifact, stream: UUID) -> Update {
        let id = artifact.id
        let earlierStream = streams[id] != stream
        var update = Update.accepted
        if let known = details[id] {
            if !earlierStream {
                if isOlder(artifact, than: known) { return .ignored }
            } else if let rev = artifact.rev, rev > 0, (known.rev ?? 0) > rev, known.title != artifact.title {
                update = .titleRevisionRegressed
            }
        }
        if announced[id]?.stream != stream { announced[id] = nil }
        if earlierStream && html[id]?.sha256 != artifact.sha256 { html[id] = nil }
        details[id] = artifact
        streams[id] = stream
        return update
    }

    private func isOlder(_ artifact: Artifact, than known: Artifact) -> Bool {
        let rev = artifact.rev ?? 0, knownRev = known.rev ?? 0
        if rev > 0 && knownRev > 0 { return rev < knownRev }
        if artifact.updatedAt == known.updatedAt { return rev <= 0 && knownRev > 0 }
        return artifact.updatedAt < known.updatedAt
    }

    mutating func announce(_ card: ArtifactRef, stream: UUID) {
        if let previous = announced[card.id], previous.stream == stream, previous.card.updatedAt > card.updatedAt { return }
        announced[card.id] = (card, stream)
    }

    mutating func announceFromHistory(_ card: ArtifactRef, stream: UUID?) {
        let id = card.id
        let live = announced[id].flatMap { $0.stream == stream ? $0.card.updatedAt : nil } ?? 0
        guard card.updatedAt > max(details[id]?.updatedAt ?? 0, live) else { return }
        var hints = history[id] ?? History()
        if let stream, let checked = hints.checkedStream, stream != checked { hints = History() }
        guard hints.seen.insert(card.updatedAt).inserted else { return }
        hints.pending = UUID()
        history[id] = hints
    }

    func pendingHistory(_ id: String) -> UUID? { history[id]?.pending }

    @discardableResult mutating func store(_ artifact: Artifact, html text: String, stream: UUID,
                                          checkingHistory hint: UUID? = nil) -> Update {
        let id = artifact.id
        let update = upsert(artifact, stream: stream)
        if let current = details[id], current.sha256 == artifact.sha256 {
            html[id] = HTML(updatedAt: current.updatedAt, sha256: artifact.sha256, text: text)
            // History asks for fresh evidence, not a publish time the host must reach after a restore.
            if let hint, history[id]?.pending == hint {
                history[id]?.pending = nil
                history[id]?.checkedStream = stream
            }
        }
        return update
    }

    /// The newest version of an artifact known here.
    func newest(_ id: String) -> Version {
        let updatedAt = announced[id]?.card.updatedAt ?? 0
        guard let detail = details[id], detail.updatedAt >= updatedAt else { return Version(updatedAt: updatedAt, sha256: nil) }
        return Version(updatedAt: detail.updatedAt, sha256: detail.sha256)
    }

    func hasCurrentHTML(_ id: String) -> Bool {
        guard pendingHistory(id) == nil, let html = html[id] else { return false }
        let version = newest(id)
        return html.updatedAt >= version.updatedAt && html.sha256 == version.sha256
    }

    /// The HTML held is older than the newest version known (or missing), and no read is under way.
    func needsRead(_ id: String) -> Bool {
        !reading.contains(id) && !hasCurrentHTML(id)
    }

    /// A current detail wins over discarded cards, but a newer announcement can lead its detail.
    func title(_ card: ArtifactRef) -> String {
        guard let detail = details[card.id] else { return card.title }
        if let latest = announced[card.id]?.card, latest.updatedAt > detail.updatedAt { return latest.title }
        return detail.title
    }

    func artifacts(of botId: String) -> [Artifact] {
        details.values.filter { $0.botId == botId }.sorted { $0.updatedAt > $1.updatedAt }
    }
}

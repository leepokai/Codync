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

    enum Update { case accepted, ignored, titleRevisionRegressed }

    private(set) var details: [String: Artifact] = [:]
    private(set) var html: [String: HTML] = [:]
    private var streams: [String: UUID] = [:]
    /// The newest version each artifact's cards announced (an entry can bring one the details missed while away).
    private var announced: [String: (card: ArtifactRef, stream: UUID?)] = [:]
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

    mutating func announce(_ card: ArtifactRef, stream: UUID?) {
        if let previous = announced[card.id], previous.stream == stream, previous.card.updatedAt > card.updatedAt { return }
        announced[card.id] = (card, stream)
    }

    mutating func announceFromHistory(_ card: ArtifactRef, stream: UUID?) {
        guard streams[card.id] == nil || streams[card.id] != stream, announced[card.id]?.stream == nil else { return }
        announce(card, stream: nil)
    }

    @discardableResult mutating func store(_ artifact: Artifact, html text: String, stream: UUID) -> Update {
        let update = upsert(artifact, stream: stream)
        if let current = details[artifact.id], current.sha256 == artifact.sha256 {
            html[artifact.id] = HTML(updatedAt: current.updatedAt, sha256: artifact.sha256, text: text)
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
        let version = newest(id)
        guard let html = html[id], html.updatedAt >= version.updatedAt else { return false }
        return version.sha256 == nil || html.sha256 == version.sha256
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

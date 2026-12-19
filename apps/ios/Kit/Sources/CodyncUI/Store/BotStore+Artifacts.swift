import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "Artifacts")

extension BotStore {
    /// The Library shows on a supported host.
    var hasLibrary: Bool { hostSupported }

    func resetArtifacts() {
        artifactEpoch += 1
        artifacts = ArtifactCache()
    }

    private func checkArtifactEpoch(_ epoch: Int) throws {
        guard !retired, epoch == artifactEpoch else { throw CancellationError() }
        try Task.checkCancellation()
    }

    private func withArtifactLink<Reply, T>(epoch: Int, replay: Bool = false,
                                            _ op: @MainActor (HostClient) async throws -> Reply,
                                            apply: (Reply, UUID) -> T) async throws -> T {
        do {
            return try await withLink(replay: replay, requiringEventStream: true) { _ in
                try checkArtifactEpoch(epoch)
                guard let client = live, let stream = eventStream else { throw HostError.unreachable }
                let reply: Result<Reply, Error>
                do { reply = .success(try await op(client)) }
                catch { reply = .failure(error) }
                try checkArtifactEpoch(epoch)
                if stream != eventStream {
                    if case .failure(let error as HostError) = reply, replay && error.isTransient { throw error }
                    throw CancellationError()
                }
                // Apply in the same main-actor turn as the generation check.
                return apply(try reply.get(), stream)
            }
        } catch {
            try checkArtifactEpoch(epoch)
            throw error
        }
    }

    /// The chat's Library as the computer lists it now: its artifacts go to `artifacts` (where their events land too),
    /// the files shared in the chat come back.
    func loadLibrary(_ botId: String) async throws -> [ChatLibraryItem] {
        try await withArtifactLink(epoch: artifactEpoch, replay: true) {
            try await $0.library(botId: botId)
        } apply: { items, stream in
            var regressed = false
            let files = items.filter { item in
                guard case .artifact(let artifact) = item.kind else { return true }
                if artifacts.upsert(artifact, stream: stream) == .titleRevisionRegressed { regressed = true }
                return false
            }
            if regressed { captureAnalytics(.libraryTitleRevisionRegressed) }
            return files
        }
    }

    /// A card from history can ask for fresh HTML without declaring a version the host must serve.
    func showArtifact(_ ref: ArtifactRef, botId: String) {
        artifacts.announceFromHistory(ref, stream: eventStream)
        loadArtifact(ref.id, botId: botId)
    }

    /// Reads an artifact's HTML in the background unless the newest version known is already here.
    func loadArtifact(_ id: String, botId: String) {
        guard !retired, artifacts.needsRead(id) else { return }
        artifacts.reading.insert(id)
        artifacts.failures[id] = nil
        let epoch = artifactEpoch
        let stream = eventStream
        Task {
            do {
                try await readArtifact(id, botId: botId, epoch: epoch)
                guard epoch == artifactEpoch else { return }
                artifacts.reading.remove(id)
                // A publish or history hint that arrived during the read is checked next.
                loadArtifact(id, botId: botId)
            } catch is CancellationError {
                guard epoch == artifactEpoch else { return }
                artifacts.reading.remove(id)
                if !Task.isCancelled, let eventStream, eventStream != stream { loadArtifact(id, botId: botId) }
            } catch {
                guard epoch == artifactEpoch else { return }
                artifacts.reading.remove(id)
                artifacts.failures[id] = error.localizedDescription
            }
        }
    }

    private func readArtifact(_ id: String, botId: String, epoch: Int) async throws {
        try await withArtifactLink(epoch: epoch, replay: true) {
            let hint = artifacts.pendingHistory(id)
            return (hint, try await $0.readArtifactHTML(botId: botId, artifactId: id))
        } apply: { reply, stream in
            let (hint, read) = reply
            let update = artifacts.store(read.artifact, html: String(decoding: read.html, as: UTF8.self),
                                         stream: stream, checkingHistory: hint)
            if update == .titleRevisionRegressed { captureAnalytics(.libraryTitleRevisionRegressed) }
        }
    }

    func renameArtifact(_ artifact: Artifact, title: String) async throws {
        try await withArtifactLink(epoch: artifactEpoch) {
            try await $0.renameArtifact(botId: artifact.botId, artifactId: artifact.id, title: title)
        } apply: { renamed, stream in
            _ = artifacts.upsert(renamed, stream: stream)
        }
    }

    /// The artifact's newest HTML as `<title>.html`, in a folder of its own for the share sheet
    /// (`removeArtifactFile`).
    func artifactFile(_ id: String, botId: String) async throws -> URL {
        let epoch = artifactEpoch
        if !artifacts.hasCurrentHTML(id) { try await readArtifact(id, botId: botId, epoch: epoch) }
        try checkArtifactEpoch(epoch)
        guard artifacts.hasCurrentHTML(id), let artifact = artifacts.details[id], let html = artifacts.html[id] else {
            throw FileDownloadError.invalidMetadata
        }
        let folder = FileManager.default.temporaryDirectory.appending(path: "CodyncArtifacts/\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let name = artifact.title.components(separatedBy: CharacterSet(charactersIn: "/:\\")).joined(separator: "-")
        let url = folder.appending(path: "\(name).html")
        try Data(html.text.utf8).write(to: url)
        return url
    }

    func removeArtifactFile(_ url: URL) {
        do {
            try FileManager.default.removeItem(at: url.deletingLastPathComponent())
        } catch {
            // The system clears the temporary folder in time anyway.
            log.debug("artifact file left behind: \(error.localizedDescription)")
        }
    }
}

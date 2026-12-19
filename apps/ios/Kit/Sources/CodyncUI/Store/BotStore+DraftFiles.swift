import CodyncKit
import CryptoKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "DraftFiles")

struct DraftFileSnapshot: Codable, Equatable, Sendable {
    let id: UUID
    let digest: Data

    func matches(_ bytes: Data) -> Bool { digest == Data(SHA256.hash(data: bytes)) }
}

/// The files of each message box's draft (by its draft key, as `composerDrafts` keeps its text): copies in this
/// computer's `draftFilesFolder`, named by their ids, so switching chats or reopening the app brings them back.
extension BotStore {
    private var draftFilesFolder: URL { storage.draftFilesFolder(computer.id) }

    func composerFiles(for key: String) -> [OutgoingFile] {
        composerFiles[key] ?? []
    }

    func copyComposerFiles(from source: String, to key: String, excluding missing: Set<UUID> = []) {
        let files = composerFiles(for: source).filter { !missing.contains($0.id) }
        composerFiles[key] = files.isEmpty ? nil : files
        persistComposerFiles()
    }

    func saveOutboxFiles(_ files: [OutgoingFile]) async throws {
        let folder = draftFilesFolder
        try await Task.detached(priority: .utility) {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            for file in files where !file.uploaded {
                try file.data.write(to: folder.appending(path: file.id.uuidString), options: .atomic)
            }
        }.value
    }

    func keepDraftFileSnapshot(_ bytes: Data, name: String, for key: String,
                               requireCurrent: @MainActor () async throws -> Void) async throws -> DraftFileSnapshot {
        let file = OutgoingFile(name: name, data: bytes)
        let digest = await Task.detached(priority: .utility) { Data(SHA256.hash(data: bytes)) }.value
        try await requireCurrent()
        try await saveOutboxFiles([file])
        do {
            try await requireCurrent()
        } catch {
            deleteCopies([file.id])
            throw error
        }
        composerFiles[key, default: []].append(OutgoingFile(id: file.id, name: name, data: Data()))
        persistComposerFiles()
        return DraftFileSnapshot(id: file.id, digest: digest)
    }

    func draftFileSnapshotData(_ snapshot: DraftFileSnapshot, size: Int64, for key: String) async -> Data? {
        guard size >= 0, size <= Int64(OutgoingFile.maxSize),
              composerFiles(for: key).contains(where: { $0.id == snapshot.id }) else { return nil }
        let url = draftFilesFolder.appending(path: snapshot.id.uuidString)
        return await Task.detached(priority: .utility) { () -> Data? in
            guard let file = try? FileHandle(forReadingFrom: url) else { return nil }
            defer { try? file.close() }
            do {
                let bytes = try file.read(upToCount: Int(size) + 1) ?? Data()
                return Int64(bytes.count) == size && snapshot.matches(bytes) ? bytes : nil
            } catch { return nil }
        }.value
    }

    /// `files` join draft `key` (`first`: before those there); their copies are written off the main thread.
    func addComposerFiles(_ files: [OutgoingFile], for key: String, first: Bool = false) {
        guard !retired, !files.isEmpty else { return }
        noteRecalledDraftChange(key)
        composerFiles[key] = first ? files + (composerFiles[key] ?? []) : (composerFiles[key] ?? []) + files
        persistComposerFiles()
        let folder = draftFilesFolder
        Task.detached(priority: .utility) { [weak self] in
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                for file in files { try file.data.write(to: folder.appending(path: file.id.uuidString), options: .atomic) }
            } catch {
                // The draft keeps the bytes only while the app runs.
                log.error("Cannot keep a draft's files: \(error.localizedDescription)")
                await self?.draftFilesNotKept()
            }
        }
    }

    private func draftFilesNotKept() {
        lastError = L10n.tr("Couldn't keep the draft's files on this device. They're still here; keep this window open until you send them.")
    }

    func removeComposerFile(_ id: UUID, for key: String) {
        guard !retired, let files = composerFiles[key] else { return }
        let kept = files.filter { $0.id != id }
        if kept.count != files.count { noteRecalledDraftChange(key) }
        composerFiles[key] = kept.isEmpty ? nil : kept
        missingRepairedDraftFiles[key]?[id] = nil
        if missingRepairedDraftFiles[key]?.isEmpty == true { missingRepairedDraftFiles[key] = nil }
        persistComposerFiles()
        deleteCopies([id])
        pruneEmptyDraftRecalls(key)
    }

    /// Bulk cleanup also discards empty repaired composers whose keys are `gone`.
    func removeComposerFiles(where gone: (String) -> Bool) {
        guard !retired else { return }
        let emptyRepairs = threadEditProofs.keys.filter {
            composerDrafts[$0] == nil && composerFiles[$0] == nil && isRepairedComposerDraft($0)
        }
        let keys = Set(composerFiles.keys).union(emptyRepairs).filter(gone)
        guard !keys.isEmpty else { return }
        for key in keys {
            noteRecalledDraftChange(key)
            missingRepairedDraftFiles[key] = nil
        }
        let dropped = keys.flatMap { composerFiles.removeValue(forKey: $0) ?? [] }
        persistComposerFiles()
        deleteCopies(dropped.map(\.id))
        removeDraftRecalls { keys.contains($0) && composerDrafts[$0] == nil }
    }

    private func persistComposerFiles() {
        let saved = composerFiles.reduce(into: [String: [SavedDraftFile]]()) { saved, draft in
            let (key, files) = draft
            let missing = missingRepairedDraftFiles[key] ?? [:]
            saved[key] = files.map { file in
                missing[file.id] ?? SavedDraftFile(id: file.id, name: file.name, uploaded: file.uploaded ? true : nil,
                                                  size: file.uploaded ? file.size : nil)
            }
        }
        storage.composerDraftFiles[computer.id] = saved.isEmpty ? nil : saved
    }

    private func deleteCopies(_ ids: [UUID]) {
        let retained = Set(composerFiles.values.joined().map(\.id))
        let ids = ids.filter { !retained.contains($0) }
        guard !ids.isEmpty else { return }
        let folder = draftFilesFolder
        Task.detached(priority: .utility) {
            for id in ids { try? FileManager.default.removeItem(at: folder.appending(path: id.uuidString)) }
        }
    }

    /// Missing copies remain as references for repaired composers and outboxes, but not for ordinary drafts.
    func restoreComposerFiles(_ savedDraftFiles: [String: [SavedDraftFile]]) -> [String: Set<UUID>] {
        let folder = draftFilesFolder
        var lost = 0
        var missing: [String: Set<UUID>] = [:]
        var restored: [String: [OutgoingFile]] = [:]
        for (key, saved) in savedDraftFiles {
            let outbox = Self.isRecalledOutboxKey(key)
            let repaired = isRepairedComposerDraft(key)
            let files = saved.compactMap { file -> OutgoingFile? in
                if Self.isMovedThreadRecallKey(key) {
                    return OutgoingFile(id: file.id, name: file.name, data: Data())
                }
                let bytes = try? Data(contentsOf: folder.appending(path: file.id.uuidString), options: .mappedIfSafe)
                let stillUploaded = composerDraftRecalls[key] != nil && file.uploaded == true
                if bytes == nil && !stillUploaded {
                    lost += 1
                    missing[key, default: []].insert(file.id)
                    if repaired { missingRepairedDraftFiles[key, default: [:]][file.id] = file }
                }
                guard let data = bytes ?? (stillUploaded || repaired || outbox ? Data() : nil) else { return nil }
                return OutgoingFile(id: file.id, name: file.name, data: data, uploaded: file.uploaded == true, size: file.size)
            }
            if !files.isEmpty { restored[key] = files }
        }
        composerFiles = restored
        if lost > 0 {
            persistComposerFiles()
            Analytics.shared.capture(.draftFilesRestoreFailed(files: lost))
        }
        let named = Set(restored.values.joined().map(\.id.uuidString))
        let stray = ((try? FileManager.default.contentsOfDirectory(atPath: folder.path())) ?? []).filter { !named.contains($0) }
        for name in stray { try? FileManager.default.removeItem(at: folder.appending(path: name)) }
        return missing
    }
}

import CodyncKit
import Foundation
import Observation

/// One bot's memory: fetches it, and makes the user's own edits through the host.
@MainActor @Observable
final class MemoryStore {
    let botId: String
    private let client: () async throws -> HostClient
    var view: MemoryView?
    /// Each layer's whole `MEMORY.md` (`true`: the shared one); empty when there is none yet.
    var main: [Bool: String] = [:]
    var error: String?
    /// What the last edit has to say (a save past a cap, a line that changed meanwhile), as an English key.
    var notice: String?
    var busy = false
    private var request = 0

    /// How an edit went.
    enum Outcome {
        case saved
        /// The file changed since it was read: nothing was written.
        case conflict(MemoryConflict)
        /// The host refused or failed, with why.
        case failed(String)
    }

    init(botId: String, client: @escaping () async throws -> HostClient) {
        self.botId = botId
        self.client = client
    }

    func load() async {
        request += 1
        let asked = request
        do {
            let host = try await client()
            let value = try await host.memory(botId: botId)
            let own = try await host.memoryFile(botId: botId, file: "MEMORY.md", shared: false)
            let yours = try await host.memoryFile(botId: botId, file: "MEMORY.md", shared: true)
            if asked == request {
                main = [false: own.content ?? "", true: yours.content ?? ""]
                view = value
                error = nil
            }
        } catch {
            // A host before 2.18.0 answers with its old memory listing, which has no layers or dreams.
            if asked == request {
                self.error = error is DecodingError ? "Update Codync on your computer to see this bot's memory." : error.localizedDescription
            }
        }
    }

    /// A file as it is now, with its versions and what its editor needs.
    func file(_ name: String, shared: Bool) async -> MemoryFileDetail? {
        do {
            return try await client().memoryFile(botId: botId, file: name, shared: shared)
        } catch {
            self.error = error.localizedDescription
            return nil
        }
    }

    /// Makes `edit` and fetches the memory again. A save past a cap leaves its warning in `notice`.
    func edit(_ edit: MemoryEdit, shared: Bool) async -> Outcome {
        busy = true
        notice = nil
        defer { busy = false }
        let outcome: Outcome
        do {
            let result = try await client().editMemory(botId: botId, shared: shared, edit)
            if let conflict = result.conflict {
                outcome = .conflict(conflict)
            } else {
                notice = result.warning
                outcome = .saved
            }
        } catch {
            outcome = .failed(error.localizedDescription)
        }
        await load()
        return outcome
    }

    static let changedMeanwhile = "This changed meanwhile, so nothing was saved. It shows as it is now."

    /// A one-field sheet's edit: the host's refusal is thrown for the sheet to show; a file that changed meanwhile
    /// closes it with a notice on the screen, which shows the file as it is now. Whether it was saved.
    @discardableResult
    func editFromSheet(_ edit: MemoryEdit, shared: Bool) async throws -> Bool {
        switch await self.edit(edit, shared: shared) {
        case .saved: return true
        case .conflict:
            notice = Self.changedMeanwhile
            return false
        case .failed(let message): throw EditError(message: message)
        }
    }

    /// An edit made from a menu, with no sheet to show a refusal in: it shows as the screen's error. `saved` runs
    /// once it went through.
    func editInPlace(_ edit: MemoryEdit, shared: Bool, saved: @escaping @MainActor () -> Void = {}) {
        Task {
            do {
                if try await editFromSheet(edit, shared: shared) { saved() }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    struct EditError: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    func importSources() async throws -> [MemoryImportSource] {
        try await client().memoryImportSources(botId: botId)
    }

    func importNotes(_ picks: [MemoryImportPick]) async throws -> MemoryImportResult {
        let result = try await client().importMemory(botId: botId, files: picks)
        await load()
        return result
    }
}

import Foundation

/// A change the user makes to a memory layer on the memory screen, one host method each.
public enum MemoryEdit: Sendable, Hashable {
    /// `editMemoryLine`: `new` alone adds a line, `old` + `new` changes it, `old` alone forgets it, `old` + `to` moves
    /// it word for word to the end of note `to`.
    case line(old: String?, new: String?, to: String? = nil)
    /// `saveMemoryFile` for a note: its description and body; `base` nil for a new note.
    case note(file: String, base: String?, description: String, body: String)
    /// `saveMemoryFile` with the file as it is (`MEMORY.md` whole).
    case content(file: String, base: String?, content: String)
    case rename(file: String, to: String, base: String?)
    case delete(file: String, base: String?)
    case restore(file: String, version: Int64)
}

/// The file as it is now, when it changed since the app read it: nothing was written.
public struct MemoryConflict: Decodable, Hashable, Sendable {
    public var file: String
    /// nil when the file is gone.
    public var content: String?
    /// The hash to save over now.
    public var hash: String?
}

/// What an edit answers: saved (with any `warnings`), or the `conflict` it ran into.
public struct MemoryEditResult: Decodable, Hashable, Sendable {
    public var hash: String?
    public var warnings: [String]?
    public var conflict: MemoryConflict?

    /// What to tell the user about a save past a cap, as an English key to translate; nil when there's nothing to say.
    public var warning: String? {
        let codes = warnings ?? []
        if codes.contains("full") { return "Saved. MEMORY.md is over its size; dreaming will move detail into notes." }
        if codes.contains("too_long") { return "Saved. This line is long for MEMORY.md." }
        if codes.contains("file_too_long") { return "Saved. This note is over 2,000 tokens." }
        return nil
    }
}

/// The host's token estimate (`codync_mem::tokens::estimate`): one per CJK character, one per four of the others.
public func memoryTokens(_ text: String) -> Int {
    let cjk = text.unicodeScalars.filter { isCJK($0.value) }.count
    let other = text.unicodeScalars.count - cjk
    return cjk + (other + 3) / 4
}

private func isCJK(_ scalar: UInt32) -> Bool {
    switch scalar {
    case 0x1100...0x11FF, // Hangul Jamo
         0x2E80...0x2FDF, // radicals, Kangxi
         0x3000...0x31FF, // CJK punctuation, kana, Bopomofo, Hangul compatibility
         0x3400...0x4DBF, // extension A
         0x4E00...0x9FFF, // unified ideographs
         0xAC00...0xD7AF, // Hangul syllables
         0xF900...0xFAFF, // compatibility ideographs
         0xFF00...0xFFEF, // fullwidth forms
         0x2_0000...0x3_FFFF: // extensions B and later
        true
    default: false
    }
}

// MARK: - Import from Claude Code

/// A folder Claude Code keeps notes for: the bot's own, or one of its projects.
public struct MemoryImportSource: Decodable, Hashable, Sendable {
    public var folder: String
    public var topic: String?
    /// Claude Code's memory folder on the computer.
    public var memory: String
    public var notes: [MemoryImportNote]

    /// The notes by type, in the sheet's order (Feedback, Project, Reference, About you), each with its heading.
    public var groups: [(heading: String, notes: [MemoryImportNote])] {
        let order = ["feedback": "Feedback", "project": "Project", "reference": "Reference", "user": "About you"]
        let known = ["feedback", "project", "reference", "user"].compactMap { type -> (String, [MemoryImportNote])? in
            let notes = notes.filter { $0.type == type }
            return notes.isEmpty ? nil : (order[type] ?? type, notes)
        }
        let other = notes.filter { order[$0.type] == nil }
        return known + (other.isEmpty ? [] : [("Project", other)])
    }
}

/// One of Claude Code's notes, with where it would go.
public struct MemoryImportNote: Decodable, Hashable, Sendable {
    public var file: String
    /// feedback · project · reference · user
    public var type: String
    public var description: String
    public var tokens: Int
    /// The note it becomes.
    public var `as`: String
    /// Whether it goes into what all bots share.
    public var shared: Bool
    /// It came in before.
    public var imported: Bool
}

/// A note picked to import.
public struct MemoryImportPick: Encodable, Hashable, Sendable {
    public var folder: String
    public var file: String

    public init(folder: String, file: String) {
        self.folder = folder
        self.file = file
    }

    /// What the sheet checks at first: all but what came in before and, when the bot doesn't remember the person,
    /// what is about them.
    public static func defaults(_ sources: [MemoryImportSource], rememberPerson: Bool) -> Set<MemoryImportPick> {
        Set(sources.flatMap { source in
            source.notes
                .filter { !$0.imported && (rememberPerson || $0.type != "user") }
                .map { MemoryImportPick(folder: source.folder, file: $0.file) }
        })
    }
}

/// What an import brought in and what it skipped, with why.
public struct MemoryImportResult: Decodable, Hashable, Sendable {
    public struct Brought: Decodable, Hashable, Sendable {
        public var file: String
        public var `as`: String
        public var shared: Bool
    }
    public struct Skipped: Decodable, Hashable, Sendable {
        public var file: String
        public var reason: String

        /// The reason as the user reads it, an English key to translate.
        public var readable: String {
            switch reason {
            case "secret", "instruction", "hidden", "prompt_link": "Refused by the safety check"
            case "exists": "A note with that name exists"
            case "about_you": "This bot doesn't use what your bots share"
            default: "Couldn't import"
            }
        }
    }
    public var imported: [Brought]
    public var skipped: [Skipped]
}

extension HostClient {
    /// Makes `edit` in this bot's layer (`shared`: what all bots share).
    public func editMemory(botId: String, shared: Bool, _ edit: MemoryEdit) async throws -> MemoryEditResult {
        struct Body: Encodable {
            var botId: String
            var shared: Bool
            var old: String?
            var new: String?
            var to: String?
            var file: String?
            var base: String?
            var content: String?
            var description: String?
            var body: String?
            var version: Int64?
        }
        var body = Body(botId: botId, shared: shared)
        let method: String
        switch edit {
        case let .line(old, new, to):
            method = "editMemoryLine"
            (body.old, body.new, body.to) = (old, new, to)
        case let .note(file, base, description, text):
            method = "saveMemoryFile"
            (body.file, body.base, body.description, body.body) = (file, base, description, text)
        case let .content(file, base, content):
            method = "saveMemoryFile"
            (body.file, body.base, body.content) = (file, base, content)
        case let .rename(file, to, base):
            method = "renameMemoryFile"
            (body.file, body.to, body.base) = (file, to, base)
        case let .delete(file, base):
            method = "deleteMemoryFile"
            (body.file, body.base) = (file, base)
        case let .restore(file, version):
            method = "restoreMemoryFile"
            (body.file, body.version) = (file, version)
        }
        return try await call(method, body)
    }

    public func memoryImportSources(botId: String) async throws -> [MemoryImportSource] {
        struct Sources: Decodable { var sources: [MemoryImportSource] }
        let answer: Sources = try await call("memoryImportSources", ["botId": botId])
        return answer.sources
    }

    public func importMemory(botId: String, files: [MemoryImportPick]) async throws -> MemoryImportResult {
        struct Body: Encodable { var botId: String; var files: [MemoryImportPick] }
        return try await call("importMemory", Body(botId: botId, files: files))
    }
}

/// The first host that takes the memory edits (`editMemoryLine`, `saveMemoryFile`, …): older ones answer
/// `unknown method`, so the apps hide the edit menus there.
public let memoryEditHost = "2.58.3"

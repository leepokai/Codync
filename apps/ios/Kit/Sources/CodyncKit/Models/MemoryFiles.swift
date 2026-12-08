import Foundation

/// A long-form memory file: a Markdown note on one topic, as the host last recorded it.
public struct MemoryFile: Decodable, Identifiable, Hashable, Sendable {
    /// The bot whose folder holds it; nil for what all bots share.
    public var bot: String?
    public var name: String
    public var description: String?
    /// The hash a rename or delete is made over; empty once deleted.
    public var hash: String?
    public var tokens: Int
    public var deleted: Bool
    public var updatedAt: Int64

    public var id: String { name }
}

/// One layer's folder of files.
public struct MemoryFolder: Decodable, Hashable, Sendable {
    public var files: [MemoryFile]
    /// Where it is on the computer.
    public var folder: String
}

/// Both layers' files, with the cap the host marks.
public struct MemoryFiles: Decodable, Hashable, Sendable {
    public var yours: MemoryFolder
    public var bot: MemoryFolder
    /// Tokens one file may hold.
    public var cap: Int
}

/// One version of a file: who made it, why, and when.
public struct MemoryFileVersion: Decodable, Identifiable, Hashable, Sendable {
    public var id: Int64
    /// nil: the file was deleted.
    public var content: String?
    /// user · bot · dream · computer · imported · app
    public var author: String
    public var authorBot: String?
    /// edit · delete · restore · undo · dream
    public var cause: String
    public var at: Int64
}

/// A file as it is on disk now, with what its editor needs and its recent versions.
public struct MemoryFileDetail: Decodable, Hashable, Sendable {
    public var file: String
    public var shared: Bool
    /// nil when the file is gone.
    public var content: String?
    /// The hash to save over; nil when the file is gone.
    public var hash: String?
    /// A note's description and its body without the frontmatter.
    public var description: String?
    public var body: String?
    public var path: String
    public var versions: [MemoryFileVersion]?
}

extension HostClient {
    public func memoryFile(botId: String, file: String, shared: Bool) async throws -> MemoryFileDetail {
        struct Body: Encodable { var botId: String; var file: String; var shared: Bool }
        return try await call("memoryFile", Body(botId: botId, file: file, shared: shared))
    }
}

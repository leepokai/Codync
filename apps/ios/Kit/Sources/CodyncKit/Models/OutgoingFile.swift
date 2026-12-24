import Foundation

/// A file going out with the next message: picked in the composer, or shared from another app.
public struct OutgoingFile: Identifiable, Sendable {
    public let id: UUID
    public let name: String
    public let data: Data
    /// Already on the computer under `id` (a recalled message's file, `recallQueued`): sent again by that id, never
    /// uploaded. `data` holds its bytes only when this device has them (for the thumbnail).
    public let uploaded: Bool
    /// Its size when `data` doesn't hold it (`uploaded`).
    public let size: Int64?

    public init(id: UUID = UUID(), name: String, data: Data, uploaded: Bool = false, size: Int64? = nil) {
        self.id = id
        self.name = name
        self.data = data
        self.uploaded = uploaded
        self.size = size
    }

    /// Its size, also for a file whose bytes stayed on the computer.
    public var byteCount: Int64 { uploaded ? size ?? Int64(data.count) : Int64(data.count) }

    /// Anything larger is refused by the computer.
    public static let maxSize = 100 * 1024 * 1024

    /// Images the agents can't all read (HEIC, TIFF, BMP…) become JPEG, upright.
    public static func prepared(name: String, data: Data) -> OutgoingFile {
        let ext = (name as NSString).pathExtension.lowercased()
        guard ["heic", "heif", "tif", "tiff", "bmp"].contains(ext) || (ext.isEmpty && ImageData.isImage(data)),
              let jpeg = ImageData.jpeg(data) else { return OutgoingFile(name: name, data: data) }
        let base = (name as NSString).deletingPathExtension
        return OutgoingFile(name: (base.isEmpty ? "image" : base) + ".jpg", data: jpeg) // interface-text-ok: a file's name
    }

    /// A name for a file that came without one (pasted or dragged image data).
    public static func unnamed(_ ext: String) -> String {
        "pasted-\(Int(Date.now.timeIntervalSince1970)).\(ext)"
    }
}

/// A file of an unsent draft, kept as a copy named by its id (`SharedStore.Context.draftFilesFolder`).
public struct SavedDraftFile: Codable, Equatable, Sendable {
    public let id: UUID
    public let name: String
    /// On the computer already (`OutgoingFile.uploaded`), with its size.
    public let uploaded: Bool?
    public let size: Int64?

    public init(id: UUID, name: String, uploaded: Bool? = nil, size: Int64? = nil) {
        self.id = id
        self.name = name
        self.uploaded = uploaded
        self.size = size
    }
}

import CodyncKit
import Foundation
import ImageIO

/// The pictures in chats' rows: how large each one shows, known before it is drawn so its row keeps its height, and the
/// ones drawn lately, so a row that scrolls back into view has its picture at once.
@MainActor final class ChatPictures {
    static let shared = ChatPictures()

    /// The long side a row's picture is drawn at.
    static let rowPixels = 720

    private let drawn = NSCache<NSString, CGImage>()
    /// Nil for a picture whose file isn't here: the disk is asked once, then again once it is (`fetched`).
    private var sizes: [String: CGSize?] = [:]

    init() {
        // About 30 pictures at a row's size; the system empties it sooner when memory runs short.
        drawn.totalCostLimit = 64 * 1024 * 1024
    }

    /// The picture's size: as its message says it, else as it was drawn before, else from its file on this phone. Nil for
    /// one no computer or phone measured yet.
    func size(of source: ImageSource) -> CGSize? {
        if let size = source.pixels { return size }
        if let known = sizes[source.id] { return known }
        let size = BotStore.attachmentCache(source.id).flatMap { ImageData.size(of: $0) }
        sizes.updateValue(size, forKey: source.id)
        return size
    }

    /// `source`'s file came, for whatever shows it: a size its message doesn't say is in it now.
    func fetched(_ source: ImageSource) {
        if let known = sizes[source.id], known == nil { sizes.removeValue(forKey: source.id) }
    }

    func image(of source: ImageSource) -> CGImage? { drawn.object(forKey: source.id as NSString) }

    func keep(_ image: CGImage, of source: ImageSource) {
        drawn.setObject(image, forKey: source.id as NSString, cost: image.bytesPerRow * image.height)
        sizes[source.id] = CGSize(width: image.width, height: image.height)
    }
}

extension CGSize {
    /// Whether a picture of this size takes the place kept for one of `size` (scaling rounds to whole pixels).
    func hasShape(of size: CGSize) -> Bool {
        abs(width * size.height - size.width * height) <= max(width, height) + max(size.width, size.height)
    }
}

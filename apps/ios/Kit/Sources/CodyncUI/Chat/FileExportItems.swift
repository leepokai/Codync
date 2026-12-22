import CodyncKit
import UIKit

/// What the share sheet gets for a downloaded file: the file for every destination, and for a picture also the
/// picture itself, without which iOS never offers Save Image (Photos) for it.
enum FileExportItems {
    static func items(_ url: URL) -> [Any] {
        guard Attachment.isImage(url.lastPathComponent) else { return [url] }
        return [ExportFile(url: url), ExportPhoto(url: url)]
    }
}

/// The file, for every destination but Photos, which gets `ExportPhoto` instead so it isn't handed the picture twice.
final class ExportFile: NSObject, UIActivityItemSource {
    let url: URL

    init(url: URL) { self.url = url }

    func activityViewControllerPlaceholderItem(_ controller: UIActivityViewController) -> Any { url }

    func activityViewController(_ controller: UIActivityViewController,
                                itemForActivityType type: UIActivity.ActivityType?) -> Any? {
        type == .saveToCameraRoll ? nil : url
    }
}

/// The picture, for Photos only: its own bytes, so a GIF stays animated (a `UIImage` keeps only its first frame).
final class ExportPhoto: NSObject, UIActivityItemSource {
    let url: URL

    init(url: URL) { self.url = url }

    /// An image item is what makes iOS list Save Image.
    func activityViewControllerPlaceholderItem(_ controller: UIActivityViewController) -> Any {
        UIImage(contentsOfFile: url.path) ?? UIImage()
    }

    func activityViewController(_ controller: UIActivityViewController,
                                itemForActivityType type: UIActivity.ActivityType?) -> Any? {
        type == .saveToCameraRoll ? try? Data(contentsOf: url) : nil
    }
}

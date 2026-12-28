import CodyncKit
import LinkPresentation
import UIKit

/// What the share sheet gets for a downloaded file: the file itself, and for a picture one item that also stands for
/// the picture, without which iOS never offers Save Image (Photos) for it.
enum FileExportItems {
    static func items(_ url: URL) -> [Any] {
        Attachment.isImage(url.lastPathComponent) ? [ExportPicture(url: url)] : [url]
    }
}

/// A downloaded picture as one share sheet item (two would read "Save 2 Images" and save it twice): an image as its
/// placeholder, which makes iOS list Save Image, its own bytes for Photos, so a GIF stays animated (a `UIImage` keeps
/// only its first frame), and the file for every other destination.
final class ExportPicture: NSObject, UIActivityItemSource {
    let url: URL

    init(url: URL) { self.url = url }

    func activityViewControllerPlaceholderItem(_ controller: UIActivityViewController) -> Any {
        UIImage(contentsOfFile: url.path) ?? UIImage()
    }

    func activityViewController(_ controller: UIActivityViewController,
                                itemForActivityType type: UIActivity.ActivityType?) -> Any? {
        type == .saveToCameraRoll ? try? Data(contentsOf: url) : url
    }

    /// The sheet's header: the picture and its file name, as it shows a file shared alone (an image placeholder alone
    /// leaves it blank).
    func activityViewControllerLinkMetadata(_ controller: UIActivityViewController) -> LPLinkMetadata? {
        let metadata = LPLinkMetadata()
        metadata.title = url.lastPathComponent
        metadata.imageProvider = NSItemProvider(contentsOf: url)
        return metadata
    }
}

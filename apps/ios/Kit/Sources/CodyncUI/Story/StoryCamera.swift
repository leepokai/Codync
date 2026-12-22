#if DEBUG
import notify
import UIKit
import WebKit

/// Takes the pictures of a `UIStory` run when its UI test asks for one (apps/ios-screenshots). The app draws its own
/// windows instead of having the screen photographed, so what iOS lays over every app (the clock, the island, the
/// home indicator), which comes and goes by itself, is in no picture, and a long page fits in one.
@MainActor
enum StoryCamera {
    private enum Height {
        /// As the phone shows it: menus and dialogs belong where they opened.
        case screen
        /// As tall as the page is long.
        case page
    }

    /// How many drawings in a row are the same before nothing moves any more.
    private static let still = 4
    /// The tallest picture, in points: a texture has at most 16384 pixels a side.
    private static let tallest: CGFloat = 5400

    /// Draws `picture.png` into `folder` each time the test posts `.screen` or `.page`, and says `.taken`.
    static func listen(folder: URL) {
        // Pushes, sheets and menus are there at once, and leave no spring still settling when they look done.
        UIView.setAnimationsEnabled(false)
        for (name, height) in [("screen", Height.screen), ("page", .page)] {
            var token: Int32 = 0
            notify_register_dispatch("com.pokai.Codync.story.\(name)", &token, .main) { _ in
                Task { @MainActor in
                    do {
                        try await take(height, into: folder)
                    } catch {
                        UIStory.report("No picture: \(error)")
                    }
                    notify_post("com.pokai.Codync.story.taken")
                }
            }
        }
    }

    private static func take(_ height: Height, into folder: URL) async throws {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first,
              let window = scene.keyWindow ?? scene.windows.first else { return }
        let normal = window.frame.height
        if height == .page { try await fit(window, atLeast: normal) }
        try await stillPicture(of: scene).pngData()?.write(to: folder.appending(path: "picture.png"), options: .atomic)
        window.frame.size.height = normal
        try await nextFrame()
    }

    /// Makes `window` as tall as the page in front is long, so nothing of it is left to scroll to.
    private static func fit(_ window: UIWindow, atLeast normal: CGFloat) async throws {
        // Rows are measured as they come in, so the length is only known once they are all there.
        for _ in 0..<10 {
            guard let list = frontList(in: window) else { return }
            let (seen, was) = (list.bounds.height, window.frame.height)
            let length = min(max(was + list.hiddenHeight.rounded(.up), normal), tallest)
            guard length != was else { return }
            window.frame.size.height = length
            try await nextFrame()
            // A sheet of a set height doesn't grow with its window.
            guard list.bounds.height != seen else { return window.frame.size.height = normal }
        }
    }

    /// The tallest vertical scroll view of the page or sheet in front.
    private static func frontList(in window: UIWindow) -> UIScrollView? {
        var front = window.rootViewController
        while let next = front?.presentedViewController { front = next }
        return front?.viewIfLoaded?.descendants(UIScrollView.self).filter { $0.isScrollEnabled && !$0.isHidden && $0.window != nil }
            .max { $0.bounds.height < $1.bounds.height }
    }

    /// The windows once nothing on them moves.
    private static func stillPicture(of scene: UIWindowScene) async throws -> UIImage {
        var (last, same) = (draw(scene), 1)
        var loaded: Set<WKWebView> = []
        while same < still {
            try await nextFrame()
            for page in scene.windows.flatMap({ $0.descendants(WKWebView.self) }) where loaded.insert(page).inserted {
                try await show(page)
                same = 0
            }
            let next = draw(scene)
            same = next.isSame(as: last) ? same + 1 : 1
            last = next
        }
        return last
    }

    /// Waits until a web page is loaded and drawn: another process does both, in its own time.
    private static func show(_ page: WKWebView) async throws {
        while page.isLoading { try await nextFrame() }
        _ = try await page.takeSnapshot(configuration: nil)
    }

    private static func draw(_ scene: UIWindowScene) -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = scene.screen.scale
        format.opaque = true
        format.preferredRange = .standard
        let windows = scene.windows.filter { !$0.isHidden }.sorted { $0.windowLevel < $1.windowLevel }
        let bounds = windows.reduce(CGRect.null) { $0.union($1.frame) }
        return UIGraphicsImageRenderer(bounds: bounds, format: format).image { _ in
            // What is on the screen now: having it updated first changes the glass by a shade.
            for window in windows { window.drawHierarchy(in: window.frame, afterScreenUpdates: false) }
        }
    }

    /// Lets what just changed be laid out, sent to the screen and drawn.
    private static func nextFrame() async throws {
        CATransaction.flush()
        try await Task.sleep(for: .milliseconds(40)) // sleep-ok: how often the waits here look
    }
}

private extension UIScrollView {
    /// How much of its content doesn't fit; negative when there is room left.
    var hiddenHeight: CGFloat { contentSize.height + adjustedContentInset.top + adjustedContentInset.bottom - bounds.height }
}

private extension UIView {
    func descendants<Kind: UIView>(_ kind: Kind.Type) -> [Kind] { subviews.flatMap { [$0 as? Kind].compactMap(\.self) + $0.descendants(kind) } }
}

private extension UIImage {
    func isSame(as other: UIImage) -> Bool {
        guard let mine = cgImage, let its = other.cgImage, mine.width == its.width, mine.height == its.height else { return false }
        return mine.dataProvider?.data == its.dataProvider?.data
    }
}
#endif

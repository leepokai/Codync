#if DEBUG
import notify
import UIKit
import WebKit

/// Takes the pictures of a `UIStory` run when its UI test asks for one (apps/ios-screenshots). The app draws its own
/// windows instead of having the screen photographed, so what iOS lays over every app (the clock, the island, the
/// home indicator), which comes and goes by itself, is in no picture, and a long page fits in one.
@MainActor
enum StoryCamera {
    /// What the test asks for, as `com.pokai.Codync.story.<it>`.
    private enum Request: String, CaseIterable {
        /// The picture of what the phone shows: menus and dialogs belong where they opened.
        case screen
        /// The picture of the page in front, as tall as it is long; a very long one goes on in further pictures.
        case page
        /// The app as it opens, on the phone that has the story's computers or on a new one.
        case reopen, new
    }

    /// How many drawings in a row are the same before nothing moves any more.
    private static let still = 4
    /// The tallest picture, in points: a drawing of more than 8192 pixels a side comes out black in the simulator.
    private static let tallest: CGFloat = 2730

    /// Does what the test asks, a picture going to `picture.png` in `folder` (and `picture-2.png`…), and says `.done`.
    static func listen(folder: URL, reopen: @escaping @MainActor () -> AccountStore) {
        // Pushes, sheets and menus are there at once, and leave no spring still settling when they look done.
        UIView.setAnimationsEnabled(false)
        for request in Request.allCases {
            var token: Int32 = 0
            notify_register_dispatch("com.pokai.Codync.story.\(request.rawValue)", &token, .main) { _ in
                Task { @MainActor in
                    do {
                        try await answer(request, folder: folder, reopen: reopen)
                    } catch {
                        UIStory.report("No picture: \(error)")
                    }
                    notify_post("com.pokai.Codync.story.done")
                }
            }
        }
    }

    private static func answer(_ request: Request, folder: URL, reopen: () -> AccountStore) async throws {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first,
              let window = scene.keyWindow ?? scene.windows.first else { return UIStory.report("No picture: the app has no window") }
        switch request {
        case .reopen, .new:
            UIStory.phone = request == .new ? .new : .paired
            window.rootViewController?.dismiss(animated: false)
            let accounts = reopen()
            // A row that has yet to come moves the others under the test's finger.
            while !accounts.computersBehind.isEmpty { try await nextFrame() }
        case .page:
            let normal = window.frame.height
            try await fit(window, atLeast: normal)
            let list = frontList(in: window)
            var number = 1
            repeat {
                try await takePicture(of: scene, to: folder.appending(path: number == 1 ? "picture.png" : "picture-\(number).png"))
                number += 1
            } while list?.turnPage() == true
            window.frame.size.height = normal
        case .screen:
            try await takePicture(of: scene, to: folder.appending(path: "picture.png"))
        }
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

    /// The picture of the windows once nothing on them moves.
    private static func takePicture(of scene: UIWindowScene, to file: URL) async throws {
        var (last, same) = (draw(scene), 1)
        while same < still {
            try await nextFrame()
            let next = draw(scene)
            same = next.isSame(as: last) && scene.windows.flatMap({ $0.descendants(WKWebView.self) }).allSatisfy(isShown) ? same + 1 : 1
            last = next
        }
        try last.pngData()?.write(to: file, options: .atomic)
    }

    private static let shownPages = NSHashTable<WKWebView>.weakObjects()

    /// Whether a web page is loaded and drawn: another process does both, in its own time.
    private static func isShown(_ page: WKWebView) -> Bool {
        if !page.isLoading, !shownPages.contains(page) { page.takeSnapshot(with: nil) { _, _ in shownPages.add(page) } }
        return shownPages.contains(page)
    }

    private static func draw(_ scene: UIWindowScene) -> UIImage {
        let windows = scene.windows.filter { !$0.isHidden }.sorted { $0.windowLevel < $1.windowLevel }
        let bounds = windows.reduce(CGRect.null) { $0.union($1.frame) }
        func image(of draw: () -> Void) -> UIImage {
            let format = UIGraphicsImageRendererFormat()
            format.scale = scene.screen.scale
            format.preferredRange = .standard
            return UIGraphicsImageRenderer(bounds: bounds, format: format).image { _ in draw() }
        }
        // As they are on the screen: having them updated for the picture changes the glass by a shade.
        let drawn = windows.map { window in image { window.drawHierarchy(in: window.frame, afterScreenUpdates: false) } }
        // Each by itself first: a window drawn on top of another blackens what shows through it.
        return drawn.count == 1 ? drawn[0] : image { drawn.forEach { $0.draw(in: bounds) } }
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

    /// Scrolls on to what comes after what it shows; false when it is at its end.
    func turnPage() -> Bool {
        let end = contentSize.height + adjustedContentInset.bottom - bounds.height
        guard contentOffset.y < end - 1 else { return false }
        contentOffset.y = min(contentOffset.y + bounds.height - adjustedContentInset.top - adjustedContentInset.bottom, end)
        return true
    }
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

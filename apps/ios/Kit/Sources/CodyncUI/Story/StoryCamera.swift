#if DEBUG
import notify
import UIKit
import UserNotifications
import WebKit

/// Takes the pictures of a `UIStory` run when its UI test asks for one (apps/ios-screenshots). The app draws its own
/// windows instead of having the screen photographed, so what iOS lays over every app (the clock, the island, the
/// home indicator), which comes and goes by itself, is in no picture, and a long page fits in one.
@MainActor
enum StoryCamera {
    /// What the test asks for, as `com.pokai.Codync.story.<it>`.
    private enum Request: String, CaseIterable {
        /// No picture yet: only that iOS answers the app, as `stillPicture` needs it to.
        case ready
        /// The picture of what the phone shows: menus and dialogs belong where they opened.
        case screen
        /// The picture of the page in front, as tall as it is long; a very long one goes on in further pictures.
        case page
        /// The app as it opens, on the phone that has the story's computers or on a new one.
        case reopen, new
    }

    /// How many drawings in a row are the same before nothing moves any more.
    private static let still = 4
    /// The most pixels a side a drawing can have: a larger one comes out black in the simulator.
    private static let largest: CGFloat = 8192
    /// How tall a window gets for a page that is only measured, in points.
    private static let longest: CGFloat = 8192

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
                        UIStory.report("No picture: \(error)") // interface-text-ok: the screenshot script reads it
                    }
                    notify_post("com.pokai.Codync.story.done")
                }
            }
        }
    }

    private static func answer(_ request: Request, folder: URL, reopen: () -> AccountStore) async throws {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first,
              let window = scene.keyWindow ?? scene.windows.first else { return UIStory.report("No picture: the app has no window") }
        guard UIAccessibility.isReduceMotionEnabled else { return UIStory.report("No picture: Reduce Motion is off") }
        guard purgeRenderServer != nil else { return UIStory.report("No picture: this iOS has no CARenderServerPurgeServer") }
        switch request {
        case .ready:
            _ = await UNUserNotificationCenter.current().notificationSettings()
        case .reopen, .new:
            UIStory.phone = request == .new ? .new : .paired
            window.rootViewController?.dismiss(animated: false)
            let accounts = reopen()
            // A row that has yet to come moves the others under the test's finger.
            while !accounts.computersBehind.isEmpty { try await nextFrame() }
        case .page where TextRuler.isMeasuring, .screen where TextRuler.isMeasuring:
            try await measure(window, in: scene, whole: request == .page, to: folder)
        case .page:
            let heights = window.frame.height...tallest(on: scene)
            var picture: UIImage
            _ = try await fit(window, heights)
            // What was still to come may have made the page longer.
            repeat { picture = try await stillPicture(of: scene) } while try await fit(window, heights)
            try write(picture, to: folder.appending(path: "picture.png"))
            try await drawRest(of: window, to: folder, as: "picture") { try await stillPicture(of: scene) }
            window.frame.size.height = heights.lowerBound
        case .screen:
            try await write(stillPicture(of: scene), to: folder.appending(path: "picture.png"))
        }
        try await nextFrame()
    }

    /// How tall a window can be, in points, and still be drawn.
    private static func tallest(on scene: UIWindowScene) -> CGFloat { (largest / scene.screen.scale).rounded(.down) }

    /// Writes what follows the part of the page in front that shows, as `draw` draws it, to `<name>-2.png` and on.
    private static func drawRest(of window: UIWindow, to folder: URL, as name: String, draw: () async throws -> UIImage) async throws {
        guard let list = frontList(in: window) else { return }
        let start = list.contentOffset
        var number = 2
        while list.turnPage() {
            try await write(draw(), to: folder.appending(path: "\(name)-\(number).png"))
            number += 1
        }
        list.contentOffset = start
    }

    /// Has the texts of a page (`whole`), or of what the phone shows, measured in every look (`TextRuler`). What is wrong
    /// goes to `picture.txt` in `folder`, and the pictures of each look in which something is beside it.
    private static func measure(_ window: UIWindow, in scene: UIWindowScene, whole: Bool, to folder: URL) async throws {
        let own = window.frame.size
        var problems: [String] = []
        for look in TextRuler.looks {
            window.frame.size.width = look.width ?? own.width
            window.traitOverrides.preferredContentSizeCategory = look.text
            var last: TextRuler?, texts = TextRuler(scene.windows, text: look.text)
            while last != texts {
                if whole { _ = try await fit(window, own.height...longest) }
                try await nextFrame()
                (last, texts) = (texts, TextRuler(scene.windows, text: look.text))
            }
            let found = texts.problems
            problems += found.map { "\(look.name): \($0)" }
            if !found.isEmpty {
                if whole { _ = try await fit(window, own.height...tallest(on: scene)) }
                try write(draw(scene, scale: 1), to: folder.appending(path: "picture-\(look.name).png"))
                try await drawRest(of: window, to: folder, as: "picture-\(look.name)") {
                    try await nextFrame()
                    return draw(scene, scale: 1)
                }
            }
            window.frame.size = own
        }
        window.traitOverrides.remove(UITraitPreferredContentSizeCategory.self)
        try problems.joined(separator: "\n").write(to: folder.appending(path: "picture.txt"), atomically: true, encoding: .utf8)
    }

    /// Makes `window` as tall as the page in front is long, within `heights`, so nothing of it is left to scroll to; false
    /// when it was.
    private static func fit(_ window: UIWindow, _ heights: ClosedRange<CGFloat>) async throws -> Bool {
        let before = window.frame.height
        // Rows are measured as they come in, so the length is only known once they are all there.
        for _ in 0..<10 {
            guard let list = frontList(in: window) else { break }
            let (seen, was) = (list.bounds.height, window.frame.height)
            // A hair over is only how its rows were added up.
            let length = min(max(was + (list.hiddenHeight - 0.01).rounded(.up), heights.lowerBound), heights.upperBound)
            guard length != was else { break }
            window.frame.size.height = length
            try await nextFrame()
            // A sheet of a set height doesn't grow with its window.
            if list.bounds.height == seen {
                window.frame.size.height = heights.lowerBound
                break
            }
        }
        return window.frame.height != before
    }

    /// The scroll view that shows the most of the page or sheet in front: the drawer's list while it is open, never while it
    /// is closed.
    private static func frontList(in window: UIWindow) -> UIScrollView? {
        var front = window.rootViewController
        while let next = front?.presentedViewController { front = next }
        return front?.viewIfLoaded?.descendants(UIScrollView.self).filter { $0.isScrollEnabled && !$0.isHidden && $0.window != nil }
            .max { $0.shownArea(in: window) < $1.shownArea(in: window) }
    }

    /// The picture of the windows once nothing on them moves.
    private static func stillPicture(of scene: UIWindowScene) async throws -> UIImage {
        // A long menu shows its scroll bar as it opens, for a while.
        for list in scene.windows.flatMap({ $0.descendants(UIScrollView.self) }) { list.showsVerticalScrollIndicator = false }
        // iOS answers in turn: once it has said this, it has also answered the page that asked before.
        _ = await UNUserNotificationCenter.current().notificationSettings()
        var (last, same) = (draw(scene), 1)
        while same < still {
            try await nextFrame()
            let next = draw(scene)
            same = next.isSame(as: last) && scene.windows.flatMap({ $0.descendants(WKWebView.self) }).allSatisfy(isShown) ? same + 1 : 1
            last = next
        }
        return last
    }

    private enum CaptureError: Error { case reduceMotionDisabled }

    private static func write(_ picture: UIImage, to file: URL) throws {
        // One page request can span several captures, each separated by awaits.
        guard UIAccessibility.isReduceMotionEnabled else { throw CaptureError.reduceMotionDisabled }
        try picture.pngData()?.write(to: file, options: .atomic)
    }

    private static let shownPages = NSHashTable<WKWebView>.weakObjects()

    /// Whether a web page is loaded and drawn: another process does both, in its own time.
    private static func isShown(_ page: WKWebView) -> Bool {
        if !page.isLoading, !shownPages.contains(page) { page.takeSnapshot(with: nil) { _, _ in shownPages.add(page) } }
        return shownPages.contains(page)
    }

    /// Has iOS's render server let go of the textures it keeps to draw into. It takes any free one that is large enough,
    /// and glass comes out a shade different by its size: a picture would show what was on the screen before.
    private static let purgeRenderServer: (@convention(c) (mach_port_t) -> Void)? = dlsym(dlopen(nil, RTLD_NOW), "CARenderServerPurgeServer")
        .map { unsafeBitCast($0, to: (@convention(c) (mach_port_t) -> Void).self) }

    private static func draw(_ scene: UIWindowScene, scale: CGFloat? = nil) -> UIImage {
        purgeRenderServer?(0)
        let windows = scene.windows.filter { !$0.isHidden }.sorted { $0.windowLevel < $1.windowLevel }
        let bounds = windows.reduce(CGRect.null) { $0.union($1.frame) }
        func image(of draw: () -> Void) -> UIImage {
            let format = UIGraphicsImageRendererFormat()
            format.scale = scale ?? scene.screen.scale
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
        // On a busy Mac what the app has yet to do may wait longer than that: this comes after it.
        await Task.detached(priority: .low) {}.value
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
    /// How much of it can be seen; none while it, or something it lies in, is clear.
    func shownArea(in window: UIWindow) -> CGFloat {
        guard sequence(first: layer, next: \.superlayer).allSatisfy({ $0.opacity > 0 && !$0.isHidden }) else { return 0 }
        let shown = convert(bounds, to: window).intersection(window.bounds)
        return shown.width * shown.height
    }

    func descendants<Kind: UIView>(_ kind: Kind.Type) -> [Kind] { subviews.flatMap { [$0 as? Kind].compactMap(\.self) + $0.descendants(kind) } }
}

private extension UIImage {
    func isSame(as other: UIImage) -> Bool {
        guard let mine = cgImage, let its = other.cgImage, mine.width == its.width, mine.height == its.height else { return false }
        return mine.dataProvider?.data == its.dataProvider?.data
    }
}
#endif

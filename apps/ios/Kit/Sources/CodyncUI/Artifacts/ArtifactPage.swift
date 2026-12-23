import os
import UIKit
import WebKit

/// An artifact's page in its viewer: it fills the screen, and nothing of it is out of reach under what lies over its
/// edges (the sheet's bar, the message box or the button it folds into, the keyboard).
///
/// WebKit is told of the bar, as an obscured inset, and starts the page below it. The bottom is the page's own to keep
/// clear, with the script every app runs in it (`Resources/ArtifactPage/artifact-page.js`): WebKit hands the page no taps
/// where it knows it covered, and beside the button the page shows.
final class ArtifactPage: WKWebView {
    /// What lies over the page in its viewer.
    struct Cover: Equatable {
        /// How much of each edge is covered.
        let edges: UIEdgeInsets
        /// How much of the bottom the screen itself takes, below the message box: the Home indicator, or a keyboard.
        let ground: CGFloat
    }

    /// Nil in the chat card's preview, where nothing lies over the page.
    var cover: Cover? {
        didSet { if let cover, cover != oldValue { fit(cover) } }
    }
    /// How much of its end the page itself keeps clear, in CSS pixels.
    private var bottom = 0
    private let scripts = WKUserContentController()

    init() {
        let configuration = WKWebViewConfiguration()
        configuration.userContentController = scripts
        super.init(frame: .zero, configuration: configuration)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("Made in code only") }

    func load(_ html: String, at origin: URL?) {
        scripts.removeAllUserScripts()
        scripts.addUserScript(Self.viewport)
        if cover != nil {
            scripts.addUserScript(WKUserScript(source: "(\(Self.script))(0, \(bottom))", injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
        loadHTMLString(html, baseURL: origin)
    }

    /// Says to the page how much of its end to keep clear: as that changes, and once the page has loaded, since what it was
    /// told while it still loaded went nowhere.
    func tellBottom() {
        guard cover != nil else { return }
        evaluateJavaScript("postMessage('codync-bottom:\(bottom)', '*')")
    }

    /// None in the viewer, where `cover` is all there is: a page's `env(safe-area-inset-bottom)` would clear the Home
    /// indicator a second time.
    override var safeAreaInsets: UIEdgeInsets { cover == nil ? super.safeAreaInsets : .zero }

    private func fit(_ cover: Cover) {
        let covered = cover.edges
        var known = UIEdgeInsets(top: covered.top, left: covered.left, bottom: 0, right: covered.right)
        obscuredContentInsets = known
        // Without these an `lvh` takes in what the bar covers.
        setMinimumViewportInset(known, maximumViewportInset: known)

        // The keyboard of a field in the page: the scroll view makes the room for it, and the page keeps its layout. WebKit
        // scrolls to the field by where it was as it was tapped, and a page as tall as its window would shrink meanwhile
        // and take the field along.
        let typing = cover.ground > super.safeAreaInsets.bottom && scrollView.subviews.contains(where: \.isFirstResponder)
        if typing {
            known.bottom = max(covered.bottom - CGFloat(bottom), 0)
        } else {
            bottom = Int(covered.bottom.rounded())
        }
        // WebKit's own room for that keyboard would stay when the message box takes the keyboard over.
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.contentInset = known
        scrollView.verticalScrollIndicatorInsets = UIEdgeInsets(top: covered.top, left: 0, bottom: covered.bottom, right: 0)
        tellBottom()
    }

    private static let log = Logger(subsystem: "com.pokai.Codync", category: "ArtifactPage")

    /// The page script; without it the page still shows, but its end can lie under the box.
    private static let script: String = {
        do {
            guard let url = Bundle.module.url(forResource: "artifact-page", withExtension: "js", subdirectory: "ArtifactPage") else {
                throw CocoaError(.fileNoSuchFile)
            }
            return try String(contentsOf: url, encoding: .utf8)
        } catch {
            log.error("artifact-page.js failed to load: \(error, privacy: .public)")
            return "() => {}"
        }
    }()

    /// An artifact written without a viewport would lay out 980 points wide and show tiny on a phone.
    private static let viewport = WKUserScript(source: """
        if (!document.querySelector('meta[name="viewport"]')) {
          const meta = document.createElement('meta');
          meta.name = 'viewport';
          meta.content = 'width=device-width, initial-scale=1';
          document.head.appendChild(meta);
        }
        """, injectionTime: .atDocumentEnd, forMainFrameOnly: true)
}

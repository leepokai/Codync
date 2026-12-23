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
    /// How much of each edge is covered; nil in the chat card's preview, where nothing is.
    var covered: UIEdgeInsets? {
        didSet { if covered != oldValue { fit() } }
    }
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
        if let bottom {
            scripts.addUserScript(WKUserScript(source: "(\(Self.script))(0, \(bottom))", injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
        loadHTMLString(html, baseURL: origin)
    }

    /// Says to the page how much of its end is covered now: as that changes, and once the page has loaded, since what it
    /// was told while it still loaded went nowhere.
    func tellCovered() {
        guard let bottom else { return }
        evaluateJavaScript("postMessage('codync-bottom:\(bottom)', '*')")
    }

    /// None at the page's end, or WebKit would end the page's window (what `height: 100%` measures) above the Home indicator.
    override var safeAreaInsets: UIEdgeInsets {
        var insets = super.safeAreaInsets
        if covered != nil { insets.bottom = 0 }
        return insets
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        fit()
    }

    /// In CSS pixels.
    private var bottom: Int? { covered.map { Int($0.bottom.rounded()) } }

    private func fit() {
        guard let covered else { return }
        let known = UIEdgeInsets(top: covered.top, left: covered.left, bottom: 0, right: covered.right)
        obscuredContentInsets = known
        // Without these an `lvh` takes in what the bar covers.
        setMinimumViewportInset(known, maximumViewportInset: known)
        // To these the scroll view adds the safe area, and the keyboard of a field in the page.
        let safe = super.safeAreaInsets
        scrollView.contentInset = UIEdgeInsets(top: covered.top - safe.top, left: covered.left - safe.left, bottom: -safe.bottom, right: covered.right - safe.right)
        scrollView.verticalScrollIndicatorInsets.bottom = covered.bottom - safe.bottom
        tellCovered()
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

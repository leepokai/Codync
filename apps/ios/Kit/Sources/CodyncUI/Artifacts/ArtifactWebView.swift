import CodyncKit
import SwiftUI
import UIKit
import WebKit

/// An artifact's HTML in a web view of its own: its scripts run, nothing of the app is reachable from it, and what it
/// opens goes to the browser. Each artifact has an origin of its own, so what it keeps (a tracker's ticks) stays its own.
struct ArtifactWebView: UIViewRepresentable {
    let artifactId: String
    let html: ArtifactCache.HTML
    /// In the viewer, which its page fills: how much of each edge something lies over. None in the chat card's preview,
    /// which takes no touches and opens nothing.
    var covered: EdgeInsets?

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> ArtifactPage {
        let view = ArtifactPage()
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        // In the viewer the page scrolls under the sheet's bar, softly, as the chat does under its own.
        view.scrollView.topEdgeEffect.style = .soft
        return view
    }

    func updateUIView(_ view: ArtifactPage, context: Context) {
        let coordinator = context.coordinator
        coordinator.interactive = covered != nil
        view.isUserInteractionEnabled = covered != nil
        // WebKit throws on an inset below zero.
        view.covered = covered.map { UIEdgeInsets(top: max($0.top, 0), left: max($0.leading, 0), bottom: max($0.bottom, 0), right: max($0.trailing, 0)) }
        let origin = Self.origin(artifactId)
        let shown = "\(artifactId)@\(html.updatedAt)"
        guard coordinator.shown != shown else { return }
        coordinator.shown = shown
        coordinator.origin = origin?.host
        view.load(html.text, at: origin)
    }

    /// Never resolves: relative links go nowhere, and the artifact gets an origin to keep its storage under.
    static func origin(_ artifactId: String) -> URL? {
        URL(string: "https://\(artifactId.lowercased()).artifact.codync.invalid/")
    }

    @MainActor final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        var interactive = true
        var shown: String?
        var origin: String?

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
            decisionHandler(policy(for: action))
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation?) {
            (webView as? ArtifactPage)?.tellCovered()
        }

        /// The artifact's own document (its #anchors too) and the frames it embeds load here; a link the user follows
        /// goes to the browser instead, and the artifact sending itself elsewhere goes nowhere.
        private func policy(for action: WKNavigationAction) -> WKNavigationActionPolicy {
            guard let url = action.request.url else { return .cancel }
            if (origin != nil && url.host == origin) || url.scheme == "about" { return .allow }
            let followed = action.navigationType == .linkActivated
            if action.targetFrame?.isMainFrame == false, !followed { return .allow }
            if followed { leave(to: url) }
            return .cancel
        }

        /// `target="_blank"` and `window.open` (WebKit lets a script open one only from a tap).
        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            if let url = action.request.url { leave(to: url) }
            return nil
        }

        /// Web, mail and phone links only, as on Android: another app's scheme goes nowhere.
        private func leave(to url: URL) {
            guard interactive, let scheme = url.scheme?.lowercased(), ["http", "https", "mailto", "tel"].contains(scheme)
            else { return }
            UIApplication.shared.open(url)
        }
    }
}

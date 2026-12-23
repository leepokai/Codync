import UIKit
import WebKit

/// An artifact's page in its viewer: it fills the screen, and nothing of it is out of reach under what lies over its
/// edges (the sheet's bar, the message box or the button it folds into, the keyboard).
///
/// Given those as obscured insets, WebKit starts the page below the bar, measures `100%` and `dvh` of its height between
/// them, and keeps there what the page pins to its window, live as the box grows. The rest is `fitting`, a script in the
/// page. The desktop and Android have no such insets and do all of it in the page (`artifact-viewer-inset.ts`).
final class ArtifactPage: WKWebView {
    /// How much of each edge is covered; nil in the chat card's preview, where nothing is.
    var covered: UIEdgeInsets? {
        didSet { if covered != oldValue { fit() } }
    }

    init(covered: Bool) {
        let configuration = WKWebViewConfiguration()
        configuration.userContentController.addUserScript(Self.viewport)
        if covered { configuration.userContentController.addUserScript(Self.fitting) }
        super.init(frame: .zero, configuration: configuration)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("Made in code only") }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        fit()
    }

    private func fit() {
        guard let covered else { return }
        obscuredContentInsets = covered
        // The largest viewport takes in what the box covers and the live one doesn't: `lvh` less `dvh` tells the page.
        setMinimumViewportInset(UIEdgeInsets(top: covered.top, left: covered.left, bottom: 0, right: covered.right),
                                maximumViewportInset: covered)
        // The page's own room at its end reaches the screen's edge, so the scroll view adds none for the Home indicator.
        scrollView.contentInset.bottom = -safeAreaInsets.bottom
        scrollView.verticalScrollIndicatorInsets.bottom = covered.bottom - safeAreaInsets.bottom
    }

    /// An artifact written without a viewport would lay out 980 points wide and show tiny on a phone.
    private static let viewport = WKUserScript(source: """
        if (!document.querySelector('meta[name="viewport"]')) {
          const meta = document.createElement('meta');
          meta.name = 'viewport';
          meta.content = 'width=device-width, initial-scale=1';
          document.head.appendChild(meta);
        }
        """, injectionTime: .atDocumentEnd, forMainFrameOnly: true)

    /// What WebKit leaves to the page:
    /// - Room at its end for what covers it. It is the root's padding, so the page's background runs on under the box; as
    ///   an inset of the scroll view it would be a band of one color. What overflows a root of a fixed height
    ///   (`html, body { height: 100% }`) gets the same room from `end`, a box after the content.
    /// - A `vh` measures the whole view, so a page as tall as its window (`100vh`) would lose its last row under the box:
    ///   it becomes `dvh`. Styles from another origin can't be read, so theirs stay as they are.
    private static let fitting = WKUserScript(source: #"""
        (() => {
          const root = document.documentElement
          const room = new CSSStyleSheet()
          room.replaceSync('html{--codync-end:calc(100lvh - 100dvh);box-sizing:content-box!important;padding-bottom:var(--codync-end)!important}')
          document.adoptedStyleSheets = [room]
          const read = new WeakMap()
          const end = document.createElement('div')
          end.style.cssText = 'position:absolute;left:0;width:1px;height:var(--codync-end);visibility:hidden;pointer-events:none'
          let frame = 0
          const units = (style) => {
            if (!/[0-9][ls]?vh/.test(style.cssText)) return
            for (const prop of [...style]) {
              const value = style.getPropertyValue(prop)
              const live = value.replace(/(?<![a-zA-Z0-9_-])(-?[0-9.]+)[ls]?vh(?![a-z])/g, '$1dvh')
              if (live !== value) style.setProperty(prop, live, style.getPropertyPriority(prop))
            }
          }
          const rules = (list) => {
            for (const rule of list) {
              if (rule.style) units(rule.style)
              if (rule.cssRules) rules(rule.cssRules)
            }
          }
          const extend = () => {
            if (!document.body) return
            const content = document.compatMode === 'CSS1Compat' ? document.body : root
            const padded = content === root && root.scrollHeight <= root.offsetHeight
            const at = padded ? 0 : Math.round(content.getBoundingClientRect().top + scrollY + content.scrollHeight)
            if (end.isConnected && end.at === at) return
            root.append(end)
            end.style.top = (end.at = at) + 'px'
          }
          const check = () => {
            frame = 0
            for (const sheet of document.styleSheets) {
              let list
              try { list = sheet.cssRules } catch { continue }
              if (read.get(sheet) === list.length) continue
              read.set(sheet, list.length)
              rules(list)
            }
            for (const el of document.querySelectorAll('[style*="vh"]')) units(el.style)
            extend()
            observer.takeRecords()
          }
          const later = () => { frame ||= requestAnimationFrame(check) }
          const observer = new MutationObserver(later)
          observer.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style', 'open'] })
          addEventListener('scroll', later, { passive: true })
          for (const event of ['resize', 'DOMContentLoaded', 'load']) addEventListener(event, later)
        })()
        """#, injectionTime: .atDocumentStart, forMainFrameOnly: true)
}

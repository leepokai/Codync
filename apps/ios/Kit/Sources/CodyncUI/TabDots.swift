import CodyncKit
import SwiftUI
import UIKit

/// The tab dot's diameter, in points: a refined unread dot at the icon's corner (docs/design/notification-dots.md).
/// It is the badge's text, a `●` set at this font size (the glyph's circle is about 0.8 of it), on a clear badge: the
/// system bar draws every badge at its own large size whatever its font, so its fill can't be the dot.
private let dotFontSize: CGFloat = 10

public extension TabContent {
    /// Marks the tab with `dot`, none when all is seen; `tabDots` colours it.
    func tabDot(_ dot: NotificationDot?) -> some TabContent<TabValue> {
        badge(dot == nil ? nil : Text(verbatim: "●"))
    }
}

public extension View {
    /// Draws the system tab bar's dots (`tabDot`) by the tab's place in the bar: the dot's ink, amber or coral, small.
    /// A dot is the bar item's badge, so its look is the item's own (`UITabBarItem.badgeColor` and badge text
    /// attributes, and what VoiceOver says, `accessibilityValue`), which SwiftUI's `badge` leaves as it is.
    func tabDots(_ dots: [Int: NotificationDot?]) -> some View {
        background(TabDots(dots: dots).frame(width: 0, height: 0).accessibilityHidden(true))
    }
}

private struct TabDots: UIViewRepresentable {
    let dots: [Int: NotificationDot?]

    func makeUIView(context: Context) -> Painter { Painter() }

    func updateUIView(_ view: Painter, context: Context) {
        view.dots = dots
    }

    /// Paints the bar's dots once it is in a window, and again whenever they change.
    final class Painter: UIView {
        var dots: [Int: NotificationDot?] = [:] {
            didSet { apply() }
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            apply()
        }

        private func apply() {
            // After this update lands: the bar's items exist (and carry the new badges) once it has.
            Task { @MainActor [weak self] in
                guard let self, let items = Self.tabBar(from: window?.rootViewController)?.tabBar.items else { return }
                for (index, dot) in dots where items.indices.contains(index) {
                    Self.paint(items[index], dot)
                }
            }
        }

        /// The badge's fill clear, its `●` the dot.
        private static func paint(_ item: UITabBarItem, _ dot: NotificationDot?) {
            item.badgeColor = .clear
            let attributes: [NSAttributedString.Key: Any] = [
                .foregroundColor: dot.map { UIColor($0.color) } ?? UIColor.clear,
                .font: UIFont.systemFont(ofSize: dotFontSize),
            ]
            for state in [UIControl.State.normal, .selected] {
                item.setBadgeTextAttributes(attributes, for: state)
            }
            // The badge's `●` says nothing: VoiceOver hears what the dot means.
            item.accessibilityValue = dot.map { L10n.tr($0.label) }
        }

        private static func tabBar(from controller: UIViewController?) -> UITabBarController? {
            guard let controller else { return nil }
            if let bar = controller as? UITabBarController { return bar }
            return controller.children.lazy.compactMap { tabBar(from: $0) }.first
        }
    }
}

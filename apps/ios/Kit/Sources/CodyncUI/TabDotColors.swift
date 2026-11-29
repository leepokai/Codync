import CodyncKit
import SwiftUI
import UIKit

public extension View {
    /// Colours the system tab bar's dots by the tab's place in the bar: the dot's ink, amber or coral. A dot is the
    /// tab's `badge` with empty text, which the bar draws as a dot with no number; its colour is the bar item's own
    /// (`UITabBarItem.badgeColor`, and what VoiceOver says, `accessibilityValue`), which SwiftUI's `badge` leaves as
    /// it is.
    func tabDotColors(_ dots: [Int: NotificationDot?]) -> some View {
        background(TabDotColors(dots: dots).frame(width: 0, height: 0).accessibilityHidden(true))
    }
}

private struct TabDotColors: UIViewRepresentable {
    let dots: [Int: NotificationDot?]

    func makeUIView(context: Context) -> Tinter { Tinter() }

    func updateUIView(_ view: Tinter, context: Context) {
        view.dots = dots
    }

    /// Colours the bar once it is in a window, and again whenever the dots change.
    final class Tinter: UIView {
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
                    items[index].badgeColor = dot.map { UIColor($0.color) }
                    // An empty badge says nothing: VoiceOver hears what the dot means.
                    items[index].accessibilityValue = dot.map { L10n.tr($0.label) }
                }
            }
        }

        private static func tabBar(from controller: UIViewController?) -> UITabBarController? {
            guard let controller else { return nil }
            if let bar = controller as? UITabBarController { return bar }
            return controller.children.lazy.compactMap { tabBar(from: $0) }.first
        }
    }
}

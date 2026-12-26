import SwiftUI
import Testing
@testable import CodyncUI

private let safe = CGRect(x: 0, y: 59, width: 393, height: 759)

@Test func layerStoppingAboveTheKeyboardGetsNoBottomPadding() {
    // The keyboard is up: the layer ends where the safe area does, so the keyboard isn't counted again.
    let insets = FadeLayer<EmptyView>.overhang(of: CGRect(x: 0, y: 0, width: 393, height: 818), past: safe)
    #expect(insets == EdgeInsets(top: 59, leading: 0, bottom: 0, trailing: 0))
}

@Test func layerReachingTheHomeIndicatorPadsByThatDistance() {
    let insets = FadeLayer<EmptyView>.overhang(of: CGRect(x: 0, y: 0, width: 393, height: 852), past: safe)
    #expect(insets == EdgeInsets(top: 59, leading: 0, bottom: 34, trailing: 0))
}

@MainActor @Observable private final class Paddings {
    var seen: [CGFloat] = []
}

/// Needs more room than any phone has, until it has been given another padding too often: the layout then ends, where
/// it would go on without end.
private struct TooTall: View {
    let paddings: Paddings

    var body: some View {
        Color.clear
            .frame(height: paddings.seen.count < 20 ? 3000 : 100)
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { paddings.seen.append($0) }
    }
}

/// A dialog in the largest text over a keyboard hung the app: its padding grew with it, and it with its padding.
@MainActor @Test func aLayerTallerThanTheScreenIsPaddedOnce() {
    let paddings = Paddings()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 375, height: 667))
    window.rootViewController = UIHostingController(rootView: FadeLayer(close: {}) { _ in TooTall(paddings: paddings) })
    window.makeKeyAndVisible()
    defer { window.isHidden = true }
    window.layoutIfNeeded()
    #expect(!paddings.seen.isEmpty && paddings.seen.count < 5, "\(paddings.seen)")
}

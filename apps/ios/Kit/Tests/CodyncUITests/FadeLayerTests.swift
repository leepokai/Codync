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

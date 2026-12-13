import CodyncKit
import SwiftUI

/// The message box's outline flashing once each time `count` grows: a queued message just came back to it.
struct RecallFlash<S: InsettableShape>: View {
    let count: Int
    let shape: S
    @State private var lit = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        shape
            .strokeBorder(Palette.text, lineWidth: 2)
            .opacity(lit ? 0.5 : 0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
            .onChange(of: count) {
                guard !reduceMotion else { return }
                lit = true
                withAnimation(Motion.flash) { lit = false }
            }
    }
}

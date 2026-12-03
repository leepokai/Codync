import SwiftUI

/// Loading indicator: the app's own thinking orb, working, in the quiet ink unless `color` says otherwise.
public struct Spinner: View {
    var size: CGFloat
    var color: Color

    public init(size: CGFloat = 14, color: Color = Palette.secondary) {
        self.size = size
        self.color = color
    }

    public var body: some View {
        ThinkingOrb(size: size, color: color)
            .accessibilityElement()
            .accessibilityLabel(L10n.tr("Loading"))
    }
}

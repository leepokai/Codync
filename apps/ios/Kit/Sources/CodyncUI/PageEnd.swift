import CodyncKit
import SwiftUI

public extension EnvironmentValues {
    /// How far the row of tabs reaches over the end of a page it stands on.
    @Entry var tabRowRoom: CGFloat = 0
}

public extension View {
    /// A page the row of tabs stands on: it scrolls clear of the row, over which stands what waits for an answer, and of the
    /// fade over it. Every page of a stack carries it, one pushed by another page too: put on the stack, none of its pages has
    /// the room.
    func overTabRow() -> some View { modifier(OverTabRow()) }
}

private struct OverTabRow: ViewModifier {
    @Environment(\.tabRowRoom) private var room

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom, spacing: room > 0 ? Space.s32 : 0) {
            VStack(spacing: 0) {
                AccessBanners()
                Color.clear.frame(height: room)
            }
            .frame(maxWidth: .infinity)
            .background(alignment: .bottom) { if room > 0 { ground } }
        }
    }

    /// The page ends in its own color under the row, and fades into it over the row, so nothing runs under an icon. A wash
    /// and no blur: it is drawn with every step of a scroll.
    private var ground: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [Palette.background.opacity(0), Palette.background], startPoint: .top, endPoint: .bottom)
                .frame(height: Space.s32)
            Palette.background.frame(height: room).background(Palette.background, ignoresSafeAreaEdges: .bottom)
        }
        .allowsHitTesting(false)
    }
}

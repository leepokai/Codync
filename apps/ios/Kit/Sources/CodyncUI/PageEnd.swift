import CodyncKit
import SwiftUI

public extension EnvironmentValues {
    /// Where the row of tabs begins, from the end of the screen; 0 where there is no row.
    @Entry var tabRowTop: CGFloat = 0
    @Entry var tabRowRoom: CGFloat = 0
}

public extension View {
    /// A page the row of tabs stands on: it scrolls clear of the row, over which stand what waits for an answer and the page's
    /// own `box`, and of the fade over it. Every page of a stack carries it, one pushed by another page too: put on the stack,
    /// none of its pages has the room.
    func overTabRow(@ViewBuilder box: () -> some View = { EmptyView() }) -> some View { modifier(OverTabRow(box: box())) }
}

/// Such a page knows how far the row reaches over its end as it is laid out, so a keyboard moves that end in one go: measured
/// afterwards, the room comes some frames late and the end jumps by it. The room never goes into the environment: a sheet over
/// the page takes that along, and SwiftUI starts the contents of those over it anew when it changes while one of them lets go of
/// the keyboard.
private struct OverTabRow<Box: View>: ViewModifier {
    let box: Box
    @Environment(\.tabRowTop) private var top

    func body(content: Content) -> some View {
        GeometryReader { page in
            let room = max(0, top - page.safeAreaInsets.bottom)
            content
                .environment(\.tabRowRoom, Trial.with("old") ? room : 0)
                .safeAreaInset(edge: .bottom, spacing: room > 0 ? Space.s32 : 0) {
                    VStack(spacing: 0) {
                        AccessBanners()
                        box
                        Color.clear.frame(height: room)
                    }
                    .frame(maxWidth: .infinity)
                    .background(alignment: .bottom) { if room > 0 { ground(room) } }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    /// The page ends in its own color under the row, and fades into it over the row (behind the lower half of a box there), so
    /// nothing runs under an icon. A wash and no blur: it is drawn with every step of a scroll.
    private func ground(_ room: CGFloat) -> some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [Palette.background.opacity(0), Palette.background], startPoint: .top, endPoint: .bottom)
                .frame(height: Space.s32)
            Palette.background.frame(height: room).background(Palette.background, ignoresSafeAreaEdges: .bottom)
        }
        .allowsHitTesting(false)
    }
}

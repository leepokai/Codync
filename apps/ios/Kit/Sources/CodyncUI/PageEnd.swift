import CodyncKit
import SwiftUI

public extension EnvironmentValues {
    /// Where the row of tabs begins, from the end of the screen; 0 where there is no row.
    @Entry var tabRowTop: CGFloat = 0
    /// How far the row reaches over the end of a page it stands on (`onTabRow`).
    @Entry var tabRowRoom: CGFloat = 0
    /// A keyboard is on the screen, which needs the room of what can wait.
    @Entry var keyboardIsUp = false
}

public extension View {
    /// A page the row of tabs stands on: it scrolls clear of the row, over which stands what waits for an answer, and of the
    /// fade over it. Every page of a stack carries it, one pushed by another page too: put on the stack, none of its pages has
    /// the room.
    func overTabRow() -> some View { modifier(OverTabRow()).onTabRow() }

    /// Tells a page the row stands on how far it reaches over its end, as the page is laid out: a keyboard then moves that end
    /// in one go. A room measured afterwards comes some frames late, and the end jumps by it.
    func onTabRow() -> some View { modifier(OnTabRow()) }

    /// What stands at the end of such a page, under what waits for an answer: it leaves the row its room, and the page ends
    /// there in its own color. Not `on` one, it stands as it is.
    @ViewBuilder func overTabs(_ on: Bool = true) -> some View { if on { modifier(OverTabs()) } else { self } }
}

private struct OnTabRow: ViewModifier {
    @Environment(\.tabRowTop) private var top

    func body(content: Content) -> some View {
        GeometryReader { page in
            content
                .environment(\.tabRowRoom, max(0, top - page.safeAreaInsets.bottom))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

private struct OverTabRow: ViewModifier {
    @Environment(\.tabRowRoom) private var room

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom, spacing: room > 0 ? Space.s32 : 0) { EmptyView().overTabs() }
    }
}

private struct OverTabs: ViewModifier {
    @Environment(\.tabRowRoom) private var room

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            AccessBanners()
            content
            Color.clear.frame(height: room)
        }
        .frame(maxWidth: .infinity)
        .background(alignment: .bottom) { if room > 0 { TabGround(room: room) } }
    }
}

/// The page's own color under the row, into which the page fades over it (behind the lower half of a box there), so nothing
/// runs under an icon. A wash and no blur: it is drawn with every step of a scroll.
private struct TabGround: View {
    let room: CGFloat

    var body: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [Palette.background.opacity(0), Palette.background], startPoint: .top, endPoint: .bottom)
                .frame(height: Space.s32)
            Palette.background.frame(height: room).background(Palette.background, ignoresSafeAreaEdges: .bottom)
        }
        .allowsHitTesting(false)
    }
}

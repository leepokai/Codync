import CodyncKit
import SwiftUI

public enum PageEnd {
    /// The row of tabs' height, where a thumb finds it. What stands over the row comes down by as much while it is away.
    public static let row: CGFloat = 52
}

public extension EnvironmentValues {
    /// How far the row of tabs reaches over the end of a page it stands on.
    @Entry var tabRowRoom: CGFloat = 0
    /// A keyboard is on the screen, which needs the room of what can wait.
    @Entry var keyboardIsUp = false
}

public extension View {
    /// A page the row of tabs stands on: it scrolls clear of the row, over which stand what waits for an answer and the page's
    /// own `box`, and of a call's bar at its top. Every page of a stack carries it, one pushed by another page too: put on the
    /// stack, none of its pages has the room.
    func overTabRow(@ViewBuilder box: () -> some View = { EmptyView() }) -> some View { modifier(OverTabRow(box: box())) }

    /// What stands at the end of a page the row is on, under what waits for an answer: it leaves the row its `room`, and the
    /// page ends there in its own color. Nil: the row isn't on the page. `readsBack`: the page's conversation is read back, for
    /// which the row goes and all this comes down to its place.
    @ViewBuilder func overTabs(room: CGFloat?, readsBack: Binding<Bool>? = nil) -> some View {
        if let room {
            VStack(spacing: 0) {
                AccessBanners()
                self
                Color.clear.frame(height: room)
            }
            .frame(maxWidth: .infinity)
            .background(alignment: .bottom) { if room > 0 { TabGround(room: room) } }
            .comesDown(with: readsBack)
        } else {
            self
        }
    }
}

extension View {
    /// Comes down to the row's place while that is away for a conversation read back. The layout stays, so the conversation's
    /// end does too, and nothing moves under the reader's finger.
    func comesDown(with readsBack: Binding<Bool>?) -> some View { modifier(ComesDown(readsBack: readsBack)) }
}

private struct ComesDown: ViewModifier {
    let readsBack: Binding<Bool>?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        let down = readsBack?.wrappedValue == true
        content
            .offset(y: down ? PageEnd.row : 0)
            .animation(Motion.reduced(Motion.layout, reduceMotion), value: down)
    }
}

private struct OverTabRow<Box: View>: ViewModifier {
    let box: Box
    @Environment(\.tabRowRoom) private var room

    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .bottom, spacing: 0) { box.overTabs(room: room) }
            .safeAreaInset(edge: .top, spacing: 0) { CallBarSlot() }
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

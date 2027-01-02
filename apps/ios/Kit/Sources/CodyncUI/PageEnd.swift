import CodyncKit
import SwiftUI

public enum PageEnd {
    /// The row of tabs' height, where a thumb finds it. What stands over the row comes down by as much while it is away.
    public static let row: CGFloat = 52
}

public extension EnvironmentValues {
    /// Where the row of tabs begins, from the end of the screen; 0 where there is no row.
    @Entry var tabRowTop: CGFloat = 0
}

public extension View {
    /// A page the row of tabs stands on: it scrolls clear of the row, over which stand what waits for an answer and the page's
    /// own `box`, of the fade over it, and of a call's bar at its top. Every page of a stack carries it, one pushed by another
    /// page too: put on the stack, none of its pages has the room.
    func overTabRow(@ViewBuilder box: () -> some View = { EmptyView() }) -> some View {
        safeAreaInset(edge: .top, spacing: 0) { CallBarSlot() }
            .modifier(OverTabRow(end: box(), spacing: nil, readsBack: nil, clearsFade: true))
    }

    /// A page with an `end` of its own: `onTabs` it stands over the row, under what waits for an answer, with the fade behind it.
    /// `readsBack`: the page's conversation is read back, for which the row goes and all this comes down to its place.
    @ViewBuilder func pageEnd(onTabs: Bool, spacing: CGFloat? = nil, readsBack: Binding<Bool>? = nil,
                              @ViewBuilder _ end: () -> some View) -> some View {
        if onTabs {
            modifier(OverTabRow(end: end(), spacing: spacing, readsBack: readsBack, clearsFade: false))
        } else {
            safeAreaInset(edge: .bottom, spacing: spacing, content: end)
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

/// The page knows how far the row reaches over its end as it is laid out, so a keyboard moves that end in one go: measured
/// afterwards, the room comes some frames late and the end jumps by it.
private struct OverTabRow<End: View>: ViewModifier {
    let end: End
    let spacing: CGFloat?
    let readsBack: Binding<Bool>?
    let clearsFade: Bool
    @Environment(\.tabRowTop) private var top

    func body(content: Content) -> some View {
        GeometryReader { page in
            let room = max(0, top - page.safeAreaInsets.bottom)
            let fade = room > 0 ? Space.s32 : 0
            content
                .safeAreaInset(edge: .bottom, spacing: clearsFade ? fade : spacing) {
                    VStack(spacing: 0) {
                        AccessBanners()
                        end
                        Color.clear.frame(height: room)
                    }
                    .frame(maxWidth: .infinity)
                    .background(alignment: .bottom) { if room > 0 { ground(room) } }
                    .comesDown(with: readsBack)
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

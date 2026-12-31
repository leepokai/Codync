import CodyncKit
import SwiftUI

/// Where the tabs' row stands at the end of the screen, and what a page has at its end (a message box, a search box): over the row, without
/// one close to the end, and right over a keyboard. `covered` is what the end gives to the home indicator, or to a keyboard.
public enum PageEnd {
    /// The row's height, where a thumb finds it. What stands over it comes down by as much once the row is away.
    public static let row: CGFloat = 52
    /// More than a home indicator takes (34 at most), less than a keyboard or the bar of shortcuts of one that isn't on the screen.
    private static let keyboard: CGFloat = 44

    public static func hasKeyboard(_ covered: CGFloat) -> Bool { covered > keyboard }

    /// What is left free under the row, or without it under the page: over a home indicator it stands lower than the system's own bar.
    public static func gap(over covered: CGFloat) -> CGFloat { max(Space.s8, covered - Space.s14) }

    /// What the page's end leaves free over what is `covered`; less than nothing where it stands lower than that.
    static func room(over covered: CGFloat, onRow: Bool) -> CGFloat {
        hasKeyboard(covered) ? 0 : gap(over: covered) - covered + (onRow ? row : 0)
    }
}

public extension View {
    /// `end` stands at the page's end (`PageEnd`), where the page, running under it, fades into its own color. `onRow`: the tabs' row is on the
    /// page. `readsBack`: its conversation is read back, for which the row goes and `end` comes down to its place.
    func pageEnd(onRow: Bool = true, readsBack: Binding<Bool>? = nil, spacing: CGFloat? = 0, @ViewBuilder _ end: () -> some View) -> some View {
        modifier(PageEndStage(onRow: onRow, readsBack: readsBack, spacing: spacing, end: end()))
    }

    /// A page the row stands on: it scrolls clear of the row, over which stand what waits for an answer and the page's own
    /// `box`, and of a call's bar at its top. Every page of a stack carries it, one pushed by another page too: put on the
    /// stack, none of its pages has the room.
    func overTabRow(@ViewBuilder box: () -> some View = { EmptyView() }) -> some View {
        pageEnd {
            VStack(spacing: 0) {
                AccessBanners()
                box()
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) { CallBarSlot() }
    }
}

extension EnvironmentValues {
    /// What a conversation says once it is read back; nil where nothing gives way to that: no row, or a keyboard in its place.
    @Entry var readsBack: Binding<Bool>?
}

extension View {
    /// Comes down to the tabs' row's place while that is away for a conversation read back. The layout stays, so the conversation's end does
    /// too, and nothing moves under the reader's finger.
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

private struct PageEndStage<End: View>: ViewModifier {
    let onRow: Bool
    let readsBack: Binding<Bool>?
    let spacing: CGFloat?
    let end: End

    func body(content: Content) -> some View {
        // Read in the update that changes it, so the end moves with the keyboard's own animation.
        GeometryReader { page in
            let covered = page.safeAreaInsets.bottom
            let room = PageEnd.room(over: covered, onRow: onRow)
            let typing = PageEnd.hasKeyboard(covered)
            content
                .environment(\.readsBack, typing ? nil : readsBack)
                .safeAreaInset(edge: .bottom, spacing: spacing) {
                    end
                        .frame(maxWidth: .infinity)
                        .background(alignment: .bottom) { PageEndGround(under: covered + room) }
                        .comesDown(with: readsBack)
                        .padding(.bottom, room)
                }
                .onChange(of: typing) { if typing, readsBack?.wrappedValue == true { readsBack?.wrappedValue = false } }
        }
    }
}

/// The page's own color at its end, into which the page fades behind the lower half of a box, so nothing runs under an icon or beside the
/// home indicator. A wash and no blur: it is drawn with every step of a scroll.
private struct PageEndGround: View {
    /// What is under the page's end, down to the end of the screen.
    let under: CGFloat

    var body: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [Palette.background.opacity(0), Palette.background], startPoint: .top, endPoint: .bottom)
                .frame(height: Space.s32)
            Palette.background.frame(height: under)
        }
        .alignmentGuide(.bottom) { $0[.bottom] - under }
        .allowsHitTesting(false)
    }
}

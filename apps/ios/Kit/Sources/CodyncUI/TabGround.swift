import CodyncKit
import SwiftUI

public extension View {
    /// What stands at the end of a page the tabs' row is on (a message box, a search box): it leaves the row its `room`,
    /// and the page ends there in its own color. Nil: the row isn't on the page.
    @ViewBuilder func overTabs(room: CGFloat?) -> some View {
        if let room {
            VStack(spacing: 0) {
                self
                Color.clear.frame(height: room)
            }
            .frame(maxWidth: .infinity)
            .background(alignment: .bottom) { TabGround(room: room) }
        } else {
            self
        }
    }
}

/// The page's own color under the row, into which the page fades behind the lower half of a box over the row, so nothing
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

import CodyncKit
import CodyncUI
import SwiftUI

/// The three tabs as icons alone, low under the thumb, on the page's own ground: the system's bar can't be drawn without
/// its glass capsule. The system's `TabView` stays under it, which keeps each tab's place (`RootView`).
struct TabRow: View {
    let dots: [AppTab: NotificationDot]
    let choose: (AppTab) -> Void
    @Environment(AppStore.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var row

    /// One tab's place: taller than the ground drawn in it, so a thumb finds it.
    private static let place = CGSize(width: 86, height: PageEnd.row)
    private static let ground = CGSize(width: 64, height: 40)

    var body: some View {
        HStack(spacing: 0) {
            ForEach(AppTab.allCases, id: \.self) { tab in
                Button { choose(tab) } label: { icon(tab) }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(L10n.tr(tab.title))
                    // A card and a page can have a tab's name, so flows find a tab by its id.
                    .accessibilityIdentifier("tab-\(tab)")
                    .accessibilityValue(dots[tab].map { L10n.tr($0.label) } ?? "")
                    .accessibilityAddTraits(tab == app.tab ? .isSelected : [])
                    .accessibilityShowsLargeContentViewer { Label { Text(L10n.tr(tab.title)) } icon: { tab.symbol(chosen: true) } }
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: app.tab)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
    }

    private func icon(_ tab: AppTab) -> some View {
        let chosen = tab == app.tab
        return tab.symbol(chosen: chosen)
            .foregroundStyle(chosen ? Palette.text : Palette.secondary)
            .overlay(alignment: .topTrailing) {
                if let dot = dots[tab] {
                    NotificationDotView(dot, size: 9)
                        .padding(Space.s2)
                        .background(Palette.background, in: Circle())
                        .offset(x: Space.s6, y: -Space.s4)
                        .transition(.opacity)
                }
            }
            .animation(Motion.fade, value: dots[tab])
            .frame(width: Self.ground.width, height: Self.ground.height)
            .background { if chosen { Capsule().fill(Palette.fieldStrong).matchedGeometryEffect(id: "chosen", in: row) } }
            .frame(width: Self.place.width, height: Self.place.height)
            .contentShape(Rectangle())
    }
}

extension View {
    /// The row of tabs over the system's `TabView`. It gives way to a keyboard, and to the page in front (`tabRowGivesWay`).
    /// `choose` hears every tap on a tab, also on the one in front.
    func withTabRow(dots: [AppTab: NotificationDot], choose: @escaping (AppTab) -> Void) -> some View {
        modifier(WithTabRow(dots: dots, choose: choose))
    }
}

private extension AppStore {
    /// Under a page opened from a chat or a thread, whose own way back is at the top, and while one of them is read back.
    var tabRowGivesWay: Bool {
        switch tab {
        case .bots: chatCovered || chatReadsBack
        case .threads: threadCovered || threadReadsBack
        case .more: false
        }
    }
}

private struct WithTabRow: ViewModifier {
    let dots: [AppTab: NotificationDot]
    let choose: (AppTab) -> Void
    @Environment(AppStore.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.overlay {
            GeometryReader { screen in
                let covered = screen.safeAreaInsets.bottom
                let gone = app.tabRowGivesWay || PageEnd.hasKeyboard(covered)
                ZStack {
                    if !gone {
                        TabRow(dots: dots, choose: choose)
                            .padding(.bottom, PageEnd.gap(over: covered))
                            .transition(reduceMotion ? .opacity : .offset(y: 70).combined(with: .opacity))
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                .ignoresSafeArea(edges: .bottom)
                .animation(reduceMotion ? Motion.fade : Motion.layout, value: gone)
            }
        }
    }
}

private extension AppTab {
    var title: String {
        switch self {
        case .bots: "Bots"
        case .threads: "Threads"
        case .more: "More"
        }
    }

    /// Heavier while its tab is in front. The sizes are fixed, as the system's bar has them: a long press shows it large.
    @ViewBuilder func symbol(chosen: Bool) -> some View {
        switch self {
        case .bots: Image("bot").resizable().frame(width: 26, height: 26)
        case .threads: Image(systemName: "checklist").font(.system(size: 20, weight: chosen ? .semibold : .regular))
        case .more: Image(systemName: chosen ? "circle.grid.2x2.fill" : "circle.grid.2x2").font(.system(size: 21))
        }
    }
}

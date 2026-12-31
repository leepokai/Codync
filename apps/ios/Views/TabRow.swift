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
    private static let place = CGSize(width: 86, height: 52)
    private static let ground = CGSize(width: 64, height: 40)

    /// What is left under the row, down to the screen's end. `kept` is what the system keeps free there: over the home
    /// indicator's 34 the row stands lower than the system's own bar.
    static func gap(over kept: CGFloat) -> CGFloat { max(Space.s8, kept - Space.s14) }
    /// How far the row reaches over what is free of a keyboard: `covered` is what the keyboard and the system take of the
    /// screen's end together.
    static func room(over kept: CGFloat, covered: CGFloat) -> CGFloat { max(0, gap(over: kept) + place.height - max(kept, covered)) }

    var body: some View {
        HStack(spacing: 0) {
            ForEach(AppTab.allCases, id: \.self) { tab in
                Button { choose(tab) } label: { icon(tab) }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(L10n.tr(tab.title))
                    .accessibilityValue(dots[tab].map { L10n.tr($0.label) } ?? "")
                    .accessibilityAddTraits(tab == app.tab ? .isSelected : [])
                    .accessibilityIdentifier("tab-\(tab)")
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
    /// The row of tabs over the system's `TabView`. It gives way to a keyboard, and to a page with its own way back
    /// (`away`). `choose` hears every tap on a tab, also on the one in front.
    func withTabRow(away: Bool, dots: [AppTab: NotificationDot], choose: @escaping (AppTab) -> Void) -> some View {
        modifier(WithTabRow(away: away, dots: dots, choose: choose))
    }

    /// A page the row stands on: it scrolls clear of the row, over which stand what waits for an answer and the page's own
    /// `box`. Every page of a stack carries it: put on the stack, none of its pages has the room.
    func overTabRow(@ViewBuilder box: () -> some View = { EmptyView() }) -> some View { modifier(OverTabRow(box: box())) }
}

private extension EnvironmentValues {
    @Entry var tabRowRoom: CGFloat = 0
}

private struct WithTabRow: ViewModifier {
    let away: Bool
    let dots: [AppTab: NotificationDot]
    let choose: (AppTab) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// What the system keeps free at the end of the screen, a home indicator's until it is measured.
    @State private var kept: CGFloat = 34
    /// The same with a keyboard on the screen.
    @State private var covered: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .environment(\.tabRowRoom, TabRow.room(over: kept, covered: covered))
            .overlay {
                let gone = away || covered > kept + 1
                ZStack {
                    if !gone {
                        TabRow(dots: dots, choose: choose)
                            .padding(.bottom, TabRow.gap(over: kept))
                            .transition(reduceMotion ? .opacity : .offset(y: 70).combined(with: .opacity))
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                .ignoresSafeArea(edges: .bottom)
                .animation(reduceMotion ? Motion.fade : Motion.layout, value: gone)
            }
            .background { Color.clear.onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { covered = $0 } }
            .background {
                Color.clear
                    .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { kept = $0 }
                    .ignoresSafeArea(.keyboard)
            }
    }
}

private struct OverTabRow<Box: View>: ViewModifier {
    let box: Box
    @Environment(\.tabRowRoom) private var room

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                AccessBanners()
                box
                Color.clear.frame(height: room)
            }
            .frame(maxWidth: .infinity)
            .background(alignment: .bottom) { ground }
        }
    }

    /// The page ends in its own color under the row, and fades into it behind the lower half of a box over the row, so
    /// nothing runs under an icon. A wash and no blur: it is drawn with every step of a scroll.
    private var ground: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [Palette.background.opacity(0), Palette.background], startPoint: .top, endPoint: .bottom)
                .frame(height: Space.s32)
            Palette.background.frame(height: room).background(Palette.background, ignoresSafeAreaEdges: .bottom)
        }
        .allowsHitTesting(false)
    }
}

private extension AppTab {
    var title: String {
        switch self {
        case .bots: "Bots"
        case .threads: "Threads"
        case .extensions: "Extensions"
        }
    }

    /// Heavier while its tab is in front. The sizes are fixed, as the system's bar has them: a long press shows it large.
    @ViewBuilder func symbol(chosen: Bool) -> some View {
        switch self {
        case .bots: Image("bot").resizable().frame(width: 26, height: 26)
        case .threads: Image(systemName: "checklist").font(.system(size: 20, weight: chosen ? .semibold : .regular))
        case .extensions: Image(systemName: chosen ? "square.grid.2x2.fill" : "square.grid.2x2").font(.system(size: 21))
        }
    }
}

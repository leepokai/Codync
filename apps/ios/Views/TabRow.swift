import CodyncKit
import CodyncUI
import OSLog
import SwiftUI

private let log = Logger(subsystem: "com.pokai.Codync.ios", category: "TabRow")

/// The three tabs as icons alone, low under the thumb, on the page's own ground: no public API takes the glass capsule
/// off the system's bar (what was tried: docs/design/ui-conventions/phone-tab-lens.md). The system's `TabView` stays under
/// it, which keeps each tab's place (`RootView`).
///
/// Under a finger the chosen tab's ground is a lens that goes along with it; the page changes only as the finger lifts.
struct TabRow: View {
    let dots: [AppTab: NotificationDot]
    let choose: (AppTab) -> Void
    @Environment(AppStore.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    /// Where a finger has the ground's middle.
    @State private var held: CGFloat?
    /// The system lets go of this one also when it takes the touch away, which ends no gesture.
    @GestureState private var isTouched = false
    @State private var touch = TabTouch(count: AppTab.allCases.count, place: place)
    @State private var shader = TabLens.Shader.compiling

    /// One tab's place: taller than the ground drawn in it, so a thumb finds it.
    private static let place = CGSize(width: 86, height: PageEnd.row)
    private static let ground = CGSize(width: 64, height: 40)
    /// The ground under a finger.
    private static let lifted = CGSize(width: 78, height: 54)

    /// What is left under the row, down to the screen's end. `kept` is what the system keeps free there: over the home
    /// indicator's 34 the row stands lower than the system's own bar.
    static func gap(over kept: CGFloat) -> CGFloat { max(Space.s8, kept - Space.s14) }
    /// Where the row begins, from the screen's end.
    static func top(over kept: CGFloat) -> CGFloat { gap(over: kept) + place.height }

    var body: some View {
        let front = AppTab.allCases.firstIndex(of: app.tab) ?? 0
        let middle = held ?? touch.middle(of: front)
        let over = AppTab.allCases[touch.tab(at: middle)]
        let isLens = lens == .drawn
        let size = held == nil || reduceMotion || !isLens ? Self.ground : Self.lifted
        HStack(spacing: 0) {
            ForEach(AppTab.allCases, id: \.self) { tab in
                // A finger is the row's (`slide`); what VoiceOver, a keyboard and a switch press is the button.
                Button { choose(tab) } label: { icon(tab, chosen: tab == over) }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(L10n.tr(tab.title))
                    // A card and a page can have a tab's name, so flows find a tab by its id.
                    .accessibilityIdentifier("tab-\(tab)")
                    .accessibilityValue(dots[tab].map { L10n.tr($0.label) } ?? "")
                    .accessibilityAddTraits(tab == app.tab ? .isSelected : [])
                    .accessibilityShowsLargeContentViewer { Label { Text(L10n.tr(tab.title)) } icon: { tab.symbol(chosen: true) } }
            }
        }
        .modifier(TabLens(middle: CGPoint(x: middle, y: Self.place.height / 2), size: size, strength: held != nil && isLens ? 1 : 0))
        // One ground, which slides, behind the buttons and in none of them: a tapped button's label moves with an animation
        // of the button's own, also with Reduce Motion.
        .background {
            Capsule(style: .circular).fill(Palette.fieldStrong)
                .opacity(held != nil && isLens ? 0.45 : 1)
                .overlay { edge.opacity(held == nil ? 0 : 1) }
                .frame(width: size.width, height: size.height)
                .position(x: middle, y: Self.place.height / 2)
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: app.tab)
        .contentShape(Rectangle())
        .highPriorityGesture(slide(front: front))
        .keepsSwipes()
        // A lifted finger has let go itself by then, together with the page's change: a step apart, the old tab lights up.
        .onChange(of: isTouched) { if !isTouched { Task { letGo() } } }
        .task { shader = await TabLens.compile() }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
    }

    /// The system's settings are ours to follow: the lens is no glass of the system's.
    private var lens: AnalyticsEvent.TabLens {
        if reduceTransparency { return .settings }
        return switch shader {
        case .compiling: .compiling
        case .ready: .drawn
        case .failed: .failed
        }
    }

    @ViewBuilder private var edge: some View {
        if contrast == .increased {
            Capsule(style: .circular).strokeBorder(Palette.text, lineWidth: 1.5)
        } else if lens == .drawn {
            let light = [0.16, 0.07, 0.22].map { Palette.text.opacity($0) }
            Capsule(style: .circular).strokeBorder(LinearGradient(colors: light, startPoint: .top, endPoint: .bottom), lineWidth: 0.7)
        }
    }

    /// From the touch on: a tap is one that didn't go anywhere.
    private func slide(front: Int) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($isTouched) { _, isTouched, _ in isTouched = true }
            .onChanged { finger in
                touch.moved(by: finger.translation)
                withAnimation(Motion.reduced(held == nil ? Motion.lensUp : Motion.lensAlong, reduceMotion)) { held = touch.ground(at: finger.location) }
            }
            .onEnded { finger in
                let tab = touch.picked(at: finger.location, front: front)
                if touch.slides { Analytics.shared.capture(.tabsSlid(picked: tab != nil, lens: lens)) }
                if let tab { choose(AppTab.allCases[tab]) }
                letGo()
            }
    }

    private func letGo() {
        touch.ended()
        guard held != nil else { return }
        withAnimation(Motion.reduced(Motion.lensBack, reduceMotion)) { held = nil }
    }

    private func icon(_ tab: AppTab, chosen: Bool) -> some View {
        tab.symbol(chosen: chosen)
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
            .frame(width: Self.place.width, height: Self.place.height)
            .contentShape(Rectangle())
    }
}

/// Bends what is drawn inside a capsule (`TabLens.metal`), the further the stronger.
private struct TabLens: ViewModifier, @MainActor Animatable {
    enum Shader { case compiling, ready, failed }

    var middle: CGPoint
    var size: CGSize
    var strength: CGFloat
    /// Room around the row, which the lens is a little higher than.
    private static let room = Space.s8

    var animatableData: AnimatablePair<CGPoint.AnimatableData, AnimatablePair<CGSize.AnimatableData, CGFloat>> {
        get { AnimatablePair(middle.animatableData, AnimatablePair(size.animatableData, strength)) }
        set {
            middle.animatableData = newValue.first
            size.animatableData = newValue.second.first
            strength = newValue.second.second
        }
    }

    func body(content: Content) -> some View {
        content
            .padding(Self.room)
            .layerEffect(Self.shader(CGPoint(x: middle.x + Self.room, y: middle.y + Self.room), size, strength),
                         maxSampleOffset: CGSize(width: 24, height: 24), isEnabled: strength > 0)
            .padding(-Self.room)
    }

    private static func shader(_ middle: CGPoint, _ size: CGSize, _ strength: CGFloat) -> SwiftUI.Shader {
        ShaderLibrary.default.tabLens(.float2(middle), .float2(size), .float(strength))
    }

    /// Ahead of the first touch, which would wait for it.
    static func compile() async -> Shader {
        do {
            try await shader(.zero, CGSize(width: 1, height: 1), 0).compile(as: .layerEffect)
            return .ready
        } catch {
            log.error("the tabs' lens didn't compile: \(error.localizedDescription)")
            return .failed
        }
    }
}

extension View {
    /// The row of tabs over the system's `TabView`. It gives way to a keyboard, to a page with its own way back (`away`), and
    /// to a chat or a thread read back; where the system has its bar along the top there is no row. `choose` hears every tap
    /// on a tab, also on the one in front.
    func withTabRow(away: Bool, dots: [AppTab: NotificationDot], choose: @escaping (AppTab) -> Void) -> some View {
        modifier(WithTabRow(away: away, dots: dots, choose: choose))
    }
}

private extension AppStore {
    /// The conversation in front is read back.
    var readsBack: Bool {
        switch tab {
        case .bots: chatReadsBack
        case .threads: threadReadsBack
        case .more: false
        }
    }
}

private struct WithTabRow: ViewModifier {
    let away: Bool
    let dots: [AppTab: NotificationDot]
    let choose: (AppTab) -> Void
    @Environment(AppStore.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var width
    /// What the system keeps free at the end of the screen, a home indicator's until it is measured.
    @State private var kept: CGFloat = 34
    /// The same with a keyboard on the screen.
    @State private var covered: CGFloat = 0
    private var keyboardIsUp: Bool { covered > kept + 1 }

    func body(content: Content) -> some View {
        content
            .environment(\.tabRowTop, width == .regular ? 0 : TabRow.top(over: kept))
            .onChange(of: keyboardIsUp) { app.keyboardIsUp = keyboardIsUp }
            .overlay {
                let gone = width == .regular || away || app.readsBack || keyboardIsUp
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

extension AppTab {
    var title: String {
        switch self {
        case .bots: "Bots"
        case .threads: "Threads"
        case .more: "More"
        }
    }
}

private extension AppTab {
    /// Heavier while its tab is in front. The sizes are fixed, as the system's bar has them: a long press shows it large.
    @ViewBuilder func symbol(chosen: Bool) -> some View {
        switch self {
        case .bots: Image("bot").resizable().frame(width: 26, height: 26)
        case .threads: Image(systemName: "checklist").font(.system(size: 20, weight: chosen ? .semibold : .regular))
        case .more: Image(systemName: chosen ? "circle.grid.2x2.fill" : "circle.grid.2x2").font(.system(size: 21))
        }
    }
}

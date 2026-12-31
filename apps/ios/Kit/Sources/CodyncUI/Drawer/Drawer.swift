import CodyncKit
import Observation
import SwiftUI
import UIKit

/// The lists under the page at its left, one at a time, and where the page stands: at rest, under a finger or on its way
/// (docs/design/ui-conventions/phone-navigation.md#the-drawer).
@MainActor
@Observable
public final class Drawer {
    /// How far the page stands aside, or where an animation takes it.
    private(set) var x: CGFloat = 0
    /// Open, or on its way there.
    public private(set) var isOpen = false
    /// Some of it is on the screen.
    public private(set) var isShown = false
    /// The list in it. Not changed while some of it is on the screen.
    public var list = AnalyticsEvent.DrawerList.bots {
        didSet { if list == .threads { listsThreads = true } }
    }
    /// The thread list has been asked for once: it is kept from then on.
    private(set) var listsThreads = false
    private(set) var width = Drawer.width(on: 402)
    /// The list takes the whole screen, nothing of the page beside it: while something is searched for in it.
    public var fillsScreen = false {
        didSet { if fillsScreen != oldValue { withAnimation(Self.motion) { fit(screen) } } }
    }
    /// Where the page is drawn at this moment, which a finger takes over from an animation.
    @ObservationIgnored var drawn: CGFloat = 0
    @ObservationIgnored private var grabbed: CGFloat = 0
    @ObservationIgnored private var screen: CGFloat = 402
    @ObservationIgnored private var openedBy = AnalyticsEvent.DrawerOpening.button

    public init() {}

    /// The list's bar needs 354; the 44 left beside it close the drawer.
    static func width(on screen: CGFloat) -> CGFloat { min(354, screen - 44) }

    /// Whether a page let go at `x` comes to rest open: where the throw would take it decides, so a gentle flick counts.
    static func opens(from x: CGFloat, velocity: CGFloat, width: CGFloat) -> Bool { x + velocity * 0.42 > width / 2 }

    /// Where a finger at `x` holds the page: past the drawer's end it follows only a little.
    static func held(at x: CGFloat, width: CGFloat) -> CGFloat { max(0, x > width ? width + (x - width) * 0.18 : x) }

    /// Whether `list` is on the screen, or some of it.
    public func shows(_ list: AnalyticsEvent.DrawerList) -> Bool { isShown && self.list == list }

    public func open() {
        openedBy = .button
        rest(open: true)
    }

    /// `ended`: what closed it, for `drawer_used`.
    public func close(_ ended: AnalyticsEvent.DrawerEnd = .closed) {
        guard isOpen else { return }
        Analytics.shared.capture(.drawerUsed(list, openedBy, ended))
        rest(open: false)
    }

    func fit(_ screen: CGFloat) {
        self.screen = screen
        width = fillsScreen ? screen : Self.width(on: screen)
        if isOpen { x = width }
    }

    func grab() {
        grabbed = drawn
        isShown = true
    }

    func drag(by distance: CGFloat) {
        // The spring that takes over when the finger lets go starts at the finger's speed.
        var moved = Transaction()
        moved.tracksVelocity = true
        withTransaction(moved) { x = Self.held(at: grabbed + distance, width: width) }
        // The close it was taken from may have ended since.
        if !isShown { isShown = true }
    }

    func release(velocity: CGFloat) {
        let opens = Self.opens(from: x, velocity: velocity, width: width)
        if opens, !isOpen { openedBy = .swipe }
        if !opens, isOpen { close() } else { rest(open: opens) }
    }

    private static var motion: Animation? { Motion.reduced(Motion.drawer, UIAccessibility.isReduceMotionEnabled) }

    private func rest(open: Bool) {
        let turns = open != isOpen
        isOpen = open
        if open { isShown = true }
        withAnimation(Self.motion) {
            x = open ? width : 0
        } completion: { [self] in
            // Unless a finger or the menu button took it back meanwhile.
            if !isOpen, x == 0 { isShown = false }
            // VoiceOver starts over on what is in front now.
            if turns, isOpen == open { AccessibilityNotification.ScreenChanged().post() }
        }
    }
}

/// The drawer under a tab's page, which moves aside as a whole.
public struct DrawerStage<Bots: View, Threads: View, Page: View>: View {
    private let drawer: Drawer
    private let bots: Bots
    private let threads: Threads
    private let page: Page

    public init(_ drawer: Drawer, @ViewBuilder bots: () -> Bots, @ViewBuilder threads: () -> Threads, @ViewBuilder page: () -> Page) {
        self.drawer = drawer
        self.bots = bots()
        self.threads = threads()
        self.page = page()
    }

    public var body: some View {
        let open = min(1, drawer.x / drawer.width)
        ZStack(alignment: .leading) {
            panel(.bots, bots, open: open)
            if drawer.listsThreads { panel(.threads, threads, open: open) }
            page
                .accessibilityHidden(drawer.isOpen)
                .overlay { if drawer.isShown { PageEdge(open: open, tapped: drawer.isOpen ? { drawer.close() } : nil) } }
                .offset(x: drawer.x)
                .background { DrawnPlace(x: drawer.x, drawer: drawer) }
        }
        .background(Palette.background, ignoresSafeAreaEdges: .all)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { drawer.fit($0) }
        .gesture(DrawerSwipe(drawer: drawer))
    }

    /// One of its lists, kept in its place while the other shows.
    private func panel(_ kind: AnalyticsEvent.DrawerList, _ list: some View, open: CGFloat) -> some View {
        let shown = drawer.shows(kind)
        return list
            .environment(\.standsStill, !shown)
            .frame(width: drawer.width)
            .offset(x: (open - 1) * 34)
            // Out of the way too, not only clear: a UI test finds its rows by where they are.
            .animation(nil) { $0.opacity(shown ? 1 : 0).offset(x: shown ? 0 : -2 * drawer.width) }
            .allowsHitTesting(shown)
            .accessibilityHidden(!(shown && drawer.isOpen))
            .accessibilityAction(.escape) { drawer.close() }
    }
}

/// What tells the page from the drawer beside it: a veil over it, round at its left corners, a line along them, and the
/// drawer's own color outside. No shadow: it would be drawn again at every step.
private struct PageEdge: View {
    let open: CGFloat
    /// Nil while the page is on its way back, which leaves it its own taps.
    let tapped: (() -> Void)?

    var body: some View {
        let shape = UnevenRoundedRectangle(topLeadingRadius: Corners.radius, bottomLeadingRadius: Corners.radius, style: .continuous)
        ZStack {
            Corners().fill(Palette.background)
            shape.fill(Palette.fieldStrong).strokeBorder(Palette.border, lineWidth: 0.5).opacity(open)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .overlay {
            if let tapped {
                Button(action: tapped) { Color.clear.contentShape(Rectangle()) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.tr("Close"))
                    .accessibilityIdentifier("close-drawer")
            }
        }
        .ignoresSafeArea()
    }
}

/// The two left corners outside the page's round ones. The page itself isn't cut: a clip takes the bars' room off it.
private struct Corners: Shape {
    /// Close to the phone's own.
    static let radius: CGFloat = 50

    func path(in rect: CGRect) -> Path {
        let round = UnevenRoundedRectangle(topLeadingRadius: Self.radius, bottomLeadingRadius: Self.radius, style: .continuous).path(in: rect)
        return Path(CGRect(x: rect.minX, y: rect.minY, width: 2 * Self.radius, height: rect.height)).subtracting(round)
    }
}

/// Tells the drawer where an animation has the page at each of its steps.
private struct DrawnPlace: View, @MainActor Animatable {
    var x: CGFloat
    let drawer: Drawer

    var animatableData: CGFloat {
        get { x }
        set { x = newValue }
    }

    var body: some View {
        let _ = drawer.drawn = x
        Color.clear
    }
}

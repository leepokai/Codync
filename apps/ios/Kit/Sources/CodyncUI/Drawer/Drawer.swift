import CodyncKit
import Observation
import SwiftUI
import UIKit

/// The lists under the page at its left, one at a time, and where the page stands: at rest, under a finger or on its way
/// (docs/design/ui-conventions/phone-navigation.md#the-drawer). In a wide window they stand beside it.
@MainActor
@Observable
public final class Drawer {
    /// How large a window counts as until the first layout says.
    private static let unmeasured = CGSize(width: 402, height: 874)

    /// How far the page stands aside, or where an animation takes it.
    private(set) var x: CGFloat = 0
    /// Open, or on its way there.
    public private(set) var isOpen = false
    /// Some of it is on the screen.
    public private(set) var isShown = false
    /// The window has room for a list and the page: they stand side by side, and nothing opens or closes.
    public private(set) var stands = false {
        didSet { if stands, !oldValue { Analytics.shared.capture(.sidebarShown) } }
    }
    /// A link just led to another page beside the list that stands: what the list had open over the screen goes, and nothing else.
    var isLeft = false
    /// What is left for the page is wide enough for more than one column of it.
    private(set) var hasWidePage = false
    /// The list in it. Not changed while some of it is on the screen.
    public var list = AnalyticsEvent.DrawerList.bots {
        didSet { if list == .threads { listsThreads = true } }
    }
    /// The thread list has been asked for once: it is kept from then on.
    private(set) var listsThreads = false
    private(set) var width = Drawer.width(on: Drawer.unmeasured.width)
    /// The list takes the whole screen, nothing of the page beside it: while something is searched for in it.
    public var fillsScreen = false {
        didSet { if fillsScreen != oldValue { withAnimation(Self.motion) { fit(window) } } }
    }
    /// Where the page is drawn at this moment, which a finger takes over from an animation.
    @ObservationIgnored var drawn: CGFloat = 0
    /// What the page stands on, in whose window the keyboard makes way for the list.
    @ObservationIgnored weak var ground: UIView?
    @ObservationIgnored private var grabbed: CGFloat = 0
    @ObservationIgnored private var window = Drawer.unmeasured
    @ObservationIgnored private var openedBy = AnalyticsEvent.DrawerOpening.button

    public init() {}

    /// The list's bar needs 354; the 44 left beside it close the drawer.
    static func width(on screen: CGFloat) -> CGFloat { min(354, screen - 44) }

    /// Whether a page as wide as a phone's is left beside the list: on any iPad that gives the app its whole screen. Not on a
    /// phone on its side, which is how it lies under the screen viewer.
    static func stands(in window: CGSize) -> Bool { window.width - width(on: window.width) >= 390 && window.height >= 480 }

    /// Whether a page let go at `x` comes to rest open: where the throw would take it decides, so a gentle flick counts.
    static func opens(from x: CGFloat, velocity: CGFloat, width: CGFloat) -> Bool { x + velocity * 0.42 > width / 2 }

    /// Where a finger at `x` holds the page: past the drawer's end it follows only a little.
    static func held(at x: CGFloat, width: CGFloat) -> CGFloat { max(0, x > width ? width + (x - width) * 0.18 : x) }

    /// Whether `list` is on the screen, or some of it.
    public func shows(_ list: AnalyticsEvent.DrawerList) -> Bool { (isShown || stands) && self.list == list }

    public func open() {
        guard !stands else { return }
        openedBy = .button
        rest(open: true)
    }

    /// `ended`: what closed it, for `drawer_used`.
    public func close(_ ended: AnalyticsEvent.DrawerEnd = .closed) {
        if stands, ended == .left { isLeft = true }
        guard isOpen else { return }
        Analytics.shared.capture(.drawerUsed(list, openedBy, ended))
        rest(open: false)
    }

    func fit(_ window: CGSize) {
        self.window = window
        stands = Self.stands(in: window)
        width = fillsScreen && !stands ? window.width : Self.width(on: window.width)
        hasWidePage = window.width - (stands ? width : 0) >= 640
        if stands {
            (isOpen, isShown, x) = (false, false, 0)
        } else if isOpen {
            x = width
        }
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
        if open {
            isShown = true
            ground?.window?.endEditing(true)
        }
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

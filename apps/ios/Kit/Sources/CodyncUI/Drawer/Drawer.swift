import CodyncKit
import Observation
import SwiftUI
import UIKit

/// The list under the page at its left, and where the page stands: at rest, under a finger or on its way
/// (docs/design/ui-conventions/phone-navigation.md#the-drawer).
@MainActor
@Observable
public final class Drawer {
    /// How wide a screen counts as until the first layout says.
    private static let unmeasured: CGFloat = 402

    /// How far the page stands aside, or where an animation takes it.
    private(set) var x: CGFloat = 0
    /// Open, or on its way there.
    public private(set) var isOpen = false
    /// Some of it is on the screen.
    public private(set) var isShown = false
    private(set) var width = Drawer.width(on: Drawer.unmeasured)
    /// The list takes the whole screen, nothing of the page beside it: while something is searched for in it.
    public var fillsScreen = false {
        didSet { if fillsScreen != oldValue { withAnimation(Self.motion) { fit(screen) } } }
    }
    /// Where the page is drawn at this moment, which a finger takes over from an animation.
    @ObservationIgnored var drawn: CGFloat = 0
    /// What the page stands on, in whose window the keyboard makes way.
    @ObservationIgnored weak var ground: UIView?
    @ObservationIgnored private var grabbed: CGFloat = 0
    @ObservationIgnored private var screen = Drawer.unmeasured
    @ObservationIgnored private var openedBy = AnalyticsEvent.DrawerOpening.button

    public init() {}

    /// The list's bar needs 354; the 44 left beside it close the drawer.
    static func width(on screen: CGFloat) -> CGFloat { min(354, screen - 44) }

    /// Whether a page let go at `x` comes to rest open: where the throw would take it decides, so a gentle flick counts.
    static func opens(from x: CGFloat, velocity: CGFloat, width: CGFloat) -> Bool { x + velocity * 0.42 > width / 2 }

    /// Where a finger at `x` holds the page: past the drawer's end it follows only a little.
    static func held(at x: CGFloat, width: CGFloat) -> CGFloat { max(0, x > width ? width + (x - width) * 0.18 : x) }

    public func open() {
        openedBy = .button
        rest(open: true)
    }

    /// `ended`: what closed it, for `drawer_used`.
    public func close(_ ended: AnalyticsEvent.DrawerEnd = .closed) {
        guard isOpen else { return }
        Analytics.shared.capture(.drawerUsed(openedBy, ended))
        rest(open: false)
    }

    /// For the list, and for a tab that comes in front of the one typed in (Android `TabLayer`). What was typed stays.
    public func putKeyboardAway() { ground?.window?.endEditing(true) }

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
        if open {
            isShown = true
            putKeyboardAway()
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

import SwiftUI
import UIKit

/// Grok Bot's motion, taken from its stylesheet and motion constants so ours feels the same.
/// With Reduce Motion on, Grok drops every duration to 0; use `Motion.reduced(_:)` for that.
public enum Motion {
    /// Hover and selection fills, tabs, chips, switch knob: `background-color .12s ease`.
    public static let hover = Animation.timingCurve(0.25, 0.1, 0.25, 1, duration: 0.12)
    /// A view switched in (the transcript on a new selection): `opacity .12s`.
    public static let fade = Animation.timingCurve(0.25, 0.1, 0.25, 1, duration: 0.12)
    /// Press feedback lands almost at once: `transform 50ms` (`--cursor-duration-instant`).
    public static let press = Animation.timingCurve(0.25, 0.1, 0.25, 1, duration: 0.05)
    /// Icon and glyph swaps, the sidebar rail morph: `.2s cubic-bezier(.22,1,.36,1)`.
    public static let morph = Animation.timingCurve(0.22, 1, 0.36, 1, duration: 0.2)
    /// Size and layout changes (panels growing, cards resizing): the critically damped
    /// `.3s` spring Grok writes as a `linear()` curve.
    public static let layout = Animation.spring(duration: 0.3, bounce: 0)
    /// The page moving off the drawer and back over it, taken over at the finger's speed.
    public static let drawer = Animation.spring(duration: 0.36, bounce: 0)
    /// The chosen tab's ground coming up to a finger as a lens, going along with it, and settling once it lifts.
    public static let lensUp = Animation.spring(duration: 0.28, bounce: 0.25)
    public static let lensAlong = Animation.interactiveSpring(duration: 0.12)
    public static let lensBack = Animation.spring(duration: 0.38, bounce: 0.22)
    /// A slightly slower, critically damped spring for a new chat message and its scroll.
    public static let conversation = Animation.spring(duration: 0.42, bounce: 0)
    /// A message going in at the end of a conversation pops in: `.24s cubic-bezier(.23,1,.32,1)` (Grok Bot's).
    public static let arrival = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.24)
    /// The reader's own message going in: slower and less front-loaded than `arrival`, so the rows are seen moving up.
    public static let send = Animation.timingCurve(0.33, 1, 0.68, 1, duration: 0.4)

    /// A Live Activity's phase change (working → needs you → done): a soft spring that
    /// finishes well inside the 2 s iOS gives activity updates.
    public static let activityPhase = Animation.spring(duration: 0.6, bounce: 0.3)

    /// A one-time outline flash fading out (a queued message back in the message box): the desktop's `0.7s` ease-out.
    public static let flash = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.7)

    /// `--ui-press-scale`.
    public static let pressScale: CGFloat = 0.98

    public static func reduced(_ animation: Animation, _ reduce: Bool) -> Animation? {
        reduce ? nil : animation
    }

    /// Runs a model change outside any view (connection state, account lists) with `layout`,
    /// so every screen showing it cross-fades instead of jumping. Honors Reduce Motion.
    @MainActor public static func animate(_ change: () -> Void) {
        let reduce = UIAccessibility.isReduceMotionEnabled
        withAnimation(reduced(layout, reduce), change)
    }
}

/// Grok's press: shrink to 98% in 50ms, spring back.
public struct PressScale: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? Motion.pressScale : 1)
            .animation(Motion.press, value: configuration.isPressed)
    }
}

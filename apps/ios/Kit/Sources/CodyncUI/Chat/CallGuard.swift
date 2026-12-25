import CodyncKit
import SwiftUI

/// What the one button at the end of a message box's row does.
enum ComposerButton {
    case interrupt, stop, call, send

    /// What it is to a Call that takes its place.
    fileprivate var replaced: AnalyticsEvent.CallReplaced? {
        switch self {
        case .interrupt: .interrupt
        case .stop: .stop
        case .send: .send
        case .call: nil
        }
    }
}

/// Keeps a press meant for the button that was there from starting a call. One button is Stop, Send and Call in turn, so
/// a press lands on Call when a reply ends just before it. A call starts only from a press that began on Call, once Call
/// has been there for `quiet`. A press without a beginning, as VoiceOver's, counts from when it acts.
@MainActor final class CallGuard {
    /// How long Call takes no press after it took another button's place: about what a person needs to see that the
    /// button changed and hold back a finger already on its way (desktop `CALL_QUIET_MS`, Android `CallGuard.QUIET_MS`).
    static let quiet: Duration = .milliseconds(500)

    private let capture: (AnalyticsEvent) -> Void
    private let now: () -> ContinuousClock.Instant
    private var shown: ComposerButton?
    /// What Call took the place of, and until when it takes no press; nil when the box opened with it.
    private var replaced: AnalyticsEvent.CallReplaced?
    private var quietUntil: ContinuousClock.Instant?
    /// The press under way: whether it began on Call, past the quiet time; nil between presses.
    private var isForCall: Bool?

    init(capture: @escaping (AnalyticsEvent) -> Void = { Analytics.shared.capture($0) },
         now: @escaping () -> ContinuousClock.Instant = { .now }) {
        self.capture = capture
        self.now = now
    }

    /// The button on screen now.
    func shows(_ button: ComposerButton) {
        if button == .call, let before = shown?.replaced {
            replaced = before
            quietUntil = now() + Self.quiet
        }
        shown = button
    }

    func pressBegan() { isForCall = takesPress }

    /// The press is over, whether it acted or not.
    func pressEnded() { isForCall = nil }

    /// A press on Call acts: whether it starts the call. One that doesn't starts the quiet time again, for taps in a row.
    func startsCall() -> Bool {
        if isForCall ?? takesPress { return true }
        quietUntil = now() + Self.quiet
        if let replaced { capture(.callPressIgnored(replaced: replaced)) }
        return false
    }

    private var takesPress: Bool { shown == .call && quietUntil.map { now() >= $0 } ?? true }
}

extension View {
    /// Tells `calls` of each press on this button. It goes on the button, not in its style: a gesture on the button's
    /// label takes the touch, and the button then does nothing.
    func guarded(by calls: CallGuard) -> some View { modifier(GuardedPress(calls: calls)) }
}

/// A finger that slides off the button and back is one press, though the button's `isPressed` turns false and true again
/// on the way, so a touch lasts until it lifts. Other presses (a hardware keyboard's) are `isPressed` alone.
private struct GuardedPress: ViewModifier {
    let calls: CallGuard
    @State private var isPressed = false
    @GestureState private var isTouched = false

    func body(content: Content) -> some View {
        content
            .buttonStyle(ReportedPress(isPressed: $isPressed))
            .simultaneousGesture(DragGesture(minimumDistance: 0).updating($isTouched) { _, touched, _ in touched = true })
            .onChange(of: isPressed || isTouched) { _, isDown in
                if isDown {
                    calls.pressBegan()
                } else {
                    // The button acts on the same touch, before or after this: only then is the press over.
                    Task { calls.pressEnded() }
                }
            }
    }
}

/// `PressScale` that says when the button is pressed.
private struct ReportedPress: ButtonStyle {
    @Binding var isPressed: Bool

    func makeBody(configuration: Configuration) -> some View {
        PressScale().makeBody(configuration: configuration)
            .onChange(of: configuration.isPressed) { _, pressed in isPressed = pressed }
    }
}

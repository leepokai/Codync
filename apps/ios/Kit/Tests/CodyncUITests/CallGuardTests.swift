import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// The one button of a message box, as it turns into Call under a finger, on a clock the test moves.
@MainActor struct CallGuardTests {
    @Test func aPressJustAfterStopBecameCallStartsNoCall() {
        let box = Box(.stop, .call)
        box.wait(CallGuard.quiet - .milliseconds(1))
        #expect(!box.press())
        box.wait(CallGuard.quiet)
        #expect(box.press())
        #expect(box.ignored == [.stop])
    }

    @Test func aPressThatBeganOnStopNeverStartsACallHoweverLongItIsHeld() {
        let box = Box(.stop)
        box.calls.pressBegan()
        box.calls.shows(.call)
        box.wait(.seconds(60))
        #expect(!box.calls.startsCall())
        #expect(box.ignored == [.stop])
    }

    @Test func tapsInARowOnStopStartNoCallWhenTheReplyEndsBetweenThem() {
        let box = Box(.stop, .call)
        for _ in 0..<5 {
            box.wait(CallGuard.quiet * 0.6)
            #expect(!box.press())
        }
    }

    @Test func aBoxThatOpensWithCallOrHasShownItAWhileCallsAtOnce() {
        #expect(Box(.call).press())
        let box = Box(.stop, .call)
        box.wait(CallGuard.quiet)
        // The box draws again with the same button.
        box.calls.shows(.call)
        #expect(box.press())
    }

    @Test(arguments: [(ComposerButton.send, AnalyticsEvent.CallReplaced.send), (.interrupt, .interrupt)])
    func theSecondTapOnWhatCallReplacedStartsNoCall(button: ComposerButton, replaced: AnalyticsEvent.CallReplaced) {
        let box = Box(button, .call)
        #expect(!box.press())
        #expect(box.ignored == [replaced])
    }

    /// VoiceOver acts on the button with no press before.
    @Test func aPressWithoutABeginningCountsFromWhenItActs() {
        let box = Box(.stop, .call)
        #expect(!box.calls.startsCall())
        box.wait(CallGuard.quiet)
        #expect(box.calls.startsCall())
    }

    @Test func aPressOnStopLetGoElsewhereLeavesNothingBehind() {
        let box = Box(.stop)
        box.calls.pressBegan()
        box.calls.pressEnded()
        box.calls.shows(.call)
        box.wait(CallGuard.quiet)
        #expect(box.calls.startsCall())
    }
}

@MainActor private final class Box {
    private(set) var ignored: [AnalyticsEvent.CallReplaced] = []
    private var clock = ContinuousClock.now
    private(set) lazy var calls = CallGuard(capture: { [unowned self] in
        if case let .callPressIgnored(replaced) = $0 { ignored.append(replaced) }
    }, now: { [unowned self] in clock })

    init(_ shown: ComposerButton...) { shown.forEach { calls.shows($0) } }

    func wait(_ time: Duration) { clock += time }

    /// One tap: whether it started a call.
    func press() -> Bool {
        calls.pressBegan()
        defer { calls.pressEnded() }
        return calls.startsCall()
    }
}

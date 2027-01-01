import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A finger as the keyboard's gestures ask about it.
private final class Finger: UITouch {
    private let under: UIView
    private let other: UIGestureRecognizer?
    /// When it came down, then when it last moved.
    var at: TimeInterval = 10

    init(on view: UIView, heardBy other: UIGestureRecognizer? = nil) {
        under = view
        self.other = other
        super.init()
    }

    override var view: UIView? { under }
    override var timestamp: TimeInterval { at }
    override var gestureRecognizers: [UIGestureRecognizer]? { other.map { [$0] } }
}

/// A drag that has come this far.
private final class Dragged: UIPanGestureRecognizer {
    private let way: CGPoint

    init(_ way: CGPoint) {
        self.way = way
        super.init(target: nil, action: nil)
    }

    override func translation(in view: UIView?) -> CGPoint { way }
}

/// A phone's page with something typed in its field.
@MainActor private final class TypedPage {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
    let controller = UIViewController()
    let away = KeyboardAway()
    let field: UIView & UITextInput

    init(field: UIView & UITextInput = UITextField()) {
        self.field = field
        window.rootViewController = controller
        field.frame = CGRect(x: 20, y: 80, width: 350, height: 44)
        controller.view.addSubview(field)
        window.makeKeyAndVisible()
        away.listen(in: window)
        field.becomeFirstResponder()
    }

    func close() { window.isHidden = true }

    /// What a finger on `view` can have the keyboard go by.
    func heard(on view: UIView) -> [KeyboardGesture] {
        [(KeyboardGesture.tap, away.tap as UIGestureRecognizer), (.drag, away.drag)]
            .filter { away.gestureRecognizer($0.1, shouldReceive: Finger(on: view)) }.map(\.0)
    }

    /// Whether the keyboard goes as the finger has moved this far, `seconds` after it came down.
    func goes(_ x: CGFloat, _ y: CGFloat, after seconds: TimeInterval = 0.1, heardBy other: UIGestureRecognizer? = nil) -> Bool {
        let finger = Finger(on: controller.view, heardBy: other)
        guard away.gestureRecognizer(away.drag, shouldReceive: finger) else { return false }
        finger.at += seconds
        return away.gestureRecognizerShouldBegin(Dragged(CGPoint(x: x, y: y)))
    }
}

@MainActor struct KeyboardAwayTests {
    @Test func aTapOnEmptyGroundAndADragDownAreTheKeyboards() {
        let page = TypedPage()
        defer { page.close() }
        #expect(page.field.isFirstResponder)
        #expect(page.heard(on: page.controller.view) == [.tap, .drag])
        #expect(page.goes(0, 12), "down")
        #expect(page.goes(8, 12), "down, a little to the side")
        #expect(!page.goes(12, 8), "to the side")
        #expect(!page.goes(0, -12), "up")
        #expect(!page.goes(0, 12, after: 0.6), "held first, it lifts a row or picks words")
    }

    @Test func aTextKeepsItsTapsAndTheDragsItHasAUseFor() {
        let page = TypedPage()
        defer { page.close() }
        #expect(page.heard(on: page.field) == [.drag], "a tap puts the cursor there")

        let long = UITextView(frame: CGRect(x: 20, y: 200, width: 350, height: 60))
        long.text = String(repeating: "A line of a routine's instructions.\n", count: 20)
        page.controller.view.addSubview(long)
        long.layoutIfNeeded()
        #expect(page.heard(on: long).isEmpty, "it scrolls in its box")

        let picked = UITextView(frame: CGRect(x: 20, y: 300, width: 350, height: 200))
        picked.text = "Ship it on Monday"
        page.controller.view.addSubview(picked)
        picked.selectedRange = NSRange(location: 0, length: 4)
        #expect(page.heard(on: picked).isEmpty, "the drag moves an end of what is picked")
    }

    /// A terminal doesn't say that something is typed in it: the keyboard's coming does.
    @Test func aSignInsTerminalGivesItsKeyboardUpToo() {
        let terminal = TerminalBridge(session: TermSession(), background: Palette.background) { _ in }.make()
        let page = TypedPage(field: terminal)
        defer { page.close() }
        NotificationCenter.default.post(name: UIResponder.keyboardDidShowNotification, object: nil)
        #expect(page.heard(on: page.controller.view) == [.tap, .drag])
        #expect(page.heard(on: terminal) == [.drag], "a tap is the terminal's")
        page.away.putAway(.drag)
        #expect(!terminal.isFirstResponder)
    }

    @Test func nothingIsHeardWhileNothingIsTypedOrTheFieldSeesToItself() {
        let page = TypedPage()
        defer { page.close() }
        KeyboardAway.leftOut.add(page.field)
        #expect(page.heard(on: page.controller.view).isEmpty)
        KeyboardAway.leftOut.remove(page.field)
        #expect(page.heard(on: page.controller.view) == [.tap, .drag])
        page.field.resignFirstResponder()
        #expect(page.heard(on: page.controller.view).isEmpty)
    }

    @Test func whatWasTypedStaysAHalfComposedWordToo() {
        let field = UITextField()
        let page = TypedPage(field: field)
        defer { page.close() }
        field.insertText("Release ")
        field.setMarkedText("ㄓㄨ", selectedRange: NSRange(location: 2, length: 0))
        page.away.putAway(.drag)
        #expect(!field.isFirstResponder)
        #expect(field.text == "Release ㄓㄨ")
    }

    @Test func onlyWhatMovesASheetWaitsForTheDrag() {
        let page = TypedPage()
        defer { page.close() }
        func waits(_ other: UIGestureRecognizer) -> Bool { page.away.gestureRecognizer(page.away.drag, shouldBeRequiredToFailBy: other) }
        func list(in view: UIView) -> UIScrollView {
            let list = UIScrollView(frame: CGRect(x: 0, y: 0, width: 390, height: 400))
            list.contentSize = CGSize(width: 390, height: 900)
            list.contentInsetAdjustmentBehavior = .never
            view.addSubview(list)
            return list
        }

        let under = list(in: page.controller.view)
        #expect(!waits(under.panGestureRecognizer), "a page that is no sheet scrolls at once")

        let sheet = UIViewController()
        page.controller.present(sheet, animated: false)
        let shown = list(in: sheet.view)
        #expect(waits(shown.panGestureRecognizer), "at its top, a sheet's page moves the sheet")
        shown.contentOffset.y = 30
        #expect(!waits(shown.panGestureRecognizer), "scrolled down, it scrolls back")

        let frame = UIView(), slide = UIPanGestureRecognizer(), press = UITapGestureRecognizer()
        page.window.addSubview(frame)
        frame.addGestureRecognizer(slide)
        frame.addGestureRecognizer(press)
        #expect(waits(slide), "the view round the page moves the sheet")
        #expect(!waits(press))
    }

    /// The failure `keyboard_stayed` counts.
    @Test func aKeyboardThatStaysIsToldOf() async {
        final class Stuck: UITextField {
            override var canResignFirstResponder: Bool { false }
        }
        let page = TypedPage(field: Stuck())
        defer { page.close() }
        var told: [KeyboardGesture] = []
        page.away.stayed = { told.append($0) }
        page.away.putAway(.tap)
        #expect(await until(5) { told == [.tap] })
    }

    /// Hosted as the app's root has it: what matters is that the window itself is listened to, whatever page is over it.
    @Test func theAppsRootListensToItsWholeWindow() async {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
        window.rootViewController = UIHostingController(rootView: Text(verbatim: "A page").putsKeyboardAway())
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #expect(await until { window.gestureRecognizers?.filter { $0.delegate is KeyboardAway }.count == 2 })
    }

    /// A chat is read and scrolled while a message is typed; an artifact has its page's height back.
    @Test func aChatsMessageBoxKeepsItsKeyboardAndAnArtifactsDoesNot() async throws {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in FakeRemote(.ready(.relay)) }
        defer { store.retire() }
        var windows: [UIWindow] = []
        defer { windows.forEach { $0.isHidden = true } }
        func field(of box: some View) async throws -> UITextView {
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
            window.rootViewController = UIHostingController(rootView: box.environment(store))
            window.makeKeyAndVisible()
            windows.append(window)
            #expect(await until { window.firstTextView != nil })
            return try #require(window.firstTextView)
        }

        let artifact = Artifact(id: "a1", botId: "b1", title: "Weekly report", size: 1, sha256: "", createdAt: 1, updatedAt: 1, entryId: "e9")
        let message = try await field(of: ArtifactMessage(botId: "b1", artifact: artifact, drafted: true))
        let chat = try await field(of: Composer(botId: "b1", replyingTo: .constant(nil)))
        #expect(await until { KeyboardAway.leftOut.contains(chat) })
        #expect(!KeyboardAway.leftOut.contains(message), "shown first, so it would be left out by now")
    }
}

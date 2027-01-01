import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A finger as the keyboard's gestures ask about it.
private final class Finger: UITouch {
    private let under: UIView
    private let other: UIGestureRecognizer?
    /// When and where it came down, then when it last moved and where to.
    var at: TimeInterval = 10
    var place = CGPoint(x: 100, y: 300)

    init(on view: UIView, heardBy other: UIGestureRecognizer? = nil) {
        under = view
        self.other = other
        super.init()
    }

    override var view: UIView? { under }
    override var timestamp: TimeInterval { at }
    override func location(in _: UIView?) -> CGPoint { place }
    override var gestureRecognizers: [UIGestureRecognizer]? { other.map { [$0] } }
}

/// A phone's window with `page` in it.
@MainActor private func phoneWindow(_ page: UIViewController) -> UIWindow {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 640))
    window.rootViewController = page
    window.makeKeyAndVisible()
    return window
}

/// A phone's page with something typed in its field.
@MainActor private final class TypedPage {
    let window: UIWindow
    let controller: UIViewController
    let away = KeyboardAway()
    let field: UIView & UITextInput

    init(field: UIView & UITextInput = UITextField(), in controller: UIViewController = UIViewController(), keyboardUp: Bool = true) {
        self.field = field
        self.controller = controller
        window = phoneWindow(controller)
        field.frame = CGRect(x: 20, y: 80, width: 350, height: 44)
        controller.view.addSubview(field)
        away.listen(in: window)
        field.becomeFirstResponder()
        if keyboardUp { keyboard(up: true) }
    }

    func close() { window.isHidden = true }

    /// The keyboard comes up or goes below the screen, as iOS tells of it.
    func keyboard(up: Bool) {
        let screen = window.screen, height: CGFloat = up ? 300 : 0
        NotificationCenter.default.post(name: UIResponder.keyboardWillChangeFrameNotification, object: screen, userInfo: [
            UIResponder.keyboardFrameEndUserInfoKey: CGRect(x: 0, y: screen.bounds.maxY - height, width: screen.bounds.width, height: height),
        ])
    }

    /// What a finger on `view` can have the keyboard go by.
    func heard(on view: UIView) -> [KeyboardGesture] {
        [(KeyboardGesture.tap, away.tap as UIGestureRecognizer), (.drag, away.drag)]
            .filter { away.gestureRecognizer($0.1, shouldReceive: Finger(on: view)) }.map(\.0)
    }

    /// Whether the keyboard goes as the finger has moved this far, `seconds` after it came down. The pan itself counts none of
    /// that, as when the finger has come just far enough for it to ask.
    func goes(_ x: CGFloat, _ y: CGFloat, after seconds: TimeInterval = 0.1, heardBy other: UIGestureRecognizer? = nil) -> Bool {
        let finger = Finger(on: controller.view, heardBy: other)
        guard away.gestureRecognizer(away.drag, shouldReceive: finger) else { return false }
        finger.at += seconds
        finger.place.x += x
        finger.place.y += y
        return away.gestureRecognizerShouldBegin(away.drag)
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

    /// The ✓ of a half-height sheet: the sheet goes down with the keyboard, out from under the finger.
    @Test func aTapOnAControlIsTheControls() {
        let page = TypedPage()
        defer { page.close() }
        func shown(_ control: UIControl) -> UIControl {
            page.controller.view.addSubview(control)
            return control
        }
        let button = shown(UIButton(primaryAction: UIAction { _ in })), symbol = UIView()
        button.addSubview(symbol)
        #expect(page.heard(on: button) == [.drag])
        #expect(page.heard(on: symbol) == [.drag], "what is in it is the button too")
        let menu = UIButton()
        menu.menu = UIMenu(children: [UIAction(title: "Rename") { _ in }])
        menu.showsMenuAsPrimaryAction = true
        #expect(page.heard(on: shown(menu)) == [.drag], "it opens a menu")
        button.isEnabled = false
        #expect(page.heard(on: button) == [.tap, .drag], "there is nothing to press")
        #expect(page.heard(on: shown(UIControl())) == [.tap, .drag], "nobody hears it pressed")
    }

    /// The system's own bar, asked where a finger comes down: the ✓ SwiftUI puts there, and the title beside it, which the bar
    /// draws as a control too.
    @Test func inASystemBarOnlyTheButtonsKeepTheKeyboard() async throws {
        let page = TypedPage(in: UIHostingController(rootView: NavigationStack {
            Color.clear
                .navigationTitle(Text(verbatim: "Choose workspace"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) { IconButton("Save", systemImage: "checkmark") {}.environment(\.inSystemBar, true) }
                }
        }))
        defer { page.close() }
        page.field.frame.origin.y = 300
        func heard(at x: (CGRect) -> CGFloat) -> [KeyboardGesture]? {
            guard let bar = page.window.first(UINavigationBar.self) else { return nil }
            let place = bar.convert(CGPoint(x: x(bar.bounds), y: bar.bounds.midY), to: page.window)
            return page.window.hitTest(place, with: nil).map(page.heard)
        }
        _ = await until { heard { $0.maxX - 38 } == [.drag] }
        if let bar = page.window.first(UINavigationBar.self) {
            print("PROBE bar", bar.convert(bar.bounds, to: page.window), "window", page.window.bounds, page.window.safeAreaInsets)
            for x in stride(from: 10.0, through: bar.bounds.width - 5, by: 20) {
                let place = bar.convert(CGPoint(x: x, y: bar.bounds.midY), to: page.window)
                let hit = page.window.hitTest(place, with: nil)
                let chain = hit.map { Array(sequence(first: $0, next: \.superview)).map { view in
                    String(describing: type(of: view)) + ((view as? UIControl).map { "<control on:\($0.isEnabled) events:\($0.allControlEvents.rawValue) menu:\($0.isContextMenuInteractionEnabled)>" } ?? "")
                } } ?? []
                print("PROBE x", x, heard { _ in x } as Any, chain.prefix(7).joined(separator: " < "))
            }
        } else { print("PROBE no bar") }
        #expect(await until { heard { $0.maxX - 38 } == [.drag] }, "the ✓")
        #expect(heard { $0.midX } == [.tap, .drag], "the title")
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

    /// Or the keyboard's coming would stop the app for seconds.
    @Test func aTerminalDeepInItsSheetIsFoundAskingEachViewOnce() {
        final class Level: UIView {
            var asked = 0
            override var isFirstResponder: Bool {
                asked += 1
                return super.isFirstResponder
            }
        }
        let page = TypedPage()
        defer { page.close() }
        let levels = (0..<10).map { _ in Level() }
        let terminal = TerminalBridge(session: TermSession(), background: Palette.background) { _ in }.make()
        var above: UIView = page.controller.view
        for view in (levels as [UIView]) + [terminal] {
            above.addSubview(view)
            above = view
        }
        #expect(terminal.becomeFirstResponder())
        levels.forEach { $0.asked = 0 }
        NotificationCenter.default.post(name: UIResponder.keyboardDidShowNotification, object: nil)
        #expect(levels.map(\.asked) == Array(repeating: 1, count: levels.count))
        #expect(page.heard(on: page.controller.view) == [.tap, .drag])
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

    /// A hardware keyboard types without the one on the screen, so there a drag down is the sheet's at once.
    @Test func nothingIsHeardWhileNoKeyboardIsOnTheScreen() {
        let page = TypedPage(keyboardUp: false)
        defer { page.close() }
        #expect(page.field.isFirstResponder)
        #expect(page.heard(on: page.controller.view).isEmpty, "iOS needn't tell of a keyboard that never came")
        page.keyboard(up: true)
        #expect(page.heard(on: page.controller.view) == [.tap, .drag], "the hardware keyboard was taken away")
        page.keyboard(up: false)
        #expect(page.heard(on: page.controller.view).isEmpty, "and is there again")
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

        // As UIKit has a sheet: its page in a view no view controller has. Who presents it is not asked: a share sheet's is another app.
        let frame = UIView(), slide = UIPanGestureRecognizer(), press = UITapGestureRecognizer()
        page.window.addSubview(frame)
        frame.addGestureRecognizer(slide)
        frame.addGestureRecognizer(press)
        #expect(waits(slide), "the view round the page moves the sheet")
        #expect(!waits(press))

        let sheet = UIViewController()
        frame.addSubview(sheet.view)
        let shown = list(in: sheet.view)
        #expect(waits(shown.panGestureRecognizer), "at its top, a sheet's page moves the sheet")
        shown.contentOffset.y = 30
        #expect(!waits(shown.panGestureRecognizer), "scrolled down, it scrolls back")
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
        let window = phoneWindow(UIHostingController(rootView: Text(verbatim: "A page").putsKeyboardAway()))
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
            let window = phoneWindow(UIHostingController(rootView: box.environment(store)))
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

    /// A hook in the window before it has its place looks for the field where the field isn't. Nothing about the one that
    /// keeps the keyboard ever changes, so no update makes it look again.
    @Test func aHookFindsItsFieldOnceItIsLaidBehindIt() async throws {
        let window = phoneWindow(UIViewController())
        defer { window.isHidden = true }
        let page = try #require(window.rootViewController?.view)
        let field = UITextView(frame: CGRect(x: 20, y: 300, width: 300, height: 40))
        page.addSubview(field)
        let hook = FieldTextViewFinder()
        var found: [UITextView] = []
        hook.found = { found.append($0) }
        page.addSubview(hook)
        for _ in 0..<5 { await Task.yield() }
        #expect(found.isEmpty, "it has no place yet")

        hook.frame = field.frame
        #expect(await until { found == [field] })
    }
}

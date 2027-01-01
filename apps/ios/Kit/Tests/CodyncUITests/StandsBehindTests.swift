@testable import CodyncUI
import SwiftUI
import Testing
import UIKit

/// What a page had open over the screen goes with the page, once a link, an alert or a tap brought something else in front.
@MainActor struct StandsBehindTests {
    @Observable final class Place {
        var tab = 0
        var opened = false
    }

    private struct Tabs: View {
        @Bindable var place: Place

        var body: some View {
            TabView(selection: $place.tab) {
                Tab(value: 0) {
                    NavigationStack { Text(verbatim: "Chat").codyncSheet(isPresented: $place.opened) { Text(verbatim: "Details") } }
                        .environment(\.standsBehind, place.tab != 0)
                } label: { Text(verbatim: "Bots") }
                Tab(value: 1) { Text(verbatim: "Thread") } label: { Text(verbatim: "Threads") }
            }
        }
    }

    @Test func aSheetIsToldToCloseOnceAnotherTabIsInFrontOfItsPage() async {
        let place = Place()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: Tabs(place: place))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        place.opened = true
        #expect(await until(10) { window.rootViewController?.presentedViewController != nil })
        place.tab = 1
        // No further: the window of a package's test has no scene, and never finishes closing a sheet. thread-header.yaml sees it close.
        #expect(await until { !place.opened })
    }

    @Test(arguments: [true, false]) func theKeyboardMakesWayForTheDrawerHoweverItOpensAndForAnotherTab(opens: Bool) async {
        let drawer = Drawer()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: DrawerStage(drawer, swipes: true) { Text(verbatim: "List") } page: {
            TextField(text: .constant("")) { Text(verbatim: "Message") }
        })
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        func field(in view: UIView) -> UITextField? { view as? UITextField ?? view.subviews.lazy.compactMap(field).first }
        #expect(await until { field(in: window)?.becomeFirstResponder() == true })
        if opens { drawer.open() } else { drawer.putKeyboardAway() }
        #expect(await until { field(in: window)?.isFirstResponder == false })
    }
}

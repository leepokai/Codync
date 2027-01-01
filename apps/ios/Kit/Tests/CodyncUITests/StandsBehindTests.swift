@testable import CodyncUI
import SwiftUI
import Testing
import UIKit

/// What a page had open over the screen goes with the page, once a link, an alert or a tap brought something else in front.
@MainActor struct StandsBehindTests {
    @Observable final class Place {
        var tab = 0
        var opened = false
        /// Whose pages these are: each account's are drawn anew, as the app's root draws them.
        var account = 0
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

    private struct ListBesidePage: View {
        @Bindable var place: Place
        let drawer: Drawer

        var body: some View {
            DrawerStage(drawer) {
                Text(verbatim: "Bots").codyncSheet(isPresented: $place.opened) { Text(verbatim: "New bot") }
            } threads: { Text(verbatim: "Threads") } page: {
                // As wide as the window leaves it, as every page of the app is: the stage measures itself by it.
                Color.clear
            }
            .id(place.account)
        }
    }

    /// On an iPad the list stays beside the page a link opens: no drawer closes, and no tab changes over it.
    @Test func aSheetOfTheListBesideThePageIsToldToCloseOnceALinkLeadsElsewhere() async {
        let place = Place(), drawer = Drawer()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 1024, height: 1366))
        window.rootViewController = UIHostingController(rootView: ListBesidePage(place: place, drawer: drawer))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        #expect(await until { drawer.stands })
        place.opened = true
        #expect(await until(10) { window.rootViewController?.presentedViewController != nil })
        drawer.close(.left)
        #expect(await until { !place.opened })
        #expect(await until { !drawer.isLeft }, "the next sheet stays")
    }

    /// An account is left as a page is for a link, and its list goes in the same moment: the next account's hears of links too.
    @Test func aLinkClosesASheetOfTheListBesideThePageAfterTheAccountChangedToo() async {
        let place = Place(), drawer = Drawer()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 1024, height: 1366))
        window.rootViewController = UIHostingController(rootView: ListBesidePage(place: place, drawer: drawer))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        #expect(await until { drawer.stands })
        drawer.close(.left)
        place.account = 1
        #expect(await until { !drawer.isLeft })
        place.opened = true
        #expect(await until(10) { window.rootViewController?.presentedViewController != nil })
        drawer.close(.left)
        #expect(await until { !place.opened })
    }

    @Test func theKeyboardMakesWayForTheDrawerHoweverItOpens() async {
        let drawer = Drawer()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: DrawerStage(drawer) { Text(verbatim: "Bots") } threads: { Text(verbatim: "Threads") } page: {
            TextField(text: .constant("")) { Text(verbatim: "Message") }
        })
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        func field(in view: UIView) -> UITextField? { view as? UITextField ?? view.subviews.lazy.compactMap(field).first }
        #expect(await until { field(in: window)?.becomeFirstResponder() == true })
        drawer.open()
        #expect(await until { field(in: window)?.isFirstResponder == false })
    }
}

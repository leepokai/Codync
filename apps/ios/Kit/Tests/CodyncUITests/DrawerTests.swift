@testable import CodyncUI
import Foundation
import SwiftUI
import Testing
import UIKit

/// Where the page beside the drawer comes to rest, and how it follows a finger.
@MainActor struct DrawerTests {
    @Test func theListLeavesAStripOfThePageToCloseItBy() {
        #expect(Drawer.width(on: 402) == 354)
        #expect(Drawer.width(on: 1024) == 354)
        #expect(Drawer.width(on: 375) == 331)
        #expect(Drawer.width(on: 320) == 276)
    }

    @Test func aThrowDecidesWhereThePageRests() {
        // Let go without one, the nearer side wins.
        #expect(!Drawer.opens(from: 170, velocity: 0, width: 354))
        #expect(Drawer.opens(from: 180, velocity: 0, width: 354))
        #expect(Drawer.opens(from: 30, velocity: 400, width: 354))
        #expect(!Drawer.opens(from: 330, velocity: -400, width: 354))
    }

    @Test func thePageFollowsTheFingerButBarelyPastTheDrawersEnd() {
        #expect(Drawer.held(at: 120, width: 354) == 120)
        #expect(Drawer.held(at: -40, width: 354) == 0)
        #expect(abs(Drawer.held(at: 454, width: 354) - 372) < 0.01)
    }

    @Test func aSearchTakesTheWholeScreenAndGivesItBack() {
        let drawer = Drawer()
        drawer.fit(402)
        drawer.open()
        #expect(drawer.isOpen && drawer.isShown && drawer.x == 354)
        drawer.fillsScreen = true
        #expect(drawer.x == 402)
        drawer.fillsScreen = false
        #expect(drawer.x == 354)
    }

    @Test func oneListShowsAtATimeAndTheThreadsAreKeptOnceAskedFor() {
        let drawer = Drawer()
        drawer.fit(402)
        #expect(!drawer.listsThreads && !drawer.shows(.bots))
        drawer.list = .threads
        drawer.open()
        #expect(drawer.shows(.threads) && !drawer.shows(.bots))
        drawer.close()
        drawer.list = .bots
        #expect(drawer.listsThreads)
    }

    @Test func aTurnedPhoneKeepsAnOpenDrawerOpenAndAClosedOneClosed() {
        let drawer = Drawer()
        drawer.fit(402)
        drawer.open()
        drawer.fit(320)
        #expect(drawer.x == 276)
        drawer.close()
        #expect(!drawer.isOpen && drawer.x == 0)
        drawer.fit(402)
        #expect(drawer.x == 0)
    }

    @Test func inAWideWindowTheListStandsBesideThePage() {
        // An iPad mini held upright has just the room for both; a phone on its side is too low.
        #expect(Drawer.stands(in: CGSize(width: 744, height: 1133)) && !Drawer.stands(in: CGSize(width: 743, height: 1133)))
        #expect(!Drawer.stands(in: CGSize(width: 956, height: 440)))
        let drawer = Drawer()
        drawer.fit(402)
        drawer.open()
        drawer.fit(834)
        #expect(drawer.stands && drawer.shows(.bots) && !drawer.isOpen && drawer.x == 0)
        // A search keeps to the list's own place.
        drawer.fillsScreen = true
        #expect(drawer.width == 354)
        drawer.fillsScreen = false
        // The other tab's list takes its place at once.
        drawer.list = .threads
        #expect(drawer.shows(.threads) && !drawer.shows(.bots))
        // Made narrow again it is a drawer again, and closed.
        drawer.fit(402)
        #expect(!drawer.stands && !drawer.shows(.threads) && drawer.x == 0)
    }

    @Test func theListAndThePageShareAWideWindow() async {
        final class Places { var list = CGRect.zero, page = CGRect.zero }
        let places = Places()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 834, height: 700))
        window.rootViewController = UIHostingController(rootView: DrawerStage(Drawer()) {
            Color.clear.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { places.list = $0 }
        } threads: {
            EmptyView()
        } page: {
            Color.clear.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { places.page = $0 }
        })
        window.isHidden = false
        defer { window.isHidden = true }
        #expect(await until { places.page.minX == 354 && places.page.width == 480 })
        #expect(places.list.minX == 0 && places.list.width == 354)
        // Made as narrow as a phone, the page has it to itself.
        window.frame.size.width = 402
        #expect(await until { places.page.minX == 0 && places.page.width == 402 })
    }

    @Test func thePageIsWideByWhatTheListLeavesIt() {
        let drawer = Drawer()
        drawer.fit(834)
        #expect(!drawer.hasWidePage)
        drawer.fit(1032)
        #expect(drawer.hasWidePage)
    }

    @Test func aFingerTakesThePageOverWhereAnAnimationHasIt() {
        let drawer = Drawer()
        drawer.fit(402)
        drawer.open()
        // A third of the way there when the finger comes down.
        drawer.drawn = 118
        drawer.grab()
        drawer.drag(by: 20)
        #expect(drawer.x == 138)
        drawer.release(velocity: 0)
        #expect(!drawer.isOpen && drawer.x == 0)
    }

    /// The system holds the tabs in a controller of its own, which what hides the page around it doesn't reach. Asked of the
    /// tab's view: while VoiceOver is on, the controller's says it isn't hidden, whatever it was told.
    @Test func voiceOverReadsThePagesTabsOnlyWhileTheyAreInTheirPlace() async throws {
        let drawer = Drawer()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: DrawerStage(drawer) { Text(verbatim: "Bots") } threads: { Text(verbatim: "Threads") } page: {
            TabView { Tab { Text(verbatim: "Page") } label: { Text(verbatim: "Tab") } }
        })
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        func hidden() -> Bool? {
            let tabs = window.rootViewController?.children.compactMap { $0 as? UITabBarController }.first
            return tabs?.children.compactMap(\.viewIfLoaded).first?.accessibilityElementsHidden
        }

        #expect(await until { hidden() == false })
        drawer.open()
        #expect(await until { hidden() == true })
        drawer.close()
        #expect(hidden() == true, "still on its way back")
        #expect(await until { hidden() == false })
    }

    @Test func aChatCountsAsReadOnlyWhileNoDrawerCoversIt() async throws {
        let (storage, suite) = context()
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in FakeRemote(.ready(.direct)) }
        let drawer = Drawer()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: DrawerStage(drawer) { Text(verbatim: "Bots") } threads: { Text(verbatim: "Threads") } page: {
            NavigationStack { Text(verbatim: "Chat").readingConversation("b1") }
        }.environment(store).environment(\.scenePhase, .active))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        #expect(await until { store.readingViews.values.contains("b1") })
        drawer.open()
        #expect(await until { store.readingViews.isEmpty })
        drawer.close()
        #expect(await until { store.readingViews.values.contains("b1") })
    }
}

private extension Drawer {
    func fit(_ width: CGFloat) { fit(CGSize(width: width, height: 900)) }
}

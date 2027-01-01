@testable import CodyncUI
import SwiftUI
import Testing
import UIKit

/// A probe, never merged: when the system closes a sheet of a page that isn't in front. Each test's name says what it tries.
@MainActor struct SheetProbes {
    @Observable final class Place {
        var tab = 0
        var opened = false
        var tells = true
    }

    private struct Sheeted: View {
        @Bindable var place: Place
        var body: some View {
            NavigationStack { Text(verbatim: "Chat").sheet(isPresented: $place.opened) { Text(verbatim: "Details") } }
        }
    }

    private struct Tabs: View {
        @Bindable var place: Place
        var body: some View {
            TabView(selection: $place.tab) {
                Tab(value: 0) { Sheeted(place: place) } label: { Text(verbatim: "Bots") }
                Tab(value: 1) { Text(verbatim: "Thread") } label: { Text(verbatim: "Threads") }
            }
        }
    }

    private struct Told: View {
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

    private func shown(_ root: some View, _ place: Place) async -> UIWindow {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: root)
        window.makeKeyAndVisible()
        place.opened = true
        #expect(await until(10) { window.rootViewController?.presentedViewController != nil })
        return window
    }

    private func isClosed(_ window: UIWindow) async -> Bool { await until(6) { window.rootViewController?.presentedViewController == nil } }

    @Test func aWithoutTabs() async {
        let place = Place()
        let window = await shown(Sheeted(place: place), place)
        place.opened = false
        #expect(await isClosed(window))
    }

    @Test func bItsTabInFront() async {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        place.opened = false
        #expect(await isClosed(window))
    }

    @Test func cClosedAndTabInOneTurn() async {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        place.opened = false
        place.tab = 1
        #expect(await isClosed(window))
    }

    @Test func dClosedThenTabATenthLater() async throws {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        place.opened = false
        try await Task.sleep(for: .milliseconds(100))
        place.tab = 1
        #expect(await isClosed(window))
    }

    @Test func eTabThenClosedLater() async throws {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        place.tab = 1
        try await Task.sleep(for: .milliseconds(300))
        place.opened = false
        #expect(await isClosed(window))
    }

    @Test func fTabThenClosedThenBack() async throws {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        place.tab = 1
        try await Task.sleep(for: .milliseconds(300))
        place.opened = false
        try await Task.sleep(for: .milliseconds(300))
        place.tab = 0
        #expect(await isClosed(window))
    }

    @Test func gUIKitClosesItInFront() async {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        window.rootViewController?.dismiss(animated: true)
        #expect(await isClosed(window))
    }

    @Test func hUIKitClosesItAndSwiftUIKnows() async {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        window.rootViewController?.dismiss(animated: true)
        #expect(await until(6) { !place.opened })
    }

    @Test func iTabThenUIKitClosesIt() async throws {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        place.tab = 1
        try await Task.sleep(for: .milliseconds(300))
        window.rootViewController?.dismiss(animated: true)
        #expect(await isClosed(window))
    }

    @Test func jUIKitWithoutAnimationInFront() async {
        let place = Place()
        let window = await shown(Tabs(place: place), place)
        window.rootViewController?.dismiss(animated: false)
        #expect(await isClosed(window))
    }

    /// The fix as it is, then back on its page: nothing is left of the sheet, and it opens again.
    @Test func kToldThenBackAndOpenedAgain() async throws {
        let place = Place()
        let window = await shown(Told(place: place), place)
        place.tab = 1
        #expect(await isClosed(window))
        #expect(!place.opened)
        place.tab = 0
        try await Task.sleep(for: .milliseconds(500))
        #expect(window.rootViewController?.presentedViewController == nil)
        place.opened = true
        #expect(await until(6) { window.rootViewController?.presentedViewController != nil })
        place.opened = false
        #expect(await isClosed(window))
    }

    /// Whether the package's tests run in an app at all.
    @Test func lThereIsAnApplication() {
        let app: UIApplication? = UIApplication.shared
        #expect(app != nil)
        #expect(app?.connectedScenes.isEmpty == false)
    }
}

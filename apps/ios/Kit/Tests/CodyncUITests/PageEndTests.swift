@testable import CodyncKit
@testable import CodyncUI
import Foundation
import SwiftUI
import Testing
import UIKit

/// The end of a page the row of tabs stands on.
@MainActor struct PageEndTests {
    private final class Heard {
        var times = 0
        var end: CGFloat = 0
    }

    /// Starts over with anything in its environment, as the sheets over a page do.
    private struct Page: View {
        let heard: Heard
        @Environment(\.self) private var everything

        var body: some View {
            let _ = (everything, heard.times += 1)
            Color.clear.onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { heard.end = $0 }
        }
    }

    /// Or a field that lets go of it as its key is saved, sheets deep over the page, takes the sheets along (login-profiles.yaml).
    @Test func aKeyboardMovesThePagesEndAndLeavesItsEnvironmentAlone() async {
        let heard = Heard()
        let suite = "page-end-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let accounts = AccountStore(storage: SharedStore.Context(accountID: "account", suite: suite), cloud: nil)
        defer { accounts.retire() }
        let page = UIHostingController(rootView: Page(heard: heard).overTabRow().environment(\.tabRowTop, 72).environment(accounts))
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = page
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        // Clear of the row and of the 32 that fade over it.
        #expect(await until { heard.end == 874 - 72 - 32 })
        let times = heard.times
        page.additionalSafeAreaInsets.bottom = 300
        #expect(await until { heard.end == 874 - 300 })
        #expect(heard.times == times)
    }
}

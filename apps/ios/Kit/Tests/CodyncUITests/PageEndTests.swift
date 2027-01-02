@testable import CodyncKit
@testable import CodyncUI
import Foundation
import SwiftUI
import Testing
import UIKit

/// The end of a page the row of tabs stands on.
@MainActor struct PageEndTests {
    @MainActor @Observable final class Heard {
        var asked = 0
        @ObservationIgnored var end: CGFloat = 0
        /// The app's own values in the page's environment (`@Entry`), as of the last time it was asked.
        @ObservationIgnored var told: (asked: Int, environment: [String]) = (-1, [])

        func environment() async -> [String] {
            asked += 1
            #expect(await until { told.asked == asked })
            return told.environment
        }
    }

    private struct Page: View {
        let heard: Heard

        var body: some View {
            Teller(heard: heard).id(heard.asked)
                .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { heard.end = $0 }
        }
    }

    /// A new one for each question: SwiftUI leaves a view its old environment when only what it never read has changed. The
    /// sheets get the new one.
    private struct Teller: View {
        let heard: Heard
        @Environment(\.self) private var everything

        var body: some View {
            let _ = { let d = everything.description
                print("PROBE length \(d.count) lines \(d.split(separator: "\n").count)")
                for r in d.ranges(of: "tabRowTop").prefix(3) { let i = d.index(r.lowerBound, offsetBy: -120, limitedBy: d.startIndex) ?? d.startIndex; let j = d.index(r.upperBound, offsetBy: 60, limitedBy: d.endIndex) ?? d.endIndex; print("PROBE at " + d[i..<j].replacingOccurrences(of: "\n", with: "⏎")) }
                print("PROBE start " + d.prefix(300).replacingOccurrences(of: "\n", with: "⏎")) }()
            let entries = everything.description.split(separator: "\n").map(String.init).filter { $0.contains("(__Key_") }
            let _ = heard.told = (heard.asked, entries)
            Color.clear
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
        let environment = await heard.environment()
        #expect(environment.contains { $0.contains("tabRowTop") })
        page.additionalSafeAreaInsets.bottom = 300
        // On top of what the phone keeps for its own bar.
        #expect(await until { heard.end == 874 - window.safeAreaInsets.bottom - 300 })
        // The first answer after a change is still the old one.
        for _ in 1...3 { #expect(await heard.environment() == environment) }
    }
}

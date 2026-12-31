import SwiftUI
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// With no computer paired (setup skipped, or the last one removed) the Browser page says so, instead of a blank page
/// under its title.
@MainActor @Test func theBrowserPageSaysThereIsNoComputer() throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let accounts = AccountStore(storage: storage, cloud: nil)
    defer { accounts.retire() }
    #expect(accounts.computers.isEmpty)
    func pixels(_ page: some View) throws -> Data {
        let image = try #require(ImageRenderer(content: page.frame(width: 390, height: 700)).cgImage)
        return try #require(image.dataProvider?.data) as Data
    }
    let says = try pixels(EmptyState(title: "No computer yet", systemImage: "globe").background(Palette.background))
    #expect(try pixels(BrowserManager { _ in }.environment(accounts)) == says)
}

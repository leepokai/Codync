import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// Threads' old Sort by status moving to Group by status (2.57.0).
@Test func sortByStatusOnStartsTheThreadsGroupedByStatusOnce() throws {
    let cases: [(old: Bool?, grouping: ThreadGrouping)] = [(true, .status), (false, .bot), (nil, .bot)]
    for (old, grouping) in cases {
        let suite = "ListLayoutTests.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(ThreadGrouping.bot.rawValue, forKey: ListLayout.threadsGroup)
        if let old { defaults.set(old, forKey: "threadsByStatus") }
        ListLayout.moveThreadsByStatus(in: defaults)
        #expect(defaults.string(forKey: ListLayout.threadsGroup) == grouping.rawValue)
        #expect(defaults.object(forKey: "threadsByStatus") == nil)
    }
}

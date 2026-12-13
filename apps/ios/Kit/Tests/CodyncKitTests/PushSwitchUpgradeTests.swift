import Foundation
import Testing
@testable import CodyncKit

/// 2.28.0's one push switch becomes each saved computer's own switch, once.
struct PushSwitchUpgradeTests {
    private let suite = "CodyncKitTests.\(UUID().uuidString)"
    private var defaults: UserDefaults { UserDefaults(suiteName: suite)! }

    private func context(_ accountID: String?) -> SharedStore.Context {
        let context = SharedStore.Context(accountID: accountID, suite: suite)
        context.computers = [Computer(id: "\(accountID ?? "local")-desk", name: "Desk", signKey: "key")]
        return context
    }

    @Test func anOldSwitchTurnedOffTurnsOffEveryComputerAndIsRemoved() {
        defer { defaults.removePersistentDomain(forName: suite) }
        let contexts = [context(nil), context("user_a")]
        defaults.set(false, forKey: "notificationsEnabled")
        SharedStore.Context.splitPushSwitch(from: defaults, into: contexts)
        #expect(contexts.allSatisfy { $0.computers.allSatisfy { $0.notificationLevel == .off } })
        #expect(defaults.object(forKey: "notificationsEnabled") == nil)
    }

    @Test func anOldSwitchLeftOnOrNeverSetChangesNothing() {
        defer { defaults.removePersistentDomain(forName: suite) }
        let contexts = [context(nil)]
        defaults.set(true, forKey: "notificationsEnabled")
        SharedStore.Context.splitPushSwitch(from: defaults, into: contexts)
        SharedStore.Context.splitPushSwitch(from: defaults, into: contexts)
        #expect(contexts[0].computers.first?.notificationLevel == nil)
        #expect(defaults.object(forKey: "notificationsEnabled") == nil)
    }

    @Test func aLaterLaunchKeepsWhatThePhoneChoseSince() {
        defer { defaults.removePersistentDomain(forName: suite) }
        let contexts = [context(nil)]
        defaults.set(false, forKey: "notificationsEnabled")
        SharedStore.Context.splitPushSwitch(from: defaults, into: contexts)
        contexts[0].computers = contexts[0].computers.map { var computer = $0; computer.notificationLevel = nil; return computer }
        SharedStore.Context.splitPushSwitch(from: defaults, into: contexts)
        #expect(contexts[0].computers.first?.notificationLevel == nil)
    }

    /// What an app before levels saved: the switch beside each computer, in every account context.
    @Test func aSavedSwitchBecomesALevelAndItsFieldIsRemoved() throws {
        defer { defaults.removePersistentDomain(forName: suite) }
        func saved(_ id: String, _ field: String) -> String { #"{"id":"\#(id)","name":"Desk","signKey":"key","urls":[]\#(field)}"# }
        let old = "[\(saved("off", #","notifications":false"#)),\(saved("on", #","notifications":true"#)),\(saved("unset", ""))]"
        // An account no session lists yet is converted too.
        let keys = ["computers", "account.\(SharedStore.Context.digest("user_b")).computers"]
        for key in keys { defaults.set(Data(old.utf8), forKey: key) }
        SharedStore.Context.convertPushSwitches(suite: suite)
        SharedStore.Context.convertPushSwitches(suite: suite)
        for account in [nil, "user_b"] {
            let computers = SharedStore.Context(accountID: account, suite: suite).computers
            #expect(computers.map(\.notificationLevel) == [.off, nil, nil])
        }
        for key in keys {
            let data = try #require(defaults.data(forKey: key))
            #expect(!String(decoding: data, as: UTF8.self).contains(#""notifications""#))
        }
    }
}

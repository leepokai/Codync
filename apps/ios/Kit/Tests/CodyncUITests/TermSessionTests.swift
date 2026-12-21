import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor
private func onlineStore(_ remote: FakeRemote, suite: String) async -> BotStore {
    var computer = randomComputer("Mac")
    computer.cloud = nil
    let store = BotStore(computer: computer, storage: SharedStore.Context(accountID: nil, suite: suite)) { _ in remote }
    store.setActive(true)
    _ = await until { await remote.subscribed }
    await remote.emit(#"{"type":"hello","hostId":"h1","rev":1}"#)
    _ = await until { store.connection == .online }
    return store
}

@MainActor @Test func sixTermStreamEndsWithNoExitCodeDoNotGiveUp() async throws {
    let suite = "TermSessionTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let remote = FakeRemote(.ready(.direct))
    await remote.scriptTerm(Array(repeating: .end, count: 6) + [.exit(0)])
    let store = await onlineStore(remote, suite: suite)
    defer { store.retire() }
    let session = TermSession(retryDelay: .milliseconds(10))
    await session.run(store, backend: "claude-acp", step: .login, method: nil)
    #expect(await remote.termSubscriptions == 7)
    #expect(session.exitCode == 0)
    #expect(session.error == nil)
}

@MainActor @Test func termSessionGivesUpOnlyOnceFailingWhileOnlineTakesItsBudget() async throws {
    let suite = "TermSessionTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let remote = FakeRemote(.ready(.direct))
    // Six quick failures, the old limit, stay well under the budget; the seventh run exits.
    await remote.scriptTerm(Array(repeating: .fail, count: 6) + [.exit(1)])
    let store = await onlineStore(remote, suite: suite)
    defer { store.retire() }
    let session = TermSession(retryDelay: .milliseconds(10), budget: ReconnectBudget(limit: .seconds(5)))
    await session.run(store, backend: "claude-acp", step: .login, method: nil)
    #expect(session.exitCode == 1)
    #expect(session.error == nil)

    await remote.scriptTerm(Array(repeating: .fail, count: 1_000))
    let failing = TermSession(retryDelay: .milliseconds(10), budget: ReconnectBudget(limit: .milliseconds(200), perAttempt: .milliseconds(50)))
    await failing.run(store, backend: "claude-acp", step: .login, method: nil)
    #expect(failing.exitCode == nil)
    #expect(failing.error != nil)
}

@MainActor @Test func aTermStreamOpenLongerThanTheBudgetDropsOnceWithoutGivingUp() async throws {
    let suite = "TermSessionTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let remote = FakeRemote(.ready(.direct))
    await remote.scriptTerm([.outputThenFail(after: .milliseconds(400)), .exit(0)])
    let store = await onlineStore(remote, suite: suite)
    defer { store.retire() }
    let session = TermSession(retryDelay: .milliseconds(10), budget: ReconnectBudget(limit: .milliseconds(200), perAttempt: .milliseconds(50)))
    await session.run(store, backend: "claude-acp", step: .login, method: nil)
    #expect(await remote.termSubscriptions == 2)
    #expect(session.exitCode == 0)
    #expect(session.error == nil)
}

@Test func reconnectBudgetCountsOnlyTimeWhileReachable() {
    var budget = ReconnectBudget(limit: .seconds(30))
    let away = (0..<60).map { _ in budget.failed(after: .seconds(1), reachable: false) }
    #expect(!away.contains(true))
    let reachable = (0..<29).map { _ in budget.failed(after: .seconds(1), reachable: true) }
    #expect(!reachable.contains(true))
    let last = budget.failed(after: .seconds(1), reachable: true)
    #expect(last)
    budget.reset()
    // A stream open for minutes that then dropped is one failure of five seconds.
    let long = (0..<5).map { _ in budget.failed(after: .seconds(120), reachable: true) }
    #expect(!long.contains(true))
}

@Test func aFailedStartSaysWhetherTheComputerRefusedOrIsTooOld() {
    typealias Failure = AnalyticsEvent.SetupTerminalFailure
    #expect(Failure.start(after: HostError.unreachable) == .start)
    #expect(Failure.start(after: HostError.http(404, "unknown method")) == .outdatedHost)
    #expect(Failure.start(after: HostError.http(400, "`step` is install or login: unknown variant `node`")) == .outdatedHost)
    #expect(Failure.start(after: HostError.http(400, "Claude Code is not installed")) == .refused)
    #expect(Failure.start(after: HostError.versionRefused(.updateHost(version: nil, minimum: "2.58.1"))) == .outdatedHost)
    #expect(Failure.start(after: HostError.versionRefused(.updateApp(minimum: "9.0.0"))) == .refused)
}

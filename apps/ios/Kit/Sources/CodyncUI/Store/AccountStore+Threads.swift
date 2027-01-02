import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "Threads")

/// The Threads tab: the thread it opens with, or a new one in its place.
public extension AccountStore {
    enum ThreadsPage {
        case new
        /// Its computer hasn't sent the thread yet.
        case awaited
        case thread(ThreadTarget)
    }

    /// The thread the tab shows or waits for; nil while a new one stands in it.
    var shownThread: ThreadReference? { startsThread ? nil : lastThread }

    var threadsPage: ThreadsPage {
        guard shownThread != nil else { return .new }
        return thread.map(ThreadsPage.thread) ?? .awaited
    }

    func show(_ target: ThreadTarget) {
        startsThread = false
        lastThread = target.reference
        thread = target
    }

    /// A thread known only by its place (a notification's): shown at once where this phone has it, else once its computer
    /// sends it.
    func show(_ reference: ThreadReference) {
        if let held = held(reference) { return show(held) }
        startsThread = false
        lastThread = reference
        thread = nil
    }

    /// One left without a word starts over, as the last thread sent.
    func startThread() {
        if !startsThread, !newThreadHasWords { newThread = nil }
        startsThread = true
    }

    /// Another tab came to the front: a new thread left without a word gives its place back to the last one.
    func leaveThreads() { if !newThreadHasWords { startsThread = false } }

    /// What changes the answer to where the awaited thread is.
    struct Awaited: Equatable {
        let thread: ThreadReference?
        let held, listed: Bool
    }

    var awaited: Awaited {
        Awaited(thread: lastThread, held: lastThread.flatMap(held) != nil,
                listed: lastThread.flatMap { stores[$0.computerId] }?.rosterIsCurrent == true)
    }

    /// Looks for the awaited thread: among what its computer sent, then its older ones, page by page. One that is gone
    /// makes way for a new thread.
    func findThread() async {
        guard let wanted = lastThread, thread == nil else { return }
        if let held = held(wanted) { return show(held) }
        guard let store = stores[wanted.computerId] else { return closeThread { $0 == wanted } }
        // Asked again once its bots are in.
        guard store.rosterIsCurrent else { return }
        do {
            let task = try await store.findTask(of: wanted.botId, where: wanted.names)
            guard !retired, !Task.isCancelled, wanted == lastThread, thread == nil else { return }
            if let task, let item = item(wanted.computerId, botId: wanted.botId) { return show(ThreadTarget(of: item, task: task)) }
            Analytics.shared.capture(.threadGone(wanted.name.isTask ? .launch : .notification))
            closeThread { $0 == wanted }
        } catch {
            // Asked again with the next connection.
            log.info("thread not found yet: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Starts the new thread as `choice` says on its computer, `store`, and shows it once it runs, or after `wait` as one that
    /// waits behind others; unless something else is in the tab by then.
    func begin(_ text: String, as choice: NewThreadChoice, on store: BotStore, setup: ThreadSetup?, wait: Duration = .seconds(10)) async throws {
        let (botId, taskId) = try await store.startThread(botId: choice.botId, text: text, setup: setup)
        // Words typed since are for the next one.
        store.clearComposerDraft(BotStore.newThreadDraft, sent: text)
        (lastNewThread, newThread) = (choice.forNext, nil)
        let began = ThreadReference(computerId: store.computer.id, botId: botId, name: .task(taskId))
        // The place is its own from now on: left meanwhile, the tab comes back to it.
        if shownThread == nil { (startsThread, lastThread, thread) = (true, began, nil) }
        await store.waitForThread(botId: botId, taskId: taskId, at: wait)
        if startsThread, lastThread == began { show(began) }
    }

    /// The highest dot of the threads in `roster` that the tab doesn't show.
    func otherThreads(in roster: [RosterItem]) -> NotificationDot? {
        roster.flatMap { item in
            item.bot.work.filter { ThreadTarget(of: item, task: $0).reference != shownThread }
        }.highestDot(\.dot)
    }

    /// The computers the lists show (`hidden`: the ones left out).
    func shownStores(hidden: String) -> [BotStore] {
        ComputerSelection(all: computers.map(\.id), hidden: hidden).shown.compactMap { stores[$0] }
    }

    // MARK: what a new thread can start with

    /// The bots of `roster` a thread can start with: not a group or the box without a bot, on a computer that starts threads,
    /// connected or not.
    func threadBots(in roster: [RosterItem]) -> [RosterItem] {
        roster.filter { !$0.bot.isGroup && !$0.bot.plain && stores[$0.ref.computerId]?.startsThreads == true }
    }

    /// The computers a thread without a bot can start on, of those shown (`hidden`: the ones left out): the connected ones, or
    /// every one while none is.
    func plainThreadStores(hidden: String) -> [BotStore] {
        let able = shownStores(hidden: hidden).filter { $0.startsThreadsWithoutBot && !$0.readySeats(on: AgentLogin(backend: "")).isEmpty }
        let connected = able.filter { $0.connection == .online }
        return connected.isEmpty ? able : connected
    }

    /// Whether a new thread has a bot or a computer to start with.
    func canStartThread(in roster: [RosterItem], hidden: String) -> Bool {
        !threadBots(in: roster).isEmpty || !plainThreadStores(hidden: hidden).isEmpty
    }
}

extension AccountStore {
    /// The next launch opens with what the tab showed, as far as this phone has it.
    func reopenThread() {
        thread = lastThread.flatMap(held)
        leaveThreads()
    }

    /// The thread `gone` speaks of isn't there any more: a new one takes its place.
    func closeThread(where gone: (ThreadReference) -> Bool) {
        guard !retired, let lastThread, gone(lastThread) else { return }
        self.lastThread = nil
        thread = nil
    }

    private var newThreadHasWords: Bool {
        stores.values.contains { !$0.composerDraft(for: BotStore.newThreadDraft).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    private func held(_ reference: ThreadReference) -> ThreadTarget? {
        guard let item = item(reference.computerId, botId: reference.botId),
              let task = stores[reference.computerId]?.heldTask(of: reference.botId, where: reference.names) else { return nil }
        return ThreadTarget(of: item, task: task)
    }
}

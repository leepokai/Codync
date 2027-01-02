import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "BotStore")

extension BotStore {
    /// Events (catch-up since `rev`, then live) for as long as the link stays ready.
    func runEvents(_ client: HostClient) async {
        var backoff: Double = 1
        while !Task.isCancelled {
            do {
                try await refreshHello(client)
                guard !Task.isCancelled, !retired else { return }
                if mismatch != nil {
                    // Reached, but nothing to sync until one side updates. A host update restarts
                    // the link (and this loop) anyway; this catches one that doesn't.
                    setConnection(.online)
                    try await Task.sleep(for: hostUpdateOffer() == .updating ? Self.updatingRecheck : Self.mismatchRecheck)
                    continue
                }
                // A refetch the link cut short starts over: only one whole catch-up says what the computer still has.
                if refetched != nil { refetchAll() }
                requestedSince = rev
                windowFloors = [:]
                var catchUpLeft = 0
                for try await event in client.events(since: requestedSince, client: "ios") {
                    guard !Task.isCancelled, !retired else { return }
                    setConnection(.online)
                    backoff = 1
                    apply(event)
                    // An event that restarted the stream leaves the refetch to the new one.
                    guard !Task.isCancelled else { return }
                    if case let .hello(_, _, _, _, _, _, catchUp) = event {
                        // A host before 2.32.0 doesn't say how long its catch-up is: the held entries go first.
                        catchUpLeft = catchUp ?? 0
                    } else if catchUpLeft > 0 {
                        catchUpLeft -= 1
                    } else {
                        continue
                    }
                    if catchUpLeft == 0 { finishCatchUp() }
                }
            } catch is CancellationError {
                return
            } catch {
                if Task.isCancelled || retired { return }
                log.info("stream ended: \(error.localizedDescription)")
                if case let HostError.unauthorized(message) = error {
                    setConnection(.unauthorized(message))
                    return
                }
            }
            // Waiting for the next stream, the roster can fall behind. A cancelled task's stream is already replaced.
            if !Task.isCancelled { streamCaughtUp = false }
            try? await Task.sleep(for: .seconds(backoff))
            backoff = min(backoff * 2, 20)
        }
    }

    /// Asked on every (re)connect: the host may have been updated while this app was away.
    private func refreshHello(_ client: HostClient) async throws {
        iconsEpoch &+= 1
        let epoch = iconsEpoch
        let data: Data
        if let channel = client.transport as? ChannelTransport {
            data = try await channel.helloForSync()
        } else {
            data = try await client.transport.call("hello", body: Data(), timeout: 20)
        }
        let h: Hello
        do {
            h = try JSONDecoder().decode(Hello.self, from: data)
        } catch let error as DecodingError {
            // Its version and `minApp` still say which side to update.
            let version = try JSONDecoder().decode(HostVersion.self, from: data)
            guard !Task.isCancelled, !retired else { return }
            log.error("undecodable hello from host \(version.version)")
            noteHostVersion(version)
            Motion.animate { unreadable = true }
            if mismatch == nil { throw error }
            return
        }
        guard !Task.isCancelled, !retired else { return }
        // hello first: whatever the version change shows (notices, reminders) reads it.
        guard epoch == iconsEpoch else { return }
        iconsRevision = -1
        let opening = hello == nil, shown = showsBotThreadStatus
        hello = h
        // The Threads list opened sorted by another switch than the computer's: it moves now.
        if opening, let move = AnalyticsEvent.ThreadListMove.status(shown: shown, cached: cachedBotThreadStatus, now: showsBotThreadStatus) {
            Analytics.shared.capture(.threadListMovedOnOpen(move))
        }
        resetOlderThreads()
        applyIcons(h.icons ?? [:], revision: h.iconsRevision ?? 0)
        noteSyncStamp(Self.syncStamp(h))
        noteHostVersion(HostVersion(version: h.version, minApp: h.minApp))
        // A reconnect, including the one a lagged stream asks for, fills the pin rows in again.
        if h.workflows == true {
            Task { [weak self] in
                guard let self else { return }
                await self.reloadWorkflows()
                // Workflow events are live only: an open detail or run can miss the run ending or an approval
                // while the phone was away. Bump both reloads after the summaries are back.
                workflowReload += 1
                workflowRunReload += 1
            }
        } else {
            workflows = []
        }
    }

    /// A copy synced under another mirror format or host schema may lack fields or hold rows a migration changed:
    /// fetch it all again, underneath what's shown.
    private func noteSyncStamp(_ stamp: String) {
        if let cacheStamp, cacheStamp != stamp { refetchAll() }
        cacheStamp = stamp
    }

    private func noteHostVersion(_ new: HostVersion) {
        if let hostVersion, hostVersion.version != new.version {
            // Another host: its update is done, and what the last one sent no longer says anything.
            rewound = false
            unreadable = false
            hostUpdate = nil
        }
        // An update notice may appear or go away with it.
        if new != hostVersion { Motion.animate { hostVersion = new } }
    }

    private func apply(_ event: HostEvent) {
        switch event {
        case let .icons(icons, revision):
            applyIcons(icons, revision: revision)
        case let .hello(id, hostRev, newUsage, newScreen, newNetwork, setups, _):
            let otherHost = hostId.map { $0 != id } ?? false
            if otherHost {
                // Different host database: start over.
                resetMirror()
            }
            hostId = id
            setUsage(newUsage)
            screen = newScreen
            network = newNetwork
            // A run that ended while this app was away is no news: only changes seen live are.
            resyncAgentSetups(setups ?? [])
            runsSetups = setups != nil
            let hostRewound = hostRev < rev
            if hostRewound { rev = 0 }
            windowFloors = requestedSince > 0 && !hostRewound ? loadedFloors() : [:]
            catchUpRev = hostRev
            bump(rev)
            if otherHost || hostRewound {
                Analytics.shared.capture(.mirrorStartedOver(cause: otherHost ? .otherHost : .hostRewound, during: .stream))
                // This stream started at the old cursor and brings nothing below it: what the mirror let go of (the
                // bots, above all) comes back only from a stream at rev 0 (#1391).
                if requestedSince > 0 { restartEvents() }
            }
        case .bot(let received):
            let bot = putHostBot(received)
            dropEndedThreads()
            bump(bot.rev)
            onBotUpdated?(bot)
            onRosterChanged?()
            checkListedEmpty()
            if bot.unseen > 0 { acknowledgeVisibleConversations(bot.id) }
            acknowledgeVisibleThreads(of: bot)
        case let .botDeleted(id, r):
            let elsewhere = deletedHere.remove(id) == nil
            removeComposerDrafts(for: id)
            bots[id] = nil
            entries[id] = nil
            dropEndedThreads()
            windowFloors[id] = nil
            bump(r)
            if selection == id { selection = nil }
            onBotDeleted?(id, elsewhere)
            onRosterChanged?()
        case let .entry(e):
            if Self.isOutsideLoadedWindow(e, floor: windowFloors[e.botId], held: entries[e.botId]?.contains { $0.id == e.id } == true) {
                bump(e.rev)
                break
            }
            upsert(e)
            if let card = e.data.artifact { artifacts.announce(card) }
            bump(e.rev)
            acknowledgeVisibleConversations(e.botId, entry: e)
        case let .threadEntry(thread, e):
            putThreadEntry(e, thread: thread)
            bump(e.rev)
            acknowledgeVisibleConversations(thread, entry: e)
        case let .call(cue):
            // The computer decides what the voice hears; this device hands each cue over once.
            guard let id = UUID(uuidString: cue.call), let call = voiceCalls[id], cue.seq > heardCues[id, default: 0] else { break }
            heardCues[id] = cue.seq
            call.hear(cue)
        case let .usage(u):
            setUsage(u)
        case let .models(backend, loginProfile, list):
            keepModels(list, for: AgentLogin(backend: backend, loginProfile: loginProfile))
        case let .screen(s):
            screen = s
        case let .browser(state):
            hello?.browser = state
        case let .network(view):
            network = view
        case let .agentSetups(setups):
            applyAgentSetups(setups)
        case let .name(name):
            hello?.name = name
        case let .autoOrder(on):
            hello?.autoOrder = on
        case let .botThreadStatus(on):
            hello?.botThreadStatus = on
        case let .autoResend(on):
            hello?.autoResend = on
        case let .threadKeepDays(days):
            hello?.threadKeepDays = days
            resetOlderThreads()
        case let .artifact(artifact):
            artifacts.upsert(artifact)
        case .resync:
            restartEvents()
        case .skipped:
            break
        case let .undecodable(type):
            // Never skip past data we couldn't read: rewind once and fetch everything again.
            log.error("undecodable \(type) event")
            if !rewound {
                rewound = true
                refetchAll()
                restartEvents()
            } else if !unreadable {
                Motion.animate { unreadable = true }
                // A newer host this app can't follow: stop syncing and ask for an update.
                if mismatch != nil { restartEvents() }
            }
        case let .workflow(event):
            applyWorkflow(event)
        case let .botComputers(botId):
            botComputersReload[botId, default: 0] += 1
        }
        // Workflow and bot computers events carry no rev and are not part of the bot mirror.
        switch event {
        case .workflow, .botComputers: return
        default: break
        }
        scheduleSave()
    }

    private func resetMirror() {
        iconsRevision = -1
        composerDrafts = [:]
        persistComposerDrafts()
        removeComposerFiles { _ in true }
        bots = [:]
        entries = entries.mapValues { $0.filter { $0.id.hasPrefix("local-") } }.filter { !$0.value.isEmpty }
        threadEntries = [:]
        resetOlderThreads(forget: true)
        selection = nil
        onRosterChanged?()
        rev = 0
        hostId = nil
        historyComplete = []
        windowFloors = [:]
        screen = nil
        refetched = nil
        workflows = []
        deletedWorkflows = []
        saveCache()
    }

    /// Fetches everything again from rev 0, underneath what's shown: the chats keep their entries until the
    /// catch-up has all arrived (`finishRefetch`).
    private func refetchAll() {
        rev = 0
        refetched = []
        historyComplete = []
    }

    /// The catch-up from rev 0 brought only each chat's newest entries and never says one is gone, so the held
    /// ones it didn't bring go: an older one kept would hide the gap from `loadOlder`, which pages from the
    /// oldest one held. Messages still sending stay.
    private func finishRefetch() {
        guard let kept = refetched else { return }
        refetched = nil
        entries = entries.mapValues { $0.filter { $0.id.hasPrefix("local-") || kept.contains($0.id) } }
            .filter { !$0.value.isEmpty }
    }

    /// Resubscribes from the current `rev` on the same link.
    private func restartEvents() {
        guard let client, eventsTask != nil else { return }
        eventsTask?.cancel()
        eventsTask = Task { [weak self] in await self?.runEvents(client) }
    }

    private func bump(_ r: Int64) { rev = max(rev, r) }

    /// This stream's catch-up is over: what was cut short is dropped, and the roster matches the host. The hello's count
    /// says so, never its rev, which can be ahead of every event (a write no event carries).
    private func finishCatchUp() {
        finishRefetch()
        // More may have been said in another computer's group than its catch-up holds.
        groupsToRead.formUnion(groupsElsewhere)
        streamCaughtUp = true
        caughtUp = true
        // `rosterIsCurrent` turned true even if no bot changed.
        onRosterChanged?()
    }

    /// Per bot, the lowest synced `seq` in the mirror (optimistic entries don't count).
    /// Only entries the mirror had at `requestedSince`: newer ones (a send's RPC response landing
    /// before this hello) come again in this catch-up and say nothing about the window.
    private func loadedFloors() -> [String: Int64] {
        entries.compactMapValues { list in
            list.filter { $0.seq > 0 && $0.seq != .max && $0.rev <= requestedSince }.map(\.seq).min()
        }
    }

    /// An entry event the mirror doesn't hold, below the floor the mirror had
    /// when this connection started: it existed before the window and arrives only because its
    /// rev was bumped (a rewrite, a reaction). Inserting it would hide the gap from `loadOlder`,
    /// which pages from the oldest loaded `seq`; history paging brings it. `seq` follows insert
    /// order, so anything created since the mirror was last synced sits above the floor.
    static func isOutsideLoadedWindow(_ e: Entry, floor: Int64?, held: Bool) -> Bool {
        guard !held, let floor else { return false }
        return e.seq < floor
    }

    /// A thread no task names any more is gone from the computer too; its transcript goes with it.
    private func dropEndedThreads() {
        guard !threadEntries.isEmpty else { return }
        let named = Set(bots.values.flatMap(\.work).compactMap(\.thread))
        threadEntries = threadEntries.filter { named.contains($0.key) }
    }

    func upsert(_ e: Entry) { upsert([e], of: e.botId) }

    /// Entries of one chat that came together, so whoever shows it hears of them once.
    func upsert(_ new: [Entry], of botId: String) {
        // Only while it is on: writing through the optional tells whoever read it (each open chat, by `canLoadOlder`) even while
        // it is nil.
        if refetched != nil { refetched?.formUnion(new.map(\.id)) }
        var list = entries[botId] ?? []
        let changed = new.filter { Self.place($0, in: &list) }
        if !changed.isEmpty { entries[botId] = list }
    }

    /// Whether `list` changed: a late API response mustn't undo a newer SSE update.
    private static func place(_ e: Entry, in list: inout [Entry]) -> Bool {
        if let i = list.firstIndex(where: { $0.id == e.id }) {
            guard e.rev >= list[i].rev else { return false }
            list[i] = e
        } else {
            // Replace the optimistic copy of a message we sent.
            if e.kind == "user", let nonce = e.data.clientNonce, !nonce.isEmpty {
                list.removeAll { $0.id == "local-\(nonce)" }
            }
            if let last = list.last, last.seq > e.seq, e.seq > 0 {
                let i = list.firstIndex { $0.seq > e.seq } ?? list.endIndex
                list.insert(e, at: i)
            } else {
                list.append(e)
            }
        }
        return true
    }

    func setUsage(
        _ u: Usage, activeContext: SharedStore.Context = SharedStore.activeContext,
        reloadKind: (String) -> Void = UsageWidgets.reloadKind
    ) {
        guard u != usage, !retired else { return }
        usage = u
        storage.usage[computer.id] = u
        if storage.id == activeContext.id, storage.lastComputerId == computer.id { UsageWidgets.reload(using: reloadKind) }
    }
}

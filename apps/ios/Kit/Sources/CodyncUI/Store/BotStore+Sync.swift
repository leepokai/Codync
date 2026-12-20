import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "BotStore")

extension BotStore {
    func clearEventStream() {
        eventStream = nil
        historyStream = nil
    }

    private var threadRevisionForHello: Int64 {
        max(threadHistoryRevision, threadEntries.values.lazy.flatMap { $0 }.map(\.rev).max() ?? 0)
    }

    /// Events (catch-up since `rev`, then live) for as long as the link stays ready.
    func runEvents(_ client: HostClient) async {
        var backoff: Double = 1
        defer { if !Task.isCancelled { clearEventStream() } }
        while !Task.isCancelled {
            do {
                let knownCursor = rev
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
                if restoringRoster != nil { clearRestoredMirror() }
                if refetched != nil { refetchAll() }
                requestedSince = rev
                // A page accepted later can be ahead of this stream's hello without a restore.
                let knownHistoryRevision = chatHistoryRevision
                let knownThreadRevision = threadRevisionForHello
                windowFloors = [:]
                var catchUpLeft = 0
                var reportedArtifactRegression = false
                let stream = UUID()
                let link = try await client.threadWriteGeneration()
                for try await event in client.events(since: requestedSince, client: "ios") {
                    guard !Task.isCancelled, !retired else { return }
                    setConnection(.online)
                    backoff = 1
                    apply(event, stream: stream, knownCursor: knownCursor, knownHistoryRevision: knownHistoryRevision,
                          knownThreadRevision: knownThreadRevision) {
                        guard catchUpLeft > 0, !reportedArtifactRegression else { return }
                        reportedArtifactRegression = true
                        captureAnalytics(.libraryTitleRevisionRegressed)
                    }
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
                    if catchUpLeft == 0 { finishCatchUp(link: link) }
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
            if !Task.isCancelled { clearEventStream() }
            try? await Task.sleep(for: .seconds(backoff))
            backoff = min(backoff * 2, 20)
        }
    }

    /// Asked on every (re)connect: the host may have been updated while this app was away.
    private func refreshHello(_ client: HostClient) async throws {
        iconsEpoch &+= 1
        let epoch = iconsEpoch
        let h: Hello
        do {
            h = try await client.hello()
        } catch let error as DecodingError {
            // Its version and `minApp` still say which side to update.
            let version: HostVersion = try await client.call("hello")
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

    private func apply(_ event: HostEvent, stream: UUID, knownCursor: Int64, knownHistoryRevision: Int64,
                       knownThreadRevision: Int64, onArtifactRegression: () -> Void) {
        switch event {
        case let .icons(icons, revision):
            applyIcons(icons, revision: revision)
        case let .hello(id, hostRev, newUsage, newScreen, newNetwork, setups, _):
            historyStream = nil
            let sameHost = hostId == id
            let historyRewound = sameHost && hostRev < knownHistoryRevision
            let streamRewound = hostRev < requestedSince
            let cursorRewound = sameHost && hostRev < max(knownCursor, requestedSince)
            let restored = historyRewound || cursorRewound
            let threadHistoryRewound = sameHost && hostRev < knownThreadRevision
            if let hostId, hostId != id {
                // Different host database: start over.
                resetMirror()
            }
            hostId = id
            if restored || streamRewound {
                if restored {
                    if restoringRoster == nil {
                        captureAnalytics(cursorRewound ? .chatStreamRestoreRestart : .chatPageRestoreReset)
                        restoringRoster = Set(bots.keys)
                    }
                    clearRestoredMirror()
                } else {
                    dropSyncedChatEntries()
                }
                refetchAll()
                if restored { saveCache() }
                if requestedSince != 0 {
                    // The current catch-up won't replay pre-cursor rows from the backup.
                    scheduleSave()
                    restartEvents()
                    return
                }
            }
            setUsage(newUsage)
            screen = newScreen
            network = newNetwork
            // A run that ended while this app was away is no news: only changes seen live are.
            resyncAgentSetups(setups ?? [])
            runsSetups = setups != nil
            if !restored {
                if artifacts.details.values.contains(where: { ($0.rev ?? 0) > hostRev }) { resetArtifacts() }
                if threadHistoryRewound {
                    resetThreadHistory()
                } else if sameHost && hostRev < threadRevisionForHello {
                    captureAnalytics(.threadHistoryAheadOfHello)
                }
            }
            windowFloors = requestedSince > 0 ? loadedFloors() : [:]
            catchUpRev = hostRev
            bump(rev)
            eventStream = stream
        case .bot(let received):
            let bot = putHostBot(received)
            dropEndedThreads()
            releaseReplacedThreadComposers()
            bump(bot.rev)
            onBotUpdated?(bot)
            onRosterChanged?()
            if bot.unseen > 0 { acknowledgeVisibleConversations(bot.id) }
            acknowledgeVisibleThreads(of: bot)
        case let .botDeleted(id, r):
            bots[id] = nil
            let elsewhere = deletedHere.remove(id) == nil
            let restoring = restoringRoster != nil
            if restoring {
                // This deletion is part of the backup, not a request to discard this phone's work.
                entries[id] = entries[id]?.filter { $0.id.hasPrefix("local-") }
            } else {
                removeComposerDrafts(for: id)
                entries[id] = nil
            }
            dropEndedThreads()
            windowFloors[id] = nil
            bump(r)
            if !restoring { botWentAway(id, elsewhere: elsewhere) }
            onRosterChanged?()
        case let .entry(e):
            if Self.isOutsideLoadedWindow(e, floor: windowFloors[e.botId], held: entries[e.botId]?.contains { $0.id == e.id } == true) {
                bump(e.rev)
                break
            }
            upsert(e)
            if let card = e.data.artifact { artifacts.announce(card, stream: stream) }
            bump(e.rev)
            acknowledgeVisibleConversations(e.botId, entry: e)
        case let .threadEntry(thread, e):
            receiveLiveThreadEntry(e, thread: thread)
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
            if artifacts.upsert(artifact, stream: stream) == .titleRevisionRegressed { onArtifactRegression() }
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
        resetArtifacts()
        composerDrafts = composerDrafts.filter { composerDraftRecalls[$0.key] != nil || hasHeldEdit(forDraftKey: $0.key) }
        persistComposerDrafts()
        removeComposerFiles { composerDraftRecalls[$0] == nil && !hasHeldEdit(forDraftKey: $0) }
        bots = [:]
        dropSyncedChatEntries()
        threadEntries = threadEntries.mapValues { rows in
            rows.filter { row in
                guard let nonce = row.data.clientNonce, row.id == Entry.localId(nonce) else { return false }
                return recalledThreadSends[nonce] != nil
            }
        }.filter { !$0.value.isEmpty }
        threadRecallSends.removeAll()
        resetThreadHistory()
        resetOlderThreads(forget: true)
        selection = nil
        onRosterChanged?()
        rev = 0
        hostId = nil
        historyComplete = []
        windowFloors = [:]
        screen = nil
        refetched = nil
        restoringRoster = nil
        workflows = []
        deletedWorkflows = []
        saveCache()
    }

    private func clearRestoredMirror() {
        historyStream = nil
        dropSyncedChatEntries()
        resetOlderThreads(forget: true)
        if !bots.isEmpty {
            bots = [:]
            onRosterChanged?()
        }
    }

    private func botWentAway(_ id: String, elsewhere: Bool) {
        if selection == id { selection = nil }
        onBotDeleted?(id, elsewhere)
    }

    private func dropSyncedChatEntries() {
        chatHistoryRevision = 0
        entries = entries.mapValues { $0.filter { $0.id.hasPrefix("local-") } }.filter { !$0.value.isEmpty }
    }

    /// Fetches everything again from rev 0, underneath what's shown: the chats keep their entries until the
    /// catch-up has all arrived (`finishRefetch`).
    private func refetchAll() {
        rev = 0
        refetched = []
        historyComplete = []
        resetArtifacts()
        resetThreadHistory()
    }

    private func resetThreadHistory() {
        if threadSendEvidence.values.contains(.history) { captureAnalytics(.threadSendHistoryObservationReset) }
        pendingThreadRemovals.removeAll()
        threadSendEvidence.removeAll()
        threadSendRemovals.removeAll()
        checkedDraftRecalls.removeAll()
        threadHistoryRevision = 0
        threadHistoryEpoch += 1
        threadEntries = threadEntries.mapValues { $0.filter { $0.id.hasPrefix("local-") } }.filter { !$0.value.isEmpty }
    }

    /// The catch-up from rev 0 brought only each chat's newest entries and never says one is gone, so the held
    /// ones it didn't bring go: an older one kept would hide the gap from `loadOlder`, which pages from the
    /// oldest one held. Messages still sending stay.
    private func finishRefetch() {
        guard let kept = refetched else { return }
        refetched = nil
        chatHistoryRevision = 0
        entries = entries.mapValues { $0.filter { $0.id.hasPrefix("local-") || kept.contains($0.id) } }
            .filter { !$0.value.isEmpty }
    }

    /// Resubscribes from the current `rev` on the same link.
    private func restartEvents() {
        guard let client, eventsTask != nil else { return }
        eventsTask?.cancel()
        historyStream = nil
        eventsTask = Task { [weak self] in await self?.runEvents(client) }
    }

    private func bump(_ r: Int64) {
        rev = max(rev, r)
        if !caughtUp && rev >= catchUpRev { caughtUp = true }
    }

    /// This stream's catch-up is over: what was cut short is dropped, and the roster matches the host.
    private func finishCatchUp(link: Int?) {
        finishRefetch()
        if let restoring = restoringRoster {
            restoringRoster = nil
            let gone = restoring.subtracting(bots.keys)
            for id in gone { botWentAway(id, elsewhere: false) }
            if !gone.isEmpty { captureAnalytics(.botRosterPrunedAfterRestore) }
            scheduleSave()
        }
        historyLinkGeneration = link
        historyStream = eventStream
        releaseReplacedThreadComposers()
        settleRecalledThreadReceipts()
        reconcileThreadQueueRemovals()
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

    /// Drop synced entries for threads the roster no longer names, not messages held only on this device.
    private func dropEndedThreads() {
        guard !threadEntries.isEmpty else { return }
        let named = Set(bots.values.flatMap(\.work).compactMap(\.thread))
        threadEntries = threadEntries.reduce(into: [:]) { kept, row in
            let entries = named.contains(row.key) ? row.value : row.value.filter { $0.id.hasPrefix("local-") }
            if !entries.isEmpty { kept[row.key] = entries }
        }
    }

    func upsert(_ e: Entry) {
        refetched?.insert(e.id)
        var list = entries[e.botId] ?? []
        if let i = list.firstIndex(where: { $0.id == e.id }) {
            // A late API response mustn't undo a newer SSE update.
            guard e.rev >= list[i].rev else { return }
            list[i] = e
        } else {
            // Replace the optimistic copy of a message we sent.
            if e.kind == "user", e.data.removed != true || restoringRoster == nil, let nonce = e.data.clientNonce, !nonce.isEmpty {
                list.removeAll { $0.id == "local-\(nonce)" }
            }
            if let last = list.last, last.seq > e.seq, e.seq > 0 {
                let i = list.firstIndex { $0.seq > e.seq } ?? list.endIndex
                list.insert(e, at: i)
            } else {
                list.append(e)
            }
        }
        entries[e.botId] = list
    }

    func setUsage(_ u: Usage) {
        guard u != usage, !retired else { return }
        usage = u
        storage.usage[computer.id] = u
        onUsageChanged?(computer.id, u)
    }
}

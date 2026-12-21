import CodyncKit
import Foundation
import os

private let log = Logger(subsystem: "com.pokai.Codync", category: "BotStore")

extension BotStore {
    /// The client while the link is really up: not during a reconnect the grace period keeps
    /// quiet, nor right after coming back to the foreground, when the old link is already gone.
    var live: HostClient? {
        connection == .online && heldDrop == nil && eventsTask != nil && !retired ? client : nil
    }

    /// The client once the link is up. A reconnect in progress, or a cloud computer the relay is waking, is waited
    /// out (headers show it, see `shownConnection`), and an unreachable computer gets one fresh attempt first. A
    /// computer that is off or refusing this device throws at once; so does a wait that outlasts `deadline`.
    func ready(until deadline: ContinuousClock.Instant = .now + BotStore.actionPatience,
               requiringEventStream: Bool = false) async throws -> HostClient {
        var counted = false
        var retried = false
        defer { if counted { Motion.animate { waiting -= 1 } } }
        while !retired {
            if let live, !requiringEventStream || eventStream != nil { return live }
            switch connection {
            case .online, .connecting: break
            case .computerOffline where isWaking: break
            case .offline where !retried:
                // The link retries on a backoff of up to 30 s: with someone waiting, try now.
                retried = true
                restartStream()
            case .offline, .unpaired: throw HostError.unreachable
            // The relay reports when it comes back, so there is no attempt of ours to wait for.
            case let .computerOffline(lastSeen, _): throw HostError.computerOffline(lastSeen: lastSeen)
            case let .unauthorized(message): throw HostError.unauthorized(message)
            }
            guard ContinuousClock.now < deadline else { break }
            if !counted {
                counted = true
                Motion.animate { waiting += 1 }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw isWaking ? HostError.computerWaking : HostError.unreachable
    }

    /// Runs `op` once the link is up. With `replay`, only for calls the computer can safely get
    /// twice, a call the link dropped under is tried again after the reconnect.
    func withLink<T>(replay: Bool = false, requiringEventStream: Bool = false,
                     _ op: @MainActor (HostClient) async throws -> T) async throws -> T {
        let deadline = ContinuousClock.now + Self.actionPatience
        while true {
            let client = try await ready(until: deadline, requiringEventStream: requiringEventStream)
            do {
                return try await op(client)
            } catch let error as HostError where replay && error.isTransient && ContinuousClock.now < deadline {
                log.info("retrying after: \(error.localizedDescription)")
                try await Task.sleep(for: .milliseconds(500))
            }
        }
    }

    /// Fire-and-forget actions; only what waiting and retrying couldn't settle reaches the dialog.
    private func perform(replay: Bool = false, _ op: @escaping @MainActor (HostClient) async throws -> Void) {
        Task { await attempt(replay: replay, op) }
    }

    /// `perform` for a caller that waits: whether the computer took it. A refusal runs `undo`, taking
    /// back what the action already showed, before it reaches the dialog.
    @discardableResult
    private func attempt(replay: Bool = false, undo: @MainActor () -> Void = {}, refused: ((String) -> Void)? = nil,
                         _ op: @MainActor (HostClient) async throws -> Void) async -> Bool {
        do {
            try await withLink(replay: replay, op)
            return true
        } catch {
            undo()
            if let refused { refused(error.localizedDescription) } else { lastError = error.localizedDescription }
            return false
        }
    }

    public func stop(_ botId: String) { perform(replay: true) { try await $0.stop(botId) } }
    public func newSession(_ botId: String, via: NewSessionVia = .menu) { perform { try await $0.newSession(botId, via: via) } }

    /// Whether a chat can be rewound (`rewind`, `rewindPoint`): on a supported host.
    public var rewinds: Bool { hostSupported }
    /// Whether the computer's host takes memory edits (`memoryEditHost`); false before hello.
    public var editsMemory: Bool { (hostVersion?.version).map { !AppVersion.isBelow($0, memoryEditHost) } ?? false }

    /// Whether a rewind to `entry` (in `thread`, else the bot's chat) can take the bot's folder back too.
    public func rewindPoint(_ entry: Entry, in thread: WorkThread?) async -> Bool {
        let point = try? await withLink {
            try await $0.rewindPoint(botId: thread?.botId ?? entry.botId, entryId: entry.id, taskId: thread?.taskId)
        }
        return point ?? false
    }

    /// Takes the chat back to the user's `entry` (`rewind`): sync takes it and what followed out of every client, and
    /// its text goes back to the message box, before an unsent draft. With `folder` the bot's folder goes back too; the
    /// dialog says when it couldn't.
    public func rewind(_ entry: Entry, folder: Bool, in thread: WorkThread?) {
        let draftKey = thread?.draftKey ?? entry.botId
        perform { client in
            let done = try await client.rewind(botId: thread?.botId ?? entry.botId, entryId: entry.id,
                                               taskId: thread?.taskId, folder: folder)
            self.setComposerDraft(done.refilled(keeping: self.composerDraft(for: draftKey)), for: draftKey)
            switch done.folder {
            case .unavailable:
                self.lastError = L10n.tr("The chat was rewound. The bot's folder has no saved version from then, so it stayed as it is.")
            case .failed: self.lastError = L10n.tr("The chat was rewound, but the bot's folder couldn't go back.")
            case .kept, .restored: break
            }
        }
    }
    /// A call's audio is on: the lead speaks first, on the call (an older host, which has no lead, never gets this).
    public func callStarted(_ botId: String, call: String) {
        guard bots[botId]?.lead == true else { return }
        perform { try await $0.callStarted(botId, call: call) }
    }
    /// The head of the chain again, off the fallback it runs on: the bot's own agent, or with `taskId` that thread's.
    public func switchBack(_ botId: String, taskId: String? = nil) {
        perform(replay: true) { try await $0.switchBack(botId, taskId: taskId) }
    }

    /// The scheduled resend (`Resend`) of `botId`'s chat doesn't go.
    public func cancelResend(_ botId: String) { perform(replay: true) { try await $0.cancelResend(botId) } }

    /// Whether a bot chat's message box picks with `setChatModel` (else it saves the bot); false before hello.
    public var picksChatModel: Bool { hello?.chatModel == true }

    /// The bot chat's message box pick (`setChatModel`); its answer is the bot as it is now. Not replayed: the next
    /// pick sends its own.
    public func setChatModel(_ botId: String, pick: ThreadPick) async throws {
        let bot = try await withLink { try await $0.setChatModel(botId: botId, pick: pick) }
        _ = putHostBot(bot)
    }

    /// Whether a thread the user picked an agent for can follow its bot again here; false before hello.
    public var followsBot: Bool { hello?.threadFollow == true }

    /// `botId`'s task `taskId` runs on its bot's agent, login and model again; sync brings its row with it.
    public func followBot(_ botId: String, taskId: String) {
        perform(replay: true) { try await $0.followBot(botId: botId, taskId: taskId) }
    }

    /// `botId`'s task `taskId` drops the permissions, Fast mode and compaction it keeps of its own and takes its bot's
    /// threads' again (`setThreadOptions` with `follow`); sync brings its row with it.
    public func useBotSettings(_ botId: String, taskId: String) {
        perform(replay: true) { try await $0.setThreadOptions(botId: botId, taskId: taskId, options: .followBot) }
    }

    // MARK: dev servers

    /// A refusal shows; the bot's next update shows the rest.
    public func devServerAction(_ action: DevServer.Action, botId: String, id: String) {
        perform { try await $0.devServer(action, botId: botId, id: id) }
    }

    func devServerLogs(botId: String, id: String) async throws -> String {
        try await withLink(replay: true) { try await $0.devServerLogs(botId: botId, id: id) }
    }

    // MARK: remote screen

    /// Takes control from bots (they can still look) or hands it back.
    public func screenTakeover(_ on: Bool) {
        perform(replay: true) { [weak self] in self?.screen = try await $0.screenTakeover(on) }
    }

    /// Quick reactions offered on every message (Slack's hover bar).
    public static let quickReactions = ["👍", "❤️", "😂", "🎉", "👀", "✅"]

    /// Toggles the user's reaction; shown at once, then replaced by the host's copy.
    public func react(_ entry: Entry, _ emoji: String) {
        guard let i = entries[entry.botId]?.firstIndex(where: { $0.id == entry.id }) else { return }
        var reactions = entries[entry.botId]?[i].data.reactions ?? []
        if let at = reactions.firstIndex(of: emoji) { reactions.remove(at: at) } else { reactions.append(emoji) }
        entries[entry.botId]?[i].data.reactions = reactions
        perform { client in
            let e = try await client.react(entryId: entry.id, emoji: emoji)
            self.upsert(e)
        }
    }

    /// Sends a queued message now: into the bot's running turn when its agent can take it, else as its next turn. It
    /// leaves the queue once the computer says so.
    /// `thread`: the task's thread the message waits in, not a chat.
    public func steer(_ entry: Entry, in thread: WorkThread? = nil) {
        answer(entry, "steer") { try await $0.steer(botId: thread?.botId ?? entry.botId, entryId: entry.id, taskId: thread?.taskId) }
    }

    /// Takes back a queued message. A thread row leaves only when the computer says it was removed.
    public func unqueue(_ entry: Entry, in thread: WorkThread? = nil) {
        if let thread {
            guard entry.botId == thread.threadId, entry.isQueued, entry.data.removed != true,
                  !entry.isToldToThread, !entry.id.isEmpty, entry.seq > 0, entry.seq < .max,
                  let hostId, !hostId.isEmpty else { return }
            let epoch = threadHistoryEpoch
            answer(entry, "unqueue", replay: false) { _ in
                try await self.removeQueuedThreadEntry(entry, in: thread, host: hostId, epoch: epoch)
            }
            return
        }
        let mark = { (removed: Bool?) in
            guard let i = self.entries[entry.botId]?.firstIndex(where: { $0.id == entry.id }) else { return }
            Motion.animate { self.entries[entry.botId]?[i].data.removed = removed }
        }
        mark(true)
        Task {
            await attempt(undo: { mark(nil) }) {
                try await $0.unqueue(botId: entry.botId, entryId: entry.id)
            }
        }
    }

    /// Edit on a queued message (`recallQueued`): once the computer takes it out of the queue, its words go to the box
    /// `draftKey` before what was there, its files with the box's (still on the computer, sent again by id), and the
    /// quote back to the chat's box (`lastRecall`). Too late or gone, the box stays and the reason shows. Its row's
    /// buttons wait meanwhile. Only this device's box gets it.
    public func recallQueued(_ entry: Entry, in thread: WorkThread? = nil) {
        guard !retired, answering[entry.id] == nil else { return }
        let key = thread?.draftKey ?? entry.botId
        let source: ThreadDraftRecall?
        if let thread {
            guard entry.botId == thread.threadId, entry.isQueued, !entry.isToldToThread,
                  !entry.id.isEmpty, entry.seq > 0, entry.seq < Int64.max, let hostId,
                  !threadDraftBusy(thread),
                  (composerDraftRecalls[key] ?? []).allSatisfy({ matchesRecallScope($0, thread: thread) }) else { return }
            source = ThreadDraftRecall(computerId: computer.id, hostId: hostId, thread: thread, entryId: entry.id, seq: entry.seq)
        } else {
            source = nil
        }
        let merged = !composerDraft(for: key).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !composerFiles(for: key).isEmpty
        let hold = thread == nil ? nil : holdThreadSendForRecall(entry)
        let nonce = hold?.nonce
        let epoch = threadHistoryEpoch
        // Never replayed after a reconnect: the host took it out once, and a second ask answers `gone`.
        answer(entry, "edit", replay: false) { client in
            let back: RecallAnswer
            let reconnected: Bool
            let moved: Bool
            let confirmedLink: ThreadWriteLink?
            if let source {
                let thread = source.thread
                @MainActor func checkMirror() throws {
                    guard !self.retired, self.matchesRecallScope(source, thread: thread),
                          self.threadHistoryEpoch == epoch else { throw HostError.unreachable }
                }
                @MainActor func checkTarget() throws {
                    guard self.isCurrentDraftTarget(thread),
                          (self.composerDraftRecalls[key] ?? []).allSatisfy({ self.matchesRecallScope($0, thread: thread) }) else {
                        throw HostError.unreachable
                    }
                }
                let link = try await self.readyForThreadWrite()
                try checkMirror()
                try checkTarget()
                do {
                    back = try await self.recallThreadForEdit(thread, entryId: entry.id, draftMerged: merged, link: link)
                } catch RecalledDraftBlock.hostNeedsUpdate {
                    if let hold, !hold.previouslyHeld, let local = self.localThreadSend(hold.nonce, thread: thread.threadId) {
                        self.releaseRefusedThreadRecall(local, nonce: hold.nonce)
                    }
                    self.blockRecalledDraft(.hostNeedsUpdate)
                    return
                }
                try checkMirror()
                // A new stream may confirm the same mirror; its generation is not the reply's identity.
                let current = try await self.readyForThreadWrite()
                try checkMirror()
                moved = self.bots[thread.botId] != nil && !self.isCurrentDraftTarget(thread)
                if !moved { try checkTarget() }
                reconnected = current.stream != link.stream
                confirmedLink = current
            } else {
                back = try await client.recallQueued(botId: entry.botId, entryId: entry.id, draftMerged: merged)
                reconnected = false
                moved = false
                confirmedLink = nil
            }
            guard !self.retired else { return }
            let local: Entry? = nonce.flatMap { nonce in
                guard self.threadRecallSends[nonce]?.entryId == entry.id else { return nil }
                return self.localThreadSend(nonce, thread: entry.botId)
            }
            if !moved, nonce != nil, local == nil { return }
            if let refused = back.refused {
                if let local, let hold, !hold.previouslyHeld { self.releaseRefusedThreadRecall(local, nonce: hold.nonce) }
                self.lastError = refused.message
                return
            }
            if source != nil, !back.hasPayload {
                throw DecodingError.dataCorrupted(.init(codingPath: [], debugDescription: "Incomplete recalled draft"))
            }
            let keptKey: String?
            if let source, moved {
                keptKey = try self.keepMovedThreadRecall(back, source: source, original: entry)
            } else {
                keptKey = nil
                let verifiedOn = reconnected ? nil : confirmedLink?.draftStamp
                let alreadyInDraft = source.map { self.composerDraftRecalls[key]?.contains($0) == true } ?? false
                if !alreadyInDraft {
                    var files = back.files(cached: Self.cachedAttachment)
                    if let local, let nonce {
                        files = try self.threadRecallFiles(files, text: back.text, local: local, nonce: nonce)
                    }
                    if let source { self.rememberDraftRecall(source, verifiedOn: verifiedOn) }
                    // What was pasted stays marked; the recalled words themselves are the user's own.
                    let pasted = self.composerPasted[key] ?? []
                    self.addComposerFiles(files, for: key, first: true)
                    self.setComposerDraft(refill(back.text, keeping: self.composerDraft(for: key)), for: key)
                    self.composerPasted[key] = pasted + back.pasted
                } else if let source {
                    self.rememberDraftRecall(source, verifiedOn: verifiedOn)
                }
                Motion.animate { self.lastRecall = Recall(draftKey: key, reply: thread == nil ? back.replyTo : nil) }
            }
            if let local, let nonce {
                self.settleThreadRecall(local, nonce: nonce, entryId: entry.id)
                Analytics.shared.capture(.threadRecallSettledPendingSend)
            }
            if reconnected { self.captureAnalytics(.threadRecallRecoveredAfterReconnect) }
            if let keptKey, let confirmedLink {
                await self.snapshotMovedThreadRecallFiles(keptKey, link: confirmedLink)
            }
        }
    }

    private func threadRecallFiles(_ files: [OutgoingFile], text: String, local: Entry, nonce: String) throws -> [OutgoingFile] {
        guard files.count == (local.data.attachments?.count ?? 0),
              local.data.text?.isEmpty != false || !text.isEmpty else {
            throw DecodingError.dataCorrupted(.init(codingPath: [], debugDescription: "Incomplete recalled draft"))
        }
        let originals = outgoingFiles[nonce] ?? []
        return files.enumerated().map { index, file in
            guard file.data.isEmpty, originals.indices.contains(index) else { return file }
            return OutgoingFile(id: file.id, name: file.name, data: originals[index].data, uploaded: true, size: file.size)
        }
    }

    /// A card's button: `entry` shows `choice` as answering (its spinner) while `op` runs.
    private func answer(_ entry: Entry, _ choice: String, replay: Bool = true,
                        _ op: @escaping @MainActor (HostClient) async throws -> Void) {
        guard answering[entry.id] == nil else { return }
        Motion.animate { answering[entry.id] = choice }
        Task {
            do {
                try await withLink(replay: replay, op)
            } catch {
                lastError = error.localizedDescription
            }
            Motion.animate { answering[entry.id] = nil }
        }
    }

    public func respond(_ entry: Entry, option: String?) {
        answer(entry, option ?? "") {
            try await $0.respondPermission(entryId: entry.id, optionId: option)
            // The card's own update follows on the events stream; hold the spinner until then.
            try? await Task.sleep(for: .seconds(2))
        }
    }

    public func decide(_ entry: Entry, option: String) {
        answer(entry, option) {
            try await $0.respondDecision(entryId: entry.id, option: option)
            try? await Task.sleep(for: .seconds(2))
        }
    }

    /// Views register only while visible in an active scene. Multiple windows may
    /// read the same conversation without unregistering each other.
    func setReading(_ token: UUID, botId: String, active: Bool) {
        if active {
            readingViews[token] = botId
            if connection == .online { markRead(botId) }
        } else {
            readingViews[token] = nil
        }
    }

    func acknowledgeVisibleConversations(_ botId: String, entry: Entry? = nil) {
        guard connection == .online else { return }
        guard readingViews.values.contains(botId), entry?.isChat != false else { return }
        markRead(botId)
    }

    /// A thread on screen whose row turned white or red (it said something, it ended) is seen at once, as a chat on
    /// screen is; amber waits for the answer.
    func acknowledgeVisibleThreads(of bot: Bot) {
        for task in bot.work where task.dot?.clearsOnOpen == true {
            if let thread = task.thread { acknowledgeVisibleConversations(thread) }
        }
    }

    /// The chat on screen is read, or the thread on screen (its thread bot's id) seen: a thread's white or red dot
    /// goes here at once, as the host clears it on every device. The host ignores it when nothing there is new.
    public func markRead(_ botId: String) {
        clearThreadDot(botId)
        // Entry events may arrive before the roster's unread count. The host is
        // authoritative and treats a redundant scoped acknowledgement as a no-op.
        Task {
            // Opening a cached conversation can race the foreground reconnect.
            // This background acknowledgement must never interrupt the conversation.
            if live == nil {
                try? await Task.sleep(for: Self.initialConnectionGrace)
            }
            guard !Task.isCancelled, isActive, let client = live else { return }
            do {
                try await client.markRead(botId)
            } catch {
                // The visible scope is acknowledged again when the link recovers.
                log.debug("read acknowledgement deferred: \(error.localizedDescription)")
            }
        }
    }

    /// The roster's "Mark as read": everything in the chat, except cards still waiting on the user, which stay
    /// counted until they're answered.
    public func markAllRead(_ botId: String) {
        guard let bot = bots[botId], bot.unseen > 0 else { return }
        bots[botId]?.unread = bot.waiting
        bots[botId]?.dot = .ofChat(unread: bot.waiting, waiting: bot.waiting)
        perform(replay: true) { try await $0.markRead(botId) }
    }

    /// The row of thread `thread` loses its white or red dot; an amber one stays until its card is answered.
    private func clearThreadDot(_ thread: String) {
        for (id, bot) in bots {
            guard let i = bot.work.firstIndex(where: { $0.thread == thread }), bot.work[i].dot?.clearsOnOpen == true else { continue }
            bots[id]?.work[i].dot = nil
        }
    }

    public func setPinned(_ bot: Bot, _ pinned: Bool) {
        var d = BotDraft(bot)
        d.pinned = pinned
        bots[bot.id]?.pinned = pinned
        perform(replay: true) { _ = try await $0.updateBot(d) }
    }

    /// Makes `bot` the lead, in place of the one before; a refusal gives the star back.
    public func setLead(_ bot: Bot) {
        let before = bots.values.first(where: \.lead)?.id
        let show = { (lead: String?) in for id in self.bots.keys { self.bots[id]?.lead = id == lead } }
        show(bot.id)
        Task { await attempt(replay: true, undo: { show(before) }) { try await $0.setLead(bot.id) } }
    }

    /// Turns the bot's use of its default project's agent settings on or off from its settings; a refusal turns the
    /// switch back.
    public func setProjectSettings(_ bot: Bot, on: Bool) {
        let before = bots[bot.id]?.projectSettings
        bots[bot.id]?.projectSettings?.state = on ? .on : .off
        Task {
            await attempt(replay: true, undo: { self.bots[bot.id]?.projectSettings = before }) {
                self.putHostBot(try await $0.setProjectSettings(bot.id, on: on))
            }
        }
    }

    /// Saves a change to the bot's Sandbox setting at once; a refusal puts it back and says why.
    /// One change at a time: each list goes out whole, so a second one made of a list still being saved would undo or
    /// repeat the first. `onRefused` shows the reason itself, in place of the app's notice.
    public func setBotSandbox(_ bot: Bot, _ change: SandboxChange, onRefused: ((String) -> Void)? = nil) {
        guard sandboxSaving.insert(bot.id).inserted else { return }
        let before = bots[bot.id]?.sandbox
        if let before { bots[bot.id]?.sandbox = before.whileSaving(change) }
        Task {
            defer { sandboxSaving.remove(bot.id) }
            await attempt(replay: true, undo: { self.bots[bot.id]?.sandbox = before }, refused: onRefused) {
                self.putHostBot(try await $0.setBotSandbox(bot.id, change))
            }
        }
    }

    /// Reads the bot's sandbox again: the agent's own settings change without the host knowing.
    func refreshBotSandbox(_ bot: Bot) async {
        await attempt(replay: true) { self.bots[bot.id]?.sandbox = try await $0.botSandbox(bot.id) }
    }

    /// Answers the chat's project settings offer `entry`, which shows its spinner meanwhile.
    public func answerProjectSettings(_ entry: Entry, on: Bool) {
        answer(entry, on ? "on" : "off") {
            self.putHostBot(try await $0.setProjectSettings(entry.botId, on: on, via: "offer"))
        }
    }

    /// Answers the folder trust card `entry`, which shows its spinner meanwhile.
    public func answerFolderTrust(_ entry: Entry, trust: Bool) {
        answer(entry, trust ? "trust" : "decline") {
            self.upsert(try await $0.answerFolderTrust(entry.id, trust: trust))
        }
    }

    public func setHidden(_ bot: Bot, _ hidden: Bool) {
        var d = BotDraft(bot)
        d.hidden = hidden
        bots[bot.id]?.hidden = hidden
        perform(replay: true) { _ = try await $0.updateBot(d) }
    }

    /// Whether the bot may see and use the computer's screen.
    public func setComputer(_ bot: Bot, _ computer: Bool) {
        var d = BotDraft(bot)
        d.computer = computer
        bots[bot.id]?.computer = computer
        perform(replay: true) { _ = try await $0.updateBot(d) }
    }

    /// Whether the bot uses the memory all bots share.
    public func setSharedMemory(_ bot: Bot, _ shared: Bool) {
        var d = BotDraft(bot)
        d.sharedMemory = shared
        bots[bot.id]?.sharedMemory = shared
        perform(replay: true) { _ = try await $0.updateBot(d) }
    }

    /// Whether the bot's harness keeps its own memory on beside Codync's.
    public func setHarnessMemory(_ bot: Bot, _ on: Bool) {
        var d = BotDraft(bot)
        d.harnessMemory = on
        bots[bot.id]?.harnessMemory = on
        perform(replay: true) { _ = try await $0.updateBot(d) }
    }

    /// One of the bot's memory settings (Codync's memory, remembering the person, dreaming's model, quiet time,
    /// messages a run), set on the draft and on the bot shown until the host's update lands.
    public func setMemorySetting(_ bot: Bot, _ change: (inout BotDraft, inout Bot) -> Void) {
        // The bot as the store has it now, not the view's copy, so a change that landed meanwhile stays.
        guard var shown = bots[bot.id] else { return }
        var d = BotDraft(shown)
        change(&d, &shown)
        bots[bot.id] = shown
        perform(replay: true) { _ = try await $0.updateBot(d) }
    }

    /// Saves the user's version of a handoff that hasn't been sent. Whether it did.
    public func editHandoff(_ entry: Entry, text: String) async -> Bool {
        do {
            try await withLink(replay: true) { try await $0.editHandoff(entryId: entry.id, text: text) }
            return true
        } catch {
            lastError = error.localizedDescription
            return false
        }
    }

    /// Carries on with the bot's current conversation instead of the handoff.
    public func keepConversation(_ entry: Entry) {
        answer(entry, "handoff") { try await $0.keepConversation(entryId: entry.id) }
    }

    /// Continue on a chain paused near its usage limit: the bot gets "Continue" from the user; the notice's update
    /// drops the button.
    public func continueChain(_ entry: Entry) {
        answer(entry, "continue") { try await $0.continueChain(entryId: entry.id) }
    }

    /// Runs a failed routine run's work again, from its notice; the notice's update drops the button.
    public func retryRoutineRun(_ entry: Entry) {
        guard let runId = entry.data.runId else { return }
        answer(entry, "retry") { try await $0.retryRoutineRun(botId: entry.botId, runId: runId) }
    }

    // MARK: roster order

    /// Puts the roster in `ids` order (the lead and pinned bots still sort first) and sends it; the host
    /// syncs it to every device. The order it already has sends nothing.
    public func reorder(_ ids: [String]) {
        guard ids != roster.map(\.id) else { return }
        for (position, id) in ids.enumerated() { bots[id]?.position = position }
        perform(replay: true) { try await $0.reorderBots(ids) }
    }

    /// Whether a bot with a new message moves to the top of this computer's roster.
    public var autoOrder: Bool { hello?.autoOrder ?? false }

    public func setAutoOrder(_ on: Bool) {
        hello?.autoOrder = on
        Task { await attempt(replay: true, undo: { self.hello?.autoOrder = !on }) { try await $0.setAutoOrder(on) } }
    }

    /// Whether this computer's bot-started threads show their status marks in the Threads list (`knownBotThreadStatus`),
    /// hidden while unknown.
    public var showsBotThreadStatus: Bool { knownBotThreadStatus ?? false }

    /// *Show bot threads' status* as far as known: its switch (off by default), always on an older host, which has none
    /// and hides nothing; before its hello, as the mirror last saved it; nil while neither says, which the cache keeps.
    var knownBotThreadStatus: Bool? { hello.map { $0.botThreadStatus ?? true } ?? cachedBotThreadStatus }

    /// *Show bot threads' status*, kept by the computer for every device of the account; a refusal puts back what it had.
    public func setBotThreadStatus(_ on: Bool) {
        let before = hello?.botThreadStatus
        hello?.botThreadStatus = on
        Task { await attempt(replay: true, undo: { self.hello?.botThreadStatus = before }) { try await $0.setBotThreadStatus(on) } }
    }

    /// Whether a message every agent was out of usage for goes out again on its own once a limit resets: its switch
    /// (on by default); nil where the computer has none (an older host) or before its hello.
    public var autoResend: Bool? { hello.flatMap { $0.autoResend } }

    /// *Resend when the limit resets*, kept by the computer for every device; a refusal puts back what it had.
    public func setAutoResend(_ on: Bool) {
        let before = hello?.autoResend
        hello?.autoResend = on
        Task { await attempt(replay: true, undo: { self.hello?.autoResend = before }) { try await $0.setAutoResend(on) } }
    }

    /// How many days after a thread last finished this computer deletes it, 0 never; the older threads listed start
    /// over, as the computer deletes the ones past it.
    public func setThreadKeepDays(_ days: Int) {
        let before = hello?.threadKeepDays
        hello?.threadKeepDays = days
        Task {
            await attempt(replay: true, undo: { self.hello?.threadKeepDays = before }) {
                self.hello?.threadKeepDays = try await $0.setThreadKeepDays(days)
            }
            resetOlderThreads()
        }
    }

    /// Whether the user names this computer here: a cloud computer is named in Codync Cloud.
    public var canRename: Bool {
        connection == .online && hostSupported && hello.map { $0.device != "cloud" } == true
    }

    /// The user's name for this computer, empty for its hostname.
    public func setComputerName(_ name: String) {
        Task { await attempt { self.hello?.name = try await $0.setComputerName(name) } }
    }

    // MARK: sections

    /// Puts the bot in `section` (nil: out of its own), shown at once and taken back if the
    /// computer refuses the name (it allows 40 characters, no control characters).
    public func setSection(_ bot: Bot, to section: String?) {
        let moves = show([bot.id], in: section)
        Task { await send(moves) { try await $0.setSection(bot.id, to: section) } }
    }

    /// Moves every bot of this computer in section `name` to `newName` (a name already in use
    /// merges the two); nil removes the section, its bots staying without one. Whether the
    /// computer took it: a refusal is taken back and shown.
    @discardableResult
    public func renameSection(from name: String, to newName: String?) async -> Bool {
        let moves = show(bots.values.filter { $0.section == name }.map(\.id), in: newName)
        return await send(moves) { try await $0.renameSection(from: name, to: newName) }
    }

    /// Shows the bots `ids` in `section` before the computer confirms it (its `bot` events follow),
    /// each move kept as pending until it's answered.
    private func show(_ ids: [String], in section: String?) -> [SectionMove] {
        let moves = ids.map { SectionMove(bot: $0, from: bots[$0]?.section, to: section) }
        pendingSectionMoves += moves
        Motion.animate { for id in ids { bots[id]?.section = section } }
        return moves
    }

    /// Sends `op` for the `moves` shown; a refusal takes back each one nothing changed since.
    private func send(_ moves: [SectionMove], _ op: @MainActor (HostClient) async throws -> Void) async -> Bool {
        let ids = Set(moves.map(\.id))
        defer { pendingSectionMoves.removeAll { ids.contains($0.id) } }
        return await attempt(replay: true, undo: {
            let back = RosterSection.takeBack(ids, pending: &pendingSectionMoves, sections: bots.compactMapValues(\.section))
            Motion.animate { for (id, section) in back { bots[id]?.section = section } }
        }, op)
    }

    public func delete(_ bot: Bot) {
        let id = bot.id
        let kept = entries[id]
        deletedHere.insert(id)
        // Its composer drafts go with the computer's `botDeleted`, so a refused delete keeps them.
        bots[id] = nil
        entries[id] = nil
        // A refused delete leaves the bot on the computer: it comes back (unless a `bot` event already put it
        // back), and a later delete from another device isn't this one's.
        Task {
            await attempt(replay: true, undo: {
                // The mark is gone once the computer's `botDeleted` arrived: it took the delete, so nothing comes back.
                guard deletedHere.remove(id) != nil else { return }
                if bots[id] == nil { Motion.animate { bots[id] = bot } }
                // Entries that arrived meanwhile go on top of what was kept.
                let arrived = entries[id] ?? []
                entries[id] = kept
                for entry in arrived { upsert(entry) }
            }) { try await $0.deleteBot(id) }
        }
    }

    /// Creates a group chat (or opens the one these bots already share) and selects it.
    public func createGroup(name: String, description: String = "", members: [String]) async throws -> Bot {
        let group = putHostBot(try await ready().createGroup(GroupDraft(name: name, description: description, members: members)))
        selection = group.id
        return group
    }

    public func updateGroup(_ draft: GroupDraft) async throws {
        putHostBot(try await ready().updateGroup(draft))
    }

    /// What a voice call carried, for its conversation. Never `upsert`ed: old entries in the mirror would break
    /// `loadOlder`, which pages from the oldest loaded `seq`.
    public func callEntries(_ botId: String, call: String) async throws -> [Entry] {
        try await ready().callEntries(botId: botId, call: call)
    }

    /// A thread's transcript, for its page in the details. Never `upsert`ed: a thread's entries stay out of chats.
    public func fetchThreadEntries(_ botId: String, thread: String) async throws -> [Entry] {
        let epoch = threadHistoryEpoch
        let (page, accepted) = try await withLink(replay: true) { client in
            let stamp = acceptedDraftStamp
            let generation = historyLinkGeneration
            let page = try await client.threadEntries(botId: botId, threadId: thread, threadWriteLink: stamp == nil ? nil : generation)
            if let stamp {
                guard try await client.threadWriteGeneration() == generation, acceptedDraftStamp == stamp else { throw CancellationError() }
            }
            return (page, stamp)
        }
        try Task.checkCancellation()
        guard !retired, epoch == threadHistoryEpoch else { throw CancellationError() }
        let rows = page.filter { $0.botId == thread && !threadEntryWasRemoved($0) }
        threadHistoryRevision = max(threadHistoryRevision, rows.map(\.rev).max() ?? 0)
        observeThreadHistory(rows, thread: thread)
        if let accepted { reconcileRestoredThreadSends(page, botId: botId, thread: thread, on: accepted) }
        return rows
    }

    /// Has the bot's conversation open its details on `tab` once it is on screen.
    public func requestDetails(of botId: String, on tab: DetailsTab = .details) { detailsRequest = (botId, tab) }

    /// The page to open the details on. Consumed once, including when the conversation was already on screen.
    func takeDetailsRequest(for botId: String) -> DetailsTab? {
        guard let request = detailsRequest, request.botId == botId else { return nil }
        detailsRequest = nil
        return request.tab
    }

    /// Stops one working task of the bot's, or all of them (nil).
    public func stopWork(_ botId: String, task: String?) {
        perform(replay: true) { try await $0.stopWork(botId: botId, taskId: task) }
    }

    /// A waiting task moves to the front of the box.
    public func workFirst(_ botId: String, task: String) {
        perform(replay: true) { try await $0.work("workFirst", botId: botId, taskId: task) }
    }

    /// A waiting task, or one that ended, leaves the box.
    public func dropWork(_ botId: String, task: String) {
        olderThreads.remove(task, of: botId)
        perform(replay: true) { try await $0.work("dropWork", botId: botId, taskId: task) }
    }

    /// A stopped or failed task waits again, last.
    public func retryWork(_ botId: String, task: String) {
        perform { try await $0.work("retryWork", botId: botId, taskId: task) }
    }

    /// A task the usage guard holds starts now beside what runs, or waits first for a seat; nothing gives way to it.
    public func workStartAnyway(_ botId: String, task: String) {
        perform { try await $0.work("workStartAnyway", botId: botId, taskId: task) }
    }

    /// Starts a waiting task now in the place of the working task `insteadOf` (none: the host picks the one that
    /// started last).
    public func workCutIn(_ botId: String, task: String, insteadOf: String? = nil) {
        perform { try await $0.workCutIn(botId: botId, taskId: task, insteadOf: insteadOf) }
    }

    public func save(_ draft: BotDraft) async throws -> Bot {
        let client = try await ready()
        return putHostBot(draft.id == nil ? try await client.createBot(draft) : try await client.updateBot(draft))
    }

    public func selectWorkspace(_ path: String) async throws -> String {
        try await ready().selectWorkspace(path)
    }

    public func listDirs(_ path: String?) async throws -> DirListing {
        try await ready().listDirs(path)
    }

    /// Whether this computer lists one agent's limits.
    public func setUsageShown(_ id: String, shown: Bool) async {
        do {
            setUsage(try await ready().setUsageShown(id, shown: shown))
        } catch {
            lastError = error.localizedDescription
        }
    }

    /// The order this computer lists its agents in; returns once it's sent. One at a time and only the newest: the host
    /// handles requests side by side, so two sent together could land in either order. A host older than this refuses
    /// the call: the error shows and the order stays.
    public func setUsageOrder(_ ids: [String]) async {
        usageOrderWaiting = ids
        let sending = usageOrderSending ?? Task { await sendUsageOrders() }
        usageOrderSending = sending
        await sending.value
    }

    private func sendUsageOrders() async {
        while let ids = usageOrderWaiting {
            usageOrderWaiting = nil
            do {
                setUsage(try await ready().setUsageOrder(ids))
            } catch {
                lastError = error.localizedDescription
                // The row goes back to the host's order, and what waited was moved from one that didn't land.
                usageOrderWaiting = nil
            }
        }
        usageOrderSending = nil
    }

    /// Asks the computer to look a shown thread's pull request up again (it keeps to once a minute); a computer
    /// from before pull requests doesn't know the call, and nothing changes.
    public func refreshThreadPr(_ botId: String, thread: String) async -> ShownPull? {
        guard !retired, let client else { return nil }
        return try? await client.refreshThreadPr(botId: botId, threadId: thread)
    }

    public func refreshUsage() async {
        guard !retired, let client else { return }
        if let u = try? await client.usage(refresh: true), !Task.isCancelled { setUsage(u) }
    }

    /// Reads the network again; the host asks the other computers when what it heard is stale, and
    /// the `network` event brings what they answer.
    public func refreshNetwork() async {
        guard !retired, let client else { return }
        if let view = try? await client.networkView(), !Task.isCancelled { network = view }
    }

    /// Sets the computer's limit on a session's wakes by push at once; put back when the host refuses it.
    public func setSessionWakes(_ limit: Limit) async {
        let before = network?.sessionWakes
        network?.sessionWakes = limit
        await attempt(undo: { self.network?.sessionWakes = before }) { try await $0.setSessionWakes(limit) }
    }

    /// Renames one of the account's cloud assistants; the network is read again.
    public func renameAssistant(_ clientId: String, name: String) async {
        await attempt { client in
            try await client.renameAssistant(clientId: clientId, name: name)
            await refreshNetwork()
        }
    }

    /// Forgets one of the account's cloud assistants; the network is read again.
    public func forgetAssistant(_ clientId: String) async {
        await attempt { client in
            try await client.forgetAssistant(clientId: clientId)
            await refreshNetwork()
        }
    }

    /// Reads the apps given MCP access again (the sheet opening). A failure shows in the dialog and keeps the list.
    public func loadMcpApps() async {
        await attempt { try await readMcpApps($0) }
    }

    /// Its token stops working right away; the list is read again.
    public func revokeMcpApp(_ id: String) async {
        await attempt { client in
            try await client.revokeMcpApp(id: id)
            try await readMcpApps(client)
        }
    }

    /// Only the newest read shows: one started before a revoke that answers after it never brings the app back.
    private func readMcpApps(_ client: HostClient) async throws {
        mcpAppsRead += 1
        let read = mcpAppsRead
        let apps = try await client.mcpApps().active
        if read == mcpAppsRead { mcpApps = apps }
    }

    /// The page of entries before the loaded ones; whether it brought any (false when there was none to ask for or it
    /// failed).
    @discardableResult
    public func loadOlder(_ botId: String) async -> Bool {
        await loadOlder(botId) { !Task.isCancelled }
    }

    func loadOlder(_ botId: String, whileCurrent: () -> Bool) async -> Bool {
        // Held while everything is fetched again, like `canLoadOlder`.
        guard whileCurrent(), !retired, let client, refetched == nil, !historyComplete.contains(botId) else { return false }
        let epoch = threadHistoryEpoch
        let first = chat(botId).first { $0.seq > 0 && $0.seq != Int64.max }?.seq ?? Int64.max
        guard let older = try? await client.history(botId: botId, beforeSeq: first, limit: 100) else { return false }
        guard epoch == threadHistoryEpoch else {
            Analytics.shared.capture(.chatHistoryPageDiscardedAfterReset)
            return false
        }
        guard whileCurrent(), !retired, refetched == nil else { return false }
        if older.count < 100 { historyComplete.insert(botId) }
        for e in older {
            upsert(e)
            if !e.id.hasPrefix("local-") { chatHistoryRevision = max(chatHistoryRevision, e.rev) }
        }
        if !older.isEmpty { scheduleSave() }
        return !older.isEmpty
    }
}

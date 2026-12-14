import CodyncKit
import Foundation

/// Writing to a task's thread: its messages are entries of the thread's transcript (`threadEntries`), never a chat's.
extension BotStore {
    private enum ThreadDelivery {
        case new
        case resend(unwritten: WorkThread?)
    }

    /// A thread's entry as it came in. The computer's copy of a message sent from here replaces the one shown at once.
    func putThreadEntry(_ e: Entry, thread: String) {
        // ponytail: re-sorts the thread's transcript on every entry; insert in place if threads grow past hundreds.
        threadEntries[thread] = (threadEntries[thread] ?? []).mergingThreadEntries([e])
    }

    func dropThreadEntry(_ id: String, thread: String) {
        threadEntries[thread]?.removeAll { $0.id == id }
    }

    /// A message for a task's thread, with its files as in the chat: in its transcript at once, then as the computer
    /// holds it (waiting behind the thread's turn, or starting one). A refusal leaves it failed and says why.
    func send(_ text: String, to thread: WorkThread, files: [OutgoingFile] = [], nonce: String = UUID().uuidString) {
        deliver(text, to: thread, files: files, nonce: nonce, delivery: .new)
    }

    private func deliver(_ text: String, to thread: WorkThread, files: [OutgoingFile], nonce: String, delivery: ThreadDelivery) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || !files.isEmpty, !retired else { return }
        lastSentNonce = nonce
        var data = EntryData(text: trimmed, status: "sending", clientNonce: nonce)
        if !files.isEmpty {
            data.attachments = files.map { Attachment(id: $0.id.uuidString, name: $0.name, size: $0.byteCount) }
            outgoingFiles[nonce] = files
        }
        var local = Entry(id: Entry.localId(nonce), seq: .max, botId: thread.threadId, rev: 0, kind: "user", turn: 0,
                          data: data, createdAt: Int64(Date.now.timeIntervalSince1970 * 1000), updatedAt: 0)
        putThreadEntry(local, thread: thread.threadId)
        Task {
            var unwritten: WorkThread? = switch delivery {
            case .new: thread
            case .resend(let original): original
            }
            do {
                let e = try await withLink(replay: true) { client in
                    let guarded = switch delivery {
                    case .new: unwritten == nil
                    case .resend: unwritten != thread || !self.confirmsThreadDestination(thread, for: local.id)
                    }
                    unwritten = nil
                    let ids = try await self.uploadOutgoing(nonce, botId: thread.botId, taskId: thread.taskId,
                                                            expectedThreadId: thread.threadId, guarded: guarded, with: client)
                    return try await client.send(botId: thread.botId, text: trimmed, clientNonce: nonce, attachments: ids,
                                                 taskId: thread.taskId, expectedThreadId: thread.threadId, guarded: guarded)
                }
                outgoingFiles[nonce] = nil
                putThreadEntry(e, thread: thread.threadId)
            } catch {
                // A dropped link: the message's own "Failed to send" and Resend say enough.
                if (error as? HostError)?.isTransient != true { lastError = error.localizedDescription }
                // Unless the computer's copy came in on the events stream after all.
                guard threadEntries[thread.threadId]?.contains(where: { $0.id == local.id }) == true else { return }
                local.data.status = "failed"
                local.unwrittenThread = unwritten
                putThreadEntry(local, thread: thread.threadId)
            }
        }
    }

    /// Resend on a message that failed here, with the `files` this app still holds for it; one the computer failed (a
    /// restart) goes again as a new message.
    func resend(_ entry: Entry, to thread: WorkThread, files: [OutgoingFile]) {
        let text = entry.data.text ?? ""
        guard let nonce = entry.data.clientNonce, Entry.localId(nonce) == entry.id else {
            return send(text, to: thread, files: files)
        }
        var destination = thread
        destination.threadId = entry.botId
        let unwritten = threadEntries[entry.botId]?.first { $0.id == entry.id && $0.data.status == "failed" }?.unwrittenThread
        dropThreadEntry(entry.id, thread: entry.botId)
        deliver(text, to: destination, files: files, nonce: nonce, delivery: .resend(unwritten: unwritten == thread ? unwritten : nil))
    }

    private func confirmsThreadDestination(_ thread: WorkThread, for localId: String) -> Bool {
        guard rosterIsCurrent,
              threadEntries[thread.threadId]?.contains(where: { $0.id == localId }) == true,
              let task = bots[thread.botId]?.work.first(where: { $0.id == thread.taskId }) else { return false }
        return task.talk && task.thread == thread.threadId
    }

    /// Whether this computer starts a thread the user asks for; false before hello or on older hosts.
    public var startsThreads: Bool { hello?.startThread == true }

    /// Whether a thread may start here without a bot; false before hello or on older hosts.
    public var startsThreadsWithoutBot: Bool { startsThreads && hello?.threadsWithoutBot == true }

    /// A thread the user starts, opened by `text`: with `botId` on its settings, or with none on `setup`. The bot it went to and its task's id. Not replayed: a retry could start two.
    public func startThread(botId: String?, text: String, setup: ThreadSetup? = nil) async throws -> (botId: String, taskId: String) {
        try await withLink {
            try await $0.startThread(botId: botId, text: text.trimmingCharacters(in: .whitespacesAndNewlines), setup: setup)
        }
    }

    /// What the last thread without a bot started on here, for the next one to start on; nil when there was none or it
    /// can't run now. A host before it doesn't know the call: the app's own default then.
    public func lastPlainThread() async -> ThreadSetup? {
        (try? await withLink { try await $0.lastPlainThread() }) ?? nil
    }

    /// Whether a thread's model can be switched here (`setThreadModel`); false before hello or on older hosts.
    public var switchesThreadModels: Bool { hello?.threadModel == true }

    /// Whether a thread's agent and login can be switched here too (`setThreadModel` with `backend`).
    public var switchesThreadAgents: Bool { hello?.threadAgent == true }

    /// Switches the model `botId`'s task `taskId` runs on, and with `login` its agent and login; sync brings its row with
    /// it. Not replayed: the next pick sends its own.
    public func setThreadModel(botId: String, taskId: String, model: ThreadSetup.Model, login: AgentLogin? = nil) async throws {
        try await withLink { try await $0.setThreadModel(botId: botId, taskId: taskId, model: model, login: login) }
    }

    /// Whether a thread's permissions, Fast mode and compaction change in its model panel, and Thread settings carry
    /// their own (`setThreadOptions`); false before hello or on older hosts.
    public var changesThreadOptions: Bool { hello?.threadOptions == true }

    /// Changes `botId`'s task `taskId`'s footer as `options` name it; sync brings its row (and with Thread settings on,
    /// its bot) with it. Not replayed: the next change sends its own.
    public func setThreadOptions(botId: String, taskId: String, _ options: ThreadOptions) async throws {
        try await withLink { try await $0.setThreadOptions(botId: botId, taskId: taskId, options: options) }
    }

    /// Whether a thread can be renamed here (`renameWork`); false before hello or on older hosts.
    public var renamesThreads: Bool { hello?.renameThreads == true }

    /// Whether a routine's run takes messages here like any thread (`hello.routineRunsTalk`).
    public var routineRunsTalk: Bool { hello?.routineRunsTalk == true }

    /// Names `botId`'s task `taskId` `title`; sync brings a recent row with it, and an older thread's is named here.
    public func renameWork(botId: String, taskId: String, title: String) async throws {
        try await withLink { try await $0.renameWork(botId: botId, taskId: taskId, title: title) }
        olderThreads.retitle(taskId, of: botId, to: title)
    }

    /// `taskId`'s task once sync brings it with a thread, or nil when it has none within `wait` (it waits behind
    /// others, or never came). Android's `startThread` waits as long.
    public func threadStarted(botId: String, taskId: String, wait: Duration = .seconds(10)) async -> WorkTask? {
        let deadline = ContinuousClock.now + wait
        while ContinuousClock.now < deadline {
            if let task = bots[botId]?.work.first(where: { $0.id == taskId }), task.thread != nil { return task }
            // ponytail: polls the roster; an observation stream if this ever needs to be instant.
            guard (try? await Task.sleep(for: .milliseconds(250))) != nil else { return nil }
        }
        return nil
    }
}

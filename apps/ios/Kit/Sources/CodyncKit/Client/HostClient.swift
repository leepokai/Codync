import Foundation

public enum HostEvent: Sendable {
    case icons([String: CustomIcon], revision: Int64)
    /// The stream's first event; `network` is nil from hosts before the network view, `agentSetups` from hosts
    /// before background installs. `catchUp` events follow before the live ones (nil from hosts before 2.32.0).
    case hello(hostId: String, rev: Int64, usage: Usage, screen: ScreenState?, network: NetworkView?, agentSetups: [AgentSetup]?, catchUp: Int?)
    case bot(Bot)
    case botDeleted(id: String, rev: Int64)
    case entry(Entry)
    /// An entry of a thread's transcript (`thread` is the thread's id): never part of a chat, and never in the
    /// catch-up (`threadEntries` reads a thread back).
    case threadEntry(thread: String, Entry)
    case usage(Usage)
    /// An agent's model list the computer just read (`loginProfile` nil: the default login); no rev.
    case models(backend: String, loginProfile: String?, AgentModels)
    case screen(ScreenState)
    /// An artifact published or renamed (the catch-up replays it too).
    case artifact(Artifact)
    /// For the voice of a call on this device (only the device holding the call receives it).
    case call(CallCue)
    /// The computer's network changed (members, roles, presence, offered bots, cloud assistants).
    case network(NetworkView)
    /// Where the computer's installs stand, after any of them changed (started, asked something, ended).
    case agentSetups([AgentSetup])
    /// The computer took a new name (a cloud computer renamed from any device): its `hello` says it from now on.
    case name(String)
    /// The computer's automatic bot order was switched (from any device): its `hello` says it from now on.
    case autoOrder(Bool)
    /// *Show bot threads' status* was switched (from any device): its `hello` says it from now on.
    case botThreadStatus(Bool)
    /// *Resend when the limit resets* was switched (from any device): its `hello` says it from now on.
    case autoResend(Bool)
    /// How long the computer keeps ended threads changed (from any device): its `hello` says it from now on.
    case threadKeepDays(Int)
    case resync
    /// One this app has no use for.
    case skipped
    /// A workflow change. It carries no `rev`; a decode failure is ignored, not `.undecodable`.
    case workflow(WorkflowEvent)
    /// One of `botId`'s other computers changed (a grant, a job): an open Computer page asks again. No rev.
    case botComputers(botId: String)
    /// An event this app version couldn't decode (host newer/older than the app).
    case undecodable(type: String)
}

/// A setup terminal's output stream.
public enum TermEvent: Sendable {
    case output(Data)
    case exit(Int)
}

public struct Empty: Codable, Sendable {
    public init() {}
}

/// A full editor update must explicitly clear a previous model override.
struct BotUpdate: Encodable {
    let draft: BotDraft
    private enum CodingKeys: String, CodingKey { case model, mode, loginProfile, threadAgent, notificationLevel }

    func encode(to encoder: Encoder) throws {
        try draft.encode(to: encoder)
        var container = encoder.container(keyedBy: CodingKeys.self)
        if draft.model == nil { try container.encodeNil(forKey: .model) }
        if draft.mode == nil { try container.encodeNil(forKey: .mode) }
        if draft.loginProfile == nil { try container.encodeNil(forKey: .loginProfile) }
        // Follow device; a computer without levels ignores the key.
        if draft.notificationLevel == nil { try container.encodeNil(forKey: .notificationLevel) }
        // Thread settings off, on a host that has it; an older one gets neither key.
        if draft.threadAgent == nil, draft.threadFallbacks != nil { try container.encodeNil(forKey: .threadAgent) }
    }
}

public struct HostClient: Sendable {
    public let transport: any HostTransport

    public init(transport: any HostTransport) {
        self.transport = transport
    }

    static let decoder = JSONDecoder()
    static let encoder = JSONEncoder()

    public func call<T: Decodable>(_ method: String, _ body: some Encodable = Empty(), timeout: TimeInterval = 20) async throws -> T {
        let data = try await transport.call(method, body: try Self.encoder.encode(body), timeout: timeout)
        return try Self.decoder.decode(T.self, from: data)
    }

    public func threadWriteGeneration() async throws -> Int? {
        try await (transport as? ChannelTransport)?.threadWriteGeneration()
    }

    private func threadWrite<T: Decodable>(_ method: String, _ body: some Encodable, timeout: TimeInterval = 20,
                                          link: Int?) async throws -> T {
        guard let link, let channel = transport as? ChannelTransport else { return try await call(method, body, timeout: timeout) }
        let data = try await channel.perform(method, body: try Self.encoder.encode(body), timeout: timeout, threadWriteLink: link)
        return try Self.decoder.decode(T.self, from: data)
    }

    /// Catch-up since `since`, then live updates.
    public func events(since: Int64, client: String) -> AsyncThrowingStream<HostEvent, Error> {
        // One this app has no use for still counts toward the catch-up `hello` announced.
        map(transport.stream(.events(since: since, client: client))) { Self.parseEvent($0) ?? .skipped }
    }

    /// A setup terminal's output: everything so far, then live, finishing after `.exit`.
    public func termOutput(_ term: String) -> AsyncThrowingStream<TermEvent, Error> {
        map(transport.stream(.term(term))) { data in
            struct Raw: Decodable { var type: String; var data: String?; var code: Int? }
            guard let raw = try? Self.decoder.decode(Raw.self, from: data) else { return nil }
            switch raw.type {
            case "output": return raw.data.flatMap { Data(base64Encoded: $0) }.map(TermEvent.output)
            case "exit": return .exit(raw.code ?? -1)
            default: return nil
            }
        }
    }

    private func map<T: Sendable>(_ source: AsyncThrowingStream<Data, Error>, _ parse: @escaping @Sendable (Data) -> T?) -> AsyncThrowingStream<T, Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    for try await data in source {
                        if let event = parse(data) { continuation.yield(event) }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    public static func parseEvent(_ data: Data) -> HostEvent? {
        struct Envelope: Decodable {
            var type: String
            var hostId: String?
            var rev: Int64?
            var catchUp: Int?
        }
        struct BotWrap: Decodable { var bot: Bot }
        struct StubWrap: Decodable { var bot: BotStub }
        struct EntryWrap: Decodable { var entry: Entry }
        struct UsageWrap: Decodable { var usage: Usage }
        struct ScreenWrap: Decodable { var screen: ScreenState }
        struct ArtifactWrap: Decodable { var artifact: Artifact }
        struct NetworkWrap: Decodable { var network: NetworkView }
        let d = decoder
        guard let env = try? d.decode(Envelope.self, from: data) else { return nil }
        switch env.type {
        case "icons":
            struct Icons: Decodable { var icons: [String: CustomIcon]; var iconsRevision: Int64? }
            return (try? d.decode(Icons.self, from: data)).map { .icons($0.icons, revision: $0.iconsRevision ?? 0) }
        case "hello":
            let usage = (try? d.decode(UsageWrap.self, from: data))?.usage ?? Usage()
            let screen = (try? d.decode(ScreenWrap.self, from: data))?.screen
            let network = (try? d.decode(NetworkWrap.self, from: data))?.network
            let setups = AgentSetup.list(in: data, event: false, decoder: d)
            return .hello(hostId: env.hostId ?? "", rev: env.rev ?? 0, usage: usage, screen: screen, network: network, agentSetups: setups, catchUp: env.catchUp)
        case "bot":
            if let stub = try? d.decode(StubWrap.self, from: data), stub.bot.deleted == true {
                return .botDeleted(id: stub.bot.id, rev: stub.bot.rev)
            }
            return (try? d.decode(BotWrap.self, from: data)).map { .bot($0.bot) } ?? .undecodable(type: "bot")
        case "entry":
            return (try? d.decode(EntryWrap.self, from: data)).map { .entry($0.entry) } ?? .undecodable(type: "entry")
        case "threadEntry":
            // Not worth a rewind: the thread's page reads its transcript again.
            struct ThreadEntryWrap: Decodable { var thread: String; var entry: Entry }
            return (try? d.decode(ThreadEntryWrap.self, from: data)).map { .threadEntry(thread: $0.thread, $0.entry) }
        case "usage":
            return (try? d.decode(UsageWrap.self, from: data)).map { .usage($0.usage) }
        case "screen":
            return (try? d.decode(ScreenWrap.self, from: data)).map { .screen($0.screen) }
        case "models":
            // Not worth a rewind: a model panel asks for the list when it opens.
            struct ModelsWrap: Decodable { var backend: String; var loginProfile: String?; var models: AgentModels }
            return (try? d.decode(ModelsWrap.self, from: data)).map { .models(backend: $0.backend, loginProfile: $0.loginProfile, $0.models) }
        case "artifact":
            // Not worth a rewind: a card or the Library reads the artifact again.
            return (try? d.decode(ArtifactWrap.self, from: data)).map { .artifact($0.artifact) }
        case "call":
            return (try? d.decode(CallCue.self, from: data)).map { .call($0) }
        case "network":
            // Not worth a rewind: the next stream's hello carries the view again.
            return (try? d.decode(NetworkWrap.self, from: data)).map { .network($0.network) }
        case "agentSetups":
            // Not worth a rewind: the next stream's hello carries them again.
            return .agentSetups(AgentSetup.list(in: data, event: true, decoder: d) ?? [])
        case "name":
            struct NameWrap: Decodable { var name: String }
            return (try? d.decode(NameWrap.self, from: data)).map { .name($0.name) }
        case "autoOrder":
            struct AutoOrderWrap: Decodable { var enabled: Bool }
            return (try? d.decode(AutoOrderWrap.self, from: data)).map { .autoOrder($0.enabled) }
        case "botThreadStatus":
            struct StatusWrap: Decodable { var enabled: Bool }
            return (try? d.decode(StatusWrap.self, from: data)).map { .botThreadStatus($0.enabled) }
        case "autoResend":
            struct ResendWrap: Decodable { var enabled: Bool }
            return (try? d.decode(ResendWrap.self, from: data)).map { .autoResend($0.enabled) }
        case "threadKeepDays":
            struct KeepWrap: Decodable { var days: Int }
            return (try? d.decode(KeepWrap.self, from: data)).map { .threadKeepDays($0.days) }
        case "resync":
            return .resync
        case "workflow":
            // A workflow event this build can't read is dropped. It has no rev, so it must not rewind the stream.
            guard let event = try? d.decode(WorkflowEvent.self, from: data) else { return nil }
            return .workflow(event)
        case "botComputers":
            // No rev: one that doesn't read is dropped, never rewinds the stream.
            struct ComputersWrap: Decodable { var botId: String }
            return (try? d.decode(ComputersWrap.self, from: data)).map { .botComputers(botId: $0.botId) }
        default:
            return nil
        }
    }
}

// MARK: - Typed calls

public extension HostClient {
    func hello() async throws -> Hello { try await call("hello") }

    /// The computer's network, read-only (hosts before it: "unknown method").
    func networkView() async throws -> NetworkView { try await call("networkView") }

    /// Gives one of the account's cloud assistants the address `name` makes, on every computer. A name, not access.
    /// The computer's limit on a session's wakes by push (`setSessionWakes`).
    func setSessionWakes(_ limit: Limit) async throws {
        let _: Empty = try await call("setSessionWakes", limit)
    }

    func renameAssistant(clientId: String, name: String) async throws {
        let _: Empty = try await call("renameAssistant", ["clientId": clientId, "name": name])
    }

    /// Takes one of the account's cloud assistants off the account; its address is never used again.
    func forgetAssistant(clientId: String) async throws {
        let _: Empty = try await call("forgetAssistant", ["clientId": clientId])
    }

    /// Updates a computer that's behind this app to the latest release (`Hello.canUpdate`).
    func installHostUpdate() async throws {
        let _: Empty = try await call("installHostUpdate")
    }

    /// The computer asks its user (up to 90 seconds), then signs `claim` for this phone's account
    /// (`Hello.canJoinAccount`), as JSON to pass on to `CloudClient.completeClaim` as it came.
    func joinAccount(_ claim: CloudClaim, certificate: DeviceCertificate) async throws -> Data {
        struct Body: Encodable { var claimId: String; var nonce: String; var certificate: DeviceCertificate }
        let body = Body(claimId: claim.claimId, nonce: claim.nonce, certificate: certificate)
        return try await transport.call("joinAccount", body: try Self.encoder.encode(body), timeout: 120)
    }

    func history(botId: String, beforeSeq: Int64, limit: Int = 100, threadWriteLink: Int? = nil) async throws -> [Entry] {
        struct Body: Encodable { var botId: String; var beforeSeq: Int64; var limit: Int }
        struct Res: Decodable { var entries: [Entry] }
        let res: Res = try await threadWrite("history", Body(botId: botId, beforeSeq: beforeSeq, limit: limit), link: threadWriteLink)
        return res.entries
    }

    func history(botId: String, entryId: String, threadWriteLink: Int?) async throws -> [Entry] {
        struct Res: Decodable { var entries: [Entry] }
        let res: Res = try await threadWrite("history", ["botId": botId, "entryId": entryId], link: threadWriteLink)
        return res.entries
    }

    /// What a voice call carried, from the computer: the chat this device holds may not reach back to it.
    func callEntries(botId: String, call: String) async throws -> [Entry] {
        struct Res: Decodable { var entries: [Entry] }
        let res: Res = try await self.call("callEntries", ["botId": botId, "callId": call])
        return res.entries
    }

    /// A thread's transcript (the newest 500 entries, oldest first), ended or not: by a task's `thread`.
    func threadEntries(botId: String, threadId: String, threadWriteLink: Int? = nil) async throws -> [Entry] {
        struct Res: Decodable { var entries: [Entry] }
        let res: Res = try await threadWrite("threadEntries", ["botId": botId, "threadId": threadId], link: threadWriteLink)
        return res.entries
    }

    /// Asks the computer to look a shown thread's pull request up again; it comes in the bot's `work[].pr`.
    func refreshThreadPr(botId: String, threadId: String) async throws -> ShownPull {
        try await call("refreshThreadPr", ["botId": botId, "threadId": threadId], timeout: 60)
    }

    /// One change to a task in a bot's box: `workFirst` (a waiting task moves to the front), `dropWork` (a waiting
    /// or ended task goes), `retryWork` (a stopped or failed task waits again, last), `workStartAnyway` (a task that
    /// waits for usage starts beside the others, closing none).
    func work(_ method: String, botId: String, taskId: String) async throws {
        let _: Empty = try await call(method, ["botId": botId, "taskId": taskId])
    }

    /// Starts a waiting task now: the working task `insteadOf` gives way, and starts again later. Without one, the
    /// thread that started last gives way.
    func workCutIn(botId: String, taskId: String, insteadOf: String? = nil) async throws {
        struct Body: Encodable { var botId: String; var taskId: String; var insteadOf: String? }
        let _: Empty = try await call("workCutIn", Body(botId: botId, taskId: taskId, insteadOf: insteadOf))
    }

    /// Stops one working task of the bot's, or all of them.
    func stopWork(botId: String, taskId: String?) async throws {
        struct Body: Encodable { var botId: String; var taskId: String? }
        let _: Empty = try await call("stopWork", Body(botId: botId, taskId: taskId))
    }

    /// Continue on a bot chain paused near its usage limit: the bot gets "Continue" from the user, once.
    func continueChain(entryId: String) async throws {
        let _: Empty = try await call("continueChain", ["entryId": entryId])
    }

    /// Creates a group chat (or returns the one these bots already share).
    func createGroup(_ draft: GroupDraft) async throws -> Bot {
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("createBot", draft)
        return res.bot
    }

    func updateGroup(_ draft: GroupDraft) async throws -> Bot {
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("updateBot", draft)
        return res.bot
    }

    func createBot(_ draft: BotDraft) async throws -> Bot {
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("createBot", draft)
        return res.bot
    }

    func updateBot(_ draft: BotDraft) async throws -> Bot {
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("updateBot", BotUpdate(draft: draft))
        return res.bot
    }

    /// Puts the bot in `section`, or takes it out of its own (nil, sent as null); nothing else changes.
    func setSection(_ botId: String, to section: String?) async throws {
        let body: [String: String?] = ["id": botId, "section": section]
        let _: Empty = try await call("updateBot", body)
    }

    func deleteBot(_ id: String) async throws {
        let _: Empty = try await call("deleteBot", ["botId": id])
    }

    /// The roster as the user dragged it, top first.
    func reorderBots(_ ids: [String]) async throws {
        let _: Empty = try await call("reorderBots", ["ids": ids])
    }

    /// Moves every bot of the computer in section `from` to `to` (a name already in use merges the
    /// two); nil removes the section, its bots staying without one.
    func renameSection(from: String, to: String?) async throws {
        let body: [String: String?] = ["from": from, "to": to]
        let _: Empty = try await call("renameSection", body)
    }

    /// A thread the user starts, opened by `text`: with `botId` on the bot's own settings (in its default project, else
    /// its own folder), or with none on what `setup` names. The bot it went to (a thread without one: the computer's box
    /// of them) and its task's id.
    func startThread(botId: String?, text: String, setup: ThreadSetup?) async throws -> (botId: String, taskId: String) {
        struct Req: Encodable { var botId: String?; var text: String; var setup: ThreadSetup? }
        struct Res: Decodable { var botId: String; var taskId: String }
        let res: Res = try await call("startThread", Req(botId: botId, text: text, setup: setup))
        return (res.botId, res.taskId)
    }

    /// Plan task `taskId`'s plan: the latest, or `version`, with every version listed. Before its first save the host
    /// refuses with "no plan saved yet" (`PlanText.isNoPlanYet`).
    func readPlan(botId: String, taskId: String, version: Int? = nil) async throws -> PlanText {
        struct Req: Encodable { var botId: String; var taskId: String; var version: Int? }
        return try await call("readPlan", Req(botId: botId, taskId: taskId, version: version))
    }

    /// Puts `botId`'s task `taskId` on `model`, and with `login` on that agent and login: its thread runs on it from its
    /// next turn, its bot's setup stays.
    /// `botId`'s task `taskId` drops the agent, login and model picked for it and runs on its bot's again.
    func followBot(botId: String, taskId: String) async throws {
        struct Req: Encodable { var botId: String; var taskId: String; var follow = true }
        let _: Empty = try await call("setThreadModel", Req(botId: botId, taskId: taskId))
    }

    func setThreadModel(botId: String, taskId: String, model: ThreadSetup.Model, login: AgentLogin? = nil) async throws {
        struct Req: Encodable {
            var botId: String
            var taskId: String
            var model: ThreadSetup.Model
            var backend: String?
            var loginProfile: String?
        }
        let req = Req(botId: botId, taskId: taskId, model: model, backend: login?.backend, loginProfile: login?.loginProfile)
        let _: Empty = try await call("setThreadModel", req)
    }

    /// Changes `botId`'s task `taskId`'s permissions, Fast mode or compaction as `options` name them (`ThreadOptions`).
    func setThreadOptions(botId: String, taskId: String, options: ThreadOptions) async throws {
        struct Req: Encodable {
            var botId: String
            var taskId: String
            var options: ThreadOptions
            func encode(to encoder: Encoder) throws {
                try options.encode(to: encoder)
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(botId, forKey: .botId)
                try c.encode(taskId, forKey: .taskId)
            }
            private enum CodingKeys: String, CodingKey { case botId, taskId }
        }
        let _: Empty = try await call("setThreadOptions", Req(botId: botId, taskId: taskId, options: options))
    }

    func renameWork(botId: String, taskId: String, title: String) async throws {
        struct Req: Encodable { var botId: String; var taskId: String; var title: String }
        let _: Empty = try await call("renameWork", Req(botId: botId, taskId: taskId, title: title))
    }

    /// What the last thread without a bot started on here (`lastPlainThread`), for the next one to start on; nil when
    /// there was none or it can't run now.
    func lastPlainThread() async throws -> ThreadSetup? {
        struct Res: Decodable { var setup: ThreadSetup? }
        let res: Res = try await call("lastPlainThread", [String: String]())
        return res.setup
    }

    /// The chat read; a no-op when nothing there is unread.
    func markRead(_ id: String) async throws {
        let _: Empty = try await call("markRead", ["botId": id])
    }

    /// Toggles the user's `emoji` reaction on a chat message.
    func react(entryId: String, emoji: String) async throws -> Entry {
        struct Res: Decodable { var entry: Entry }
        let res: Res = try await call("react", ["entryId": entryId, "emoji": emoji])
        return res.entry
    }

    /// `replyTo`: the chat message this one quotes. `replyPart`: the part of it the user selected.
    /// `pasted`: what the user pasted rather than typed, which memory never takes as their own words.
    /// `call`: the voice call it was said in (on-device or speech to text).
    /// `taskId`: the bot's task whose thread it is for (no quote or call); the entry that comes back is in that thread's
    /// transcript.
    func send(botId: String, text: String, clientNonce: String, replyTo: String? = nil, replyPart: String? = nil,
              attachments: [String]? = nil, pasted: [String]? = nil, call: String? = nil, taskId: String? = nil,
              expectedThreadId: String? = nil, guarded: Bool = false, threadWriteLink: Int? = nil) async throws -> Entry {
        struct Body: Encodable {
            var botId: String; var text: String; var clientNonce: String; var replyTo: String?; var replyPart: String?
            var attachments: [String]?; var pasted: [String]?; var call: String?; var taskId: String?; var expectedThreadId: String?
        }
        struct Res: Decodable { var entry: Entry }
        let body = Body(botId: botId, text: text, clientNonce: clientNonce, replyTo: replyTo, replyPart: replyPart, attachments: attachments,
                        pasted: pasted?.isEmpty == false ? pasted : nil, call: call, taskId: taskId, expectedThreadId: expectedThreadId)
        let res: Res = try await threadWrite(guarded ? "sendToExpectedThread" : "send", body, link: threadWriteLink)
        return res.entry
    }

    /// Bytes per `upload` or `readUpload` chunk: base64 of it stays well under the channel's 1 MiB message.
    static let uploadChunk = 384 * 1024

    /// Uploads a message's `files` for its `send`: their upload ids, in order. Each attempt takes fresh ids, so a retry never
    /// appends to a half-sent file. `sent` hears the bytes of all of them sent so far. `taskId`: for the thread of that
    /// task of the bot's instead of its chat.
    func upload(botId: String, taskId: String? = nil, expectedThreadId: String? = nil, files: [OutgoingFile], guarded: Bool = false,
                threadWriteLink: Int? = nil, beforeChunk: (@MainActor @Sendable () throws -> Void)? = nil,
                sent: @Sendable (Int) -> Void = { _ in }) async throws -> [String] {
        var ids: [String] = []
        var done = 0
        for file in files {
            // A recalled message's file is on the computer already.
            if file.uploaded {
                ids.append(file.id.uuidString.lowercased())
                continue
            }
            let id = UUID().uuidString
            let before = done
            try await upload(botId: botId, taskId: taskId, expectedThreadId: expectedThreadId, id: id, name: file.name,
                             data: file.data, guarded: guarded, threadWriteLink: threadWriteLink, beforeChunk: beforeChunk) { sent(before + $0) }
            done += file.data.count
            ids.append(id)
        }
        return ids
    }

    /// Sends one file in chunks for a later `send`; `id` names the upload there. `sent` hears the bytes sent so far.
    private func upload(botId: String, taskId: String?, expectedThreadId: String?, id: String, name: String, data: Data, guarded: Bool,
                        threadWriteLink: Int?, beforeChunk: (@MainActor @Sendable () throws -> Void)?, sent: @Sendable (Int) -> Void) async throws {
        struct Body: Encodable {
            var botId: String; var taskId: String?; var expectedThreadId: String?; var uploadId, name, data: String; var offset: Int; var done: Bool
        }
        var offset = 0
        repeat {
            try await beforeChunk?()
            let end = min(offset + Self.uploadChunk, data.count)
            let chunk = data.subdata(in: offset..<end).base64EncodedString()
            let body = Body(botId: botId, taskId: taskId, expectedThreadId: expectedThreadId, uploadId: id, name: name,
                            data: chunk, offset: offset, done: end == data.count)
            let _: Empty = try await threadWrite(guarded ? "uploadToExpectedThread" : "upload", body, timeout: 60, link: threadWriteLink)
            offset = end
            sent(offset)
        } while offset < data.count
    }

    /// A sent file, fetched back in chunks.
    func readUpload(botId: String, id: String, threadWriteLink: Int? = nil) async throws -> Data {
        var out = Data()
        repeat {
            let res = try await readUploadChunk(botId: botId, id: id, offset: out.count, threadWriteLink: threadWriteLink)
            guard let chunk = Data(base64Encoded: res.data), !chunk.isEmpty else { break }
            out.append(chunk)
            if Int64(out.count) >= res.size { break }
        } while true
        return out
    }

    /// Fetches a recalled attachment in full on the confirmed link, or rejects it without returning partial bytes.
    func readUpload(botId: String, id: String, threadWriteLink: Int?, expectedSize: Int64) async throws -> Data {
        guard (0...Int64(OutgoingFile.maxSize)).contains(expectedSize) else { throw FileDownloadError.invalidMetadata }
        let size = Int(expectedSize)
        var out = Data()
        repeat {
            try Task.checkCancellation()
            let res = try await readUploadChunk(botId: botId, id: id, offset: out.count, threadWriteLink: threadWriteLink)
            try Task.checkCancellation()
            let count = min(Self.uploadChunk, size - out.count)
            guard res.size == expectedSize, res.data.utf8.count == ((count + 2) / 3) * 4,
                  let chunk = Data(base64Encoded: res.data), chunk.count == count else { throw FileDownloadError.invalidChunk }
            out.append(chunk)
        } while out.count < size
        return out
    }

    private func readUploadChunk(botId: String, id: String, offset: Int, threadWriteLink: Int?) async throws -> FileChunk {
        struct Body: Encodable { var botId, uploadId: String; var offset: Int }
        return try await threadWrite("readUpload", Body(botId: botId, uploadId: id, offset: offset), timeout: 60, link: threadWriteLink)
    }

    /// The user's name for this computer, empty for its hostname; answers the name every app shows now.
    func setComputerName(_ name: String) async throws -> String {
        struct Named: Decodable { var name: String }
        let named: Named = try await self.call("setComputerName", ["name": name])
        return named.name
    }

    /// Whether a bot with a new message moves to the top of the roster.
    func setAutoOrder(_ enabled: Bool) async throws {
        let _: Empty = try await self.call("setAutoOrder", ["enabled": enabled])
    }

    /// Whether the Threads lists show bot-started threads' status marks, for every device of the account.
    func setBotThreadStatus(_ enabled: Bool) async throws {
        let _: Empty = try await self.call("setBotThreadStatus", ["enabled": enabled])
    }

    /// How many days after a thread last finished the computer deletes it (0 never, else 7 to 3650); answers the
    /// days it keeps now.
    func setThreadKeepDays(_ days: Int) async throws -> Int {
        struct Kept: Decodable { var days: Int }
        let kept: Kept = try await self.call("setThreadKeepDays", ["days": days])
        return kept.days
    }

    /// A page of the ended threads of `botId` (of every bot when nil) that ended before `before` (the newest when nil),
    /// newest first.
    func olderThreads(before: Int64?, of botId: String? = nil, threadWriteLink: Int? = nil) async throws -> OlderThreadsPage {
        struct Body: Encodable { var before: Int64?, botId: String? }
        return try await threadWrite("olderThreads", Body(before: before, botId: botId), link: threadWriteLink)
    }

    /// The user makes this bot the lead, in place of the one before.
    func setLead(_ botId: String) async throws {
        let _: Empty = try await self.call("setLead", ["botId": botId])
    }

    /// Whether the bot's chat uses its default project's agent settings; `via` is `offer` from the chat's offer.
    func setProjectSettings(_ botId: String, on: Bool, via: String? = nil) async throws -> Bot {
        struct Body: Encodable { var botId: String; var on: Bool; var via: String? }
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("setProjectSettings", Body(botId: botId, on: on, via: via))
        return res.bot
    }

    /// Changes the bot's Sandbox setting; the host refuses what can't be held, with the reason.
    func setBotSandbox(_ botId: String, _ change: SandboxChange) async throws -> Bot {
        struct Body: Encodable { var botId: String; var change: SandboxChange }
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("setBotSandbox", Body(botId: botId, change: change))
        return res.bot
    }

    /// The bot's sandbox as it is now, its agent's own settings read again.
    func botSandbox(_ botId: String) async throws -> BotSandbox? {
        struct Res: Decodable { var bot: Bot }
        let res: Res = try await call("botSandbox", ["botId": botId])
        return res.bot.sandbox
    }

    /// A call's audio is live: a lead opens it, and its opening is the call's.
    func callStarted(_ botId: String, call: String) async throws {
        let _: Empty = try await self.call("callStarted", ["botId": botId, "callId": call])
    }

    // MARK: voice calls (host/src/chat/calls)

    /// The call is on (again, for a provider session that was replaced): the voice's instructions and tools, and a
    /// realtime provider's credential. `mode`: `realtime`, `speech` or `device`.
    func startCall(botId: String, call: String, mode: String, provider: VoiceProvider? = nil, model: String? = nil,
                   voice: String? = nil, language: String?, googleSearch: Bool = false) async throws -> CallSession {
        struct Body: Encodable {
            var botId, callId, mode: String; var provider, model, voice, language: String?
            var googleSearch: Bool
        }
        let body = Body(botId: botId, callId: call, mode: mode, provider: provider?.rawValue, model: model, voice: voice,
                        language: language, googleSearch: googleSearch)
        let data = try await transport.call("startCall", body: try Self.encoder.encode(body), timeout: 30)
        return try CallSession(json: data)
    }

    /// Runs one of the voice's tool calls on the computer, with what was said that it hasn't got yet (`lines`);
    /// `arguments` and the answer are JSON.
    func callTool(call: String, name: String, arguments: Data, lines: [CallLine]) async throws -> Data {
        let args = (try? JSONSerialization.jsonObject(with: arguments)) ?? [String: Any]()
        let said = try JSONSerialization.jsonObject(with: Self.encoder.encode(lines))
        let body = try JSONSerialization.data(withJSONObject: ["callId": call, "name": name, "arguments": args, "lines": said])
        let data = try await transport.call("callTool", body: body, timeout: 60)
        let result = ((try? JSONSerialization.jsonObject(with: data)) as? [String: Any])?["result"] ?? [String: Any]()
        return try JSONSerialization.data(withJSONObject: result)
    }

    /// What was just said on the call, kept on the computer.
    func callLines(call: String, lines: [CallLine]) async throws {
        struct Body: Encodable { var callId: String; var lines: [CallLine] }
        let _: Empty = try await self.call("callLines", Body(callId: call, lines: lines))
    }

    /// The call is over: its line in the chat, with the rest of the transcript (`lines`), which the computer titles.
    /// Safe to repeat: the computer ends a call once.
    func endCall(botId: String, call: String, seconds: Int, lines: [CallLine]) async throws -> Entry? {
        struct Body: Encodable { var botId, callId: String; var seconds: Int; var lines: [CallLine] }
        struct Res: Decodable { var entry: Entry? }
        let res: Res = try await self.call("endCall", Body(botId: botId, callId: call, seconds: seconds, lines: lines))
        return res.entry
    }

    func stop(_ botId: String) async throws {
        let _: Empty = try await call("stop", ["botId": botId])
    }

    /// Whether a rewind to the user's message `entryId` can take the bot's folder back too (host 2.57.2). `taskId`: the
    /// bot's task whose thread the message is in.
    func rewindPoint(botId: String, entryId: String, taskId: String? = nil) async throws -> Bool {
        struct Res: Decodable { var folder: Bool }
        let res: Res = try await call("rewindPoint", QueuedMessage(botId: botId, entryId: entryId, taskId: taskId))
        return res.folder
    }

    /// Takes the chat back to the user's message `entryId` (host 2.57.2): it and what followed leave every client
    /// through sync; the message's text comes back for the message box. `folder`: the bot's folder goes back too.
    func rewind(botId: String, entryId: String, taskId: String? = nil, folder: Bool) async throws -> Rewound {
        struct Body: Encodable { var botId: String; var entryId: String; var taskId: String?; var folder: Bool }
        return try await call("rewind", Body(botId: botId, entryId: entryId, taskId: taskId, folder: folder))
    }

    /// The bot's agent starts over with a fresh context; the chat stays, with a *New session* divider. `via`: where the
    /// user started it, for analytics.
    func newSession(_ botId: String, via: NewSessionVia) async throws {
        let _: Empty = try await call("newSession", ["botId": botId, "via": via.rawValue])
    }

    /// A queued message, now: into the running turn when the agent can take it, else as the next one (host 2.39.0).
    /// `taskId`: the bot's task whose thread the message waits in.
    func steer(botId: String, entryId: String, taskId: String? = nil) async throws {
        let _: Empty = try await call("steer", QueuedMessage(botId: botId, entryId: entryId, taskId: taskId))
    }

    /// A queued message taken back: it never goes out (host 2.39.0).
    func unqueue(botId: String, entryId: String, taskId: String? = nil) async throws {
        let _: Empty = try await call("unqueue", QueuedMessage(botId: botId, entryId: entryId, taskId: taskId))
    }

    /// Edit on a queued message: back for the message box with its files still on the computer, unless the agent has
    /// it (`refused`) (host 2.59.1). `via` and `draftMerged` are for analytics only.
    func recallQueued(botId: String, entryId: String, draftMerged: Bool) async throws -> RecallAnswer {
        try await call("recallQueued", QueuedEdit(botId: botId, entryId: entryId, draftMerged: draftMerged))
    }

    func recallQueuedForEdit(_ thread: WorkThread, entryId: String, draftMerged: Bool,
                             threadWriteLink: Int?) async throws -> RecallAnswer {
        let body = QueuedEdit(botId: thread.botId, entryId: entryId, taskId: thread.taskId,
                              expectedThreadId: thread.threadId, draftMerged: draftMerged)
        return try await threadWrite("recallQueuedForEdit", body, link: threadWriteLink)
    }

    private struct QueuedEdit: Encodable {
        var botId, entryId: String
        var taskId: String?
        var expectedThreadId: String?
        var via = "button"
        var draftMerged: Bool
    }

    private struct QueuedMessage: Encodable {
        var botId: String
        var entryId: String
        var taskId: String?
    }

    func devServer(_ action: DevServer.Action, botId: String, id: String) async throws {
        let _: Empty = try await call(action.rawValue, ["botId": botId, "id": id])
    }

    /// The server's recent output.
    func devServerLogs(botId: String, id: String) async throws -> String {
        struct Res: Decodable { var text: String }
        let res: Res = try await call("devServerLogs", ["botId": botId, "id": id])
        return res.text
    }

    func respondPermission(entryId: String, optionId: String?) async throws {
        struct Body: Encodable { var entryId: String; var optionId: String? }
        let _: Empty = try await call("respondPermission", Body(entryId: entryId, optionId: optionId))
    }

    func respondDecision(entryId: String, option: String) async throws {
        let _: Empty = try await call("respondDecision", ["entryId": entryId, "option": option])
    }

    /// Push tickets are bound to this device's key; `pushKey` lets the host seal notification text (§6.7).
    /// `level` is what the computer sends this device; a computer without levels ignores it.
    func registerDevice(ticket: String, relay: String, name: String, pushKey: String?, ctx: String,
                        level: NotificationLevel) async throws {
        struct Body: Encodable {
            var ticket: String; var relay: String; var name: String; var pushKey: String?; var ctx: String; var level: NotificationLevel
        }
        let _: Empty = try await call("registerDevice", Body(ticket: ticket, relay: relay, name: name, pushKey: pushKey,
                                                             ctx: ctx, level: level))
    }

    /// Stops this device's alerts: notifications switched off in the app, or the phone signed out.
    func unregisterDevice() async throws {
        let _: Empty = try await call("unregisterDevice")
    }

    /// Removes this device from the computer (deleting the account, starting over): its access and alerts go.
    /// A computer older than `forgetDevice` only stops the alerts; the key is erased right after either way.
    func forgetDevice() async throws {
        do {
            let _: Empty = try await call("forgetDevice")
        } catch {
            let _: Empty = try await call("unregisterDevice")
        }
    }

    func registerActivity(botId: String, ticket: String) async throws {
        let _: Empty = try await call("registerActivity", ["botId": botId, "ticket": ticket])
    }

    func selectWorkspace(_ path: String) async throws -> String {
        struct Reply: Decodable { var path: String }
        let reply: Reply = try await call("selectWorkspace", ["path": path])
        return reply.path
    }

    func listDirs(_ path: String?) async throws -> DirListing {
        struct Body: Encodable { var path: String? }
        return try await call("listDirs", Body(path: path))
    }
}

// MARK: - Agent setup

public extension HostClient {
    func refreshBackends() async throws -> [Backend] {
        struct Res: Decodable { var backends: [Backend] }
        let res: Res = try await call("refreshBackends", timeout: 60)
        return res.backends
    }

    /// Starts (or rejoins) installing or signing in to `backend` in a terminal on the computer.
    /// `method`: a terminal sign-in method from `agentAuth`; nil runs Codync's own command. `loginProfile`: the
    /// login profile a `login` signs in; nil for the computer's own.
    func agentSetup(backend: String, step: SetupStep, method: String?, loginProfile: String? = nil, cols: Int, rows: Int) async throws -> String {
        struct Body: Encodable { var backend: String; var step: SetupStep; var method: String?; var loginProfile: String?; var cols: Int; var rows: Int }
        struct Res: Decodable { var term: String }
        // The first sign-in through a registry build can download it.
        let res: Res = try await call("agentSetup", Body(backend: backend, step: step, method: method, loginProfile: loginProfile, cols: cols, rows: rows), timeout: 300)
        return res.term
    }

    /// Starts the agent to see whether it's signed in and how it can be (first run may download it).
    /// `loginProfile`: the login profile to list them for; nil for the computer's own. The computer answers with the
    /// list it kept when it has one; `refresh` waits for a new one. `botId` asks for the permission modes that depend
    /// on one saved bot (Antigravity's Turbo), which the computer only offers where that bot is eligible.
    func agentModels(_ backend: String, loginProfile: String? = nil, refresh: Bool = false, botId: String? = nil) async throws -> AgentModels {
        try await call("agentModels", AgentModelsRequest(backend: backend, loginProfile: loginProfile, refresh: refresh ? true : nil, botId: botId), timeout: 300)
    }

    func agentAuth(_ backend: String) async throws -> AgentAuth {
        try await call("agentAuth", ["backend": backend], timeout: 300)
    }

    /// A new login profile for `backend` (an account one is signed out, an API key one has no key yet), and the
    /// agent list with it.
    func addLoginProfile(_ backend: String, kind: LoginProfile.Kind) async throws -> (loginProfile: LoginProfile, backends: [Backend]) {
        struct Res: Decodable { var loginProfile: LoginProfile; var backends: [Backend] }
        let res: Res = try await call("addLoginProfile", ["backend": backend, "kind": kind.rawValue])
        return (res.loginProfile, res.backends)
    }

    /// Asks the login profile's agent whether its sign-in went through, and as whom.
    func loginProfileAuth(_ backend: String, loginProfile: String) async throws -> [Backend] {
        struct Res: Decodable { var backends: [Backend] }
        let res: Res = try await call("agentAuth", ["backend": backend, "loginProfile": loginProfile], timeout: 300)
        return res.backends
    }

    /// Has the login profile's agent sign it in itself, in a browser on the computer; returns once that's done.
    func signInLoginProfile(_ backend: String, loginProfile: String) async throws -> [Backend] {
        struct Res: Decodable { var backends: [Backend] }
        let res: Res = try await call("agentAuthenticate", ["backend": backend, "loginProfile": loginProfile], timeout: 660)
        return res.backends
    }

    /// Names a login profile (`loginProfile` nil: the default one); an empty name clears it back to who it signs in.
    func renameLoginProfile(_ backend: String, loginProfile: String?, name: String) async throws -> [Backend] {
        struct Body: Encodable { var backend: String; var loginProfile: String?; var name: String }
        struct Res: Decodable { var backends: [Backend] }
        let res: Res = try await call("renameLoginProfile", Body(backend: backend, loginProfile: loginProfile, name: name))
        return res.backends
    }

    /// Fails while something still uses the login profile.
    func removeLoginProfile(_ loginProfile: String) async throws -> [Backend] {
        struct Res: Decodable { var backends: [Backend] }
        let res: Res = try await call("removeLoginProfile", ["loginProfile": loginProfile])
        return res.backends
    }

    /// An API key login profile's variables. `vars`: what the user typed (an empty value removes that variable);
    /// `importing`: names whose values the computer reads from its login shell now.
    func setLoginProfileKeys(_ loginProfile: String, vars: [String: String], importing: [String]) async throws -> [Backend] {
        struct Body: Encodable {
            var loginProfile: String; var vars: [String: String]; var importing: [String]
            private enum CodingKeys: String, CodingKey { case loginProfile, vars, importing = "import" }
        }
        struct Res: Decodable { var backends: [Backend] }
        let res: Res = try await call("setLoginProfileKeys", Body(loginProfile: loginProfile, vars: vars, importing: importing), timeout: 60)
        return res.backends
    }

    /// The names (never the values) of the login shell's variables, to import into an API key login profile.
    func loginShellVariables() async throws -> [String] {
        struct Res: Decodable { var names: [String] }
        let res: Res = try await call("loginShellVariables", timeout: 60)
        return res.names
    }

    /// Lets the agent sign itself in; returns once it's done (or gave up).
    func agentAuthenticate(_ backend: String, method: String) async throws -> AgentAuth {
        try await call("agentAuthenticate", ["backend": backend, "method": method], timeout: 660)
    }

    /// Saves keys for the agent on the computer (empty values remove them).
    func setAgentEnv(_ backend: String, vars: [String: String]) async throws -> AgentAuth {
        struct Body: Encodable { var backend: String; var vars: [String: String] }
        return try await call("setAgentEnv", Body(backend: backend, vars: vars), timeout: 300)
    }

    func termInput(_ term: String, _ bytes: Data) async throws {
        let _: Empty = try await call("termInput", ["term": term, "data": bytes.base64EncodedString()])
    }

    func termResize(_ term: String, cols: Int, rows: Int) async throws {
        struct Body: Encodable { var term: String; var cols: Int; var rows: Int }
        let _: Empty = try await call("termResize", Body(term: term, cols: cols, rows: rows))
    }

    func termClose(_ term: String) async throws {
        let _: Empty = try await call("termClose", ["term": term])
    }
}

/// `agentModels`' body: no `loginProfile` (the default login) when it's nil, no `botId` for a shared list.
struct AgentModelsRequest: Encodable {
    var backend: String
    var loginProfile: String?
    var refresh: Bool?
    var botId: String?
}

import CryptoKit
import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// A scripted transport: tests set its link state and push events; it records what the store asked.
actor FakeRemote: RemoteTransport {
    enum Checkpoint: Equatable, Sendable {
        case eventsSubscribed
        case called(String)
    }

    private var state: LinkState
    private var stateSinks: [AsyncStream<LinkState>.Continuation] = []
    private var eventSinks: [AsyncThrowingStream<Data, Error>.Continuation] = []
    private var mailboxSinks: [AsyncStream<MailboxEvent>.Continuation] = []
    private(set) var sent: [String] = []
    /// Each `send`'s quoted message, in order.
    private(set) var replyTos: [String?] = []
    /// Each `send`'s selected part of the quoted message, in order.
    private(set) var replyParts: [String?] = []
    private(set) var readReceipts: [Data] = []
    private var failReadReceipts = false
    private(set) var readAttempts = 0
    private(set) var shutdownCount = 0
    private var isShutdown = false

    private var checkpointSinks: [UUID: AsyncStream<Checkpoint>.Continuation] = [:]

    func checkpoints() -> AsyncStream<Checkpoint> {
        let id = UUID()
        let pair = AsyncStream<Checkpoint>.makeStream()
        checkpointSinks[id] = pair.continuation
        if subscribed { pair.continuation.yield(.eventsSubscribed) }
        for call in calls { pair.continuation.yield(.called(call)) }
        pair.continuation.onTermination = { [weak self] _ in
            Task { await self?.removeCheckpointSink(id) }
        }
        return pair.stream
    }

    private func removeCheckpointSink(_ id: UUID) { checkpointSinks[id] = nil }

    private func record(_ checkpoint: Checkpoint) {
        for sink in checkpointSinks.values { sink.yield(checkpoint) }
    }

    func setReadFailure(_ fail: Bool) { failReadReceipts = fail }
    private(set) var calls: [String] = []
    /// The string fields of each method's latest request.
    private(set) var bodies: [String: [String: String]] = [:]
    /// What the newest call of each method carried, as sent.
    private(set) var rawBodies: [String: Data] = [:]
    private(set) var uploadBodies: [Data] = []
    /// A method the computer refuses, with its sentence.
    private var refusals: [String: HostError] = [:]
    func refuse(_ method: String, _ sentence: String?, status: Int = 400) {
        refusals[method] = sentence.map { .http(status, $0) }
    }
    private var failures: [String: Int] = [:]
    /// The next `count` calls of `method` fail as if the link dropped under them.
    func fail(_ method: String, times count: Int) { failures[method] = count }
    private var historyToHold = 0
    private(set) var historyRequests: [Int64] = []
    private var heldHistory: [Int: CheckedContinuation<Data, Never>] = [:]

    func holdHistory(_ count: Int) { historyToHold = count }

    func answerHistory(_ index: Int, with json: String) {
        heldHistory.removeValue(forKey: index)?.resume(returning: Data(json.utf8))
    }

    private func readHistory(_ body: Data) async throws -> Data {
        let reply = try respond("history", body)
        let params = try JSONSerialization.jsonObject(with: body) as? [String: Any]
        let index = historyRequests.count
        historyRequests.append(params?["beforeSeq"] as? Int64 ?? -1)
        guard historyToHold > 0 else { return reply }
        historyToHold -= 1
        return await withCheckedContinuation { heldHistory[index] = $0 }
    }

    private var library = #"{"items":[]}"#
    private var holdsLibrary = false
    private var heldLibrary: CheckedContinuation<Data, Never>?
    var hasHeldLibrary: Bool { heldLibrary != nil }

    func setLibrary(_ json: String) { library = json }
    func holdNextLibrary() { holdsLibrary = true }
    func answerLibrary(_ json: String) {
        heldLibrary?.resume(returning: Data(json.utf8))
        heldLibrary = nil
    }

    private func readLibrary(_ body: Data) async throws -> Data {
        let reply = try respond("library", body)
        guard holdsLibrary else { return reply }
        holdsLibrary = false
        return await withCheckedContinuation { heldLibrary = $0 }
    }

    private var holdsThreadSend = false
    private var heldThreadSend: CheckedContinuation<Data, Error>?
    var hasHeldThreadSend: Bool { heldThreadSend != nil }
    private var threadEntries = #"{"entries":[]}"#
    private var holdsThreadEntries = false
    private var heldThreadEntries: CheckedContinuation<Data, Never>?
    var hasHeldThreadEntries: Bool { heldThreadEntries != nil }
    private var scopedOlderThreads: String?
    private var recallAnswer = "{}"
    private var holdsRecall = false
    private var heldRecall: CheckedContinuation<Data, Error>?
    var hasHeldRecall: Bool { heldRecall != nil }

    func holdNextThreadSend() { holdsThreadSend = true }
    func setThreadEntries(_ json: String) { threadEntries = json }
    func holdNextThreadEntries() { holdsThreadEntries = true }
    func answerThreadEntries(_ json: String) {
        let reply = heldThreadEntries
        heldThreadEntries = nil
        reply?.resume(returning: Data(json.utf8))
    }
    private func readThreadEntries(_ body: Data) async throws -> Data {
        let reply = try respond("threadEntries", body)
        guard holdsThreadEntries else { return reply }
        holdsThreadEntries = false
        return await withCheckedContinuation { heldThreadEntries = $0 }
    }
    private var readUploadAnswer = "{}"
    func setReadUpload(_ json: String) { readUploadAnswer = json }
    func setScopedOlderThreads(_ json: String) { scopedOlderThreads = json }
    func setRecallAnswer(_ json: String) { recallAnswer = json }
    func holdNextRecall() { holdsRecall = true }
    func answerRecall(_ result: Result<String, HostError>) {
        let reply = heldRecall
        heldRecall = nil
        reply?.resume(with: result.map { Data($0.utf8) }.mapError { $0 as Error })
    }
    func answerThreadSend(_ json: String) {
        answerThreadSend(.success(json))
    }
    func answerThreadSend(_ result: Result<String, HostError>) {
        let reply = heldThreadSend
        heldThreadSend = nil
        reply?.resume(with: result.map { Data($0.utf8) }.mapError { $0 as Error })
    }

    func refuseThreadSendBeforeWrite() {
        let reply = heldThreadSend
        heldThreadSend = nil
        reply?.resume(throwing: ThreadWriteLinkChanged())
    }

    private func sendMessage(_ method: String, _ body: Data) async throws -> Data {
        let reply = try respond(method, body)
        guard holdsThreadSend else { return reply }
        holdsThreadSend = false
        return try await withCheckedThrowingContinuation { heldThreadSend = $0 }
    }

    private func recallMessage(_ method: String, _ body: Data) async throws -> Data {
        let reply = try respond(method, body)
        guard holdsRecall else { return reply }
        holdsRecall = false
        return try await withCheckedThrowingContinuation { heldRecall = $0 }
    }

    private var holdsThreadUpload = false
    private var heldThreadUpload: CheckedContinuation<Void, Never>?
    var hasHeldThreadUpload: Bool { heldThreadUpload != nil }
    func holdNextThreadUpload() { holdsThreadUpload = true }
    func answerThreadUpload() { heldThreadUpload?.resume(); heldThreadUpload = nil }

    private func uploadToThread(_ method: String, _ body: Data) async throws -> Data {
        let reply = try respond(method, body)
        if holdsThreadUpload {
            holdsThreadUpload = false
            await withCheckedContinuation { heldThreadUpload = $0 }
        }
        return reply
    }

    private(set) var enqueued: [String] = []
    /// Each `setUsageOrder`'s ids, in order.
    private(set) var usageOrders: [[String]] = []
    private var holdsUsageOrders = false
    private var heldUsageOrders: [CheckedContinuation<Void, Never>] = []

    /// While on, each `setUsageOrder` waits for `answerUsageOrder`; turning it off answers the ones waiting.
    func holdUsageOrders(_ hold: Bool) {
        holdsUsageOrders = hold
        if !hold { while !heldUsageOrders.isEmpty { answerUsageOrder() } }
    }

    func answerUsageOrder() {
        if !heldUsageOrders.isEmpty { heldUsageOrders.removeFirst().resume() }
    }

    /// The apps `mcpClients` lists; `mcpClientRevoke` takes one away.
    private var mcpApps = ["a", "b"]
    private var holdsMcpApps = false
    private var heldMcpApps: CheckedContinuation<Void, Never>?
    /// The next `mcpClients` answers what it read only once `answerMcpApps` is called.
    func holdNextMcpApps() { holdsMcpApps = true }
    func answerMcpApps() { heldMcpApps?.resume(); heldMcpApps = nil }

    private func readMcpApps(_ body: Data) async throws -> Data {
        let reply = try respond("mcpClients", body)
        if holdsMcpApps {
            holdsMcpApps = false
            await withCheckedContinuation { heldMcpApps = $0 }
        }
        return reply
    }

    private func receiveUsageOrder(_ body: Data) async {
        let ids = (try? JSONSerialization.jsonObject(with: body) as? [String: [String]])?["ids"]
        usageOrders.append(ids ?? [])
        if holdsUsageOrders { await withCheckedContinuation { heldUsageOrders.append($0) } }
    }

    var cancelResult = MailboxCancel.cancelled

    /// The `agentModels` answer; by default an empty list, where no test has set one.
    private var agentModelsAnswer = #"{"models":[]}"#
    func setAgentModels(_ json: String) { agentModelsAnswer = json }

    private var hello = #"{"hostId":"h1","name":"Mac","version":"3.0.0","os":"macos","backends":[],"rev":0}"#
    /// What `hello` answers from now on (a host updated in place keeps its link).
    func setHello(_ json: String) { hello = json }

    init(_ state: LinkState) { self.state = state }

    var subscribed: Bool { !eventSinks.isEmpty }
    var eventSubscriptionCount: Int { eventSinks.count }

    func set(_ new: LinkState) {
        state = new
        for s in stateSinks { s.yield(new) }
    }

    func emit(_ json: String) {
        for s in eventSinks { s.yield(Data(json.utf8)) }
    }

    func emit(_ event: MailboxEvent) {
        for s in mailboxSinks { s.yield(event) }
    }

    private func respond(_ method: String, _ body: Data) throws -> Data {
        guard !isShutdown else { throw HostError.unreachable }
        calls.append(method)
        record(.called(method))
        let fields = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any]
        bodies[method] = fields?.compactMapValues { $0 as? String }
        rawBodies[method] = body
        if method == "upload" || method == "uploadToExpectedThread" { uploadBodies.append(body) }
        if let error = refusals[method] { throw error }
        if let left = failures[method], left > 0 {
            failures[method] = left - 1
            throw HostError.unreachable
        }
        switch method {
        case "agentModels":
            return Data(agentModelsAnswer.utf8)
        case "agentSetup":
            return Data(#"{"term":"t1"}"#.utf8)
        case "hello":
            return Data(hello.utf8)
        case "history":
            return Data(#"{"entries":[]}"#.utf8)
        case "library":
            return Data(library.utf8)
        case "threadEntries":
            return Data(threadEntries.utf8)
        case "readUpload":
            return Data(readUploadAnswer.utf8)
        case "recallQueued", "recallQueuedForEdit":
            return Data(recallAnswer.utf8)
        case "markRead":
            readAttempts += 1
            if failReadReceipts { throw HostError.unreachable }
            readReceipts.append(body)
            return Data("{}".utf8)
        case "send", "sendToExpectedThread":
            let b = ((try JSONSerialization.jsonObject(with: body)) as? [String: Any])?.compactMapValues { $0 as? String } ?? [:]
            sent.append(b["text"] ?? "")
            replyTos.append(b["replyTo"])
            replyParts.append(b["replyPart"])
            let entry = #"{"id":"e\#(sent.count)","seq":\#(sent.count),"botId":"\#(b["expectedThreadId"] ?? b["botId"] ?? "")","rev":\#(sent.count),"kind":"user","turn":1,"data":{"text":"\#(b["text"] ?? "")","clientNonce":"\#(b["clientNonce"] ?? "")"},"createdAt":1,"updatedAt":1}"#
            return Data(#"{"entry":\#(entry)}"#.utf8)
        case "startCall":
            // A fresh credential per provider session, so a test can tell a replaced session from the first.
            let n = calls.filter { $0 == "startCall" }.count
            return Data(#"{"instructions":"Be the relay.","tools":[],"credential":"token-\#(n)"}"#.utf8)
        case "setUsageOrder":
            return Data(#"{"providers":[]}"#.utf8)
        case "mcpClients":
            let rows = mcpApps.enumerated().map { #"{"id":"\#($1)","label":"App \#($1)","access":"ask","createdAt":\#($0),"expiresAt":0}"# }
            return Data(#"{"clients":[\#(rows.joined(separator: ","))]}"#.utf8)
        case "mcpClientRevoke":
            let id = (try JSONSerialization.jsonObject(with: body) as? [String: String])?["id"]
            mcpApps.removeAll { $0 == id }
            return Data("{}".utf8)
        case "olderThreads":
            if let scopedOlderThreads,
               (try JSONSerialization.jsonObject(with: body) as? [String: Any])?["botId"] != nil {
                return Data(scopedOlderThreads.utf8)
            }
            let row = #"{"botId":"b1","id":"t1","title":"Old","status":"done","thread":"th-1","createdAt":1,"endedAt":5}"#
            return Data(#"{"threads":[\#(row)],"more":false}"#.utf8)
        case "createBot", "updateBot":
            // The host's reply bot, which never carries a custom icon (icons sync on their own).
            let id = (try JSONSerialization.jsonObject(with: body) as? [String: Any])?["id"] as? String ?? "new"
            return Data(#"{"bot":{"id":"\#(id)","name":"Saved","rev":2}}"#.utf8)
        default:
            return Data("{}".utf8)
        }
    }

    nonisolated func call(_ method: String, body: Data, timeout: TimeInterval) async throws -> Data {
        if method == "setUsageOrder" { await receiveUsageOrder(body) }
        if method == "mcpClients" { return try await readMcpApps(body) }
        if method == "history" { return try await readHistory(body) }
        if method == "library" { return try await readLibrary(body) }
        if method == "threadEntries" { return try await readThreadEntries(body) }
        if method == "recallQueued" || method == "recallQueuedForEdit" { return try await recallMessage(method, body) }
        if method == "send" || method == "sendToExpectedThread" { return try await sendMessage(method, body) }
        if method == "upload" || method == "uploadToExpectedThread" { return try await uploadToThread(method, body) }
        return try await respond(method, body)
    }

    private func addEvents(_ c: AsyncThrowingStream<Data, Error>.Continuation) {
        eventSinks.append(c)
        record(.eventsSubscribed)
    }
    private func addState(_ c: AsyncStream<LinkState>.Continuation) {
        isShutdown = false
        c.yield(state)
        stateSinks.append(c)
    }
    private func addMailbox(_ c: AsyncStream<MailboxEvent>.Continuation) { mailboxSinks.append(c) }

    nonisolated func stream(_ request: HostStreamRequest) -> AsyncThrowingStream<Data, Error> {
        if case .term = request { return AsyncThrowingStream { c in Task { await self.playTerm(c) } } }
        return AsyncThrowingStream { c in Task { await self.addEvents(c) } }
    }

    /// How each setup terminal subscription goes, in order; once they are used up, a subscription stays open and quiet.
    enum TermRun: Sendable { case end, fail, exit(Int), outputThenFail(after: Duration) }
    private var termRuns: [TermRun] = []
    private(set) var termSubscriptions = 0
    func scriptTerm(_ runs: [TermRun]) { termRuns = runs }
    private func playTerm(_ c: AsyncThrowingStream<Data, Error>.Continuation) {
        termSubscriptions += 1
        guard !termRuns.isEmpty else { return }
        switch termRuns.removeFirst() {
        case .end: c.finish()
        case .fail: c.finish(throwing: HostError.unreachable)
        case let .outputThenFail(after):
            c.yield(Data(#"{"type":"output","data":"T3BlbiB0aGlzIGxpbms="}"#.utf8))
            Task {
                try? await Task.sleep(for: after)
                c.finish(throwing: HostError.unreachable)
            }
        case let .exit(code):
            c.yield(Data(#"{"type":"exit","code":\#(code)}"#.utf8))
            c.finish()
        }
    }

    nonisolated func states() -> AsyncStream<LinkState> {
        AsyncStream { c in Task { await self.addState(c) } }
    }

    private var computerSinks: [AsyncStream<Computer>.Continuation] = []
    private func addComputer(_ c: AsyncStream<Computer>.Continuation) { computerSinks.append(c) }
    /// What the host's `hello` says about the computer, once the link is up.
    func emit(_ computer: Computer) {
        for s in computerSinks { s.yield(computer) }
    }

    nonisolated func computerUpdates() -> AsyncStream<Computer> {
        AsyncStream { c in Task { await self.addComputer(c) } }
    }

    private var enqueueError: (any Error)?
    /// Every later `enqueue` throws `error`.
    func failEnqueue(_ error: any Error) { enqueueError = error }

    func enqueue(botId: String, text: String, clientNonce: String, replyTo: String?, replyPart: String?, pasted: [String]?) async throws {
        if let enqueueError { throw enqueueError }
        enqueued.append(clientNonce)
    }
    func cancelQueued(clientNonce: String) async -> MailboxCancel { cancelResult }
    func listQueued() async throws -> [QueuedItem] { enqueued.map { QueuedItem(nonce: $0, exp: nil, state: "queued") } }

    nonisolated func mailboxEvents() -> AsyncStream<MailboxEvent> {
        AsyncStream { c in Task { await self.addMailbox(c) } }
    }

    func shutdown() async {
        shutdownCount += 1
        isShutdown = true
        for index in Array(heldHistory.keys) { answerHistory(index, with: #"{"entries":[]}"#) }
        historyToHold = 0
        answerLibrary(#"{"items":[]}"#)
        holdsLibrary = false
        answerThreadSend("{}")
        answerThreadEntries(#"{"entries":[]}"#)
        holdsThreadEntries = false
        for s in eventSinks { s.finish() }
        for s in stateSinks { s.finish() }
        eventSinks = []
        stateSinks = []
    }
}

func randomComputer(_ name: String) -> Computer {
    let sk = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
    return Computer(id: RelayCrypto.computerId(signKey: sk), name: name, signKey: sk.base64URLForTests,
                    boxKey: (try! XWingMLKEM768X25519.PrivateKey()).publicKey.rawRepresentation.base64URLForTests,
                    cloud: URL(string: "https://cloud.example.dev"))
}

private extension Data {
    var base64URLForTests: String {
        base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
}

func context() -> (SharedStore.Context, String) {
    let suite = "CodyncUITests.\(UUID().uuidString)"
    return (SharedStore.Context(accountID: "user_\(UUID().uuidString)", suite: suite), suite)
}

/// Polls until `condition` holds (2 s at most).
@MainActor
func until(_ condition: @MainActor () async -> Bool) async -> Bool {
    for _ in 0..<200 {
        let satisfied = await condition()
        if satisfied { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return false
}

func botEvent(_ id: String, name: String, rev: Int) -> String {
    #"{"type":"bot","bot":{"id":"\#(id)","name":"\#(name)","rev":\#(rev),"lastAt":\#(rev)}}"#
}


extension FakeRemote {
    func setCancelResult(_ result: MailboxCancel) { cancelResult = result }
}

extension FakeRemote {
    /// The events stream ends with the link still up.
    func endEvents() {
        for s in eventSinks { s.finish() }
        eventSinks = []
    }
}

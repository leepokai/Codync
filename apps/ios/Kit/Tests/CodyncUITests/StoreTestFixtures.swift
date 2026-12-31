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
    /// What the newest call of each method carried, where it was all text.
    private(set) var bodies: [String: [String: String]] = [:]
    /// What the newest call of each method carried, as sent.
    private(set) var rawBodies: [String: Data] = [:]
    /// A method the computer refuses, with its sentence.
    private var refusals: [String: String] = [:]
    func refuse(_ method: String, _ sentence: String?) { refusals[method] = sentence }
    /// What a method answers, as JSON, in place of the usual.
    private var answers: [String: String] = [:]
    func setAnswer(_ method: String, _ json: String) { answers[method] = json }
    private var failures: [String: Int] = [:]
    /// The next `count` calls of `method` fail as if the link dropped under them.
    func fail(_ method: String, times count: Int) { failures[method] = count }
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

    private var holding: Set<String> = []
    private var held: [String: CheckedContinuation<Void, Never>] = [:]
    /// The next call of `method` answers what it read only once `answer` is called for it.
    func holdNext(_ method: String) { holding.insert(method) }
    func isHolding(_ method: String) -> Bool { held[method] != nil }
    func answer(_ method: String) { held.removeValue(forKey: method)?.resume() }

    private func reply(_ method: String, _ body: Data) async throws -> Data {
        let reply = try respond(method, body)
        if holding.remove(method) != nil { await withCheckedContinuation { held[method] = $0 } }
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
        bodies[method] = (try? JSONSerialization.jsonObject(with: body)) as? [String: String]
        rawBodies[method] = body
        if let sentence = refusals[method] { throw HostError.http(400, sentence) }
        if let left = failures[method], left > 0 {
            failures[method] = left - 1
            throw HostError.unreachable
        }
        if let answer = answers[method] { return Data(answer.utf8) }
        switch method {
        case "agentModels":
            return Data(agentModelsAnswer.utf8)
        case "agentSetup":
            return Data(#"{"term":"t1"}"#.utf8)
        case "hello":
            return Data(hello.utf8)
        case "markRead":
            readAttempts += 1
            if failReadReceipts { throw HostError.unreachable }
            readReceipts.append(body)
            return Data("{}".utf8)
        case "send":
            let b = (try JSONSerialization.jsonObject(with: body) as? [String: String]) ?? [:]
            sent.append(b["text"] ?? "")
            replyTos.append(b["replyTo"])
            replyParts.append(b["replyPart"])
            let entry = #"{"id":"e\#(sent.count)","seq":\#(sent.count),"botId":"\#(b["botId"] ?? "")","rev":\#(sent.count),"kind":"user","turn":1,"data":{"text":"\#(b["text"] ?? "")","clientNonce":"\#(b["clientNonce"] ?? "")"},"createdAt":1,"updatedAt":1}"#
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
            let row = #"{"botId":"b1","id":"t1","title":"Old","status":"done","thread":"th-1","createdAt":1,"endedAt":5}"#
            return Data(#"{"threads":[\#(row)],"more":false}"#.utf8)
        case "botSandbox":
            let id = (try JSONSerialization.jsonObject(with: body) as? [String: String])?["botId"] ?? ""
            return Data(#"{"bot":{"id":"\#(id)","sandbox":{"hold":"codync","isolateApps":true,"inEffect":"codync","folders":[]}}}"#.utf8)
        case "setComputerName":
            return body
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
        return try await reply(method, body)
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

/// Polls until `condition` holds (`limit` seconds at most).
@MainActor
func until(_ limit: Int = 2, _ condition: @MainActor () async -> Bool) async -> Bool {
    for _ in 0..<limit * 100 {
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

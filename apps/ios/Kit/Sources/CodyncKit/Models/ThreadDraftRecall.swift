import Foundation

/// The original queue entry in a thread's local Edit draft. An accepted link must confirm it again after relaunch.
public struct ThreadDraftRecall: Codable, Hashable, Sendable {
    public let computerId: ComputerID
    public let hostId: String
    public let thread: WorkThread
    public let entryId: String
    public let seq: Int64

    public init(computerId: ComputerID, hostId: String, thread: WorkThread, entryId: String, seq: Int64) {
        self.computerId = computerId
        self.hostId = hostId
        self.thread = thread
        self.entryId = entryId
        self.seq = seq
    }
}

public struct SavedThreadEditRetry: Codable, Sendable {
    public struct Failure: Codable, Sendable {
        public let entryId: String
        public let revision: Int64

        public init(entryId: String, revision: Int64) {
            self.entryId = entryId
            self.revision = revision
        }
    }

    public var nonce: String
    public var prior: [String: String] = [:]
    public var failure: Failure?
    public var shadowsComposer = false

    public init(nonce: String) { self.nonce = nonce }
}

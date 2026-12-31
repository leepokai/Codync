import CodyncKit
import Observation
import UIKit

/// One look at a bot's browser: the tab of a chat or thread as it changes, and what the user does in it.
@MainActor @Observable final class BrowserSession {
    /// How long after an answer that didn't come the next one is asked for.
    private static let retry = Duration.milliseconds(1500)
    /// And after one that says nothing changed.
    private static let same = Duration.milliseconds(250)

    let id: String
    private let model: BotStore
    private(set) var frame: BrowserFrame?
    /// The last picture, which stays until the tab has another, or none.
    private(set) var picture: (image: UIImage, page: CGSize)?
    /// The last answer didn't come.
    private(set) var lost = false
    /// What went wrong with the last thing the user did.
    private(set) var error: String?
    private var queue: [BrowserInput] = []
    private var sending = false

    init(_ id: String, model: BotStore) {
        self.id = id
        self.model = model
    }

    /// Keeps the picture as the tab is, until cancelled.
    func watch() async {
        var after: UInt64 = 0
        while !Task.isCancelled {
            do {
                let grant = model.browserGrants[id]
                let link = try await model.ready()
                let stream = model.eventsTask
                var next = try await link.browserFrame(botId: id, after: after, instance: frame?.instance, lease: grant?.lease)
                try Task.checkCancellation()
                guard stream == model.eventsTask, model.live != nil else { throw CancellationError() }
                if grant?.lease != model.browserGrants[id]?.lease { after = 0; continue }
                if next.control == .user && grant == nil { next.control = .elsewhere }
                if !next.open || next.control == .bot { model.interruptedBrowsers[id] = nil }
                if next.control != .user {
                    queue = []
                    model.browserGrants[id] = nil
                }
                let unchanged = next.instance == frame?.instance && next.number == after
                lost = false
                frame = next
                if let new = next.picture {
                    let image = await UIImage(data: new.jpeg)?.byPreparingForDisplay()
                    try Task.checkCancellation()
                    picture = image.map { ($0, new.size) }
                } else if !unchanged {
                    picture = nil
                }
                after = next.number ?? 0
                if next.open {
                    if unchanged { try? await Task.sleep(for: Self.same) }
                    continue
                }
            } catch {
                guard !Task.isCancelled else { return }
                lost = true
                frame = nil
                picture = nil
                queue = []
                if let lease = model.browserGrants.removeValue(forKey: id)?.lease { model.interruptedBrowsers[id] = lease }
                after = 0
            }
            try? await Task.sleep(for: Self.retry)
        }
    }

    /// Sends what the user does, one call after another.
    func send(_ inputs: [BrowserInput]) {
        guard frame?.control == .user, let grant = model.browserGrants[id], let link = model.live else { return }
        let stream = model.eventsTask
        queue = inputs.reduce(queue, BrowserInput.queued)
        guard !sending, !queue.isEmpty else { return }
        sending = true
        Task {
            while !queue.isEmpty {
                let batch = queue
                queue = []
                do {
                    guard stream == model.eventsTask, model.live != nil, grant.lease == model.browserGrants[id]?.lease else { break }
                    try await link.browserInput(botId: id, batch, lease: grant.lease)
                    error = nil
                } catch {
                    queue = []
                    self.error = error.localizedDescription
                }
            }
            sending = false
        }
    }
}

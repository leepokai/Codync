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
                let next = try await model.withLink { try await $0.browserFrame(botId: id, after: after) }
                lost = false
                frame = next
                let unchanged = next.number == after
                if let new = next.picture {
                    if let image = await UIImage(data: new.jpeg)?.byPreparingForDisplay() { picture = (image, new.size) }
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
            }
            try? await Task.sleep(for: Self.retry)
        }
    }

    /// Sends what the user does, one call after another.
    func send(_ inputs: [BrowserInput]) {
        queue = inputs.reduce(queue, BrowserInput.queued)
        guard !sending, !queue.isEmpty else { return }
        sending = true
        Task {
            while !queue.isEmpty {
                let batch = queue
                queue = []
                do {
                    try await model.withLink { try await $0.browserInput(botId: id, batch) }
                    error = nil
                } catch {
                    self.error = error.localizedDescription
                }
            }
            sending = false
        }
    }
}

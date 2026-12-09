import CodyncKit
import Foundation

/// A queued message just brought back to a message box (`BotStore.recallQueued`): which box, the quote it had, and a
/// fresh id each time so the box reacts to every one.
public struct Recall: Equatable, Sendable {
    public let id = UUID()
    public let draftKey: String
    public let reply: ReplyQuote?
}

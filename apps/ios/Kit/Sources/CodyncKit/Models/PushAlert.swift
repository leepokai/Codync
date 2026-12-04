import Foundation

/// Private notification content. Only the host and the device can read these fields.
public struct PushAlert: Decodable, Sendable {
    public let title: String
    public let subtitle: String?
    public let body: String
    /// The member bot speaking, when the alert is for a group chat.
    public let from: String?
    /// The chat, its first members and the speaker: names and avatars only, sent with the alert
    /// so a bot the phone hasn't seen yet still shows its face.
    public let faces: [Bot]?
    /// Cards waiting on the user across the sending computer (its threads without a bot included): all the app
    /// icon's badge counts. `nil` from a host before dots, whose alert leaves the badge as it is (the host's
    /// `unread`, for apps from before dots, is never read).
    public let waiting: Int?
}

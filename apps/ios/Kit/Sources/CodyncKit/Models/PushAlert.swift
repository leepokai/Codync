import Foundation

/// Private notification content. Only the host and the device can read these fields.
public struct PushAlert: Decodable, Sendable {
    public let title: String
    public let subtitle: String?
    public let body: String
    /// Which of `title` and `body` are Codync's own words, shown in the app's language: a bot's or a person's stay as
    /// written. Nil from an older host, whose alert shows as it came.
    public let ours: [String]?
    /// The member bot speaking, when the alert is for a group chat.
    public let from: String?
    /// The chat, its first members and the speaker: names and avatars only, sent with the alert
    /// so a bot the phone hasn't seen yet still shows its face.
    public let faces: [Bot]?
    /// Cards waiting on the user across the sending computer (its threads without a bot included): all the app
    /// icon's badge counts. `nil` from a host before dots, whose alert leaves the badge as it is (the host's
    /// `unread`, for apps from before dots, is never read).
    public let waiting: Int?

    public var shownTitle: String { shown(title, "title") }
    public var shownBody: String { shown(body, "body") }

    private func shown(_ text: String, _ field: String) -> String {
        ours?.contains(field) == true ? L10n.tr(text) : text
    }
}

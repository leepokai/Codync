/// Where the user started a bot's new session (`newSession`'s `via`, the `session_reset` event's property).
public enum NewSessionVia: String, Sendable {
    /// New session in the bot's menu, after its confirm.
    case menu
    /// `/new` sent alone in the bot's chat.
    case command
}

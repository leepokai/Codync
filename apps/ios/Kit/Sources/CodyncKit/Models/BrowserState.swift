/// The browser bots of a computer get (`hello.browser`, then the `browser` event): whether it can have one there, and how
/// its download goes, once for all of them.
public struct BrowserState: Codable, Sendable, Equatable {
    public struct Setup: Codable, Sendable, Equatable {
        /// missing · downloading · ready · failed
        public var state: String
        public var percent: Int?
        /// Why it failed, in the computer's words (English, a phrase of the catalogs).
        public var text: String?
    }

    /// Who has a bot's browser: the bot, the user in this conversation, or the user in another one of the bot.
    public enum Control: String, Codable, Sendable {
        case bot, user, elsewhere

        /// What the view says of who has the browser of the bot `name`, translated.
        public func note(_ name: String) -> String {
            let note = switch self {
            case .bot: "{name} is using it. Take over to click and type."
            case .user: "You have it. {name} waits until you hand it back."
            case .elsewhere: "{name} is controlled elsewhere. Hand back there first or wait five minutes after leaving."
            }
            return L10n.fill(L10n.tr(note), ["name": name])
        }
    }

    /// One conversation's tabs in its bot's browser.
    public struct Open: Codable, Sendable, Equatable {
        /// The chat or thread.
        public var botId: String
        public var ownerId: String?
        public var instance: String?
        /// The site in front; nil on a blank page.
        public var site: String?
        public var control: Control
        /// The bot asked the user to do something there.
        public var asks: Bool

        public var needsYou: Bool { asks && control != .user }

        /// What the capsule over the message box says, translated.
        public var label: String {
            let site = site ?? L10n.tr("Blank page")
            return control == .user ? "\(site) · \(L10n.tr("Taken over"))" : needsYou ? "\(site) · \(L10n.tr("Needs you"))" : site
        }
    }

    public struct Preferences: Codable, Sendable, Equatable {
        public var idleMinutes: Int
        public var mutedBots: [String]
    }
    public var preferences: Preferences?
    public var supported: Bool
    public var setup: Setup
    /// The conversations that have the browser of their bot open.
    public var open: [Open]?

    public var downloading: Int? { setup.state == "downloading" ? setup.percent ?? 0 : nil }
    public var failure: String? { setup.state == "failed" ? setup.text ?? "The browser didn't start." : nil }

    /// What the switch gives, or why it can't be turned on, translated.
    public var note: String {
        guard supported else { return L10n.tr("There's no browser for this kind of computer.") }
        let gives = L10n.tr("A browser of its own for this bot, with its own sign-ins. Yours is never touched.")
        return setup.state == "missing" ? gives + " " + L10n.tr("The first time, this computer downloads it (about 230 MB).") : gives
    }
}

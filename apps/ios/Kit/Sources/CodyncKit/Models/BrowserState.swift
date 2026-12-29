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

    public struct Tab: Codable, Sendable, Equatable {
        public var botId: String
        public var site: String?
        public var control: String
        public var asks: Bool
    }
    public var open: [Tab]?
    public var supported: Bool
    public var setup: Setup

    public var downloading: Int? { setup.state == "downloading" ? setup.percent ?? 0 : nil }
    public var failure: String? { setup.state == "failed" ? setup.text ?? "The browser didn't start." : nil }

    /// What the switch gives, or why it can't be turned on, translated.
    public var note: String {
        guard supported else { return L10n.tr("There's no browser for this kind of computer.") }
        let gives = L10n.tr("A browser of its own for this bot, with its own sign-ins. Yours is never touched.")
        return setup.state == "missing" ? gives + " " + L10n.tr("The first time, this computer downloads it (about 230 MB).") : gives
    }
}

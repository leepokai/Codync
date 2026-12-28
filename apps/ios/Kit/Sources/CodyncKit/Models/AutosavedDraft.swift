import Observation

/// The draft of a settings form that saves as you edit (the desktop's `AutosavedDraft`), with what it is weighed
/// against: the bot as the form last saw it on the host (`known`) and the draft its save on the way carries (`sent`).
/// Without `sent`, the echo of the form's own save reads as a change made elsewhere and takes back an edit undone
/// meanwhile. Saves go one at a time: `send`, then `landed`.
@MainActor @Observable public final class AutosavedDraft {
    public var draft: BotDraft
    @ObservationIgnored private var known: BotDraft
    @ObservationIgnored private var sent: BotDraft?

    public init(_ bot: Bot) {
        draft = BotDraft(bot)
        known = BotDraft(bot)
    }

    /// The host has `bot` now: each field not edited here takes it.
    public func follow(_ bot: Bot) {
        let fresh = BotDraft(bot)
        let followed = draft.rebased(from: known, onto: fresh, sent: sent)
        if sent != nil, followed != draft.rebased(from: known, onto: fresh) {
            Analytics.shared.capture(.settingsUndoPreserved)
        }
        known = fresh
        if followed != draft { draft = followed }
    }

    /// The draft to save over `saved`, the bot the host has now, or nil when it has every edit already. An unedited
    /// draft is never written back: a form that opened before the bot's agent changed would otherwise put the old
    /// agent back (the `tasks` flow on CI, run 49073282365).
    public func send(over saved: Bot) -> BotDraft? {
        follow(saved)
        guard draft != known else { return nil }
        sent = draft
        return draft
    }

    /// The save on the way ended: the host answered with `saved`, or refused it (nil).
    public func landed(_ saved: Bot?) {
        if let saved { follow(saved) }
        sent = nil
    }
}

/// Whose words a quote in a thread is, and what became of them (the desktop's `toldLine`).
public extension Entry {
    /// The small line over a quote: who wrote it, the level its turn was lowered to, and that the thread hasn't read it,
    /// in that order; empty for the host's own words (a new brief).
    var toldLine: [String] {
        guard let who = toldBy else { return [] }
        return [who, data.held.flatMap(HeldLevel.init)?.fill("Held to {level} for this turn"), notRead].compactMap(\.self)
    }

    /// Who told the thread.
    private var toldBy: String? {
        if let from = data.fromThread { return from.source }
        if let mcp = data.mcp { return L10n.fill(L10n.tr("From {app}"), ["app": mcp.label]) }
        if data.botReply == true { return L10n.tr("From another bot") }
        return data.relay == true ? L10n.tr("From the chat") : nil
    }

    private var notRead: String? {
        switch data.status {
        case "queued": L10n.tr("Queued")
        case "failed": L10n.tr("Failed to send")
        case "cancelled": L10n.tr("Not sent — stopped")
        default: nil
        }
    }
}

public extension ThreadSender {
    /// Which thread wrote a message. A title the host hides never shows.
    var source: String {
        if titleHidden == true {
            return app.map { L10n.fill(L10n.tr("From {app}"), ["app": $0.label]) } ?? L10n.tr("From another thread")
        }
        guard let app else { return L10n.fill(L10n.tr("From thread {name}"), ["name": title]) }
        return L10n.fill(L10n.tr("From {app}'s thread {name}"), ["app": app.label, "name": title])
    }
}

/// The level a turn was really lowered to, as the host says it; a word this app doesn't know is none.
enum HeldLevel: String {
    case ask, auto

    /// `phrase` with the level's own word (the pickers') in place of `{level}`.
    func fill(_ phrase: String) -> String {
        L10n.fill(L10n.tr(phrase), ["level": L10n.tr(self == .ask ? "Ask" : "Auto")])
    }
}

/// notice in a bot's chat: a thread the user or an outside app started asked the chat something; it opens that thread.
public struct ThreadAsk: Codable, Hashable, Sendable {
    public var taskId: String
    public var title: String
    /// The outside app whose thread it is.
    public var app: MCPSender?
    /// queued | working | done | failed
    public var status: String
    /// The level the chat's turn was lowered to for it; nil when it wasn't.
    public var held: String?

    public var failed: Bool { status == "failed" }

    /// What the line says after the thread's title: its app, the level the answer was lowered to, and that it is still
    /// at work.
    public var details: [String] {
        [
            app?.label,
            held.flatMap(HeldLevel.init)?.fill("Answer held to {level}"),
            status == "queued" || status == "working" ? L10n.tr("Working") : nil,
        ].compactMap(\.self)
    }
}

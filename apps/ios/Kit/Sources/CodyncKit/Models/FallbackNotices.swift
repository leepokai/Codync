import Foundation

// The chat notices a fallback chain posts beside its switches (`AgentSwitch`): a turn waiting for a limit to reset, and
// a model that reached its own limit with the next one carrying on (docs/features/agent-fallback.md).

/// notice: when every agent of a chain is out of usage, the message waits and goes out again at `at` (ms), unless
/// cancelled (`cancelResend`). Lenient: a field it can't read is left out, so the notice (and the chat) always decodes;
/// one without a time shows as a plain notice.
public struct Resend: Codable, Hashable, Sendable {
    public enum State: String, Codable, Sendable { case pending, sent, cancelled }

    public var at: Int64?
    /// Nil for a state this app doesn't know: no Cancel.
    public var state: State?

    public init(at: Int64, state: State) {
        self.at = at
        self.state = state
    }

    public init(from decoder: any Decoder) throws {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        at = (try? c.decodeIfPresent(Int64.self, forKey: .at)) ?? nil
        state = (try? c.decodeIfPresent(State.self, forKey: .state)) ?? nil
    }

    /// "Will resend at 3:00 PM", "Resent at 3:00 PM", "Resend cancelled"; nil without a time.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        guard let at else { return nil }
        let time = RelativeTime.clock(Date(milliseconds: at))
        return switch state {
        case .pending, nil: L10n.fill(tr("Will resend at {time}"), ["time": time])
        case .sent: L10n.fill(tr("Resent at {time}"), ["time": time])
        case .cancelled: tr("Resend cancelled")
        }
    }
}

/// notice: on one login, `from` (a model family, "Fable") reached its own weekly limit and `to` ("Opus") carries on.
/// Lenient, as `Resend` is; one without both names shows as a plain notice.
public struct ModelFallback: Codable, Hashable, Sendable {
    public var agent: String?
    public var from: String?
    public var to: String?
    public var resetsAt: Int64?

    public init(agent: String? = nil, from: String, to: String, resetsAt: Int64? = nil) {
        self.agent = agent
        self.from = from
        self.to = to
        self.resetsAt = resetsAt
    }

    public init(from decoder: any Decoder) throws {
        guard let c = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        agent = (try? c.decodeIfPresent(String.self, forKey: .agent)) ?? nil
        from = (try? c.decodeIfPresent(String.self, forKey: .from)) ?? nil
        to = (try? c.decodeIfPresent(String.self, forKey: .to)) ?? nil
        resetsAt = (try? c.decodeIfPresent(Int64.self, forKey: .resetsAt)) ?? nil
    }

    /// "Fable reached its weekly limit; Opus carries on"; nil without both models.
    public func line(_ tr: (String) -> String = { L10n.tr($0) }) -> String? {
        guard let from, let to, !from.isEmpty, !to.isEmpty else { return nil }
        return L10n.fill(tr("{from} reached its weekly limit; {to} carries on"), ["from": from, "to": to])
    }
}

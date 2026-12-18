import CodyncKit

/// How long a setup terminal keeps reattaching (Android `ReconnectBudget`): it gives up only once its failed attempts have
/// taken `limit` while the computer was reachable. Time away (the app in the background, the computer offline) never
/// counts, and any output starts it over.
struct ReconnectBudget {
    let limit: Duration
    private var spent = Duration.zero

    init(limit: Duration = .seconds(30)) {
        self.limit = limit
    }

    mutating func reset() { spent = .zero }

    /// One failed attempt that took `elapsed` (with its wait before the next); true once it is time to give up.
    mutating func failed(after elapsed: Duration, reachable: Bool) -> Bool {
        if reachable { spent += elapsed }
        return spent >= limit
    }
}

extension AnalyticsEvent.SetupTerminalFailure {
    /// Why a setup terminal didn't start: the computer refused it, its Codync is too old for it (an unknown method or
    /// step), or it never answered (Android `SetupTerminalFailure.ofStart`).
    static func start(after error: any Error) -> Self {
        switch error {
        case HostError.http(404, _), HostError.versionRefused(.updateHost): .outdatedHost
        case let HostError.http(_, message) where message.hasPrefix("`step` is"): .outdatedHost
        case HostError.http: .refused
        default: .start
        }
    }
}

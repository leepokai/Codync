/// How long a setup terminal keeps reattaching (Android `ReconnectBudget`): it gives up only once its failed attempts have
/// taken `limit` while the computer was reachable. Time away (the app in the background, the computer offline) never
/// counts, any output starts it over, and one attempt counts for `perAttempt` at most: a stream that stayed open for
/// minutes and then dropped is one failure, not minutes of them.
struct ReconnectBudget {
    let limit: Duration
    let perAttempt: Duration
    private var spent = Duration.zero

    init(limit: Duration = .seconds(30), perAttempt: Duration = .seconds(5)) {
        self.limit = limit
        self.perAttempt = perAttempt
    }

    mutating func reset() { spent = .zero }

    /// One failed attempt that took `elapsed` (with its wait before the next); true once it is time to give up.
    mutating func failed(after elapsed: Duration, reachable: Bool) -> Bool {
        if reachable { spent += min(elapsed, perAttempt) }
        return spent >= limit
    }
}

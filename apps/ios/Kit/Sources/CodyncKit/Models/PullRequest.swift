import Foundation

/// `refreshThreadPr`'s answer: a shown thread's pull request after the computer looked it up again (nil: it has none).
/// The bot's `work` carries it too; an older thread, past `work`, shows this one.
public struct ShownPull: Decodable, Sendable {
    public var pr: PullRequest?

    public init(pr: PullRequest?) {
        self.pr = pr
    }

    /// One it can't read is none.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        pr = try? c.decodeIfPresent(PullRequest.self, forKey: .pr)
    }

    private enum CodingKeys: String, CodingKey { case pr }
}

/// The pull request a thread is tied to (`work[].pr`), as its host looked it up with the user's `gh`: the newest
/// for its worktree's branch, else one its thread reported. The same words and symbols as the desktop's
/// `shared/pull-request.ts` and Android's `PullRequest`.
public struct PullRequest: Codable, Hashable, Sendable {
    public enum State: String, Codable, Sendable {
        case open, draft, merged, closed

        /// Its symbol.
        public var symbol: String {
            switch self {
            case .open, .draft: "arrow.triangle.pull"
            case .merged: "arrow.triangle.merge"
            case .closed: "xmark.circle"
            }
        }

        /// Its word: a phrase to look up.
        public var word: String {
            switch self {
            case .open: "In review"
            case .draft: "Draft"
            case .merged: "Merged"
            case .closed: "Closed"
            }
        }
    }

    /// Its checks all told.
    public enum Checks: String, Codable, Sendable {
        case passing, failing, pending

        public var symbol: String {
            switch self {
            case .passing: "checkmark"
            case .failing: "xmark"
            case .pending: "clock"
            }
        }

        public var word: String {
            switch self {
            case .passing: "Checks passing"
            case .failing: "Checks failing"
            case .pending: "Checks running"
            }
        }
    }

    /// Its reviews, as GitHub decides them.
    public enum Review: String, Codable, Sendable {
        case approved, changesRequested, reviewRequired

        public var word: String {
            switch self {
            case .approved: "Approved"
            case .changesRequested: "Changes requested"
            case .reviewRequired: "Review required"
            }
        }
    }

    public var number: Int
    public var url: URL
    public var state: State
    /// Nil when it has none, or the host didn't say.
    public var checks: Checks?
    /// Nil when none is asked for.
    public var review: Review?

    public init(number: Int, url: URL, state: State, checks: Checks? = nil, review: Review? = nil) {
        self.number = number
        self.url = url
        self.state = state
        self.checks = checks
        self.review = review
    }

    /// Unreadable without a number, an https link or a state this app knows; checks or a review it doesn't know
    /// read as none.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        number = try c.decode(Int.self, forKey: .number)
        url = try c.decode(URL.self, forKey: .url)
        guard url.scheme == "https" else {
            throw DecodingError.dataCorruptedError(forKey: .url, in: c, debugDescription: "only an https link opens")
        }
        state = try c.decode(State.self, forKey: .state)
        checks = try? c.decodeIfPresent(Checks.self, forKey: .checks)
        review = try? c.decodeIfPresent(Review.self, forKey: .review)
    }

    /// What it says to a screen reader: "Pull request #12, Merged, Checks passing, Approved", each part looked up
    /// with `tr`.
    public func label(_ tr: (String) -> String) -> String {
        let status = [state.word, checks?.word, review?.word].compactMap(\.self).map(tr).joined(separator: ", ")
        return L10n.fill(tr("Pull request #{number}, {status}"), ["number": String(number), "status": status])
    }
}

import Foundation

// An installed connector's page (CodyncUI InstalledConnectorSheet.swift; host/src/market/details.rs and health.rs):
// what its Connection card says, what Reconnect does, and how its Setup card names the install and the sign-in.

/// The first host with an installed connector's page (`connectorDetails`); an older one answers `unknown method`.
public let connectorPageHost = "2.62.0"

/// How a connector's last connection went (`health` in `connectors` and `connectorDetails`).
public struct ConnectorHealth: Codable, Hashable, Sendable {
    public enum State: String, Codable, Sendable {
        case ok
        /// The server refused the credential, or the sign-in ended: it needs Reconnect.
        case rejected
        /// Anything else, including a state a newer host adds.
        case failed

        public init(from decoder: Decoder) throws {
            self = State(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .failed
        }
    }

    public var state: State
    public var status: Int?
    /// Written by the host from the status code.
    public var error: String?
    /// Unix seconds.
    public var at: Int

    public init(state: State, status: Int? = nil, error: String? = nil, at: Int) {
        self.state = state
        self.status = status
        self.error = error
        self.at = at
    }

    public var date: Date { Date(timeIntervalSince1970: TimeInterval(at)) }
}

/// `connectorDetails`: an installed connector's page. Never holds a key's value.
public struct ConnectorDetails: Decodable, Hashable, Sendable {
    public enum Source: String, Decodable, Sendable { case registry, remote, local, composio }
    public enum SignIn: String, Decodable, Sendable { case oauth, key, none }

    public struct Tool: Decodable, Hashable, Sendable {
        public var name: String
        public var description: String
    }

    public var id: String
    public var name: String
    public var description: String?
    public var source: Source
    public var registryName: String?
    public var url: String?
    public var command: String?
    public var signIn: SignIn
    public var keys: [String]
    /// `none`, `signedIn` or `signedOut`.
    public var auth: String?
    public var canSignIn: Bool?
    public var needsReconnect: Bool
    public var health: ConnectorHealth?
    public var tools: [Tool]
    /// Nil when the start to list them failed.
    public var toolCount: Int?
    /// The failed start's message.
    public var error: String?

    /// `Installed from`'s value.
    public var sourceLabel: String {
        switch source {
        case .registry: "MCP Registry"
        case .remote: "Custom URL"
        case .local: "Command on this computer"
        case .composio: "Through Composio"
        }
    }

    /// `Sign-in`'s value.
    public var signInLabel: String {
        switch signIn {
        case .oauth: "OAuth sign-in"
        case .key: "Saved keys"
        case .none: "No sign-in"
        }
    }

    /// The OAuth state under `Sign-in`, for a connector that signs in.
    public var authLabel: String? {
        guard signIn == .oauth else { return nil }
        return auth == "signedIn" ? "Signed in" : "Signed out"
    }

    /// What Reconnect does here.
    public var reconnectAction: ReconnectAction {
        if signIn == .oauth || auth == "signedOut" { return .signIn }
        return signIn == .key ? .enterKeys : .checkAgain
    }
}

/// What a Reconnect tap does: sign in again, type new values for the saved keys, or check the connector again
/// (from the library's row, open its page).
public enum ReconnectAction: Equatable, Sendable {
    case signIn
    case enterKeys
    case checkAgain
}

public extension InstalledConnector {
    /// Whether bots can't use it until it is reconnected: the server refused its key, or its sign-in ended.
    var needsReconnecting: Bool { needsReconnect == true || needsSignIn }

    /// Whether a sign-in started from Reconnect went through: signed in, and no longer refused (the host clears the
    /// refusal when a sign-in finishes). A host without `needsReconnect` only says signed in.
    var signInFinished: Bool { auth == "signedIn" && needsReconnect != true }

    /// What the library row's Reconnect does, read from the list alone.
    var reconnectAction: ReconnectAction {
        if auth == "signedIn" || auth == "signedOut" { return .signIn }
        return keys.isEmpty ? .checkAgain : .enterKeys
    }

    /// The library row's second line.
    var rowSubtitle: String {
        if needsReconnecting { return "Reconnect so bots can use it" }
        if canSignIn == true { return "Sign in instead of using a saved token" }
        return command ?? url ?? description
    }
}

/// The page's Connection card: a head line, an optional detail line, and what its Reconnect does when it has one.
public struct ConnectionLines: Equatable, Sendable {
    public var head: String
    public var detail: String?
    public var reconnect: ReconnectAction?

    /// `installed`: the library's entry, shown at once; `details`: the page's, once loaded; `requestError`: why asking
    /// for `details` failed, a problem even when nothing is recorded.
    public init(installed: InstalledConnector?, details: ConnectorDetails?, loading: Bool, requestError: String? = nil) {
        let health = details?.health ?? installed?.health
        if details?.needsReconnect ?? installed?.needsReconnecting ?? false {
            head = "Needs reconnecting"
            detail = health?.error ?? "The sign-in ended. Reconnect so bots can use it."
            reconnect = details?.reconnectAction ?? installed?.reconnectAction
        } else if loading && details == nil {
            head = "Checking…"
            detail = nil
        } else if let error = details?.error ?? requestError ?? (health?.state == .failed ? health?.error : nil) {
            head = "Connection problem"
            detail = error
        } else {
            head = "Connected"
            detail = "A bot can use it once you turn it on in the bot's settings."
        }
    }

    public init(head: String, detail: String?, reconnect: ReconnectAction? = nil) {
        self.head = head
        self.detail = detail
        self.reconnect = reconnect
    }
}

/// The Last error card: the recorded refusal or failure and the failed start's message, each once, and when the
/// recorded one happened.
public struct LastError: Equatable, Sendable {
    public var messages: [String]
    public var at: Date?

    /// Nil when there is nothing to show.
    public init?(installed: InstalledConnector?, details: ConnectorDetails?) {
        let health = details?.health ?? installed?.health
        var messages: [String] = []
        for message in [health?.error, details?.error].compactMap(\.self) where !messages.contains(message) {
            messages.append(message)
        }
        guard !messages.isEmpty else { return nil }
        self.messages = messages
        at = health?.error == nil ? nil : health?.date
    }
}

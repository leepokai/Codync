import Foundation

/// One of the computer's installs (host/src/agent/term/setups.rs): an agent's install, or Codync's Node.js, runs on the
/// computer on its own, so the app shows where it stands beside the agent and attaches to its terminal when opened.
public struct AgentSetup: Decodable, Hashable, Sendable {
    public enum State: String, Decodable, Sendable {
        case running, needsInput, done, failed
    }

    /// Empty for Codync's Node.js, which belongs to the computer.
    public var backend: String
    public var step: SetupStep
    /// The terminal to attach to.
    public var term: String
    /// What it runs, for the user to read.
    public var command: String
    public var state: State
    public var code: Int?

    public init(backend: String, step: SetupStep, term: String, command: String = "", state: State, code: Int? = nil) {
        (self.backend, self.step, self.term, self.command, self.state, self.code) = (backend, step, term, command, state, code)
    }

    /// Still going: running, or stopped at a question.
    public var isLive: Bool { state == .running || state == .needsInput }

    /// Its state as the agent's card and step rows say it; nil once it is neither going nor failed.
    public var statusPhrase: String? {
        switch state {
        case .running: "Installing…"
        case .needsInput: "Needs your input"
        case .failed: "Couldn't install"
        case .done: nil
        }
    }

    /// An install sheet opens on it: it still goes, or it failed (its log and Try again). A finished run makes way for
    /// a new one, since the agent was opened to install it again.
    public var opensSheet: Bool { isLive || state == .failed }

    private enum CodingKeys: String, CodingKey { case backend, step, term, command, state, code }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        backend = try c.decode(String.self, forKey: .backend)
        step = try c.decode(SetupStep.self, forKey: .step)
        term = try c.decode(String.self, forKey: .term)
        command = try c.decodeIfPresent(String.self, forKey: .command) ?? ""
        state = try c.decode(State.self, forKey: .state)
        code = try c.decodeIfPresent(Int.self, forKey: .code)
    }

    /// The `agentSetups` of a hello, or the `setups` of an `agentSetups` event; what this app can't read (a newer step
    /// or state) is left out. Nil from a hello of a host before background installs.
    public static func list(in data: Data, event: Bool, decoder: JSONDecoder) -> [AgentSetup]? {
        struct Lossy: Decodable {
            var value: AgentSetup?
            init(from d: Decoder) throws { value = try? AgentSetup(from: d) }
        }
        struct Hello: Decodable { var agentSetups: [Lossy]? }
        struct Event: Decodable { var setups: [Lossy]? }
        let lossy = event ? (try? decoder.decode(Event.self, from: data))?.setups ?? [] : (try? decoder.decode(Hello.self, from: data))?.agentSetups
        return lossy?.compactMap(\.value).filter { $0.step != .login }
    }
}

public extension Array where Element == AgentSetup {
    /// The latest run of `step` for `backend` (none for Node.js), if the computer has one.
    func latest(_ step: SetupStep, for backend: String) -> AgentSetup? {
        let id = step == .node ? "" : backend
        return last { $0.step == step && $0.backend == id }
    }

    /// Runs that just ended or wait for the user: each one that changed into such a state since `previous`.
    func noticed(since previous: [AgentSetup]) -> [AgentSetup] {
        filter { s in s.state != .running && previous.first { $0.term == s.term }?.state != s.state }
    }
}

/// What the install sheet says: one phase from what the computer and the terminal told the app. The desktop, Android
/// and terminal apps say the same (`shared/install-phase.ts`).
public enum InstallPhase: Sendable, Equatable {
    case preparing, installing, needsInput, done, failed

    /// `error`: it couldn't start or the terminal is gone; `exitCode`: how it ended; `state`: the computer's word on
    /// it; `printed`: the installer printed something past its command line.
    public init(error: String?, exitCode: Int?, state: AgentSetup.State?, printed: Bool) {
        if error != nil { self = .failed; return }
        if let exitCode { self = exitCode == 0 ? .done : .failed; return }
        switch state {
        case .needsInput: self = .needsInput
        case .done: self = .done
        case .failed: self = .failed
        case .running, nil: self = printed ? .installing : .preparing
        }
    }

    /// The status line's title and the sentence under it, as catalog phrases (`{name}`, `{computer}`, `{code}`).
    public func texts(code: Int?) -> (title: String, detail: String) {
        switch self {
        case .preparing: ("Preparing…", "Getting the installer ready on {computer}.")
        case .installing: ("Installing…", "It keeps going on {computer} if you close this.")
        case .needsInput: ("Needs your input", "The installer is asking something. Answer it in Details.")
        case .done: ("Installed", "{name} is ready on {computer}.")
        case .failed: ("Couldn't install", code.map { $0 != 0 } == true ? "It stopped with error {code}. The log is in Details." : "It stopped. The log is in Details.")
        }
    }

    public var isLive: Bool { self == .preparing || self == .installing || self == .needsInput }
}

import CodyncKit
import SwiftTerm
import SwiftUI
import UIKit

/// One setup terminal on the host: keystrokes go up in order, output comes down. Every call asks `store` for its
/// client: the app going to the background drops the connection, and the one it makes coming back is a new client.
@MainActor @Observable
final class TermSession {
    private(set) var exitCode: Int?
    private(set) var error: String?
    /// The sign-in link the output printed last, for Copy link.
    private(set) var link: String?
    /// The terminal it attached to, once the computer answered.
    private(set) var term: String?
    /// What it printed last, for a one-line status; empty until it printed anything past its command line.
    private(set) var latest = ""
    @ObservationIgnored weak var view: TerminalView?
    @ObservationIgnored private weak var store: BotStore?
    /// The latest output, read for `link`.
    @ObservationIgnored private var recent = ""
    @ObservationIgnored private var size = (cols: 80, rows: 24)
    @ObservationIgnored private var sentSize = (cols: 0, rows: 0)
    @ObservationIgnored private let keys: AsyncStream<Data>.Continuation
    @ObservationIgnored private let keyStream: AsyncStream<Data>
    @ObservationIgnored private var typing: Task<Void, Never>?
    @ObservationIgnored private var stopRequested = false
    @ObservationIgnored private let retryDelay: Duration
    /// When reattaching gives up; each run starts it fresh.
    @ObservationIgnored private let budget: ReconnectBudget

    init(retryDelay: Duration = .seconds(1), budget: ReconnectBudget = ReconnectBudget()) {
        (keyStream, keys) = AsyncStream.makeStream()
        self.retryDelay = retryDelay
        self.budget = budget
    }

    /// `attach`: a run the computer already has (an install, ended or not), shown instead of starting one.
    func run(_ store: BotStore, backend: String, step: SetupStep, method: String?, loginProfile: String? = nil, attach: String? = nil) async {
        self.store = store
        guard let client = store.client else { return }
        let term: String
        do {
            if let attach {
                term = attach
            } else {
                let size = size
                // Not cancelled with the screen: a Stop pressed meanwhile still needs the run it started.
                term = try await Task { try await client.agentSetup(backend: backend, step: step, method: method, loginProfile: loginProfile, cols: size.cols, rows: size.rows) }.value
            }
        } catch {
            self.error = error.localizedDescription
            Analytics.shared.capture(.setupTerminalFailed(.start(after: error)))
            return
        }
        self.term = term
        if stopRequested {
            try? await client.termClose(term)
            return
        }
        sentSize = size
        syncSize()
        let keyStream = keyStream
        // One sender, so keystrokes can't overtake each other; keys typed while it reconnects go once it's back.
        typing = Task { [weak self] in
            for await bytes in keyStream {
                guard let client = await self?.liveClient() else { return }
                try? await client.termInput(term, bytes)
            }
        }
        // Reattach after a dropped connection; the host replays the whole scrollback.
        var budget = budget
        let clock = ContinuousClock()
        while exitCode == nil, !Task.isCancelled {
            guard let client = await liveClient() else { return }
            let attempt = clock.now
            do {
                view?.resetToInitialState()
                recent = ""
                // A size that didn't reach the computer while it was away goes now.
                syncSize()
                for try await event in client.termOutput(term) {
                    budget.reset()
                    switch event {
                    case .output(let data):
                        view?.feed(byteArray: ArraySlice(data))
                        read(data)
                    case .exit(let code): exitCode = code
                    }
                }
            } catch HostError.http(404, let message) {
                error = message
                Analytics.shared.capture(.setupTerminalFailed(.gone))
                return
            } catch {
                // Only time failing while the computer is reachable counts: one cut by the app leaving waits for its return,
                // and the store's own state can lag a dropped route for a few seconds.
                if budget.failed(after: clock.now - attempt + retryDelay, reachable: store.connection == .online) {
                    self.error = error.localizedDescription
                    Analytics.shared.capture(.setupTerminalFailed(.reconnect))
                    return
                }
            }
            if exitCode == nil { try? await Task.sleep(for: retryDelay) }
        }
    }

    /// The store's client once it's online; nil once the store or the task is gone.
    private func liveClient() async -> HostClient? {
        while !Task.isCancelled, let store {
            if store.connection == .online, let client = store.client { return client }
            try? await Task.sleep(for: .milliseconds(300))
        }
        return nil
    }

    private func read(_ data: Data) {
        recent = String((recent + String(decoding: data, as: UTF8.self)).suffix(32_000))
        if let found = SignInLink.find(in: recent) { link = found }
        let line = TermText.lastLine(recent)
        if line != latest { latest = line }
    }

    /// Everything it printed (the latest 32 000 characters), as plain text: Copy log.
    var plainLog: String { TermText.plain(recent) }

    func type(_ bytes: ArraySlice<UInt8>) {
        guard exitCode == nil else { return }
        keys.yield(Data(bytes))
    }

    /// What the user copied (a sign-in code), typed into the terminal.
    func paste(_ text: String) {
        guard !text.isEmpty else { return }
        type(ArraySlice(Array(text.utf8)))
        Analytics.shared.capture(.setupTerminalUsed(.paste))
    }

    func resized(cols: Int, rows: Int) {
        size = (cols, rows)
        syncSize()
    }

    private func syncSize() {
        guard let client = store?.client, let term, size != sentSize else { return }
        let size = size
        Task {
            // Not sent: the next reattach sends it.
            guard (try? await client.termResize(term, cols: size.cols, rows: size.rows)) != nil else { return }
            sentSize = size
        }
    }

    /// Leaving the screen ends whatever is still running.
    func close() {
        leave()
        guard exitCode == nil, let client = store?.client, let term else { return }
        Task { try? await client.termClose(term) }
    }

    /// Stop: ends the run, now or as soon as the computer says which it is.
    func stop() {
        stopRequested = true
        leave()
        guard let client = store?.client, let term else { return }
        Task { try? await client.termClose(term) }
    }

    /// Leaving the screen of an install, which runs on without it.
    func leave() {
        keys.finish()
        typing?.cancel()
    }

    /// Gives the keys to the terminal, to answer a question.
    func focus() {
        _ = view?.becomeFirstResponder()
    }
}

extension AnalyticsEvent.SetupTerminalFailure {
    /// Why a setup terminal didn't start: the computer refused it, its Codync is too old for it (an unknown method or
    /// step), or it never answered (Android `SetupTerminalFailure.ofStart`).
    static func start(after error: any Error) -> Self {
        switch error {
        case HostError.http(404, _), HostError.versionRefused(.updateHost): .outdatedHost
        case let HostError.http(_, message) where message.hasPrefix("`step` is"): .outdatedHost
        // Any other refusal, an app too old for this computer included, is the computer answering (Android `Refused`).
        case HostError.http, HostError.versionRefused, HostError.upgradeRequired: .refused
        default: .start
        }
    }
}

// MARK: - SwiftTerm bridge

final class TerminalBridge: NSObject, TerminalViewDelegate {
    let session: TermSession
    let background: SwiftUI.Color
    let open: (URL) -> Void

    init(session: TermSession, background: SwiftUI.Color, open: @escaping (URL) -> Void) {
        self.session = session
        self.background = background
        self.open = open
    }

    func make() -> TerminalView {
        let view = TerminalView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        view.terminalDelegate = self
        // design-value-ok: the terminal counts its columns in this size, whatever the reader's text size
        view.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        view.nativeBackgroundColor = UIColor(background)
        view.nativeForegroundColor = UIColor(Palette.text)
        view.keyboardDismissMode = .interactive
        session.view = view
        return view
    }

    func focus(_ view: TerminalView) {
        _ = view.becomeFirstResponder()
    }

    func send(source: TerminalView, data: ArraySlice<UInt8>) { session.type(data) }
    func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
        session.resized(cols: newCols, rows: newRows)
    }
    func requestOpenLink(source: TerminalView, link: String, params: [String: String]) {
        if let url = URL(string: link), url.scheme?.hasPrefix("http") == true { open(url) }
    }
    func setTerminalTitle(source: TerminalView, title: String) {}
    func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
    func scrolled(source: TerminalView, position: Double) {}
    func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
    func clipboardCopy(source: TerminalView, content: Data) {
        Pasteboard.copy(String(data: content, encoding: .utf8))
    }
}

struct TerminalSurface: UIViewRepresentable {
    let session: TermSession
    /// Takes the keys as it appears (a sign-in); an install's log, folded at first, doesn't.
    var focusOnOpen = true
    /// The ground it is drawn on: the sheet's, or the well an install's log sits in.
    var background = Palette.background
    let open: (URL) -> Void

    func makeCoordinator() -> TerminalBridge { TerminalBridge(session: session, background: background, open: open) }

    func makeUIView(context: Context) -> TerminalView {
        let view = context.coordinator.make()
        if focusOnOpen { Task { @MainActor in context.coordinator.focus(view) } }
        return view
    }

    func updateUIView(_ view: TerminalView, context: Context) {}
}

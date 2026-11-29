import CodyncKit
import SwiftTerm
import SwiftUI
import UIKit

/// Signing in to an agent, live: the command runs in a terminal on the computer and this screen is that terminal
/// (links open here). Installs have their own sheet (InstallSheet.swift), since they run on without it.
struct SetupTerminalView: View {
    let backend: Backend
    /// A terminal sign-in method the agent offered; nil runs Codync's own command.
    var method: AuthMethod?
    /// The login profile a `login` signs in; nil for the computer's own.
    var loginProfile: String?
    /// Back to the agent's sheet (the terminal is a step inside it).
    let back: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.openURL) private var openURL
    @State private var session = TermSession()
    @State private var copied = false

    private var title: String { method?.name ?? "Sign in to \(backend.name)" }

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text(title)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
            } trailing: {
                EmptyView()
            }
            TerminalSurface(session: session) { openURL($0) }
                .padding(.horizontal, 10)
                .padding(.top, 6)
            signInKeys
            footer
        }
        .background(Palette.background)
        .task {
            await session.run(model, backend: backend.id, step: .login, method: method?.id, loginProfile: loginProfile)
            await model.refreshBackends()
        }
        .onDisappear { session.close() }
    }

    /// A sign-in prints a long link and then asks for the code its page shows: one tap copies the one, one pastes the other.
    private var signInKeys: some View {
        HStack(spacing: 8) {
            Button(action: copyLink) {
                Label(L10n.tr(copied ? "Copied" : "Copy link"), systemImage: copied ? "checkmark" : "link")
                    .contentTransition(.opacity)
            }
            .buttonStyle(SecondaryButtonStyle())
            .disabled(session.link == nil)
            PasteButton(payloadType: String.self) { session.paste($0.joined()) }
                .buttonBorderShape(.capsule)
                .labelStyle(.titleAndIcon)
                .tint(Palette.bubbleAgent)
                .foregroundStyle(Palette.text)
                .disabled(session.exitCode != nil)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 10)
        .padding(.top, 8)
    }

    private func copyLink() {
        guard let link = session.link else { return }
        Pasteboard.copy(link)
        Analytics.shared.capture(.setupTerminalUsed(.copyLink))
        withAnimation(Motion.fade) { copied = true }
        Task {
            try? await Task.sleep(for: .seconds(2))
            withAnimation(Motion.fade) { copied = false }
        }
    }

    private var footer: some View {
        HStack(spacing: 8) {
            if let error = session.error {
                Text(L10n.tr(error)).foregroundStyle(Palette.danger)
            } else if let code = session.exitCode {
                Image(systemName: code == 0 ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                    .foregroundStyle(code == 0 ? Palette.added : Palette.warning)
                Text(code == 0 ? "Finished." : "Ended with an error (\(code)).")
                    .foregroundStyle(Palette.secondary)
            } else {
                ThinkingOrb(size: 14, color: Palette.secondary)
                Text(L10n.tr("Running on \(model.hostName). Links open on this device."))
                    .foregroundStyle(Palette.secondary)
            }
            Spacer(minLength: 0)
            if session.exitCode != nil {
                Button(L10n.tr("Done"), action: back).buttonStyle(.primary)
            }
        }
        .font(.footnote)
        .lineLimit(2)
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }
}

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

    init() {
        (keyStream, keys) = AsyncStream.makeStream()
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
                term = try await client.agentSetup(backend: backend, step: step, method: method, loginProfile: loginProfile, cols: size.cols, rows: size.rows)
            }
        } catch {
            self.error = error.localizedDescription
            Analytics.shared.capture(.setupTerminalFailed(.start))
            return
        }
        self.term = term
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
        var failures = 0
        while exitCode == nil, !Task.isCancelled {
            guard let client = await liveClient() else { return }
            do {
                view?.getTerminal().resetToInitialState()
                recent = ""
                // A size that didn't reach the computer while it was away goes now.
                syncSize()
                for try await event in client.termOutput(term) {
                    failures = 0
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
                // Only a failure while the computer is reachable counts: one cut by the app leaving waits for its return.
                if store.connection == .online { failures += 1 }
                if failures > 5 {
                    self.error = error.localizedDescription
                    Analytics.shared.capture(.setupTerminalFailed(.reconnect))
                    return
                }
            }
            if exitCode == nil { try? await Task.sleep(for: .seconds(1)) }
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

// MARK: - SwiftTerm bridge

final class TerminalBridge: NSObject, @preconcurrency TerminalViewDelegate {
    let session: TermSession
    let background: SwiftUI.Color
    let open: (URL) -> Void

    init(session: TermSession, background: SwiftUI.Color, open: @escaping (URL) -> Void) {
        self.session = session
        self.background = background
        self.open = open
    }

    @MainActor func make() -> TerminalView {
        let view = TerminalView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        view.terminalDelegate = self
        view.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        view.nativeBackgroundColor = UIColor(background)
        view.nativeForegroundColor = UIColor(Palette.text)
        view.keyboardDismissMode = .interactive
        session.view = view
        return view
    }

    @MainActor func focus(_ view: TerminalView) {
        _ = view.becomeFirstResponder()
    }

    @MainActor func send(source: TerminalView, data: ArraySlice<UInt8>) { session.type(data) }
    @MainActor func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
        session.resized(cols: newCols, rows: newRows)
    }
    @MainActor func requestOpenLink(source: TerminalView, link: String, params: [String: String]) {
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

/// Terminal output read as text: escapes (colors, cursor moves, titles) taken out.
enum TermText {
    static func plain(_ raw: String) -> String {
        let stripped = raw.replacing(/\x1b\[[0-9;?]*[ -\/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>]/, with: "")
        // A carriage return draws the line again from its start: keep what is drawn last.
        return stripped.split(separator: "\n", omittingEmptySubsequences: false)
            .map { line in line.split(separator: "\r").last { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.map(String.init) ?? "" }
            .joined(separator: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The last line with words on it, besides the `$ command` an install starts with: a spinner's frame says nothing.
    static func lastLine(_ raw: String) -> String {
        let lines = plain(raw).split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        return lines.last { line in !line.hasPrefix("$ ") && line.unicodeScalars.contains { CharacterSet.letters.contains($0) } } ?? ""
    }
}

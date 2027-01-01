import CodyncKit
import SwiftUI

/// A catalog connector's page: its logo, name and what it does, the connection's state, and one button at the bottom.
/// Opening it does nothing: Connect installs it (after showing where it runs and its keys, when there is a choice
/// or something to fill in), then signs in where the service wants that; Disconnect removes it.
/// The desktop's ConnectorDetail.tsx and Android's ConnectorDetail.kt are the same sheet.
struct ConnectorDetailSheet: View {
    let item: MarketConnector
    let from: AnalyticsEvent.ConnectorFrom
    /// A chat's connection request this answers: Connect finishes it and closes the sheet.
    var requestId: String?
    let done: () -> Void
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    private let signInFlow = ConnectorSignInFlow()
    @State private var optionId: String
    @State private var values: [String: String] = [:]
    @State private var settingUp = false
    @State private var busy: Busy?
    @State private var running: Task<Void, Never>?
    @State private var disconnecting = false
    @State private var error: String?
    /// A Connect here failed: a connector it saved keeps its Runs and Setup and isn't called Connected.
    @State private var failed = false
    /// This sheet's Connect installed it: after a failure, the next Connect installs again rather than only settling.
    @State private var installedHere = false

    init(item: MarketConnector, from: AnalyticsEvent.ConnectorFrom, requestId: String? = nil, done: @escaping () -> Void) {
        self.item = item
        self.from = from
        self.requestId = requestId
        self.done = done
        _optionId = State(initialValue: item.firstRunnable)
    }

    /// What the sheet is waiting for.
    private enum Busy { case connect, signIn, disconnect }

    private var option: MarketConnector.InstallOption? { item.options.first { $0.id == optionId } ?? item.options.first }
    private var installed: InstalledConnector? { item.installed(in: model.installedConnectors) }
    private var status: ConnectorStatus { ConnectorStatus(installed: installed, option: option, failed: failed) }

    /// Connected outside a chat's request: the one thing left to do is take it away.
    private var disconnects: Bool { status == .connected && requestId == nil }

    private var blocked: Bool {
        status.blocksConnect(option: option, values: values, settingUp: settingUp, installed: installed)
    }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("")
            form
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { action }
        .background(Palette.background)
        .textFieldStyle(.plain)
        .task {
            // Opened from a chat before Extensions loaded the installed list: load it, so the card and the event read what is there.
            await model.refreshPlugins()
            Analytics.shared.capture(.connectorDetailOpened(from, state: ConnectorStatus(installed: installed, option: option).event))
        }
        .signInCodeDialog(signInFlow.codePrompt)
        .confirmation(L10n.fill(L10n.tr("Disconnect {name}?"), ["name": item.title]), isPresented: $disconnecting,
                      message: "Bots lose this connector, and the keys saved for it are deleted.") {
            [DialogAction("Disconnect", destructive: true) { disconnect() }]
        }
        .onDisappear { values.removeAll() }
    }

    private var form: some View {
        CardForm {
            hero
            CardSection("Connection") {
                let lines = statusLines
                HStack(spacing: Space.s12) {
                    VStack(alignment: .leading, spacing: Space.s2) {
                        Text(lines.head).font(.body.weight(.medium)).foregroundStyle(Palette.text)
                        Text(lines.detail).font(.callout).foregroundStyle(Palette.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if busy != nil { Spinner() }
                }
                if let error {
                    Text(L10n.tr(error)).font(.footnote).foregroundStyle(Palette.danger)
                }
            }
            if settingUp && (installed == nil || failed) {
                setup.transition(.opacity.combined(with: .move(edge: .bottom)))
            }
        }
    }

    private var hero: some View {
        VStack(spacing: Space.s8) {
            ServiceLogo(website: item.website, name: item.title, registryName: item.name, size: 72)
            Text(item.title)
                .font(.title2.weight(.semibold))
                .foregroundStyle(Palette.text)
            if let d = item.description {
                Text(d).foregroundStyle(Palette.secondary).lineLimit(4)
            }
            if let w = item.website, let url = URL(string: w), url.scheme != nil {
                WebLink(w, url: url).font(.footnote).lineLimit(1)
            }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
    }

    /// Where it runs (when there is a choice) and its keys, shown after the first Connect.
    @ViewBuilder private var setup: some View {
        VStack(alignment: .leading, spacing: Space.s32) {
            if item.options.count > 1 {
                CardSection("Runs") {
                    ChoiceList(selection: Binding(get: { optionId }, set: { optionId = $0; values.removeAll() }), options: item.options.map { o in
                        (id: o.id, label: o.kind == "remote"
                            ? L10n.fill(L10n.tr("Hosted by {name}"), ["name": item.title])
                            // interface-text-ok: a package registry's name (npm)
                            : L10n.fill(L10n.tr("On {name} ({kind})"), ["name": model.hostName, "kind": o.kind]),
                         detail: o.missing.map { L10n.fill(L10n.tr("Needs {runtime}"), ["runtime": $0]) })
                    })
                }
            }
            if let option, !option.inputs.isEmpty, option.missing == nil {
                CardSection("Setup", footer: onHost("Keys are saved on {name} only.")) {
                    ForEach(option.inputs) { input in inputField(input) }
                }
            }
        }
    }

    private func inputField(_ input: MarketConnector.Input) -> some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            Group {
                if input.secret {
                    SecureField(input.name, text: binding(input))
                } else {
                    TextField(input.name, text: binding(input), prompt: Text(input.default ?? input.placeholder ?? input.name))
                }
            }
            .plainTextInput()
            if let d = input.description {
                Text(d + (input.required ? "" : L10n.tr(" (optional)"))).font(.caption).foregroundStyle(Palette.secondary)
            }
        }
    }

    private var action: some View {
        HStack {
            if disconnects {
                Button(L10n.tr("Disconnect")) { withAnimation(Motion.layout) { disconnecting = true } }
                    .buttonStyle(.secondary)
                    .disabled(busy != nil)
            } else {
                // While its sign-in waits for the browser, Connect opens the page again, for whoever came back without finishing.
                Button(L10n.tr("Connect")) { connect() }
                    .buttonStyle(.primary)
                    .disabled((busy != nil && busy != .signIn) || blocked)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.s12)
        .background(Palette.background)
    }

    private func binding(_ input: MarketConnector.Input) -> Binding<String> {
        Binding(get: { values[input.name] ?? "" }, set: { values[input.name] = $0 })
    }

    private func onHost(_ template: String) -> String { L10n.fill(L10n.tr(template), ["name": model.hostName]) }

    // MARK: Status

    /// The card's two lines: the connection's state, and what it means or what Connect does next.
    private var statusLines: (head: String, detail: String) {
        let connecting = L10n.tr("Connecting…")
        if busy == .signIn { return (connecting, L10n.fill(L10n.tr("Finish signing in to {name} in the browser…"), ["name": item.title])) }
        let (head, detail): (String, String) = switch status {
        case .connected: (L10n.tr("Connected"), L10n.tr("A bot can use it once you turn it on in the bot's settings."))
        case .needsSignIn: (L10n.tr("Not signed in"), L10n.tr("Sign in so bots can use it"))
        case let .needsRuntime(runtime):
            (L10n.fill(L10n.tr("Needs {runtime}"), ["runtime": runtime]),
             L10n.fill(L10n.tr("Runs with {runtime}, which isn't installed on {name}."), ["runtime": runtime, "name": model.hostName]))
        case .notConnected: (L10n.tr("Not connected"), setupNote)
        }
        return (busy == .connect ? connecting : head, detail)
    }

    /// What Connect asks for: keys (kept on the computer), a sign-in on the service's page, or nothing.
    private var setupNote: String {
        if let option, !option.inputs.isEmpty { return onHost("Keys are saved on {name} only.") }
        if option?.kind == "remote" {
            return L10n.fill(L10n.tr("No keys needed here. If {name} wants you to sign in, its sign-in page opens next."), ["name": item.title])
        }
        return L10n.tr("No setup needed.")
    }

    // MARK: Actions

    private func connect() {
        guard let action = item.connectAction(installed: installed, option: option, settingUp: settingUp, reinstall: failed && installedHere) else { return }
        Analytics.shared.capture(.connectorConnectTapped(from, step: action.step))
        switch action {
        case .setUp:
            withAnimation(Motion.layout) { settingUp = true }
        case let .settle(c):
            run { try await settle(c) }
        case let .install(option):
            run {
                let c = try await step(.install) { try await model.installConnector(item, option: option.id, inputs: values) }
                installedHere = true
                values.removeAll()
                return try await settle(c)
            }
        }
    }

    /// Signs `c` in when it waits for that, then hands it to the chat's request or checks it starts.
    /// `false`: the sign-in was cancelled, and the sheet stays as it is.
    private func settle(_ c: InstalledConnector) async throws -> Bool {
        if c.connectSignsIn {
            busy = .signIn
            guard try await step(.signIn, { try await signInFlow.signIn(c.id) }) else { return false }
        }
        busy = .connect
        try await step(.verify) {
            let client = try await model.ready()
            if let requestId {
                try await client.finishConnectionRequest(requestId, connectorId: c.id)
            } else {
                try await client.verifyConnector(c.id)
            }
        }
        await model.refreshPlugins()
        return true
    }

    private func run(_ work: @escaping @MainActor () async throws -> Bool) {
        let earlier = running
        running = Task {
            earlier?.cancel()
            await earlier?.value
            busy = .connect
            error = nil
            defer { busy = nil }
            do {
                if try await work() {
                    Analytics.shared.capture(.connectorConnectFinished(from, outcome: .connected))
                    failed = false
                    withAnimation(Motion.layout) { settingUp = false }
                    done()
                    // A chat's request is answered: back to the chat. From Extensions the page stays, now Connected.
                    if requestId != nil { dismiss() }
                } else {
                    Analytics.shared.capture(.connectorConnectFinished(from, outcome: .cancelled))
                }
            } catch {
                // Cancelled: the next Connect took its place, and says how it ends.
                guard !Task.isCancelled else { return }
                let failure = (error as? StepFailed)?.step ?? .other
                Analytics.shared.capture(.connectorConnectFinished(from, outcome: .failed(failure)))
                withAnimation(Motion.layout) { failed = true }
                self.error = ((error as? StepFailed)?.cause ?? error).localizedDescription
            }
        }
    }

    private func disconnect() {
        guard let installed else { return }
        busy = .disconnect
        error = nil
        Task {
            do {
                try await model.removeConnector(installed.id)
                done()
            } catch {
                self.error = error.localizedDescription
            }
            busy = nil
        }
    }
}

/// A failed step of Connect, so the outcome event can say which.
private struct StepFailed: Error {
    let step: AnalyticsEvent.ConnectFailure
    let cause: any Error
}

@MainActor
private func step<T>(_ name: AnalyticsEvent.ConnectFailure, _ run: () async throws -> T) async throws -> T {
    do {
        return try await run()
    } catch {
        throw StepFailed(step: name, cause: error)
    }
}

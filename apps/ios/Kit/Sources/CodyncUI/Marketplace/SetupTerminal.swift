import CodyncKit
import SwiftUI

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

    private var title: String { method?.name ?? L10n.fill(L10n.tr("Sign in to {name}"), ["name": backend.name]) }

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
                .padding(.horizontal, Space.s10)
                .padding(.top, Space.s6)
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
        HStack(spacing: Space.s8) {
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
        .padding(.horizontal, Space.s10)
        .padding(.top, Space.s8)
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
        HStack(spacing: Space.s8) {
            if let error = session.error {
                Text(L10n.tr(error)).foregroundStyle(Palette.danger)
            } else if let code = session.exitCode {
                // A clean finish needs no word: Done says it. Only a failed one keeps its line.
                if code != 0 {
                    Image(systemName: "exclamationmark.circle.fill").foregroundStyle(Palette.warning)
                    Text(L10n.fill(L10n.tr("Ended with an error ({code})."), ["code": "\(code)"])).foregroundStyle(Palette.secondary)
                }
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
        .padding(.horizontal, Space.s16)
        .padding(.vertical, Space.s10)
    }
}

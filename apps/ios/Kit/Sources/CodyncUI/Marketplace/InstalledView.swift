import CodyncKit
import SwiftUI

struct InstalledView: View {
    let back: () -> Void
    @Environment(BotStore.self) private var model
    private let signInFlow = ConnectorSignInFlow()
    @State private var removing: Removal?
    @State private var signingIn: String?
    @State private var viewingSkill: SkillRef?
    @State private var viewingConnector: InstalledConnector?
    @State private var editingKeys: InstalledConnector?

    private struct Removal: Identifiable {
        let id: String
        let name: String
        let isSkill: Bool
    }

    var body: some View {
        VStack(spacing: 0) {
            ScreenHeader {
                BackButton(action: back).keyboardShortcut(.cancelAction)
            } title: {
                Text(L10n.tr("Connectors & skills")).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            } trailing: {
                EmptyView()
            }
            list
        }
        .background(Palette.background)
        .codyncSheet(item: $viewingSkill) { SkillSheet(skill: $0) }
        .codyncSheet(item: $viewingConnector) { InstalledConnectorSheet(id: $0.id, store: model) }
        .codyncSheet(item: $editingKeys) { ConnectorCredentialEditor(connector: $0) { Task { await model.refreshPlugins() } } }
        .signInCodeDialog(signInFlow.codePrompt)
    }

    private var list: some View {
        CardForm {
            if model.installedConnectors.isEmpty && model.installedSkills.isEmpty {
                EmptyState(icon: "shippingbox", title: "Nothing installed", detail: "Connectors and skills you add show up here.")
            }
            if !model.installedConnectors.isEmpty {
                CardSection("Connectors") {
                    ForEach(model.installedConnectors) { c in
                        InstalledRow(title: c.name, subtitle: c.rowSubtitle, open: model.opensConnectorPage ? { viewingConnector = c } : nil) {
                            InstalledConnectorLogo(connector: c, size: 32)
                        } accessory: {
                            if signingIn == c.id {
                                Spinner()
                            } else if c.needsReconnecting {
                                Button(L10n.tr("Reconnect")) { reconnect(c) }
                                    .buttonStyle(PrimaryButtonStyle())
                                    .controlSize(.small)
                            } else if c.canSignIn == true {
                                Button(L10n.tr("Sign in")) { signIn(c.id) }
                                    .buttonStyle(PrimaryButtonStyle())
                                    .controlSize(.small)
                            }
                        } remove: {
                            removing = Removal(id: c.id, name: c.name, isSkill: false)
                        }
                    }
                }
            }
            if !model.installedSkills.isEmpty {
                CardSection("Skills") {
                    ForEach(model.installedSkills) { s in
                        InstalledRow(title: s.name, subtitle: s.description, open: { viewingSkill = SkillRef(s) }) {
                            SkillGlyph().frame(width: 32, height: 32)
                        } accessory: {
                            EmptyView()
                        } remove: {
                            removing = Removal(id: s.id, name: s.name, isSkill: true)
                        }
                    }
                }
            }
        }
        .confirmation(
            L10n.tr("Remove {name}?").replacingOccurrences(of: "{name}", with: removing?.name ?? ""),
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            message: removing.map { $0.isSkill ? "Bots stop using this skill." : "Bots lose this connector, and the keys saved for it are deleted." }
        ) {
            guard let r = removing else { return [] }
            return [DialogAction("Remove", destructive: true) {
                Task {
                    do {
                        if r.isSkill { try await model.removeSkill(r.id) } else { try await model.removeConnector(r.id) }
                    } catch {
                        model.lastError = error.localizedDescription
                    }
                }
            }]
        }
    }

    /// The row's Reconnect: sign in again, type new keys, or open the page to check it again.
    private func reconnect(_ c: InstalledConnector) {
        switch c.reconnectAction {
        case .signIn: signIn(c.id)
        case .enterKeys: editingKeys = c
        case .checkAgain: viewingConnector = c
        }
    }

    private func signIn(_ id: String) {
        signingIn = id
        Task {
            do {
                try await signInFlow.signIn(id)
            } catch {
                model.lastError = error.localizedDescription
            }
            signingIn = nil
        }
    }
}

/// A quiet "nothing here" message (replaces `ContentUnavailableView`).
private struct EmptyState: View {
    let icon: String
    let title: String
    let detail: String

    var body: some View {
        VStack(spacing: Space.s8) {
            Image(systemName: icon).font(.system(size: 28)).foregroundStyle(Palette.tertiary).accessibilityHidden(true)
            Text(L10n.tr(title)).font(.body.weight(.semibold)).foregroundStyle(Palette.text)
            Text(L10n.tr(detail)).font(.subheadline).foregroundStyle(Palette.secondary).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.s40)
    }
}

private struct InstalledRow<Icon: View, Accessory: View>: View {
    let title: String
    let subtitle: String
    /// Opens the item's details from its name.
    var open: (() -> Void)?
    @ViewBuilder let icon: Icon
    @ViewBuilder let accessory: Accessory
    let remove: () -> Void

    var body: some View {
        HStack(spacing: Space.s12) {
            if let open {
                Button(action: open) { label }.buttonStyle(.plain)
            } else {
                label
            }
            Spacer(minLength: Space.s12)
            accessory
            Button(L10n.fill(L10n.tr("Remove {name}"), ["name": title]), systemImage: "trash", role: .destructive, action: remove)
                .labelStyle(.iconOnly)
                .buttonStyle(.plain)
                .foregroundStyle(Palette.secondary)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
                .help(L10n.tr("Remove"))
        }
        .help(subtitle)
    }

    private var label: some View {
        HStack(spacing: Space.s12) {
            icon
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(title).foregroundStyle(Palette.text).lineLimit(1)
                Text(L10n.tr(subtitle)).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1)
            }
        }
        .contentShape(Rectangle())
    }
}

import CodyncKit
import SwiftUI

/// Bot settings' Sandbox, under Workspace: what holds the bot and the folders it may change, and whether outside apps'
/// threads on it stay isolated. Each change is saved at once, not with the form.
struct BotSandboxSection: View {
    let bot: Bot
    let sandbox: BotSandbox
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var picking = false
    @State private var confirming = false

    var body: some View {
        CardSection("Sandbox", fold: "bot.sandbox") {
            VStack(alignment: .leading, spacing: Space.s14) {
                heading("This bot")
                let choices = sandbox.choices(agent: model.backendName(bot.backend))
                ChoiceList(selection: Binding(get: { sandbox.inEffect }, set: { if $0 != .agent { model.setBotSandbox(bot, SandboxChange(hold: $0)) } }),
                           options: choices.map { ($0.id, $0.label.shown, $0.caption.shown) },
                           disabled: Set(choices.filter(\.disabled).map(\.id)))
            }
            .disabled(saving)
            if sandbox.inEffect == .codync {
                folders.disabled(saving).transition(.opacity)
                if sandbox.network != nil { BotSandboxNetwork(bot: bot, sandbox: sandbox, saving: saving).transition(.opacity) }
            }
            VStack(alignment: .leading, spacing: Space.s14) {
                heading("Threads outside apps start here")
                appThreads
            }
        } accessory: {
            BetaTag()
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: sandbox)
        // The agent's own settings change without the host: read again as it opens, and for a new mode or agent.
        .task(id: [bot.backend, bot.mode ?? "", bot.loginProfile ?? "", model.connection == .online ? "online" : ""]) {
            if model.connection == .online { await model.refreshBotSandbox(bot) }
        }
        .codyncSheet(isPresented: $picking, stack: .own) {
            FolderPicker(start: bot.projects?.first ?? model.hello?.home) { path in
                if !sandbox.folders.contains(where: { $0.path == path }) {
                    model.setBotSandbox(bot, SandboxChange(writable: sandbox.added + [path]))
                }
                picking = false
            }
        }
    }

    private var saving: Bool { model.sandboxSaving.contains(bot.id) }

    private func heading(_ title: String) -> some View {
        Text(L10n.tr(title)).font(.footnote.weight(.semibold)).foregroundStyle(Palette.secondary)
    }

    private var folders: some View {
        VStack(alignment: .leading, spacing: Space.s14) {
            ValueRow("Folders it can change") {
                IconButton("Add folder", systemImage: "plus") { picking = true }.padding(.vertical, -Space.s8)
            }
            ForEach(sandbox.folders) { row($0) }
            if let gaps = model.hello?.sandbox?.gaps, !gaps.isEmpty {
                Text("\(Text(L10n.tr("Partly supported")).foregroundStyle(Palette.attention)): \(gaps.map { L10n.tr($0) }.joined(separator: "; "))")
                    .font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func row(_ folder: BotSandbox.Folder) -> some View {
        HStack(spacing: Space.s12) {
            Image(systemName: "folder").foregroundStyle(Palette.secondary)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(verbatim: folder.kind == "own" ? L10n.tr("Bot's folder") : folder.path.folderName)
                    .foregroundStyle(Palette.text).lineLimit(1)
                Text(verbatim: folder.path).font(.caption).foregroundStyle(Palette.secondary).lineLimit(1).truncationMode(.middle)
                if let refused = folder.refused {
                    Text(L10n.tr(refused)).font(.caption).foregroundStyle(Palette.attention).fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: Space.s4)
            if folder.kind == "added" {
                IconButton("Remove folder", systemImage: "minus.circle") {
                    model.setBotSandbox(bot, SandboxChange(writable: sandbox.added.filter { $0 != folder.path }))
                }
                .padding(.vertical, -Space.s8)
            } else {
                Text(L10n.tr(folder.kind == "own" ? "Always included" : "Project")).font(.caption).foregroundStyle(Palette.secondary)
            }
        }
        .transition(.opacity)
    }

    /// On stays one tap; off names the risk and asks once more.
    private var appThreads: some View {
        Toggle(isOn: Binding(get: { sandbox.appsIsolated }, set: { on in
            if on { model.setBotSandbox(bot, SandboxChange(isolateApps: true)) } else { confirming = true }
        })) {
            VStack(alignment: .leading, spacing: Space.s2) {
                if sandbox.appsIsolated {
                    Text(L10n.tr("Run in a sandbox")).foregroundStyle(Palette.text)
                } else {
                    Text("\(Text(L10n.tr("Run in a sandbox")).foregroundStyle(Palette.text)) · \(L10n.tr("Not isolated"))")
                        .foregroundStyle(Palette.attention)
                }
                Text(verbatim: sandbox.appsCaption.shown).font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .toggleStyle(.codync)
        .disabled(sandbox.appsLocked || saving)
        .confirmation("Run outside apps' threads without a sandbox?", isPresented: $confirming, message: [
            L10n.tr("Levels below Allow then act on your computer directly too. For example:"),
            "• " + L10n.tr("A thread Cursor started reads a harmful web page, and follows it to your SSH keys."),
            "• " + L10n.tr("It can also read Codync's sign-in files, and could use them to change your bots."),
            L10n.tr("Turn this off only if you trust every app you connect."),
        ].joined(separator: "\n")) {
            [DialogAction("Don't isolate", destructive: true) { model.setBotSandbox(bot, SandboxChange(isolateApps: false)) }]
        }
    }
}

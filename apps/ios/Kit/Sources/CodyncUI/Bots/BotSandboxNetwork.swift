import CodyncKit
import SwiftUI

/// Where the bot may connect to in Codync's sandbox, and what it may reach besides its model where that is limited.
struct BotSandboxNetwork: View {
    let bot: Bot
    let sandbox: BotSandbox
    let saving: Bool
    @Environment(BotStore.self) private var model
    @State private var asking: Asking?
    @State private var typed = ""
    /// What the host refused, its prompt back once the last one has closed, and why.
    @State private var again: Asking?
    @State private var refusal: String?
    /// The prompt is on the screen, its closing included.
    @State private var prompting = false

    /// What the text prompt adds.
    private enum Asking { case domain, port }

    private var network: BotSandbox.Network { sandbox.network ?? .open }
    private var domains: [String] { sandbox.domains ?? [] }
    private var ports: [Int] { sandbox.localPorts ?? [] }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s14) {
            Text(L10n.tr("Network")).font(.footnote.weight(.semibold)).foregroundStyle(Palette.secondary)
            if sandbox.networkPicks {
                SegmentedChoice(selection: Binding(get: { network }, set: { model.setBotSandbox(bot, SandboxChange(network: $0)) }),
                                options: BotSandbox.Network.allCases.map { (id: $0, label: $0.label) })
            }
            Text(verbatim: sandbox.networkCaption.shown).font(.caption).foregroundStyle(Palette.secondary).lineSpacing(2)
                .fixedSize(horizontal: false, vertical: true)
            if network == .allowlist {
                ValueRow("Domains") { IconButton("Add domain", systemImage: "plus") { ask(.domain) }.padding(.vertical, -Space.s8) }
                ForEach(domains, id: \.self) { domain in
                    row(domain, icon: "globe", remove: "Remove domain") {
                        model.setBotSandbox(bot, SandboxChange(domains: domains.filter { $0 != domain }))
                    }
                }
            }
            if network != .open {
                ValueRow("Local ports") { IconButton("Add port", systemImage: "plus") { ask(.port) }.padding(.vertical, -Space.s8) }
                ForEach(ports, id: \.self) { port in
                    row(String(port), icon: "network", remove: "Remove port") {
                        model.setBotSandbox(bot, SandboxChange(localPorts: ports.filter { $0 != port }))
                    }
                }
            }
        }
        .disabled(saving)
        .textPrompt(asking == .port ? "Add port" : "Add domain",
                    isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                    message: refusal ?? (asking == .port
                        ? "A port on this computer the bot may connect to: 11434 for Ollama, 1234 for LM Studio, or your own server's."
                        : "A domain such as example.com. *.example.com covers its subdomains."),
                    field: DialogField(asking == .port ? "11434" : "registry.npmjs.org", text: $typed, keyboard: asking == .port ? .numberPad : .URL),
                    onClosed: { prompting = false; askAgain() }) {
            [DialogAction("Add", enabled: change != nil) { [change, asking] in
                guard let change else { return }
                model.setBotSandbox(bot, change) { reason in
                    (refusal, again) = (reason, asking)
                    askAgain()
                }
            }]
        }
    }

    private func ask(_ what: Asking) {
        typed = ""
        refusal = nil
        prompting = true
        asking = what
    }

    /// The prompt the host refused, with what was typed, to be corrected.
    private func askAgain() {
        guard !prompting, let again else { return }
        self.again = nil
        prompting = true
        asking = again
    }

    /// The change what was typed makes; nil while it isn't a domain or a port, or is on the list.
    private var change: SandboxChange? {
        switch asking {
        case .domain:
            let domain = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            return domain.isEmpty || domains.contains(domain) ? nil : SandboxChange(domains: domains + [domain])
        case .port:
            return BotSandbox.typedPort(typed).flatMap { ports.contains($0) ? nil : SandboxChange(localPorts: ports + [$0]) }
        case nil:
            return nil
        }
    }

    private func row(_ name: String, icon: String, remove: String, action: @escaping () -> Void) -> some View {
        HStack(spacing: Space.s12) {
            Image(systemName: icon).foregroundStyle(Palette.secondary)
            Text(verbatim: name).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: Space.s4)
            IconButton(remove, systemImage: "minus.circle", action: action).padding(.vertical, -Space.s8)
        }
        .transition(.opacity)
    }
}

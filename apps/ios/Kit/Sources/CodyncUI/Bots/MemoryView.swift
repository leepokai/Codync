import CodyncKit
import SwiftUI

/// A bot's memory: what all your bots know about you, what this one knows, its dreams, and its harness's own notes
/// when the user kept them on. A layer shows its whole `MEMORY.md` and its notes; the user edits them here or tells
/// the bot.
struct MemoryCard: View {
    let botId: String
    /// Kept by the page, whose pinned tabs show the sections.
    @Binding var memory: MemoryStore?
    @Binding var section: Section
    @Environment(BotStore.self) private var host
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var sheet: MemorySheet?
    /// Dreams showing all their lines.
    @State private var unfolded: Set<Int64> = []
    /// The switch whose turning on would leave the bot with both memories (its harness's own and Codync's), until the
    /// user answers.
    @State private var bothOn: BothOn?

    enum Section: Hashable { case yours, bot, dreams, harness }
    enum BothOn { case harness, codync }
    /// What an info button explains.
    enum Info: Identifiable { case harness, dreams; var id: Self { self } }

    private var bot: Bot? { host.bots[botId] }
    /// A long dream stops at a few lines, fewer when the screen is short (landscape); tapping it shows the rest.
    private func lines(_ run: Int64) -> Int? {
        if unfolded.contains(run) { return nil }
        return verticalSizeClass == .compact ? 2 : 5
    }

    var body: some View {
        VStack(spacing: Space.s14) {
            if let error = memory?.error {
                CardSection { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
            }
            if let notice = memory?.notice {
                Text(L10n.tr(notice)).font(.footnote).foregroundStyle(Palette.attention)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .transition(.opacity)
            }
            if let memory, let view = memory.view {
                switch section {
                case .yours, .bot: layer(memory, view: view)
                case .dreams: CardSection { dreams(view.dreams, failure: view.dreamFailure) }
                case .harness: CardSection { harness(view.projectMemory) }
                }
            } else if memory?.error == nil {
                CardSection { Text(L10n.tr("Loading memory…")).foregroundStyle(Palette.secondary) }
            }
        }
        .animation(Motion.layout, value: memory?.notice)
        .tracked(.screenViewed(.memory))
        // Memory changes anywhere move the bot's `memoryRev`: fetch again.
        .task(id: "\(botId)-\(bot?.memoryRev ?? 0)-\(bot?.sharedMemory ?? false)-\(bot?.harnessMemory ?? false)") {
            let store = memory ?? MemoryStore(botId: botId) { try await host.ready() }
            memory = store
            await store.load()
        }
        // Claude Code's section goes when its memory is turned off (on another device too).
        .onChange(of: memory?.view.map { $0.projectMemory == nil } ?? false) { _, gone in
            if gone && section == .harness { section = .bot }
        }
        .codyncSheet(item: $sheet) { sheet in
            if let memory { MemorySheetContent(sheet: sheet, memory: memory, bot: bot) }
        }
        .confirmation(bothOnTitle, isPresented: Binding(get: { bothOn != nil }, set: { if !$0 { bothOn = nil } }),
                      message: bothOnMessage, onCancel: { Analytics.shared.capture(.memoryBothOnAnswered(confirmed: false)) }) {
            let which = bothOn
            return [DialogAction("Turn on") {
                Analytics.shared.capture(.memoryBothOnAnswered(confirmed: true))
                guard let bot, let which else { return }
                switch which {
                case .harness: host.setHarnessMemory(bot, true)
                case .codync: host.setMemorySetting(bot) { $0.codyncMemory = true; $1.codyncMemory = true }
                }
            }]
        }
    }

    private var bothOnTitle: String {
        let name = host.backendName(bot?.backend ?? "claude")
        return bothOn == .codync ? L10n.tr("Turn on Codync's memory?")
            : L10n.tr("Turn on {name}'s own memory?").replacingOccurrences(of: "{name}", with: name)
    }

    private var bothOnMessage: String {
        let name = host.backendName(bot?.backend ?? "claude")
        return L10n.tr("The bot may remember things twice, the two memories can disagree, and both take up room in its context.")
            + " " + L10n.tr("Editing or forgetting something in Codync doesn't reach {name}'s own memory.")
                .replacingOccurrences(of: "{name}", with: name)
    }

    @ViewBuilder private func layer(_ memory: MemoryStore, view: MemoryView) -> some View {
        let shared = section == .yours
        let layer = shared ? view.yours : view.bot
        if let bot { switches(bot, view: view, shared: shared) }
        MemoryMainFile(memory: memory, shared: shared, layer: layer, open: show)
        if let files = view.files { MemoryFilesList(memory: memory, files: files, shared: shared, open: show) }
    }

    private func switches(_ bot: Bot, view: MemoryView, shared: Bool) -> some View {
        CardSection {
            if shared {
                MemoryPersonSwitch(bot: bot)
                Toggle(isOn: Binding(get: { bot.sharedMemory ?? view.shared }, set: { host.setSharedMemory(bot, $0) })) {
                    Text(L10n.tr("Use what your bots share"))
                }
                .toggleStyle(.codync)
            } else {
                // The harness's own memory: a switch where Codync can turn it off, "Shared" where every bot on it shares it.
                if bot.harnessMemory != nil || bot.harnessMemoryShared == true { harnessSwitch(bot) }
                CodyncMemorySwitch(bot: bot) { withAnimation(Motion.layout) { bothOn = .codync } }
            }
        }
    }

    private func harnessSwitch(_ bot: Bot) -> some View {
        let name = host.backendName(bot.backend)
        let own = L10n.tr("{name}'s own memory").replacingOccurrences(of: "{name}", with: name)
        return HStack(spacing: Space.s4) {
            Text(own).lineLimit(1).layoutPriority(1)
            IconButton(L10n.tr("About {name}'s own memory").replacingOccurrences(of: "{name}", with: name), systemImage: "info.circle") {
                show(.info(.harness))
            }
            if let on = bot.harnessMemory {
                // Codync's memory is on whenever the harness's is off, so turning this on always leaves both on: ask first.
                Toggle(isOn: Binding(get: { on }, set: { next in
                    if next { withAnimation(Motion.layout) { bothOn = .harness } } else { host.setHarnessMemory(bot, false) }
                })) { EmptyView() }
                    .toggleStyle(.codync)
                    .accessibilityLabel(own)
            } else {
                Spacer(minLength: Space.s8)
                Text(L10n.tr("Shared")).foregroundStyle(Palette.secondary).lineLimit(1)
            }
        }
    }

    private func show(_ next: MemorySheet) {
        withAnimation(Motion.layout) { sheet = next }
    }

    /// What dreaming did.
    @ViewBuilder private func dreams(_ runs: [DreamRun], failure: DreamFailure?) -> some View {
        HStack(alignment: .top, spacing: Space.s8) {
            Text(L10n.tr("Between chats the bot tidies its memory from your own words."))
                .font(.footnote).foregroundStyle(Palette.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
            IconButton("About dreaming", systemImage: "info.circle") {
                withAnimation(Motion.layout) { sheet = .info(.dreams) }
            }
        }
        if let bot { DreamSettings(bot: bot) }
        if let failure { dreamFailure(failure) }
        if runs.isEmpty { empty("moon", "No dreams yet.") }
        ForEach(runs) { run in
            VStack(alignment: .leading, spacing: Space.s4) {
                Text("\(Date(milliseconds: run.at).formatted(.relative(presentation: .named)))\(run.undone ? L10n.tr(" · undone") : "")")
                    .fontWeight(.semibold)
                let limit = lines(run.id)
                ForEach(run.added, id: \.id) { Text(verbatim: "+ \($0.text)").foregroundStyle(Palette.added).lineLimit(limit) }
                ForEach(run.archived, id: \.id) { Text(verbatim: "− \($0.text)").foregroundStyle(Palette.removed).lineLimit(limit) }
                ForEach(run.files ?? [], id: \.version) { Label(L10n.fill(L10n.tr("Added to {name}"), ["name": $0.name]), systemImage: "doc.text").foregroundStyle(Palette.secondary) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { withAnimation(Motion.layout) { unfolded.formSymmetricDifference([run.id]) } }
            .padding(.vertical, Space.s6)
        }
    }

    /// Dreaming keeps failing: since when, how often, and the error, until a run goes through.
    private func dreamFailure(_ failure: DreamFailure) -> some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            Label("\(L10n.tr("Dreaming failed")) · \(Date(milliseconds: failure.at).formatted(.relative(presentation: .named)))",
                  systemImage: "exclamationmark.triangle")
                .fontWeight(.semibold).foregroundStyle(Palette.attention)
            Text(L10n.tr("Tried {count} times in a row. It tries again later; until then nothing new is remembered.")
                .replacingOccurrences(of: "{count}", with: "\(failure.failures)"))
                .font(.footnote).foregroundStyle(Palette.secondary)
            Text(L10n.tr(failure.error)).font(.caption).foregroundStyle(Palette.tertiary).textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, Space.s6)
    }

    @ViewBuilder private func harness(_ project: MemoryView.Project?) -> some View {
        if let project {
            Text(L10n.tr("Claude Code's own notes, read-only here."))
                .font(.footnote).foregroundStyle(Palette.secondary)
            Text(project.path).font(.caption).foregroundStyle(Palette.tertiary).textSelection(.enabled)
            if project.text.isEmpty { empty("brain", "Nothing yet. Claude Code's notes show up here once it saves some.") }
            else { Text(project.text).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }
        }
    }

    private func empty(_ icon: String, _ text: String) -> some View {
        VStack(spacing: Space.s8) {
            Image(systemName: icon).font(.title3).foregroundStyle(Palette.tertiary)
            Text(L10n.tr(text)).multilineTextAlignment(.center).foregroundStyle(Palette.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.s20)
    }
}

/// The memory page's own tabs, pinned under the details page's.
struct MemoryTabs: View {
    let botId: String
    let memory: MemoryStore?
    @Binding var section: MemoryCard.Section
    @Environment(BotStore.self) private var host

    var body: some View {
        let harness = memory?.view?.projectMemory != nil
        TabChoice(selection: Binding(get: { section }, set: { value in
            withAnimation(Motion.layout) { section = value }
            // Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: read them again on the way in.
            if value == .harness { Task { await memory?.load() } }
        }), options: [(MemoryCard.Section.yours, "About you"), (.bot, "This bot"), (.dreams, "Dreams")]
            + (harness ? [(.harness, host.backendName(host.bots[botId]?.backend ?? "claude"))] : []))
    }
}

/// A layer's whole `MEMORY.md`: how full it is, and its text, which a tap edits.
struct MemoryMainFile: View {
    let memory: MemoryStore
    let shared: Bool
    let layer: MemoryLayer
    let open: (MemorySheet) -> Void
    @Environment(BotStore.self) private var host

    private var text: String { memory.main[shared] ?? "" }

    private func edit() {
        open(.note(.file("MEMORY.md"), shared: shared))
    }

    var body: some View {
        CardSection("MEMORY.md") {
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text(L10n.tr(shared ? "Nothing shared yet." : "Nothing yet. What this bot learns about the work shows up here."))
                    .foregroundStyle(Palette.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                let files = (shared ? memory.view?.files?.yours : memory.view?.files?.bot)?.files ?? []
                MemoryText(content: text, notes: Set(files.filter { !$0.deleted }.map(\.name)),
                           openNote: { open(.read($0, shared: shared)) },
                           edit: host.editsMemory ? { edit() } : nil)
            }
        } accessory: {
            Text(L10n.fill(L10n.tr("{used} of {cap}"), ["used": layer.used.formatted(), "cap": layer.cap.formatted()]))
                .font(.caption).foregroundStyle(Palette.tertiary)
            if host.editsMemory {
                if !shared { IconButton("Import from Claude Code", systemImage: "square.and.arrow.down") { open(.importClaude) } }
                IconButton("Edit MEMORY.md", systemImage: "pencil", action: edit)
            }
        }
    }
}

/// A memory file as it is, headings bold. The `→ note.md` ending a line opens that note; a tap anywhere else edits.
struct MemoryText: View {
    let content: String
    /// The notes of the same layer a line may point to.
    var notes: Set<String> = []
    var openNote: (String) -> Void = { _ in }
    var edit: (() -> Void)?

    private static let scheme = "codync-note:"

    private var text: AttributedString {
        let lines = content.trimmingCharacters(in: .newlines).split(separator: "\n", omittingEmptySubsequences: false)
        return lines.enumerated().reduce(into: AttributedString()) { text, item in
            var line = AttributedString(String(item.element))
            if item.element.hasPrefix("#") {
                line.inlinePresentationIntent = .stronglyEmphasized
            } else if let path = memoryPointer(item.element), notes.contains(path),
                      let range = line.range(of: path, options: .backwards) {
                line[range].link = URL(string: Self.scheme + path)
                line[range].underlineStyle = .single
            }
            if item.offset > 0 { text += AttributedString("\n") }
            text += line
        }
    }

    var body: some View {
        Text(text)
            .font(.footnote.monospaced())
            .foregroundStyle(Palette.text)
            .tint(Palette.secondary)
            // No `contentShape` on the text: it would take a tap on a link before the link does.
            .onTapGesture { edit?() }
            .frame(maxWidth: .infinity, alignment: .leading)
            // The blank space beside short lines edits too, from behind the text so links keep their taps.
            .background(Color.clear.contentShape(Rectangle()).onTapGesture { edit?() })
            .environment(\.openURL, OpenURLAction { url in
                openNote(String(url.absoluteString.dropFirst(Self.scheme.count)))
                return .handled
            })
            .accessibilityAction(named: L10n.tr("Edit")) { edit?() }
    }
}

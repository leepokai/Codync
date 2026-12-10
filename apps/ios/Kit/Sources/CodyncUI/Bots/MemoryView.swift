import CodyncKit
import SwiftUI

/// A bot's memory: what all your bots know about you, what this one knows, its dreams, and its harness's own notes
/// when the user kept them on. The user changes a layer here (each line's and heading's `⋯`) or by telling the bot.
struct MemoryCard: View {
    let botId: String
    @Environment(BotStore.self) private var host
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var memory: MemoryStore?
    @State private var section: Section = .bot
    @State private var sheet: MemorySheet?
    /// The fact the user asked to forget, until they confirm.
    @State private var forgetting: (text: String, shared: Bool)?
    /// Entries and dreams showing all their lines.
    @State private var unfolded: Set<Fold> = []
    /// The switch whose turning on would leave the bot with both memories (its harness's own and Codync's), until the
    /// user answers.
    @State private var bothOn: BothOn?

    enum Section: Hashable { case yours, bot, dreams, harness }
    enum BothOn { case harness, codync }
    /// What an info button explains.
    enum Info: Identifiable { case harness, dreams; var id: Self { self } }
    /// What a tap unfolds.
    enum Fold: Hashable { case entry(Int64), dream(Int64) }

    private var bot: Bot? { host.bots[botId] }
    /// A long memory stops at a few lines, fewer when the screen is short (landscape); tapping it shows the rest.
    private func lines(_ key: Fold) -> Int? {
        if unfolded.contains(key) { return nil }
        return verticalSizeClass == .compact ? 2 : 5
    }

    private func unfold(_ key: Fold) {
        withAnimation(Motion.layout) { unfolded.formSymmetricDifference([key]) }
    }

    var body: some View {
        VStack(spacing: 10) {
            TabChoice(selection: Binding(get: { section }, set: { value in
                withAnimation(Motion.layout) { section = value }
                // Claude Code writes its notes outside Codync, so nothing moves `memoryRev`: read them again on the way in.
                if value == .harness { Task { await memory?.load() } }
            }), options: sections(memory?.view))
            CardSection {
                if let memory { contents(memory) }
                else { Text(L10n.tr("Loading memory…")).foregroundStyle(Palette.secondary) }
            }
            .animation(Motion.layout, value: memory?.notice)
        }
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
        .confirmation("Forget this?", isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }),
                      message: "No bot or dreaming will write it back.") {
            // Taken now: the system dialog clears `forgetting` before it runs the action.
            let target = forgetting
            return [DialogAction("Forget", destructive: true) {
                if let fact = target { memory?.editInPlace(.line(old: fact.text, new: nil), shared: fact.shared) }
            }]
        }
    }

    @ViewBuilder private func contents(_ memory: MemoryStore) -> some View {
        if let error = memory.error { Text(L10n.tr(error)).foregroundStyle(Palette.danger).textSelection(.enabled) }
        if let notice = memory.notice {
            Text(L10n.tr(notice)).font(.footnote).foregroundStyle(Palette.attention)
                .frame(maxWidth: .infinity, alignment: .leading)
                .transition(.opacity)
        }
        if let view = memory.view {
            switch section {
            case .yours, .bot: layer(memory, view: view)
            case .dreams: dreams(view.dreams, failure: view.dreamFailure)
            case .harness: harness(view.projectMemory)
            }
        } else if memory.error == nil {
            Text(L10n.tr("Loading memory…")).foregroundStyle(Palette.secondary)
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

    private func sections(_ view: MemoryView?) -> [(id: Section, label: String)] {
        [(Section.yours, "About you"), (.bot, "This bot"), (.dreams, "Dreams")]
            + (view?.projectMemory != nil ? [(.harness, host.backendName(bot?.backend ?? "claude"))] : [])
    }

    @ViewBuilder private func layer(_ memory: MemoryStore, view: MemoryView) -> some View {
        let shared = section == .yours
        let layer = shared ? view.yours : view.bot
        if shared, let bot {
            MemoryPersonSwitch(bot: bot)
            Toggle(isOn: Binding(get: { bot.sharedMemory ?? view.shared }, set: { host.setSharedMemory(bot, $0) })) {
                Text(L10n.tr("Use what your bots share"))
            }
                .toggleStyle(.codync)
        }
        // The harness's own memory: a switch where Codync can turn it off, "Shared" where every bot on it shares it.
        if !shared, let bot, bot.harnessMemory != nil || bot.harnessMemoryShared == true {
            let name = host.backendName(bot.backend)
            let own = L10n.tr("{name}'s own memory").replacingOccurrences(of: "{name}", with: name)
            HStack(spacing: 4) {
                Text(own).lineLimit(1).layoutPriority(1)
                IconButton(L10n.tr("About {name}'s own memory").replacingOccurrences(of: "{name}", with: name), systemImage: "info.circle") {
                    withAnimation(Motion.layout) { sheet = .info(.harness) }
                }
                if let on = bot.harnessMemory {
                    // Codync's memory is on whenever the harness's is off, so turning this on always leaves both on: ask first.
                    Toggle(isOn: Binding(get: { on }, set: { next in
                        if next { withAnimation(Motion.layout) { bothOn = .harness } } else { host.setHarnessMemory(bot, false) }
                    })) { EmptyView() }
                        .toggleStyle(.codync)
                        .accessibilityLabel(own)
                } else {
                    Spacer(minLength: 8)
                    Text(L10n.tr("Shared")).foregroundStyle(Palette.secondary).lineLimit(1)
                }
            }
        }
        if !shared, let bot { CodyncMemorySwitch(bot: bot) { withAnimation(Motion.layout) { bothOn = .codync } } }
        HStack(alignment: .top, spacing: 4) {
            Text(L10n.tr(shared
                         ? "Your name, time zone, people and lasting preferences, shared by your bots. {used} of {cap} in use. Edit it here or tell the bot."
                         : "What this bot learned about the work. {used} of {cap} in use. Edit it here or tell the bot.")
                .replacingOccurrences(of: "{used}", with: "\(layer.used)")
                .replacingOccurrences(of: "{cap}", with: "\(layer.cap)"))
                .font(.footnote).foregroundStyle(Palette.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
            if host.editsMemory { MemoryMoreMenu { MemoryMenus.layer(shared: shared, open: show) } }
        }
        if layer.entries.isEmpty {
            empty("brain", shared ? "Nothing shared yet." : "Nothing yet. What this bot learns about the work shows up here.")
        }
        let notes = ((shared ? view.files?.yours : view.files?.bot)?.files ?? []).filter { !$0.deleted }.map(\.name)
        ForEach(layer.entries) { entry in
            let menu: () -> [MenuItem] = {
                MemoryMenus.fact(entry, shared: shared, notes: notes, memory: memory, open: show) {
                    withAnimation(Motion.layout) { forgetting = (entry.text, shared) }
                }
            }
            HStack(alignment: .top, spacing: 4) {
                fact(entry)
                if host.editsMemory { MemoryMoreMenu(items: menu) }
            }
            .contextActions { host.editsMemory ? menu() : [] }
        }
        if let files = view.files { MemoryFilesList(memory: memory, files: files, shared: shared) }
    }

    private func show(_ next: MemorySheet) {
        withAnimation(Motion.layout) { sheet = next }
    }

    /// One fact, who wrote it and when; a tap shows all its lines.
    private func fact(_ entry: MemoryEntry) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                if entry.pinned { Image(systemName: "pin.fill").font(.caption2).foregroundStyle(Palette.secondary) }
                Text(entry.text).foregroundStyle(entry.archived ? Palette.tertiary : Palette.text).lineLimit(lines(.entry(entry.id)))
            }
            Text("\(author(entry)) · \(Date(milliseconds: entry.updatedAt).formatted(.relative(presentation: .named)))\(entry.archived ? L10n.tr(" · archived") : "")")
                .font(.caption).foregroundStyle(Palette.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .onTapGesture { unfold(.entry(entry.id)) }
        .padding(.vertical, 6)
    }

    /// What dreaming did.
    @ViewBuilder private func dreams(_ runs: [DreamRun], failure: DreamFailure?) -> some View {
        HStack(alignment: .top, spacing: 8) {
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
            VStack(alignment: .leading, spacing: 4) {
                Text("\(Date(milliseconds: run.at).formatted(.relative(presentation: .named)))\(run.undone ? L10n.tr(" · undone") : "")")
                    .fontWeight(.semibold)
                let limit = lines(.dream(run.id))
                ForEach(run.added, id: \.id) { Text(L10n.tr("+ \($0.text)")).foregroundStyle(Palette.added).lineLimit(limit) }
                ForEach(run.archived, id: \.id) { Text(L10n.tr("− \($0.text)")).foregroundStyle(Palette.removed).lineLimit(limit) }
                ForEach(run.files ?? [], id: \.version) { Label("Added to \($0.name)", systemImage: "doc.text").foregroundStyle(Palette.secondary) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { unfold(.dream(run.id)) }
            .padding(.vertical, 6)
        }
    }

    /// Dreaming keeps failing: since when, how often, and the error, until a run goes through.
    private func dreamFailure(_ failure: DreamFailure) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label("\(L10n.tr("Dreaming failed")) · \(Date(milliseconds: failure.at).formatted(.relative(presentation: .named)))",
                  systemImage: "exclamationmark.triangle")
                .fontWeight(.semibold).foregroundStyle(Palette.attention)
            Text(L10n.tr("Tried {count} times in a row. It tries again later; until then nothing new is remembered.")
                .replacingOccurrences(of: "{count}", with: "\(failure.failures)"))
                .font(.footnote).foregroundStyle(Palette.secondary)
            Text(failure.error).font(.caption).foregroundStyle(Palette.tertiary).textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 6)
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
        VStack(spacing: 8) {
            Image(systemName: icon).font(.title3).foregroundStyle(Palette.tertiary)
            Text(L10n.tr(text)).multilineTextAlignment(.center).foregroundStyle(Palette.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 18)
    }

    private func author(_ entry: MemoryEntry) -> String {
        switch entry.author {
        case "user": L10n.tr("You wrote it")
        case "bot": L10n.fill(L10n.tr("{name} remembered it"), ["name": host.bots[entry.authorBot ?? ""]?.name ?? L10n.tr("A bot")])
        case "dream": L10n.tr("Dreaming")
        default: L10n.tr("Moved from the old memory")
        }
    }
}

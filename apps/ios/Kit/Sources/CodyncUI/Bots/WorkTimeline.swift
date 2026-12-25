import CodyncKit
import SwiftUI

/// What a bot does, on its details: Threads (a card of the ones that run now in its seats and the seats not in use,
/// then one of the ones outside the limit, each with an ⓘ that says so: the threads that take no seat and its group
/// group chats) and the event box (what waits for one) above `between` (what it does later and keeps running), Recent below. A row opens its task's thread
/// (`openThread`), one that needs the user too (its card shows there), else its card in the chat; a group chat's opens
/// its group's chat; a waiting task's opens what it was given (`TaskWordsSheet`).
struct WorkTimeline<Between: View>: View {
    let bot: Bot
    /// Shows the bot's chat at the card a task waits on; nil where the details aren't over that chat.
    let openCard: ((WorkTask) -> Void)?
    /// Shows the thread that has or had a task.
    let openThread: (WorkTask) -> Void
    /// Shows the bot's settings, where slowing down near the usage limit is turned off.
    let openSettings: () -> Void
    @ViewBuilder let between: Between
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dismissModal) private var dismiss
    /// What Stop or Cut in asks about.
    @State private var question: WorkQuestion?
    /// The waiting task whose brief and later words show.
    @State private var reading: TaskWordsTarget?

    var body: some View {
        let work = WorkSections(bot.work)
        VStack(alignment: .leading, spacing: Space.s32) {
            if work.showsThreads(maxThreads: bot.maxThreads, replying: !bot.groupChats.isEmpty) {
                let free = work.free(maxThreads: bot.maxThreads)
                let seats = !work.seated.isEmpty || free > 0
                // Two cards under the one heading: the seats, then what runs beside them, dashed (each card only with
                // rows; with no seats to list, the heading's own card is the dashed one).
                VStack(alignment: .leading, spacing: Space.s10) {
                    CardSection("Threads", style: seats ? nil : .dashed) {
                        if seats {
                            rows(work.seated, in: work)
                            ForEach(0..<free, id: \.self) { _ in FreeRow() }
                        } else {
                            outsideRows(work)
                        }
                    } accessory: {
                        count(work.threadsCount(maxThreads: bot.maxThreads))
                    }
                    if seats, !work.outside.isEmpty || !bot.groupChats.isEmpty {
                        CardSection(style: .dashed) { outsideRows(work) }.transition(.opacity)
                    }
                }
                .transition(.opacity)
            }
            if !work.waiting.isEmpty {
                CardSection("Event box") { rows(work.waiting, in: work, as: .numbered) } accessory: { count("\(work.waiting.count)") }
                    .transition(.opacity)
            }
            between
            if !work.recent.isEmpty {
                CardSection("Recent") { rows(work.recent, in: work) }.transition(.opacity)
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: bot.work.map(\.id))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: bot.work.map(\.status))
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: bot.groupChats.map(\.group))
        .workQuestion($question)
        .codyncSheet(item: $reading) { TaskWordsSheet(botId: bot.id, task: $0.task) }
    }

    /// The rows outside the limit: the threads that take no seat, then the group chats.
    @ViewBuilder private func outsideRows(_ work: WorkSections) -> some View {
        rows(work.outside, in: work, as: .outside)
        ForEach(bot.groupChats) { reply in GroupChatRow(reply: reply) { openGroup(reply) } }
    }

    private func rows(_ tasks: [WorkTask], in work: WorkSections, as list: WorkRowList = .plain) -> some View {
        ForEach(Array(tasks.enumerated()), id: \.element.id) { index, task in
            WorkRow(task: task, number: list == .numbered ? index + 1 : nil, outside: list == .outside, subtitle: (task.status == .needsYou ? task.card?.ask : nil) ?? task.line(),
                    actions: work.actions(for: task, maxThreads: bot.maxThreads, slowNearLimit: bot.slowNearLimit),
                    open: opener(task, counted: list == .outside)) { model.run($0, on: task, of: bot, ask: { question = $0 }, settings: openSettings) }
        }
    }

    /// A heading's count: how many run of the most allowed, how many wait.
    private func count(_ text: String) -> some View {
        Text(verbatim: text).font(.footnote.monospacedDigit()).foregroundStyle(Palette.tertiary).padding(.trailing, Space.s2)
    }

    /// `counted`: a row outside the seats, whose opening is counted.
    private func opener(_ task: WorkTask, counted: Bool) -> (() -> Void)? {
        guard let open = opener(task) else { return nil }
        return counted ? { Self.track(.thread); open() } : open
    }

    private func opener(_ task: WorkTask) -> (() -> Void)? {
        // A row with a thread opens it, one that needs the user too (the thread shows the card it waits on; a usage
        // limit's resend has none in the chat); one that needs the user without a thread, the chat at its card.
        if task.thread != nil {
            return {
                if task.status == .needsYou { Analytics.shared.capture(.needsYouOpened(.thread)) }
                openThread(task)
            }
        }
        if task.status == .needsYou, let openCard { return { openCard(task) } }
        // Nothing worked on it yet: what it was given.
        if task.status == .waiting { return { reading = TaskWordsTarget(task: task) } }
        return nil
    }

    /// The group's chat, where the group chat's words and cards are: the details close and the chat opens as the
    /// bot list opens any bot (`BotStore.selection`).
    private func openGroup(_ reply: GroupChat) {
        Self.track(.reply)
        dismiss()
        model.selection = reply.group
    }

    private static func track(_ kind: AnalyticsEvent.OutsideThread) {
        Analytics.shared.capture(.outsideThreadOpened(kind))
    }
}

/// How a card lists its tasks: `numbered` with each row's turn in the mark's place (the event box); `outside` for the
/// threads that take no seat, each with its ⓘ, whose opening is counted (`outside_thread_opened`).
private enum WorkRowList {
    case plain, numbered, outside
}

/// The ⓘ at the end of a row outside the limit: what that means, in a dialog.
private struct OutsideLimitInfo: View {
    @State private var explaining = false

    var body: some View {
        IconButton("Outside the thread limit", systemImage: "info.circle") { explaining = true }
            // Its target in a row of the card's height.
            .padding(.vertical, -Space.s6)
            .notice("Outside the limit", isPresented: $explaining,
                          message: L10n.tr("It doesn't take one of the bot's seats under Threads at once: it runs beside the threads that do."))
    }
}

/// A group chat at work: the group's name and what it does, its time, its ⓘ (it is outside the limit); it opens
/// the group's chat.
private struct GroupChatRow: View {
    let reply: GroupChat
    let open: () -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        WordsRow(spacing: Space.s8) {
            Button(action: open) { line }.buttonStyle(.plain)
        } beside: {
            // The glyph near the card's edge.
            OutsideLimitInfo().padding(.trailing, -Space.s8)
        }
    }

    private var line: some View {
        HStack(spacing: Space.s10) {
            WorkMark(status: reply.status.mark)
            WordsRow(spacing: Space.s10) {
                HStack(spacing: Space.s6) {
                    Image(systemName: "bubble.left.and.bubble.right").font(.footnote).foregroundStyle(Palette.secondary)
                        .accessibilityLabel(L10n.tr(model.bots[reply.group]?.isConversation == true ? "Conversation" : "Group chat"))
                    Text(model.bots[reply.group]?.name ?? L10n.tr("Group chat")).foregroundStyle(Palette.text).lineLimit(1)
                }
                Text(reply.line()).font(.footnote).foregroundStyle(Palette.secondary).lineLimit(2)
            } beside: {
                if let started = reply.startedAt {
                    Text(Date(milliseconds: started), style: .timer).font(.footnote.monospacedDigit()).foregroundStyle(Palette.tertiary)
                }
            }
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// One task: its mark, title, what goes on and where its thread works, its time, and the action that matters most; the
/// rest is in its touch-and-hold menu.
private struct WorkRow: View {
    let task: WorkTask
    /// Its place in the event box, shown where the mark is.
    var number: Int?
    /// It takes no seat: its ⓘ says so.
    var outside = false
    let subtitle: String
    let actions: [WorkAction]
    let open: (() -> Void)?
    let run: (WorkAction) -> Void
    @Environment(BotStore.self) private var model

    var body: some View {
        let offline = model.isOffline
        WordsRow(spacing: Space.s8) {
            if let open { Button(action: open) { line }.buttonStyle(.plain) } else { line }
        } beside: {
            // The glyph near the card's edge, unless an action is there.
            if outside { OutsideLimitInfo().padding(.trailing, actions.isEmpty ? -Space.s8 : 0) }
            if let primary = actions.first { button(primary).disabled(offline) }
        }
        .contextActions {
            actions.map { action in
                MenuItem(action.title, icon: action.symbol, destructive: action.destructive, enabled: !offline) { run(action) }
            }
        }
    }

    private var line: some View {
        HStack(spacing: Space.s10) {
            if let number {
                Text(verbatim: "\(number)").font(.footnote.monospacedDigit()).foregroundStyle(Palette.tertiary).frame(width: 16)
            } else {
                WorkMark(status: task.status)
            }
            WordsRow(spacing: Space.s10) {
                HStack(spacing: Space.s6) {
                    source
                    Text(task.title).foregroundStyle(Palette.text).lineLimit(1)
                }
                Text(subtitle)
                    .font(.footnote)
                    .foregroundStyle(task.status == .failed || task.status == .stopped ? Palette.danger : Palette.secondary)
                    .lineLimit(2)
                if let place = task.whereLine(home: model.hello?.home ?? "") { WhereLabel(place: place) }
            } beside: {
                WorkElapsed(task: task)
                if open != nil, task.status.hasEnded {
                    Image(systemName: "chevron.right").font(.caption2).foregroundStyle(Palette.tertiary)
                }
            }
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    /// Where the task came from, before its title: a routine's symbol, or the avatar of the bot that asked. Nothing
    /// for the bot's own, or for a bot that isn't on this computer.
    @ViewBuilder private var source: some View {
        switch task.source?.kind {
        case .routine:
            Image(systemName: "clock.arrow.circlepath").font(.footnote).foregroundStyle(Palette.secondary)
                .accessibilityLabel(L10n.tr("Routine"))
        case .request:
            if let asking = task.source?.id.flatMap({ model.bots[$0] }) {
                BotAvatar(bot: asking, members: model.members(of: asking), size: 16, animated: false)
                    .accessibilityLabel(asking.name)
            }
        case nil: EmptyView()
        }
    }

    /// Icon-only, but Cut in: no icon says it.
    @ViewBuilder private func button(_ action: WorkAction) -> some View {
        if action == .cutIn {
            Button { run(action) } label: {
                Text(L10n.tr(action.title)).font(.footnote.weight(.medium)).foregroundStyle(Palette.text).outlinedPill()
            }
            .buttonStyle(PressScale())
        } else {
            IconButton(action.title, systemImage: action.symbol) { run(action) }
                // Its target in a row of the card's height, the glyph near the card's edge.
                .padding(.vertical, -Space.s6)
                .padding(.trailing, -Space.s8)
        }
    }
}

/// A thread not in use: the ceiling, visible.
private struct FreeRow: View {
    var body: some View {
        HStack(spacing: Space.s10) {
            WorkMark(status: .waiting).accessibilityHidden(true)
            Text(L10n.tr("Free")).foregroundStyle(Palette.tertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A task's status as a mark: attention, the thinking orb, a faint ring (waiting), a ring (done), the danger mark.
struct WorkMark: View {
    let status: WorkTask.Status

    var body: some View {
        Group {
            switch status {
            case .needsYou: ThinkingOrb(state: .listening, size: 14, color: Palette.warning)
            case .working: ThinkingOrb(size: 13, color: Palette.secondary)
            case .waiting: Circle().strokeBorder(Palette.tertiary, lineWidth: 1.5).frame(width: 10, height: 10)
            case .done: Circle().strokeBorder(Palette.secondary, lineWidth: 1.5).frame(width: 10, height: 10)
            case .failed, .stopped: NotificationDotView(.failed, label: status.word)
            }
        }
        .frame(width: 16, height: 16)
        .accessibilityLabel(L10n.tr(status.word))
    }
}

/// Where a task's thread works, one quiet line: the folder symbol and the folder, or the branch symbol and the
/// branch of its own worktree. A long one keeps both ends.
struct WhereLabel: View {
    let place: WhereLine

    var body: some View {
        Label(place.text, systemImage: place.kind.symbol)
            .font(.footnote)
            .foregroundStyle(Palette.tertiary)
            .lineLimit(1)
            .truncationMode(.middle)
    }
}

/// How long a thread has had a task: counting while it works, fixed once it ended.
struct WorkElapsed: View {
    let task: WorkTask

    var body: some View {
        Group {
            if let taken = task.timeTaken {
                Text(taken.formatted(.time(pattern: .minuteSecond)))
            } else if task.status.isLive, let started = task.startedAt {
                Text(Date(milliseconds: started), style: .timer)
            }
        }
        .font(.footnote.monospacedDigit())
        .foregroundStyle(Palette.tertiary)
    }
}

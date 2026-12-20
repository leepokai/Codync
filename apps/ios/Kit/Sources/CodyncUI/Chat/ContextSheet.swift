import CodyncKit
import SwiftUI

/// VoiceOver and Maestro read the occupancy button by this label: "Context" alone, or with the percent.
func occupancyLabel(_ percent: Int?) -> String {
    guard let percent else { return L10n.tr("Context") }
    return "\(L10n.tr("Context")) \(L10n.fill(L10n.tr("{percent}%"), ["percent": String(percent)]))"
}

/// What this session is carrying, without a model turn: occupancy, last turn's cache, and the
/// folds the host builds from facts it owns. Never a reconstruction of the assembled request.
struct ContextSheet: View {
    let botId: String
    var threadId: String?
    @Environment(BotStore.self) private var model
    @State private var insight: SessionContext?
    @State private var failed = false

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Context") { EmptyView() }
            CardForm {
                if let insight {
                    occupancy(insight)
                    cache(insight)
                    extras(insight)
                    if insight.rebasePending {
                        CardSection("Instructions") {
                            Text(L10n.tr("Codync's instructions have changed and wait for a rebase"))
                                .font(.footnote)
                                .foregroundStyle(Palette.secondary)
                        }
                    }
                    if !insight.series.isEmpty { series(insight.series) }
                    if !insight.events.isEmpty { events(insight.events) }
                    if !insight.files.isEmpty { files(insight.files) }
                    if !insight.commands.isEmpty { commands(insight.commands) }
                    if threadId == nil, insight.family.count > 1 { family(insight.family) }
                } else if failed {
                    Text(L10n.tr("Couldn't load context")).foregroundStyle(Palette.secondary)
                } else {
                    Spinner()
                }
            }
        }
        .background(Palette.background)
        .presentationDetents([.medium, .large])
        .tracked(.screenViewed(.context))
        .task { await load() }
    }

    private func load() async {
        guard let client = model.client else {
            failed = true
            return
        }
        do {
            insight = try await client.sessionContext(botId: botId, threadId: threadId)
        } catch {
            failed = true
        }
    }

    @ViewBuilder private func occupancy(_ insight: SessionContext) -> some View {
        if let context = insight.occupancy {
            CardSection("Context") {
                HStack {
                    Text(L10n.fill(L10n.tr("{percent}% full"), ["percent": String(context.percent)]))
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(Palette.text)
                    Spacer()
                    Text(context.line()).font(.footnote.monospacedDigit()).foregroundStyle(Palette.secondary)
                }
                .accessibilityIdentifier("chat-usage-context")
            }
        }
    }

    @ViewBuilder private func cache(_ insight: SessionContext) -> some View {
        CardSection("Cache") {
            VStack(alignment: .leading, spacing: 6) {
                Text(L10n.tr(insight.lastTurn?.cacheLine ?? "No cache reading"))
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(Palette.text)
                if let rate = insight.sessionHitRate ?? insight.lastTurn?.hitRate {
                    Text(L10n.fill(L10n.tr("{percent}% cache hit"), ["percent": String(Int((rate * 100).rounded()))]))
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(Palette.secondary)
                }
            }
            .accessibilityIdentifier("chat-usage-cache")
        }
    }

    @ViewBuilder private func extras(_ insight: SessionContext) -> some View {
        if insight.ttl != nil || (insight.compactions ?? 0) > 0 || insight.snapshotBytes != nil {
            CardSection("Session") {
                VStack(alignment: .leading, spacing: 6) {
                    if let ttl = insight.ttl, let warm = ttl.warmFor {
                        Text(L10n.fill(L10n.tr("Cache warm for {minutes} min"), ["minutes": String(warm)]))
                            .font(.footnote)
                            .foregroundStyle(Palette.secondary)
                    }
                    if let n = insight.compactions, n > 0 {
                        Text(L10n.fill(L10n.tr("Compacted {count} times"), ["count": String(n)]))
                            .font(.footnote)
                            .foregroundStyle(Palette.secondary)
                    }
                    if let bytes = insight.snapshotBytes {
                        Text(L10n.fill(L10n.tr("Codync's instructions: {bytes} bytes"), ["bytes": String(bytes)]))
                            .font(.footnote)
                            .foregroundStyle(Palette.secondary)
                    }
                }
            }
        }
    }

    private func series(_ points: [OccupancyPoint]) -> some View {
        CardSection("This session") {
            Text(points.map { point in
                "\(WorkTask.Context(used: point.used, size: point.size).percent)%"
            }.joined(separator: " · "))
            .font(.footnote.monospacedDigit())
            .foregroundStyle(Palette.secondary)
        }
    }

    private func events(_ events: [ContextEvent]) -> some View {
        CardSection("Window") {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(events) { event in
                    Text(event.kind).font(.footnote).foregroundStyle(Palette.text)
                }
            }
        }
    }

    private func files(_ files: [FileActivity]) -> some View {
        CardSection("Files") {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(files) { file in
                    HStack {
                        Text(file.path).font(.footnote).foregroundStyle(Palette.text).lineLimit(1)
                        Spacer()
                        Text("+\(file.added) −\(file.removed)").font(.caption.monospacedDigit()).foregroundStyle(Palette.secondary)
                    }
                }
            }
        }
    }

    private func commands(_ commands: [CommandExecution]) -> some View {
        CardSection("Commands") {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(commands) { command in
                    Text(command.command ?? command.title ?? L10n.tr("Command"))
                        .font(.footnote)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                }
            }
        }
    }

    private func family(_ rows: [FamilyRow]) -> some View {
        CardSection("Family") {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(rows) { row in
                    HStack {
                        Text(row.name ?? row.id).font(.footnote).foregroundStyle(Palette.text)
                        Spacer()
                        if let context = row.context {
                            Text(L10n.fill(L10n.tr("{percent}% full"), ["percent": String(context.percent)]))
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(Palette.secondary)
                        }
                    }
                }
            }
        }
    }
}

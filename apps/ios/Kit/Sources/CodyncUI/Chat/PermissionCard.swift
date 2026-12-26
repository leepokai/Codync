import CodyncKit
import SwiftUI

/// Approval card in the choice card's form: what the agent wants, where it runs, and the answers as the choice card's
/// numbered rows, in one tone. Once settled it folds to one line (`RequestLine`), which opens to where it ran and what
/// it asked with: no card, there is nothing left to answer.
struct PermissionCard: View {
    let entry: Entry
    let hostName: String
    /// The option whose answer is on its way to the computer, if any.
    var answering: String?
    let respond: (String?) -> Void
    /// In a run of requests that ended alike its line leaves the ending to the run's.
    var showsEnding = true
    @State private var open = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var d: EntryData { entry.data }
    private var pending: Bool { d.status == "pending" }

    private var headline: String {
        switch d.toolKind {
        case "execute": "Wants to run a command"
        case "edit", "delete", "move": "Wants to change files"
        case "fetch": "Wants to access the web"
        case "read", "search": "Wants to read files"
        default: "Wants to use a tool"
        }
    }

    var body: some View {
        // Settled, there is nothing to answer: no card, one line that opens to where it ran and what it asked with.
        if !pending {
            let n = Request.words(d)
            VStack(alignment: .leading, spacing: 0) {
                RequestLine(icon: Request.icon(kind: d.toolKind, title: d.title), data: d, name: n.name, source: n.source, literal: n.literal,
                            ending: showsEnding ? Request.outcome(d) : nil, expanded: open) {
                    withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { open.toggle() }
                }
                if open {
                    VStack(alignment: .leading, spacing: Space.s6) {
                        Text(whereText).font(.caption).foregroundStyle(Palette.tertiary)
                        if let command = d.command, !command.isEmpty { CodeBox(text: command) }
                        if let params = d.toolParams { ToolParams(params: params) }
                        if let detail = Request.detail(d) { CodeBox(text: detail) }
                        ForEach(d.diffs ?? [], id: \.self) { DiffView(diff: $0) }
                    }
                    .padding(.leading, Space.s24)
                    .padding(.bottom, Space.s6)
                }
            }
            .padding(.trailing, Space.s40)
        } else if d.isGrantRequest {
            GrantRequestCard(data: d, answering: answering, respond: respond)
        } else {
            card
        }
    }

    private var headlineText: String {
        guard let network = d.network else { return L10n.tr(headline) }
        return L10n.fill(L10n.tr("{name} wants to connect to {host}"), ["name": network.bot, "host": network.host])
    }

    private var whereText: String {
        if d.network != nil { return "\(hostName) · \(L10n.tr("Not on its allowlist"))" }
        return L10n.fill(L10n.tr("Runs on {name}{path}"), ["name": hostName, "path": d.cwd.map { " · \(($0 as NSString).lastPathComponent)" } ?? ""])
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: Space.s10) {
            // The choice card's form: the question, where it runs, then the whole request, nothing behind a tap: it is
            // what the answer is about.
            VStack(alignment: .leading, spacing: Space.s4) {
                Text(headlineText).font(.headline).foregroundStyle(Palette.text)
                Text(whereText).font(.caption).foregroundStyle(Palette.tertiary)
            }
            // A connection's headline says it all: it waits for the answer.
            if d.network == nil { request }
            WorkThreadLine(data: d)
            buttons
        }
        .askingCard()
    }

    private var request: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            if let title = ToolLabels.title(d) {
                // A labeled tool: its mark and sentence.
                HStack(spacing: Space.s8) {
                    ToolMark(data: d, fallback: "terminal", size: 14).frame(width: 18)
                    Text(title).font(.body).foregroundStyle(Palette.text)
                    if let computer = d.remoteComputer {
                        Text(verbatim: computer).font(.body).foregroundStyle(Palette.tertiary).lineLimit(1)
                    }
                }
            } else if let title = Request.ownTitle(d) {
                Text(title).font(.subheadline).foregroundStyle(Palette.secondary)
            }
            if let command = d.command, !command.isEmpty { CodeBox(text: command) }
            ForEach(d.diffs ?? [], id: \.self) { DiffView(diff: $0) }
            if let params = d.toolParams { ToolParams(params: params) }
            if let detail = Request.detail(d) { CodeBox(text: detail) }
            if let note = d.note {
                Text(L10n.tr(note)).font(.subheadline).foregroundStyle(Palette.text).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// Allow once, Allow for this conversation, Always allow, then Deny.
    private var ordered: [PermissionOption] {
        let rank = ["allow_once": 0, "allow_conversation": 1, "allow_always": 2, "reject_once": 3, "reject_always": 4]
        return (d.options ?? []).sorted { (rank[$0.kind] ?? 9) < (rank[$1.kind] ?? 9) }
    }

    private var buttons: some View {
        let options = ordered
        return VStack(spacing: Space.s2) {
            ForEach(Array(options.enumerated()), id: \.element.id) { i, o in
                Button { respond(o.optionId) } label: {
                    HStack(spacing: Space.s10) {
                        RowNumber {
                            if answering == o.optionId { Spinner(size: 12) } else { Text(verbatim: "\(i + 1)") }
                        }
                        Text(Request.optionLabel(o)).font(.body).foregroundStyle(Palette.text)
                        Spacer(minLength: 0)
                    }
                    .decisionRow()
                }
                .buttonStyle(RowStyle())
                .disabled(answering != nil)
                .opacity(answering == nil || answering == o.optionId ? 1 : 0.4)
            }
        }
        .padding(.horizontal, -Space.s8)
    }
}

/// Text in a well as tall as it needs, up to a limit past which it scrolls and says so: whatever it holds can be read.
struct WholeBox<Content: View>: View {
    var fill = Palette.codeBackground
    @ViewBuilder let content: Content

    var body: some View {
        WholeBoxLayout {
            ScrollView(.vertical) {
                content
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.s10)
                    .padding(.vertical, Space.s8)
            }
            .scrollBounceBehavior(.basedOnSize)
            Text(L10n.tr("Scroll to see all of it"))
                .font(.caption)
                .foregroundStyle(Palette.tertiary)
                .padding(.horizontal, Space.s10)
                .padding(.vertical, Space.s6)
                // VoiceOver reads the text itself whole.
                .accessibilityHidden(true)
        }
        .background(fill)
        .clipShape(RoundedRectangle(cornerRadius: Radius.s, style: .continuous))
    }
}

/// A scroll view as tall as what it holds, up to the limit, then with a note under it. Settled in the layout itself: a
/// row that grew once it was drawn would move the list, and a scroll view given room takes it from the text beside it.
struct WholeBoxLayout: Layout {
    /// The desktop's and Android's too.
    static let limit: CGFloat = 320

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let room = ProposedViewSize(width: proposal.width, height: nil)
        let whole = subviews[0].sizeThatFits(room)
        let note = whole.height > Self.limit ? subviews[1].sizeThatFits(room).height : 0
        return CGSize(width: proposal.width ?? whole.width, height: min(whole.height, Self.limit) + note)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let room = ProposedViewSize(width: bounds.width, height: nil)
        let shown = min(subviews[0].sizeThatFits(room).height, Self.limit)
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: shown))
        // When all of it shows, the note lies past the box's edge, clipped.
        subviews[1].place(at: CGPoint(x: bounds.minX, y: bounds.minY + shown), proposal: room)
    }
}

/// A command, or what a call returned: wrapped, never cut.
struct CodeBox: View {
    let text: String

    var body: some View {
        WholeBox {
            Text(text)
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
        }
    }
}

struct DiffView: View {
    let diff: FileDiff

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            HStack(alignment: .firstTextBaseline, spacing: Space.s6) {
                Image(systemName: diff.isNew ? "doc.badge.plus" : "doc.text")
                WordsRow(spacing: Space.s6) {
                    Text(diff.path)
                } beside: {
                    Text(L10n.tr("+\(diff.added)")).foregroundStyle(Palette.added)
                    Text(L10n.tr("−\(diff.removed)")).foregroundStyle(Palette.removed)
                }
            }
            .font(.caption.monospaced())
            .foregroundStyle(Palette.secondary)
            WholeBox {
                Text(Self.colored(diff.patch))
                    .font(.system(.caption2, design: .monospaced))
            }
        }
    }

    /// The change as one text, each line in its color: thousands of lines stay one view.
    static func colored(_ patch: String) -> AttributedString {
        var out = AttributedString()
        for line in patch.trimmingCharacters(in: .newlines).split(separator: "\n", omittingEmptySubsequences: false) {
            var piece = AttributedString((out.characters.isEmpty ? "" : "\n") + line)
            piece.foregroundColor = line.hasPrefix("+") ? Palette.added : line.hasPrefix("-") ? Palette.removed : Palette.secondary
            out += piece
        }
        return out
    }
}

/// Under what came to the chat from elsewhere: "Work · <title>" for what a thread put there (a card, a file, a voice
/// note, an artifact), "Conversation · <name>" for a choice card from a conversation; nothing for the chat's own.
struct WorkThreadLine: View {
    let data: EntryData
    /// In a thread's own chat the line says nothing new.
    @Environment(\.workThread) private var open

    var body: some View {
        if open == nil, let thread = data.thread, !thread.title.isEmpty {
            line(L10n.tr("Work") + " · " + thread.title, systemImage: "clock")
        } else if let name = data.page?.name {
            line(L10n.tr("Conversation") + " · " + name, systemImage: "bubble.left.and.bubble.right")
        }
    }

    private func line(_ text: String, systemImage: String) -> some View {
        Label(text, systemImage: systemImage)
            .font(.caption)
            .foregroundStyle(Palette.tertiary)
            .lineLimit(1)
    }
}

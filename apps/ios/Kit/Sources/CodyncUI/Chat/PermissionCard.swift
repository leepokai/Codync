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
    @State private var expanded = false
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
                        if let params = d.toolParams {
                            ToolParams(params: params)
                        } else if let detail = Request.detail(d.detail) {
                            CodeBox(text: String(detail.prefix(2000)))
                        }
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
            // The choice card's form: the question, where it runs with Details, the request in a well.
            VStack(alignment: .leading, spacing: Space.s4) {
                Text(headlineText).font(.headline).foregroundStyle(Palette.text)
                HStack(spacing: Space.s8) {
                    Text(whereText)
                        .font(.caption)
                        .foregroundStyle(Palette.tertiary)
                        .lineLimit(1)
                    Spacer(minLength: Space.s8)
                    if hasDetail {
                        Button {
                            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { expanded.toggle() }
                        } label: {
                            HStack(spacing: Space.s4) {
                                Text(L10n.tr("Details")).font(.caption.weight(.medium))
                                Image(systemName: "chevron.right").font(.caption2.weight(.semibold))
                                    .rotationEffect(.degrees(expanded ? 90 : 0))
                            }
                            .foregroundStyle(Palette.secondary)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityValue(expanded ? "Expanded" : "Collapsed")
                    }
                }
                if d.network != nil {
                    // The headline says it all: the connection waits for the answer.
                } else if let title = ToolLabels.title(d) {
                    // A labeled tool: its mark and sentence, then its arguments in the well.
                    HStack(spacing: Space.s8) {
                        ToolMark(data: d, fallback: "terminal", size: 14).frame(width: 18)
                        Text(title).font(.body).foregroundStyle(Palette.text).lineLimit(2)
                        if let computer = d.remoteComputer {
                            Text(verbatim: computer).font(.body).foregroundStyle(Palette.tertiary).lineLimit(1)
                        }
                    }
                    .padding(.top, Space.s4)
                    if let params = d.toolParams { ToolParams(params: expanded ? params : Array(params.prefix(4))).padding(.top, Space.s4) }
                } else {
                    Text(d.title ?? "")
                        .font(.subheadline.monospaced())
                        .foregroundStyle(Palette.secondary)
                        .lineLimit(expanded ? nil : 3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, Space.s10)
                        .padding(.vertical, Space.s8)
                        .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.s, style: .continuous))
                        .padding(.top, Space.s4)
                }
            }
            WorkThreadLine(data: d)

            if hasDetail && expanded {
                VStack(alignment: .leading, spacing: Space.s8) {
                    if let command = d.command, !command.isEmpty {
                        CodeBox(text: command)
                    }
                    if !showsParams, let detail = Request.detail(d.detail) {
                        CodeBox(text: String(detail.prefix(2000)))
                    }
                    ForEach(d.diffs ?? [], id: \.self) { DiffView(diff: $0) }
                }
            }

            buttons
        }
        .padding(Space.s16)
        .frame(maxWidth: 420, alignment: .leading)
        .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
        .padding(.trailing, Space.s40)
    }

    /// The card draws a labeled tool's arguments in place of the request's raw detail.
    private var showsParams: Bool { ToolLabels.title(d) != nil && d.toolParams != nil }

    private var hasDetail: Bool {
        d.network == nil && (!(d.command ?? "").isEmpty || (!showsParams && Request.detail(d.detail) != nil) || !(d.diffs ?? []).isEmpty
            || (showsParams && (d.toolParams?.count ?? 0) > 4))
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

struct CodeBox: View {
    let text: String

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            Text(text)
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(Palette.text)
                .textSelection(.enabled)
                .padding(Space.s8)
        }
        .frame(maxHeight: 240)
        .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: Radius.s))
    }
}

struct DiffView: View {
    let diff: FileDiff

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            HStack(spacing: Space.s6) {
                Image(systemName: diff.isNew ? "doc.badge.plus" : "doc.text")
                Text((diff.path as NSString).lastPathComponent).lineLimit(1)
                Spacer()
                Text(L10n.tr("+\(diff.added)")).foregroundStyle(Palette.added)
                Text(L10n.tr("−\(diff.removed)")).foregroundStyle(Palette.removed)
            }
            .font(.caption.monospaced())
            .foregroundStyle(Palette.secondary)
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(diff.patch.split(separator: "\n", omittingEmptySubsequences: false).prefix(80).enumerated()), id: \.offset) { _, line in
                        Text(line.isEmpty ? " " : String(line))
                            .foregroundStyle(line.hasPrefix("+") ? Palette.added : line.hasPrefix("-") ? Palette.removed : Palette.secondary)
                    }
                }
                .font(.system(.caption2, design: .monospaced))
                .padding(Space.s8)
            }
            .frame(maxHeight: 260)
            .background(Palette.codeBackground, in: RoundedRectangle(cornerRadius: Radius.s))
        }
    }
}

/// "Work · <title>" under what a thread put in the chat (a card, a file, a voice note, an
/// artifact); nothing for the chat's own.
struct WorkThreadLine: View {
    let data: EntryData
    /// In a thread's own chat the line says nothing new.
    @Environment(\.workThread) private var open

    var body: some View {
        if open == nil, let thread = data.thread, !thread.title.isEmpty {
            Label(L10n.tr("Work") + " · " + thread.title, systemImage: "clock")
                .font(.caption)
                .foregroundStyle(Palette.tertiary)
                .lineLimit(1)
        }
    }
}

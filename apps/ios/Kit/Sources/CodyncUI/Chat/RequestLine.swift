import CodyncKit
import SwiftUI

/// How a settled request reads in a line (the desktop's `requests.ts`).
enum Request {
    /// An MCP tool's call ("memory-read_memory: read_memory") as its tool's name in words and the server it comes
    /// from; anything else (a command, a file) as the agent wrote it, literal.
    static func name(_ title: String) -> (name: String, source: String?, literal: Bool) {
        guard let (server, tool) = mcpTool(title) else {
            let t = title.trimmingCharacters(in: .whitespaces)
            let bare = t.count > 1 && t.hasPrefix("`") && t.hasSuffix("`") && !t.dropFirst().dropLast().contains("`")
            return (bare ? String(t.dropFirst().dropLast()) : t, nil, true)
        }
        let words = tool.replacingOccurrences(of: "_", with: " ")
        return (words.prefix(1).uppercased() + words.dropFirst(), server, false)
    }

    /// How a request reads on its line: the host's sentence for an MCP tool (with the other computer a remote tool ran on
    /// as its source), what the host says it did, else its title as `name` reads it.
    static func words(_ d: EntryData) -> (name: String, source: String?, literal: Bool) {
        if let title = networkTitle(d) { return (title, nil, false) }
        if let title = ToolLabels.title(d) { return (title, d.remoteComputer, false) }
        guard let summary = d.summary else { return name(d.title ?? "") }
        return (summary.kind == "phrase" ? sentence(summary.text) : summary.text, nil, summary.kind == "code")
    }

    /// The host's sentence of what a request did, in the app's language. `L10n.tr` can't tell one with this few words of
    /// its own from free text, so its phrase is named here.
    static func sentence(_ text: String, tr: (String) -> String = { L10n.tr($0) }) -> String {
        if text.hasPrefix("Edit ") { return L10n.fill(tr("Edit {file}"), ["file": String(text.dropFirst("Edit ".count))]) }
        if text.hasPrefix("Read ") { return L10n.fill(tr("Read {page}"), ["page": String(text.dropFirst("Read ".count))]) }
        return tr(text)
    }

    /// The agent's own title for a request, on its card; nil when it only says the command again.
    static func ownTitle(_ d: EntryData) -> String? {
        let title = name(d.title ?? "").name
        return title.isEmpty || title == d.command?.trimmingCharacters(in: .whitespaces) ? nil : title
    }

    /// How a network card reads in a line; nil for any other request.
    static func networkTitle(_ d: EntryData) -> String? {
        d.network.map { L10n.fill(L10n.tr("Connect to {host}"), ["host": $0.host]) }
    }

    /// The symbol of a request, so one tells from the next: by the tool's kind, and for a tool of no kind (an MCP
    /// server's) by the verb its name starts with; the terminal symbol for anything else, as on the desktop.
    static func icon(kind: String?, title: String?) -> String {
        let byKind = ["execute": "terminal", "edit": "pencil", "delete": "trash", "move": "pencil", "fetch": "globe", "read": "doc.text", "search": "magnifyingglass"]
        if let kind, let icon = byKind[kind] { return icon }
        let byVerb = ["read": "doc.text", "get": "doc.text", "search": "magnifyingglass", "find": "magnifyingglass", "list": "list.bullet",
                      "write": "pencil", "edit": "pencil", "update": "pencil", "create": "pencil", "add": "pencil", "save": "pencil",
                      "delete": "trash", "remove": "trash", "fetch": "globe", "open": "globe", "run": "terminal"]
        let verb = title.flatMap(mcpTool)?.tool.split(separator: "_").first.map(String.init)
        return verb.flatMap { byVerb[$0] } ?? fallbackIcon
    }

    /// A run's symbol: the one its requests share, the terminal symbol when they differ.
    static func icon(of entries: [Entry]) -> String {
        let icons = Set(entries.map { icon(kind: $0.data.toolKind, title: $0.data.title) })
        return icons.count == 1 ? icons.first ?? fallbackIcon : fallbackIcon
    }

    private static let fallbackIcon = "terminal"

    /// Whether an entry is an approval that no longer waits: neighbours of these fold into one line.
    static func isSettled(_ e: Entry) -> Bool {
        e.kind == "permission" && e.data.status.map { $0 != "pending" } == true
    }

    /// How a settled request stands out; nil for the usual one, allowed once and done.
    enum State: Hashable {
        case failed, denied, never, always, conversation, answered, cancelled, expired, again

        /// Whether the call went ahead with the user's yes; the others never ran.
        static func ran(_ state: State?) -> Bool {
            switch state {
            case nil, .failed, .always, .conversation, .answered: true
            case .denied, .never, .cancelled, .expired, .again: false
            }
        }

        /// Its words on a request's own line.
        var words: String {
            switch self {
            case .failed: L10n.tr("Failed")
            case .denied: L10n.tr("Denied")
            case .never: L10n.tr("Never allowed")
            case .always: L10n.tr("Always allowed")
            case .conversation: L10n.tr("Allowed for this conversation")
            case .answered: L10n.tr("Answered")
            case .cancelled: L10n.tr("Cancelled")
            case .expired: L10n.tr("Expired")
            case .again: L10n.tr("Asked again below")
            }
        }

        var color: Color {
            switch self {
            case .failed: Palette.danger
            case .denied, .never: Palette.text
            default: Palette.tertiary
            }
        }
    }

    static func state(_ d: EntryData) -> State? {
        if d.status == "cancelled" { return .cancelled }
        // The last host's card, whose request the agent sent again to the next one: its new card is below.
        if d.status != "answered" { return d.askedAgain == true ? .again : .expired }
        if d.failed == true { return .failed }
        return switch d.options?.first(where: { $0.optionId == d.selected })?.kind {
        case "allow_once": nil
        case "allow_conversation": .conversation
        case "allow_always": .always
        case "reject_once": .denied
        case "reject_always": .never
        default: .answered
        }
    }

    /// What neighbouring requests did, on their one line: how many ran, then how many ended otherwise, the failed first.
    static func run(_ entries: [Entry]) -> (title: String, ends: [LineEnd]) {
        let states = entries.map { state($0.data) }
        let done = zip(entries, states).filter { State.ran($1) }.map(\.0)
        let commands = done.allSatisfy { $0.data.command?.isEmpty == false && $0.data.tool == nil }
        let title = switch done.count {
        case 0: L10n.fill(L10n.tr("{count} tool requests"), ["count": "\(entries.count)"])
        case 1: L10n.tr(commands ? "Ran 1 command" : "Used 1 tool")
        default: L10n.fill(L10n.tr(commands ? "Ran {count} commands" : "Used {count} tools"), ["count": "\(done.count)"])
        }
        let ends: [(String, [State])] = [("{count} failed", [.failed]), ("{count} denied", [.denied, .never]), ("{count} always allowed", [.always]),
                                         ("{count} cancelled", [.cancelled]), ("{count} expired", [.expired, .again])]
        return (title, ends.compactMap { words, same in
            let count = states.count { $0.map(same.contains) == true }
            return count == 0 ? nil : LineEnd(text: L10n.fill(L10n.tr(words), ["count": "\(count)"]), color: same[0].color)
        })
    }

    /// A settled request's ending in the small words under it: plain for a yes or a no given once, else the chosen
    /// option's own words, which alone say how far it reaches.
    static func ending(_ d: EntryData) -> String {
        let kind = d.status == "answered" ? d.options?.first { $0.optionId == d.selected }?.kind : nil
        return switch kind {
        case "allow_once": L10n.tr("Allowed")
        case "reject_once": L10n.tr("Denied")
        default: outcome(d)
        }
    }

    /// The agent's own name for an option, trimmed; empty when it sent none.
    private static func nativeName(_ o: PermissionOption?) -> String {
        o?.name.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    }

    /// An option as the agent named it, since only its words say the real scope ("Always allow `create_issue`");
    /// Codync's standard label for its kind only when the name is blank.
    static func optionLabel(_ o: PermissionOption) -> String {
        // Codync's own kind (a network card's): its name is there for apps that don't know it.
        if o.kind == "allow_conversation" { return L10n.tr("Allow for this conversation") }
        let name = nativeName(o)
        if !name.isEmpty { return name }
        return switch o.kind {
        case "allow_once": L10n.tr("Allow once")
        case "allow_always": L10n.tr("Always allow")
        case "reject_once": L10n.tr("Deny")
        case "reject_always": L10n.tr("Never")
        default: ""
        }
    }

    /// What a settled card ended in: the chosen option's own name, or Codync's words for its kind when it has none.
    static func outcome(_ d: EntryData) -> String {
        switch d.status {
        case "answered":
            let chosen = d.options?.first { $0.optionId == d.selected }
            if chosen?.kind == "allow_conversation" { return L10n.tr("Allowed for this conversation") }
            let name = nativeName(chosen)
            if !name.isEmpty { return name }
            return switch chosen?.kind {
            case "allow_once": L10n.tr("Allowed once")
            case "allow_always": L10n.tr("Always allowed")
            case "reject_once": L10n.tr("Denied")
            case "reject_always": L10n.tr("Never allowed")
            default: L10n.tr("Answered")
            }
        case "cancelled": return L10n.tr("Cancelled")
        default: return d.askedAgain == true ? L10n.tr("Asked again below") : L10n.tr("Expired")
        }
    }

    /// A request's detail as worth showing: without the Markdown fence agents wrap it in, nil when it is empty. One of
    /// Codync's own cards (`actionKind`) says it in the app's language.
    static func detail(_ d: EntryData) -> String? {
        var bare = (d.detail ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if bare.hasPrefix("```"), bare.hasSuffix("```"), let open = bare.firstIndex(of: "\n") {
            bare = String(bare[bare.index(after: open)...].dropLast(3)).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard !["", "{}", "[]"].contains(bare) else { return nil }
        return d.actionKind == nil ? bare : L10n.tr(bare)
    }

    /// What a request's own text says beside the agent's note, which its card or line shows already.
    static func text(_ d: EntryData) -> String? {
        let text = detail(d)
        return d.summary?.kind == "note" && d.summary?.text == text ? nil : text
    }

    /// "<server>-<tool>: <tool>"
    private static func mcpTool(_ title: String) -> (server: String, tool: String)? {
        let t = title.trimmingCharacters(in: .whitespaces)
        guard let colon = t.range(of: ": ") else { return nil }
        let tool = String(t[colon.upperBound...])
        let head = t[..<colon.lowerBound]
        guard !tool.isEmpty, tool.allSatisfy({ $0.isLetter || $0.isNumber || $0 == "_" }), head.hasSuffix("-" + tool) else { return nil }
        let server = String(head.dropLast(tool.count + 1))
        return server.isEmpty ? nil : (server, tool)
    }
}

/// What a line says beside its words, only when it isn't the usual end.
struct LineEnd: Hashable {
    let text: String
    let color: Color
}

/// A settled request (or a run of them) as one quiet line: its symbol, what it did and what stands out.
struct RequestLine: View {
    let icon: String
    /// The request it stands for, when one: its label's mark replaces `icon`.
    var data: EntryData?
    let name: String
    var source: String?
    var literal = false
    /// The lines a change adds and removes.
    var diffs: [FileDiff] = []
    var ends: [LineEnd] = []
    /// Whether what it opens to shows.
    let expanded: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.s8) {
                Group {
                    if let data { ToolMark(data: data, fallback: icon, size: 14) } else { Image(systemName: icon).foregroundStyle(Palette.secondary) }
                }
                .font(.caption).fixedTextSize().frame(width: 16)
                Text(name).font(literal ? .footnote.monospaced() : .subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
                if let source { Text(source).font(.subheadline).foregroundStyle(Palette.tertiary).lineLimit(1) }
                Group {
                    if !diffs.isEmpty {
                        HStack(spacing: Space.s6) {
                            Text(verbatim: "+\(diffs.reduce(0) { $0 + $1.added })").foregroundStyle(Palette.added)
                            Text(verbatim: "−\(diffs.reduce(0) { $0 + $1.removed })").foregroundStyle(Palette.removed)
                        }
                        .font(.caption.monospaced())
                    }
                    ForEach(ends, id: \.self) { Text($0.text).font(.footnote).foregroundStyle($0.color) }
                    Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(Palette.tertiary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                // Its words give way; what stands out is never cut.
                .lineLimit(1).layoutPriority(1)
            }
            .frame(minHeight: 32, alignment: .leading)
            .padding(.horizontal, Space.s8)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowStyle())
        .padding(.horizontal, -Space.s8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityValue(L10n.tr(expanded ? "Expanded" : "Collapsed"))
    }
}

/// An answered request: one line that says what it did, and how it ended only when it isn't "allowed once and done". It
/// opens to the command or the change, once, why it failed when it did, then in small words how it was answered, when and
/// where, with what else was asked behind Details.
struct SettledRequest: View {
    let entry: Entry
    let hostName: String
    @State private var open = false
    @State private var more = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.rowWillToggle) private var rowWillToggle

    private var d: EntryData { entry.data }
    private var diffs: [FileDiff] { d.diffs ?? [] }
    private var command: String? { d.command.flatMap { $0.isEmpty ? nil : $0 } }
    /// With no command and no change, its arguments are the request.
    private var bare: Bool { command == nil && diffs.isEmpty }

    var body: some View {
        let words = Request.words(d)
        VStack(alignment: .leading, spacing: 0) {
            RequestLine(icon: Request.icon(kind: d.toolKind, title: d.title), data: d, name: words.name, source: words.source, literal: words.literal,
                        diffs: diffs, ends: Request.state(d).map { [LineEnd(text: $0.words, color: $0.color)] } ?? [], expanded: open) {
                            if !open { Analytics.shared.capture(.requestsOpened(count: 1)) }
                            toggle($open)
                        }
            if open {
                VStack(alignment: .leading, spacing: Space.s6) {
                    if let command { CodeBox(text: command, copies: true) }
                    ForEach(diffs, id: \.self) { DiffView(diff: $0) }
                    if bare { arguments }
                    // interface-text-ok: what the command itself wrote
                    if let error = d.error { CodeBox(text: error) }
                    caption
                    if more { arguments }
                }
                .padding(.leading, Space.s24)
                .padding(.bottom, Space.s6)
            }
        }
        .padding(.trailing, Space.s40)
    }

    @ViewBuilder private var arguments: some View {
        if let params = d.toolParams { ToolParams(params: params) }
        if let detail = Request.text(d) { CodeBox(text: detail) }
    }

    private var caption: some View {
        let folder = d.cwd.map { ($0 as NSString).lastPathComponent }
        let words = [Request.ending(d), AppFormat.time(entry.date), d.remoteComputer ?? hostName, d.thread?.title ?? folder]
            .compactMap(\.self).filter { !$0.isEmpty }.joined(separator: " · ")
        let hasMore = !bare && (d.toolParams != nil || Request.text(d) != nil)
        return HStack(alignment: .firstTextBaseline, spacing: Space.s8) {
            Text(verbatim: words).foregroundStyle(Palette.tertiary)
            if hasMore {
                Button { toggle($more) } label: {
                    HStack(spacing: Space.s4) {
                        Text(L10n.tr("Details")).fontWeight(.medium)
                        Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).rotationEffect(.degrees(more ? 90 : 0))
                    }
                    .foregroundStyle(Palette.secondary)
                    .layoutPriority(1)
                    .contentShape(Rectangle().inset(by: -12))
                }
                .buttonStyle(PressScale())
            }
        }
        .font(.caption)
    }

    private func toggle(_ shown: Binding<Bool>) {
        rowWillToggle()
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { shown.wrappedValue.toggle() }
    }
}

/// Answered requests with nothing between them, as one line: how many ran and how many ended otherwise, with each one's
/// own line under it on demand.
struct RequestRun: View {
    let entries: [Entry]
    let hostName: String
    @State private var open = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.rowWillToggle) private var rowWillToggle

    var body: some View {
        let run = Request.run(entries)
        VStack(alignment: .leading, spacing: 0) {
            RequestLine(icon: Request.icon(of: entries), data: ToolLabels.runMark(entries), name: run.title, ends: run.ends, expanded: open) {
                if !open { Analytics.shared.capture(.requestsOpened(count: entries.count)) }
                rowWillToggle()
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { open.toggle() }
            }
            .padding(.trailing, Space.s40)
            if open {
                VStack(alignment: .leading, spacing: 0) { ForEach(entries) { SettledRequest(entry: $0, hostName: hostName) } }
                    .padding(.leading, Space.s24)
            }
        }
    }
}

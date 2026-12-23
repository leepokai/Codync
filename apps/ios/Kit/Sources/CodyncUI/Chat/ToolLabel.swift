import CodyncKit
import SwiftUI

/// A labeled tool call's symbol and sentence (the desktop's `tool-labels.ts`): each kind uses the symbol the app
/// already shows for the feature the tool acts on.
enum ToolLabels {
    /// A symbol by name, or one of the app's own images (Bots, Workflows, Network have no SF Symbol).
    enum Mark: Equatable {
        case symbol(String)
        case asset(String)
        case network
    }

    static let marks: [String: Mark] = [
        "task": .symbol("checklist"),
        "thread": .symbol("arrow.triangle.branch"),
        "bot": .asset("bot"),
        "network": .network,
        "memory": .symbol("brain"),
        "routine": .symbol("clock"),
        "workflow": .asset("workflow"),
        "connector": .symbol("point.3.connected.trianglepath.dotted"),
        "login": .symbol("key"),
        "extensions": .symbol("square.grid.2x2"),
        "computer": .symbol("cursorarrow.motionlines"),
        "plan": .symbol("list.bullet.clipboard"),
        "skill": .symbol("book.pages"),
        "artifact": .symbol("chart.bar.doc.horizontal"),
        "file": .symbol("doc"),
        "devServer": .symbol("server.rack"),
        "fallbacks": .symbol("arrow.turn.down.right"),
        "decision": .symbol("hand.point.up.left"),
        "question": .symbol("questionmark.circle"),
        "rename": .symbol("pencil"),
        "react": .symbol("face.smiling"),
        "message": .symbol("text.bubble"),
        "mcp": .symbol("point.3.connected.trianglepath.dotted"),
    ]

    /// A kind's mark; an unknown kind from a newer host reads as an MCP tool.
    static func mark(_ kind: String) -> Mark { marks[kind] ?? marks["mcp"] ?? .symbol("point.3.connected.trianglepath.dotted") }

    /// The labeled call whose mark a folded run of approvals draws: the first, when every one shares its symbol (kind
    /// and service); else nil, for the run's generic icon.
    static func runMark(_ entries: [Entry]) -> EntryData? {
        guard let first = entries.first?.data.tool else { return nil }
        return entries.allSatisfy { $0.data.tool?.icon == first.icon && $0.data.tool?.site == first.site } ? entries.first?.data : nil
    }

    /// A labeled call's sentence in the app's language; nil for one the host didn't label.
    static func title(_ d: EntryData) -> String? {
        guard let tool = d.tool, !tool.title.isEmpty else { return nil }
        return L10n.tr(tool.title)
    }
}

/// A call's mark: an outside service's logo when the host knows its site, else its kind's symbol; `fallback` (an SF
/// Symbol) for a call the host didn't label.
struct ToolMark: View {
    let data: EntryData
    let fallback: String
    var size: CGFloat = 16

    var body: some View {
        if let tool = data.tool, let site = tool.site, !site.isEmpty {
            ServiceLogo(website: nil, site: site, name: tool.server, size: size + 2)
        } else {
            switch data.tool.map({ ToolLabels.mark($0.icon) }) ?? .symbol(fallback) {
            case let .symbol(name): Image(systemName: name).foregroundStyle(Palette.secondary)
            case let .asset(name): Image(name).renderingMode(.template).resizable().scaledToFit()
                .frame(width: size, height: size).foregroundStyle(Palette.secondary)
            case .network: Image.codyncNetwork.renderingMode(.template).resizable().scaledToFit()
                .frame(width: size, height: size).foregroundStyle(Palette.secondary)
            }
        }
    }
}

/// A call's arguments as name and value rows in a well, secrets already hidden by the host.
struct ToolParams: View {
    let params: [(name: String, value: String)]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s4) {
            ForEach(params, id: \.name) { p in
                HStack(alignment: .firstTextBaseline, spacing: Space.s12) {
                    Text(verbatim: p.name).foregroundStyle(Palette.tertiary)
                    Text(verbatim: p.value).foregroundStyle(Palette.secondary).lineLimit(4)
                }
            }
        }
        .font(.caption.monospaced())
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Space.s10)
        .padding(.vertical, Space.s8)
        .background(Palette.field, in: RoundedRectangle(cornerRadius: Radius.s, style: .continuous))
    }
}

import SwiftUI

/// Monochrome Lock Screen widgets; the system supplies the background and tint.
public struct AccessoryWidgetCard: View {
    public enum Kind { case bots, usage }
    public enum Family: String, CaseIterable { case circular = "Circle", rectangular = "Rectangle", inline = "Inline" }
    let kind: Kind
    let family: Family
    let bots: [Bot]
    let usage: Usage
    let paired: Bool

    public init(kind: Kind, family: Family, bots: [Bot] = [], usage: Usage = Usage(), paired: Bool = true) {
        self.kind = kind; self.family = family; self.bots = bots.filter(\.showsInWidgets)
        self.usage = usage; self.paired = paired
    }

    private var needs: Int { bots.filter(\.needsYouOutside).count }
    private var working: Int { bots.filter { $0.isBusyOutside && !$0.needsYouOutside }.count }
    private var count: Int { needs > 0 ? needs : working > 0 ? working : bots.count }
    /// "2 need you", "3 working" or "4 bots".
    private var summary: String {
        L10n.fill(L10n.tr(needs > 0 ? (needs == 1 ? "{count} needs you" : "{count} need you")
            : working > 0 ? "{count} working" : bots.count == 1 ? "1 bot" : "{count} bots"), ["count": "\(count)"])
    }
    private var top: (name: String, window: UsageWindow)? {
        usage.providers.flatMap { p in p.limits.map { (name: p.name, window: $0) } }
            .max { $0.window.percent < $1.window.percent }
    }
    private var headline: String {
        guard paired else { return L10n.tr("Connect a computer") }
        if kind == .bots { return bots.isEmpty ? L10n.tr("No bots yet") : summary }
        return top.map { "\($0.name) \(Int($0.window.percent.rounded()))%" } ?? L10n.tr("No usage yet")
    }

    public var body: some View {
        Group {
            switch family {
            case .inline:
                Label(headline, systemImage: kind == .bots ? "bubble.left.and.bubble.right" : "chart.bar")
                    .font(.caption).lineLimit(1)
            case .circular:
                if !paired {
                    Image(systemName: "desktopcomputer").accessibilityLabel(headline)
                } else if kind == .usage, let top {
                    Gauge(value: min(100, max(0, top.window.percent)), in: 0...100) {
                        Text(top.name.prefix(2))
                    } currentValueLabel: {
                        Text(L10n.tr("\(Int(top.window.percent.rounded()))")).font(.title3.weight(.semibold))
                    }
                    .gaugeStyle(.accessoryCircularCapacity)
                    .accessibilityLabel(headline)
                } else {
                    RoundWidgetCount(figure: kind == .bots ? "\(count)" : "—",
                                     word: L10n.tr(kind == .bots ? (needs > 0 ? (needs == 1 ? "Needs you" : "Need you") : working > 0 ? "Working" : "Bots") : "Usage"))
                }
            case .rectangular:
                VStack(alignment: .leading, spacing: Space.s2) {
                    Text(headline).font(.caption.weight(.semibold)).lineLimit(1)
                    if paired, kind == .bots {
                        ForEach(bots.sorted { rank($0) < rank($1) }.prefix(2)) { bot in
                            Text("\(widgetName(bot)) · \(L10n.tr(bot.needsYouOutside ? "Needs you" : bot.isBusyOutside ? "Working" : "Ready"))")
                                .font(.mini).lineLimit(1)
                        }
                    } else if paired, let top {
                        Text(L10n.tr(top.window.title)).font(.mini).lineLimit(1)
                        if let reset = top.window.resetsShort() {
                            Text(L10n.resetLine(reset)).font(.mini).lineLimit(1)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .fixedTextSize()
        .accessibilityElement(children: .combine)
    }

    private func rank(_ bot: Bot) -> Int { bot.needsYouOutside ? 0 : bot.isBusyOutside ? 1 : 2 }
}

/// A figure over its word in the round widget. iOS cuts that one to a circle, so a long word takes a second line or a
/// smaller size instead of losing its ends.
struct RoundWidgetCount: View {
    let figure: String
    let word: String

    var body: some View {
        VStack(spacing: 0) {
            Text(figure).font(.system(.title2, design: .rounded, weight: .semibold))
            Text(word).font(.mini).multilineTextAlignment(.center).lineLimit(2).minimumScaleFactor(0.6)
        }
        .padding(.horizontal, Space.s8)
    }
}

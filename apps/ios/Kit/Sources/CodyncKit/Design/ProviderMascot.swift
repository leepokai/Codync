import SwiftUI

public enum UsageIconStyle: String, CaseIterable, Sendable {
    case character, original

    public var title: String { self == .character ? "Character" : "Original icon" }
}

public extension SharedStore {
    static let usageIconStyleKey = "usageIconStyle"

    static var usageIconStyle: UsageIconStyle {
        get { UserDefaults(suiteName: appGroup)?.string(forKey: usageIconStyleKey).flatMap(UsageIconStyle.init(rawValue:)) ?? .character }
        set { UserDefaults(suiteName: appGroup)?.set(newValue.rawValue, forKey: usageIconStyleKey) }
    }
}

/// "How full is this limit" colors, shared by the app and its widgets.
public extension Palette {
    /// Tint for gauges and progress views.
    static func usageTint(_ percent: Double) -> Color {
        percent >= 90 ? danger : percent >= 70 ? warning : accent
    }
}

public extension UsageProvider {
    /// Claude keeps its orange (its brand color); everyone else is ink, like the rest of the app.
    var tint: Color { (id == "claude" ? AgentBrand.color(registry: logoRegistry) : nil) ?? Palette.accent }

    /// The registry id this agent's logo and brand colors go by.
    var logoRegistry: String { registry ?? (["claude", "codex"].contains(id) ? "\(id)-acp" : id) }

    /// The name of this agent's logo in this bundle, when it has one. A host or a saved widget that
    /// doesn't name the registry id: Claude and Codex run through ACP adapters, others go by their own id.
    var logoAsset: String? {
        let name = "agent-\(logoRegistry)"
        return UIImage(named: name, in: .module, compatibleWith: nil) == nil ? nil : name
    }

    /// The character that stands for this provider.
    var mascotShape: String { id == "codex" ? "hex" : "blob" }

    /// Plan windows of the login closest to a limit.
    var limits: [UsageWindow] { tightestLogin.limits }

    var tightest: UsageWindow? { tightestLogin.tightest }
}

public extension UsageWindow {
    /// "Session" for the 5-hour window, "Opus" for "Weekly · Opus", else the label.
    var title: String { Self.title(ofLabel: label) }

    /// Remaining share of the cap, 0 to 100 (wire `percent` stays used%).
    var remainingPercent: Double {
        percent.isFinite ? min(100, max(0, 100 - percent)) : 0
    }

    /// "38% left": the share of the cap remaining.
    var usedText: String {
        L10n.tr("{percent}% left").replacingOccurrences(of: "{percent}", with: "\(Int(remainingPercent.rounded()))")
    }

    /// The used percent, or the note when this window isn't a share of a cap.
    var reading: String { text ?? usedText }

    /// "resets 3h 20m" / "resets Sep 26 at 12pm", compact for widgets and cards.
    func resetsShort(now: Date = .now) -> String? {
        if let d = resetDate { return d > now ? "resets \(RelativeTime.until(d, now: now))" : nil }
        return resetDescription
    }
}

/// A provider's character, with a red "!" once any of its limits is nearly used up.
public struct ProviderMascot: View {
    let provider: UsageProvider
    let size: CGFloat
    var style: UsageIconStyle = .character

    public init(_ provider: UsageProvider, size: CGFloat, style: UsageIconStyle = .character) {
        self.provider = provider
        self.size = size
        self.style = style
    }

    public var body: some View {
        let full = (provider.tightest?.percent ?? 0) >= 90
        Group {
            if style == .original, let logo = provider.logoAsset {
                Image(logo, bundle: .module)
                    .resizable().scaledToFit().padding(size * 0.08)
                    .foregroundStyle(AgentBrand.style(registry: provider.logoRegistry))
            } else {
                CharacterAvatar(shape: provider.mascotShape, tint: provider.tint, size: size, mood: full ? .needsInput : .idle)
                    .overlay(alignment: .topTrailing) {
                        if full {
                            Image(systemName: "exclamationmark.circle.fill")
                                .font(.system(size: size * 0.34, weight: .bold))
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(.white, Palette.danger)
                                .offset(x: size * 0.12, y: -size * 0.12)
                        }
                    }
                }
        }
        .frame(width: size, height: size)
    }
}

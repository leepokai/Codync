import SwiftUI

import UIKit
private extension UIColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1) {
        self.init(
            red: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: alpha
        )
    }
}

public extension Color {
    init(hex: UInt32) {
        self.init(red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }

    /// Light/dark pair resolved by the system appearance.
    init(light: UInt32, dark: UInt32) {
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) })
    }
}

/// Black and white: a pure black (or white) ground, grey bubbles, and color that
/// comes only from the bots; amber marks "needs you" and red marks errors.
public enum Palette {
    public static let background = Color(light: 0xFFFFFF, dark: 0x0A0A0A)
    public static let surface = Color(light: 0xF4F4F4, dark: 0x141414)
    public static let bubbleAgent = Color(light: 0xF0F0F0, dark: 0x1C1C1C)
    /// The app's own ground in the glass over a page that needn't follow its theme (an artifact's): in the dark a step
    /// above `background`, so the glass floats on a dark page too.
    public static let glass = Color(light: 0xFFFFFF, dark: 0x1C1C1C)
    public static let bubbleUser = Color(light: 0xE2E2E2, dark: 0x363636)
    public static let border = Color(light: 0xE6E6E6, dark: 0x262626)
    public static let text = Color(light: 0x141414, dark: 0xF2F2F2)
    public static let secondary = Color(light: 0x6B6B6B, dark: 0x9A9A9A)
    public static let tertiary = Color(light: 0x767676, dark: 0x929292)
    /// The `field` fill step (docs/design/visual-language.md): a tint of the ink for wells, badges and tracks, so it
    /// shows on a card and on the page alike.
    public static let field = text.opacity(0.06)
    /// The `field-strong` step: pressed, a chosen control, a field on a field.
    public static let fieldStrong = text.opacity(0.12)
    /// Ink used for fills (primary buttons, the send button, the unread dot).
    public static let accentFill = Color(light: 0x000000, dark: 0xFFFFFF)
    /// Ink readable as text and tint on the background.
    public static let accent = Color(light: 0x000000, dark: 0xFFFFFF)
    public static let onAccent = Color(light: 0xFFFFFF, dark: 0x000000)
    public static let accentDim = Color(light: 0xD9D9D9, dark: 0x333333)
    public static let danger = Color(light: 0xC23A2B, dark: 0xF0A7A7)
    /// The ground of a destructive button and of what ends something at once (a call, a turn): a red that keeps its
    /// white words readable in both themes.
    public static let dangerFill = Color(hex: 0xC23A2B)
    public static let onDanger = Color(hex: 0xFFFFFF)
    /// Behind an error in the conversation.
    public static let dangerTint = danger.opacity(0.12)
    public static let warning = Color(hex: 0xF0A030)
    /// The failed dot (`NotificationDot.failed`): a soft coral red that sits with the amber, not `danger`.
    public static let dotFailed = Color(light: 0xC4503E, dark: 0xE07A66)
    public static let onWarning = Color(hex: 0x000000)
    /// A bot that needs you, in widgets and Live Activities: readable amber in both modes.
    public static let attention = Color(light: 0x936000, dark: 0xECAF52)
    /// Behind the message a search opened.
    public static let findMatch = attention.opacity(0.18)
    public static let codeBackground = Color(light: 0xF4F4F4, dark: 0x111111)
    public static let added = Color(light: 0x2E7D32, dark: 0x8FD18B)
    public static let removed = Color(light: 0xC62828, dark: 0xF0A7A7)
    /// A pull request's state, on its symbol only (`PullChip`): GitHub's colors, so it reads at a glance.
    public static let pullOpen = Color(light: 0x1F883D, dark: 0x3FB950)
    public static let pullMerged = Color(light: 0x8250DF, dark: 0xA371F7)
    public static let pullClosed = Color(light: 0xCF222E, dark: 0xF85149)
    /// What must not follow the theme: paper, a knob, a screen and what lies on a picture; in a mask, what shows.
    public static let white = Color(hex: 0xFFFFFF)
    public static let black = Color(hex: 0x000000)
    /// The dark disc or tag on a picture, whose words are white.
    public static let shade = black.opacity(0.6)
    /// The dim behind a dialog.
    public static let scrim = black.opacity(0.35)
    /// Under what floats over the page: a dialog, a call's bar, a row being moved.
    public static let shadow = black.opacity(0.15)
}

public enum AvatarPalette {
    public struct Swatch: Identifiable, Hashable, Sendable {
        public let id: String
        public let label: String
        public let hex: UInt32
        public var color: Color { Color(hex: hex) }
    }

    public static let colors: [Swatch] = [
        .init(id: "black", label: "Black", hex: 0x2B2B2B),
        .init(id: "brown", label: "Brown", hex: 0x936439),
        .init(id: "red", label: "Red", hex: 0xFF263C),
        .init(id: "orange", label: "Orange", hex: 0xFF6700),
        .init(id: "yellow", label: "Yellow", hex: 0xFF9800),
        .init(id: "green", label: "Green", hex: 0x00C972),
        .init(id: "cyan", label: "Cyan", hex: 0x00BCA6),
        .init(id: "blue", label: "Blue", hex: 0x1084FE),
        .init(id: "violet", label: "Violet", hex: 0x9159FE),
        .init(id: "magenta", label: "Magenta", hex: 0xFF309B),
        .init(id: "gray", label: "Gray", hex: 0x777777),
    ]

    public static let shapes = ["blob", "pebble", "squircle", "tablet", "wedge", "hex", "cloud", "teardrop"]

    public static func color(_ id: String) -> Color {
        (colors.first { $0.id == id } ?? colors[7]).color
    }
}

public enum RelativeTime {
    /// Grok-style compact age: now · 5m · 3h · 2d · Sep 3
    public static func short(_ date: Date, now: Date = .now) -> String {
        let s = max(0, now.timeIntervalSince(date))
        switch s {
        case ..<60: return "now"
        case ..<3600: return "\(Int(s / 60))m"
        case ..<86_400: return "\(Int(s / 3600))h"
        case ..<(86_400 * 7): return "\(Int(s / 86_400))d"
        default: return date.formatted(.dateTime.month(.abbreviated).day())
        }
    }

    /// Roster stamp: 3:45 AM · Yesterday · Wednesday · Sep 16
    public static func day(_ date: Date, now: Date = .now) -> String {
        let cal = Calendar.current
        if cal.isDate(date, inSameDayAs: now) { return date.formatted(date: .omitted, time: .shortened) }
        if cal.isDateInYesterday(date) { return L10n.tr("Yesterday") }
        if now.timeIntervalSince(date) < 6 * 86_400 { return date.formatted(.dateTime.weekday(.wide)) }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }

    /// Chat separator: Today 3:27 AM · Yesterday 5:20 PM · Sep 16 9:02 AM
    public static func separator(_ date: Date) -> String {
        let cal = Calendar.current
        let day = cal.isDateInToday(date) ? L10n.tr("Today")
            : cal.isDateInYesterday(date) ? L10n.tr("Yesterday")
            : date.formatted(.dateTime.month(.abbreviated).day())
        return day + " " + date.formatted(date: .omitted, time: .shortened)
    }

    /// A time to come: 3:00 PM today, otherwise Tue 3:00 PM.
    public static func clock(_ date: Date, now: Date = .now) -> String {
        let time = date.formatted(date: .omitted, time: .shortened)
        return Calendar.current.isDate(date, inSameDayAs: now) ? time : "\(date.formatted(.dateTime.weekday(.abbreviated))) \(time)"
    }

    public static func until(_ date: Date, now: Date = .now) -> String {
        let s = max(0, date.timeIntervalSince(now))
        let h = Int(s / 3600), m = Int(s.truncatingRemainder(dividingBy: 3600) / 60)
        if h >= 48 { return "\(h / 24)d" }
        if h > 0 { return "\(h)h \(m)m" }
        return "\(m)m"
    }
}

public enum BackendInfo {
    public static func name(_ id: String) -> String {
        switch id {
        case "claude": "Claude Code"
        case "codex": "Codex"
        case "opencode": "OpenCode"
        case "grok": "Grok Build"
        case "gemini": "Gemini CLI"
        default: L10n.tr("Custom agent")
        }
    }
}

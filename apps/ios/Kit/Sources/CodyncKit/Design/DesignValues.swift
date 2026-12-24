import SwiftUI

/// The steps of the design's spacing scale, named by their value. Every padding, margin and gap is one; which does what
/// is in docs/design/visual-language.md#spacing.
public enum Space {
    public static let s2: CGFloat = 2
    public static let s4: CGFloat = 4
    public static let s6: CGFloat = 6
    public static let s8: CGFloat = 8
    public static let s10: CGFloat = 10
    public static let s12: CGFloat = 12
    public static let s14: CGFloat = 14
    public static let s16: CGFloat = 16
    public static let s20: CGFloat = 20
    public static let s24: CGFloat = 24
    public static let s32: CGFloat = 32
    public static let s40: CGFloat = 40
}

/// The design's corners, one scale on every client (docs/design/visual-language.md#shape).
public enum Radius {
    public static let xs: CGFloat = 6
    public static let s: CGFloat = 10
    public static let m: CGFloat = 12
    public static let l: CGFloat = 16
    /// A chat bubble's own corner.
    public static let bubble: CGFloat = 18
    public static let xl: CGFloat = 22
    /// An icon's or a logo's tile, rounded as an app icon is.
    public static func tile(_ size: CGFloat) -> CGFloat { size * 0.28 }
}

/// The two sizes the design has beside the system's text styles (docs/design/visual-language.md#type). Both are fixed:
/// what they are used in has a size of its own.
public extension Font {
    /// A code compared between two devices.
    static let display = Font.system(size: 48)
    /// The smallest words: a widget's notes, a badge, the line under a title in the bar.
    static let mini = Font.system(size: 10)
}

public extension View {
    /// Text or a symbol in a room that doesn't grow (a widget, a Live Activity, the bar over a chat, an icon's slot):
    /// every style at its default size.
    func fixedTextSize() -> some View { dynamicTypeSize(.large) }
}

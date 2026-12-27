import SwiftUI

/// Which way a text reads: its first letter decides, as `dir="auto"` does on the desktop, so Arabic and Hebrew read from
/// the right without a setting. Code (between backticks) always reads from the left, and doesn't count.
enum ReadingDirection {
    static func of(_ text: String) -> LayoutDirection {
        var inCode = false
        for scalar in text.unicodeScalars {
            if scalar == "`" { inCode.toggle() }
            guard !inCode, scalar.properties.isAlphabetic else { continue }
            return isRightToLeft(scalar) ? .rightToLeft : .leftToRight
        }
        return .leftToRight
    }

    /// Unicode's blocks for the scripts written from the right: Hebrew to Arabic Extended, their presentation forms, and
    /// the ones past the basic plane.
    private static func isRightToLeft(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x0590 ... 0x08FF, 0xFB1D ... 0xFDFF, 0xFE70 ... 0xFEFE, 0x10800 ... 0x10FFF, 0x1E800 ... 0x1EFFF: true
        default: false
        }
    }
}

extension MarkdownBlocks.Block {
    var direction: LayoutDirection {
        switch self {
        case let .paragraph(text), let .heading(text, _), let .bullet(text, _, _), let .quote(text): ReadingDirection.of(text)
        case let .table(header, rows): ReadingDirection.of((header + rows.joined()).joined(separator: "\n"))
        case .code, .rule: .leftToRight
        }
    }
}

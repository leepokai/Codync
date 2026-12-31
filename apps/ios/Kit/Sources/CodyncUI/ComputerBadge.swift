import CodyncKit
import SwiftUI

/// A computer's icon showing what it is (laptop, Mac mini, Linux…), in the color picked for it:
/// the profile button and the rows that switch computers. Another computer of the network, known only by its OS
/// (`os:`), is drawn by that.
public struct ComputerBadge: View {
    let device: String?
    let color: String?
    let size: CGFloat

    public init(_ computer: Computer?, size: CGFloat = 36) {
        device = computer?.device
        color = computer?.color
        self.size = size
    }

    /// One of the network's other computers by its OS (`macos`, `linux`, `windows`).
    public init(os: String, size: CGFloat = 36) {
        device = switch os {
        case "linux": "linux"
        case "windows": "windows"
        default: nil
        }
        color = nil
        self.size = size
    }

    public var body: some View {
        ComputerGlyph(device: device, size: size * 0.5)
            .foregroundStyle(color.map(AvatarPalette.color) ?? Palette.text)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// What a computer is (its `device`), in the ink around it.
struct ComputerGlyph: View {
    let device: String?
    let size: CGFloat

    var body: some View {
        switch device {
        // SF Symbols has no penguin.
        case "linux": Image("computer-linux", bundle: .module).resizable().scaledToFit().frame(width: size * 1.1)
        case let device: Image(systemName: Self.symbol(device)).font(.system(size: size, weight: .medium))
        }
    }

    static func symbol(_ device: String?) -> String {
        switch device {
        case "laptop": "laptopcomputer"
        case "macmini": "macmini"
        case "macstudio": "macstudio"
        case "imac": "desktopcomputer"
        case "macpro": "macpro.gen3"
        case "cloud": "cloud"
        case "windows": "pc"
        default: "desktopcomputer"
        }
    }
}

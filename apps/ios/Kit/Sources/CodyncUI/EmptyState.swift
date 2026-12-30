import CodyncKit
import SwiftUI

/// A centered icon, title and optional line: what a screen shows when it has nothing yet.
public struct EmptyState: View {
    let title: String
    let systemImage: String
    let message: String?

    public init(title: String, systemImage: String, message: String? = nil) {
        self.title = title
        self.systemImage = systemImage
        self.message = message
    }

    public var body: some View {
        VStack(spacing: Space.s8) {
            Image(systemName: systemImage).font(.system(size: 40)).foregroundStyle(Palette.tertiary).accessibilityHidden(true)
            Text(L10n.tr(title)).font(.title3.weight(.semibold)).foregroundStyle(Palette.text)
            if let message {
                Text(L10n.tr(message)).font(.subheadline).foregroundStyle(Palette.secondary)
            }
        }
        .multilineTextAlignment(.center)
        .padding(Space.s24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

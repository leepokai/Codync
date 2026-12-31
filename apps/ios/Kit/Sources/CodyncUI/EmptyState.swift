import CodyncKit
import SwiftUI

/// A centered icon, title and optional line: what a screen shows when it has nothing yet.
public struct EmptyState: View {
    let title: String
    /// A symbol, or a resizable asset (the Workflows mark), shown 40 points high.
    let image: Image
    let message: String?

    public init(title: String, systemImage: String, message: String? = nil) {
        self.init(title: title, image: Image(systemName: systemImage), message: message)
    }

    public init(title: String, image: Image, message: String? = nil) {
        self.title = title
        self.image = image
        self.message = message
    }

    public var body: some View {
        VStack(spacing: Space.s8) {
            image.font(.system(size: 40)).aspectRatio(contentMode: .fit).frame(height: 40)
                .foregroundStyle(Palette.tertiary).accessibilityHidden(true)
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

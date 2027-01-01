import SwiftUI
import UIKit

public extension EnvironmentValues {
    /// Something else is in front of the page this is in: another tab, or, over the drawer's list, the page beside it. What it had
    /// open over the screen goes, or the page a link leads to opens under that.
    @Entry var standsBehind = false
}

extension View {
    /// Closes what `isPresented` opened over the screen once its page `standsBehind`.
    func closesBehind(_ isPresented: Binding<Bool>) -> some View { modifier(ClosesBehind(isPresented: isPresented)) }
}

private struct ClosesBehind: ViewModifier {
    @Binding var isPresented: Bool
    @Environment(\.standsBehind) private var standsBehind
    @State private var place = PagePlace()

    func body(content: Content) -> some View {
        content
            .background { if isPresented { PageController(place: place) } }
            .onChange(of: standsBehind) {
                guard standsBehind, isPresented else { return }
                isPresented = false
                // SwiftUI closes it only for a page that is on the screen, which another tab's isn't by now.
                place.controller?.presentedViewController?.presentingViewController?.dismiss(animated: true)
            }
    }
}

/// Where a page is among the system's controllers, one of which shows what it opened.
@MainActor private final class PagePlace {
    weak var controller: UIViewController?
}

private struct PageController: UIViewControllerRepresentable {
    let place: PagePlace

    func makeUIViewController(context _: Context) -> UIViewController {
        let controller = UIViewController()
        controller.view.isUserInteractionEnabled = false
        place.controller = controller
        return controller
    }

    func updateUIViewController(_: UIViewController, context _: Context) {}
}

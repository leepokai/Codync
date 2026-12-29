import CodyncKit
import SwiftUI

/// A page's picture with the screen viewer's touches and keyboard over it: taps click, a drag scrolls (or moves a picture
/// that is zoomed in), a long press drags, a pinch zooms.
struct BrowserCanvas: UIViewRepresentable {
    let session: BrowserSession
    let interactive: Bool
    let keyboard: Bool
    @Binding var zoomed: Bool

    func makeUIView(context: Context) -> ScreenCanvas {
        let picture = UIImageView()
        picture.contentMode = .scaleToFill
        let canvas = ScreenCanvas(picture: picture)
        canvas.backgroundColor = UIColor(Palette.surface)
        canvas.mode = .direct
        canvas.send = { [weak session, weak canvas] event in
            guard let session, let canvas, let page = session.picture?.page else { return }
            session.send(BrowserInput.of(event, page: page, scale: canvas.scale))
        }
        return canvas
    }

    func updateUIView(_ canvas: ScreenCanvas, context: Context) {
        canvas.onZoomChanged = { if zoomed != $0 { zoomed = $0 } }
        if let picture = session.picture {
            (canvas.picture as? UIImageView)?.image = picture.image
            canvas.setDisplay(picture.page)
        }
        canvas.interactive = interactive
        canvas.setKeyboard(keyboard)
    }
}

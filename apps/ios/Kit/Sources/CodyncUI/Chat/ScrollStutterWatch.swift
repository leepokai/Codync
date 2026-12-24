import CodyncKit
import UIKit

/// Watches the reader scroll one chat, and reports once when its frames kept coming late (`chat_scroll_stuttered`).
@MainActor final class ScrollStutterWatch: NSObject {
    private weak var list: UIScrollView?
    private var link: CADisplayLink?
    /// When the next frame is due.
    private var due: CFTimeInterval?
    private var late: CFTimeInterval = 0
    private var scrolled: CFTimeInterval = 0
    private var reported = false
    /// Whether a turn runs under the list.
    private let working: () -> Bool

    init(working: @escaping () -> Bool) { self.working = working }

    /// The reader's finger moves `list`: watched until it rests, however it comes to (UIKit names no end for a glide that is
    /// cut short, or for a chat that closes under it).
    func begin(_ list: UIScrollView) {
        guard link == nil, !reported else { return }
        self.list = list
        due = nil
        let link = CADisplayLink(target: self, selector: #selector(frame))
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    @objc private func frame(_ link: CADisplayLink) {
        guard let list, list.window != nil, list.isDragging || list.isDecelerating else { return end() }
        if let due { late += max(0, link.timestamp - due) }
        scrolled += link.targetTimestamp - link.timestamp
        due = link.targetTimestamp
    }

    private func end() {
        link?.invalidate()
        link = nil
        guard let stutter = AnalyticsEvent.ScrollStutter(late: late, of: scrolled) else { return }
        reported = true
        Analytics.shared.capture(.chatScrollStuttered(stutter, working: working()))
    }
}

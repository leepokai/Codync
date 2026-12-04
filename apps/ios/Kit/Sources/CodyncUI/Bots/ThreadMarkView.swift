import CodyncKit
import SwiftUI

/// A thread row's one mark at its end (`ThreadMark`): its dot while the user hasn't seen a thread they started, the
/// coral dot (dimmed once seen) for one that failed or was stopped, the amber dot while it needs the user, else its
/// plain status mark. The same dots as the desktop's `ThreadStatusMark`.
struct ThreadMarkView: View {
    let mark: ThreadMark

    var body: some View {
        Group {
            switch mark {
            case let .dot(dot): NotificationDotView(dot)
            case let .seenFailure(status): NotificationDotView(.failed, dimmed: true, label: status.word)
            case .status(.needsYou): NotificationDotView(.needsYou)
            case let .status(status): WorkMark(status: status)
            }
        }
        .frame(width: 16, height: 16)
    }
}

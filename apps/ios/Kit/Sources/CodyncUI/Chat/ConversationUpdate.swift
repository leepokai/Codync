/// How one change of a conversation's rows reaches the screen: whether the reader just sent a message (the list goes
/// back down to it), how the new rows go in, and whether the list glides down to the end.
struct ConversationUpdate {
    enum Apply: Equatable {
        /// Nothing new, the first rows, or a jump back down: the rows change in place.
        case instant
        /// New rows pop in (`ConversationLayout`), the list moving up to them in the same motion when it rests at the end.
        case pop
        /// Rows going in or out above while the reader is elsewhere: the first row on screen stays where it is.
        case keepingPlace
    }

    /// The reader's own new message is the newest row.
    let sent: Bool
    /// Taken over by a glide down to the end (a jump back down, or a message sent while the list wasn't resting there).
    let scrolls: Bool
    let apply: Apply

    /// What the list holds and does as the change comes in.
    struct List {
        var ids: [String]
        var following: Bool
        /// Following and brought to the end: rows going in there rise from the composer's edge.
        var atEnd: Bool
        /// A glide down to the end is on its way.
        var scrollingToEnd: Bool
    }

    /// `jump`: the reader asked to go back down (Jump to latest).
    init(from list: List, to rows: [ConversationRow], jump: Bool, reduceMotion: Bool) {
        let ids = rows.map(\.id)
        let kept = Set(list.ids)
        // The working line stays last while a reply runs, so the newest message is the last row before it. Only one that
        // wasn't there before: the host's copy of a sent message keeps the optimistic row's id.
        let newest = rows.last { !$0.isStatus }
        sent = !list.ids.isEmpty && newest.map { $0.isUserMessage && !kept.contains($0.id) } ?? false
        // Resting at the end, the pop itself moves the list up to the new message; anywhere else it glides down.
        let glidesForSend = sent && !(list.following && list.atEnd && !list.scrollingToEnd)
        scrolls = jump || glidesForSend
        apply = if list.ids == ids || list.ids.isEmpty || jump || (list.scrollingToEnd && !sent) {
            .instant
        } else if (list.following || sent), !reduceMotion {
            .pop
        } else {
            .keepingPlace
        }
    }
}

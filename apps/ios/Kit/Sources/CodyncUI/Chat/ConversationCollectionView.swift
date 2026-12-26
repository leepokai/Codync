import CodyncKit
import UIKit

/// Only one owner moves the list: the reader, a jump animation, or passive end-following.
class ConversationCollectionView: UICollectionView {
    let keyboardDismissTapDelegate = ConversationBackgroundTapDelegate()
    static let nearEnd: CGFloat = 32
    var following = true {
        didSet {
            if !following {
                needsViewportFollow = false
                atEnd = false
            }
        }
    }
    /// Following, and brought to the end since it began or the reader last dragged (a jump back down is still on its
    /// way). Rows going in or growing at the end are laid out below it, under the composer, before the list moves up to
    /// them: the container hides that part, so new content rises from the composer's edge instead of showing over it.
    private(set) var atEnd = true {
        didSet { if atEnd != oldValue { atEndChanged?() } }
    }
    var atEndChanged: (() -> Void)?
    private(set) var updatingViewport = false
    /// The row the reader is opening or closing something in, and its height so far, until other rows come or go.
    var toggled: (row: UIView, height: CGFloat)?
    /// That row's new height moved the list or its end, or iOS moved the list for the reader: whether it follows from here on.
    var followingChanged: ((_ follows: Bool) -> Void)?
    /// The list took back a move up that no finger made: following should have ended with it.
    var scrollUndone: () -> Void = { Analytics.shared.capture(.chatScrollUndone) }
    /// Where the end was when the list was last brought to it.
    private var lastEnd: CGFloat = 0
    private var needsViewportFollow = false
    private(set) var scrollingToEnd = false
    private var displayLink: CADisplayLink?
    private var lastFrame: TimeInterval?
    private var motion = ConversationScrollMotion()

    override init(frame: CGRect, collectionViewLayout layout: UICollectionViewLayout) {
        super.init(frame: frame, collectionViewLayout: layout)
        // A tap on the status bar (or the title beside it) never throws the reader back to the oldest message.
        scrollsToTop = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    @objc func dismissComposerKeyboard() {
        // The composer is a sibling of the collection, not one of its descendants.
        window?.endEditing(true)
    }

    var endOffset: CGFloat {
        max(contentSize.height + adjustedContentInset.bottom - bounds.height, -adjustedContentInset.top)
    }

    /// Where a row at `frame` is brought to: the middle, or its start when it is read `fromStart` or taller than the view.
    func revealPosition(of frame: CGRect, fromStart: Bool = false) -> UICollectionView.ScrollPosition {
        fromStart || frame.height > bounds.height - adjustedContentInset.top - adjustedContentInset.bottom ? .top : .centeredVertically
    }

    /// Where the list rests with a row at `frame` there, as far as its ends allow.
    func revealOffset(of frame: CGRect, fromStart: Bool = false) -> CGFloat {
        let insets = adjustedContentInset
        let room = bounds.height - insets.top - insets.bottom
        let offset = (revealPosition(of: frame, fromStart: fromStart) == .top ? frame.minY : frame.midY - room / 2) - insets.top
        return min(max(offset, -insets.top), endOffset)
    }

    /// Keyboard/composer layout is one change: intermediate offsets aren't reader scrolling.
    /// It never lays out the rows: it runs inside SwiftUI's update, where measuring hosted rows re-entered
    /// SwiftUI and UIKit's own layout, which trapped and hung long chats. A viewport change keeps the width, so the
    /// content size is already right; the rows follow in the next layout pass, whose `layoutSubviews` pins again.
    func updateViewport(frame: CGRect, insets: UIEdgeInsets, indicators: UIEdgeInsets) {
        guard self.frame != frame || contentInset != insets else { return }
        updatingViewport = true
        defer { updatingViewport = false }
        if following { needsViewportFollow = true }
        self.frame = frame
        contentInset = insets
        verticalScrollIndicatorInsets = indicators
        if following { pinToEnd() }
        if needsViewportFollow, window != nil { startFrames() }
    }

    func followingAfterInteraction() -> Bool {
        (following && needsViewportFollow) || endOffset - contentOffset.y < Self.nearEnd
    }

    override func layoutSubviews() {
        // Its end is where it was, so no row or keyboard moved the list off it.
        if atEnd, !scrollingToEnd, !movedByReader, endOffset == lastEnd, contentOffset.y < lastEnd - Self.nearEnd {
            scrollUndone()
        }
        super.layoutSubviews()
        followToggledRow()
        if following { pinToEnd() }
    }

    /// What the reader opens is read from its start: at the end of the chat, the list follows it down only until the
    /// row's start is at the top.
    private func followToggledRow() {
        guard let (row, height) = toggled, row.frame.height != height, !movedByReader else { return }
        let opened = row.frame.height > height
        toggled = (row, row.frame.height)
        if following { contentOffset.y = min(max(contentOffset.y, row.frame.minY - adjustedContentInset.top), endOffset) }
        // Close to the end isn't at it: brought down that last bit, what opened would lose its start under the title.
        followingChanged?(opened ? following && endOffset - contentOffset.y < 1 : followingAfterInteraction())
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { cancelScrollingToEnd() }
        else if needsViewportFollow { startFrames() }
    }

    func pinToEnd() {
        // Every caller must yield to UIKit until the drag and its rubber-band return finish.
        guard !scrollingToEnd, !movedByReader else { return }
        needsViewportFollow = false
        let end = endOffset
        lastEnd = end
        if abs(contentOffset.y - end) > 0.5 { contentOffset.y = end }
        atEnd = following
    }

    private var movedByReader: Bool { isTracking || isDragging || isDecelerating }

    /// iOS brings a message out of sight into view with this, for an assistive technology and with no finger on the list.
    /// Leaving the newest messages that way stops following as a drag does, before the next layout would go back down.
    override func setContentOffset(_ offset: CGPoint, animated: Bool) {
        let before = contentOffset.y
        // To the end is also where UIKit itself moves a list whose rows got shorter.
        let toEnd = endOffset - offset.y < Self.nearEnd
        super.setContentOffset(offset, animated: animated)
        // After it: a move that was still on its way ends first, and settles at the end.
        if following, !toEnd, offset.y < before {
            followingChanged?(false)
        } else if !following, toEnd, offset.y > before, !animated {
            // An animated move settles when it ends.
            followingChanged?(true)
        }
    }

    /// VoiceOver's three-finger swipe turns a page: iOS asks here first, then moves the list itself, past the method above.
    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        if following, direction == .up, contentOffset.y > -adjustedContentInset.top { followingChanged?(false) }
        return super.accessibilityScroll(direction)
    }

    func followingAfterScroll(from previousOffset: CGFloat) -> Bool {
        // Returning from overscroll moves upward too, but is not reading older messages.
        if endOffset - contentOffset.y < Self.nearEnd { return true }
        // Neither is pulling down past the top to refresh. Flipping here re-renders the list
        // mid-pull, and every snapshot applied during a drag snaps the pull back.
        if contentOffset.y < -adjustedContentInset.top { return following }
        if contentOffset.y < previousOffset - 0.5 { return false }
        return following
    }

    /// Called before enabling following, applying a snapshot, or updating keyboard insets.
    func prepareToScrollToEnd(animated: Bool) {
        if animated {
            scrollingToEnd = true
            // A jump can be tapped while a previous swipe is still coasting.
            if isDecelerating { setContentOffset(contentOffset, animated: false) }
        } else {
            cancelScrollingToEnd()
        }
    }

    func scrollToEnd(animated: Bool) {
        guard animated, window != nil else {
            cancelScrollingToEnd()
            return pinToEnd()
        }
        scrollingToEnd = true
        startFrames()
    }

    private func startFrames() {
        // Repeated requests retarget the existing motion; they never rewind or restart it.
        guard displayLink == nil else { return }
        motion = ConversationScrollMotion()
        lastFrame = nil
        let link = CADisplayLink(target: ConversationScrollFrames(self), selector: #selector(ConversationScrollFrames.tick(_:)))
        displayLink = link
        link.add(to: .main, forMode: .common)
    }

    /// The reader's drag moves the list: rows show under the composer again until it rests at the end.
    func beginDragging() {
        cancelScrollingToEnd()
        atEnd = false
    }

    func cancelScrollingToEnd() {
        displayLink?.invalidate()
        displayLink = nil
        lastFrame = nil
        scrollingToEnd = false
    }

    fileprivate func advance(_ link: CADisplayLink) {
        // A stationary touch has no drag-end callback. Resume viewport following once UIKit
        // releases it, without moving the content while a touch or deceleration owns it.
        if !scrollingToEnd {
            guard following, needsViewportFollow else { return cancelScrollingToEnd() }
            pinToEnd()
            if !needsViewportFollow { cancelScrollingToEnd() }
            return
        }
        guard following, !isTracking, !isDecelerating else { return cancelScrollingToEnd() }
        // Measure only the current viewport. Do not jump offscreen to pre-size estimated rows.
        layoutIfNeeded()
        let elapsed = lastFrame.map { link.timestamp - $0 } ?? (link.targetTimestamp - link.timestamp)
        lastFrame = link.timestamp
        let target = endOffset
        let next = motion.step(from: contentOffset.y, to: target, elapsed: elapsed)
        UIView.performWithoutAnimation { contentOffset.y = next }
        if motion.isSettled(at: contentOffset.y, target: endOffset) {
            cancelScrollingToEnd()
            pinToEnd()
        }
    }
}

/// The run loop retains the link, so its target must not retain the collection view.
@MainActor private final class ConversationScrollFrames: NSObject {
    private weak var view: ConversationCollectionView?

    init(_ view: ConversationCollectionView) { self.view = view }

    @objc func tick(_ link: CADisplayLink) {
        guard let view else { return link.invalidate() }
        view.advance(link)
    }
}

/// Keep tap filtering off the scroll view, which also delegates its own pan gesture.
final class ConversationBackgroundTapDelegate: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        touch.view === gestureRecognizer.view
    }
}

/// Holds the list inside the safe area and lets it reach past it by `outsets`, which become
/// its content insets: rows scroll under the bars and the composer but never get a safe area
/// of their own (a row taking one as padding near an edge would resize itself as it moves).
final class ConversationContainer: UIView {
    let list: ConversationCollectionView
    /// The safe area's size as SwiftUI gives it, not this view's bounds: the keyboard changes it and `outsets`
    /// in one update, which carries the animation, and resizes this view afterwards, with none.
    var size = CGSize.zero {
        didSet { if size != oldValue { setNeedsLayout() } }
    }
    var outsets = UIEdgeInsets.zero {
        didSet { if outsets != oldValue { setNeedsLayout() } }
    }
    /// Extra room above the rows while a pull refreshes.
    var hold: CGFloat = 0 {
        didSet { if hold != oldValue { setNeedsLayout() } }
    }

    /// The list's visible part: all of it, or only above the composer while the list is at its end.
    private let visible = UIView()

    init(list: ConversationCollectionView) {
        self.list = list
        super.init(frame: .zero)
        addSubview(list)
        visible.backgroundColor = .black
        mask = visible
        list.atEndChanged = { [weak self] in self?.layoutVisible() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override func layoutSubviews() {
        super.layoutSubviews()
        layoutViewport()
    }

    /// Places the list and its visible part from `size`, `outsets` and `hold`, without laying out the rows: safe
    /// inside SwiftUI's update and its animation (a `layoutIfNeeded()` there measured every row on screen).
    func layoutViewport() {
        let frame = CGRect(origin: .zero, size: size).inset(by: UIEdgeInsets(top: -outsets.top, left: 0, bottom: -outsets.bottom, right: 0))
        let insets = UIEdgeInsets(top: outsets.top + hold, left: 0, bottom: outsets.bottom, right: 0)
        list.updateViewport(frame: frame, insets: insets, indicators: outsets)
        layoutVisible()
    }

    /// Set inside the keyboard's or the composer's animation, the edge moves with them.
    private func layoutVisible() {
        var frame = list.frame
        if list.atEnd { frame.size.height = size.height - frame.minY }
        visible.frame = frame
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        list.frame.contains(point)
    }
}

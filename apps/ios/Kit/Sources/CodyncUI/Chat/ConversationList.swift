import CodyncKit
import SwiftUI
import UIKit

/// One row of a conversation: a message, a separator, the working indicator…
struct ConversationRow {
    let id: String
    /// The reader's own new message: the list goes back down to it.
    var isUserMessage = false
    /// A status line kept under the messages (the working indicator), not a message.
    var isStatus = false
    let content: AnyView

    init(_ id: String, isUserMessage: Bool = false, isStatus: Bool = false, @ViewBuilder content: () -> some View) {
        self.id = id
        self.isUserMessage = isUserMessage
        self.isStatus = isStatus
        self.content = AnyView(content())
    }
}

/// A row to bring to the middle of the list, or to its start when it is taller or read `fromStart`: each new `step`
/// scrolls to it again (find's next match).
struct ConversationReveal: Equatable {
    let id: String
    let step: Int
    var fromStart = false
}

extension EnvironmentValues {
    /// What a row calls right before the reader opens or closes something in it: opened, it is read from its start.
    @Entry var rowWillToggle: @MainActor () -> Void = {}
}

/// A conversation's scrolling list, in UIKit (a collection view of hosted SwiftUI rows): only
/// the rows on screen exist, and a changed row re-renders alone. It opens at the newest
/// message and follows it (`following`) as messages arrive and replies grow. Scrolling away
/// stops following, so the text being read stays put (rows going in above keep it in place);
/// scrolling back to the end resumes it. Content runs under the bars and the composer
/// (what lies outside the safe area becomes the list's insets).
struct ConversationList: View {
    let rows: [ConversationRow]
    @Binding var following: Bool
    /// Brings a row into view, leaving the newest message (find's shown match).
    var reveal: ConversationReveal?
    /// The reader scrolled up near the top: time to bring in earlier messages.
    var nearTop: (() -> Void)?
    /// Letting go of a full pull past the top: the force refresh, its indicator held until it returns.
    var refresh: (() async -> Void)?
    /// Whether the reader goes back through it (`ReadingBack`), for the row of tabs to give way.
    var readsBack: Binding<Bool>?
    /// A keyboard stands in that row's place.
    var keyboardIsUp = false
    @State private var pull = PullToRefresh()
    @Environment(\.tabRowTop) private var tabRowTop
    @Environment(\.accessibilityVoiceOverEnabled) private var hasVoiceOver

    /// Nobody, where nothing gives way: without the row, with a keyboard in its place, or with VoiceOver, for which it stays where it was heard.
    private var told: Binding<Bool>? { keyboardIsUp || tabRowTop == 0 || hasVoiceOver ? nil : readsBack }

    var body: some View {
        // The list itself stays inside the safe area (so its rows never see one) and reaches out past it. Its
        // size and insets are read in the update that changes them, so the list moves with the keyboard's own
        // animation, in step with the composer.
        GeometryReader { geometry in
            let insets = geometry.safeAreaInsets
            ConversationCollection(rows: rows, following: $following, reveal: reveal, nearTop: nearTop, refresh: refresh, pull: pull, readsBack: told,
                                   size: geometry.size, outsets: UIEdgeInsets(top: insets.top, left: 0, bottom: insets.bottom, right: 0))
        }
        .overlay(alignment: .top) {
            if refresh != nil { PullIndicator(pull: pull).padding(.top, Space.s8) }
        }
        .overlay(alignment: .bottom) {
            JumpToLatest(visible: !following && !rows.isEmpty) { following = true }.comesDown(with: readsBack)
        }
        .onChange(of: told == nil) { _, nobody in if nobody { bringTabsBack() } }
        .onDisappear(perform: bringTabsBack)
    }

    private func bringTabsBack() {
        if readsBack?.wrappedValue == true { readsBack?.wrappedValue = false }
    }
}

private struct ConversationCollection: UIViewRepresentable {
    let rows: [ConversationRow]
    @Binding var following: Bool
    let reveal: ConversationReveal?
    let nearTop: (() -> Void)?
    let refresh: (() async -> Void)?
    let pull: PullToRefresh
    let readsBack: Binding<Bool>?
    /// The safe area's size, and how far past it the list reaches: under the bars, the composer and the keyboard.
    let size: CGSize
    let outsets: UIEdgeInsets

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> ConversationContainer {
        let view = ConversationContainer(list: context.coordinator.makeView())
        context.coordinator.update(self, context: context)
        return view
    }

    func updateUIView(_ view: ConversationContainer, context: Context) {
        context.coordinator.update(self, context: context)
    }

    @MainActor final class Coordinator: NSObject, UICollectionViewDelegate {
        private var view: ConversationCollectionView!
        private var dataSource: UICollectionViewDiffableDataSource<Int, String>!
        private var contents: [String: AnyView] = [:]
        private var environment = EnvironmentValues()
        private var parent: ConversationCollection?
        /// What the list is telling `following` (it reaches the binding after the update).
        private var pending: Bool?
        private var lastReveal: ConversationReveal?
        private var lastOffset: CGFloat = 0
        private var reading = ReadingBack()
        private var reduceMotion = false
        /// The pull as last told to `pull`, read here instead of from it: the list also scrolls inside SwiftUI's
        /// update of this view, and a read of `pull` there makes each step of a pull run the update again, whose
        /// snapshot snaps the pull back.
        private var pulled: CGFloat = 0
        private var refreshing = false
        private lazy var stutter = ScrollStutterWatch { [weak self] in self?.parent?.rows.last?.isStatus == true }

        func makeView() -> ConversationCollectionView {
            let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(80))
            let group = NSCollectionLayoutGroup.vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)])
            let section = NSCollectionLayoutSection(group: group)
            section.contentInsets = NSDirectionalEdgeInsets(top: Space.s8, leading: 0, bottom: Space.s8, trailing: 0)
            let view = ConversationCollectionView(frame: .zero, collectionViewLayout: ConversationLayout(section: section))
            view.backgroundColor = .clear
            view.contentInsetAdjustmentBehavior = .never
            view.showsVerticalScrollIndicator = false
            view.showsHorizontalScrollIndicator = false
            view.alwaysBounceVertical = true
            view.keyboardDismissMode = .interactive
            view.allowsSelection = false
            view.delegate = self
            view.topEdgeEffect.style = .soft
            // Only the empty collection background; hosted rows arbitrate their own taps.
            let tap = UITapGestureRecognizer(target: view, action: #selector(ConversationCollectionView.dismissComposerKeyboard))
            tap.cancelsTouchesInView = false
            tap.delegate = view.keyboardDismissTapDelegate
            view.addGestureRecognizer(tap)

            let cell = UICollectionView.CellRegistration<UICollectionViewCell, String> { [weak self, weak view] cell, _, id in
                guard let self else { return }
                cell.backgroundConfiguration = .clear()
                cell.contentConfiguration = UIHostingConfiguration { [weak view, weak cell] in
                    ConversationCell(content: contents[id] ?? AnyView(EmptyView()))
                        .contentShape(Rectangle())
                        .onTapGesture { [weak view] in view?.dismissComposerKeyboard() }
                        .environment(\.rowWillToggle) { [weak view, weak cell] in view?.toggled = cell.map { ($0, $0.frame.height) } }
                        .environment(\.self, environment)
                        // A reused cell starts fresh (no state carried over from another row).
                        .id(id)
                }
                .margins(.all, 0)
            }
            dataSource = UICollectionViewDiffableDataSource(collectionView: view) { view, indexPath, id in
                view.dequeueConfiguredReusableCell(using: cell, for: indexPath, item: id)
            }
            view.followingChanged = { [weak self] in self?.setFollowing($0) }
            self.view = view
            return view
        }

        func update(_ parent: ConversationCollection, context: Context) {
            self.parent = parent
            environment = context.environment
            reduceMotion = context.environment.accessibilityReduceMotion
            var seen = Set<String>()
            // A repeated id would crash the data source; the first one wins.
            let rows = parent.rows.filter { seen.insert($0.id).inserted }
            contents = Dictionary(rows.map { ($0.id, $0.content) }, uniquingKeysWith: { a, _ in a })

            // Reserve the offset before any snapshot or inset update can lay out the list.
            // Otherwise enabling following pins it to the end before the animation starts.
            let old = dataSource.snapshot().itemIdentifiers
            let jump = pending == nil && parent.following && !view.following
            let change = ConversationUpdate(from: .init(ids: old, following: view.following, atEnd: view.atEnd, scrollingToEnd: view.scrollingToEnd),
                                            to: rows, jump: jump, reduceMotion: reduceMotion)
            if change.scrolls { view.prepareToScrollToEnd(animated: !reduceMotion) }
            if let pending {
                if parent.following == pending { self.pending = nil }
            } else if parent.following != view.following {
                view.following = parent.following
            }
            if change.sent { setFollowing(true) }
            if view.following { stopReading() }

            if let container = view.superview as? ConversationContainer, container.size != parent.size || container.outsets != parent.outsets {
                animate(context.transaction.animation) {
                    container.size = parent.size
                    container.outsets = parent.outsets
                    container.layoutViewport()
                }
            }

            let ids = rows.map(\.id)
            // Its cell may be another row's from here on.
            if ids != old { view.toggled = nil }
            var snapshot = NSDiffableDataSourceSnapshot<Int, String>()
            snapshot.appendSections([0])
            snapshot.appendItems(ids)
            // Rows that stay re-render with their new content (SwiftUI skips what didn't change).
            let kept = Set(old)
            snapshot.reconfigureItems(ids.filter(kept.contains))

            switch change.apply {
            case .instant:
                dataSource.apply(snapshot, animatingDifferences: false)
            case .pop:
                // New rows pop in as the list moves up to them, in one motion, slower for the reader's own message. A
                // glide down to the end, when one runs, owns the offset instead (`pinToEnd` yields to it).
                UIView.animate(change.sent ? Motion.send : Motion.arrival) {
                    self.dataSource.apply(snapshot, animatingDifferences: true)
                    self.view.layoutIfNeeded()
                    self.view.pinToEnd()
                }
            case .keepingPlace:
                applyKeepingPlace(snapshot)
            }
            if change.scrolls { view.scrollToEnd(animated: !reduceMotion) }
            reveal(parent.reveal)
        }

        private func reveal(_ reveal: ConversationReveal?) {
            guard let reveal, reveal != lastReveal, let path = dataSource.indexPath(for: reveal.id) else { return }
            lastReveal = reveal
            view.layoutIfNeeded()
            // Already where it would be brought (a row by the end can't reach the middle): nothing moves,
            // and a list at the end keeps following.
            let frame = view.layoutAttributesForItem(at: path)?.frame
            if let frame, abs(view.revealOffset(of: frame, fromStart: reveal.fromStart) - view.contentOffset.y) < 1 { return }
            view.cancelScrollingToEnd()
            setFollowing(false)
            let position = frame.map { view.revealPosition(of: $0, fromStart: reveal.fromStart) } ?? .centeredVertically
            view.scrollToItem(at: path, at: position, animated: !reduceMotion)
            if reduceMotion { settle() }
        }

        /// Rows going in or out above: the first row on screen stays where it is.
        private func applyKeepingPlace(_ snapshot: NSDiffableDataSourceSnapshot<Int, String>) {
            let anchor = view.indexPathsForVisibleItems.min().flatMap { path in
                dataSource.itemIdentifier(for: path).map { ($0, (view.layoutAttributesForItem(at: path)?.frame.minY ?? 0) - view.contentOffset.y) }
            }
            dataSource.apply(snapshot, animatingDifferences: false)
            guard !view.following, let (id, offset) = anchor, let path = dataSource.indexPath(for: id) else { return }
            view.layoutIfNeeded()
            if let frame = view.layoutAttributesForItem(at: path)?.frame {
                view.contentOffset.y = frame.minY - offset
            }
        }

        private func animate(_ animation: Animation?, _ changes: @escaping () -> Void) {
            if let animation, !reduceMotion {
                UIView.animate(animation, changes: changes)
            } else {
                changes()
            }
        }

        private func setFollowing(_ follow: Bool) {
            guard view.following != follow else { return }
            view.following = follow
            pending = follow
            // Not during SwiftUI's update of this view.
            DispatchQueue.main.async { [weak self] in self?.parent?.following = follow }
            if follow { stopReading() }
        }

        /// At its newest messages nothing gives way to the conversation any more.
        private func stopReading() {
            guard reading.isOn else { return }
            reading = ReadingBack()
            sayReading()
        }

        private func sayReading() {
            let on = reading.isOn
            DispatchQueue.main.async { [weak self] in self?.parent?.readsBack?.wrappedValue = on }
        }

        // MARK: scrolling

        func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
            view.beginDragging()
            stutter.begin(scrollView)
            lastOffset = scrollView.contentOffset.y
            // A keyboard or another page may have ended it.
            reading = ReadingBack(isOn: parent?.readsBack?.wrappedValue == true)
        }

        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            let y = scrollView.contentOffset.y
            defer { lastOffset = y }
            trackPull(scrollView)
            // Only the reader's own scrolling changes following; layout never does.
            guard !view.updatingViewport, scrollView.isTracking || scrollView.isDecelerating else { return }
            setFollowing(view.followingAfterScroll(from: lastOffset))
            if !view.following, parent?.readsBack != nil {
                let was = reading.isOn
                reading.move(to: y, start: -view.adjustedContentInset.top, end: view.endOffset)
                if reading.isOn != was { sayReading() }
            }
            if !view.following, y + scrollView.adjustedContentInset.top < scrollView.bounds.height / 2 {
                parent?.nearTop?()
            }
        }

        func scrollViewWillEndDragging(_ scrollView: UIScrollView, withVelocity velocity: CGPoint,
                                       targetContentOffset: UnsafeMutablePointer<CGPoint>) {
            guard let parent, let refresh = parent.refresh, pulled >= 1, !refreshing,
                  let container = view.superview as? ConversationContainer else { return }
            // The chat eases back to just below the indicator and stays there while it turns. UIKit's
            // own bounce would fight the new inset (and snapshots applied meanwhile clamp it), so it's
            // stopped and the chat is moved here instead.
            targetContentOffset.pointee = scrollView.contentOffset
            refreshing = true
            parent.pull.refreshing = true
            container.hold = PullToRefresh.hold
            container.layoutIfNeeded()
            DispatchQueue.main.async { [self] in
                view.setContentOffset(view.contentOffset, animated: false)
                animate(PullToRefresh.settle) { [view] in
                    guard let view else { return }
                    view.contentOffset.y = -view.adjustedContentInset.top
                }
                settle()
            }
            Task { await finishRefresh(refresh, pull: parent.pull, container: container) }
        }

        func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
            // Past the top isn't a resting place: the bounce (or a refresh) settles it.
            if !decelerate, scrollView.contentOffset.y >= -scrollView.adjustedContentInset.top { settle() }
        }

        func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
            settle()
        }

        func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
            settle()
        }

        /// Long enough to read as a refresh even when the link comes back at once; then the chat
        /// eases back up instead of jumping.
        private func finishRefresh(_ refresh: () async -> Void, pull: PullToRefresh, container: ConversationContainer) async {
            let start = ContinuousClock.now
            await refresh()
            try? await Task.sleep(until: start + .milliseconds(600))
            refreshing = false
            pulled = 0
            pull.refreshing = false
            pull.progress = 0
            animate(PullToRefresh.settle) { [view] in
                container.hold = 0
                container.layoutIfNeeded()
                guard let view else { return }
                let top = -view.adjustedContentInset.top
                if view.contentOffset.y < top { view.contentOffset.y = top }
            }
            settle()
        }

        /// The ring follows the pull past the top; a tap of feedback says letting go will refresh.
        private func trackPull(_ scrollView: UIScrollView) {
            guard let pull = parent?.pull, parent?.refresh != nil, !refreshing else { return }
            let distance = -(scrollView.contentOffset.y + scrollView.adjustedContentInset.top)
            let progress = min(max(distance / PullToRefresh.distance, 0), 1)
            guard progress != pulled else { return }
            if progress == 1, scrollView.isTracking { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
            pulled = progress
            pull.progress = progress
        }

        /// The list stopped moving (the reader's scrolling, a row brought into view): resting at the end follows again;
        /// anywhere else stays put.
        private func settle() {
            setFollowing(view.followingAfterInteraction())
            if view.following { view.pinToEnd() }
        }
    }
}

/// A row going in rises into place from slightly below and smaller (Grok Bot's message pop).
private final class ConversationLayout: UICollectionViewCompositionalLayout {
    private var inserted = Set<IndexPath>()

    override func prepare(forCollectionViewUpdates updateItems: [UICollectionViewUpdateItem]) {
        super.prepare(forCollectionViewUpdates: updateItems)
        inserted = Set(updateItems.filter { $0.updateAction == .insert }.compactMap(\.indexPathAfterUpdate))
    }

    override func finalizeCollectionViewUpdates() {
        super.finalizeCollectionViewUpdates()
        inserted = []
    }

    override func initialLayoutAttributesForAppearingItem(at itemIndexPath: IndexPath) -> UICollectionViewLayoutAttributes? {
        let attributes = super.initialLayoutAttributesForAppearingItem(at: itemIndexPath)
        guard inserted.contains(itemIndexPath), let attributes = attributes?.copy() as? UICollectionViewLayoutAttributes
        else { return attributes }
        attributes.alpha = 0
        attributes.transform = CGAffineTransform(translationX: 0, y: 12).scaledBy(x: 0.94, y: 0.94)
        return attributes
    }
}

private struct ConversationCell: View {
    let content: AnyView

    var body: some View {
        content
            // Never less than its words take: given just their height, a rounding error was enough for a text to give up a line.
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, Space.s16)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Scrolled away from the newest messages: a round button back down to them.
struct JumpToLatest: View {
    let visible: Bool
    let action: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            if visible {
                Button(L10n.tr("Jump to latest"), systemImage: "arrow.down", action: action)
                    .labelStyle(.iconOnly)
                    // design-value-ok: its symbol's size, the only thing it shows
                    .font(.system(size: 18, weight: .medium))
                    .controlSize(.large)
                    .buttonStyle(.glass)
                    .buttonBorderShape(.circle)
                    .help(L10n.tr("Jump to latest"))
                    .padding(.bottom, Space.s10)
                    .transition(.scale(scale: 0.8).combined(with: .opacity))
            }
        }
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: visible)
    }
}

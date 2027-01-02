package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.scrollBy
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.design.*
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** What a row calls right before the reader opens or closes something in it: opened, it is read from its start. */
internal val LocalRowWillToggle = compositionLocalOf<() -> Unit> { {} }

/**
 * A conversation's scrolling list (iOS `ConversationList`): it opens at the newest message (then `onOpened`) and follows
 * it as messages arrive (the last of `rows`, `rev`, `working`) or load above (the first) until the reader scrolls away;
 * then a round button leads back down. The reader's own new message always brings it back down. `content` wraps each
 * message row in [RowIn] with the [Arrivals] it gets, so new ones pop in. With `refresh`, a pull past the top runs it,
 * its indicator at `indicatorTop`. `reading` hears the reader go back, for what gives way to that.
 */
@Composable internal fun ConversationList(list: LazyListState, rows: List<ArrivingRow>, rev: Long?, working: Boolean, padding: PaddingValues,
    refresh: (suspend () -> Unit)? = null, indicatorTop: Dp = 0.dp, reveal: ConversationReveal? = null, reading: ReadingBack? = null, onOpened: () -> Unit = {},
    content: LazyListScope.(Arrivals) -> Unit) {
    val bottom = padding.calculateBottomPadding()
    val newest = rows.lastOrNull()
    var opened by remember { mutableStateOf(false) }
    val arrivals = remember { Arrivals() }
    val follow = rememberFollowing(list, rows.firstOrNull()?.id, newest?.id, rev, working, bottom, { opened = true; onOpened() },
        sent = arrivals.sent(rows, opened), mine = newest?.mine == true)
    WatchScrollStutter(list, { follow.touched }, working)
    // Before the rows compose, so a new one starts its pop from the first frame.
    arrivals.update(rows, follow.following, opened)
    // Find's shown match: its row a third of the way down, leaving the newest message; where a round begins, at the top. Keyed on the row, not its index,
    // so earlier messages loading above don't scroll back to it.
    LaunchedEffect(reveal?.id, reveal?.step) {
        val row = reveal ?: return@LaunchedEffect
        follow.following = false
        val layout = list.layoutInfo
        list.animateScrollToItem(row.index, if (row.atTop) 0 else -(layout.viewportEndOffset - layout.viewportStartOffset) / 3)
        // A row by the end leaves the list at the end: it follows again, as on iOS.
        follow.following = !list.canScrollForward
    }
    // What gave way is back under a keyboard, at the newest message, and once the list or its tab is no longer in front. TalkBack keeps it there.
    val told = reading.takeIf { LocalTabShown.current && !keyboardUp() && !screenReaderOn() }
    DisposableEffect(told) { onDispose { told?.stop() } }
    LaunchedEffect(told, follow.following) { if (follow.following) told?.stop() }
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    // Child controls consume their taps; only a plain conversation tap clears the composer.
    Box(Modifier.fillMaxSize().pointerInput(focus) {
        detectTapGestures { focus.clearFocus() }
    }) {
        // TalkBack and Switch Access scroll with this action, no finger on the list: following ends and resumes as with a drag.
        val scrolled = Modifier.semantics {
            scrollBy { _, y ->
                scope.launch {
                    if (y < 0) follow.following = false
                    list.animateScrollBy(y)
                    follow.following = !list.canScrollForward
                }
                true
            }
        }
        // At the end ([Follow.atEnd]) new content rises from the composer's edge (iOS `ConversationContainer`); scrolled
        // away, rows show under the composer again.
        val clipped = scrolled.then(if (told == null) Modifier else Modifier.tells(told, list)).fillMaxSize().drawWithContent {
            if (follow.atEnd) clipRect(bottom = size.height - bottom.toPx()) { this@drawWithContent.drawContent() }
            else drawContent()
        }
        CompositionLocalProvider(LocalRowWillToggle provides { follow.toggled = true }) {
            if (refresh == null) LazyColumn(clipped, state = list, contentPadding = padding) { content(arrivals) }
            else PullToRefresh(refresh, Modifier.fillMaxSize(), indicatorTop) {
                LazyColumn(clipped, state = list, contentPadding = padding) { content(arrivals) }
            }
        }
        // 10 above the composer, as on iOS: the list already keeps 8 under its last row.
        val jump: suspend () -> Unit = {
            follow.jumpBack()
            list.scrollToEnd(animated = true)
        }
        JumpToLatest(!follow.following && newest != null, Modifier.align(Alignment.BottomCenter).comesDown(reading).padding(bottom = bottom + Space.s2)) { scope.launch { jump() } }
        // A conversation starts at its newest message.
        ReturnsToStart(jump)
    }
}

/** Tells [reading] how the reader moves [list], with their finger or its fling: a jump, or TalkBack's scroll, doesn't pass here. */
@Composable private fun Modifier.tells(reading: ReadingBack, list: LazyListState): Modifier {
    val density = LocalDensity.current
    return nestedScroll(remember(reading, list, density) {
        object : NestedScrollConnection {
            private var was = place()

            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                was = place()
                return Offset.Zero
            }

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                // Long code in a row scrolls by itself, and the list stays.
                if (place() != was) with(density) { reading.move(-consumed.y.toDp().value, list.toEnd()?.toDp()?.value ?: Float.POSITIVE_INFINITY) }
                return Offset.Zero
            }

            private fun place() = list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset
        }
    })
}

/** A row ([id], now at [index]) to bring into view: each new [step] scrolls to it again (find's next match).
 *  [atTop]: it is read on from there, so it goes to the top. */
internal data class ConversationReveal(val id: String, val index: Int, val step: Int, val atTop: Boolean = false)

/** Whether a conversation's list stays on its newest message ([rememberFollowing]), and whether it rests there now. */
internal class Follow {
    /** On the newest message until the reader scrolls away; scrolling back down follows again. */
    var following by mutableStateOf(true)
    /** The reader's drag and its fling, until it settles: a new step never pulls it back down meanwhile. */
    var touched by mutableStateOf(false)
    /** The reader just opened or closed something in a row: until the chat itself changes, the newest row resizing is that. */
    var toggled = false
    /** A jump back down, until it reaches the end: what lies under the composer on the way shows as it scrolls past. */
    private var landing by mutableStateOf(false)
    val follows get() = following && !touched
    /**
     * Following and brought to the end (iOS `ConversationCollectionView.atEnd`): a row going in or growing there is laid
     * out under the composer before the list moves up to it, so only the part above the composer shows.
     */
    val atEnd get() = follows && !landing

    fun jumpBack() {
        following = true
        landing = true
    }

    /** A jump on its way down that is over: it reached the end ([atBottom]) or the reader took over. */
    fun landed(atBottom: Boolean) = landing && (atBottom || !follows)

    fun land() {
        landing = false
    }
}

/**
 * Opens [list] at the newest message and keeps it there as it changes, until the reader scrolls away; [sent] (the reader
 * just sent the newest message, [Arrivals.sent]) brings it back down. While the newest is the reader's own ([mine]),
 * the glide down takes as long as its pop.
 */
@Composable internal fun rememberFollowing(list: LazyListState, first: String?, last: String?, rev: Long?, working: Boolean, bottom: Dp,
    onOpened: () -> Unit = {}, sent: Boolean = false, mine: Boolean = false): Follow {
    val follow = remember { Follow() }
    LaunchedEffect(list) {
        // Only the reader's own scroll decides: new content arriving (even while Codync is in the background) keeps the follow.
        launch { list.interactionSource.interactions.collect { if (it is DragInteraction.Start) follow.touched = true } }
        snapshotFlow { list.isScrollInProgress }.collect { scrolling ->
            if (!scrolling && follow.touched) { follow.touched = false; follow.following = !list.canScrollForward }
        }
    }
    // Tied to reaching the end, not to the jump's glide: a new message's glide can take over from it on the way.
    LaunchedEffect(list) {
        snapshotFlow { follow.landed(atBottom = !list.canScrollForward) }.collect { if (it) follow.land() }
    }
    LaunchedEffect(Unit) {
        snapshotFlow { list.layoutInfo.totalItemsCount }.first { it > 0 }
        list.scrollToEnd(animated = false)
        onOpened()
    }
    // The working steps can grow without a new chat entry. Follow their measured size,
    // not its offset (scrolling itself changes offsets), and always yield to the reader.
    LaunchedEffect(list) {
        var newest: Any? = null
        snapshotFlow {
            val layout = list.layoutInfo
            layout.visibleItemsInfo.lastOrNull()?.takeIf { it.index == layout.totalItemsCount - 1 }
                ?.let { Triple(it.key, it.size, layout.viewportEndOffset - layout.viewportStartOffset) }
        }.collect { size ->
            if (size == null) return@collect
            // Only a row growing (or the viewport changing) snaps. A new last row is the glide's below: snapping to
            // it here made the rows jump up with no motion.
            val grew = size.first == newest
            newest = size.first
            when {
                !grew || follow.touched -> {}
                // What the reader opened is read from its row's start: longer than the room, the list stays there.
                follow.following && follow.toggled && list.newestOutgrowsRoom() -> { follow.following = false; list.requestScrollToNewestStart() }
                follow.following -> list.scrollToEnd(animated = false)
                // Closed again, the list is back at its end.
                follow.toggled && !list.canScrollForward -> follow.following = true
            }
        }
    }
    // Rows loaded above (an opened chat's window replacing its preview: hundreds of them) land past where the list looks
    // for the row it showed, so it would keep that row's index instead, far up the conversation: back to the newest. A new
    // message that also moves the oldest row out of a long chat's window glides in instead (below).
    val seen = remember { arrayOf(first, last) }
    val loadedAbove = first != seen[0] && last == seen[1]
    SideEffect { seen[0] = first; seen[1] = last }
    // A new message: glide down to it. Sending always brings the list back down, unless a drag holds it.
    LaunchedEffect(last, rev, working) {
        follow.toggled = false
        if (sent && !follow.following && !follow.touched) follow.jumpBack()
        if (!follow.follows) return@LaunchedEffect
        // A frame first, so the new row is laid out and the glide knows how far it goes.
        withFrameNanos {}
        list.scrollToEnd(animated = true, if (mine) Motion.send() else spring())
    }
    LaunchedEffect(first) {
        if (loadedAbove && follow.follows) list.scrollToEnd(animated = false)
    }
    // The box growing (keyboard, more lines) changes on every frame of the keyboard's own animation: ask for the end as
    // the composition is applied, for the layout that follows (a LaunchedEffect would run after it). A glide would
    // start over on each frame and only arrive once the keyboard has stopped.
    // ponytail: one frame behind the composer, whose height is measured a frame earlier; move the list by the
    // keyboard inset in the layout phase if that ever shows.
    DisposableEffect(bottom) {
        if (follow.follows) list.requestScrollToEnd()
        onDispose {}
    }
    return follow
}

private suspend fun LazyListState.scrollToEnd(animated: Boolean, spec: AnimationSpec<Float> = spring()) {
    val count = layoutInfo.totalItemsCount
    if (count == 0) return
    if (animated) {
        // Glide the rest of the way down: a last item taller than the viewport would otherwise scroll back up to its top.
        val left = toEnd()
        if (left == null) animateScrollToItem(count - 1) else animateScrollBy(left.toFloat(), spec)
    }
    // Asked of the next layout, not scrolled now: what calls this can resume while a layout still runs (a change to the
    // list's own layout), and a scroll then would measure the list again inside it.
    requestScrollToEnd()
}

/** How far the list is from its end, in px; null while its last row isn't laid out. */
private fun LazyListState.toEnd(): Int? = layoutInfo.run {
    visibleItemsInfo.lastOrNull()?.takeIf { it.index == totalItemsCount - 1 }?.let { (it.offset + it.size + afterContentPadding - viewportEndOffset).coerceAtLeast(0) }
}

/** [scrollToEnd] without a glide or a suspension: it lands in the layout that follows. */
private fun LazyListState.requestScrollToEnd() {
    val count = layoutInfo.totalItemsCount
    if (count > 0) requestScrollToItem(count - 1, Int.MAX_VALUE)
}

/** Whether the newest row is taller than what shows between the title and the composer. */
private fun LazyListState.newestOutgrowsRoom() = layoutInfo.run { (visibleItemsInfo.lastOrNull()?.size ?: 0) > viewportEndOffset - afterContentPadding }

/** The newest row's start comes to the top, unless it is past it already. */
private fun LazyListState.requestScrollToNewestStart() {
    layoutInfo.visibleItemsInfo.lastOrNull()?.takeIf { it.offset > 0 }?.let { requestScrollToItem(it.index) }
}

/** Scrolled away from the newest messages: a round button back down to them. */
@Composable private fun JumpToLatest(visible: Boolean, modifier: Modifier, action: () -> Unit) {
    AnimatedVisibility(visible, modifier, enter = fadeIn(Motion.layout()) + scaleIn(Motion.layout(), initialScale = 0.8f),
        exit = fadeOut(Motion.layout()) + scaleOut(Motion.layout(), targetScale = 0.8f)) {
        Box(Modifier.shadow(8.dp, CircleShape).background(Palette.surface, CircleShape)) {
            IconButton("Jump to latest", "arrow.down", action = action)
        }
    }
}

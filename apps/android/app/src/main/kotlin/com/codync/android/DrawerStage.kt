package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.absolutePadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.addOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import com.codync.android.design.LocalStandsStill
import com.codync.android.design.LocalSwipeKeeper
import com.codync.android.design.LocalTabShown
import com.codync.android.design.Palette
import com.codync.android.design.SwipeKeeper
import com.codync.android.design.tr
import com.kyant.shapes.UnevenRoundedRectangle
import kotlin.math.roundToInt

/** What TalkBack calls the list as it comes, and the button to it. */
internal val DrawerList.title: String get() = when (this) {
    DrawerList.Bots -> "Bot list"
    DrawerList.Threads -> "Thread list"
}

/** The drawer or another page lies over the page this is in: what comes to a chat there isn't read yet (iOS `standsAside`). */
internal val LocalStandsAside = compositionLocalOf { false }

/**
 * The [drawer] under a tab's [page], which moves aside as a whole (iOS `DrawerStage`), and its two lists: [bots], and once they have been
 * asked for [threads]; in a wide window the page beside the list. [swipes]: whether a swipe on the page opens it. All are placed anew at
 * each step, not moved by a layer: a menu opens where its row was placed last.
 */
@Composable internal fun DrawerStage(drawer: Drawer, swipes: Boolean, bots: @Composable () -> Unit, threads: @Composable () -> Unit, page: @Composable () -> Unit) {
    val density = LocalDensity.current
    val focus = LocalFocusManager.current
    val keeper = remember { SwipeKeeper() }
    // Clipped, so TalkBack and the tests find the button over the rest of the page where that shows.
    Box(Modifier.fillMaxSize().clipToBounds().background(Palette.background)
        .onSizeChanged { with(density) { drawer.fit(it.width.toFloat(), Drawer.width(it.width.toDp()).toPx(), Drawer.stands(it.toSize().toDpSize())) } }
        .movedBySwipes(drawer, keeper, swipes && !drawer.stands), contentAlignment = AbsoluteAlignment.TopLeft) {
        DrawerPanel(drawer, DrawerList.Bots, bots)
        if (drawer.listsThreads) DrawerPanel(drawer, DrawerList.Threads, threads)
        Box(Modifier.fillMaxSize().absolutePadding(left = if (drawer.stands) Drawer.WIDTH else 0.dp).absoluteOffset { IntOffset(drawer.x.roundToInt(), 0) }) {
            Box(Modifier.fillMaxSize().readOut(!drawer.isShown)) { CompositionLocalProvider(LocalSwipeKeeper provides keeper, LocalStandsAside provides drawer.isShown, content = page) }
            if (drawer.isShown) PageEdge(drawer)
            if (drawer.stands) Box(Modifier.fillMaxHeight().width(0.5.dp).background(Palette.border))
        }
    }
    if (drawer.isOpen) {
        // Put in as it opens: Back asks a menu or a search opened over the list first, then this, then the page.
        BackHandler { drawer.close() }
        LaunchedEffect(Unit) { focus.clearFocus() }
    }
    // Its list was told by then (`LocalTabShown`).
    if (drawer.isLeft) LaunchedEffect(Unit) { drawer.isLeft = false }
}

/** One of the lists, which stays alive behind the other. What opens over it closes with it. */
@Composable private fun DrawerPanel(drawer: Drawer, list: DrawerList, content: @Composable () -> Unit) {
    val called = tr(list.title)
    val inFront = drawer.shows(list) && (drawer.isOpen || drawer.stands)
    CompositionLocalProvider(LocalStandsStill provides !drawer.shows(list), LocalTabShown provides (inFront && !drawer.isLeft)) {
        Box(Modifier.underPage(drawer, list).readOut(inFront).semantics { paneTitle = called }) { content() }
    }
}

/** The room of [shown], as wide as the drawer: it comes in from a little to the left with the page, and is laid aside while none of it shows. */
private fun Modifier.underPage(drawer: Drawer, shown: DrawerList) = layout { measurable, room ->
    val width = if (drawer.fillsScreen && !drawer.stands) room.maxWidth else Drawer.width(room.maxWidth.toDp()).roundToPx()
    val list = measurable.measure(Constraints.fixed(width, room.maxHeight))
    layout(width, room.maxHeight) {
        if (drawer.shows(shown)) list.placeWithLayer(((drawer.progress - 1f) * 34.dp.toPx()).roundToInt(), 0)
    }
}

/** TalkBack reads the open drawer or the page, both only where they stand side by side, and the page only in its place: what it finds on the way is
 *  somewhere else by then. */
private fun Modifier.readOut(heard: Boolean) = if (heard) this else clearAndSetSemantics {}

/** Close to the phone's own corners. */
private val ROUND = 50.dp

/**
 * What tells the page from the drawer beside it: a veil over it, round at its left corners, a line along them and the drawer's own
 * color outside. No shadow: it would be drawn again at every step. The page itself isn't clipped, its glass would be drawn anew.
 */
@Composable private fun BoxScope.PageEdge(drawer: Drawer) {
    val ground = Palette.background
    val veil = Palette.fieldStrong
    val line = Palette.border
    Box(Modifier.matchParentSize().drawWithCache {
        fun page(size: Size) = Path().apply { addOutline(UnevenRoundedRectangle(topStart = ROUND, bottomStart = ROUND).createOutline(size, LayoutDirection.Ltr, this@drawWithCache)) }
        val page = page(size)
        val left = Path().apply { addRect(Rect(Offset.Zero, Size(2 * ROUND.toPx(), size.height))) }
        val corners = Path.combine(PathOperation.Difference, left, page)
        val along = Stroke(1.dp.toPx())
        // Inside the page: of one the list has pushed off the screen, none is left at the screen's edge.
        val inside = page(Size(size.width - along.width, size.height - along.width)).apply { translate(Offset(along.width / 2, along.width / 2)) }
        onDrawBehind {
            drawPath(corners, ground)
            drawPath(page, veil, drawer.progress)
            drawPath(inside, line, drawer.progress, along)
        }
    })
    // On its way back the page has its own taps again.
    if (drawer.isOpen) {
        val label = tr("Close")
        Box(Modifier.matchParentSize().clickable(remember { MutableInteractionSource() }, null, role = Role.Button) { drawer.close() }
            .semantics { contentDescription = label; testTagsAsResourceId = true }.testTag("close-drawer"))
    }
}

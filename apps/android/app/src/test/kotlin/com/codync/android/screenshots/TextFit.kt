package com.codync.android.screenshots

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.LayoutInfo
import androidx.compose.ui.layout.ModifierInfo
import androidx.compose.ui.platform.InspectableValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.isSpecified
import com.codync.android.design.AppLanguage
import kotlin.math.max
import kotlin.math.min

/** A phone [width] dp wide, with the system's text at [scale] and the app in [language]. */
internal data class Look(val width: Int, val scale: Float = 1f, val language: AppLanguage = AppLanguage.En) {
    override fun toString() = "$width wide, text ×$scale, ${language.stored}"
}

/** Where a text has the least room: the narrowest phone, the largest text, and the languages with the longest words. */
internal val LOOKS = listOf(Look(412), Look(360), Look(360, 1.3f, AppLanguage.De), Look(360, 2f), Look(320), Look(320, 1.3f, AppLanguage.Ru))

/**
 * What is wrong with how the texts of this screen lie in their boxes; nothing when all is right. The rules are the desktop's
 * (apps/desktop/e2e/screenshots/text-fit.ts), read from Compose's own layout. A text may not
 *
 * - stick out of a box with a fill or a line of its own (a pill, a card, a button);
 * - lie over another text, an icon or a button;
 * - be cut anywhere but in an "…", nor down to the "…" alone, nor at all when the app itself says it ([own], its phrases,
 *   [counted]), but for the hint in an empty field, which is gone with the first letter;
 * - run down a column a few letters wide;
 *
 * and an icon or a switch may not be squeezed under the size it was given. What scrolls is measured whole, in view or not. What is
 * `unbounded` in height (a folded message, a menu's copy of a row) shows a part on purpose, and so does a page beside the open drawer.
 */
internal fun ComposeTestRule.textProblems(own: Set<String>): List<String> {
    val said = onAllNodes(SemanticsMatcher("anything") { true }, useUnmergedTree = true).fetchSemanticsNodes().groupBy { it.layoutInfo }
    return said.keys.map { it.root }.distinct().flatMap { TextFit(it, said, own).problems() }.distinct()
}

/** Words with each number in them as 0, and a phrase's gaps too: "2 connected" is the phrase "%d connected". */
internal fun counted(words: String) = words.replace(NUMBER, "0")

private val NUMBER = Regex("""\{\w+\}|%(\d+\$)?[@d]|\d+([.,]\d+)*""")

private val LayoutInfo.root: LayoutInfo get() = parentInfo?.root ?: this

private class TextFit(private val root: LayoutInfo, private val said: Map<LayoutInfo, List<SemanticsNode>>, private val own: Set<String>) {
    private enum class Kind { Text, Picture, Button }
    /** Something to read or to touch, where it shows; [turn] is when it is drawn, [within] what it lies in. */
    private class Piece(val what: String, val kind: Kind, val box: Rect, val turn: Int, val within: Within, val info: LayoutInfo)
    /** A box that can be seen; nothing under a [solid] one shows through. */
    private class Fill(val box: Rect, val solid: Boolean, val turn: Int, val within: Within)
    /** What scrolls: its [content], which shows across the axis only within [view]. */
    private class Scroller(val content: LayoutCoordinates, val vertical: Boolean, val view: Rect, val outer: Scroller?)
    private class Within(val nodes: List<LayoutInfo> = emptyList(), val fills: List<Fill> = emptyList(), val scroller: Scroller? = null)

    /** The [Look]'s, which only the app's own nodes have. */
    private val density = said.keys.filter { it.root === root }.maxOf { it.density.density }
    private val window = Rect(0f, 0f, root.width.toFloat(), root.height.toFloat())
    private val slack = SLACK * density
    private val pieces = mutableListOf<Piece>()
    private val fills = mutableListOf<Fill>()
    private val found = mutableListOf<Pair<Piece, String>>()
    private var turns = 0

    fun problems(): List<String> {
        walk(root, Within())
        val shown = found.filterNot { (piece, _) -> covered(piece) }.map { (piece, problem) -> "${piece.what} $problem" }
        return shown + overlaps()
    }

    private fun walk(info: LayoutInfo, within: Within) {
        if (!info.isPlaced || !info.isAttached || info.isTransparent) return
        // A page that has made room for the drawer shows an edge, under a veil.
        if (info.width >= root.width && whole(info.coordinates).left > slack) return
        val turn = turns++
        var here = Within(within.nodes + info, within.fills, within.scroller)
        val modifiers = info.getModifierInfo()
        val own = mutableListOf<Fill>()
        for (modifier in modifiers) {
            val scrolls = modifier.name in SCROLLS && here.scroller?.content != info.coordinates
            if (scrolls) here = Within(here.nodes, here.fills, scroller(info, modifier, here.scroller))
            val solid = modifier.fill() ?: continue
            val fill = Fill(shown(modifier.coordinates, here.scroller), solid, turn, here)
            if (!shows(fill.box)) continue
            fills += fill
            own += fill
            here = Within(here.nodes, here.fills + fill, here.scroller)
        }
        val node = said[info].orEmpty()
        val text = node.firstNotNullOfOrNull { it.layout() }
        if (text != null) text(info, node.first(), text, turn, here)
        val button = own.isNotEmpty() && node.any { SemanticsActions.OnClick in it.config } && own.first().box.height < BUTTON * density
        val picture = text == null && info.children.isEmpty() && modifiers.any { it.name in DRAWN }
        if (button || picture) {
            val box = if (button) own.first().box else shown(info.coordinates, here.scroller)
            val what = "the ${if (button) "button" else "icon"} ${name(here.nodes)}"
            val piece = Piece(what, if (button) Kind.Button else Kind.Picture, box, turn, here, info)
            if (shows(box) && max(box.width, box.height) < BUTTON * density * 4) {
                pieces += piece
            }
        }
        val given = modifiers.firstNotNullOfOrNull { it.givenSize() }
        if (given != null && given < BUTTON && info.width / density < given - SLACK) {
            val piece = Piece("the control ${name(here.nodes)}", Kind.Picture, whole(info.coordinates), turn, here, info)
            found += piece to "is squeezed from ${given.short()} to ${(info.width / density).short()}"
        }
        info.children.forEach { walk(it, here) }
    }

    private fun text(info: LayoutInfo, node: SemanticsNode, text: TextLayoutResult, turn: Int, within: Within) {
        val words = text.layoutInput.text.text
        if (words.isBlank()) return
        val what = "\"${words.replace(Regex("\\s+"), " ").trim().let { if (it.length > 48) it.take(45) + "…" else it }}\""
        val full = whole(info.coordinates)
        val view = shown(info.coordinates, within.scroller)
        if (info.width == 0) found += Piece(what, Kind.Text, view, turn, within, info) to "has no room at all"
        if (!shows(view)) return
        val field = SemanticsProperties.EditableText in node.config
        val hint = !field && within.nodes.any { outer -> said[outer].orEmpty().any { SemanticsProperties.EditableText in it.config } }
        val part = within.nodes.any { outer -> outer.getModifierInfo().any { it.name == "wrapContentHeight" && it.value("unbounded") == true } }
        // Less than 1 where a screen is drawn small on another one (the phone on the status page).
        val zoom = full.width / info.width
        val size = with(text.layoutInput.density) { text.layoutInput.style.fontSize.toPx() } * zoom
        // The layout a text tells of is as wide as it could have been; the one it draws, only as wide as its words.
        val aside = max(0f, text.multiParagraph.width - text.size.width) * when (text.layoutInput.style.textAlign) {
            TextAlign.Center -> 0.5f
            TextAlign.End, TextAlign.Right -> 1f
            else -> 0f
        }
        val lines = (0 until text.lineCount).map { line ->
            val sides = listOf(text.getLineLeft(line), text.getLineRight(line)).map { full.left + (it - aside) * zoom }
            Rect(sides.min(), full.top + text.getLineTop(line) * zoom, sides.max(), full.top + text.getLineBottom(line) * zoom)
        }
        val ends = (0 until text.lineCount).any(text::isLineEllipsized)
        fun says(line: Rect, problem: String) { found += Piece(what, Kind.Text, line, turn, within, info) to problem }
        if (!field) {
            if (text.multiParagraph.didExceedMaxLines && !ends) says(lines.last(), "loses its end without an \"…\"")
            for (line in lines) {
                val over = line.right - full.right
                val box = if (ends) line.copy(right = min(line.right, full.right)) else line
                if (!ends && over > slack) says(line, "is wider than its room by ${(over / density).short()}")
                val cut = box.intersect(view)
                if (!shows(cut)) continue
                if (box.width - cut.width > slack && over <= slack) says(line, "is cut off by ${((box.width - cut.width) / density).short()}")
                if (!part && cut.height < box.height * (1 - FREE_LINE) - slack) says(line, "is cut off by ${((box.height - cut.height) / density).short()} from below or above")
            }
            // Of the largest text no phone holds that many letters: there two fifths of its width will do.
            val column = min(size * COLUMN_WIDTH, window.width * COLUMN_SHARE)
            if (!ends && lines.size >= COLUMN_LINES && lines.maxOf { it.width } < column) says(lines.first(), "runs down a column ${(lines.maxOf { it.width } / density).short()} wide")
            if (ends && !hint && counted(words.trim()) in own) says(lines.last(), "is the app's own and ends in \"…\"")
            if (ends && view.width < size * 1.2f) says(view, "has no room but for its \"…\", ${(view.width / density).short()} wide")
        }
        for (line in lines) {
            val box = (if (ends || field) line.intersect(full) else line).intersect(view)
            if (!shows(box)) continue
            val piece = Piece(what, Kind.Text, box, turn, within, info)
            pieces += piece
            for (fill in within.fills) {
                val across = max(fill.box.left - box.left, box.right - fill.box.right)
                val down = max(fill.box.top - box.top, box.bottom - fill.box.bottom)
                val between = generateSequence(within.scroller) { it.outer }.takeWhile { it !== fill.within.scroller }.toList()
                if (across > slack && between.all { it.vertical }) { found += piece to "sticks out of its box by ${(across / density).short()}"; break }
                if (down > line.height * FREE_LINE && between.none { it.vertical }) { found += piece to "sticks out of its box by ${(down / density).short()}, above or below"; break }
            }
        }
    }

    /** What lies over something else, or half of it. */
    private fun overlaps(): List<String> {
        val down = pieces.map { it to it.letters() }.sortedBy { (_, box) -> box.top }
        val problems = mutableListOf<String>()
        for ((index, one) in down.withIndex()) for (next in index + 1 until down.size) {
            val (a, first) = one
            val (b, second) = down[next]
            if (second.top >= first.bottom) break
            if (a.kind == Kind.Picture && b.kind == Kind.Picture || a.within.scroller !== b.within.scroller || a.info in b.within.nodes || b.info in a.within.nodes || apart(a, b)) continue
            val over = first.intersect(second)
            if (shows(over) && !covered(a) && !covered(b)) problems += "${a.what} lies over ${b.what} by ${(over.width / density).short()}"
        }
        return problems
    }

    /** Whether one lies in a page, a sheet or a menu over the other's: both fill the window and lie in the overlays' own box (OverlayRoot), the root's only child. */
    private fun apart(a: Piece, b: Piece) = a.within.nodes.zip(b.within.nodes).indexOfFirst { (one, other) -> one !== other } == LAYERS

    private fun covered(piece: Piece) = fills.any {
        it.solid && it.turn > piece.turn && it.within.scroller === piece.within.scroller && piece.info !in it.within.nodes && it.box.holds(piece.box)
    }

    private fun Rect.holds(other: Rect) = left <= other.left + slack && top <= other.top + slack && right >= other.right - slack && bottom >= other.bottom - slack
    private fun shows(box: Rect) = !box.isEmpty && box.width > slack && box.height > slack
    private fun Piece.letters() = if (kind == Kind.Text) box.copy(top = box.top + box.height * FREE_LINE, bottom = box.bottom - box.height * FREE_LINE) else box

    private fun name(nodes: List<LayoutInfo>) = nodes.asReversed().take(3).firstNotNullOfOrNull { info ->
        said[info].orEmpty().firstNotNullOfOrNull { it.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString(" ") }
    } ?: "without a name"

    private fun scroller(info: LayoutInfo, modifier: ModifierInfo, outer: Scroller?): Scroller {
        val config = said[info].orEmpty().map { it.config }
        fun has(key: SemanticsPropertyKey<*>) = config.any { key in it }
        val vertical = has(SemanticsProperties.VerticalScrollAxisRange) || !has(SemanticsProperties.HorizontalScrollAxisRange) && modifier.value("orientation")?.toString() != "Horizontal"
        return Scroller(info.coordinates, vertical, shown(modifier.coordinates, outer), outer)
    }

    /** Where [coordinates] are, uncut. */
    private fun whole(coordinates: LayoutCoordinates) = root.coordinates.localBoundingBoxOf(coordinates, false)

    /** Where [coordinates] show, but for how far a [scroller] has moved. */
    private fun shown(coordinates: LayoutCoordinates, scroller: Scroller?): Rect {
        if (scroller == null) return root.coordinates.localBoundingBoxOf(coordinates, true).intersect(window)
        val inside = scroller.content.localBoundingBoxOf(coordinates, true).translate(whole(scroller.content).topLeft)
        val view = scroller.view
        return if (scroller.vertical) Rect(max(inside.left, view.left), inside.top, min(inside.right, view.right), inside.bottom)
        else Rect(inside.left, max(inside.top, view.top), inside.right, min(inside.bottom, view.bottom))
    }

    /** Whether it paints a box one can see, and if so whether one can't see through it. */
    private fun ModifierInfo.fill(): Boolean? = when (name) {
        "background" -> {
            val color = value("color") as? Color
            val alpha = color?.takeIf { it != Color.Unspecified }?.alpha ?: if (value("brush") is Brush) 1f else 0f
            if (alpha <= SEEN) null else alpha > SOLID
        }
        "border" -> false
        "drawBackdrop" -> true
        else -> null
    }

    private fun ModifierInfo.givenSize(): Float? = if (name != "size" && name != "width") null
        else ((modifier as InspectableValue).valueOverride as? Dp ?: value("width") as? Dp)?.takeIf { it.isSpecified }?.value

    private companion object {
        /** Less than this, in dp, is rounding, not a sight. */
        const val SLACK = 0.75f
        /** How much of a line's height a font leaves free above and below its letters. */
        const val FREE_LINE = 0.2f
        /** A text of this many lines, none of them this wide (in ems), was given a sliver of a column. */
        const val COLUMN_LINES = 4
        const val COLUMN_WIDTH = 5
        const val COLUMN_SHARE = 0.4f
        /** Taller than this, in dp, what one can tap is a card or a page. */
        const val BUTTON = 64
        const val SEEN = 0.02f
        const val SOLID = 0.6f
        const val LAYERS = 2
        val SCROLLS = setOf("scroll", "scrollable", "scrollableArea")
        val DRAWN = setOf("paint", "drawBehind", "drawWithCache", "drawWithContent")
    }
}

private val ModifierInfo.name: String get() = (modifier as? InspectableValue)?.nameFallback ?: modifier.javaClass.simpleName.removeSuffix("Element").lowercase()
private fun ModifierInfo.value(name: String): Any? = (modifier as? InspectableValue)?.inspectableElements?.firstOrNull { it.name == name }?.value
private fun Float.short() = "%.1f".format(this)

private fun SemanticsNode.layout(): TextLayoutResult? {
    val results = mutableListOf<TextLayoutResult>()
    val answered = config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(results) ?: false
    return results.firstOrNull().takeIf { answered }
}

/** Compose shows its layout tree from a node up only; down, in the order it is drawn, it is called this inside. */
private val SEMANTICS = Class.forName("androidx.compose.ui.semantics.SemanticsInfo")
private val CHILDREN = SEMANTICS.getMethod("getChildrenInfo")
private val TRANSPARENT = SEMANTICS.getMethod("isTransparent")
private val LayoutInfo.children: List<LayoutInfo> get() = (CHILDREN.invoke(this) as List<*>).map { it as LayoutInfo }
private val LayoutInfo.isTransparent: Boolean get() = TRANSPARENT.invoke(this) as Boolean

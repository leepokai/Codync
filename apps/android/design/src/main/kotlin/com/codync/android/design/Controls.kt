package com.codync.android.design

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.runtime.Composable
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import android.content.Context
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.graphics.takeOrElse
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlin.math.roundToInt

// Codync's own controls, as CodyncUI `Controls.swift` draws them. Anything with a background
// fill gets no border line.

/** Shrinks to 98% in 50 ms while pressed (Grok's press). */
@Composable fun Modifier.pressScale(pressed: Boolean): Modifier {
    val scale by animateFloatAsState(if (pressed) Motion.PRESS_SCALE else 1f, Motion.press(), label = "Press")
    return graphicsLayer { scaleX = scale; scaleY = scale }
}

/** Plain icon button that lights up on press. Icon-only, labelled for TalkBack. */
@Composable fun IconButton(title: String, systemImage: String, modifier: Modifier = Modifier, enabled: Boolean = true,
    tint: Color = Color.Unspecified, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = tr(title)
    Box(modifier.size(36.dp).pressScale(pressed).clip(RoundedRectangle(Radius.s))
        .background(if (pressed) Palette.fieldStrong else Color.Transparent)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = action)
        .semantics { contentDescription = label }
        .graphicsLayer { alpha = if (enabled) 1f else 0.35f }, contentAlignment = Alignment.Center) {
        Symbol(systemImage, size = 21.dp, tint = if (tint.isSpecified) tint else Palette.secondary)
    }
}

/** A filled capsule button: `.buttonStyle(.primary)` (accent) or `.secondary`. */
@Composable fun PrimaryButton(title: String, modifier: Modifier = Modifier, enabled: Boolean = true, action: () -> Unit) =
    PrimaryButton(action, modifier, enabled) { Text(tr(title), textAlign = TextAlign.Center) }

@Composable fun SecondaryButton(title: String, modifier: Modifier = Modifier, enabled: Boolean = true, action: () -> Unit) =
    SecondaryButton(action, modifier, enabled) { Text(tr(title), textAlign = TextAlign.Center) }

/** `.buttonStyle(.primary)` around any label (the label sets its own font and frame). */
@Composable fun PrimaryButton(action: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true, label: @Composable () -> Unit) =
    StyledButton(Palette.accentFill, Palette.onAccent, modifier, enabled, action, label)

@Composable fun SecondaryButton(action: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true, label: @Composable () -> Unit) =
    StyledButton(Palette.bubbleUser, Palette.text, modifier, enabled, action, label)

/** A small [SecondaryButton] in a row of text (a status row's Switch back): footnote text. */
@Composable fun CompactSecondaryButton(title: String, action: () -> Unit) =
    StyledButton(Palette.bubbleUser, Palette.text, Modifier, true, action, {
        Text(title, style = Type.footnote.medium, textAlign = TextAlign.Center)
    }, compact = true)

@Composable private fun StyledButton(fill: Color, ink: Color, modifier: Modifier, enabled: Boolean, action: () -> Unit,
    label: @Composable () -> Unit, compact: Boolean = false) {
    val (source, pressed) = rememberPress()
    Box(modifier.pressScale(pressed).graphicsLayer { alpha = if (enabled) (if (pressed) 0.85f else 1f) else 0.4f }
        .clip(Capsule()).background(fill)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = action)
        .padding(horizontal = if (compact) Space.s12 else Space.s20, vertical = if (compact) Space.s6 else Space.s12), contentAlignment = Alignment.Center) {
        CompositionLocalProvider(LocalTextStyle provides Type.body.medium, LocalContentColor provides ink) { label() }
    }
}

/** The text-only button iOS draws in the tint color (`Button(_:) .plain` links). */
@Composable fun LinkButton(title: String, modifier: Modifier = Modifier, enabled: Boolean = true, color: Color = Palette.text,
    style: TextStyle = Type.body, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    Text(tr(title), modifier.clickable(source, null, enabled = enabled, role = Role.Button, onClick = action)
        .graphicsLayer { alpha = if (!enabled) 0.4f else if (pressed) 0.5f else 1f }, style = style, color = color)
}

/** On/off switch: label on the left, a flat capsule track on the right. */
@Composable fun CodyncSwitch(checked: Boolean, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    label: @Composable RowScope.() -> Unit) {
    val track by animateColorAsState(if (checked) Palette.accentFill else Palette.bubbleUser, Motion.hover(), label = "Track")
    val knob by animateDpAsState(if (checked) 14.dp else 0.dp, Motion.hover(), label = "Knob")
    val knobInk = if (checked) Palette.onAccent else Palette.white
    Row(modifier.toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange)
        .graphicsLayer { alpha = if (enabled) 1f else 0.4f },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        // Its own row, so that a label's weight has all the room left of the track.
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12), content = label)
        Box(Modifier.size(34.dp, 20.dp).clip(Capsule()).background(track).padding(Space.s2)) {
            Box(Modifier.offset(x = knob).size(16.dp).clip(Capsule()).background(knobInk))
        }
    }
}

/**
 * A whole number with − and + beside it, kept within [range]: the replacement for `Stepper`.
 * @param label what a step shows instead of its number.
 */
@Composable fun Stepper(value: Int, range: IntRange, change: (Int) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    label: @Composable (Int) -> String = { "$it" }) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        IconButton("Decrease", "minus", enabled = enabled && value > range.first) { change(value - 1) }
        Text(label(value), Modifier.widthIn(min = 24.dp), style = Type.body.monospacedDigit, color = Palette.text, textAlign = TextAlign.Center)
        IconButton("Increase", "plus", enabled = enabled && value < range.last) { change(value + 1) }
    }
}

/** Loading indicator: the app's own thinking orb, working, in the quiet ink unless [color] says otherwise. */
@Composable fun Spinner(size: Dp = 14.dp, modifier: Modifier = Modifier, color: Color = Palette.secondary) {
    val label = tr("Loading")
    Box(modifier.semantics(mergeDescendants = true) { contentDescription = label }) { ThinkingOrb(size = size, color = color) }
}

/**
 * Picks one of a few values side by side, or one under the other where a label's longest word has no room in its share of
 * the width: the replacement for `.segmented`.
 */
@Composable fun <T> SegmentedChoice(selection: T, options: List<Pair<T, String>>, select: (T) -> Unit, modifier: Modifier = Modifier) {
    val index = options.indexOfFirst { it.first == selection }
    val thumb by animateFloatAsState(index.toFloat(), Motion.morph(), label = "Thumb")
    // Capsules, as long as a label takes one line.
    val segment = RoundedRectangle(Radius.xl - Space.s2)
    Layout({
        Box(Modifier.clip(segment).background(if (index < 0) Color.Transparent else Palette.background))
        for ((id, label) in options) {
            val on = id == selection
            Box(Modifier.clip(segment).selectable(on, role = Role.Tab) { select(id) }.padding(horizontal = Space.s4, vertical = Space.s6),
                contentAlignment = Alignment.Center) {
                Text(tr(label), style = Type.subheadline.medium, color = if (on) Palette.text else Palette.secondary, textAlign = TextAlign.Center)
            }
        }
    }, modifier.fillMaxWidth().clip(RoundedRectangle(Radius.xl)).background(Palette.bubbleUser).padding(Space.s2)) { parts, constraints ->
        val labels = parts.drop(1)
        val gap = Space.s2.roundToPx()
        val share = (constraints.maxWidth - gap * (labels.size - 1)) / labels.size
        val stacked = labels.any { it.minIntrinsicWidth(Constraints.Infinity) > share }
        val width = if (stacked) constraints.maxWidth else share
        // As tall as the label that wraps onto the most lines.
        val height = maxOf(36.dp.roundToPx(), labels.maxOf { it.maxIntrinsicHeight(width) })
        val placed = parts.map { it.measure(Constraints.fixed(width, height)) }
        layout(constraints.maxWidth, if (stacked) (height + gap) * labels.size - gap else height) {
            fun Placeable.placeAt(at: Float) = if (stacked) placeRelative(0, ((height + gap) * at).roundToInt())
                else placeRelative(((width + gap) * at).roundToInt(), 0)
            placed.first().placeAt(thumb)
            placed.drop(1).forEachIndexed { at, label -> label.placeAt(at.toFloat()) }
        }
    }
}

/**
 * Picks one of a few short values shown all at once, as chips that wrap onto more lines when the width runs out (a
 * routine's Repeat and weekday): the chosen one on a filled capsule. iOS `ChipChoice`, the desktop's `ChipChoice`.
 */
@Composable fun <T> ChipChoice(selection: T, options: List<Pair<T, String>>, select: (T) -> Unit, modifier: Modifier = Modifier) {
    FlowRow(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s6), verticalArrangement = Arrangement.spacedBy(Space.s6)) {
        for ((id, label) in options) {
            val on = id == selection
            val fill by animateColorAsState(if (on) Palette.bubbleUser else Color.Transparent, Motion.morph(), label = "Chip")
            Text(tr(label), Modifier.clip(Capsule()).background(fill).selectable(on, role = Role.RadioButton) { select(id) }
                .padding(horizontal = Space.s12, vertical = Space.s8),
                style = if (on) Type.subheadline.medium else Type.subheadline, color = if (on) Palette.text else Palette.secondary)
        }
    }
}

/** Tabs as text, the chosen one on a filled pill (a details sheet's pages): `TabChoice`. */
@Composable fun <T> TabChoice(selection: T, options: List<Pair<T, String>>, select: (T) -> Unit, modifier: Modifier = Modifier) {
    // Four long labels (German) on a narrow phone scroll rather than cut a label short.
    Row(modifier.scrollsAcross(), horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
        for ((id, label) in options) {
            val on = id == selection
            val fill by animateColorAsState(if (on) Palette.bubbleAgent else Color.Transparent, Motion.morph(), label = "Tab")
            Text(tr(label), Modifier.clip(Capsule()).background(fill).selectable(on, role = Role.Tab) { select(id) }
                .padding(horizontal = Space.s12, vertical = Space.s6), style = Type.subheadline, color = if (on) Palette.text else Palette.secondary, maxLines = 1)
        }
    }
}

/** One choice per row with a checkmark: the replacement for `.inline` pickers. */
@Composable fun <T> ChoiceList(selection: T, options: List<Triple<T, String, String?>>, select: (T) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.s14)) {
        for ((id, label, detail) in options) {
            Row(Modifier.fillMaxWidth().selectable(id == selection, role = Role.RadioButton) { select(id) },
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                    Text(label, style = Type.body, color = Palette.text)
                    if (!detail.isNullOrEmpty()) Text(detail, style = Type.subheadline, color = Palette.secondary)
                }
                Symbol("checkmark", size = 15.dp, tint = Palette.text, modifier = Modifier.graphicsLayer { alpha = if (id == selection) 1f else 0f })
            }
        }
    }
}

/** Shows the current choice in a pill with a chevron and opens the menu: `ChoicePicker`. The pill says [shown] where that isn't the
 *  whole label of its choice; an option [offered] leaves out is listed, dimmed. [verbatim] options are names: never translated. */
@Composable fun <T> ChoicePicker(selection: T, options: List<Pair<T, String>>, select: (T) -> Unit, modifier: Modifier = Modifier,
    label: String? = null, enabled: Boolean = true, shown: String? = null, verbatim: Boolean = false, offered: (T) -> Boolean = { true }) {
    val rows = options.map { (id, text) -> id to if (verbatim) text else tr(text) }
    val current = shown ?: rows.firstOrNull { it.first == selection }?.second ?: tr("Choose")
    DropdownMenu({ rows.map { (id, text) -> MenuItem(text, selected = id == selection, enabled = offered(id), verbatim = true) { select(id) } } }, modifier,
        enabled = enabled, label = label?.let { "${tr(it)}: $current" }) { ChoicePill(current) }
}

/** What a menu of choices opens from: the one picked ([value], as it shows, after its [icon]) in a pill, and a chevron. */
@Composable fun ChoicePill(value: String, icon: String? = null) {
    Row(Modifier.outline().pill(Color.Transparent), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        if (icon != null) Symbol(icon, size = 14.dp, tint = Palette.secondary)
        // A choice of the app's own fits on two lines; a name someone gave may be longer.
        Text(value, Modifier.weight(1f, fill = false), style = Type.body, color = Palette.text, maxLines = 2)
        Symbol("chevron.down", size = 13.dp, tint = Palette.secondary)
    }
}

/** A scrolling page of cards: the replacement for `Form` / grouped `List`. */
@Composable fun CardForm(modifier: Modifier = Modifier, padding: PaddingValues = PaddingValues(Space.s20),
    content: @Composable ColumnScope.() -> Unit) {
    Column(modifier.fillMaxSize().background(Palette.background).verticalScroll(rememberScrollState()).padding(padding),
        verticalArrangement = Arrangement.spacedBy(Space.s32)) {
        CompositionLocalProvider(LocalTextStyle provides Type.body, LocalContentColor provides Palette.text) { content() }
    }
}

/** The keys folded on this device, kept in the `codync-ui` preferences under [name], and a toggle that folds or opens
 *  one and saves them. */
@Composable fun rememberFoldedKeys(name: String): Pair<Set<String>, (String) -> Unit> {
    val context = LocalContext.current
    val store = remember { context.applicationContext.getSharedPreferences("codync-ui", Context.MODE_PRIVATE) }
    var keys by remember(name) { mutableStateOf(store.getStringSet(name, emptySet()).orEmpty().toSet()) }
    return keys to { key ->
        // From the store, not this caller's copy: several callers share one name.
        val now = store.getStringSet(name, emptySet()).orEmpty().toSet()
        keys = if (key in now) now - key else now + key
        store.edit().putStringSet(name, keys).apply()
    }
}

/** The rows of a `CardSection`, split by inset hairlines. */
class CardRows internal constructor() {
    internal class Entry(val onClick: (() -> Unit)?, val heads: Boolean, val content: @Composable () -> Unit)
    internal val rows = mutableListOf<Entry>()

    /** `onClick` covers the whole row, including the card's padding. The chevron is only a hint. */
    fun row(onClick: (() -> Unit)? = null, content: @Composable () -> Unit) { rows += Entry(onClick, heads = false, content) }

    /** Words over the rows after it, close to them and with no line between (a computer's name over its bots). */
    fun heading(content: @Composable () -> Unit) { rows += Entry(null, heads = true, content) }
}

/**
 * A titled group of rows: the replacement for `Section`. A small bold heading over a filled,
 * rounded group whose rows are split by inset hairlines (ChatGPT's desktop settings).
 */
@Composable fun CardSection(title: String? = null, footer: String? = null, modifier: Modifier = Modifier, footerModifier: Modifier = Modifier,
    fold: String? = null, style: CardStyle = LocalCardStyle.current, accessory: @Composable RowScope.() -> Unit = {}, rows: CardRows.() -> Unit) {
    val list = CardRows().apply(rows).rows
    // A section that folds (`fold`, its key): its title is the toggle, kept folded on this device.
    val (foldedKeys, toggleFold) = rememberFoldedKeys("foldedCardSections")
    val folded = fold != null && fold in foldedKeys
    val turn by animateFloatAsState(if (folded) -90f else 0f, Motion.layout(), label = "fold")
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        if (title != null) WordsRow(Modifier.padding(start = Space.s2), gap = Space.s8, words = {
            if (fold != null) Row(Modifier.plainButton { toggleFold(fold) }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                SectionHeading(title, Modifier.weight(1f, fill = false))
                Symbol("chevron.down", Modifier.rotate(turn), size = 10.dp, tint = Palette.tertiary)
            } else SectionHeading(title)
        }) { if (!folded) accessory() }
        AnimatedVisibility(!folded, enter = expandVertically(Motion.layout()) + fadeIn(Motion.fade()), exit = shrinkVertically(Motion.layout()) + fadeOut(Motion.fade())) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        if (list.isNotEmpty()) Column(Modifier.fillMaxWidth().cardGroup(style)) {
            for ((index, row) in list.withIndex()) {
                val open = row.onClick
                Box(Modifier.fillMaxWidth()
                    .then(if (open != null) Modifier.plainButton { open() } else Modifier)
                    .padding(start = Space.s16, end = Space.s16, top = Space.s14, bottom = if (row.heads) 0.dp else Space.s14)
                    .heightIn(min = if (row.heads) 0.dp else 32.dp),
                    contentAlignment = Alignment.CenterStart) {
                    CompositionLocalProvider(LocalTextStyle provides Type.body, LocalContentColor provides Palette.text) { row.content() }
                }
                if (index < list.lastIndex && !row.heads) Hairline(Modifier.padding(horizontal = Space.s16))
            }
        }
        if (footer != null) Text(tr(footer), footerModifier.padding(horizontal = Space.s2), style = Type.caption.copy(lineHeight = Type.caption.lineHeight * 1.12f),
            color = Palette.secondary)
        }
        }
    }
}

/**
 * How `CardSection` draws its group: filled (Settings style), outlined on the page like Grok Bot's routine cards (the bot
 * details sheet), or that outline in dashes with no fill, for what runs outside the bot's seats (under Threads).
 */
enum class CardStyle { Filled, Outlined, Dashed }

val LocalCardStyle = staticCompositionLocalOf { CardStyle.Filled }

/** A `CardSection` heading: small, bold, a heading to TalkBack. */
@Composable fun SectionHeading(title: String, modifier: Modifier = Modifier) =
    Text(tr(title), modifier.semantics { heading() }, style = Type.subheadline.semibold, color = Palette.text)

/** A `CardSection`'s group, drawn in [style]. */
@Composable fun Modifier.cardGroup(style: CardStyle = LocalCardStyle.current): Modifier = when (style) {
    CardStyle.Filled -> clip(RoundedRectangle(Radius.l)).background(Palette.surface)
    CardStyle.Outlined -> cardOutline()
    CardStyle.Dashed -> dashedCardOutline()
}

/**
 * Grok Bot's list cards (routines): an outline on the page, no fill. `dashed` for what is there only until it
 * happens (a bot's follow-up).
 */
@Composable fun Modifier.outlinedCard(vertical: Dp = 12.dp, dashed: Boolean = false): Modifier =
    fillMaxWidth().then(if (dashed) Modifier.dashedCardOutline() else Modifier.cardOutline())
        .padding(horizontal = Space.s14, vertical = vertical)

@Composable private fun Modifier.cardOutline(): Modifier = border(1.dp, Palette.border, RoundedRectangle(Radius.m))

/** `cardOutline` in dashes: `border` draws only solid lines. */
@Composable private fun Modifier.dashedCardOutline(): Modifier {
    val color = Palette.border
    val shape = RoundedRectangle(Radius.m)
    return drawWithCache {
        val stroke = Stroke(1.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx())))
        // The line is centered on the outline, so the outline sits half a line inside the card's edge.
        val inside = Size(size.width - stroke.width, size.height - stroke.width)
        val outline = shape.createOutline(inside, layoutDirection, this)
        onDrawBehind { translate(stroke.width / 2, stroke.width / 2) { drawOutline(outline, color, style = stroke) } }
    }
}

/** A 1-pixel separator line in the border color. */
@Composable fun Hairline(modifier: Modifier = Modifier) {
    val px = with(LocalDensity.current) { 1f.toDp() }
    Box(modifier.fillMaxWidth().height(px).background(Palette.border))
}

/** Label on the left, value on the right, or under the label where that has no room left: the replacement for `LabeledContent`. */
@Composable fun ValueRow(label: String, modifier: Modifier = Modifier, detail: String? = null, value: @Composable () -> Unit) =
    WordsRow(modifier, words = {
        Text(tr(label), style = Type.body, color = Palette.text)
        if (detail != null) Text(tr(detail), style = Type.caption.copy(lineHeight = Type.caption.lineHeight * 1.12f), color = Palette.secondary)
    }) {
        CompositionLocalProvider(LocalContentColor provides Palette.secondary, LocalTextStyle provides Type.body.copy(color = Palette.secondary)) { value() }
    }

@Composable fun ValueRow(label: String, value: String, modifier: Modifier = Modifier, detail: String? = null) =
    ValueRow(label, modifier, detail) { Text(tr(value), style = Type.body, color = Palette.secondary) }

/** A search box: the replacement for `.searchable`. [onSearch] runs on the keyboard's search key; [autoFocus] puts the
 *  cursor in it as it appears. */
@Composable fun SearchField(text: String, onChange: (String) -> Unit, modifier: Modifier = Modifier, prompt: String = "Search",
    autoFocus: Boolean = false, onSearch: (() -> Unit)? = null) {
    val clear = tr("Clear search")
    val focus = remember { FocusRequester() }
    if (autoFocus) LaunchedEffect(Unit) { focus.requestFocus() }
    Row(modifier.fillMaxWidth().clip(Capsule()).background(Palette.bubbleAgent).padding(horizontal = Space.s14, vertical = Space.s10),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Symbol("magnifyingglass", size = 19.dp, tint = Palette.secondary)
        PlainTextField(text, onChange, Modifier.weight(1f).focusRequester(focus), prompt, singleLine = true, keyboard = plainKeyboard(ImeAction.Search),
            actions = if (onSearch != null) KeyboardActions(onSearch = { onSearch() }) else KeyboardActions.Default)
        if (text.isNotEmpty()) Box(Modifier.clickable(role = Role.Button) { onChange("") }.semantics { contentDescription = clear }) {
            Symbol("xmark.circle.fill", size = 18.dp, tint = Palette.tertiary)
        }
    }
}

/** `TextField(...).textFieldStyle(.plain)`: no chrome, its text in the [style]'s ink if it has one, a placeholder in the secondary ink:
 *  the [prompt], which is never translated where it is a name ([verbatim]). */
@Composable fun PlainTextField(text: String, onChange: (String) -> Unit, modifier: Modifier = Modifier, prompt: String = "",
    singleLine: Boolean = false, style: TextStyle = Type.body, minLines: Int = 1, maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    imeAction: ImeAction = ImeAction.Default, enabled: Boolean = true, keyboard: KeyboardOptions = KeyboardOptions(imeAction = imeAction),
    actions: KeyboardActions = KeyboardActions.Default, visualTransformation: VisualTransformation = VisualTransformation.None,
    verbatim: Boolean = false) {
    AsTyped(keyboard) {
        var lines by remember { mutableIntStateOf(0) }
        BasicTextField(text, onChange, modifier.keepsSwipesWhileTyping().keepsKeyboardWhileScrolled { lines > maxLines }, enabled = enabled, singleLine = singleLine,
            minLines = minLines, maxLines = maxLines, textStyle = style.copy(color = style.color.takeOrElse { Palette.text }), cursorBrush = SolidColor(Palette.accent),
            keyboardOptions = keyboard, keyboardActions = actions, visualTransformation = visualTransformation, onTextLayout = { lines = it.lineCount },
            decorationBox = plainDecoration(text.isEmpty(), if (verbatim) prompt else tr(prompt), style, maxLines))
    }
}

/** [PlainTextField] over a [TextFieldValue], for a field that starts with its cursor somewhere (a name to edit: at its end). */
@Composable fun PlainTextField(value: TextFieldValue, onChange: (TextFieldValue) -> Unit, modifier: Modifier = Modifier, prompt: String = "",
    singleLine: Boolean = false, style: TextStyle = Type.body, imeAction: ImeAction = ImeAction.Default,
    keyboard: KeyboardOptions = KeyboardOptions(imeAction = imeAction), actions: KeyboardActions = KeyboardActions.Default) {
    AsTyped(keyboard) {
        BasicTextField(value, onChange, modifier.keepsSwipesWhileTyping(), singleLine = singleLine, textStyle = style.copy(color = style.color.takeOrElse { Palette.text }),
            cursorBrush = SolidColor(Palette.accent), keyboardOptions = keyboard, keyboardActions = actions,
            decorationBox = plainDecoration(value.text.isEmpty(), tr(prompt), style, if (singleLine) 1 else Int.MAX_VALUE))
    }
}

private fun plainDecoration(empty: Boolean, prompt: String, style: TextStyle, maxLines: Int): @Composable (@Composable () -> Unit) -> Unit = { field ->
    val centered = style.textAlign == TextAlign.Center
    // A centered field spans its width, so its placeholder and empty cursor sit in the middle too.
    Box(contentAlignment = Alignment.CenterStart, propagateMinConstraints = centered) {
        if (empty) Text(prompt, style = style, color = Palette.tertiary, maxLines = maxLines)
        field()
    }
}

/** A row that expands to show more: the replacement for `DisclosureGroup`. */
@Composable fun Disclosure(expanded: Boolean, toggle: () -> Unit, modifier: Modifier = Modifier, label: @Composable RowScope.() -> Unit,
    content: @Composable ColumnScope.() -> Unit) {
    val turn by animateFloatAsState(if (expanded) 90f else 0f, Motion.layout(), label = "Chevron")
    val state = tr(if (expanded) "Expanded" else "Collapsed")
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = toggle)
            .semantics { stateDescription = state },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, content = label)
            Symbol("chevron.right", Modifier.rotate(turn), size = 13.dp, tint = Palette.secondary)
        }
        AnimatedVisibility(expanded, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
            exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) { Column(content = content) }
    }
}

/** The value pill: a filled rounded box, no border. */
@Composable fun Modifier.pill(fill: Color = Palette.background) =
    clip(RoundedRectangle(Radius.s)).background(fill).padding(horizontal = Space.s12, vertical = Space.s8)

/** An outlined value pill, like ChatGPT's settings dropdowns (outline or fill, never both). */
@Composable fun Modifier.outline() = border(1.dp, Palette.border, RoundedRectangle(Radius.s))

/** A chip's label in a row of chips (a chat's model chip, New thread's bot and model; iOS `ChipLabel`): [content], then a small
 *  chevron, for which a long name makes room. */
@Composable fun ChipLabel(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Layout({
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4), content = content)
        Symbol("chevron.down", size = 9.dp, tint = Palette.tertiary)
    }, modifier.height(34.dp).padding(horizontal = Space.s8)) { (words, chevron), constraints ->
        val end = chevron.measure(Constraints())
        val gap = Space.s4.roundToPx()
        val said = words.measure(constraints.copy(minWidth = 0, minHeight = 0).offset(horizontal = -end.width - gap))
        // A row asked how high it must be first asks how wide this is, with no end to the height.
        val height = constraints.constrainHeight(maxOf(said.height, end.height))
        layout(said.width + gap + end.width, height) {
            said.placeRelative(0, (height - said.height) / 2)
            end.placeRelative(said.width + gap, (height - end.height) / 2)
        }
    }
}

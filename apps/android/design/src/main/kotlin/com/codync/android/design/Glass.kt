package com.codync.android.design

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import com.kyant.backdrop.Backdrop
import com.kyant.backdrop.backdrops.emptyBackdrop
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import com.kyant.backdrop.drawBackdrop
import com.kyant.backdrop.drawPlainBackdrop
import com.kyant.backdrop.effects.blur
import com.kyant.backdrop.effects.lens
import com.kyant.backdrop.effects.vibrancy
import com.kyant.backdrop.highlight.Highlight
import com.kyant.backdrop.shadow.Shadow
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import com.kyant.shapes.RoundedRectangularShape
import kotlin.math.min

private val NoBackdrop = emptyBackdrop()

/** What Liquid Glass above refracts: the nearest `GlassStage`'s content. */
val LocalBackdrop = staticCompositionLocalOf<Backdrop> { NoBackdrop }

/**
 * Content with glass chrome floating over it (iOS 26 bars over scroll content). `content` is
 * recorded on [ground] so `chrome`'s glass can refract and blur it; chrome itself is never recorded.
 * The stage takes its content's size within `modifier`'s bounds. With [LocalLightGlass] nothing is recorded.
 */
@Composable fun GlassStage(modifier: Modifier = Modifier, chrome: @Composable BoxScope.() -> Unit = {},
    ground: Color = Palette.background, content: @Composable BoxScope.() -> Unit) {
    val onDraw: ContentDrawScope.() -> Unit = remember(ground) { { drawRect(ground); drawContent() } }
    val backdrop = rememberLayerBackdrop(onDraw = onDraw)
    val light = LocalLightGlass.current
    Box(modifier, propagateMinConstraints = true) {
        // Only the modifier differs: the content keeps its state when glass turns light.
        Box(if (light) Modifier else Modifier.layerBackdrop(backdrop), content = content)
        CompositionLocalProvider(LocalBackdrop provides if (light) NoBackdrop else backdrop) { Box(Modifier.matchParentSize(), content = chrome) }
    }
}

/** Which bar a scroll edge sits under. */
enum class Edge { Top, Bottom }

/**
 * iOS 26's soft scroll edge under a bar: content passing beneath blurs and washes into [ground]
 * (the stage's), strongest at the screen's edge, so the bar stays legible over it. Chrome of a
 * `GlassStage`, like the bar it sits under. It is whole over the first [solid] of its height (the bar's side), then
 * eases out along a smoothstep to nothing (the desktop's `.scroll-edge`): a linear ramp shows a band where it ends.
 * Under [LocalGlassOverPage] it holds more of the ground: a title there lies on the wash alone. With [LocalLightGlass]
 * it is the wash alone, with more of the ground still.
 */
@Composable fun ScrollEdge(edge: Edge, height: Dp, modifier: Modifier = Modifier, ground: Color = Palette.background,
    solid: Float = 0.6f) {
    val backdrop = LocalBackdrop.current
    val top = edge == Edge.Top
    val scrim = remember(solid, top) { edgeScrim(solid, top) }
    val light = LocalLightGlass.current
    val (atBar, atEnd) = when {
        light -> 0.95f to 0.85f
        LocalGlassOverPage.current -> 0.9f to 0.65f
        else -> 0.85f to 0.45f
    }
    val colors by rememberUpdatedState(listOf(ground.copy(alpha = atBar), ground.copy(alpha = atEnd)))
    val wash: DrawScope.() -> Unit = { drawRect(Brush.verticalGradient(if (top) colors else colors.reversed())) }
    Box(modifier.fillMaxWidth().height(height)
        .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
        .drawWithContent {
            drawContent()
            // The blur and the wash both fade out toward the content.
            drawRect(scrim, blendMode = BlendMode.DstIn)
        }
        .then(if (light) Modifier.drawBehind(wash) else Modifier.drawPlainBackdrop(backdrop, shape = { RoundedRectangle(0.dp) },
            effects = { blur(10.dp.toPx()) }, onDrawSurface = wash)))
}

/** A mask whole from the bar's side to [solid], then a smoothstep (flat at both ends) down to none at the far edge. */
private fun edgeScrim(solid: Float, top: Boolean): Brush {
    val fromBar = (0..10).map { step ->
        val t = step / 10f
        solid + (1f - solid) * t to Color.Black.copy(alpha = 1f - t * t * (3f - 2f * t))
    }
    val stops = if (top) fromBar else fromBar.map { (at, color) -> 1f - at to color }.reversed()
    return Brush.verticalGradient(*stops.toTypedArray())
}

/**
 * A scroll view whose rows blur and wash into the page under either edge while there is more past it (the
 * desktop's `.scroll-edges`).
 */
@Composable fun ScrollEdges(state: ScrollableState, modifier: Modifier = Modifier, list: @Composable () -> Unit) {
    val ground = Palette.background
    GlassStage(modifier, ground = ground, chrome = {
        val top by animateFloatAsState(if (state.canScrollBackward) 1f else 0f, Motion.fade(), label = "Top edge")
        val bottom by animateFloatAsState(if (state.canScrollForward) 1f else 0f, Motion.fade(), label = "Bottom edge")
        ScrollEdge(Edge.Top, 48.dp, Modifier.graphicsLayer { alpha = top }, ground, solid = 0f)
        ScrollEdge(Edge.Bottom, 48.dp, Modifier.align(Alignment.BottomCenter).graphicsLayer { alpha = bottom }, ground, solid = 0f)
    }) { list() }
}

/**
 * Set over a page that needn't follow the app's theme (an artifact's): glass and scroll edges there hold enough of the app's
 * own ground for the app's ink to read on it, on a white page in the dark theme as on a black one in the light (iOS
 * `glassOverPage`).
 */
val LocalGlassOverPage = staticCompositionLocalOf { false }

/** How strongly glass frosts what's behind it. */
enum class GlassStyle { Regular, Clear, Menu }

/**
 * iOS 26 Liquid Glass: blurred, refracted at the rim, lit along the edge, lifted by a soft shadow.
 * `pressed` swells it the way `.glassEffect(.regular.interactive())` does.
 * With [LocalLightGlass] it is a nearly solid surface with the same edge and shadow.
 * Keeps the taps beside its buttons off what lies behind it ([keepsTaps]).
 * What it draws reads its colors as state: the backdrop library doesn't draw again for a new lambda alone, so with nothing
 * recorded behind it (a menu in a sheet) the glass kept the old theme's color.
 */
@Composable fun Modifier.glass(shape: RoundedRectangularShape = Capsule(), style: GlassStyle = GlassStyle.Regular,
    tint: Color = Color.Unspecified, pressed: Boolean = false, shadow: Boolean = true): Modifier {
    val backdrop = LocalBackdrop.current
    val dark by rememberUpdatedState(LocalDark.current)
    val light = LocalLightGlass.current
    val surface by rememberUpdatedState(when {
        tint.isSpecified -> tint
        style == GlassStyle.Clear -> if (dark) Color(0x33000000) else Color(0x33FFFFFF)
        // In a sheet no stage is recorded behind a menu, so nothing blurs the text under it: it is covered instead.
        style == GlassStyle.Menu && backdrop === NoBackdrop -> if (dark) Color(0xFF262626) else Color(0xFFFAFAFA)
        style == GlassStyle.Menu -> if (dark) Color(0xB8262626) else Color(0xC7FAFAFA)
        light -> Palette.lightGlass.copy(alpha = .96f)
        LocalGlassOverPage.current -> Palette.glass.copy(alpha = .93f)
        dark -> Color(0xA8222222)
        else -> Color(0xC2FFFFFF)
    })
    val blurRadius = if (style == GlassStyle.Menu) 22.dp else 4.dp
    val swell by animateFloatAsState(if (pressed) 1.06f else 1f, Motion.layout(), label = "Glass press")
    return graphicsLayer { scaleX = swell; scaleY = swell }.drawBackdrop(
        backdrop = backdrop,
        shape = { shape },
        effects = {
            if (!light) {
                vibrancy()
                blur(blurRadius.toPx())
                val rim = min(size.minDimension * 0.3f, 18.dp.toPx())
                lens(rim, rim * 2f)
            }
        },
        highlight = { Highlight(width = 0.75.dp, alpha = if (dark) 0.45f else 0.8f) },
        shadow = if (!shadow) null else {
            { Shadow(radius = 18.dp, offset = DpOffset(0.dp, 4.dp), color = Color.Black.copy(alpha = if (dark) 0.32f else 0.09f)) }
        },
        onDrawSurface = { drawRect(surface) },
    ).keepsTaps()
}

/** A plain frosted layer over the stage (a context menu's backdrop): blur and a tint, no rim. */
@Composable fun Modifier.frost(radius: Dp, tint: Color): Modifier {
    if (LocalLightGlass.current) return drawBehind { drawRect(tint) }
    val backdrop = LocalBackdrop.current
    val wash by rememberUpdatedState(tint)
    return drawPlainBackdrop(backdrop, shape = { RoundedRectangle(0.dp) }, effects = { blur(radius.toPx()) },
        onDrawSurface = { drawRect(wash) })
}

/** Tracks a press for glass that swells under the finger. */
@Composable fun rememberPress(): Pair<MutableInteractionSource, Boolean> {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    return source to pressed
}

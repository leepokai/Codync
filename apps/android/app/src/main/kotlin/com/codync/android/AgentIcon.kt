package com.codync.android

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import com.codync.android.design.Palette
import com.codync.android.design.Symbol

/** A coding agent's logo by ACP registry id in its official colors ([AgentBrand]): a brand color or gradient, ink for
 * a black mark (white in dark mode), or the logo's own colors for a picture ([agentIconIsColor]); a terminal glyph
 * otherwise. */
@Composable internal fun AgentIcon(registry: String?, size: Dp) {
    val brand = agentBrand(registry)
    val res = agentIconRes(registry)
    val modifier = Modifier.size(size).clearAndSetSemantics {}
    when {
        res == null -> Symbol("terminal", Modifier.padding(size * 0.1f), size = size * 0.8f, tint = Palette.text)
        agentIconIsColor(registry) -> Image(painterResource(res), null, modifier)
        brand == null || brand.gradient.isEmpty() ->
            Image(painterResource(res), null, modifier, colorFilter = ColorFilter.tint(brand?.color ?: Palette.text))
        else -> Image(painterResource(res), null, modifier.graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .drawWithCache {
                val paint = brand.brush(this.size)
                onDrawWithContent { drawContent(); drawRect(paint, blendMode = BlendMode.SrcIn) }
            })
    }
}

/** A cloud provider's brand color, by the cloud's id for it; null: ink. */
internal fun cloudBrand(provider: String): Color? = if (provider == "boat") Color(0xFF263FA9) else null

/** Gauges add Codex's blue so two providers' bars tell apart (CodyncKit `widgetTint`). */
internal fun codexGauge(dark: Boolean) = if (dark) Color(0xFF70ACDC) else Color(0xFF326FAD)

/** Which way a brand's gradient runs over its logo, named like iOS's `UnitPoint`s (desktop: CSS's `to …`). */
internal enum class Direction(private val start: Offset, private val end: Offset) {
    TopToBottom(Offset(0f, 0f), Offset(0f, 1f)),
    LeadingToTrailing(Offset(0f, 0f), Offset(1f, 0f)),
    TopLeadingToBottomTrailing(Offset(0f, 0f), Offset(1f, 1f)),
    BottomLeadingToTopTrailing(Offset(0f, 1f), Offset(1f, 0f)),
    BottomTrailingToTopLeading(Offset(1f, 1f), Offset(0f, 0f));

    fun brush(colors: List<Color>, size: Size): Brush = Brush.linearGradient(colors,
        start = Offset(size.width * start.x, size.height * start.y), end = Offset(size.width * end.x, size.height * end.y))
}

/**
 * An agent's official brand colors (docs/design/visual-language.md#agent-logos). The registry's logos are one-color
 * marks, painted with these; [color] is the brand's main color, [gradient] its multi-color mark ([color] is then the
 * gradient's middle, for places that take one color). Kept in step with the desktop's `agent-brands.ts` and iOS
 * `AgentBrand` (`tools/repo-lint.mjs` checks the three tables agree).
 */
internal class AgentBrand(color: Long, gradient: List<Long> = emptyList(), private val direction: Direction = Direction.BottomLeadingToTopTrailing) {
    val color = Color(color)
    val gradient = gradient.map(::Color)

    /** The gradient over a logo of [size]. */
    fun brush(size: Size): Brush = direction.brush(gradient, size)
}

/**
 * Agents with a colored mark, by ACP registry id; any other agent has a black mark, drawn in ink (white in dark mode).
 * Kiro has no Android drawable yet (its SVG is a full-color tile with a mask, which `tools/agent_icons.py` can't read).
 */
private val AGENT_BRANDS = mapOf(
    "claude-acp" to AgentBrand(0xFFD97757),
    "gemini" to AgentBrand(0xFF9178C7, listOf(0xFF4796E3, 0xFF9178C7, 0xFFC96673)),
    "antigravity-acp" to AgentBrand(0xFF4285F5),
    "mistral-vibe" to AgentBrand(0xFFFA520F, listOf(0xFFFFD800, 0xFFFFAF00, 0xFFFF8205, 0xFFFA500F, 0xFFE10500), Direction.TopToBottom),
    "qwen-code" to AgentBrand(0xFF615CED),
    "amp-acp" to AgentBrand(0xFFF34E3F),
    "kiro" to AgentBrand(0xFF9046FF),
    "dsh" to AgentBrand(0xFF4D6BFE),
    "cortex-code" to AgentBrand(0xFF29B5E8),
    "omp" to AgentBrand(0xFF9B4DFF, listOf(0xFFED4ABF, 0xFF9B4DFF, 0xFF5AD8E6), Direction.TopLeadingToBottomTrailing),
    "minimax-code" to AgentBrand(0xFFF23F5D, listOf(0xFFE2167E, 0xFFFE603C), Direction.LeadingToTrailing),
    "junie" to AgentBrand(0xFF47E054),
    "codebuddy-code" to AgentBrand(0xFF6C4DFF, listOf(0xFF2EA99D, 0xFF6C4DFF), Direction.BottomTrailingToTopLeading),
    "poolside" to AgentBrand(0xFF4137FF),
)

internal fun agentBrand(registry: String?): AgentBrand? = registry?.let(AGENT_BRANDS::get)

/** Claude's orange, which its usage character and gauges keep too. */
internal val claudeOrange: Color get() = AGENT_BRANDS.getValue("claude-acp").color

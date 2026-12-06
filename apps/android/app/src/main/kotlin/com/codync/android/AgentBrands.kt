package com.codync.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color

/**
 * An agent's official brand colors (docs/design/visual-language.md#agent-logos). The registry's logos are one-color
 * marks, painted with these; [color] is the brand's main color, [gradient] its multi-color mark ([color] is then the
 * gradient's middle, for places that take one color), running from ([x0], [y0]) to ([x1], [y1]) as fractions of the
 * logo's box. Kept in step with the desktop's `agent-brands.ts` and iOS `AgentBrand`.
 */
internal class AgentBrand(val color: Long, val gradient: List<Long> = emptyList(),
    private val x0: Float = 0f, private val y0: Float = 1f, private val x1: Float = 1f, private val y1: Float = 0f) {
    /** The gradient over a logo of [size]. */
    fun brush(size: Size): Brush = Brush.linearGradient(gradient.map(::Color),
        start = Offset(size.width * x0, size.height * y0), end = Offset(size.width * x1, size.height * y1))
}

/** Agents with a colored mark, by ACP registry id; any other agent has a black mark, drawn in ink (white in dark mode). */
private val AGENT_BRANDS = mapOf(
    "claude-acp" to AgentBrand(0xFFD97757),
    "gemini" to AgentBrand(0xFF9178C7, listOf(0xFF4796E3, 0xFF9178C7, 0xFFC96673)),
    "antigravity-acp" to AgentBrand(0xFF4285F5),
    "mistral-vibe" to AgentBrand(0xFFFA520F, listOf(0xFFFFD800, 0xFFFFAF00, 0xFFFF8205, 0xFFFA500F, 0xFFE10500), 0f, 0f, 0f, 1f),
    "qwen-code" to AgentBrand(0xFF615CED),
    "amp-acp" to AgentBrand(0xFFF34E3F),
    "kiro" to AgentBrand(0xFF9046FF),
    "dsh" to AgentBrand(0xFF4D6BFE),
    "cortex-code" to AgentBrand(0xFF29B5E8),
    "omp" to AgentBrand(0xFF9B4DFF, listOf(0xFFED4ABF, 0xFF9B4DFF, 0xFF5AD8E6), 0f, 0f, 1f, 1f),
    "minimax-code" to AgentBrand(0xFFF23F5D, listOf(0xFFE2167E, 0xFFFE603C), 0f, 0f, 1f, 0f),
    "junie" to AgentBrand(0xFF47E054),
    "codebuddy-code" to AgentBrand(0xFF6C4DFF, listOf(0xFF2EA99D, 0xFF6C4DFF), 1f, 1f, 0f, 0f),
    "poolside" to AgentBrand(0xFF4137FF),
)

internal fun agentBrand(registry: String?): AgentBrand? = registry?.let(AGENT_BRANDS::get)

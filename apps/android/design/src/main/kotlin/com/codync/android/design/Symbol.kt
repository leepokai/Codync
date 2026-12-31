package com.codync.android.design

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.size
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * `Image(systemName:)`: the stand-in for an SF Symbol, tinted with the content color.
 * `size` is the glyph's box; a symbol set at font size F looks right at about F × 1.2.
 */
@Composable fun Symbol(name: String, modifier: Modifier = Modifier, size: Dp = 20.dp, tint: Color = LocalContentColor.current,
    contentDescription: String? = null, height: Dp = size) {
    val painter = when (name) {
        "bubble.left.and.bubble.right.fill" -> Bubbles
        "rectangle.stack.fill" -> CardStack
        "drawer" -> DrawerLines
        "apple.logo" -> painterResource(R.drawable.apple_logo)
        "computer.linux" -> painterResource(R.drawable.computer_linux)
        "codync.network" -> painterResource(R.drawable.codync_network)
        "bot" -> painterResource(R.drawable.bot)
        "circle.grid.2x2" -> painterResource(R.drawable.circle_grid_2x2)
        "circle.grid.2x2.fill" -> painterResource(R.drawable.circle_grid_2x2_fill)
        "workflow" -> painterResource(R.drawable.workflow)
        "github.logo" -> painterResource(R.drawable.github_logo)
        "pull.open" -> painterResource(R.drawable.pull_open)
        "pull.draft" -> painterResource(R.drawable.pull_draft)
        "pull.merged" -> painterResource(R.drawable.pull_merged)
        "pull.closed" -> painterResource(R.drawable.pull_closed)
        else -> painterResource(symbolRes(name) ?: R.drawable.sf_circle_dotted)
    }
    val described = if (contentDescription == null) modifier.clearAndSetSemantics {}
        else modifier.semantics { this.contentDescription = contentDescription }
    Image(painter, null, described.size(size, height), colorFilter = ColorFilter.tint(tint))
}

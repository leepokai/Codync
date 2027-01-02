package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** An icon and a short name, with a chevron when it leads somewhere. */
@Composable internal fun RowLabel(title: String, systemImage: String, tint: Color = Palette.text, chevron: Boolean = false,
    modifier: Modifier = Modifier) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Box(Modifier.width(26.dp), contentAlignment = Alignment.Center) { Symbol(systemImage, size = 20.dp, tint = tint) }
        Text(tr(title), Modifier.weight(1f), style = Type.body, color = tint)
        if (chevron) Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
    }
}

/** A row's icon on a tile of its own, [ground] told apart from what the row stands on (iOS `rowTile`). */
@Composable internal fun RowTile(modifier: Modifier = Modifier, ground: Color = Palette.surface, icon: @Composable () -> Unit) =
    Box(modifier.size(32.dp).background(ground, RoundedRectangle(Radius.tile(32.dp))), contentAlignment = Alignment.Center) { icon() }

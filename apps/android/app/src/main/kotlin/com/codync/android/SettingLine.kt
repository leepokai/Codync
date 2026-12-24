package com.codync.android

import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.design.Palette
import com.codync.android.design.Space
import com.codync.android.design.Text
import com.codync.android.design.Type
import com.codync.android.design.WordsRow
import com.codync.android.design.tr

/** A setting in a settings card (the model panel's, the bot's model picker): its [label], then its [value] at the end. */
@Composable internal fun SettingLine(label: String, value: @Composable RowScope.() -> Unit) =
    WordsRow(Modifier.heightIn(min = 32.dp), gap = Space.s10, words = { Text(tr(label), style = Type.subheadline, color = Palette.secondary) }, beside = value)

package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.design.Palette
import com.codync.android.design.Space
import com.codync.android.design.Type
import com.codync.android.design.tr

/** A setting in a settings card (the model panel's, the bot's model picker): its [label], then its [value] at the end. */
@Composable internal fun SettingLine(label: String, value: @Composable RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Text(tr(label), Modifier.weight(1f), style = Type.subheadline, color = Palette.secondary)
        value()
    }
}

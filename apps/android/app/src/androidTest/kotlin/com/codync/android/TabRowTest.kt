package com.codync.android

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.codync.android.design.TabDot
import com.codync.android.design.TabItem
import com.codync.android.design.TabRow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/** The row of tabs draws icons alone: what each is, whether it is in front and what its dot means is only said. */
class TabRowTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val waits = TabDot(Color.Red, "Needs you", "dot-needsYou")
    private fun tabs(dot: TabDot?) = listOf(TabItem("Bots", "Bots", "bot", 26.dp), TabItem("Threads", "Threads", "checklist", 26.dp, "checklist.bold", dot))

    @Test fun everyTapIsHeardAlsoOnTheTabInFront() {
        val front = mutableStateOf("Bots")
        val tapped = mutableListOf<String>()
        compose.setContent { Hosted { TabRow(front.value, tabs(null), { tapped.add(it); front.value = it }) } }
        compose.onNode(tab("Bots")).assertIsSelected().performClick()
        compose.onNode(tab("Threads")).assertIsNotSelected().performClick().assertIsSelected()
        compose.onNode(tab("Bots")).assertIsNotSelected()
        compose.runOnIdle { assertEquals(listOf("Bots", "Threads"), tapped) }
    }

    @Test fun aTabSaysWhatItsDotMeansUntilTheDotIsGone() {
        val dot = mutableStateOf<TabDot?>(waits)
        compose.setContent { Hosted { TabRow("Bots", tabs(dot.value), {}) } }
        compose.onNode(tab("Threads") and hasContentDescription(waits.label)).assertIsDisplayed()
        compose.onNode(tab("Bots") and hasContentDescription(waits.label)).assertDoesNotExist()
        compose.onNodeWithTag(waits.tag, useUnmergedTree = true).assertIsDisplayed()
        compose.runOnUiThread { dot.value = null }
        compose.onNodeWithTag(waits.tag, useUnmergedTree = true).assertDoesNotExist()
        compose.onNode(tab("Threads")).assertIsDisplayed()
    }

    @Test fun largerTextLeavesTheTabsAsTheyAre() {
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f)) { Hosted { TabRow("Bots", tabs(waits), {}) } }
        }
        for (title in listOf("Bots", "Threads")) compose.onNode(tab(title)).assertWidthIsEqualTo(86.dp).assertHeightIsEqualTo(52.dp)
    }
}

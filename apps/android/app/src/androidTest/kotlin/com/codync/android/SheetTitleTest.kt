package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import com.codync.android.design.ModalHeader
import com.codync.android.design.PageHeader
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/** The title over a sheet, and over a page pushed in one, on a phone 320 dp wide whose reader's text is at twice the size. */
class SheetTitleTest {
    @get:Rule val compose = createComposeRule()

    /** `SheetFrame` draws the handle over the content, from 4 to 9 dp under the sheet's top edge. */
    @Test fun aTitleOfTwoLinesStaysClearOfTheHandle() {
        val title = "Administración de computadoras"
        show({ ModalHeader(title) }, { PageHeader(title, pop = {}) })
        for (bar in listOf("sheet", "page")) {
            val (top, height) = place(bar, title)
            assertTrue("the $bar's title is $height high: one line of it", height > 40.dp)
            assertTrue("the $bar's title starts $top under its edge", top >= 9.dp)
        }
    }

    @Test fun aTitleOfOneLineStandsInTheMiddleOfABarOfTheUsualHeight() {
        show({ ModalHeader("Settings") }, { PageHeader("Settings", pop = {}) })
        for ((bar, tall) in listOf("sheet" to 56.dp, "page" to 52.dp)) {
            val (top, height) = place(bar, "Settings")
            assertEquals(tall.value, compose.onNodeWithTag(bar).getUnclippedBoundsInRoot().height.value, 0.5f)
            assertEquals("the $bar's title", ((tall - height) / 2).value, top.value, 0.5f)
        }
    }

    private fun show(sheet: @Composable () -> Unit, page: @Composable () -> Unit) = compose.setContent {
        CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f)) {
            Hosted {
                Column {
                    for ((bar, header) in listOf("sheet" to sheet, "page" to page)) Box(Modifier.requiredWidth(320.dp).testTag(bar)) { header() }
                }
            }
        }
    }

    /** How far the [title] is under the top of its [bar], and how high it is. */
    private fun place(bar: String, title: String): Pair<Dp, Dp> {
        val edge = compose.onNodeWithTag(bar).getUnclippedBoundsInRoot().top
        val words = compose.onNode(hasText(title) and hasAnyAncestor(hasTestTag(bar)), useUnmergedTree = true).getUnclippedBoundsInRoot()
        return words.top - edge to words.height
    }
}

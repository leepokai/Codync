package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ArtifactViewerInsetTest {
    private val style = "<style>html{--codync-top:76px;--codync-bottom:90px;"

    @Test fun `the viewer's artifact keeps clear of its header and message box, its doctype first`() {
        val page = viewerPage(" <!DOCTYPE html>\n<html><h1>Top</h1></html>", 76, 90)
        assertTrue(page.startsWith(" <!DOCTYPE html>$style"))
        assertTrue(page.endsWith("</script>\n<html><h1>Top</h1></html>"))
    }

    @Test fun `the viewer's artifact keeps the comments before its doctype ahead of the inset`() {
        val page = viewerPage("\uFEFF<!-- report -->\n<!doctype html><h1>Top</h1>", 76, 90)
        assertTrue(page.startsWith("\uFEFF<!-- report -->\n<!doctype html>$style"))
        assertTrue(page.endsWith("</script><h1>Top</h1>"))
    }

    @Test fun `the viewer's artifact without a doctype gets the inset first`() {
        val page = viewerPage("<h1>Weekly report</h1>", 76, 90)
        assertTrue(page.startsWith(style))
        assertTrue(page.endsWith("</script><h1>Weekly report</h1>"))
    }

    @Test fun `the markup and the message about the box's height match the desktop's`() {
        val desktop = java.io.File("../../desktop/src/shared/artifact-viewer-inset.ts").readText()
        val markup = desktop.substringAfter("  return `").substringBefore("`\n}")
        assertEquals(markup.replace("\${top}", "60").replace("\${bottom}", "90"), viewerInsetMarkup(60, 90))
        val message = desktop.substringAfter("bottomInsetMessage = (bottom: number) => `").substringBefore("`")
        assertEquals(message.replace("\${bottom}", "90"), bottomInsetMessage(90))
    }
}

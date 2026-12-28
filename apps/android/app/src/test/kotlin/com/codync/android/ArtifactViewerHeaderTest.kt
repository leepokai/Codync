package com.codync.android

import org.junit.Assert.assertTrue
import org.junit.Test

class ArtifactViewerHeaderTest {
    private val style = "<style>html{margin-top:76px!important;scroll-padding-top:76px}</style><script>"

    @Test fun `the viewer's artifact starts below its header, keeping its doctype first`() {
        val page = underViewerHeader(" <!DOCTYPE html>\n<html><h1>Top</h1></html>", 76.4f)
        assertTrue(page.startsWith(" <!DOCTYPE html>$style"))
        assertTrue(page.endsWith("</script>\n<html><h1>Top</h1></html>"))
    }

    @Test fun `the viewer's artifact keeps the comments before its doctype ahead of the inset`() {
        val page = underViewerHeader("\uFEFF<!-- report -->\n<!doctype html><h1>Top</h1>", 76f)
        assertTrue(page.startsWith("\uFEFF<!-- report -->\n<!doctype html>$style"))
        assertTrue(page.endsWith("</script><h1>Top</h1>"))
    }

    @Test fun `the viewer's artifact without a doctype gets the inset first`() {
        val page = underViewerHeader("<h1>Weekly report</h1>", 76f)
        assertTrue(page.startsWith(style))
        assertTrue(page.endsWith("</script><h1>Weekly report</h1>"))
    }

    @Test fun `the viewer's script moves what the page pins to its top by the header's height`() {
        assertTrue(underViewerHeader("", 76f).contains("const inset = '76px'"))
    }

    @Test fun `the script matches the desktop's`() {
        val desktop = java.io.File("../../desktop/src/shared/artifact-viewer-inset.ts").readText()
        val script = desktop.substringAfter("<script>").substringBefore("</script>`")
        assertTrue(viewerInsetMarkup(60).contains(script.replace("\${inset}", "60")))
    }
}

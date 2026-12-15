package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Test

class ArtifactViewerHeaderTest {
    @Test fun `the viewer's artifact starts below its header, keeping its doctype first`() {
        assertEquals(
            " <!DOCTYPE html><style>html{margin-top:76px!important;scroll-padding-top:76px}</style>\n<html><h1>Top</h1></html>",
            underViewerHeader(" <!DOCTYPE html>\n<html><h1>Top</h1></html>", 76.4f),
        )
    }

    @Test fun `the viewer's artifact without a doctype gets the style first`() {
        assertEquals(
            "<style>html{margin-top:52px!important;scroll-padding-top:52px}</style><h1>Weekly report</h1>",
            underViewerHeader("<h1>Weekly report</h1>", 52f),
        )
    }
}

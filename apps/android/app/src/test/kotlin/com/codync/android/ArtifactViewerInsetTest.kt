package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Test

class ArtifactViewerInsetTest {
    @Test fun `the viewer's artifact starts with the page script, its doctype still first`() =
        assertEquals(" <!DOCTYPE html><script>(run)(76, 90)</script>\n<html><h1>Top</h1></html>",
            viewerPage(" <!DOCTYPE html>\n<html><h1>Top</h1></html>", "run", 76, 90))

    @Test fun `the viewer's artifact keeps the comments before its doctype ahead of the script`() =
        assertEquals("\uFEFF<!-- report -->\n<!doctype html><script>(run)(76, 90)</script><h1>Top</h1>",
            viewerPage("\uFEFF<!-- report -->\n<!doctype html><h1>Top</h1>", "run", 76, 90))

    @Test fun `the viewer's artifact without a doctype gets the script first`() =
        assertEquals("<script>(run)(76, 90)</script><h1>Weekly report</h1>", viewerPage("<h1>Weekly report</h1>", "run", 76, 90))
}

package com.codync.android

import android.graphics.pdf.PdfDocument as PdfWriter
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

/** The isolated PDF renderer: a document crosses to it and its pages come back; a broken one is refused. */
class PdfPreviewTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test fun pagesAreDrawnByTheIsolatedRenderer(): Unit = runBlocking {
        val file = File(context.cacheDir, "preview-test.pdf")
        val writer = PdfWriter()
        repeat(2) { writer.finishPage(writer.startPage(PdfWriter.PageInfo.Builder(200, 300, it + 1).create())) }
        file.outputStream().use(writer::writeTo)
        writer.close()
        val document = checkNotNull(PdfDocument.open(context, file))
        assertEquals(2, document.pages.size)
        val page = document.render(1, 800)
        assertNotNull(page)
        assertEquals(800 to 1200, page!!.width to page.height)
        document.close()
        file.delete()
    }

    @Test fun aDamagedFileIsRefused(): Unit = runBlocking {
        val file = File(context.cacheDir, "preview-broken.pdf").apply { writeText("%PDF-1.7 nothing here") }
        assertNull(PdfDocument.open(context, file))
        file.delete()
    }
}

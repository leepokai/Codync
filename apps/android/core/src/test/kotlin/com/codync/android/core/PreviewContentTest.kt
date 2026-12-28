package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PreviewContentTest {
    @Test fun aSharedFileDecodesItsPreviewAndTakesAnUnknownKindAsDownloadOnly() {
        fun file(extra: String) = WireJson.decodeFromString<SharedFile>("""{"id":"f","name":"a.pdf","size":1,"sha256":""$extra}""")
        assertEquals(FilePreview.Pdf, file(""","preview":"pdf"""").previewKind)
        assertEquals(FilePreview.Text, file(""","preview":"text"""").previewKind)
        assertNull(file(""","preview":"hologram"""").previewKind)
        assertNull(file("").previewKind)
        // The phone's mirror keeps it.
        assertEquals(FilePreview.Pdf, WireJson.decodeFromString<SharedFile>(WireJson.encodeToString(file(""","preview":"pdf""""))).previewKind)
    }

    @Test fun textThatIsNotUtf8HasNoPreview() {
        assertNull(previewLines(byteArrayOf(0x61, 0xC3.toByte(), 0x28)))
        assertEquals(listOf("<script>a</script>", "", "中文"), previewLines("<script>a</script>\r\n\n中文".toByteArray()))
    }

    @Test fun aLongLineIsListedInPieces() {
        assertEquals(listOf(2_000, 2_000, 1), previewLines("a".repeat(4_001).toByteArray())!!.map { it.length })
    }

    @Test fun onlyAPdfHeaderReachesTheRenderer() {
        assertTrue(isPdf("%PDF-1.7".toByteArray()))
        assertFalse(isPdf("<html>".toByteArray()))
        assertFalse(isPdf("%PD".toByteArray()))
    }
}

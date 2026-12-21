package com.codync.android

import android.graphics.Bitmap
import android.media.ExifInterface
import android.provider.MediaStore
import androidx.core.content.FileProvider
import androidx.test.platform.app.InstrumentationRegistry
import com.codync.android.core.MAX_FILE_BYTES
import java.io.File
import java.io.RandomAccessFile
import java.util.UUID
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.*
import org.junit.Test

class AttachmentFilesTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val root = File(context.noBackupFilesDir, "files-test-" + UUID.randomUUID()).apply { mkdirs() }
    private val shared = File(context.cacheDir, "shared-attachments/test-" + UUID.randomUUID()).apply { mkdirs() }
    private val files = AttachmentFiles(context, root)
    private fun uri(file: File) = FileProvider.getUriForFile(context, context.packageName + ".files", file)
    @After fun cleanup() { root.deleteRecursively(); shared.deleteRecursively() }

    @Test fun aPickedFileIsCopiedBeforeTheProviderGrantCanDisappear() = runBlocking {
        val source = File(shared, "data.txt").apply { writeText("content") }
        val outgoing = files.import(uri(source))
        source.delete()
        assertEquals("data.txt", outgoing.name)
        assertEquals("content", File(outgoing.path).readText())
        files.discard(outgoing)
        assertFalse(File(outgoing.path).exists())
    }

    @Test fun oversizedProviderFilesAreRejectedBeforeCopying() = runBlocking {
        val source = File(shared, "too-large.bin")
        RandomAccessFile(source, "rw").use { it.setLength(MAX_FILE_BYTES + 1) }
        try { files.import(uri(source)); fail("Expected size validation") }
        catch (_: IllegalArgumentException) { }
        assertTrue(File(root, "outgoing").listFiles().orEmpty().isEmpty())
    }

    @Test fun supportedNonPortableImagesBecomeBoundedJpegFiles() = runBlocking {
        val source = File(shared, "photo.bmp")
        // Android detects image format from its bytes; the nonportable name selects preparation.
        source.outputStream().use { Bitmap.createBitmap(16, 8, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
        val outgoing = files.import(uri(source))
        assertEquals("photo.jpg", outgoing.name)
        val bitmap = AttachmentFiles.thumbnail(File(outgoing.path), 4096)
        assertEquals(16, bitmap.width); assertEquals(8, bitmap.height)
    }

    @Test fun fileSharingCannotExposePrivateIdentityOrMirrorStorage() {
        val private = File(root, "identity").apply { writeText("private") }
        try { uri(private); fail("Private storage was exposed") }
        catch (_: IllegalArgumentException) { }
    }

    @Test fun aSavedFileLandsInDownloadsCodyncAndASecondCopyGetsItsOwnName() {
        val name = "save-" + UUID.randomUUID() + ".txt"
        val source = File(shared, "source.txt").apply { writeText("content") }
        val resolver = context.contentResolver
        val columns = arrayOf(MediaStore.Downloads._ID, MediaStore.Downloads.RELATIVE_PATH, MediaStore.Downloads.IS_PENDING)
        val query = "${MediaStore.Downloads.DISPLAY_NAME} LIKE ?"
        val pattern = arrayOf(name.removeSuffix(".txt") + "%")
        try {
            files.saveToDownloads(source, name)
            files.saveToDownloads(source, name)
            val rows = checkNotNull(resolver.query(MediaStore.Downloads.EXTERNAL_CONTENT_URI, columns, query, pattern, null)).use { cursor ->
                buildList { while (cursor.moveToNext()) add(cursor.getString(1) to cursor.getInt(2)) }
            }
            assertEquals(listOf("Download/Codync/" to 0, "Download/Codync/" to 0), rows)
        } finally {
            resolver.delete(MediaStore.Downloads.EXTERNAL_CONTENT_URI, query, pattern)
        }
    }

    private fun cameraShot(width: Int, height: Int, orientation: Int = ExifInterface.ORIENTATION_NORMAL): File {
        val shot = File(shared, "shot-" + UUID.randomUUID() + ".jpg")
        shot.outputStream().use { Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.JPEG, 90, it) }
        ExifInterface(shot.path).apply { setAttribute(ExifInterface.TAG_ORIENTATION, orientation.toString()); saveAttributes() }
        return shot
    }

    @Test fun aCameraPhotoTurnedSidewaysInItsExifComesOutUpright() = runBlocking {
        val photo = files.importPhoto(cameraShot(40, 20, ExifInterface.ORIENTATION_ROTATE_90), "camera-1.jpg")
        assertEquals("camera-1.jpg", photo.name)
        val bitmap = AttachmentFiles.thumbnail(File(photo.path), 4096)
        assertEquals(20, bitmap.width); assertEquals(40, bitmap.height)
    }

    @Test fun aCameraPhotoPast4096PixelsIsScaledDown() = runBlocking {
        val photo = files.importPhoto(cameraShot(5000, 100), "camera-2.jpg")
        val bitmap = AttachmentFiles.thumbnail(File(photo.path), 8192)
        assertTrue("long side ${bitmap.width}", bitmap.width <= 4096)
    }

    @Test fun aCameraPhotoCancelledWhileConvertingLeavesNoFileBehind() = runBlocking {
        val shot = cameraShot(2000, 1500)
        // Undispatched: the conversion is handed to the IO thread before the cancel comes; its return to this thread can
        // only happen after the cancel, so it throws, and whatever the conversion wrote must be gone.
        val photo = async(start = CoroutineStart.UNDISPATCHED) { files.importPhoto(shot, "camera-3.jpg") }
        photo.cancel()
        photo.join()
        assertTrue(photo.isCancelled)
        assertTrue(File(root, "outgoing").listFiles().orEmpty().isEmpty())
    }
}

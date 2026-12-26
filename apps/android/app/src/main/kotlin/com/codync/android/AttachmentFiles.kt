package com.codync.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.media.ExifInterface
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.compose.ui.unit.IntSize
import androidx.core.content.FileProvider
import com.codync.android.core.*
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlin.coroutines.coroutineContext

/** Copies provider streams into this account's private storage before it owns a send. */
class AttachmentFiles(private val context: Context, private val directory: File) {
    private val outgoing = outgoingFolder(directory).apply { mkdirs() }
    private val downloads = File(directory, "attachments").apply { mkdirs() }

    suspend fun import(uri: Uri): OutgoingFile = withContext(Dispatchers.IO) {
        check(outgoing.mkdirs() || outgoing.isDirectory)
        val (named, size) = describe(context.contentResolver, uri)
        require(size == null || size <= MAX_FILE_BYTES) { "Files must be 100 MiB or smaller." }
        val name = cleanName(named)
        val used = outgoing.listFiles().orEmpty().sumOf { it.length() }
        require(outgoing.listFiles().orEmpty().size < 200 && used < 512L * 1024 * 1024) {
            "Attachment storage is full. Send or remove older files first."
        }
        val destination = File(outgoing, UUID.randomUUID().toString())
        try {
            val input = requireNotNull(context.contentResolver.openInputStream(uri)) { "Couldn't open the selected file." }
            input.use { source -> destination.outputStream().use { target ->
                val buffer = ByteArray(64 * 1024)
                var total = 0L
                while (true) {
                    coroutineContext.ensureActive()
                    val count = source.read(buffer)
                    if (count < 0) break
                    total += count
                    require(total <= MAX_FILE_BYTES) { "Files must be 100 MiB or smaller." }
                    require(used + total <= 512L * 1024 * 1024) { "Attachment storage is full. Send or remove older files first." }
                    target.write(buffer, 0, count)
                }
                target.fd.sync()
            } }
            if (name.substringAfterLast('.', "").lowercase() in listOf("heic", "heif", "bmp")) {
                val bitmap = thumbnail(destination, 4096)
                val converted = File(outgoing, UUID.randomUUID().toString())
                try {
                    converted.outputStream().use { target -> check(bitmap.compress(Bitmap.CompressFormat.JPEG, 85, target)); target.fd.sync() }
                    destination.delete()
                    return@withContext OutgoingFile(converted.path, name.substringBeforeLast('.') + ".jpg", converted.length())
                } catch (error: Exception) { converted.delete(); throw error }
            }
            OutgoingFile(destination.path, name, destination.length())
        } catch (error: Throwable) { destination.delete(); throw error }
    }

    /**
     * A camera card's [shot] as an attachment named [name] (iOS `OutgoingFile.cameraPhoto`): upright (its EXIF turn applied),
     * at most about 4096 pixels on its long side and JPEG, as a converted HEIC is. The shot itself is left for the caller.
     * Cancelled meanwhile (the card closed), the converted file is deleted again: the return to the caller throws.
     */
    suspend fun importPhoto(shot: File, name: String): OutgoingFile {
        var made: OutgoingFile? = null
        try {
            return withContext(Dispatchers.IO) { convertPhoto(shot, name).also { made = it } }
        } catch (error: CancellationException) {
            made?.let(::discard)
            throw error
        }
    }

    private fun convertPhoto(shot: File, name: String): OutgoingFile {
        check(outgoing.mkdirs() || outgoing.isDirectory)
        val used = outgoing.listFiles().orEmpty().sumOf { it.length() }
        require(outgoing.listFiles().orEmpty().size < 200 && used < 512L * 1024 * 1024) {
            "Attachment storage is full. Send or remove older files first."
        }
        val bitmap = thumbnail(shot, 4096)
        val destination = File(outgoing, UUID.randomUUID().toString())
        return try {
            destination.outputStream().use { target -> check(bitmap.compress(Bitmap.CompressFormat.JPEG, 85, target)); target.fd.sync() }
            if (destination.length() > MAX_FILE_BYTES) throw PhotoTooLarge()
            OutgoingFile(destination.path, cleanName(name), destination.length())
        } catch (error: Throwable) { destination.delete(); throw error }
        finally { bitmap.recycle() }
    }

    /** A camera shot past the 100 MiB attachment limit. */
    class PhotoTooLarge : IllegalArgumentException("The photo is larger than 100 MB.")

    fun discard(file: OutgoingFile) {
        if (inOutgoing(directory, file.path)) File(file.path).delete()
    }
    fun retainPending(files: List<OutgoingFile>) {
        val paths = files.map { File(it.path).canonicalPath }.toSet()
        outgoing.listFiles().orEmpty().filter { it.canonicalPath !in paths }.forEach { it.delete() }
    }
    fun cached(id: String): File {
        check(downloads.mkdirs() || downloads.isDirectory)
        val uuid = UUID.fromString(id).toString()
        require(uuid == id.lowercase()) { "Invalid attachment ID." }
        return File(downloads, uuid)
    }
    fun cache(id: String, source: OutgoingFile) {
        File(source.path).copyTo(cached(id), overwrite = true)
        trim()
    }
    fun trim() {
        val files = downloads.listFiles().orEmpty().filter { it.isFile && !it.name.endsWith(".partial") }.sortedBy { it.lastModified() }
        var bytes = files.sumOf { it.length() }
        for (file in files) if (bytes > 512L * 1024 * 1024) { bytes -= file.length(); file.delete() }
    }

    /**
     * A new folder for one file the share sheet hands out. The receiving app reads it after the sheet
     * closes, so folders are cleared only once they're a day old.
     */
    fun shareFolder(): File {
        val root = File(context.cacheDir, "shared-attachments").apply { mkdirs() }
        root.listFiles().orEmpty().filter { System.currentTimeMillis() - it.lastModified() > 24 * 60 * 60 * 1000 }.forEach { it.deleteRecursively() }
        return File(root, UUID.randomUUID().toString())
    }

    /** A new folder for one file being previewed, deleted when its preview closes (and at app start). */
    fun previewFolder(): File = File(previewRoot(context).apply { mkdirs() }, UUID.randomUUID().toString())

    /**
     * Picture [source] itself as a clip (iOS `UIPasteboard` image): a copy named [name] in a `shareFolder`, as a
     * `content://` link the app that pastes reads through the FileProvider. The clipboard grants it that read once
     * [putOnClipboard] has it.
     */
    fun stageImage(source: File, name: String): ClipData {
        val copy = File(shareFolder().apply { mkdirs() }, cleanName(name))
        source.copyTo(copy, overwrite = true)
        return ClipData.newUri(context.contentResolver, copy.name, uri(copy))
    }

    /** [clip] as the clipboard's current item. */
    fun putOnClipboard(clip: ClipData) = context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)

    private fun uri(shared: File) = FileProvider.getUriForFile(context, context.packageName + ".files", shared)

    /**
     * A copy of [source] named [name] in the phone's Downloads/Codync, through MediaStore (no storage permission from
     * Android 10, the app's minimum); a name already there gets a number. Blocking: call it off the main thread.
     */
    fun saveToDownloads(source: File, name: String) {
        val resolver = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, cleanName(name))
            put(MediaStore.Downloads.MIME_TYPE, mimeType(name))
            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/Codync")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val target = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)) { "Downloads refused the file." }
        try {
            checkNotNull(resolver.openOutputStream(target)) { "Couldn't open the file in Downloads." }.use { output ->
                source.inputStream().use { it.copyTo(output) }
            }
            resolver.update(target, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        } catch (error: Exception) {
            resolver.delete(target, null, null)
            throw error
        }
    }

    /** The system share sheet for a file in a `shareFolder`. It shows the file itself and no title of ours. */
    fun open(shared: File) {
        val uri = uri(shared)
        val type = mimeType(shared.name)
        val intent = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(intent, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    companion object {
        fun previewRoot(context: Context) = File(context.cacheDir, "file-previews")

        /** Where account folder [directory] keeps the files its drafts and queued messages send. */
        fun outgoingFolder(directory: File) = File(directory, "outgoing")
        fun inOutgoing(directory: File, path: String) = File(path).canonicalFile.parentFile == outgoingFolder(directory).canonicalFile

        /** [file] saved in account folder [from], pointed at its copy in [to] (`LocalStore.adopt`); others stay as they are. */
        fun moved(file: OutgoingFile, from: File, to: File): OutgoingFile =
            if (inOutgoing(from, file.path)) file.copy(path = File(outgoingFolder(to), File(file.path).name).path) else file

        /** [uri]'s name ("file" when its app gives none) and size (null when it doesn't say), as its app tells them. */
        fun describe(resolver: ContentResolver, uri: Uri): Pair<String, Long?> {
            var name: String? = null
            var size: Long? = null
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    name = cursor.getString(0)
                    if (!cursor.isNull(1)) size = cursor.getLong(1)
                }
            }
            return (name?.takeIf { it.isNotBlank() } ?: "file") to size
        }

        /** The MIME type [name]'s extension names; `application/octet-stream` when it names none. */
        fun mimeType(name: String): String =
            android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

        fun cleanName(value: String): String {
            val name = value.substringAfterLast('/').substringAfterLast('\\').trim().trimStart('.').filter { !it.isISOControl() }
            val usable = name.ifBlank { "file" } // interface-text-ok: the name the file is sent under
            require(usable.toByteArray(Charsets.UTF_8).size <= 200) { "The file name is too long." }
            return usable
        }
        fun thumbnail(file: File, maxPixels: Int): Bitmap = thumbnail(ImageDecoder.createSource(file), maxPixels)
        /** [source] decoded at most about [maxPixels] on its long side. */
        fun thumbnail(source: ImageDecoder.Source, maxPixels: Int): Bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.setTargetSampleSize(sample(info.size.width, info.size.height, maxPixels))
        }

        /** Every how many pixels of a picture its [thumbnail] keeps one. */
        fun sample(width: Int, height: Int, maxPixels: Int) = maxOf(1, (maxOf(width, height) + maxPixels - 1) / maxPixels)

        /** The size of the picture in [file] as it shows (its EXIF turn applied), read from its header; null for no picture. */
        fun pictureSize(file: File): IntSize? {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
            val turn = runCatching { ExifInterface(file).getAttributeInt(ExifInterface.TAG_ORIENTATION, 1) }.getOrDefault(1)
            // 5 to 8 are the orientations on their side.
            return if (turn >= 5) IntSize(bounds.outHeight, bounds.outWidth) else IntSize(bounds.outWidth, bounds.outHeight)
        }
    }
}

package com.codync.android

import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.util.Size
import java.io.File
import java.util.UUID
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

private const val OPEN = IBinder.FIRST_CALL_TRANSACTION
private const val RENDER = OPEN + 1

/** ponytail: pages past this aren't listed; page the sizes if a longer PDF within the 20 MB cap ever shows up. */
private const val MAX_PAGES = 5_000

/** The most one page's bitmap holds (32 MB), however tall or wide the page claims to be. */
private const val MAX_PIXELS = 8_000_000f

/**
 * Draws a PDF a bot shared, which is untrusted input to a native parser: in an isolated process (no permissions, no
 * files of the app's), one per open document, handed only the file's descriptor.
 */
class PdfPageService : Service() {
    override fun onBind(intent: Intent): IBinder = Document()

    private class Document : Binder() {
        private var renderer: PdfRenderer? = null

        @Synchronized override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
            if (reply == null || code != OPEN && code != RENDER) return super.onTransact(code, data, reply, flags)
            if (code == OPEN) open(data, reply) else render(data, reply)
            return true
        }

        /** Replies the page count and each page's size, or -1 for a file that can't be read (damaged, password). */
        private fun open(data: Parcel, reply: Parcel) {
            try {
                val pdf = PdfRenderer(checkNotNull(data.readTypedObject(ParcelFileDescriptor.CREATOR))).also { renderer = it }
                val count = minOf(pdf.pageCount, MAX_PAGES)
                val sizes = IntArray(count * 2)
                for (index in 0 until count) pdf.openPage(index).use { sizes[index * 2] = it.width; sizes[index * 2 + 1] = it.height }
                reply.writeInt(count)
                reply.writeIntArray(sizes)
            } catch (error: Exception) {
                android.util.Log.w("Codync", "Couldn't open a PDF: ${error.javaClass.simpleName}")
                reply.setDataPosition(0)
                reply.writeInt(-1)
            }
        }

        /** Replies the page drawn on white, `width` pixels across, or null. */
        private fun render(data: Parcel, reply: Parcel) {
            val index = data.readInt()
            val width = data.readInt()
            val bitmap = try {
                checkNotNull(renderer).openPage(index).use { page ->
                    val scale = minOf(width.toFloat() / page.width,
                        kotlin.math.sqrt(MAX_PIXELS / (page.width.toFloat() * page.height)))
                    Bitmap.createBitmap(maxOf(1, (page.width * scale).toInt()), maxOf(1, (page.height * scale).toInt()),
                        Bitmap.Config.ARGB_8888).also {
                        it.eraseColor(Color.WHITE)
                        page.render(it, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                    }
                }
            } catch (error: Exception) {
                android.util.Log.w("Codync", "Couldn't draw a PDF page: ${error.javaClass.simpleName}")
                null
            }
            // A large bitmap crosses the binder as shared memory, not in the transaction's 1 MB.
            reply.writeTypedObject(bitmap, 0)
        }
    }
}

/** A PDF open in [PdfPageService]; [close] ends its process. */
internal class PdfDocument private constructor(private val context: Context, private val connection: ServiceConnection,
    private val binder: IBinder, val pages: List<Size>) {
    /** Page [index] `width` pixels across, or null when it can't be drawn (the renderer may have crashed). */
    suspend fun render(index: Int, width: Int): Bitmap? = withContext(Dispatchers.IO) {
        try {
            transact(binder, RENDER, { writeInt(index); writeInt(width) }) { readTypedObject(Bitmap.CREATOR) }
        } catch (error: Exception) {
            android.util.Log.w("Codync", "The PDF renderer is gone: ${error.javaClass.simpleName}")
            null
        }
    }

    fun close() = context.unbindService(connection)

    companion object {
        /** [file] in a renderer process of its own, or null when it can't be read. */
        suspend fun open(context: Context, file: File): PdfDocument? {
            val app = context.applicationContext
            var connection: ServiceConnection? = null
            var document: PdfDocument? = null
            try {
                val binder = suspendCancellableCoroutine<IBinder?> { bound ->
                    val link = object : ServiceConnection {
                        override fun onServiceConnected(name: ComponentName, service: IBinder) {
                            if (bound.isActive) bound.resume(service)
                        }
                        override fun onServiceDisconnected(name: ComponentName) = Unit
                        override fun onBindingDied(name: ComponentName) { if (bound.isActive) bound.resume(null) }
                    }
                    connection = link
                    val started = app.bindIsolatedService(Intent(app, PdfPageService::class.java), Context.BIND_AUTO_CREATE,
                        // Letters, digits, `.` and `_` only, or binding throws.
                        UUID.randomUUID().toString().replace("-", ""), app.mainExecutor, link)
                    if (!started) bound.resume(null)
                } ?: return null
                val pages = withContext(Dispatchers.IO) {
                    ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { descriptor ->
                        transact(binder, OPEN, { writeTypedObject(descriptor, 0) }) {
                            val count = readInt()
                            if (count !in 0..MAX_PAGES) null else IntArray(count * 2).also(::readIntArray)
                                .let { sizes -> List(count) { Size(maxOf(1, sizes[it * 2]), maxOf(1, sizes[it * 2 + 1])) } }
                        }
                    }
                }
                document = pages?.takeIf { it.isNotEmpty() }?.let { PdfDocument(app, checkNotNull(connection), binder, it) }
                return document
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                android.util.Log.w("Codync", "Couldn't start the PDF renderer: ${error.javaClass.simpleName}")
                return null
            } finally {
                if (document == null) connection?.let(app::unbindService)
            }
        }

        private fun <T> transact(binder: IBinder, code: Int, write: Parcel.() -> Unit, read: Parcel.() -> T): T {
            val data = Parcel.obtain()
            val reply = Parcel.obtain()
            return try {
                data.write()
                check(binder.transact(code, data, reply, 0))
                reply.read()
            } finally {
                data.recycle()
                reply.recycle()
            }
        }
    }
}

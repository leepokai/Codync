package com.codync.android.screenshots

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import org.robolectric.Robolectric

/** Another app whose files a person shares or picks: every name it is asked for is a short text. */
internal class FilesApp : ContentProvider() {
    override fun onCreate() = true

    override fun query(uri: Uri, columns: Array<String>?, selection: String?, values: Array<String>?, order: String?): Cursor =
        MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).apply { addRow(listOf(uri.lastPathSegment, CONTENT.length)) }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val file = File(requireNotNull(context).cacheDir, "handed-in").apply { writeText(CONTENT) }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun getType(uri: Uri) = "text/plain"
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, selection: String?, values: Array<String>?) = 0
    override fun update(uri: Uri, content: ContentValues?, selection: String?, values: Array<String>?) = 0

    companion object {
        private const val CONTENT = "A made-up file."
        private const val AUTHORITY = "files.example"

        /** Its file [name], as the share sheet and the file picker hand it in. */
        fun file(name: String): Uri {
            Robolectric.setupContentProvider(FilesApp::class.java, AUTHORITY)
            return Uri.parse("content://$AUTHORITY/$name")
        }
    }
}

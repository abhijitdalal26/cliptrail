package dev.cliptrail.app

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import java.net.URLConnection
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** No plaintext filesystem copy. A grant dies on process exit or after five minutes.
 * Readers that have already opened a pipe can finish after the grant expires. */
class PrivateProvider : ContentProvider() {
    private data class Grant(val path: String, val name: String, val clipboard: Boolean, val expires: Long)

    companion object {
        private const val TTL = 300_000L
        private val grants = ConcurrentHashMap<Uri, Grant>()

        private fun retire(uri: Uri) {
            val file = File(grants.remove(uri)?.path ?: return)
            if (file.parentFile?.name == "clipboard-out") file.delete()
        }

        fun clearClipboard() {
            grants.forEach { (uri, grant) -> if (grant.clipboard) retire(uri) }
        }

        @Synchronized
        fun issue(context: Context, path: String, name: String, clipboard: Boolean): Uri {
            require(File(path).isFile)
            val uri = Uri.Builder().scheme("content").authority(context.packageName + ".privatefiles")
                .appendPath(UUID.randomUUID().toString()).build()
            if (clipboard) clearClipboard()
            grants[uri] = Grant(path, name, clipboard, SystemClock.elapsedRealtime() + TTL)
            Handler(Looper.getMainLooper()).postDelayed({ retire(uri) }, TTL)
            return uri
        }
    }

    private fun lookup(uri: Uri) = grants[uri]?.takeIf {
        it.expires > SystemClock.elapsedRealtime() && File(it.path).isFile
    }

    override fun onCreate() = true
    override fun getType(uri: Uri): String? = lookup(uri)?.let {
        URLConnection.guessContentTypeFromName(it.name) ?: "application/octet-stream"
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException()
        val grant = lookup(uri) ?: throw FileNotFoundException()
        val bytes = NativeCore.privateBytes(grant.path) ?: throw FileNotFoundException()
        return openPipeHelper(uri, getType(uri) ?: "application/octet-stream", null, bytes) { fd, _, _, _, data ->
            try {
                ParcelFileDescriptor.AutoCloseOutputStream(fd).use { it.write(data) }
            } catch (_: java.io.IOException) {
                // The recipient closed its end early.
            }
        }
    }

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?,
                       selectionArgs: Array<out String>?, sortOrder: String?): Cursor? {
        val grant = lookup(uri) ?: return null
        val columns = (projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE))
            .filter { it == OpenableColumns.DISPLAY_NAME || it == OpenableColumns.SIZE }
        return MatrixCursor(columns.toTypedArray()).apply {
            addRow(columns.map { if (it == OpenableColumns.DISPLAY_NAME) grant.name else null })
        }
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?) = 0
    override fun delete(uri: Uri, selection: String?, args: Array<out String>?) = 0
}

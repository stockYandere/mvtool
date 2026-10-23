package io.github.stockyandere.mvtool

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.util.UUID

/**
 * Copies picked files into the app's own storage so projects keep working after
 * the picker's temporary access ends. Photos are decoded by Android (HEIC and
 * EXIF rotation included) and shrunk to what a video frame can use.
 */
class Importer(private val context: Context) {
    private val dir = File(context.filesDir, "media").apply { mkdirs() }

    fun displayName(uri: Uri): String {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val i = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (i >= 0) c.getString(i)?.let { return it }
            }
        }
        return uri.lastPathSegment ?: "file"
    }

    /** Decodes, shrinks to [maxSide] and saves as JPEG (PNG if transparent). */
    fun image(uri: Uri, maxSide: Int = 2560): Map<String, Any> {
        val source = ImageDecoder.createSource(context.contentResolver, uri)
        val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val (w, h) = info.size.width to info.size.height
            val scale = maxSide.toFloat() / maxOf(w, h)
            if (scale < 1f) decoder.setTargetSize((w * scale).toInt().coerceAtLeast(1), (h * scale).toInt().coerceAtLeast(1))
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val png = bitmap.hasAlpha()
        val file = File(dir, UUID.randomUUID().toString() + if (png) ".png" else ".jpg")
        file.outputStream().use {
            bitmap.compress(if (png) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 92, it)
        }
        val result = mapOf("path" to file.path, "name" to displayName(uri), "width" to bitmap.width, "height" to bitmap.height)
        bitmap.recycle()
        return result
    }

    /** Copies any file as is, keeping its extension. */
    fun copy(uri: Uri): Map<String, Any> {
        val name = displayName(uri)
        val ext = name.substringAfterLast('.', "").lowercase().takeIf { it.isNotEmpty() && it.length <= 5 }
        val file = File(dir, UUID.randomUUID().toString() + (ext?.let { ".$it" } ?: ""))
        context.contentResolver.openInputStream(uri)!!.use { input -> file.outputStream().use { input.copyTo(it) } }
        return mapOf("path" to file.path, "name" to name)
    }
}

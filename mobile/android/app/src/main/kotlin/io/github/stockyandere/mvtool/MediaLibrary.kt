package io.github.stockyandere.mvtool

import android.content.ContentUris
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.util.Size
import java.io.ByteArrayOutputStream

/**
 * The phone's photos and music straight from MediaStore, for the app's own
 * gallery (albums first, like the Gallery app) and music list.
 */
class MediaLibrary(private val context: Context) {
    private val images = MediaStore.Images.Media.EXTERNAL_CONTENT_URI

    /** Albums by most recent photo; the first entry ("") is every photo. */
    fun albums(): List<Map<String, Any>> {
        val cols = arrayOf(MediaStore.Images.Media._ID, MediaStore.Images.Media.BUCKET_ID, MediaStore.Images.Media.BUCKET_DISPLAY_NAME)
        data class Album(val id: String, val name: String, val cover: Uri, var count: Int)
        val byId = LinkedHashMap<String, Album>()
        var total = 0
        var first: Uri? = null
        context.contentResolver.query(images, cols, null, null, "${MediaStore.Images.Media.DATE_ADDED} DESC")?.use { c ->
            val idCol = c.getColumnIndexOrThrow(MediaStore.Images.Media._ID)
            val bucketCol = c.getColumnIndexOrThrow(MediaStore.Images.Media.BUCKET_ID)
            val nameCol = c.getColumnIndexOrThrow(MediaStore.Images.Media.BUCKET_DISPLAY_NAME)
            while (c.moveToNext()) {
                val uri = ContentUris.withAppendedId(images, c.getLong(idCol))
                val bucket = c.getString(bucketCol) ?: "?"
                byId.getOrPut(bucket) { Album(bucket, c.getString(nameCol) ?: "기타", uri, 0) }.count++
                if (first == null) first = uri
                total++
            }
        }
        val all = first?.let { listOf(mapOf("id" to "", "name" to "모든 사진", "cover" to it.toString(), "count" to total)) } ?: emptyList()
        return all + byId.values.map { mapOf("id" to it.id, "name" to it.name, "cover" to it.cover.toString(), "count" to it.count) }
    }

    /** Resolve a preferred album without loading every photo or thumbnail. */
    fun albumId(name: String): String? {
        val cols = arrayOf(MediaStore.Images.Media.BUCKET_ID)
        context.contentResolver.query(
            images, cols, "${MediaStore.Images.Media.BUCKET_DISPLAY_NAME} = ?",
            arrayOf(name), "${MediaStore.Images.Media.DATE_ADDED} DESC",
        )?.use { c ->
            if (c.moveToFirst()) return c.getString(0)
        }
        return null
    }

    /** Photo URIs of an album ("" = all), newest first. */
    fun photos(album: String): List<String> {
        val where = if (album.isEmpty()) null else "${MediaStore.Images.Media.BUCKET_ID} = ?"
        val args = if (album.isEmpty()) null else arrayOf(album)
        val out = ArrayList<String>()
        context.contentResolver.query(images, arrayOf(MediaStore.Images.Media._ID), where, args, "${MediaStore.Images.Media.DATE_ADDED} DESC")?.use { c ->
            val idCol = c.getColumnIndexOrThrow(MediaStore.Images.Media._ID)
            while (c.moveToNext()) out.add(ContentUris.withAppendedId(images, c.getLong(idCol)).toString())
        }
        return out
    }

    /** A small JPEG preview of any picture or file URI. */
    fun thumbnail(uri: String, size: Int): ByteArray {
        val bitmap = context.contentResolver.loadThumbnail(Uri.parse(uri), Size(size, size), null)
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.JPEG, 80, out)
        bitmap.recycle()
        return out.toByteArray()
    }

    /** Every music file, newest first. */
    fun music(): List<Map<String, Any>> {
        val audio = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        val cols = arrayOf(
            MediaStore.Audio.Media._ID,
            MediaStore.Audio.Media.DISPLAY_NAME,
            MediaStore.Audio.Media.TITLE,
            MediaStore.Audio.Media.ARTIST,
            MediaStore.Audio.Media.DURATION,
            MediaStore.Audio.Media.DATE_ADDED,
            MediaStore.Audio.Media.SIZE,
        )
        val out = ArrayList<Map<String, Any>>()
        context.contentResolver.query(audio, cols, null, null, "${MediaStore.Audio.Media.DATE_ADDED} DESC")?.use { c ->
            while (c.moveToNext()) {
                val artist = c.getString(3)?.takeIf { it != MediaStore.UNKNOWN_STRING } ?: ""
                out.add(
                    mapOf(
                        "uri" to ContentUris.withAppendedId(audio, c.getLong(0)).toString(),
                        "name" to (c.getString(1) ?: ""),
                        "title" to (c.getString(2) ?: c.getString(1) ?: ""),
                        "artist" to artist,
                        "duration" to c.getLong(4),
                        "date" to c.getLong(5),
                        "size" to c.getLong(6),
                    ),
                )
            }
        }
        return out
    }

    /**
     * Subtitle files (.srt) in a folder the user granted (and its subfolders, a
     * few levels deep), newest first. Throws if access to the folder was lost.
     */
    fun subtitles(tree: Uri): List<Map<String, Any>> {
        val out = ArrayList<Map<String, Any>>()
        val cols = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
            DocumentsContract.Document.COLUMN_SIZE,
        )
        fun walk(doc: String, depth: Int, folder: String) {
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, doc)
            context.contentResolver.query(children, cols, null, null, null)?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getString(0) ?: continue
                    val name = c.getString(1) ?: ""
                    if (c.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) {
                        if (depth < 3) walk(id, depth + 1, if (folder.isEmpty()) name else "$folder/$name")
                    } else if (name.lowercase().endsWith(".srt")) {
                        out.add(
                            mapOf(
                                "uri" to DocumentsContract.buildDocumentUriUsingTree(tree, id).toString(),
                                "name" to name,
                                "folder" to folder,
                                "modified" to (if (c.isNull(3)) 0L else c.getLong(3)),
                                "size" to (if (c.isNull(4)) 0L else c.getLong(4)),
                            ),
                        )
                    }
                }
            } ?: throw IllegalStateException("folder not readable")
        }
        walk(DocumentsContract.getTreeDocumentId(tree), 0, "")
        return out.sortedByDescending { it["modified"] as Long }
    }

    /** A granted folder's display name. */
    fun folderName(tree: Uri): String {
        val doc = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        context.contentResolver.query(doc, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0)?.let { return it }
        }
        return tree.lastPathSegment?.substringAfterLast(':') ?: "폴더"
    }
}

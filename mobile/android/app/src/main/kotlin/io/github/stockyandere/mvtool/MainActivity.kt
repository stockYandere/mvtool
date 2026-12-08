package io.github.stockyandere.mvtool

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.Settings
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors

/** Everything the Flutter UI needs from Android: pickers, music playback and export. */
class MainActivity : FlutterActivity() {
    private lateinit var channel: MethodChannel
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private val importer by lazy { Importer(this) }
    private val library by lazy { MediaLibrary(this) }
    private val thumbs = Executors.newFixedThreadPool(4)
    private var permissionResult: Pair<String, MethodChannel.Result>? = null
    private var preview: MediaPlayer? = null
    private var pending: Pair<String, MethodChannel.Result>? = null
    private var player: MediaPlayer? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        channel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "mvtool/platform")
        channel.setMethodCallHandler { call, result ->
            try {
                handle(call, result)
            } catch (e: Exception) {
                result.error("failed", e.message ?: e.toString(), null)
            }
        }
    }

    private fun handle(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "filesDir" -> result.success(filesDir.path)
            "pickImages" -> {
                val multiple = call.argument<Boolean>("multiple") ?: true
                val albumName = call.argument<String>("albumName")
                worker.execute {
                    // Album lookup is optional: permission denial must not prevent picking.
                    val bucket = try {
                        albumName?.let { library.albumId(it) }
                    } catch (_: Exception) {
                        null
                    }
                    main.post {
                        try {
                            pickGallery(multiple, bucket, result)
                        } catch (e: Exception) {
                            result.error("gallery", e.message ?: e.toString(), null)
                        }
                    }
                }
            }
            "mediaAccess" -> requestMedia(call.argument<String>("kind") ?: "images", result)
            "openSettings" -> {
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
                result.success(null)
            }
            "albums" -> background(result) { library.albums() }
            "photos" -> background(result) { library.photos(call.argument<String>("album") ?: "") }
            "music" -> background(result) { library.music() }
            "saveSubtitle" -> background(result) {
                saveSubtitle(call.argument<String>("name")!!, call.argument<String>("text")!!)
            }
            "pickFolder" -> {
                // A folder to list subtitles from; access is kept across restarts.
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                    putExtra(
                        DocumentsContract.EXTRA_INITIAL_URI,
                        DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:Download"),
                    )
                }
                pick(intent, "tree", result)
            }
            "subtitles" -> background(result) {
                val tree = Uri.parse(call.argument<String>("tree"))
                mapOf("name" to library.folderName(tree), "files" to library.subtitles(tree))
            }
            "thumbnail" -> {
                val uri = call.argument<String>("uri")!!
                val size = call.argument<Int>("size") ?: 256
                thumbs.execute {
                    val bytes = try {
                        library.thumbnail(uri, size)
                    } catch (e: Exception) {
                        null
                    }
                    main.post { result.success(bytes) }
                }
            }
            "importImages" -> {
                val uris = call.argument<List<String>>("uris")!!.map(Uri::parse)
                worker.execute { importImages(uris, result) }
            }
            "importFile" -> background(result) { importer.copy(Uri.parse(call.argument<String>("uri"))) }
            "previewPlay" -> {
                preview?.release()
                preview = MediaPlayer().apply {
                    setDataSource(this@MainActivity, Uri.parse(call.argument<String>("uri")))
                    prepare()
                    seekTo(call.argument<Int>("ms") ?: 0)
                    start()
                }
                result.success(null)
            }
            "previewStop" -> {
                preview?.release()
                preview = null
                result.success(null)
            }
            "pickFile" -> {
                val kind = call.argument<String>("kind") ?: "audio"
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    when (kind) {
                        "audio" -> type = "audio/*"
                        // Subtitles: .srt (application/x-subrip) and text files only,
                        // starting in Download where they usually are.
                        "text" -> {
                            type = "*/*"
                            putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/x-subrip", "text/plain", "text/*"))
                            putExtra(
                                DocumentsContract.EXTRA_INITIAL_URI,
                                DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:Download"),
                            )
                        }
                        else -> type = "*/*"
                    }
                }
                pick(intent, "file", result)
            }
            "playerLoad" -> {
                player?.release()
                player = MediaPlayer().apply {
                    setDataSource(call.argument<String>("path"))
                    prepare()
                }
                result.success(player?.duration ?: 0)
            }
            "playerPlay" -> {
                player?.let { p ->
                    p.seekTo(call.argument<Number>("ms")?.toLong() ?: 0L, MediaPlayer.SEEK_CLOSEST)
                    p.setVolume(volume(call), volume(call))
                    p.start()
                }
                result.success(null)
            }
            "playerPause" -> {
                player?.takeIf { it.isPlaying }?.pause()
                result.success(null)
            }
            "playerVolume" -> {
                player?.setVolume(volume(call), volume(call))
                result.success(null)
            }
            "playerPosition" -> result.success(player?.takeIf { it.isPlaying }?.currentPosition ?: -1)
            "playerRelease" -> {
                player?.release()
                player = null
                result.success(null)
            }
            "export" -> export(call, result)
            "cancelExport" -> {
                ExportService.cancel()
                result.success(null)
            }
            "openVideo" -> {
                val uri = Uri.parse(call.argument<String>("uri"))
                startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "video/mp4").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
                result.success(null)
            }
            "shareVideo" -> {
                val uri = Uri.parse(call.argument<String>("uri"))
                val send = Intent(Intent.ACTION_SEND).setType("video/mp4").putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                startActivity(Intent.createChooser(send, "공유"))
                result.success(null)
            }
            "keepScreenOn" -> {
                if (call.argument<Boolean>("on") == true) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun volume(call: MethodCall) = (call.argument<Number>("volume")?.toFloat() ?: 1f).coerceIn(0f, 1f)

    /** Samsung Gallery first, without an app chooser on Galaxy phones. */
    private fun pickGallery(multiple: Boolean, bucket: String?, result: MethodChannel.Result) {
        val collection = MediaStore.Images.Media.EXTERNAL_CONTENT_URI.buildUpon().apply {
            // AOSP Gallery's album hint. OEM galleries may ignore it.
            if (bucket != null) appendQueryParameter("bucketId", bucket)
        }.build()
        val samsung = Intent(Intent.ACTION_PICK).apply {
            setDataAndType(collection, "image/*")
            setPackage("com.sec.android.gallery3d")
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple)
        }
        val get = Intent(Intent.ACTION_GET_CONTENT).apply {
            type = "image/*"
            addCategory(Intent.CATEGORY_OPENABLE)
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple)
        }
        val candidates = listOf(samsung, Intent(get).setPackage("com.sec.android.gallery3d"))
        for (intent in candidates) {
            try {
                pick(intent, "images", result)
                return
            } catch (_: ActivityNotFoundException) {
                // Gallery is missing or does not implement this selection action.
            } catch (_: SecurityException) {
                // A non-exported OEM activity should not block the system fallback.
            }
        }
        pick(Intent.createChooser(get, "사진 고르기"), "images", result)
    }

    private fun pick(intent: Intent, kind: String, result: MethodChannel.Result) {
        pending?.second?.success(null)
        pending = kind to result
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, PICK)
        } catch (e: Exception) {
            pending = null
            throw e
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != PICK) return
        val (kind, result) = pending ?: return
        pending = null
        val uris = mutableListOf<Uri>()
        data?.clipData?.let { clip -> for (i in 0 until clip.itemCount) uris.add(clip.getItemAt(i).uri) }
        if (uris.isEmpty()) data?.data?.let { uris.add(it) }
        if (resultCode != RESULT_OK || uris.isEmpty()) {
            result.success(null)
            return
        }
        if (kind == "tree") {
            contentResolver.takePersistableUriPermission(uris[0], Intent.FLAG_GRANT_READ_URI_PERMISSION)
            result.success(uris[0].toString())
            return
        }
        worker.execute {
            try {
                if (kind == "images") {
                    importImages(uris, result)
                } else {
                    val file = importer.copy(uris[0])
                    main.post { result.success(file) }
                }
            } catch (e: Exception) {
                main.post { result.error("import", e.message ?: e.toString(), null) }
            }
        }
    }

    private fun <T> background(result: MethodChannel.Result, work: () -> T) {
        worker.execute {
            try {
                val value = work()
                main.post { result.success(value) }
            } catch (e: Exception) {
                main.post { result.error("failed", e.message ?: e.toString(), null) }
            }
        }
    }

    /** Copies picked photos into the app (runs on the worker thread). */
    private fun importImages(uris: List<Uri>, result: MethodChannel.Result) {
        val out = ArrayList<Map<String, Any>>()
        for ((i, uri) in uris.withIndex()) {
            try {
                out.add(importer.image(uri))
            } catch (e: Exception) {
                // One unreadable picture shouldn't drop the others.
            }
            val done = i + 1
            main.post { channel.invokeMethod("importProgress", mapOf("done" to done, "total" to uris.size)) }
        }
        main.post { result.success(out) }
    }

    /** Saves an .srt into Download/srt (no permission needed); returns where it went. */
    private fun saveSubtitle(name: String, text: String): String {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "application/x-subrip")
            put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/srt")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw IllegalStateException("파일을 만들 수 없습니다")
        contentResolver.openOutputStream(uri)!!.use { it.write(text.toByteArray(Charsets.UTF_8)) }
        values.clear()
        values.put(MediaStore.Downloads.IS_PENDING, 0)
        contentResolver.update(uri, values, null, null)
        // The provider may have renamed it ("이름 (1).srt") if the name was taken.
        val saved = contentResolver.query(uri, arrayOf(MediaStore.Downloads.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        } ?: name
        return "Download/srt/$saved"
    }

    private fun mediaPermissions(kind: String): Array<String> = when {
        Build.VERSION.SDK_INT < 33 -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
        kind == "audio" -> arrayOf(Manifest.permission.READ_MEDIA_AUDIO)
        Build.VERSION.SDK_INT >= 34 -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
        else -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES)
    }

    /** "full", "partial" (Android 14 "selected photos only") or "denied". */
    private fun mediaAccess(kind: String): String {
        val granted = { p: String -> checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED }
        val perms = mediaPermissions(kind)
        return when {
            granted(perms[0]) -> "full"
            perms.size > 1 && granted(perms[1]) -> "partial"
            else -> "denied"
        }
    }

    private fun requestMedia(kind: String, result: MethodChannel.Result) {
        if (mediaAccess(kind) == "full") {
            result.success("full")
            return
        }
        permissionResult?.second?.success(mediaAccess(permissionResult!!.first))
        permissionResult = kind to result
        requestPermissions(mediaPermissions(kind), PERMISSION)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != PERMISSION) return
        val (kind, result) = permissionResult ?: return
        permissionResult = null
        result.success(mediaAccess(kind))
    }

    private fun export(call: MethodCall, result: MethodChannel.Result) {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATIONS)
        }
        ExportService.start(
            this, flutterEngine ?: error("편집기를 시작할 수 없습니다"),
            call.argument<Number>("engine")!!.toLong(),
            call.argument<Int>("width")!!,
            call.argument<Int>("height")!!,
            call.argument<Int>("fps") ?: 30,
            call.argument<Int>("bitrate") ?: 12_000_000,
            progress = { p -> channel.invokeMethod("exportProgress", p.toDouble()) },
            complete = { uri, error ->
                if (error == null) result.success(uri?.toString())
                else result.error("export", error.message ?: error.toString(), null)
            },
        )
    }

    // Keep Dart and its native engine alive if the Activity is destroyed mid-export.
    override fun shouldDestroyEngineWithHost(): Boolean = !ExportService.owns(flutterEngine)

    override fun onDestroy() {
        ExportService.hostDestroyed(flutterEngine)
        preview?.release()
        player?.release()
        player = null
        super.onDestroy()
    }

    companion object {
        private const val PICK = 4201
        private const val PERMISSION = 4202
        private const val NOTIFICATIONS = 4203
    }
}

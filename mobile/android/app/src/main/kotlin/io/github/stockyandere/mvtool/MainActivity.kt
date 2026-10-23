package io.github.stockyandere.mvtool

import android.content.Intent
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** Everything the Flutter UI needs from Android: pickers, music playback and export. */
class MainActivity : FlutterActivity() {
    private lateinit var channel: MethodChannel
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private val importer by lazy { Importer(this) }
    private var pending: Pair<String, MethodChannel.Result>? = null
    private var player: MediaPlayer? = null
    private val cancelExport = AtomicBoolean(false)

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
                val intent = if (Build.VERSION.SDK_INT >= 33) {
                    Intent(MediaStore.ACTION_PICK_IMAGES).apply {
                        if (multiple) putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, MediaStore.getPickImagesMaxLimit())
                    }
                } else {
                    Intent(Intent.ACTION_GET_CONTENT).apply {
                        type = "image/*"
                        addCategory(Intent.CATEGORY_OPENABLE)
                        putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple)
                    }
                }
                pick(intent, "images", result)
            }
            "pickFile" -> {
                val kind = call.argument<String>("kind") ?: "audio"
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    // Subtitle files rarely have a registered type, so allow anything.
                    type = if (kind == "audio") "audio/*" else "*/*"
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
                cancelExport.set(true)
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

    private fun pick(intent: Intent, kind: String, result: MethodChannel.Result) {
        pending?.second?.success(null)
        pending = kind to result
        @Suppress("DEPRECATION")
        startActivityForResult(intent, PICK)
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
        worker.execute {
            try {
                if (kind == "images") {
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
                } else {
                    val file = importer.copy(uris[0])
                    main.post { result.success(file) }
                }
            } catch (e: Exception) {
                main.post { result.error("import", e.message ?: e.toString(), null) }
            }
        }
    }

    private fun export(call: MethodCall, result: MethodChannel.Result) {
        cancelExport.set(false)
        val exporter = Exporter(
            this,
            call.argument<Number>("engine")!!.toLong(),
            call.argument<Int>("width")!!,
            call.argument<Int>("height")!!,
            call.argument<Int>("fps") ?: 30,
            call.argument<Int>("bitrate") ?: 12_000_000,
            progress = { p -> main.post { channel.invokeMethod("exportProgress", p.toDouble()) } },
            cancelled = { cancelExport.get() },
        )
        Thread {
            try {
                val uri = exporter.run()
                main.post { result.success(uri.toString()) }
            } catch (e: Exporter.Cancelled) {
                main.post { result.success(null) }
            } catch (e: Throwable) {
                main.post { result.error("export", e.message ?: e.toString(), null) }
            }
        }.start()
    }

    override fun onDestroy() {
        player?.release()
        player = null
        super.onDestroy()
    }

    companion object {
        private const val PICK = 4201
    }
}

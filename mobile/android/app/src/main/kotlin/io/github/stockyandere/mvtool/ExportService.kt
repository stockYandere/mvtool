package io.github.stockyandere.mvtool

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import io.flutter.embedding.engine.FlutterEngine
import java.util.concurrent.atomic.AtomicBoolean

/** Owns the export independently of the Activity, including when the screen is off. */
class ExportService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val notifications get() = getSystemService(NotificationManager::class.java)
    private var working = false
    private var wakeLock: PowerManager.WakeLock? = null
    private var lastUpdate = 0L

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        notifications.createNotificationChannel(
            NotificationChannel(CHANNEL, "영상 내보내기", NotificationManager.IMPORTANCE_LOW),
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == CANCEL) {
            cancel()
            if (!working) stopSelf()
            return START_NOT_STICKY
        }
        if (working) return START_NOT_STICKY
        val request = active ?: run { stopSelf(); return START_NOT_STICKY }
        working = true
        try {
            val type = if (Build.VERSION.SDK_INT >= 35) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING
            } else {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            }
            startForeground(NOTIFICATION, notification(0f), type)
            wakeLock = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mvtool:export").apply {
                    acquire(6 * 60 * 60 * 1000L)
                }
        } catch (e: Throwable) {
            finish(request, null, e)
            return START_NOT_STICKY
        }
        Thread({
            var uri: Uri? = null
            var failure: Throwable? = null
            try {
                uri = Exporter(
                    applicationContext, request.engine, request.width, request.height,
                    request.fps, request.bitrate,
                    progress = { p -> main.post {
                        if (active === request) {
                            runCatching { request.progress(p) }
                            val now = SystemClock.elapsedRealtime()
                            if (now - lastUpdate >= 1000 || p >= 0.98f) {
                                lastUpdate = now
                                runCatching { notifications.notify(NOTIFICATION, notification(p)) }
                            }
                        }
                    } },
                    cancelled = { request.cancelled.get() },
                ).run()
            } catch (_: Exporter.Cancelled) {
                // A requested cancellation returns null rather than an error.
            } catch (e: Throwable) {
                failure = e
            } finally {
                main.post { finish(request, uri, failure) }
            }
        }, "mvtool-export").start()
        // A killed process cannot resume its native job; never restart with a stale pointer.
        return START_NOT_STICKY
    }

    private fun finish(request: Request, uri: Uri?, error: Throwable?) {
        if (active !== request) return
        active = null
        working = false
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        stopForeground(STOP_FOREGROUND_REMOVE)
        if (uri != null || error != null) {
            val builder = Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_upload_done)
                .setContentTitle(if (uri != null) "영상 저장 완료" else "내보내기 실패")
                .setContentText(if (uri != null) "Movies/MV Tool에 저장했습니다" else error?.message)
                .setAutoCancel(true)
            val open = if (uri != null) {
                Intent(Intent.ACTION_VIEW).setDataAndType(uri, "video/mp4")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } else Intent(this, MainActivity::class.java)
            builder.setContentIntent(PendingIntent.getActivity(this, 1, open, PENDING_FLAGS))
            runCatching { notifications.notify(RESULT_NOTIFICATION, builder.build()) }
        }
        // The originating Activity may have been destroyed while exporting.
        runCatching { request.complete(uri, error) }
        if (request.hostDestroyed) request.flutterEngine.destroy()
        stopSelf()
    }

    private fun notification(p: Float): Notification {
        val phase = when {
            p < 0.01f -> "음악 불러오는 중"
            p < 0.10f -> "음악 인코딩 중"
            p < 0.98f -> "영상 만드는 중"
            else -> "갤러리에 저장 중"
        }
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PENDING_FLAGS)
        val cancel = PendingIntent.getService(this, 0, Intent(this, ExportService::class.java).setAction(CANCEL), PENDING_FLAGS)
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setContentTitle("MV Tool · 내보내기")
            .setContentText("${(p * 100).toInt()}% · $phase")
            .setContentIntent(open)
            .setProgress(100, (p * 100).toInt(), p < 0.01f)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(Notification.Action.Builder(null, "취소", cancel).build())
            .build()
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        cancel()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        cancel()
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        super.onDestroy()
    }

    private class Request(
        val flutterEngine: FlutterEngine,
        val engine: Long, val width: Int, val height: Int, val fps: Int, val bitrate: Int,
        val progress: (Float) -> Unit,
        val complete: (Uri?, Throwable?) -> Unit,
        val cancelled: AtomicBoolean = AtomicBoolean(false),
        var hostDestroyed: Boolean = false,
    )

    companion object {
        private const val CHANNEL = "mvtool-export"
        private const val NOTIFICATION = 2001
        private const val RESULT_NOTIFICATION = 2002
        private const val CANCEL = "io.github.stockyandere.mvtool.CANCEL_EXPORT"
        private const val PENDING_FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        private var active: Request? = null

        fun owns(engine: FlutterEngine?) = active?.flutterEngine === engine && engine != null

        fun hostDestroyed(engine: FlutterEngine?) {
            active?.takeIf { it.flutterEngine === engine }?.hostDestroyed = true
        }

        fun cancel() { active?.cancelled?.set(true) }

        /** Called from the visible Activity, before returning to the home screen. */
        fun start(
            context: Context, flutterEngine: FlutterEngine,
            engine: Long, width: Int, height: Int, fps: Int, bitrate: Int,
            progress: (Float) -> Unit, complete: (Uri?, Throwable?) -> Unit,
        ) {
            check(active == null) { "이미 내보내기 중입니다. 알림에서 진행 상황을 확인해 주세요." }
            val request = Request(flutterEngine, engine, width, height, fps, bitrate, progress, complete)
            active = request
            try {
                context.startForegroundService(Intent(context, ExportService::class.java))
            } catch (e: Throwable) {
                active = null
                throw e
            }
        }
    }
}

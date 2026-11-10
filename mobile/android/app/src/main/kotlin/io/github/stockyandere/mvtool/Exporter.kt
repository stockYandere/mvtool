package io.github.stockyandere.mvtool

import android.content.ContentValues
import android.content.Context
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Encodes the engine's project to H.264 + AAC MP4 with the phone's hardware
 * encoder. Rust renders every frame straight into the encoder's YUV planes and
 * mixes the soundtrack; this class only drives MediaCodec and MediaMuxer.
 */
class Exporter(
    private val context: Context,
    private val engine: Long,
    private val width: Int,
    private val height: Int,
    private val fps: Int,
    private val bitrate: Int,
    private val progress: (Float) -> Unit,
    private val cancelled: () -> Boolean,
) {
    class Cancelled : Exception("cancelled")

    private class Sample(val data: ByteArray, val timeUs: Long, val flags: Int)

    private class EncodedAudio(val format: MediaFormat, val samples: List<Sample>)

    /** Runs the export and returns the saved video's content URI. */
    fun run(): Uri {
        val job = Native.exportBegin(engine, width, height, fps)
        val out = File(context.cacheDir, "export.mp4")
        out.delete()
        try {
            val audio = encodeAudio(job)
            encodeVideo(job, out, audio)
            return publish(out)
        } finally {
            Native.exportEnd(job)
            out.delete()
        }
    }

    private fun encodeAudio(job: Long): EncodedAudio? {
        val rate = Native.exportInfo(job, 4).toInt()
        val total = Native.exportInfo(job, 5)
        if (rate <= 0 || total <= 0) return null
        val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, rate, 2).apply {
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            setInteger(MediaFormat.KEY_BIT_RATE, 192_000)
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16_384)
        }
        val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        codec.start()
        val pcm = ByteBuffer.allocateDirect(4096 * 4).order(ByteOrder.LITTLE_ENDIAN)
        val samples = ArrayList<Sample>()
        var outFormat: MediaFormat? = null
        var done = 0L
        var inputDone = false
        val info = MediaCodec.BufferInfo()
        try {
            while (true) {
                if (cancelled()) throw Cancelled()
                if (!inputDone) {
                    val index = codec.dequeueInputBuffer(10_000)
                    if (index >= 0) {
                        val buf = codec.getInputBuffer(index)!!
                        buf.clear()
                        pcm.clear()
                        val room = minOf(buf.remaining(), pcm.capacity()) / 4
                        pcm.limit(room * 4)
                        val n = Native.exportAudio(job, done, pcm.slice())
                        val timeUs = done * 1_000_000 / rate
                        if (n <= 0) {
                            codec.queueInputBuffer(index, 0, 0, timeUs, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            pcm.limit(n * 4)
                            pcm.position(0)
                            buf.put(pcm)
                            codec.queueInputBuffer(index, 0, n * 4, timeUs, 0)
                            done += n
                        }
                    }
                }
                val out = codec.dequeueOutputBuffer(info, 10_000)
                when {
                    out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> outFormat = codec.outputFormat
                    out >= 0 -> {
                        val buf = codec.getOutputBuffer(out)!!
                        if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            val bytes = ByteArray(info.size)
                            buf.position(info.offset)
                            buf.get(bytes)
                            samples.add(Sample(bytes, info.presentationTimeUs, info.flags))
                        }
                        codec.releaseOutputBuffer(out, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
                    }
                }
            }
        } finally {
            codec.stop()
            codec.release()
        }
        return outFormat?.let { EncodedAudio(it, samples) }
    }

    private fun slice(buf: ByteBuffer, offset: Int, length: Int): ByteBuffer {
        val d = buf.duplicate()
        d.limit(minOf(buf.capacity(), offset + length))
        d.position(minOf(offset, d.limit()))
        return d.slice()
    }

    /** Hands one frame to the encoder input [index]; returns its time or -1 at the end. */
    private fun fillFrame(job: Long, codec: MediaCodec, index: Int, w: Int, h: Int): Long {
        val image = try {
            codec.getInputImage(index)
        } catch (e: IllegalStateException) {
            null
        }
        if (image != null) {
            val p = image.planes
            return Native.exportFrame(
                job,
                p[0].buffer, p[0].rowStride, p[0].pixelStride,
                p[1].buffer, p[1].rowStride, p[1].pixelStride,
                p[2].buffer, p[2].rowStride, p[2].pixelStride,
            )
        }
        // No Image API for this encoder: lay out the buffer as its input format says.
        val buf = codec.getInputBuffer(index)!!
        val f = codec.inputFormat
        val stride = if (f.containsKey("stride")) f.getInteger("stride").coerceAtLeast(w) else w
        val slice = if (f.containsKey("slice-height")) f.getInteger("slice-height").coerceAtLeast(h) else h
        val planar = f.containsKey(MediaFormat.KEY_COLOR_FORMAT) &&
            f.getInteger(MediaFormat.KEY_COLOR_FORMAT) == MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Planar
        val ySize = stride * slice
        val y = slice(buf, 0, ySize)
        return if (planar) {
            val cSize = (stride / 2) * (slice / 2)
            Native.exportFrame(job, y, stride, 1, slice(buf, ySize, cSize), stride / 2, 1, slice(buf, ySize + cSize, cSize), stride / 2, 1)
        } else {
            val c = ySize
            Native.exportFrame(job, y, stride, 1, slice(buf, c, stride * slice / 2), stride, 2, slice(buf, c + 1, stride * slice / 2), stride, 2)
        }
    }

    private fun encodeVideo(job: Long, file: File, audio: EncodedAudio?) {
        val w = Native.exportInfo(job, 0).toInt()
        val h = Native.exportInfo(job, 1).toInt()
        val rate = Native.exportInfo(job, 2).toInt()
        val frames = Native.exportInfo(job, 3).coerceAtLeast(1)
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, rate)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            // The frames are BT.709 limited range (see to_yuv in the engine): say so,
            // or players guess and the colours shift a little.
            setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
            setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
            setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
        }
        val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        codec.start()
        val muxer = MediaMuxer(file.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        var videoTrack = -1
        var audioTrack = -1
        var audioNext = 0
        var started = false
        var inputDone = false
        var sent = 0L
        var lastUs = 0L
        val info = MediaCodec.BufferInfo()

        fun writeAudioUpTo(timeUs: Long) {
            val a = audio ?: return
            while (audioNext < a.samples.size && a.samples[audioNext].timeUs <= timeUs) {
                val s = a.samples[audioNext++]
                val i = MediaCodec.BufferInfo().apply { set(0, s.data.size, s.timeUs, s.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) }
                muxer.writeSampleData(audioTrack, ByteBuffer.wrap(s.data), i)
            }
        }

        try {
            while (true) {
                if (cancelled()) throw Cancelled()
                if (!inputDone) {
                    val index = codec.dequeueInputBuffer(10_000)
                    if (index >= 0) {
                        val timeUs = fillFrame(job, codec, index, w, h)
                        if (timeUs < 0) {
                            codec.queueInputBuffer(index, 0, 0, lastUs + 1_000_000L / rate, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            codec.queueInputBuffer(index, 0, w * h * 3 / 2, timeUs, 0)
                            lastUs = timeUs
                            sent++
                            if (sent % 5 == 0L) progress(sent.toFloat() / frames)
                        }
                    }
                }
                val out = codec.dequeueOutputBuffer(info, 10_000)
                when {
                    out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                        videoTrack = muxer.addTrack(codec.outputFormat)
                        if (audio != null) audioTrack = muxer.addTrack(audio.format)
                        muxer.start()
                        started = true
                    }
                    out >= 0 -> {
                        val buf = codec.getOutputBuffer(out)!!
                        if (started && info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            buf.position(info.offset)
                            buf.limit(info.offset + info.size)
                            muxer.writeSampleData(videoTrack, buf, info)
                            writeAudioUpTo(info.presentationTimeUs)
                        }
                        codec.releaseOutputBuffer(out, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
                    }
                }
            }
            if (!started) throw IllegalStateException("encoder produced no video")
            writeAudioUpTo(Long.MAX_VALUE)
            muxer.stop()
        } finally {
            codec.stop()
            codec.release()
            muxer.release()
        }
        progress(1f)
    }

    /** Copies the finished file into Movies/MV Tool where the gallery finds it. */
    private fun publish(file: File): Uri {
        val name = "MVTool_" + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date()) + ".mp4"
        val values = ContentValues().apply {
            put(MediaStore.Video.Media.DISPLAY_NAME, name)
            put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
            put(MediaStore.Video.Media.RELATIVE_PATH, Environment.DIRECTORY_MOVIES + "/MV Tool")
            put(MediaStore.Video.Media.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val uri = resolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values)
            ?: throw IllegalStateException("갤러리에 저장할 수 없습니다")
        try {
            resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
        } catch (e: Exception) {
            // Don't leave a half-written, hidden entry behind (e.g. storage full).
            resolver.delete(uri, null, null)
            throw e
        }
        values.clear()
        values.put(MediaStore.Video.Media.IS_PENDING, 0)
        resolver.update(uri, values, null, null)
        return uri
    }
}

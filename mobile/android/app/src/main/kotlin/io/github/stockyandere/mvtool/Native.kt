package io.github.stockyandere.mvtool

import java.nio.ByteBuffer

/** The Rust engine (libmv_mobile.so); the same library Dart opens through dart:ffi. */
object Native {
    init {
        System.loadLibrary("mv_mobile")
    }

    /** Starts exporting the engine's project; throws with a readable message on failure. */
    external fun exportBegin(engine: Long, width: Int, height: Int, fps: Int): Long

    external fun exportEnd(job: Long)

    /** 0 width, 1 height, 2 fps, 3 frames, 4 audio sample rate (0 = none), 5 audio frames. */
    external fun exportInfo(job: Long, what: Int): Long

    /** Writes the next frame into YUV planes; returns its time in µs, or -1 after the last one. */
    external fun exportFrame(
        job: Long,
        y: ByteBuffer, yRow: Int, yPixel: Int,
        u: ByteBuffer, uRow: Int, uPixel: Int,
        v: ByteBuffer, vRow: Int, vPixel: Int,
    ): Long

    /** Fills a direct buffer with 16-bit stereo PCM from frame [first]; returns frames written. */
    external fun exportAudio(job: Long, first: Long, buf: ByteBuffer): Int
}

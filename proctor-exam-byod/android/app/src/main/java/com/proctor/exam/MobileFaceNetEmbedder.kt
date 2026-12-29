package com.proctor.exam

import android.app.ActivityManager
import android.content.Context
import android.graphics.Rect
import org.tensorflow.lite.Interpreter
import java.io.FileInputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.FileChannel
import kotlin.math.sqrt

/**
 * Decision D1: Bundled MobileFaceNet TFLite embedder (~5.2 MB asset at `assets/models/mobilefacenet.tflite`).
 * - Threshold >= 0.60 when running TFLite MobileFaceNet/ArcFace.
 * - Automatic fallback to lightweight 128-dim Rust Y-plane descriptor (`legacy_128`, threshold 0.72)
 *   when device total RAM < 3 GB or if TFLite initialization fails.
 */
class MobileFaceNetEmbedder(context: Context) : FaceEmbedder {
    companion object {
        private const val MODEL_ASSET_PATH = "models/mobilefacenet.tflite"
        private const val MIN_RAM_BYTES_FOR_TFLITE = 3L * 1024L * 1024L * 1024L
        const val THRESHOLD_ARCFACE = 0.60f
        const val THRESHOLD_LEGACY = 0.72f
    }

    private val fallback = RustYPlaneFaceEmbedder()
    private var interpreter: Interpreter? = null
    private var inputWidth = 112
    private var inputHeight = 112
    private var outputDim = 128

    var embeddingVersion: String = "legacy_128"
        private set

    var recommendedThreshold: Float = THRESHOLD_LEGACY
        private set

    init {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager
        val memInfo = ActivityManager.MemoryInfo()
        am?.getMemoryInfo(memInfo)
        val hasEnoughRam = memInfo.totalMem >= MIN_RAM_BYTES_FOR_TFLITE

        if (hasEnoughRam) {
            try {
                val modelBuffer = loadModelFile(context, MODEL_ASSET_PATH)
                val opts = Interpreter.Options().apply {
                    setNumThreads(2)
                }
                val interp = Interpreter(modelBuffer, opts)
                val inShape = interp.getInputTensor(0).shape() // [1, H, W, 3]
                val outShape = interp.getOutputTensor(0).shape() // [1, D]
                if (inShape.size == 4 && outShape.size == 2 && outShape[1] >= 16) {
                    inputHeight = inShape[1]
                    inputWidth = inShape[2]
                    outputDim = outShape[1]
                    interpreter = interp
                    embeddingVersion = if (outputDim >= 512) "arcface_512" else "mobilefacenet_$outputDim"
                    recommendedThreshold = THRESHOLD_ARCFACE
                } else {
                    interp.close()
                }
            } catch (_: Exception) {
                interpreter = null
                embeddingVersion = "legacy_128"
                recommendedThreshold = THRESHOLD_LEGACY
            }
        }
    }

    private fun loadModelFile(context: Context, assetPath: String): ByteBuffer {
        val afd = context.assets.openFd(assetPath)
        FileInputStream(afd.fileDescriptor).use { fis ->
            return fis.channel.map(FileChannel.MapMode.READ_ONLY, afd.startOffset, afd.declaredLength)
        }
    }

    fun getNativeOutputDim(): Int = if (interpreter != null) outputDim else 128

    override fun embed(yPlane: ByteArray, width: Int, height: Int, box: Rect): FloatArray? {
        val interp = interpreter ?: return fallback.embed(yPlane, width, height, box)
        return runTflite(interp, yPlane, width, height, box) ?: fallback.embed(yPlane, width, height, box)
    }

    /**
     * Generates an embedding matching the server-enrolled dimension when known.
     * Prevents dimension mismatch if the school enrolled a legacy 128-dim descriptor.
     */
    fun embedForTargetDim(
        yPlane: ByteArray,
        width: Int,
        height: Int,
        box: Rect,
        targetDim: Int,
    ): Pair<FloatArray?, Float> {
        val interp = interpreter
        if (interp != null && (targetDim == outputDim || targetDim <= 0)) {
            val vec = runTflite(interp, yPlane, width, height, box)
            if (vec != null) return vec to THRESHOLD_ARCFACE
        }
        return fallback.embed(yPlane, width, height, box) to THRESHOLD_LEGACY
    }

    private fun runTflite(
        interp: Interpreter,
        yPlane: ByteArray,
        width: Int,
        height: Int,
        box: Rect,
    ): FloatArray? {
        return try {
            val x0 = box.left.coerceIn(0, (width - 1).coerceAtLeast(0))
            val y0 = box.top.coerceIn(0, (height - 1).coerceAtLeast(0))
            val x1 = box.right.coerceIn(x0 + 1, width)
            val y1 = box.bottom.coerceIn(y0 + 1, height)
            val roiW = (x1 - x0).coerceAtLeast(1)
            val roiH = (y1 - y0).coerceAtLeast(1)

            val input = ByteBuffer.allocateDirect(4 * inputHeight * inputWidth * 3)
                .order(ByteOrder.nativeOrder())
            for (dy in 0 until inputHeight) {
                val sy = (y0 + (dy * roiH) / inputHeight).coerceIn(0, height - 1)
                val rowOff = sy * width
                for (dx in 0 until inputWidth) {
                    val sx = (x0 + (dx * roiW) / inputWidth).coerceIn(0, width - 1)
                    val luma = yPlane[rowOff + sx].toInt() and 0xFF
                    val norm = (luma - 127.5f) / 128.0f
                    input.putFloat(norm)
                    input.putFloat(norm)
                    input.putFloat(norm)
                }
            }
            input.rewind()

            val output = Array(1) { FloatArray(outputDim) }
            interp.run(input, output)
            val vec = output[0]
            var normSq = 0.0
            for (v in vec) normSq += (v * v).toDouble()
            val norm = sqrt(normSq).toFloat()
            if (norm > 1e-6f) {
                for (i in vec.indices) vec[i] /= norm
            }
            vec
        } catch (_: Exception) {
            null
        }
    }

    fun close() {
        try {
            interpreter?.close()
        } catch (_: Exception) {
        }
        interpreter = null
    }
}

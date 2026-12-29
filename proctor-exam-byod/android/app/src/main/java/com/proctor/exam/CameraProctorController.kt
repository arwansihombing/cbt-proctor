package com.proctor.exam

import android.content.Context
import android.graphics.ImageFormat
import android.graphics.Rect
import android.graphics.YuvImage
import android.util.Base64
import android.util.Size
import androidx.annotation.OptIn
import androidx.camera.core.CameraSelector
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.face.Face
import com.google.mlkit.vision.face.FaceDetection
import com.google.mlkit.vision.face.FaceDetectorOptions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/**
 * Pluggable face embedder interface.
 * Default uses Rust's zero-dependency 128-dim Y-plane descriptor;
 * can be swapped with a TFLite MobileFaceNet (128/512-dim) model in production.
 */
interface FaceEmbedder {
    fun embed(yPlane: ByteArray, width: Int, height: Int, box: Rect): FloatArray?
}

class RustYPlaneFaceEmbedder : FaceEmbedder {
    override fun embed(yPlane: ByteArray, width: Int, height: Int, box: Rect): FloatArray? {
        return ProctorBridge.nativeExtractFaceDescriptor(
            yPlane,
            width,
            height,
            box.left.coerceAtLeast(0),
            box.top.coerceAtLeast(0),
            box.right.coerceAtMost(width),
            box.bottom.coerceAtMost(height),
        )
    }
}

data class PreflightFrontResult(
    val success: Boolean,
    val jpegFramesBase64: List<String>,
    val fallbackEmbedding: FloatArray?,
    val message: String,
)

data class PreflightBackResult(
    val success: Boolean,
    val message: String,
)

/**
 * Lightweight CameraX controller tuned for 2GB RAM BYOD devices:
 * - Resolution locked to 320x240 YUV_420_888
 * - ZERO PreviewView (no GPU/surface memory overhead)
 * - Single reused ByteArray for Y-plane extraction (minimal GC)
 * - Adaptive frame skipping driven by Rust Core state machine
 * - Sequential Front <-> Back camera switching every 180s (never concurrent!)
 */
class CameraProctorController(
    private val context: Context,
    private val lifecycleOwner: LifecycleOwner,
    private val embedder: FaceEmbedder = RustYPlaneFaceEmbedder(),
) {
    private val analysisExecutor = Executors.newSingleThreadExecutor()
    private val detector = FaceDetection.getClient(
        FaceDetectorOptions.Builder()
            .setPerformanceMode(FaceDetectorOptions.PERFORMANCE_MODE_FAST)
            .setContourMode(FaceDetectorOptions.CONTOUR_MODE_NONE)
            .setLandmarkMode(FaceDetectorOptions.LANDMARK_MODE_NONE)
            .setClassificationMode(FaceDetectorOptions.CLASSIFICATION_MODE_NONE)
            .setMinFaceSize(0.25f)
            .build()
    )

    private var cameraProvider: ProcessCameraProvider? = null
    private var switchJob: Job? = null
    private val isSwitching = AtomicBoolean(false)
    private val isRunningExam = AtomicBoolean(false)
    private val lastProcessedMs = AtomicLong(0L)
    private val lastFaceReverifyMs = AtomicLong(0L)
    private val periodicFaceIntervalMs = 300_000L // T18 / D3: 5 minutes
    @Volatile
    private var targetIntervalMs: Long = 650L
    @Volatile
    private var periodicStoredEmbedding: FloatArray? = null
    @Volatile
    private var periodicThreshold: Float = 0.60f
    private var onPeriodicFaceMismatch: ((FaceVerifyResult) -> Unit)? = null

    // Reused buffer for Y-plane to prevent per-frame allocations on 2GB RAM
    private var reusedYBuffer = ByteArray(320 * 240)

    private suspend fun getProvider(): ProcessCameraProvider {
        cameraProvider?.let { return it }
        return suspendCancellableCoroutine { cont ->
            val future = ProcessCameraProvider.getInstance(context)
            future.addListener({
                try {
                    val provider = future.get()
                    cameraProvider = provider
                    cont.resume(provider)
                } catch (e: Exception) {
                    cont.resumeWithException(e)
                }
            }, ContextCompat.getMainExecutor(context))
        }
    }

    private fun buildAnalysis(): ImageAnalysis {
        val resolutionSelector = ResolutionSelector.Builder()
            .setResolutionStrategy(
                ResolutionStrategy(
                    Size(320, 240),
                    ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
                )
            )
            .build()

        return ImageAnalysis.Builder()
            .setResolutionSelector(resolutionSelector)
            .setOutputImageFormat(ImageAnalysis.OUTPUT_IMAGE_FORMAT_YUV_420_888)
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .build()
    }

    private fun copyYPlane(imageProxy: ImageProxy): ByteArray {
        val plane = imageProxy.planes[0]
        val width = imageProxy.width
        val height = imageProxy.height
        val needed = width * height
        if (reusedYBuffer.size != needed) {
            reusedYBuffer = ByteArray(needed)
        }
        val buffer = plane.buffer
        buffer.rewind()
        val rowStride = plane.rowStride
        val pixelStride = plane.pixelStride

        if (pixelStride == 1 && rowStride == width) {
            buffer.get(reusedYBuffer, 0, needed)
        } else {
            var dst = 0
            for (row in 0 until height) {
                val rowStart = row * rowStride
                for (col in 0 until width) {
                    reusedYBuffer[dst++] = buffer.get(rowStart + col * pixelStride)
                }
            }
        }
        return reusedYBuffer
    }

    private fun encodeYuvToCompactJpegBase64(imageProxy: ImageProxy): String {
        val w = imageProxy.width
        val h = imageProxy.height
        val yPlane = imageProxy.planes[0]
        val uPlane = imageProxy.planes[1]
        val vPlane = imageProxy.planes[2]

        val nv21 = ByteArray(w * h + (w * h) / 2)
        // Copy Y
        val yBuf = yPlane.buffer
        yBuf.rewind()
        var pos = 0
        for (r in 0 until h) {
            for (c in 0 until w) {
                nv21[pos++] = yBuf.get(r * yPlane.rowStride + c * yPlane.pixelStride)
            }
        }
        // Interleave VU for NV21
        val uBuf = uPlane.buffer
        val vBuf = vPlane.buffer
        val chromaH = h / 2
        val chromaW = w / 2
        for (r in 0 until chromaH) {
            for (c in 0 until chromaW) {
                nv21[pos++] = vBuf.get(r * vPlane.rowStride + c * vPlane.pixelStride)
                nv21[pos++] = uBuf.get(r * uPlane.rowStride + c * uPlane.pixelStride)
            }
        }

        val yuvImage = YuvImage(nv21, ImageFormat.NV21, w, h, null)
        val out = ByteArrayOutputStream(20_000)
        // Quality 65 at 320x240 yields ~12-25 KB JPEG
        yuvImage.compressToJpeg(Rect(0, 0, w, h), 65, out)
        return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
    }

    private suspend fun detectFaces(imageProxy: ImageProxy): List<Face> =
        suspendCancellableCoroutine { cont ->
            @OptIn(ExperimentalGetImage::class)
            val mediaImage = imageProxy.image
            if (mediaImage == null) {
                cont.resume(emptyList())
                return@suspendCancellableCoroutine
            }
            val input = InputImage.fromMediaImage(mediaImage, imageProxy.imageInfo.rotationDegrees)
            detector.process(input)
                .addOnSuccessListener { faces -> cont.resume(faces) }
                .addOnFailureListener { cont.resume(emptyList()) }
        }

    suspend fun unbindAllSafe() {
        withContext(Dispatchers.Main) {
            try {
                cameraProvider?.unbindAll()
            } catch (_: Exception) {
            }
        }
    }

    /**
     * Pre-Flight Step 2: Check front camera brightness + exactly 1 face, capture 2 light JPEGs.
     */
    suspend fun runPreflightFrontCamera(timeoutMs: Long = 12_000L): PreflightFrontResult {
        val provider = getProvider()
        unbindAllSafe()
        delay(300)

        val frames = mutableListOf<String>()
        var lastReason = "Wajah belum terdeteksi di kamera depan"
        var capturedEmbedding: FloatArray? = null
        val done = AtomicBoolean(false)

        return withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { cont ->
                val analysis = buildAnalysis()
                var dropped = 0
                val startTime = System.currentTimeMillis()

                analysis.setAnalyzer(analysisExecutor) { proxy ->
                    if (done.get()) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    if (dropped < 2) {
                        dropped++
                        proxy.close()
                        return@setAnalyzer
                    }
                    if (System.currentTimeMillis() - startTime > timeoutMs) {
                        if (done.compareAndSet(false, true)) {
                            proxy.close()
                            cont.resume(PreflightFrontResult(false, emptyList(), null, lastReason))
                        } else {
                            proxy.close()
                        }
                        return@setAnalyzer
                    }

                    val yBytes = copyYPlane(proxy)
                    val lum = ProctorBridge.checkLuminance(yBytes, proxy.width, proxy.height)
                    if (!lum.isValid) {
                        lastReason = lum.reason
                        proxy.close()
                        return@setAnalyzer
                    }

                    @OptIn(ExperimentalGetImage::class)
                    val mediaImage = proxy.image
                    if (mediaImage == null) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    val input = InputImage.fromMediaImage(mediaImage, proxy.imageInfo.rotationDegrees)
                    val w = proxy.width
                    val h = proxy.height
                    detector.process(input)
                        .addOnSuccessListener { faces ->
                            if (done.get()) return@addOnSuccessListener
                            when {
                                faces.isEmpty() -> lastReason = "Tidak ada wajah terdeteksi"
                                faces.size > 1 -> lastReason = "Terdeteksi ${faces.size} wajah (wajib tepat 1)"
                                else -> {
                                    val jpeg = encodeYuvToCompactJpegBase64(proxy)
                                    frames.add(jpeg)
                                    if (capturedEmbedding == null) {
                                        capturedEmbedding = embedder.embed(yBytes, w, h, faces[0].boundingBox)
                                    }
                                    if (frames.size >= 2 && done.compareAndSet(false, true)) {
                                        cont.resume(
                                            PreflightFrontResult(
                                                success = true,
                                                jpegFramesBase64 = frames.toList(),
                                                fallbackEmbedding = capturedEmbedding,
                                                message = "Wajah terdeteksi jelas (${frames.size} foto siap verifikasi)",
                                            )
                                        )
                                    }
                                }
                            }
                        }
                        .addOnFailureListener {
                            lastReason = "Gagal mendeteksi wajah"
                        }
                        .addOnCompleteListener {
                            proxy.close()
                        }
                }

                try {
                    provider.bindToLifecycle(
                        lifecycleOwner,
                        CameraSelector.DEFAULT_FRONT_CAMERA,
                        analysis,
                    )
                } catch (e: Exception) {
                    if (done.compareAndSet(false, true)) {
                        cont.resume(
                            PreflightFrontResult(false, emptyList(), null, "Kamera depan gagal dibuka: ${e.message}")
                        )
                    }
                }

                cont.invokeOnCancellation {
                    done.set(true)
                    provider.unbindAll()
                }
            }.also {
                unbindAllSafe()
            }
        }
    }

    /**
     * Pre-Flight Step 3: Open back camera ~2s after unbinding front, verify lens is not covered/black.
     */
    suspend fun runPreflightBackCamera(): PreflightBackResult {
        val provider = getProvider()
        unbindAllSafe()
        delay(400) // Give camera HAL time to settle on low-RAM phones

        val done = AtomicBoolean(false)
        var validFrames = 0
        var lastReason = "Kamera belakang belum menghasilkan frame valid"

        return withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { cont ->
                val analysis = buildAnalysis()
                var dropped = 0
                val startTime = System.currentTimeMillis()

                analysis.setAnalyzer(analysisExecutor) { proxy ->
                    if (done.get()) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    if (dropped < 2) {
                        dropped++
                        proxy.close()
                        return@setAnalyzer
                    }
                    val yBytes = copyYPlane(proxy)
                    val lum = ProctorBridge.checkLuminance(yBytes, proxy.width, proxy.height)
                    proxy.close()

                    if (lum.isValid) {
                        validFrames++
                    } else {
                        lastReason = lum.reason
                    }

                    val elapsed = System.currentTimeMillis() - startTime
                    if (validFrames >= 2 && elapsed >= 1500) {
                        if (done.compareAndSet(false, true)) {
                            cont.resume(PreflightBackResult(true, "Kamera belakang normal (luma=${lum.meanLuma.toInt()})"))
                        }
                    } else if (elapsed >= 3500) {
                        if (done.compareAndSet(false, true)) {
                            cont.resume(PreflightBackResult(false, lastReason))
                        }
                    }
                }

                try {
                    provider.bindToLifecycle(
                        lifecycleOwner,
                        CameraSelector.DEFAULT_BACK_CAMERA,
                        analysis,
                    )
                } catch (e: Exception) {
                    if (done.compareAndSet(false, true)) {
                        cont.resume(PreflightBackResult(false, "Kamera belakang gagal dibuka: ${e.message}"))
                    }
                }

                cont.invokeOnCancellation {
                    done.set(true)
                    provider.unbindAll()
                }
            }.also {
                unbindAllSafe()
            }
        }
    }

    /**
     * Starts exam-time proctoring: front camera adaptive YUV loop + back camera check every 180 seconds.
     */
    fun startExamProctoring(
        scope: CoroutineScope,
        onDecision: (ProctorDecision) -> Unit,
        onCameraPhase: (String) -> Unit,
        storedEmbedding: FloatArray? = null,
        faceThreshold: Float = 0.60f,
        onFaceMismatch: ((FaceVerifyResult) -> Unit)? = null,
    ) {
        if (!isRunningExam.compareAndSet(false, true)) return
        periodicStoredEmbedding = storedEmbedding
        periodicThreshold = faceThreshold
        onPeriodicFaceMismatch = onFaceMismatch
        lastFaceReverifyMs.set(System.currentTimeMillis())

        scope.launch {
            bindFrontExamAnalyzer(onDecision)
            onCameraPhase("Kamera Depan Aktif")
        }

        switchJob?.cancel()
        switchJob = scope.launch(Dispatchers.Default) {
            while (isActive && isRunningExam.get()) {
                delay(180_000L) // 3 minutes
                if (!isRunningExam.get()) break
                if (isSwitching.compareAndSet(false, true)) {
                    try {
                        onCameraPhase("Inspeksi Kamera Belakang...")
                        runPeriodicBackCameraCheck(onDecision)
                    } finally {
                        if (isRunningExam.get()) {
                            unbindAllSafe()
                            delay(400L)
                            bindFrontExamAnalyzer(onDecision)
                            onCameraPhase("Kamera Depan Aktif")
                        }
                        isSwitching.set(false)
                    }
                }
            }
        }
    }

    private suspend fun bindFrontExamAnalyzer(onDecision: (ProctorDecision) -> Unit) {
        val provider = getProvider()
        unbindAllSafe()
        delay(300L)

        withContext(Dispatchers.Main) {
            if (!isRunningExam.get()) return@withContext
            val analysis = buildAnalysis()
            analysis.setAnalyzer(analysisExecutor) { proxy ->
                val now = System.currentTimeMillis()
                if (!isRunningExam.get() || now - lastProcessedMs.get() < targetIntervalMs) {
                    proxy.close()
                    return@setAnalyzer
                }
                lastProcessedMs.set(now)

                val yBytes = copyYPlane(proxy)
                val w = proxy.width
                val h = proxy.height

                @OptIn(ExperimentalGetImage::class)
                val mediaImage = proxy.image
                if (mediaImage == null) {
                    proxy.close()
                    return@setAnalyzer
                }
                val input = InputImage.fromMediaImage(mediaImage, proxy.imageInfo.rotationDegrees)
                detector.process(input)
                    .addOnSuccessListener { faces ->
                        val maxYaw = if (faces.size == 1) faces[0].headEulerAngleY else 0f
                        val decision = ProctorBridge.processFrontFrame(
                            timestampMs = now,
                            faceCount = faces.size,
                            headYawDeg = maxYaw,
                            yPlane = yBytes,
                            width = w,
                            height = h,
                        )
                        targetIntervalMs = decision.recommendedIntervalMs
                        onDecision(decision)

                        // T18 / D3: Periodic 5-min offline face check reusing existing front camera frame
                        val stored = periodicStoredEmbedding
                        if (stored != null && faces.size == 1 && decision.lockStatus == "ACTIVE") {
                            val elapsedFace = now - lastFaceReverifyMs.get()
                            if (elapsedFace >= periodicFaceIntervalMs) {
                                lastFaceReverifyMs.set(now)
                                val cand = if (embedder is MobileFaceNetEmbedder) {
                                    embedder.embedForTargetDim(yBytes, w, h, faces[0].boundingBox, stored.size).first
                                } else {
                                    embedder.embed(yBytes, w, h, faces[0].boundingBox)
                                }
                                if (cand != null && cand.size == stored.size) {
                                    val vr = ProctorBridge.verifyPeriodicFace(stored, cand, periodicThreshold)
                                    if (!vr.matched) {
                                        onPeriodicFaceMismatch?.invoke(vr)
                                    }
                                }
                            }
                        }
                    }
                    .addOnCompleteListener {
                        proxy.close()
                    }
            }

            try {
                provider.bindToLifecycle(
                    lifecycleOwner,
                    CameraSelector.DEFAULT_FRONT_CAMERA,
                    analysis,
                )
            } catch (_: Exception) {
            }
        }
    }

    private suspend fun runPeriodicBackCameraCheck(onDecision: (ProctorDecision) -> Unit) {
        val provider = getProvider()
        unbindAllSafe()
        delay(400L)

        val done = AtomicBoolean(false)
        withContext(Dispatchers.Main) {
            suspendCancellableCoroutine<Unit> { cont ->
                val analysis = buildAnalysis()
                var dropped = 0
                var checked = 0

                analysis.setAnalyzer(analysisExecutor) { proxy ->
                    if (done.get()) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    // Discard first frame after switching cameras
                    if (dropped < 1) {
                        dropped++
                        proxy.close()
                        return@setAnalyzer
                    }

                    val now = System.currentTimeMillis()
                    val yBytes = copyYPlane(proxy)
                    val w = proxy.width
                    val h = proxy.height

                    @OptIn(ExperimentalGetImage::class)
                    val mediaImage = proxy.image
                    if (mediaImage == null) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    val input = InputImage.fromMediaImage(mediaImage, proxy.imageInfo.rotationDegrees)
                    detector.process(input)
                        .addOnSuccessListener { faces ->
                            val decision = ProctorBridge.processBackFrame(
                                timestampMs = now,
                                faceCount = faces.size,
                                yPlane = yBytes,
                                width = w,
                                height = h,
                            )
                            onDecision(decision)
                            checked++
                            if ((faces.isNotEmpty() || checked >= 2) && done.compareAndSet(false, true)) {
                                cont.resume(Unit)
                            }
                        }
                        .addOnFailureListener {
                            checked++
                            if (checked >= 2 && done.compareAndSet(false, true)) {
                                cont.resume(Unit)
                            }
                        }
                        .addOnCompleteListener {
                            proxy.close()
                        }
                }

                try {
                    provider.bindToLifecycle(
                        lifecycleOwner,
                        CameraSelector.DEFAULT_BACK_CAMERA,
                        analysis,
                    )
                } catch (_: Exception) {
                    if (done.compareAndSet(false, true)) cont.resume(Unit)
                }

                cont.invokeOnCancellation {
                    done.set(true)
                    provider.unbindAll()
                }
            }
        }
    }

    /**
     * Lockdown Layer 2: Verify live front-camera face against stored `local_face_key` offline.
     */
    suspend fun runUnlockFaceVerification(
        timeoutMs: Long = 10_000L,
        storedEmbedding: FloatArray? = null,
        threshold: Float = 0.72f,
    ): FaceVerifyResult {
        stopExamProctoring()
        val provider = getProvider()
        unbindAllSafe()
        delay(350L)

        val done = AtomicBoolean(false)
        var lastError = "Posisikan wajah tepat di tengah kamera depan"

        return withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { cont ->
                val analysis = buildAnalysis()
                var dropped = 0
                val startTime = System.currentTimeMillis()

                analysis.setAnalyzer(analysisExecutor) { proxy ->
                    if (done.get()) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    if (dropped < 2) {
                        dropped++
                        proxy.close()
                        return@setAnalyzer
                    }
                    if (System.currentTimeMillis() - startTime > timeoutMs) {
                        if (done.compareAndSet(false, true)) {
                            proxy.close()
                            cont.resume(
                                FaceVerifyResult(
                                    matched = false,
                                    similarity = 0f,
                                    threshold = 0.72f,
                                    unlocked = false,
                                    lockStatus = "LOCKED_CHEAT",
                                    message = lastError,
                                    alertRowId = null,
                                )
                            )
                        } else {
                            proxy.close()
                        }
                        return@setAnalyzer
                    }

                    val yBytes = copyYPlane(proxy)
                    val w = proxy.width
                    val h = proxy.height
                    val lum = ProctorBridge.checkLuminance(yBytes, w, h)
                    if (!lum.isValid) {
                        lastError = lum.reason
                        proxy.close()
                        return@setAnalyzer
                    }

                    @OptIn(ExperimentalGetImage::class)
                    val mediaImage = proxy.image
                    if (mediaImage == null) {
                        proxy.close()
                        return@setAnalyzer
                    }
                    val input = InputImage.fromMediaImage(mediaImage, proxy.imageInfo.rotationDegrees)
                    detector.process(input)
                        .addOnSuccessListener { faces ->
                            if (done.get()) return@addOnSuccessListener
                            if (faces.size != 1) {
                                lastError = "Harus terlihat tepat 1 wajah (terdeteksi ${faces.size})"
                                return@addOnSuccessListener
                            }
                            val embedding = if (embedder is MobileFaceNetEmbedder && storedEmbedding != null) {
                                embedder.embedForTargetDim(yBytes, w, h, faces[0].boundingBox, storedEmbedding.size).first
                            } else {
                                embedder.embed(yBytes, w, h, faces[0].boundingBox)
                            }
                            if (embedding == null) {
                                lastError = "Gagal mengekstrak fitur wajah"
                                return@addOnSuccessListener
                            }
                            val res = if (storedEmbedding != null && storedEmbedding.size == embedding.size) {
                                ProctorBridge.verifyUnlockFaceDirect(storedEmbedding, embedding, threshold)
                            } else {
                                ProctorBridge.verifyLocalFace(embedding, threshold)
                            }
                            if (done.compareAndSet(false, true)) {
                                cont.resume(res)
                            }
                        }
                        .addOnCompleteListener {
                            proxy.close()
                        }
                }

                try {
                    provider.bindToLifecycle(
                        lifecycleOwner,
                        CameraSelector.DEFAULT_FRONT_CAMERA,
                        analysis,
                    )
                } catch (e: Exception) {
                    if (done.compareAndSet(false, true)) {
                        cont.resume(
                            FaceVerifyResult(
                                matched = false,
                                similarity = 0f,
                                threshold = 0.72f,
                                unlocked = false,
                                lockStatus = "LOCKED_CHEAT",
                                message = "Kamera depan gagal dibuka: ${e.message}",
                                alertRowId = null,
                            )
                        )
                    }
                }

                cont.invokeOnCancellation {
                    done.set(true)
                    provider.unbindAll()
                }
            }.also {
                unbindAllSafe()
            }
        }
    }

    suspend fun stopExamProctoring() {
        isRunningExam.set(false)
        switchJob?.cancel()
        switchJob = null
        unbindAllSafe()
    }

    fun release() {
        isRunningExam.set(false)
        switchJob?.cancel()
        cameraProvider?.unbindAll()
        detector.close()
        if (embedder is MobileFaceNetEmbedder) embedder.close()
        analysisExecutor.shutdown()
    }
}

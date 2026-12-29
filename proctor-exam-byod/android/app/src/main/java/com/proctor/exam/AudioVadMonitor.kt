package com.proctor.exam

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.ToneGenerator
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs
import kotlin.math.log10
import kotlin.math.sqrt

data class AudioPreflightResult(
    val success: Boolean,
    val peakRmsDb: Float,
    val message: String,
)

/**
 * Lightweight local Audio VAD monitor.
 * Zero WebRTC, zero streaming, zero disk recording — computes RMS dBFS + Zero-Crossing Rate in RAM.
 */
class AudioVadMonitor(private val context: Context) {
    private val sampleRate = 16_000
    private val channelConfig = AudioFormat.CHANNEL_IN_MONO
    private val audioFormat = AudioFormat.ENCODING_PCM_16BIT

    private var monitorJob: Job? = null

    /**
     * Pre-Flight Step 4: Verify speaker is unmuted, play short tone, record ~2s to verify mic signal.
     */
    @SuppressLint("MissingPermission")
    suspend fun runSpeakerAndMicCheck(): AudioPreflightResult = withContext(Dispatchers.IO) {
        val am = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val volume = am.getStreamVolume(AudioManager.STREAM_MUSIC)
        if (volume <= 0) {
            return@withContext AudioPreflightResult(
                success = false,
                peakRmsDb = -90f,
                message = "Volume speaker dalam keadaan mute. Naikkan volume media terlebih dahulu.",
            )
        }

        // Play short confirmation beep on speaker
        var toneGen: ToneGenerator? = null
        try {
            toneGen = ToneGenerator(AudioManager.STREAM_MUSIC, 65)
            toneGen.startTone(ToneGenerator.TONE_PROP_BEEP, 300)
            delay(450L)
        } catch (_: Exception) {
        } finally {
            toneGen?.release()
        }

        val minBuf = AudioRecord.getMinBufferSize(sampleRate, channelConfig, audioFormat)
        if (minBuf <= 0) {
            return@withContext AudioPreflightResult(
                success = false,
                peakRmsDb = -90f,
                message = "Konfigurasi mikrofon tidak didukung perangkat.",
            )
        }

        val recorder = AudioRecord(
            MediaRecorder.AudioSource.MIC,
            sampleRate,
            channelConfig,
            audioFormat,
            minBuf.coerceAtLeast(2048),
        )
        if (recorder.state != AudioRecord.STATE_INITIALIZED) {
            recorder.release()
            return@withContext AudioPreflightResult(
                success = false,
                peakRmsDb = -90f,
                message = "Gagal menginisialisasi mikrofon.",
            )
        }

        val buf = ShortArray(512)
        var peakDb = -90f
        try {
            recorder.startRecording()
            val endAt = System.currentTimeMillis() + 2000L
            while (System.currentTimeMillis() < endAt) {
                val read = recorder.read(buf, 0, buf.size)
                if (read > 0) {
                    val rmsDb = computeRmsDb(buf, read)
                    if (rmsDb > peakDb) peakDb = rmsDb
                }
            }
        } catch (e: Exception) {
            return@withContext AudioPreflightResult(
                success = false,
                peakRmsDb = peakDb,
                message = "Error membaca mikrofon: ${e.message}",
            )
        } finally {
            try {
                recorder.stop()
            } catch (_: Exception) {
            }
            recorder.release()
        }

        // Anything above -70 dBFS indicates live mic signal (not dead/blocked hardware)
        return@withContext if (peakDb > -70f) {
            AudioPreflightResult(
                success = true,
                peakRmsDb = peakDb,
                message = "Speaker & mikrofon normal (puncak ${peakDb.toInt()} dBFS)",
            )
        } else {
            AudioPreflightResult(
                success = false,
                peakRmsDb = peakDb,
                message = "Sinyal mikrofon terlalu lemah/senyap (${peakDb.toInt()} dBFS)",
            )
        }
    }

    @SuppressLint("MissingPermission")
    fun startMonitoring(
        scope: CoroutineScope,
        onDecision: (ProctorDecision) -> Unit,
    ) {
        if (monitorJob?.isActive == true) return

        monitorJob = scope.launch(Dispatchers.IO) {
            val minBuf = AudioRecord.getMinBufferSize(sampleRate, channelConfig, audioFormat)
            if (minBuf <= 0) return@launch

            val recorder = AudioRecord(
                MediaRecorder.AudioSource.MIC,
                sampleRate,
                channelConfig,
                audioFormat,
                minBuf.coerceAtLeast(2048),
            )
            if (recorder.state != AudioRecord.STATE_INITIALIZED) {
                recorder.release()
                return@launch
            }

            // Reused single short array to keep RAM & GC flat
            val buf = ShortArray(512)
            var lastPushMs = 0L

            try {
                recorder.startRecording()
                while (isActive) {
                    val read = recorder.read(buf, 0, buf.size)
                    if (read <= 0) continue

                    val now = System.currentTimeMillis()
                    if (now - lastPushMs < 200L) continue
                    lastPushMs = now

                    val rmsDb = computeRmsDb(buf, read)
                    val zcr = computeZeroCrossingRate(buf, read)
                    // Lightweight human-speech band heuristic (RMS > -32 dBFS & ZCR 0.02..0.28)
                    val isSpeech = rmsDb > -32f && zcr in 0.02f..0.28f

                    val decision = ProctorBridge.processAudioVad(now, isSpeech, rmsDb)
                    onDecision(decision)
                }
            } catch (_: Exception) {
            } finally {
                try {
                    recorder.stop()
                } catch (_: Exception) {
                }
                recorder.release()
            }
        }
    }

    fun stopMonitoring() {
        monitorJob?.cancel()
        monitorJob = null
    }

    private fun computeRmsDb(samples: ShortArray, len: Int): Float {
        var sumSq = 0.0
        for (i in 0 until len) {
            val norm = samples[i] / 32768.0
            sumSq += norm * norm
        }
        val rms = sqrt(sumSq / len.coerceAtLeast(1))
        return if (rms > 1e-6) (20.0 * log10(rms)).toFloat() else -90f
    }

    private fun computeZeroCrossingRate(samples: ShortArray, len: Int): Float {
        if (len < 2) return 0f
        var crossings = 0
        for (i in 1 until len) {
            val prev = samples[i - 1].toInt()
            val curr = samples[i].toInt()
            if ((prev >= 0 && curr < 0) || (prev < 0 && curr >= 0)) {
                if (abs(curr - prev) > 150) crossings++
            }
        }
        return crossings.toFloat() / len.toFloat()
    }
}

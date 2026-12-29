package com.proctor.exam

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Decision D3 / T18: Android Keystore AES-GCM wrapper for storing face embeddings securely.
 * Plaintext face embeddings are NEVER written to disk.
 */
object KeystoreCipher {
    private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    private const val KEY_ALIAS = "cbt_face_metric_v2"
    private const val PREFS_NAME = "cbt_secure_prefs"
    private const val PREF_FACE_BLOB = "face_metric_wrapped_v2"
    private const val PREF_FACE_VER = "face_metric_version_v2"
    private const val PREF_FACE_DIM = "face_metric_dim_v2"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val GCM_IV_LEN = 12
    private const val GCM_TAG_BITS = 128

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val existing = ks.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry
        if (existing != null) return existing.secretKey

        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        gen.init(spec)
        return gen.generateKey()
    }

    fun saveWrappedFaceMetric(
        context: Context,
        embedding: FloatArray,
        version: String,
    ): Boolean {
        return try {
            val raw = floatArrayToLittleEndianBytes(embedding)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
            val iv = cipher.iv
            val ct = cipher.doFinal(raw)
            val combined = ByteArray(iv.size + ct.size)
            System.arraycopy(iv, 0, combined, 0, iv.size)
            System.arraycopy(ct, 0, combined, iv.size, ct.size)
            val blob = Base64.encodeToString(combined, Base64.NO_WRAP)

            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putString(PREF_FACE_BLOB, blob)
                .putString(PREF_FACE_VER, version)
                .putInt(PREF_FACE_DIM, embedding.size)
                .apply()
            true
        } catch (_: Exception) {
            false
        }
    }

    fun loadUnwrappedFaceMetric(context: Context): Pair<FloatArray, String>? {
        return try {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            val blob = prefs.getString(PREF_FACE_BLOB, null) ?: return null
            val version = prefs.getString(PREF_FACE_VER, "legacy_128") ?: "legacy_128"
            val combined = Base64.decode(blob, Base64.NO_WRAP)
            if (combined.size <= GCM_IV_LEN) return null
            val iv = combined.copyOfRange(0, GCM_IV_LEN)
            val ct = combined.copyOfRange(GCM_IV_LEN, combined.size)

            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
            val raw = cipher.doFinal(ct)
            littleEndianBytesToFloatArray(raw) to version
        } catch (_: Exception) {
            null
        }
    }

    fun clearWrappedFaceMetric(context: Context) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .remove(PREF_FACE_BLOB)
            .remove(PREF_FACE_VER)
            .remove(PREF_FACE_DIM)
            .apply()
    }

    /** Pure-JVM helper: encode float32[] as little-endian bytes (unit-tested). */
    fun floatArrayToLittleEndianBytes(values: FloatArray): ByteArray {
        val buf = ByteBuffer.allocate(values.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        for (v in values) buf.putFloat(v)
        return buf.array()
    }

    /** Pure-JVM helper: decode little-endian bytes to float32[] (unit-tested). */
    fun littleEndianBytesToFloatArray(bytes: ByteArray): FloatArray {
        require(bytes.size % 4 == 0) { "Face metric byte length must be a multiple of 4" }
        val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        return FloatArray(bytes.size / 4) { buf.float }
    }

    /** Android helper: decode base64 little-endian float32 embedding from server (D3). */
    fun decodeFaceMetricB64(b64: String?): FloatArray? {
        if (b64.isNullOrBlank()) return null
        return try {
            val raw = Base64.decode(b64.trim(), Base64.DEFAULT)
            if (raw.isEmpty() || raw.size % 4 != 0) return null
            littleEndianBytesToFloatArray(raw)
        } catch (_: Exception) {
            null
        }
    }
}

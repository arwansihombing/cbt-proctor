package com.proctor.exam

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL

data class FaceAuthResponse(
    val verified: Boolean,
    val sessionToken: String,
    val localFaceKey: FloatArray?,
    val supervisorTokenHash: String,
    val message: String,
)

data class EncryptedExamResponse(
    val ok: Boolean,
    val examId: String,
    val ciphertextB64: String,
    val nonceB64: String,
    val salt: String,
    val message: String,
)

data class EncryptedChunkResponse(
    val ok: Boolean,
    val examId: String,
    val chunkIndex: Int,
    val start: Int,
    val end: Int,
    val totalQuestions: Int,
    val ciphertextB64: String,
    val nonceB64: String,
    val salt: String,
    val message: String,
    val aadB64: String = "",
    val invalidateClientCache: Boolean = false,
    val httpCode: Int = 200,
)

data class AuthLoginResponse(
    val ok: Boolean,
    val accessToken: String,
    val sessionToken: String,
    val sessionId: String,
    val userId: String,
    val tenantId: String,
    val role: String,
    val displayName: String,
    val faceMetricB64: String?,
    val faceVersion: String,
    val dim: Int,
    val message: String,
)

data class SessionStartV2Response(
    val ok: Boolean,
    val sessionId: String,
    val sessionToken: String,
    val sessionDekB64: String,
    val manifest: ExamManifest?,
    val message: String,
)

data class FaceMetricResponse(
    val ok: Boolean,
    val faceMetricB64: String?,
    val faceVersion: String,
    val dim: Int,
    val threshold: Float,
)

data class LockStatusResponse(
    val ok: Boolean,
    val lockStatus: String,
    val permanentLock: Boolean,
    val reviewed: Boolean,
    val violationCount: Int,
    val unlockedBy: String,
)

data class DeepLinkValidationResponse(
    val valid: Boolean,
    val message: String,
)

data class OcrApiResponse(
    val ok: Boolean,
    val ocrText: String,
    val musicNotation: String,
    val latexFormulas: List<String>,
    val engine: String,
    val note: String,
)

/**
 * Zero-dependency HttpURLConnection client (no OkHttp/Retrofit overhead on 2GB RAM).
 * Completely idle during normal exam execution — invoked only on Pre-Flight, Alerts, or Answer Sync.
 */
object NetworkSyncClient {
    private const val CONNECT_TIMEOUT_MS = 10_000
    private const val READ_TIMEOUT_MS = 15_000

    private fun normalizeBaseUrl(baseUrl: String): String =
        baseUrl.trim().trimEnd('/')

    private fun doRequest(
        method: String,
        urlStr: String,
        bodyJson: String? = null,
        headers: Map<String, String> = emptyMap(),
    ): Pair<Int, String> {
        val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
            requestMethod = method
            connectTimeout = CONNECT_TIMEOUT_MS
            readTimeout = READ_TIMEOUT_MS
            setRequestProperty("Accept", "application/json")
            headers.forEach { (k, v) -> setRequestProperty(k, v) }
            if (bodyJson != null) {
                doOutput = true
                setRequestProperty("Content-Type", "application/json; charset=UTF-8")
            }
        }

        return try {
            if (bodyJson != null) {
                OutputStreamWriter(conn.outputStream, Charsets.UTF_8).use { writer ->
                    writer.write(bodyJson)
                    writer.flush()
                }
            }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val text = stream?.let {
                BufferedReader(InputStreamReader(it, Charsets.UTF_8)).use { r -> r.readText() }
            } ?: ""
            code to text
        } finally {
            conn.disconnect()
        }
    }

    suspend fun verifyInitialFace(
        serverBaseUrl: String,
        studentId: String,
        mode: String,
        apiKeyOrExamUrl: String,
        jpegFramesBase64: List<String>,
        deviceModel: String,
    ): FaceAuthResponse = withContext(Dispatchers.IO) {
        val payload = JSONObject().apply {
            put("student_id", studentId)
            put("mode", mode)
            if (mode == "API_KEY") {
                put("api_key", apiKeyOrExamUrl)
            } else {
                put("exam_url", apiKeyOrExamUrl)
            }
            put("device_model", deviceModel)
            put("frames_jpeg_base64", JSONArray(jpegFramesBase64))
        }

        try {
            val (code, body) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/proctor/verify-face",
                bodyJson = payload.toString(),
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            val status = obj.optString("status", "")
            if (code in 200..299 && status == "VERIFIED") {
                val arr = obj.optJSONArray("local_face_key")
                val faceKey = if (arr != null && arr.length() >= 16) {
                    FloatArray(arr.length()) { i -> arr.getDouble(i).toFloat() }
                } else {
                    null
                }
                FaceAuthResponse(
                    verified = true,
                    sessionToken = obj.optString("session_token", ""),
                    localFaceKey = faceKey,
                    supervisorTokenHash = obj.optString("supervisor_token_hash", ""),
                    message = obj.optString("message", "Wajah terverifikasi"),
                )
            } else {
                FaceAuthResponse(
                    verified = false,
                    sessionToken = "",
                    localFaceKey = null,
                    supervisorTokenHash = "",
                    message = obj.optString("message", "Verifikasi wajah ditolak (HTTP $code)"),
                )
            }
        } catch (e: Exception) {
            FaceAuthResponse(
                verified = false,
                sessionToken = "",
                localFaceKey = null,
                supervisorTokenHash = "",
                message = "Gagal menghubungi server: ${e.message}",
            )
        }
    }

    suspend fun fetchExamManifest(
        serverBaseUrl: String,
        apiKey: String,
        sessionToken: String,
    ): ExamManifest? = withContext(Dispatchers.IO) {
        try {
            val (code, body) = doRequest(
                method = "GET",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/manifest",
                headers = mapOf(
                    "Authorization" to "Bearer $sessionToken",
                    "X-Api-Key" to apiKey,
                ),
            )
            if (code !in 200..299 || body.isBlank()) return@withContext null
            val obj = JSONObject(body)
            val stubsArr = obj.optJSONArray("question_stubs") ?: JSONArray()
            val stubs = ArrayList<QuestionStub>(stubsArr.length())
            for (i in 0 until stubsArr.length()) {
                val st = stubsArr.getJSONObject(i)
                stubs.add(
                    QuestionStub(
                        number = st.getInt("number"),
                        id = st.getString("id"),
                        questionType = st.optString("question_type", "multiple_choice"),
                    )
                )
            }
            ExamManifest(
                examId = obj.getString("exam_id"),
                title = obj.optString("title", "Ujian"),
                subject = obj.optString("subject", ""),
                durationMinutes = obj.optInt("duration_minutes", 60),
                totalQuestions = obj.optInt("total_questions", stubs.size),
                chunkSize = obj.optInt("chunk_size", 5),
                questionStubs = stubs,
            )
        } catch (_: Exception) {
            null
        }
    }

    suspend fun fetchEncryptedChunk(
        serverBaseUrl: String,
        apiKey: String,
        sessionToken: String,
        start: Int,
        limit: Int = 5,
    ): EncryptedChunkResponse = fetchEncryptedChunkV2(
        serverBaseUrl = serverBaseUrl,
        apiKey = apiKey,
        sessionToken = sessionToken,
        examId = "",
        start = start,
        limit = limit,
    )

    suspend fun fetchEncryptedChunkV2(
        serverBaseUrl: String,
        apiKey: String,
        sessionToken: String,
        examId: String,
        start: Int,
        limit: Int = 5,
    ): EncryptedChunkResponse = withContext(Dispatchers.IO) {
        try {
            val examParam = if (examId.isNotBlank()) "exam_id=$examId&" else ""
            val headers = LinkedHashMap<String, String>()
            if (sessionToken.isNotBlank()) {
                headers["X-Session-Token"] = sessionToken
                headers["Authorization"] = "Bearer $sessionToken"
            }
            if (apiKey.isNotBlank()) headers["X-Api-Key"] = apiKey

            val (code, body) = doRequest(
                method = "GET",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/chunk?${examParam}start=$start&limit=$limit",
                headers = headers,
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299 && obj.has("ciphertext_b64")) {
                EncryptedChunkResponse(
                    ok = true,
                    examId = obj.getString("exam_id"),
                    chunkIndex = obj.optInt("chunk_index", 0),
                    start = obj.optInt("start", start),
                    end = obj.optInt("end", start + limit - 1),
                    totalQuestions = obj.optInt("total_questions", 0),
                    ciphertextB64 = obj.getString("ciphertext_b64"),
                    nonceB64 = obj.getString("nonce_b64"),
                    salt = obj.optString("salt", ""),
                    message = "OK",
                    aadB64 = obj.optString("aad_b64", ""),
                    invalidateClientCache = obj.optBoolean("invalidate_client_cache", false),
                    httpCode = code,
                )
            } else {
                val msg = when (code) {
                    401 -> "Sesi/API Key tidak valid atau dirotasi (401)"
                    429 -> "Terlalu banyak permintaan, coba beberapa detik lagi (429)"
                    else -> obj.optString("message", "Gagal memuat paket soal (HTTP $code)")
                }
                EncryptedChunkResponse(
                    ok = false, examId = "", chunkIndex = 0, start = start, end = start,
                    totalQuestions = 0, ciphertextB64 = "", nonceB64 = "", salt = "",
                    message = msg,
                    invalidateClientCache = obj.optBoolean("invalidate_client_cache", false),
                    httpCode = code,
                )
            }
        } catch (e: Exception) {
            EncryptedChunkResponse(
                ok = false, examId = "", chunkIndex = 0, start = start, end = start,
                totalQuestions = 0, ciphertextB64 = "", nonceB64 = "", salt = "",
                message = "Error jaringan chunk: ${e.message}",
                httpCode = 0,
            )
        }
    }

    suspend fun loginWithPassword(
        serverBaseUrl: String,
        nisn: String,
        password: String,
        deviceModel: String,
    ): AuthLoginResponse = withContext(Dispatchers.IO) {
        try {
            val payload = JSONObject().apply {
                put("nisn", nisn)
                put("password", password)
                put("device_model", deviceModel)
            }
            val (code, body) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/auth/login",
                bodyJson = payload.toString(),
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299 && obj.has("access_token")) {
                AuthLoginResponse(
                    ok = true,
                    accessToken = obj.getString("access_token"),
                    sessionToken = obj.optString("session_token", ""),
                    sessionId = obj.optString("session_id", ""),
                    userId = obj.optString("user_id", ""),
                    tenantId = obj.optString("tenant_id", ""),
                    role = obj.optString("role", "SISWA"),
                    displayName = obj.optString("display_name", nisn),
                    faceMetricB64 = if (obj.isNull("face_metric_b64")) null else obj.optString("face_metric_b64"),
                    faceVersion = obj.optString("face_version", "legacy_128"),
                    dim = obj.optInt("dim", 128),
                    message = "OK",
                )
            } else {
                AuthLoginResponse(
                    ok = false, accessToken = "", sessionToken = "", sessionId = "",
                    userId = "", tenantId = "", role = "", displayName = "",
                    faceMetricB64 = null, faceVersion = "legacy_128", dim = 128,
                    message = obj.optString("message", "Login gagal (HTTP $code)"),
                )
            }
        } catch (e: Exception) {
            AuthLoginResponse(
                ok = false, accessToken = "", sessionToken = "", sessionId = "",
                userId = "", tenantId = "", role = "", displayName = "",
                faceMetricB64 = null, faceVersion = "legacy_128", dim = 128,
                message = "Gagal menghubungi server: ${e.message}",
            )
        }
    }

    suspend fun startExamSessionV2(
        serverBaseUrl: String,
        examId: String,
        studentId: String,
        studentName: String,
        deviceModel: String,
        apiKey: String = "",
    ): SessionStartV2Response = withContext(Dispatchers.IO) {
        try {
            val payload = JSONObject().apply {
                put("exam_id", examId)
                put("student_id", studentId)
                put("student_name", studentName)
                put("device_model", deviceModel)
            }
            val headers = if (apiKey.isNotBlank()) mapOf("X-Api-Key" to apiKey) else emptyMap()
            val (code, body) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/session/start",
                bodyJson = payload.toString(),
                headers = headers,
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299 && obj.has("session_dek_b64")) {
                val meta = obj.optJSONObject("exam_meta") ?: JSONObject()
                val stubsArr = meta.optJSONArray("question_stubs") ?: JSONArray()
                val stubs = ArrayList<QuestionStub>(stubsArr.length())
                for (i in 0 until stubsArr.length()) {
                    val st = stubsArr.getJSONObject(i)
                    stubs.add(
                        QuestionStub(
                            number = st.getInt("number"),
                            id = st.getString("id"),
                            questionType = st.optString("question_type", "multiple_choice"),
                        )
                    )
                }
                val qOrderArr = obj.optJSONArray("question_order") ?: JSONArray()
                val qOrder = ArrayList<String>(qOrderArr.length())
                for (i in 0 until qOrderArr.length()) qOrder.add(qOrderArr.getString(i))

                val optOrderObj = obj.optJSONObject("option_order") ?: JSONObject()
                val optOrderMap = HashMap<String, List<String>>()
                val keysIt = optOrderObj.keys()
                while (keysIt.hasNext()) {
                    val qid = keysIt.next()
                    val arr = optOrderObj.optJSONArray(qid) ?: JSONArray()
                    optOrderMap[qid] = List(arr.length()) { idx -> arr.getString(idx) }
                }

                val targetArr = obj.optJSONArray("target_schools") ?: JSONArray()
                val targets = List(targetArr.length()) { idx -> targetArr.getString(idx) }

                val branding = obj.optJSONObject("branding") ?: JSONObject()
                val manifest = ExamManifest(
                    examId = meta.optString("exam_id", examId),
                    title = meta.optString("title", "Ujian"),
                    subject = meta.optString("subject", ""),
                    durationMinutes = meta.optInt("duration_minutes", 60),
                    totalQuestions = meta.optInt("total_questions", stubs.size),
                    chunkSize = meta.optInt("chunk_size", 5),
                    questionStubs = stubs,
                    language = obj.optString("language", "id"),
                    scope = obj.optString("scope", "SCHOOL"),
                    targetSchools = targets,
                    questionOrder = qOrder,
                    optionOrder = optOrderMap,
                    brandingPrimaryColor = branding.optString("primary_color", "#2563EB"),
                    brandingName = branding.optString("name", ""),
                )

                SessionStartV2Response(
                    ok = true,
                    sessionId = obj.optString("session_id", ""),
                    sessionToken = obj.optString("session_token", ""),
                    sessionDekB64 = obj.getString("session_dek_b64"),
                    manifest = manifest,
                    message = "OK",
                )
            } else {
                SessionStartV2Response(
                    ok = false, sessionId = "", sessionToken = "", sessionDekB64 = "",
                    manifest = null,
                    message = obj.optString("message", "Gagal memulai sesi v2 (HTTP $code)"),
                )
            }
        } catch (e: Exception) {
            SessionStartV2Response(
                ok = false, sessionId = "", sessionToken = "", sessionDekB64 = "",
                manifest = null,
                message = "Error memulai sesi: ${e.message}",
            )
        }
    }

    suspend fun fetchSessionFaceMetric(
        serverBaseUrl: String,
        accessToken: String,
        sessionToken: String,
    ): FaceMetricResponse = withContext(Dispatchers.IO) {
        try {
            val (code, body) = doRequest(
                method = "GET",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/session/$sessionToken/face",
                headers = mapOf(
                    "Authorization" to "Bearer $accessToken",
                    "X-Session-Token" to sessionToken,
                ),
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299) {
                FaceMetricResponse(
                    ok = true,
                    faceMetricB64 = if (obj.isNull("face_metric_b64")) null else obj.optString("face_metric_b64"),
                    faceVersion = obj.optString("face_version", "legacy_128"),
                    dim = obj.optInt("dim", 128),
                    threshold = obj.optDouble("threshold", 0.60).toFloat(),
                )
            } else {
                FaceMetricResponse(false, null, "legacy_128", 128, 0.72f)
            }
        } catch (_: Exception) {
            FaceMetricResponse(false, null, "legacy_128", 128, 0.72f)
        }
    }

    suspend fun validateDeepLink(
        serverBaseUrl: String,
        token: String,
        examId: String,
        tenantId: String = "",
    ): DeepLinkValidationResponse = withContext(Dispatchers.IO) {
        try {
            val payload = JSONObject().apply {
                put("token", token)
                put("exam_id", examId)
                if (tenantId.isNotBlank()) put("tenant_id", tenantId)
            }
            val (code, body) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/lms/deep-link/validate",
                bodyJson = payload.toString(),
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            DeepLinkValidationResponse(
                valid = code in 200..299,
                message = obj.optString("message", if (code in 200..299) "Valid" else "Token tidak valid (HTTP $code)"),
            )
        } catch (e: Exception) {
            DeepLinkValidationResponse(false, "Error deep link: ${e.message}")
        }
    }

    suspend fun fetchSessionLockStatus(
        serverBaseUrl: String,
        sessionToken: String,
    ): LockStatusResponse = withContext(Dispatchers.IO) {
        try {
            val (code, body) = doRequest(
                method = "GET",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/session/$sessionToken/lock-status",
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299) {
                LockStatusResponse(
                    ok = true,
                    lockStatus = obj.optString("lock_status", "ACTIVE"),
                    permanentLock = obj.optBoolean("permanent_lock", false),
                    reviewed = obj.optBoolean("reviewed", false),
                    violationCount = obj.optInt("violation_count", 0),
                    unlockedBy = obj.optString("unlocked_by", ""),
                )
            } else {
                LockStatusResponse(false, "PERMANENT_LOCK", true, false, 0, "")
            }
        } catch (_: Exception) {
            LockStatusResponse(false, "PERMANENT_LOCK", true, false, 0, "")
        }
    }

    suspend fun fetchI18nStrings(
        serverBaseUrl: String,
        lang: String,
    ): Map<String, String> = withContext(Dispatchers.IO) {
        try {
            val (code, body) = doRequest(
                method = "GET",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/i18n/$lang",
            )
            if (code !in 200..299 || body.isBlank()) return@withContext emptyMap()
            val obj = JSONObject(body).optJSONObject("strings") ?: return@withContext emptyMap()
            val out = LinkedHashMap<String, String>()
            val it = obj.keys()
            while (it.hasNext()) {
                val k = it.next()
                out[k] = obj.optString(k, "")
            }
            out
        } catch (_: Exception) {
            emptyMap()
        }
    }

    suspend fun ocrEssayPhoto(
        serverBaseUrl: String,
        imageDataUri: String,
        subjectHint: String,
        questionPrompt: String,
        apiKey: String = "",
        sessionToken: String = "",
    ): OcrApiResponse = withContext(Dispatchers.IO) {
        try {
            val payload = JSONObject().apply {
                put("image_b64", imageDataUri)
                put("subject_hint", subjectHint)
                put("question_prompt", questionPrompt)
            }
            val headers = LinkedHashMap<String, String>()
            if (apiKey.isNotBlank()) headers["X-Api-Key"] = apiKey
            if (sessionToken.isNotBlank()) {
                headers["X-Session-Token"] = sessionToken
                headers["Authorization"] = "Bearer $sessionToken"
            }
            val (code, body) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/cbt/ocr",
                bodyJson = payload.toString(),
                headers = headers,
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299) {
                val latexArr = obj.optJSONArray("latex_formulas") ?: JSONArray()
                val formulas = ArrayList<String>(latexArr.length())
                for (i in 0 until latexArr.length()) formulas.add(latexArr.getString(i))
                OcrApiResponse(
                    ok = true,
                    ocrText = obj.optString("ocr_text", ""),
                    musicNotation = obj.optString("music_notation", ""),
                    latexFormulas = formulas,
                    engine = obj.optString("engine", ""),
                    note = obj.optString("note", ""),
                )
            } else {
                OcrApiResponse(false, "", "", emptyList(), "ERROR", obj.optString("message", "OCR gagal"))
            }
        } catch (e: Exception) {
            OcrApiResponse(false, "", "", emptyList(), "OFFLINE", "Foto tersimpan lokal (OCR butuh internet): ${e.message}")
        }
    }

    suspend fun fetchEncryptedExam(
        serverBaseUrl: String,
        apiKey: String,
        sessionToken: String,
    ): EncryptedExamResponse = withContext(Dispatchers.IO) {
        try {
            val (code, body) = doRequest(
                method = "GET",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/package",
                headers = mapOf(
                    "Authorization" to "Bearer $sessionToken",
                    "X-Api-Key" to apiKey,
                ),
            )
            val obj = if (body.isNotBlank()) JSONObject(body) else JSONObject()
            if (code in 200..299 && obj.has("ciphertext_b64")) {
                EncryptedExamResponse(
                    ok = true,
                    examId = obj.getString("exam_id"),
                    ciphertextB64 = obj.getString("ciphertext_b64"),
                    nonceB64 = obj.getString("nonce_b64"),
                    salt = obj.getString("salt"),
                    message = "Paket soal terenkripsi berhasil diunduh",
                )
            } else {
                EncryptedExamResponse(
                    ok = false,
                    examId = "",
                    ciphertextB64 = "",
                    nonceB64 = "",
                    salt = "",
                    message = obj.optString("message", "Gagal mengunduh soal (HTTP $code)"),
                )
            }
        } catch (e: Exception) {
            EncryptedExamResponse(
                ok = false,
                examId = "",
                ciphertextB64 = "",
                nonceB64 = "",
                salt = "",
                message = "Error jaringan saat mengambil soal: ${e.message}",
            )
        }
    }

    suspend fun syncUnsyncedAlerts(
        serverBaseUrl: String,
        sessionToken: String,
        studentId: String,
    ): Int = withContext(Dispatchers.IO) {
        if (sessionToken.isBlank()) return@withContext 0
        val pending = ProctorBridge.getUnsyncedAlerts(limit = 50)
        if (pending.isEmpty()) return@withContext 0

        val alertsArr = JSONArray()
        val idsArr = JSONArray()
        for (a in pending) {
            idsArr.put(a.id)
            alertsArr.put(
                JSONObject().apply {
                    put("local_id", a.id)
                    put("timestamp_ms", a.timestampMs)
                    put("event_type", a.eventType)
                    put("severity", a.severity)
                    put("payload", try { JSONObject(a.payloadJson) } catch (_: Exception) { JSONObject() })
                }
            )
        }

        val payload = JSONObject().apply {
            put("student_id", studentId)
            put("alerts", alertsArr)
        }

        return@withContext try {
            val (code, _) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/proctor/alerts/sync",
                bodyJson = payload.toString(),
                headers = mapOf("Authorization" to "Bearer $sessionToken"),
            )
            if (code in 200..299) {
                ProctorBridge.nativeMarkAlertsSynced(idsArr.toString())
            } else {
                0
            }
        } catch (_: Exception) {
            0
        }
    }

    suspend fun syncUnsyncedAnswers(
        serverBaseUrl: String,
        sessionToken: String,
        examId: String,
        studentId: String,
    ): Int = withContext(Dispatchers.IO) {
        if (sessionToken.isBlank()) return@withContext 0
        val pending = ProctorBridge.getUnsyncedAnswers()
        if (pending.isEmpty()) return@withContext 0

        val ansArr = JSONArray()
        val qidArr = JSONArray()
        for (item in pending) {
            qidArr.put(item.questionId)
            ansArr.put(
                JSONObject().apply {
                    put("question_id", item.questionId)
                    put("answer_value", item.answerValue)
                    put("updated_at_ms", item.updatedAtMs)
                }
            )
        }

        val payload = JSONObject().apply {
            put("exam_id", examId)
            put("student_id", studentId)
            put("answers", ansArr)
        }

        return@withContext try {
            val (code, _) = doRequest(
                method = "POST",
                urlStr = "${normalizeBaseUrl(serverBaseUrl)}/api/v1/exam/answers/sync",
                bodyJson = payload.toString(),
                headers = mapOf("Authorization" to "Bearer $sessionToken"),
            )
            if (code in 200..299) {
                ProctorBridge.nativeMarkAnswersSynced(qidArr.toString())
            } else {
                0
            }
        } catch (_: Exception) {
            0
        }
    }
}

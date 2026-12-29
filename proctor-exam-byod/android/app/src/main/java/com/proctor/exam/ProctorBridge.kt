package com.proctor.exam

import org.json.JSONArray
import org.json.JSONObject

data class LuminanceResult(
    val meanLuma: Float,
    val stdDev: Float,
    val darkRatio: Float,
    val isValid: Boolean,
    val reason: String,
)

data class TriggeredAlert(
    val eventType: String,
    val severity: String,
    val message: String,
    val durationMs: Long,
)

data class ProctorDecision(
    val lockStatus: String,
    val violationCount: Int,
    val maxBiometricUnlocks: Int,
    val recommendedIntervalMs: Long,
    val warningHint: String?,
    val triggeredAlert: TriggeredAlert?,
    val alertRowId: Long?,
)

data class VoiceVerifyResult(
    val matched: Boolean,
    val similarity: Double,
    val threshold: Double,
    val normalizedInput: String,
    val expected: String,
)

data class FaceVerifyResult(
    val matched: Boolean,
    val similarity: Float,
    val threshold: Float,
    val unlocked: Boolean,
    val lockStatus: String,
    val message: String,
    val alertRowId: Long?,
)

data class SupervisorUnlockResult(
    val valid: Boolean,
    val unlocked: Boolean,
    val lockStatus: String,
    val message: String,
    val alertRowId: Long?,
)

data class LockState(
    val lockStatus: String,
    val violationCount: Int,
    val maxBiometricUnlocks: Int,
    val voicePassed: Boolean,
    val hasLocalFaceKey: Boolean,
    val logCount: Long,
)

data class AlertRecord(
    val id: Long,
    val timestampMs: Long,
    val eventType: String,
    val severity: String,
    val payloadJson: String,
    val synced: Boolean,
)

data class AnswerRecord(
    val questionId: String,
    val answerValue: String,
    val updatedAtMs: Long,
    val synced: Boolean,
)

data class ExamOption(
    val key: String,
    val label: String,
    val labelHtml: String = "",
    val imageB64: String = "",
    val mathLatex: String = "",
)

data class TechnicalTerm(
    val termEn: String,
    val termId: String,
)

data class ExamQuestion(
    val id: String,
    val number: Int = 0,
    val prompt: String,
    val promptHtml: String = "",
    val imageB64: String = "",
    val mathLatex: String = "",
    val questionType: String,
    val options: List<ExamOption>,
    val allowPhotoAnswer: Boolean = false,
    val technicalTerms: List<TechnicalTerm> = emptyList(),
)

data class QuestionStub(
    val number: Int,
    val id: String,
    val questionType: String,
)

data class ExamManifest(
    val examId: String,
    val title: String,
    val subject: String,
    val durationMinutes: Int,
    val totalQuestions: Int,
    val chunkSize: Int,
    val questionStubs: List<QuestionStub>,
    val language: String = "id",
    val scope: String = "SCHOOL",
    val targetSchools: List<String> = emptyList(),
    val questionOrder: List<String> = emptyList(),
    val optionOrder: Map<String, List<String>> = emptyMap(),
    val brandingPrimaryColor: String = "#2563EB",
    val brandingName: String = "",
)

data class ExamChunk(
    val examId: String,
    val chunkIndex: Int,
    val start: Int,
    val end: Int,
    val totalQuestions: Int,
    val questions: List<ExamQuestion>,
)

data class ExamPackage(
    val examId: String,
    val title: String,
    val durationMinutes: Int,
    val questions: List<ExamQuestion>,
)

/**
 * JNI Bridge to the Rust Core (`libproctor_core.so`).
 * All method names are strictly camelCase to keep JNI mangling deterministic.
 */
object ProctorBridge {
    init {
        System.loadLibrary("proctor_core")
    }

    // ---- Exact JNI declarations matching rust-core/src/lib.rs ----
    external fun nativeInit(dbPath: String, supervisorSecretHash: String): String
    external fun nativeCheckLuminance(yPlane: ByteArray, width: Int, height: Int): String
    external fun nativeProcessFrontFrame(
        timestampMs: Long,
        faceCount: Int,
        headYawDeg: Float,
        yPlane: ByteArray,
        width: Int,
        height: Int,
    ): String

    external fun nativeProcessBackFrame(
        timestampMs: Long,
        faceCount: Int,
        yPlane: ByteArray,
        width: Int,
        height: Int,
    ): String

    external fun nativeProcessAudioVad(
        timestampMs: Long,
        isSpeech: Boolean,
        rmsDb: Float,
    ): String

    external fun nativeRecordByodViolation(
        timestampMs: Long,
        eventType: String,
        detail: String,
    ): String

    external fun nativeVerifyConfession(spokenText: String, threshold: Double): String
    external fun nativeSaveLocalFaceKey(embedding: FloatArray): Boolean
    external fun nativeVerifyLocalFace(candidateEmbedding: FloatArray, threshold: Float): String
    external fun nativeExtractFaceDescriptor(
        yPlane: ByteArray,
        width: Int,
        height: Int,
        left: Int,
        top: Int,
        right: Int,
        bottom: Int,
    ): FloatArray?

    external fun nativeVerifySupervisorToken(token: String): String
    external fun nativeGetLockState(): String
    external fun nativeGetUnsyncedAlerts(limit: Int): String
    external fun nativeMarkAlertsSynced(idsJson: String): Int
    external fun nativeStoreEncryptedExam(
        examId: String,
        ciphertextB64: String,
        nonceB64: String,
        apiKey: String,
        salt: String,
    ): String

    external fun nativeLoadExamJson(examId: String, apiKey: String): String
    external fun nativeSaveExamAnswer(
        questionId: String,
        answerValue: String,
        timestampMs: Long,
    ): Boolean

    external fun nativeGetUnsyncedAnswers(): String
    external fun nativeMarkAnswersSynced(questionIdsJson: String): Int
    external fun nativeResetSession(supervisorSecretHash: String): String
    external fun nativeStoreEncryptedChunk(
        examId: String,
        chunkIndex: Int,
        ciphertextB64: String,
        nonceB64: String,
        apiKey: String,
        salt: String,
    ): String

    external fun nativeLoadChunkJson(examId: String, chunkIndex: Int, apiKey: String): String

    // ---- v2.1.0 JNI declarations (T2, T5, T18, T19) ----
    external fun nativeStoreEncryptedChunkV2(
        examId: String,
        chunkIndex: Int,
        ciphertextB64: String,
        nonceB64: String,
        aadB64: String,
        sessionDekB64: String,
    ): String

    external fun nativeClearExamChunkCache(examId: String, chunkIndex: Int): Boolean

    external fun nativeVerifyPeriodicFace(
        storedEmbedding: FloatArray,
        candidateEmbedding: FloatArray,
        threshold: Float,
    ): String

    external fun nativeVerifyUnlockFaceDirect(
        storedEmbedding: FloatArray,
        candidateEmbedding: FloatArray,
        threshold: Float,
    ): String

    external fun nativeApplyRemoteAdminUnlock(actorId: String, reason: String): String

    external fun nativeVerifyConfessionLang(
        spokenText: String,
        lang: String,
        threshold: Double,
    ): String

    // ---- Typed helpers over JSON responses ----
    fun checkLuminance(yPlane: ByteArray, width: Int, height: Int): LuminanceResult {
        val obj = JSONObject(nativeCheckLuminance(yPlane, width, height))
        return LuminanceResult(
            meanLuma = obj.optDouble("mean_luma", 0.0).toFloat(),
            stdDev = obj.optDouble("std_dev", 0.0).toFloat(),
            darkRatio = obj.optDouble("dark_ratio", 1.0).toFloat(),
            isValid = obj.optBoolean("is_valid", false),
            reason = obj.optString("reason", "Frame tidak valid"),
        )
    }

    fun processFrontFrame(
        timestampMs: Long,
        faceCount: Int,
        headYawDeg: Float,
        yPlane: ByteArray,
        width: Int,
        height: Int,
    ): ProctorDecision = parseDecisionResponse(
        nativeProcessFrontFrame(timestampMs, faceCount, headYawDeg, yPlane, width, height)
    )

    fun processBackFrame(
        timestampMs: Long,
        faceCount: Int,
        yPlane: ByteArray,
        width: Int,
        height: Int,
    ): ProctorDecision = parseDecisionResponse(
        nativeProcessBackFrame(timestampMs, faceCount, yPlane, width, height)
    )

    fun processAudioVad(timestampMs: Long, isSpeech: Boolean, rmsDb: Float): ProctorDecision =
        parseDecisionResponse(nativeProcessAudioVad(timestampMs, isSpeech, rmsDb))

    fun recordByodViolation(timestampMs: Long, eventType: String, detail: String): ProctorDecision =
        parseDecisionResponse(nativeRecordByodViolation(timestampMs, eventType, detail))

    fun verifyConfession(
        spokenText: String,
        threshold: Double = 0.78,
        lang: String = "id",
    ): VoiceVerifyResult {
        val raw = if (lang.equals("en", ignoreCase = true)) {
            nativeVerifyConfessionLang(spokenText, "en", threshold)
        } else {
            nativeVerifyConfession(spokenText, threshold)
        }
        val root = JSONObject(raw)
        val res = root.optJSONObject("result") ?: JSONObject()
        return VoiceVerifyResult(
            matched = res.optBoolean("matched", false),
            similarity = res.optDouble("similarity", 0.0),
            threshold = res.optDouble("threshold", threshold),
            normalizedInput = res.optString("normalized_input", ""),
            expected = res.optString("expected", ""),
        )
    }

    fun storeEncryptedChunkV2(
        examId: String,
        chunkIndex: Int,
        ciphertextB64: String,
        nonceB64: String,
        aadB64: String,
        sessionDekB64: String,
    ): JSONObject = JSONObject(
        nativeStoreEncryptedChunkV2(
            examId = examId,
            chunkIndex = chunkIndex,
            ciphertextB64 = ciphertextB64,
            nonceB64 = nonceB64,
            aadB64 = aadB64,
            sessionDekB64 = sessionDekB64,
        )
    )

    fun clearExamChunkCache(examId: String, chunkIndex: Int = -1): Boolean =
        nativeClearExamChunkCache(examId, chunkIndex)

    fun verifyPeriodicFace(
        stored: FloatArray,
        candidate: FloatArray,
        threshold: Float = 0.60f,
    ): FaceVerifyResult {
        val root = JSONObject(nativeVerifyPeriodicFace(stored, candidate, threshold))
        val faceRes = root.optJSONObject("face_result")
        val dec = root.optJSONObject("decision")
        if (!root.optBoolean("ok", false) || faceRes == null) {
            return FaceVerifyResult(
                matched = false,
                similarity = 0f,
                threshold = threshold,
                unlocked = false,
                lockStatus = "ACTIVE",
                message = root.optString("error", "Periodic face verification failed"),
                alertRowId = null,
            )
        }
        val matched = faceRes.optBoolean("matched", false)
        val status = dec?.optString("lock_status", "ACTIVE") ?: root.optString("lock_status", "ACTIVE")
        val alertObj = dec?.optJSONObject("triggered_alert")
        return FaceVerifyResult(
            matched = matched,
            similarity = faceRes.optDouble("similarity", 0.0).toFloat(),
            threshold = faceRes.optDouble("threshold", threshold.toDouble()).toFloat(),
            unlocked = matched,
            lockStatus = status,
            message = alertObj?.optString("message", "Face check complete") ?: "OK",
            alertRowId = if (root.isNull("alert_row_id")) null else root.optLong("alert_row_id"),
        )
    }

    fun verifyUnlockFaceDirect(
        stored: FloatArray,
        candidate: FloatArray,
        threshold: Float = 0.60f,
    ): FaceVerifyResult {
        val root = JSONObject(nativeVerifyUnlockFaceDirect(stored, candidate, threshold))
        val faceRes = root.optJSONObject("face_result")
        val unlock = root.optJSONObject("unlock")
        if (!root.optBoolean("ok", false) || faceRes == null || unlock == null) {
            return FaceVerifyResult(
                matched = false,
                similarity = 0f,
                threshold = threshold,
                unlocked = false,
                lockStatus = "LOCKED_CHEAT",
                message = root.optString("error", "Verifikasi wajah gagal"),
                alertRowId = null,
            )
        }
        return FaceVerifyResult(
            matched = faceRes.optBoolean("matched", false),
            similarity = faceRes.optDouble("similarity", 0.0).toFloat(),
            threshold = faceRes.optDouble("threshold", threshold.toDouble()).toFloat(),
            unlocked = unlock.optBoolean("unlocked", false),
            lockStatus = unlock.optString("lock_status", "LOCKED_CHEAT"),
            message = unlock.optString("message", ""),
            alertRowId = if (root.isNull("alert_row_id")) null else root.optLong("alert_row_id"),
        )
    }

    fun applyRemoteAdminUnlock(actorId: String, reason: String): SupervisorUnlockResult {
        val root = JSONObject(nativeApplyRemoteAdminUnlock(actorId, reason))
        val unlock = root.optJSONObject("unlock")
        if (!root.optBoolean("ok", false) || unlock == null) {
            return SupervisorUnlockResult(
                valid = false,
                unlocked = false,
                lockStatus = "PERMANENT_LOCK",
                message = root.optString("error", "Remote unlock gagal"),
                alertRowId = null,
            )
        }
        return SupervisorUnlockResult(
            valid = true,
            unlocked = unlock.optBoolean("unlocked", false),
            lockStatus = unlock.optString("lock_status", "ACTIVE"),
            message = unlock.optString("message", "Unlocked by admin"),
            alertRowId = if (root.isNull("alert_row_id")) null else root.optLong("alert_row_id"),
        )
    }

    fun verifyLocalFace(candidate: FloatArray, threshold: Float = 0.72f): FaceVerifyResult {
        val root = JSONObject(nativeVerifyLocalFace(candidate, threshold))
        val faceRes = root.optJSONObject("face_result")
        val unlock = root.optJSONObject("unlock")
        if (!root.optBoolean("ok", false) || faceRes == null || unlock == null) {
            return FaceVerifyResult(
                matched = false,
                similarity = 0f,
                threshold = threshold,
                unlocked = false,
                lockStatus = "LOCKED_CHEAT",
                message = root.optString("error", "Verifikasi wajah gagal"),
                alertRowId = null,
            )
        }
        return FaceVerifyResult(
            matched = faceRes.optBoolean("matched", false),
            similarity = faceRes.optDouble("similarity", 0.0).toFloat(),
            threshold = faceRes.optDouble("threshold", threshold.toDouble()).toFloat(),
            unlocked = unlock.optBoolean("unlocked", false),
            lockStatus = unlock.optString("lock_status", "LOCKED_CHEAT"),
            message = unlock.optString("message", ""),
            alertRowId = if (root.isNull("alert_row_id")) null else root.optLong("alert_row_id"),
        )
    }

    fun verifySupervisorToken(token: String): SupervisorUnlockResult {
        val root = JSONObject(nativeVerifySupervisorToken(token))
        val unlock = root.optJSONObject("unlock")
        if (!root.optBoolean("ok", false) || unlock == null) {
            return SupervisorUnlockResult(
                valid = false,
                unlocked = false,
                lockStatus = "LOCKED_CHEAT",
                message = root.optString("error", "Token tidak dapat diverifikasi"),
                alertRowId = null,
            )
        }
        return SupervisorUnlockResult(
            valid = root.optBoolean("valid", false),
            unlocked = unlock.optBoolean("unlocked", false),
            lockStatus = unlock.optString("lock_status", "LOCKED_CHEAT"),
            message = unlock.optString("message", ""),
            alertRowId = if (root.isNull("alert_row_id")) null else root.optLong("alert_row_id"),
        )
    }

    fun getLockState(): LockState {
        val obj = JSONObject(nativeGetLockState())
        return LockState(
            lockStatus = obj.optString("lock_status", "ACTIVE"),
            violationCount = obj.optInt("violation_count", 0),
            maxBiometricUnlocks = obj.optInt("max_biometric_unlocks", 2),
            voicePassed = obj.optBoolean("voice_passed", false),
            hasLocalFaceKey = obj.optBoolean("has_local_face_key", false),
            logCount = obj.optLong("log_count", 0),
        )
    }

    fun getUnsyncedAlerts(limit: Int = 50): List<AlertRecord> {
        val arr = JSONArray(nativeGetUnsyncedAlerts(limit))
        val out = ArrayList<AlertRecord>(arr.length())
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            out.add(
                AlertRecord(
                    id = o.getLong("id"),
                    timestampMs = o.getLong("timestamp_ms"),
                    eventType = o.getString("event_type"),
                    severity = o.getString("severity"),
                    payloadJson = o.getString("payload_json"),
                    synced = o.optBoolean("synced", false),
                )
            )
        }
        return out
    }

    fun getUnsyncedAnswers(): List<AnswerRecord> {
        val arr = JSONArray(nativeGetUnsyncedAnswers())
        val out = ArrayList<AnswerRecord>(arr.length())
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            out.add(
                AnswerRecord(
                    questionId = o.getString("question_id"),
                    answerValue = o.getString("answer_value"),
                    updatedAtMs = o.getLong("updated_at_ms"),
                    synced = o.optBoolean("synced", false),
                )
            )
        }
        return out
    }

    fun parseExamPackage(rawExamJson: String): ExamPackage {
        val o = JSONObject(rawExamJson)
        return ExamPackage(
            examId = o.getString("exam_id"),
            title = o.optString("title", "Ujian"),
            durationMinutes = o.optInt("duration_minutes", 60),
            questions = parseQuestionsArray(o.optJSONArray("questions") ?: JSONArray()),
        )
    }

    fun parseExamChunk(rawChunkJson: String): ExamChunk {
        val o = JSONObject(rawChunkJson)
        return ExamChunk(
            examId = o.getString("exam_id"),
            chunkIndex = o.optInt("chunk_index", 0),
            start = o.optInt("start", 1),
            end = o.optInt("end", 1),
            totalQuestions = o.optInt("total_questions", 0),
            questions = parseQuestionsArray(o.optJSONArray("questions") ?: JSONArray()),
        )
    }

    private fun parseQuestionsArray(qArr: JSONArray): List<ExamQuestion> {
        val questions = ArrayList<ExamQuestion>(qArr.length())
        for (i in 0 until qArr.length()) {
            val q = qArr.getJSONObject(i)
            val optArr = q.optJSONArray("options") ?: JSONArray()
            val opts = ArrayList<ExamOption>(optArr.length())
            for (j in 0 until optArr.length()) {
                val opt = optArr.getJSONObject(j)
                opts.add(
                    ExamOption(
                        key = opt.getString("key"),
                        label = opt.optString("label", ""),
                        labelHtml = opt.optString("label_html", ""),
                        imageB64 = opt.optString("image_b64", ""),
                        mathLatex = opt.optString("math_latex", ""),
                    )
                )
            }
            val termsArr = q.optJSONArray("technical_terms") ?: JSONArray()
            val terms = ArrayList<TechnicalTerm>(termsArr.length())
            for (k in 0 until termsArr.length()) {
                val tt = termsArr.getJSONObject(k)
                terms.add(
                    TechnicalTerm(
                        termEn = tt.optString("term_en", ""),
                        termId = tt.optString("term_id", ""),
                    )
                )
            }
            questions.add(
                ExamQuestion(
                    id = q.getString("id"),
                    number = q.optInt("number", i + 1),
                    prompt = q.optString("prompt", ""),
                    promptHtml = q.optString("prompt_html", ""),
                    imageB64 = q.optString("image_b64", ""),
                    mathLatex = q.optString("math_latex", ""),
                    questionType = q.optString("question_type", "multiple_choice"),
                    options = opts,
                    allowPhotoAnswer = q.optBoolean("allow_photo_answer", false),
                    technicalTerms = terms,
                )
            )
        }
        return questions
    }

    private fun parseDecisionResponse(raw: String): ProctorDecision {
        val root = JSONObject(raw)
        val dec = root.optJSONObject("decision")
            ?: return ProctorDecision(
                lockStatus = "ACTIVE",
                violationCount = 0,
                maxBiometricUnlocks = 2,
                recommendedIntervalMs = 650,
                warningHint = if (root.has("error") && !root.isNull("error")) root.optString("error") else null,
                triggeredAlert = null,
                alertRowId = null,
            )

        val alertObj = dec.optJSONObject("triggered_alert")
        val alert = if (alertObj != null) {
            TriggeredAlert(
                eventType = alertObj.optString("event_type", "UNKNOWN"),
                severity = alertObj.optString("severity", "CRITICAL"),
                message = alertObj.optString("message", ""),
                durationMs = alertObj.optLong("duration_ms", 0L),
            )
        } else {
            null
        }

        val hint = if (dec.isNull("warning_hint")) null else dec.optString("warning_hint")
        val rowId = if (root.isNull("alert_row_id")) null else root.optLong("alert_row_id")

        return ProctorDecision(
            lockStatus = dec.optString("lock_status", "ACTIVE"),
            violationCount = dec.optInt("violation_count", 0),
            maxBiometricUnlocks = dec.optInt("max_biometric_unlocks", 2),
            recommendedIntervalMs = dec.optLong("recommended_interval_ms", 650L),
            warningHint = hint,
            triggeredAlert = alert,
            alertRowId = rowId,
        )
    }
}

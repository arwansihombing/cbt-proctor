package com.proctor.exam

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.util.Base64
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.TextView
import androidx.core.text.HtmlCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Pure native XML exam renderer for API Key Mode (ZERO WebView RAM usage):
 * - 1 question per page with Next/Prev & horizontal jump bar
 * - Lazy 5-question chunked encrypted download (jumping to Q7 fetches Q6..Q10)
 * - Supports Multiple Choice (with image/math), Short Answer, & Essay (with Photo + OCR)
 */
class NativeExamController(
    private val context: Context,
    private val scope: CoroutineScope,
    private val tvChunkStatus: TextView,
    private val llJumpBar: LinearLayout,
    private val tvCounter: TextView,
    private val tvPrompt: TextView,
    private val ivQuestionImage: ImageView,
    private val tvQuestionMath: TextView,
    private val tvTechnicalTerms: TextView,
    private val rgOptions: RadioGroup,
    private val etShortAnswer: EditText,
    private val llEssayPhotoSection: LinearLayout,
    private val btnTakeEssayPhoto: Button,
    private val ivEssayPhotoPreview: ImageView,
    private val tvEssayOcrStatus: TextView,
    private val btnPrev: Button,
    private val btnNext: Button,
    private val btnSubmit: Button,
    private val onRequestChunk: suspend (examId: String, chunkIndex: Int, start: Int, limit: Int) -> ExamChunk?,
    private val onRequestEssayPhotoCapture: (question: ExamQuestion) -> Unit,
    private val onAnswerSaved: (questionId: String, value: String) -> Unit,
    private val onSubmitRequested: (examId: String) -> Unit,
) {
    private var manifest: ExamManifest? = null
    private var orderedStubs: List<QuestionStub> = emptyList()
    private val cachedChunks = HashMap<Int, ExamChunk>()
    private var currentNumber = 1
    private var uiLang = "id"
    private val localAnswers = HashMap<String, String>()
    private val localEssayPhotos = HashMap<String, String>()
    private val localOcrTexts = HashMap<String, String>()

    fun setUiLanguage(lang: String) {
        uiLang = if (lang.equals("en", ignoreCase = true)) "en" else "id"
        btnPrev.text = if (uiLang == "en") "Previous" else "Sebelumnya"
        btnNext.text = if (uiLang == "en") "Next →" else "Lanjut →"
        btnSubmit.text = if (uiLang == "en") "Finish & Submit" else "Selesai & Kirim Jawaban"
        if (manifest != null) {
            renderJumpBar()
            renderCurrentQuestion()
        }
    }

    fun bindManifest(m: ExamManifest, initialChunk: ExamChunk?) {
        manifest = m
        orderedStubs = ScrambleHelper.orderStubs(m.questionStubs, m.questionOrder)
        cachedChunks.clear()
        localAnswers.clear()
        localEssayPhotos.clear()
        localOcrTexts.clear()
        currentNumber = 1
        if (initialChunk != null) {
            cachedChunks[initialChunk.chunkIndex] = initialChunk
        }

        btnPrev.setOnClickListener {
            saveTextAnswerIfVisible()
            if (currentNumber > 1) jumpToQuestion(currentNumber - 1)
        }
        btnNext.setOnClickListener {
            saveTextAnswerIfVisible()
            val total = manifest?.totalQuestions ?: 1
            if (currentNumber < total) jumpToQuestion(currentNumber + 1)
        }
        btnSubmit.setOnClickListener {
            saveTextAnswerIfVisible()
            manifest?.let { onSubmitRequested(it.examId) }
        }
        btnTakeEssayPhoto.setOnClickListener {
            val q = getLoadedQuestion(currentNumber) ?: return@setOnClickListener
            onRequestEssayPhotoCapture(q)
        }

        renderJumpBar()
        renderCurrentQuestion()
    }

    fun getCurrentExamId(): String? = manifest?.examId
    fun getCurrentSubject(): String = manifest?.subject ?: ""

    fun onEssayPhotoOcrResult(questionId: String, dataUri: String, ocrCombined: String, statusMsg: String) {
        localEssayPhotos[questionId] = dataUri
        if (ocrCombined.isNotBlank()) {
            localOcrTexts[questionId] = ocrCombined
            val prev = localAnswers[questionId] ?: ""
            val updated = if (prev.isBlank()) ocrCombined else "$prev\n$ocrCombined"
            localAnswers[questionId] = updated
            ProctorBridge.nativeSaveExamAnswer(questionId, updated, System.currentTimeMillis())
            onAnswerSaved(questionId, updated)
        }
        val cur = getLoadedQuestion(currentNumber)
        if (cur?.id == questionId) {
            renderEssayPhoto(questionId)
            tvEssayOcrStatus.text = statusMsg
            if (ocrCombined.isNotBlank()) {
                etShortAnswer.setText(localAnswers[questionId] ?: "")
            }
        }
    }

    private fun jumpToQuestion(num: Int) {
        val m = manifest ?: return
        currentNumber = num.coerceIn(1, m.totalQuestions.coerceAtLeast(1))
        // T21: Look up question by scrambled display number -> stub ID
        val stub = orderedStubs.firstOrNull { it.number == num }
        val chunkIdx = if (stub != null) {
            val origIdx = m.questionStubs.indexOfFirst { it.id == stub.id }.coerceAtLeast(0)
            origIdx / m.chunkSize
        } else {
            (num - 1) / m.chunkSize
        }
        if (cachedChunks.containsKey(chunkIdx)) {
            renderJumpBar()
            renderCurrentQuestion()
            return
        }

        // Download 5-question chunk on demand (e.g., Q7 -> start=6, limit=5 -> Q6..Q10)
        val start = chunkIdx * m.chunkSize + 1
        tvChunkStatus.text = if (uiLang == "en") {
            "Downloading questions $start–${(start + m.chunkSize - 1).coerceAtMost(m.totalQuestions)}..."
        } else {
            "Mengunduh paket soal $start–${(start + m.chunkSize - 1).coerceAtMost(m.totalQuestions)}..."
        }
        scope.launch {
            val loaded = onRequestChunk(m.examId, chunkIdx, start, m.chunkSize)
            if (loaded != null) {
                cachedChunks[chunkIdx] = loaded
            }
            renderJumpBar()
            renderCurrentQuestion()
        }
    }

    private fun getLoadedQuestion(num: Int): ExamQuestion? {
        val m = manifest ?: return null
        val stub = orderedStubs.firstOrNull { it.number == num } ?: return null
        val origIdx = m.questionStubs.indexOfFirst { it.id == stub.id }
        if (origIdx >= 0) {
            val chunkIdx = origIdx / m.chunkSize
            val hit = cachedChunks[chunkIdx]?.questions?.firstOrNull { it.id == stub.id }
            if (hit != null) return hit
        }
        return cachedChunks.values.asSequence().flatMap { it.questions.asSequence() }.firstOrNull { it.id == stub.id }
    }

    private fun saveTextAnswerIfVisible() {
        val q = getLoadedQuestion(currentNumber) ?: return
        if (etShortAnswer.visibility == View.VISIBLE) {
            val text = etShortAnswer.text.toString().trim()
            if (text.isNotEmpty() && localAnswers[q.id] != text) {
                localAnswers[q.id] = text
                ProctorBridge.nativeSaveExamAnswer(q.id, text, System.currentTimeMillis())
                onAnswerSaved(q.id, text)
            }
        }
    }

    private fun renderJumpBar() {
        val m = manifest ?: return
        val cachedRanges = cachedChunks.values.sortedBy { it.chunkIndex }
            .joinToString(" • ") { "${it.start}-${it.end} ✓" }
        tvChunkStatus.text = if (cachedRanges.isNotEmpty()) {
            "Paket terunduh (5 soal/paket): $cachedRanges"
        } else {
            "Belum ada paket soal terunduh"
        }

        llJumpBar.removeAllViews()
        for (stub in orderedStubs) {
            val isCurrent = stub.number == currentNumber
            val isAnswered = !localAnswers[stub.id].isNullOrBlank()
            val origIdx = m.questionStubs.indexOfFirst { it.id == stub.id }.coerceAtLeast(0)
            val isCached = cachedChunks.containsKey(origIdx / m.chunkSize)

            val btn = Button(context).apply {
                text = stub.number.toString()
                textSize = 12f
                minWidth = 0
                minimumWidth = 0
                val lp = LinearLayout.LayoutParams(
                    (40 * resources.displayMetrics.density).toInt(),
                    (36 * resources.displayMetrics.density).toInt(),
                )
                lp.setMargins(0, 0, (4 * resources.displayMetrics.density).toInt(), 0)
                layoutParams = lp
                setPadding(0, 0, 0, 0)
                when {
                    isCurrent -> { setBackgroundColor(Color.parseColor("#1D4ED8")); setTextColor(Color.WHITE) }
                    isAnswered -> { setBackgroundColor(Color.parseColor("#15803D")); setTextColor(Color.WHITE) }
                    isCached -> { setBackgroundColor(Color.parseColor("#DBEAFE")); setTextColor(Color.parseColor("#1E3A8A")) }
                    else -> { setBackgroundColor(Color.parseColor("#E2E8F0")); setTextColor(Color.parseColor("#334155")) }
                }
                setOnClickListener {
                    saveTextAnswerIfVisible()
                    jumpToQuestion(stub.number)
                }
            }
            llJumpBar.addView(btn)
        }
    }

    private fun renderCurrentQuestion() {
        val m = manifest ?: return
        val q = getLoadedQuestion(currentNumber)
        if (q == null) {
            tvCounter.text = "Memuat Soal $currentNumber / ${m.totalQuestions}..."
            tvPrompt.text = "Sedang mengunduh paket 5 soal dari server..."
            ivQuestionImage.visibility = View.GONE
            tvQuestionMath.visibility = View.GONE
            tvTechnicalTerms.visibility = View.GONE
            rgOptions.removeAllViews()
            etShortAnswer.visibility = View.GONE
            llEssayPhotoSection.visibility = View.GONE
            return
        }

        val typeLabel = when (q.questionType) {
            "essay" -> "ESSAY"
            "short_answer" -> "ISIAN SINGKAT"
            else -> "PILIHAN GANDA"
        }
        tvCounter.text = "Soal $currentNumber / ${m.totalQuestions} • $typeLabel"
        tvPrompt.text = if (q.promptHtml.isNotBlank()) {
            HtmlCompat.fromHtml(q.promptHtml, HtmlCompat.FROM_HTML_MODE_COMPACT)
        } else {
            q.prompt
        }

        // Memory-safe question image rendering
        if (q.imageB64.isNotBlank()) {
            val bmp = decodeCompactBitmap(q.imageB64, 512)
            if (bmp != null) {
                ivQuestionImage.setImageBitmap(bmp)
                ivQuestionImage.visibility = View.VISIBLE
            } else {
                ivQuestionImage.visibility = View.GONE
            }
        } else {
            ivQuestionImage.setImageDrawable(null)
            ivQuestionImage.visibility = View.GONE
        }

        if (q.mathLatex.isNotBlank()) {
            tvQuestionMath.text = q.mathLatex
            tvQuestionMath.visibility = View.VISIBLE
        } else {
            tvQuestionMath.visibility = View.GONE
        }

        // T19: Render bilingual technical terms side-by-side (e.g. "voltage / tegangan")
        if (q.technicalTerms.isNotEmpty()) {
            val header = if (uiLang == "en") "Technical Terms:" else "Istilah Teknis:"
            val items = q.technicalTerms.joinToString("  •  ") { "${it.termEn} / ${it.termId}" }
            tvTechnicalTerms.text = "$header $items"
            tvTechnicalTerms.visibility = View.VISIBLE
        } else {
            tvTechnicalTerms.visibility = View.GONE
        }

        btnPrev.isEnabled = currentNumber > 1
        btnNext.isEnabled = currentNumber < m.totalQuestions

        rgOptions.setOnCheckedChangeListener(null)
        rgOptions.removeAllViews()

        val savedValue = localAnswers[q.id]
        if (q.questionType == "multiple_choice" && q.options.isNotEmpty()) {
            rgOptions.visibility = View.VISIBLE
            etShortAnswer.visibility = View.GONE
            llEssayPhotoSection.visibility = View.GONE

            val orderedOptions = ScrambleHelper.orderOptions(q.id, q.options, m.optionOrder)
            orderedOptions.forEach { opt ->
                val display = buildString {
                    append("${opt.key}. ${opt.label}")
                    if (opt.mathLatex.isNotBlank() && opt.mathLatex != opt.label) {
                        append("  [${opt.mathLatex}]")
                    }
                }
                val rb = RadioButton(context).apply {
                    id = View.generateViewId()
                    tag = opt.key
                    text = display
                    textSize = 15f
                    setPadding(8, 12, 8, 12)
                    isChecked = (opt.key == savedValue)
                }
                rgOptions.addView(rb)
            }

            rgOptions.setOnCheckedChangeListener { group, checkedId ->
                val selected = group.findViewById<RadioButton>(checkedId) ?: return@setOnCheckedChangeListener
                val key = selected.tag?.toString() ?: return@setOnCheckedChangeListener
                localAnswers[q.id] = key
                ProctorBridge.nativeSaveExamAnswer(q.id, key, System.currentTimeMillis())
                onAnswerSaved(q.id, key)
                renderJumpBar()
            }
        } else {
            rgOptions.visibility = View.GONE
            etShortAnswer.visibility = View.VISIBLE
            etShortAnswer.setText(savedValue ?: "")
            etShortAnswer.hint = if (q.questionType == "essay") {
                "Ketik jawaban essay / gunakan foto OCR di bawah..."
            } else {
                "Ketik jawaban singkat..."
            }

            if (q.questionType == "essay" || q.allowPhotoAnswer) {
                llEssayPhotoSection.visibility = View.VISIBLE
                renderEssayPhoto(q.id)
            } else {
                llEssayPhotoSection.visibility = View.GONE
            }
        }
    }

    private fun renderEssayPhoto(questionId: String) {
        val uri = localEssayPhotos[questionId]
        if (!uri.isNullOrBlank()) {
            val bmp = decodeCompactBitmap(uri, 420)
            if (bmp != null) {
                ivEssayPhotoPreview.setImageBitmap(bmp)
                ivEssayPhotoPreview.visibility = View.VISIBLE
            }
        } else {
            ivEssayPhotoPreview.visibility = View.GONE
        }
        tvEssayOcrStatus.text = localOcrTexts[questionId]?.let { "OCR: $it" } ?: "Belum ada foto jawaban"
    }

    private fun decodeCompactBitmap(dataUriOrB64: String, maxDim: Int): Bitmap? {
        return try {
            val pure = dataUriOrB64.substringAfter(";base64,", dataUriOrB64)
            val bytes = Base64.decode(pure, Base64.DEFAULT)
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            var sample = 1
            while (bounds.outWidth / sample > maxDim || bounds.outHeight / sample > maxDim) {
                sample *= 2
            }
            val opts = BitmapFactory.Options().apply { inSampleSize = sample }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
        } catch (_: Exception) {
            null
        }
    }
}

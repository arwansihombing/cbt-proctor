package com.proctor.exam

import android.graphics.Bitmap
import android.Manifest
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.CountDownTimer
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.util.Base64
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Locale

class MainActivity : AppCompatActivity() {

    private enum class ExamMode { API_KEY, LINK }
    private enum class AppScreen { LOGIN, PREFLIGHT, EXAM, LOCKDOWN }

    // Panels
    private lateinit var panelLogin: ScrollView
    private lateinit var panelPreflight: ScrollView
    private lateinit var panelExam: LinearLayout
    private lateinit var panelLockdown: ScrollView

    // Login views
    private lateinit var rgMode: RadioGroup
    private lateinit var rbModeApiKey: RadioButton
    private lateinit var etServerUrl: EditText
    private lateinit var tvModeFieldLabel: TextView
    private lateinit var etModeCredential: EditText
    private lateinit var etStudentId: EditText
    private lateinit var etPassword: EditText
    private lateinit var etExamId: EditText
    private lateinit var tvLoginTitle: TextView
    private lateinit var tvLoginSubtitle: TextView
    private lateinit var tvDeepLinkBanner: TextView
    private lateinit var btnToggleLang: Button
    private lateinit var btnStartPreflight: Button
    private lateinit var tvLoginError: TextView
    private lateinit var examHeaderBar: LinearLayout
    private lateinit var tvConfessionPhrase: TextView

    // Pre-flight views
    private lateinit var tvStep1Status: TextView
    private lateinit var tvStep2Status: TextView
    private lateinit var tvStep3Status: TextView
    private lateinit var tvStep4Status: TextView
    private lateinit var pbPreflight: ProgressBar
    private lateinit var tvPreflightDetail: TextView
    private lateinit var btnPreflightBack: Button
    private lateinit var btnPreflightRetry: Button
    private lateinit var btnBeginExam: Button

    // Exam views
    private lateinit var tvExamTitle: TextView
    private lateinit var tvProctorBadge: TextView
    private lateinit var tvExamTimer: TextView
    private lateinit var webViewContainer: FrameLayout
    private lateinit var nativeExamContainer: LinearLayout

    // Lockdown views
    private lateinit var tvLockdownHeader: TextView
    private lateinit var tvLockdownReason: TextView
    private lateinit var tvLockdownAttempts: TextView
    private lateinit var cardBiometricUnlock: LinearLayout
    private lateinit var btnRecordConfession: Button
    private lateinit var tvVoiceResult: TextView
    private lateinit var btnVerifyUnlockFace: Button
    private lateinit var tvFaceUnlockResult: TextView
    private lateinit var etSupervisorToken: EditText
    private lateinit var btnSupervisorUnlock: Button
    private lateinit var tvSupervisorResult: TextView

    // Controllers
    private lateinit var cameraController: CameraProctorController
    private lateinit var audioMonitor: AudioVadMonitor
    private lateinit var webViewHelper: LockedWebViewHelper
    private lateinit var nativeExamController: NativeExamController
    private var speechRecognizer: SpeechRecognizer? = null
    private var examTimer: CountDownTimer? = null
    private var preflightJob: Job? = null
    private var remoteUnlockPollJob: Job? = null

    // Session state
    private var currentScreen = AppScreen.LOGIN
    private var examMode = ExamMode.API_KEY
    private var serverBaseUrl = ""
    private var modeCredential = ""
    private var studentId = ""
    private var passwordInput = ""
    private var requestedExamId = ""
    private var accessToken = ""
    private var sessionToken = ""
    // Decision D2: session_dek lives strictly in memory (never persisted to disk)
    @Volatile
    private var sessionDekB64 = ""
    private var currentUiLang = "id"
    private var activeFaceThreshold = MobileFaceNetEmbedder.THRESHOLD_ARCFACE
    private var deepLinkToken = ""
    private var loadedExamManifest: ExamManifest? = null
    private var loadedInitialChunk: ExamChunk? = null
    private var examActive = false
    private var isPinningPromptPending = false
    private var isCapturingEssayPhoto = false
    private var pendingEssayQuestion: ExamQuestion? = null
    private var lastCameraPhase = "Kamera Depan Aktif"

    private val essayPhotoLauncher = registerForActivityResult(
        ActivityResultContracts.TakePicturePreview()
    ) { bitmap: Bitmap? ->
        isCapturingEssayPhoto = false
        val q = pendingEssayQuestion
        pendingEssayQuestion = null
        if (bitmap == null || q == null) return@registerForActivityResult
        lifecycleScope.launch {
            val dataUri = withContext(Dispatchers.Default) {
                val out = ByteArrayOutputStream(32_000)
                bitmap.compress(Bitmap.CompressFormat.JPEG, 78, out)
                "data:image/jpeg;base64," + Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
            }
            val ocr = NetworkSyncClient.ocrEssayPhoto(
                serverBaseUrl = serverBaseUrl,
                imageDataUri = dataUri,
                subjectHint = nativeExamController.getCurrentSubject(),
                questionPrompt = q.prompt,
                apiKey = modeCredential,
                sessionToken = sessionToken,
            )
            val combined = buildString {
                if (ocr.ocrText.isNotBlank()) append(ocr.ocrText)
                if (ocr.musicNotation.isNotBlank()) {
                    if (isNotEmpty()) append("\n")
                    append("[Notasi Musik]: ${ocr.musicNotation}")
                }
                if (ocr.latexFormulas.isNotEmpty()) {
                    if (isNotEmpty()) append("\n")
                    append("[LaTeX]: ${ocr.latexFormulas.joinToString(" ; ")}")
                }
            }
            val msg = if (ocr.ok) {
                "${ocr.engine}: ${ocr.note}"
            } else {
                ocr.note
            }
            nativeExamController.onEssayPhotoOcrResult(q.id, dataUri, combined, msg)
        }
    }

    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) { results ->
        val allGranted = results.values.all { it }
        if (allGranted) {
            continuePreflightAfterPermissions()
        } else {
            tvStep1Status.text = "1. Izin & Overlay: GAGAL (izin kamera/mikrofon ditolak)"
            tvStep1Status.setTextColor(getColor(R.color.status_error))
            btnPreflightRetry.visibility = View.VISIBLE
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        // Block screenshots, screen recording, and recents thumbnail
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        setContentView(R.layout.activity_main)

        bindViews()
        initRustCore()

        cameraController = CameraProctorController(
            context = this,
            lifecycleOwner = this,
            embedder = MobileFaceNetEmbedder(this),
        )
        audioMonitor = AudioVadMonitor(this)
        webViewHelper = LockedWebViewHelper(this, webViewContainer)
        nativeExamController = NativeExamController(
            context = this,
            scope = lifecycleScope,
            tvChunkStatus = findViewById(R.id.tvChunkStatus),
            llJumpBar = findViewById(R.id.llQuestionJumpBar),
            tvCounter = findViewById(R.id.tvQuestionCounter),
            tvPrompt = findViewById(R.id.tvQuestionPrompt),
            ivQuestionImage = findViewById(R.id.ivQuestionImage),
            tvQuestionMath = findViewById(R.id.tvQuestionMath),
            tvTechnicalTerms = findViewById(R.id.tvTechnicalTerms),
            rgOptions = findViewById(R.id.rgQuestionOptions),
            etShortAnswer = findViewById(R.id.etShortAnswer),
            llEssayPhotoSection = findViewById(R.id.llEssayPhotoSection),
            btnTakeEssayPhoto = findViewById(R.id.btnTakeEssayPhoto),
            ivEssayPhotoPreview = findViewById(R.id.ivEssayPhotoPreview),
            tvEssayOcrStatus = findViewById(R.id.tvEssayOcrStatus),
            btnPrev = findViewById(R.id.btnPrevQuestion),
            btnNext = findViewById(R.id.btnNextQuestion),
            btnSubmit = findViewById(R.id.btnSubmitExam),
            onRequestChunk = { examId, chunkIdx, start, limit ->
                fetchAndCacheEncryptedChunk(examId, chunkIdx, start, limit)
            },
            onRequestEssayPhotoCapture = { q ->
                pendingEssayQuestion = q
                isCapturingEssayPhoto = true
                essayPhotoLauncher.launch(null)
            },
            onAnswerSaved = { _, _ -> triggerAnswerSyncOnDemand() },
            onSubmitRequested = { _ -> finishExamSession() },
        )

        setupListeners()
        setupBackNavigationBlock()
        applyUiLanguage(if (Locale.getDefault().language == "en") "en" else "id")
        handleDeepLinkIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleDeepLinkIntent(intent)
    }

    private fun handleDeepLinkIntent(incoming: Intent?) {
        val raw = incoming?.dataString ?: return
        val parsed = DeepLinkParser.parse(raw) ?: return
        etServerUrl.setText(parsed.serverBaseUrl)
        etExamId.setText(parsed.examId)
        serverBaseUrl = parsed.serverBaseUrl
        requestedExamId = parsed.examId
        deepLinkToken = parsed.token
        tvDeepLinkBanner.visibility = View.VISIBLE
        tvDeepLinkBanner.text = if (currentUiLang == "en") {
            "Deep link detected: ${parsed.examId} (${parsed.host})"
        } else {
            "Deep link terdeteksi: ${parsed.examId} (${parsed.host})"
        }
        if (parsed.token.isNotBlank()) {
            lifecycleScope.launch {
                val res = NetworkSyncClient.validateDeepLink(parsed.serverBaseUrl, parsed.token, parsed.examId)
                tvDeepLinkBanner.text = if (res.valid) {
                    "Deep link VALID: ${parsed.examId}"
                } else {
                    "Deep link: ${res.message}"
                }
            }
        }
    }

    private fun applyUiLanguage(lang: String) {
        currentUiLang = if (lang.equals("en", ignoreCase = true)) "en" else "id"
        nativeExamController.setUiLanguage(currentUiLang)
        if (currentUiLang == "en") {
            tvLoginTitle.text = "Online Exam & BYOD Proctor"
            tvLoginSubtitle.text = "2GB RAM Friendly • Multi-Tenant • v2.1.0"
            btnStartPreflight.text = "Continue to Pre-Flight Check"
            tvConfessionPhrase.text = "I apologize for cheating earlier, if I cheat again I am ready to be disqualified."
        } else {
            tvLoginTitle.text = "Ujian Online & Proktor BYOD"
            tvLoginSubtitle.text = "Ringan RAM 2GB • Multi-Tenant • v2.1.0"
            btnStartPreflight.text = "Lanjut ke Pre-Flight Check"
            tvConfessionPhrase.text = getString(R.string.confession_phrase)
        }
    }

    private fun applyTenantBranding(primaryHex: String, name: String) {
        try {
            val color = Color.parseColor(primaryHex)
            examHeaderBar.setBackgroundColor(color)
            btnStartPreflight.setBackgroundColor(color)
        } catch (_: Exception) {
        }
        if (name.isNotBlank()) {
            tvLoginTitle.text = name
        }
    }

    private fun bindViews() {
        panelLogin = findViewById(R.id.panelLogin)
        panelPreflight = findViewById(R.id.panelPreflight)
        panelExam = findViewById(R.id.panelExam)
        panelLockdown = findViewById(R.id.panelLockdown)

        rgMode = findViewById(R.id.rgMode)
        rbModeApiKey = findViewById(R.id.rbModeApiKey)
        etServerUrl = findViewById(R.id.etServerUrl)
        tvModeFieldLabel = findViewById(R.id.tvModeFieldLabel)
        etModeCredential = findViewById(R.id.etModeCredential)
        etStudentId = findViewById(R.id.etStudentId)
        etPassword = findViewById(R.id.etPassword)
        etExamId = findViewById(R.id.etExamId)
        tvLoginTitle = findViewById(R.id.tvLoginTitle)
        tvLoginSubtitle = findViewById(R.id.tvLoginSubtitle)
        tvDeepLinkBanner = findViewById(R.id.tvDeepLinkBanner)
        btnToggleLang = findViewById(R.id.btnToggleLang)
        btnStartPreflight = findViewById(R.id.btnStartPreflight)
        tvLoginError = findViewById(R.id.tvLoginError)
        examHeaderBar = findViewById(R.id.examHeaderBar)
        tvConfessionPhrase = findViewById(R.id.tvConfessionPhrase)

        tvStep1Status = findViewById(R.id.tvStep1Status)
        tvStep2Status = findViewById(R.id.tvStep2Status)
        tvStep3Status = findViewById(R.id.tvStep3Status)
        tvStep4Status = findViewById(R.id.tvStep4Status)
        pbPreflight = findViewById(R.id.pbPreflight)
        tvPreflightDetail = findViewById(R.id.tvPreflightDetail)
        btnPreflightBack = findViewById(R.id.btnPreflightBack)
        btnPreflightRetry = findViewById(R.id.btnPreflightRetry)
        btnBeginExam = findViewById(R.id.btnBeginExam)

        tvExamTitle = findViewById(R.id.tvExamTitle)
        tvProctorBadge = findViewById(R.id.tvProctorBadge)
        tvExamTimer = findViewById(R.id.tvExamTimer)
        webViewContainer = findViewById(R.id.webViewContainer)
        nativeExamContainer = findViewById(R.id.nativeExamContainer)

        tvLockdownHeader = findViewById(R.id.tvLockdownHeader)
        tvLockdownReason = findViewById(R.id.tvLockdownReason)
        tvLockdownAttempts = findViewById(R.id.tvLockdownAttempts)
        cardBiometricUnlock = findViewById(R.id.cardBiometricUnlock)
        btnRecordConfession = findViewById(R.id.btnRecordConfession)
        tvVoiceResult = findViewById(R.id.tvVoiceResult)
        btnVerifyUnlockFace = findViewById(R.id.btnVerifyUnlockFace)
        tvFaceUnlockResult = findViewById(R.id.tvFaceUnlockResult)
        etSupervisorToken = findViewById(R.id.etSupervisorToken)
        btnSupervisorUnlock = findViewById(R.id.btnSupervisorUnlock)
        tvSupervisorResult = findViewById(R.id.tvSupervisorResult)
    }

    private fun initRustCore() {
        val dbFile = File(filesDir, "proctor_core.db")
        val initJson = ProctorBridge.nativeInit(dbFile.absolutePath, "")
        val obj = JSONObject(initJson)
        if (!obj.optBoolean("ok", false)) {
            Toast.makeText(
                this,
                "Gagal memuat Rust Core: ${obj.optString("error")}",
                Toast.LENGTH_LONG,
            ).show()
        }
    }

    private fun showScreen(screen: AppScreen) {
        currentScreen = screen
        panelLogin.visibility = if (screen == AppScreen.LOGIN) View.VISIBLE else View.GONE
        panelPreflight.visibility = if (screen == AppScreen.PREFLIGHT) View.VISIBLE else View.GONE
        panelExam.visibility = if (screen == AppScreen.EXAM) View.VISIBLE else View.GONE
        panelLockdown.visibility = if (screen == AppScreen.LOCKDOWN) View.VISIBLE else View.GONE
    }

    private fun setupListeners() {
        rgMode.setOnCheckedChangeListener { _, checkedId ->
            if (checkedId == R.id.rbModeApiKey) {
                examMode = ExamMode.API_KEY
                tvModeFieldLabel.text = "API Key Sekolah"
                etModeCredential.hint = "sch_live_xxxxxxxx"
            } else {
                examMode = ExamMode.LINK
                tvModeFieldLabel.text = "URL Ujian Sekolah"
                etModeCredential.hint = "https://ujian.sekolah.sch.id/sesi/123"
            }
        }

        btnToggleLang.setOnClickListener {
            val next = if (currentUiLang == "id") "en" else "id"
            applyUiLanguage(next)
            val base = etServerUrl.text.toString().trim()
            if (base.startsWith("https://") || base.startsWith("http://")) {
                lifecycleScope.launch {
                    val map = NetworkSyncClient.fetchI18nStrings(base, next)
                    map["login.submit"]?.takeIf { it.isNotBlank() }?.let { btnStartPreflight.text = it }
                }
            }
        }

        btnStartPreflight.setOnClickListener {
            val base = etServerUrl.text.toString().trim()
            val cred = etModeCredential.text.toString().trim()
            val sid = etStudentId.text.toString().trim()
            val pw = etPassword.text.toString()
            val eid = etExamId.text.toString().trim()

            if (base.isEmpty() || sid.isEmpty() || (cred.isEmpty() && pw.isEmpty())) {
                tvLoginError.text = if (currentUiLang == "en") {
                    "Server URL, Student ID, and API Key or Password are required."
                } else {
                    "URL server, NISN/ID, dan API Key atau Password wajib diisi."
                }
                tvLoginError.visibility = View.VISIBLE
                return@setOnClickListener
            }
            if (!base.startsWith("https://") && !base.startsWith("http://")) {
                tvLoginError.text = "URL server harus diawali https://"
                tvLoginError.visibility = View.VISIBLE
                return@setOnClickListener
            }

            tvLoginError.visibility = View.GONE
            serverBaseUrl = base
            modeCredential = cred
            studentId = sid
            passwordInput = pw
            requestedExamId = eid
            examMode = if (rbModeApiKey.isChecked) ExamMode.API_KEY else ExamMode.LINK

            showScreen(AppScreen.PREFLIGHT)
            startSequentialPreflight()
        }

        btnPreflightBack.setOnClickListener {
            preflightJob?.cancel()
            lifecycleScope.launch { cameraController.unbindAllSafe() }
            showScreen(AppScreen.LOGIN)
        }

        btnPreflightRetry.setOnClickListener {
            startSequentialPreflight()
        }

        btnBeginExam.setOnClickListener {
            startExamSession()
        }

        btnRecordConfession.setOnClickListener {
            startSpeechConfession()
        }

        btnVerifyUnlockFace.setOnClickListener {
            verifyFaceForUnlock()
        }

        btnSupervisorUnlock.setOnClickListener {
            val token = etSupervisorToken.text.toString()
            val res = ProctorBridge.verifySupervisorToken(token)
            tvSupervisorResult.text = res.message
            if (res.alertRowId != null) triggerAlertSyncOnDemand()
            if (res.unlocked) {
                etSupervisorToken.setText("")
                resumeExamAfterUnlock()
            }
        }
    }

    private fun setupBackNavigationBlock() {
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (examActive || currentScreen == AppScreen.LOCKDOWN) {
                    Toast.makeText(
                        this@MainActivity,
                        "Tombol kembali dikunci selama ujian berlangsung.",
                        Toast.LENGTH_SHORT,
                    ).show()
                } else if (currentScreen == AppScreen.PREFLIGHT) {
                    preflightJob?.cancel()
                    showScreen(AppScreen.LOGIN)
                } else {
                    isEnabled = false
                    onBackPressedDispatcher.onBackPressed()
                }
            }
        })
    }

    // ===================== PRE-FLIGHT CHECK (SEQUENTIAL) =====================

    private fun startSequentialPreflight() {
        preflightJob?.cancel()
        pbPreflight.progress = 0
        btnBeginExam.isEnabled = false
        btnPreflightRetry.visibility = View.GONE
        tvPreflightDetail.text = "Memulai pemeriksaan perangkat..."

        resetStepViews()

        // Step 1: Permissions & Overlay
        tvStep1Status.text = "1. Izin & Overlay: Memeriksa..."
        val neededPermissions = mutableListOf(Manifest.permission.CAMERA, Manifest.permission.RECORD_AUDIO)
        val missing = neededPermissions.filter {
            ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED
        }
        if (missing.isNotEmpty()) {
            permissionLauncher.launch(missing.toTypedArray())
            return
        }
        continuePreflightAfterPermissions()
    }

    private fun resetStepViews() {
        val neutral = getColor(R.color.text_primary)
        tvStep1Status.text = "1. Izin & Overlay: Menunggu"
        tvStep2Status.text = "2. Kamera Depan & Verifikasi Wajah Server: Menunggu"
        tvStep3Status.text = "3. Kamera Belakang (Deteksi Lensa): Menunggu"
        tvStep4Status.text = "4. Speaker & Mikrofon (VAD): Menunggu"
        listOf(tvStep1Status, tvStep2Status, tvStep3Status, tvStep4Status).forEach {
            it.setTextColor(neutral)
        }
    }

    private fun continuePreflightAfterPermissions() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M && Settings.canDrawOverlays(this)) {
            tvStep1Status.text = "1. Izin & Overlay: PERINGATAN (Overlay aktif)"
            tvStep1Status.setTextColor(getColor(R.color.status_warn))
            tvPreflightDetail.text = "Nonaktifkan izin 'Tampilkan di atas aplikasi lain' pada aplikasi pihak ketiga."
            btnPreflightRetry.visibility = View.VISIBLE
            return
        }

        tvStep1Status.text = "1. Izin & Overlay: LULUS"
        tvStep1Status.setTextColor(getColor(R.color.status_ok))
        pbPreflight.progress = 1

        preflightJob = lifecycleScope.launch {
            // Step 2: Front Camera + Server Face Verification + store local_face_key
            tvStep2Status.text = "2. Kamera Depan & Verifikasi Wajah Server: Mengambil foto..."
            val frontRes = cameraController.runPreflightFrontCamera()
            if (!frontRes.success) {
                failStep(tvStep2Status, "2. Kamera Depan: GAGAL (${frontRes.message})", frontRes.message)
                return@launch
            }

            // Decision D3 / T18: Optional NISN + password login returning JWT + face metric over TLS
            var enrolledFromLogin: FloatArray? = null
            if (passwordInput.isNotBlank()) {
                val login = NetworkSyncClient.loginWithPassword(
                    serverBaseUrl = serverBaseUrl,
                    nisn = studentId,
                    password = passwordInput,
                    deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}",
                )
                if (!login.ok) {
                    failStep(tvStep2Status, "2. Login NISN/Password: DITOLAK", login.message)
                    return@launch
                }
                accessToken = login.accessToken
                sessionToken = login.sessionToken
                enrolledFromLogin = KeystoreCipher.decodeFaceMetricB64(login.faceMetricB64)
                if (enrolledFromLogin == null && accessToken.isNotBlank()) {
                    val fm = NetworkSyncClient.fetchSessionFaceMetric(serverBaseUrl, accessToken, sessionToken)
                    enrolledFromLogin = KeystoreCipher.decodeFaceMetricB64(fm.faceMetricB64)
                }
                if (enrolledFromLogin != null) {
                    val ver = if (enrolledFromLogin.size >= 512) "arcface_512" else "legacy_128"
                    activeFaceThreshold = if (enrolledFromLogin.size >= 192) {
                        MobileFaceNetEmbedder.THRESHOLD_ARCFACE
                    } else {
                        MobileFaceNetEmbedder.THRESHOLD_LEGACY
                    }
                    KeystoreCipher.saveWrappedFaceMetric(this@MainActivity, enrolledFromLogin, ver)
                }
            }

            tvPreflightDetail.text = "Mengirim ${frontRes.jpegFramesBase64.size} foto ringan (320x240) ke server..."
            val modeStr = if (examMode == ExamMode.API_KEY) "API_KEY" else "LINK"
            val authRes = if (modeCredential.isNotBlank()) {
                NetworkSyncClient.verifyInitialFace(
                    serverBaseUrl = serverBaseUrl,
                    studentId = studentId,
                    mode = modeStr,
                    apiKeyOrExamUrl = modeCredential,
                    jpegFramesBase64 = frontRes.jpegFramesBase64,
                    deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}",
                )
            } else {
                FaceAuthResponse(
                    verified = accessToken.isNotBlank(),
                    sessionToken = sessionToken,
                    localFaceKey = enrolledFromLogin,
                    supervisorTokenHash = "",
                    message = "OK (JWT login)",
                )
            }
            if (!authRes.verified) {
                failStep(tvStep2Status, "2. Verifikasi Wajah Server: DITOLAK", authRes.message)
                return@launch
            }

            if (authRes.sessionToken.isNotBlank()) sessionToken = authRes.sessionToken
            ProctorBridge.nativeResetSession(authRes.supervisorTokenHash)

            // Decision D3: Store face metric wrapped with Android Keystore (never plaintext on disk)
            val keyToStore = enrolledFromLogin ?: authRes.localFaceKey ?: frontRes.fallbackEmbedding
            if (keyToStore != null) {
                val ver = if (keyToStore.size >= 192) "arcface_512" else "legacy_128"
                activeFaceThreshold = if (keyToStore.size >= 192) {
                    MobileFaceNetEmbedder.THRESHOLD_ARCFACE
                } else {
                    MobileFaceNetEmbedder.THRESHOLD_LEGACY
                }
                KeystoreCipher.saveWrappedFaceMetric(this@MainActivity, keyToStore, ver)
                ProctorBridge.nativeSaveLocalFaceKey(keyToStore)
            }

            tvStep2Status.text = "2. Kamera Depan & Verifikasi Wajah: VERIFIED"
            tvStep2Status.setTextColor(getColor(R.color.status_ok))
            pbPreflight.progress = 2

            // Step 3: Back Camera (after unbindAll inside controller)
            tvStep3Status.text = "3. Kamera Belakang: Memeriksa lensa (~2 detik)..."
            val backRes = cameraController.runPreflightBackCamera()
            if (!backRes.success) {
                failStep(tvStep3Status, "3. Kamera Belakang: GAGAL", backRes.message)
                return@launch
            }
            tvStep3Status.text = "3. Kamera Belakang: LULUS"
            tvStep3Status.setTextColor(getColor(R.color.status_ok))
            pbPreflight.progress = 3

            // Step 4: Speaker & Mic VAD
            tvStep4Status.text = "4. Speaker & Mikrofon: Memutar nada & rekam ~2 detik..."
            val audioRes = audioMonitor.runSpeakerAndMicCheck()
            if (!audioRes.success) {
                failStep(tvStep4Status, "4. Speaker & Mikrofon: GAGAL", audioRes.message)
                return@launch
            }
            tvStep4Status.text = "4. Speaker & Mikrofon: LULUS"
            tvStep4Status.setTextColor(getColor(R.color.status_ok))
            pbPreflight.progress = 4

            // If API Key Mode, start v2 session (HKDF session_dek in memory + scramble + branding)
            if (examMode == ExamMode.API_KEY) {
                tvPreflightDetail.text = "Mengunduh manifest & paket 5 soal pertama (1–5)..."
                val manifest = if (modeCredential.isNotBlank()) {
                    NetworkSyncClient.fetchExamManifest(serverBaseUrl, modeCredential, sessionToken)
                } else {
                    null
                }
                val targetExamId = requestedExamId.ifBlank { manifest?.examId ?: "EX-2026-MTK-01" }
                val sessV2 = NetworkSyncClient.startExamSessionV2(
                    serverBaseUrl = serverBaseUrl,
                    examId = targetExamId,
                    studentId = studentId,
                    studentName = studentId,
                    deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}",
                    apiKey = modeCredential,
                )
                val finalManifest = if (sessV2.ok && sessV2.manifest != null) {
                    sessionToken = sessV2.sessionToken
                    sessionDekB64 = sessV2.sessionDekB64 // memory-only per D2!
                    applyTenantBranding(sessV2.manifest.brandingPrimaryColor, sessV2.manifest.brandingName)
                    sessV2.manifest
                } else {
                    manifest
                }
                if (finalManifest == null) {
                    failStep(tvStep4Status, "4. Unduh Manifest Ujian: GAGAL", "Tidak ada paket ujian aktif dari server.")
                    return@launch
                }
                val chunk0 = fetchAndCacheEncryptedChunk(finalManifest.examId, 0, 1, finalManifest.chunkSize)
                if (chunk0 == null) {
                    failStep(tvStep4Status, "4. Unduh Paket Soal 1–5: GAGAL", "Gagal mengunduh/mendekripsi chunk pertama.")
                    return@launch
                }
                loadedExamManifest = finalManifest
                loadedInitialChunk = chunk0
            }

            tvPreflightDetail.text = "Semua pemeriksaan lulus! Siap mengunci layar dan memulai ujian."
            btnBeginExam.isEnabled = true
        }
    }

    private fun failStep(tv: TextView, title: String, detail: String) {
        tv.text = title
        tv.setTextColor(getColor(R.color.status_error))
        tvPreflightDetail.text = detail
        btnPreflightRetry.visibility = View.VISIBLE
        btnBeginExam.isEnabled = false
    }

    // ===================== EXAM EXECUTION & BYOD LOCK =====================

    private fun startExamSession() {
        examActive = true
        showScreen(AppScreen.EXAM)

        // Pin screen (standard Android Lock Task / Screen Pinning, zero ADB needed)
        activateScreenPinningSafe()

        when (examMode) {
            ExamMode.LINK -> {
                webViewContainer.visibility = View.VISIBLE
                nativeExamContainer.visibility = View.GONE
                tvExamTitle.text = "Ujian Web Terkunci"
                webViewHelper.loadLockedUrl(modeCredential)
                startExamTimer(90)
            }

            ExamMode.API_KEY -> {
                webViewContainer.visibility = View.GONE
                nativeExamContainer.visibility = View.VISIBLE
                val manifest = loadedExamManifest ?: run {
                    Toast.makeText(this, "Manifest ujian belum tersedia", Toast.LENGTH_LONG).show()
                    return
                }
                tvExamTitle.text = manifest.title
                nativeExamController.bindManifest(manifest, loadedInitialChunk)
                startExamTimer(manifest.durationMinutes)
            }
        }

        startBackgroundProctors()
    }

    private fun activateScreenPinningSafe() {
        isPinningPromptPending = true
        try {
            startLockTask()
        } catch (_: Exception) {
        }
        // Grace period so Android's system "Pin app?" dialog doesn't trip focus-loss violation
        lifecycleScope.launch {
            delay(2500L)
            isPinningPromptPending = false
        }
    }

    private fun startBackgroundProctors() {
        val storedFace = KeystoreCipher.loadUnwrappedFaceMetric(this)?.first
        cameraController.startExamProctoring(
            scope = lifecycleScope,
            onDecision = { decision -> runOnUiThread { handleProctorDecision(decision) } },
            onCameraPhase = { phase ->
                lastCameraPhase = phase
                runOnUiThread {
                    tvProctorBadge.text = "$phase • Sync: Idle"
                }
            },
            storedEmbedding = storedFace,
            faceThreshold = activeFaceThreshold,
            onFaceMismatch = { vr ->
                runOnUiThread {
                    triggerAlertSyncOnDemand()
                    val state = ProctorBridge.getLockState()
                    enterLockdownOverlay(
                        reason = vr.message,
                        lockStatus = "PERMANENT_LOCK",
                        violationCount = state.violationCount,
                        maxUnlocks = state.maxBiometricUnlocks,
                    )
                }
            },
        )
        audioMonitor.startMonitoring(lifecycleScope) { decision ->
            runOnUiThread { handleProctorDecision(decision) }
        }
    }

    private fun startExamTimer(durationMinutes: Int) {
        examTimer?.cancel()
        val totalMs = durationMinutes.coerceAtLeast(1) * 60_000L
        examTimer = object : CountDownTimer(totalMs, 1000L) {
            override fun onTick(millisUntilFinished: Long) {
                val secs = millisUntilFinished / 1000L
                val min = secs / 60L
                val rem = secs % 60L
                tvExamTimer.text = String.format(Locale.US, "%02d:%02d", min, rem)
            }

            override fun onFinish() {
                tvExamTimer.text = "00:00"
                finishExamSession()
            }
        }.start()
    }

    private fun handleProctorDecision(decision: ProctorDecision) {
        if (decision.triggeredAlert != null) {
            triggerAlertSyncOnDemand()
        }

        if (decision.lockStatus == "LOCKED_CHEAT" || decision.lockStatus == "PERMANENT_LOCK") {
            enterLockdownOverlay(
                reason = decision.triggeredAlert?.message ?: "Pelanggaran terdeteksi oleh proktor",
                lockStatus = decision.lockStatus,
                violationCount = decision.violationCount,
                maxUnlocks = decision.maxBiometricUnlocks,
            )
            return
        }

        val hint = decision.warningHint
        if (!hint.isNullOrBlank()) {
            tvProctorBadge.text = "Peringatan: $hint"
        } else {
            tvProctorBadge.text = "$lastCameraPhase • Sync: Idle"
        }
    }

    // ===================== BYOD LIFECYCLE & OVERLAY DETECTION =====================

    override fun onPause() {
        super.onPause()
        if (examActive && !isPinningPromptPending && !isCapturingEssayPhoto && currentScreen == AppScreen.EXAM) {
            val d = ProctorBridge.recordByodViolation(
                System.currentTimeMillis(),
                "APP_BACKGROUNDED",
                "Aplikasi dijeda atau siswa mencoba berpindah aplikasi",
            )
            handleProctorDecision(d)
        }
    }

    override fun onStop() {
        super.onStop()
        if (examActive && !isPinningPromptPending && !isCapturingEssayPhoto && currentScreen == AppScreen.EXAM) {
            val d = ProctorBridge.recordByodViolation(
                System.currentTimeMillis(),
                "APP_STOPPED",
                "Aplikasi keluar dari layar utama saat ujian berlangsung",
            )
            handleProctorDecision(d)
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus && examActive && !isPinningPromptPending && !isCapturingEssayPhoto && currentScreen == AppScreen.EXAM) {
            val am = getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M &&
                am.lockTaskModeState == ActivityManager.LOCK_TASK_MODE_NONE
            ) {
                // Screen pinning was exited or notification shade pulled down
                val d = ProctorBridge.recordByodViolation(
                    System.currentTimeMillis(),
                    "WINDOW_FOCUS_LOST",
                    "Fokus layar hilang / screen pinning dilepas",
                )
                handleProctorDecision(d)
            } else {
                val d = ProctorBridge.recordByodViolation(
                    System.currentTimeMillis(),
                    "WINDOW_FOCUS_LOST",
                    "Fokus jendela ujian hilang",
                )
                handleProctorDecision(d)
            }
        }
    }

    override fun onMultiWindowModeChanged(isInMultiWindowMode: Boolean) {
        super.onMultiWindowModeChanged(isInMultiWindowMode)
        if (isInMultiWindowMode && examActive) {
            val d = ProctorBridge.recordByodViolation(
                System.currentTimeMillis(),
                "MULTI_WINDOW_DETECTED",
                "Mode split-screen / multi-window terdeteksi",
            )
            handleProctorDecision(d)
        }
    }

    override fun dispatchTouchEvent(ev: MotionEvent?): Boolean {
        if (ev != null && examActive && currentScreen == AppScreen.EXAM) {
            val obscured = (ev.flags and MotionEvent.FLAG_WINDOW_IS_OBSCURED) != 0
            val partiallyObscured = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                (ev.flags and MotionEvent.FLAG_WINDOW_IS_PARTIALLY_OBSCURED) != 0
            } else {
                false
            }
            if (obscured || partiallyObscured) {
                val d = ProctorBridge.recordByodViolation(
                    System.currentTimeMillis(),
                    "OVERLAY_DETECTED",
                    "Terdeteksi aplikasi mengambang (overlay) menutupi layar ujian",
                )
                handleProctorDecision(d)
                return true
            }
        }
        return super.dispatchTouchEvent(ev)
    }

    // ===================== LOCKDOWN & 2FA BIOMETRIC UNLOCK =====================

    private fun enterLockdownOverlay(
        reason: String,
        lockStatus: String,
        violationCount: Int,
        maxUnlocks: Int,
    ) {
        if (currentScreen != AppScreen.LOCKDOWN) {
            lifecycleScope.launch { cameraController.stopExamProctoring() }
            audioMonitor.stopMonitoring()
            showScreen(AppScreen.LOCKDOWN)
        }

        val isPermanent = lockStatus == "PERMANENT_LOCK"
        tvLockdownHeader.text = if (isPermanent) "KUNCI PERMANEN" else "LAYAR UJIAN TERKUNCI"
        tvLockdownReason.text = reason
        tvLockdownAttempts.text = if (isPermanent) {
            "Pelanggaran ke-$violationCount — Butuh Token Manual Pengawas"
        } else {
            "Pelanggaran: $violationCount / $maxUnlocks kesempatan buka kunci biometrik"
        }

        cardBiometricUnlock.visibility = if (isPermanent) View.GONE else View.VISIBLE
        btnVerifyUnlockFace.isEnabled = false
        tvVoiceResult.text = ""
        tvFaceUnlockResult.text = ""
        tvSupervisorResult.text = ""

        // T5: Poll server every 1.5s while locked so admin remote unlock dismisses overlay <= 2s
        startRemoteUnlockWatcher()
    }

    private fun startRemoteUnlockWatcher() {
        remoteUnlockPollJob?.cancel()
        if (sessionToken.isBlank() || serverBaseUrl.isBlank()) return
        remoteUnlockPollJob = lifecycleScope.launch {
            while (isActive && currentScreen == AppScreen.LOCKDOWN) {
                delay(1500L)
                val status = NetworkSyncClient.fetchSessionLockStatus(serverBaseUrl, sessionToken)
                if (status.ok && !status.permanentLock && status.lockStatus == "ACTIVE" && status.reviewed) {
                    val res = ProctorBridge.applyRemoteAdminUnlock(
                        actorId = status.unlockedBy.ifBlank { "admin" },
                        reason = "Remote admin unlock",
                    )
                    if (res.unlocked) {
                        runOnUiThread {
                            Toast.makeText(
                                this@MainActivity,
                                res.message,
                                Toast.LENGTH_SHORT,
                            ).show()
                            resumeExamAfterUnlock()
                        }
                        break
                    }
                }
            }
        }
    }

    private fun startSpeechConfession() {
        audioMonitor.stopMonitoring()
        if (!SpeechRecognizer.isRecognitionAvailable(this)) {
            tvVoiceResult.text = "Layanan suara tidak tersedia/offline. Gunakan token manual pengawas."
            return
        }

        speechRecognizer?.destroy()
        speechRecognizer = SpeechRecognizer.createSpeechRecognizer(this).apply {
            setRecognitionListener(object : RecognitionListener {
                override fun onReadyForSpeech(params: Bundle?) {
                    tvVoiceResult.text = "Silakan ucapkan kalimat pengakuan sekarang..."
                }

                override fun onBeginningOfSpeech() {}
                override fun onRmsChanged(rmsdB: Float) {}
                override fun onBufferReceived(buffer: ByteArray?) {}
                override fun onEndOfSpeech() {
                    tvVoiceResult.text = "Memeriksa kemiripan kalimat..."
                }

                override fun onError(error: Int) {
                    tvVoiceResult.text = "Gagal mengenali suara (kode $error). Coba lagi atau gunakan token pengawas."
                }

                override fun onResults(results: Bundle?) {
                    val matches = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    val spoken = matches?.firstOrNull() ?: ""
                    val examLang = loadedExamManifest?.language ?: currentUiLang
                    val verify = ProctorBridge.verifyConfession(spoken, 0.78, examLang)
                    val pct = (verify.similarity * 100.0).toInt()
                    if (verify.matched) {
                        tvVoiceResult.text = "Lapis 1 LULUS ($pct% cocok): \"$spoken\""
                        btnVerifyUnlockFace.isEnabled = true
                    } else {
                        tvVoiceResult.text = "Belum cocok ($pct%, minimal 78%): \"$spoken\""
                        btnVerifyUnlockFace.isEnabled = false
                    }
                }

                override fun onPartialResults(partialResults: Bundle?) {}
                override fun onEvent(eventType: Int, params: Bundle?) {}
            })
        }

        val examLang = loadedExamManifest?.language ?: currentUiLang
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, if (examLang.equals("en", ignoreCase = true)) "en-US" else "id-ID")
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        }
        speechRecognizer?.startListening(intent)
    }

    private fun verifyFaceForUnlock() {
        btnVerifyUnlockFace.isEnabled = false
        tvFaceUnlockResult.text = "Membuka kamera depan untuk verifikasi wajah offline..."

        lifecycleScope.launch {
            val stored = KeystoreCipher.loadUnwrappedFaceMetric(this@MainActivity)?.first
            val res = cameraController.runUnlockFaceVerification(
                storedEmbedding = stored,
                threshold = activeFaceThreshold,
            )
            val pct = (res.similarity * 100f).toInt()
            tvFaceUnlockResult.text = "${res.message} (kemiripan: $pct%)"
            if (res.alertRowId != null) triggerAlertSyncOnDemand()

            if (res.unlocked) {
                resumeExamAfterUnlock()
            } else if (res.lockStatus == "PERMANENT_LOCK") {
                val state = ProctorBridge.getLockState()
                enterLockdownOverlay(
                    reason = res.message,
                    lockStatus = state.lockStatus,
                    violationCount = state.violationCount,
                    maxUnlocks = state.maxBiometricUnlocks,
                )
            } else {
                btnVerifyUnlockFace.isEnabled = true
            }
        }
    }

    private fun resumeExamAfterUnlock() {
        remoteUnlockPollJob?.cancel()
        showScreen(AppScreen.EXAM)
        activateScreenPinningSafe()
        startBackgroundProctors()
        Toast.makeText(this, "Ujian dilanjutkan.", Toast.LENGTH_SHORT).show()
    }

    // ===================== ON-DEMAND SYNC =====================

    private fun triggerAlertSyncOnDemand() {
        if (sessionToken.isBlank() || serverBaseUrl.isBlank()) return
        lifecycleScope.launch {
            tvProctorBadge.text = "$lastCameraPhase • Sync: Mengirim alert..."
            val synced = NetworkSyncClient.syncUnsyncedAlerts(serverBaseUrl, sessionToken, studentId)
            tvProctorBadge.text = if (synced > 0) {
                "$lastCameraPhase • Sync: $synced terkirim"
            } else {
                "$lastCameraPhase • Sync: Offline (tersimpan)"
            }
        }
    }

    private suspend fun fetchAndCacheEncryptedChunk(
        examId: String,
        chunkIdx: Int,
        start: Int,
        limit: Int,
        retried: Boolean = false,
    ): ExamChunk? {
        val localSecret = sessionDekB64.ifBlank { modeCredential }
        // Check local Rust SQLite cache first (offline-first!)
        val cached = withContext(Dispatchers.Default) {
            JSONObject(ProctorBridge.nativeLoadChunkJson(examId, chunkIdx, localSecret))
        }
        if (cached.optBoolean("ok", false)) {
            return ProctorBridge.parseExamChunk(cached.getString("chunk_json"))
        }

        val resp = NetworkSyncClient.fetchEncryptedChunkV2(
            serverBaseUrl = serverBaseUrl,
            apiKey = modeCredential,
            sessionToken = sessionToken,
            examId = examId,
            start = start,
            limit = limit,
        )
        if (!resp.ok) {
            if (!retried && resp.invalidateClientCache) {
                ProctorBridge.clearExamChunkCache(examId, chunkIdx)
                return fetchAndCacheEncryptedChunk(examId, chunkIdx, start, limit, retried = true)
            }
            return null
        }

        val stored = withContext(Dispatchers.Default) {
            if (resp.aadB64.isNotBlank() && sessionDekB64.isNotBlank()) {
                ProctorBridge.storeEncryptedChunkV2(
                    examId = resp.examId,
                    chunkIndex = resp.chunkIndex,
                    ciphertextB64 = resp.ciphertextB64,
                    nonceB64 = resp.nonceB64,
                    aadB64 = resp.aadB64,
                    sessionDekB64 = sessionDekB64,
                )
            } else {
                JSONObject(
                    ProctorBridge.nativeStoreEncryptedChunk(
                        examId = resp.examId,
                        chunkIndex = resp.chunkIndex,
                        ciphertextB64 = resp.ciphertextB64,
                        nonceB64 = resp.nonceB64,
                        apiKey = modeCredential,
                        salt = resp.salt,
                    )
                )
            }
        }
        if (!stored.optBoolean("ok", false)) {
            // T2: On decrypt fail, clear cached chunk + refetch once
            if (!retried) {
                ProctorBridge.clearExamChunkCache(examId, chunkIdx)
                return fetchAndCacheEncryptedChunk(examId, chunkIdx, start, limit, retried = true)
            }
            return null
        }
        return ProctorBridge.parseExamChunk(stored.getString("chunk_json"))
    }

    private fun triggerAnswerSyncOnDemand() {
        val eid = loadedExamManifest?.examId ?: return
        if (sessionToken.isBlank() || serverBaseUrl.isBlank()) return
        lifecycleScope.launch {
            NetworkSyncClient.syncUnsyncedAnswers(serverBaseUrl, sessionToken, eid, studentId)
        }
    }

    private fun finishExamSession() {
        examActive = false
        examTimer?.cancel()
        audioMonitor.stopMonitoring()
        lifecycleScope.launch {
            cameraController.stopExamProctoring()
            loadedExamManifest?.let { m ->
                NetworkSyncClient.syncUnsyncedAnswers(serverBaseUrl, sessionToken, m.examId, studentId)
            }
            NetworkSyncClient.syncUnsyncedAlerts(serverBaseUrl, sessionToken, studentId)
            try {
                stopLockTask()
            } catch (_: Exception) {
            }
            webViewHelper.destroy()
            Toast.makeText(this@MainActivity, "Ujian selesai. Jawaban & log telah disinkronkan.", Toast.LENGTH_LONG).show()
            showScreen(AppScreen.LOGIN)
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        examTimer?.cancel()
        remoteUnlockPollJob?.cancel()
        sessionDekB64 = ""
        speechRecognizer?.destroy()
        audioMonitor.stopMonitoring()
        cameraController.release()
        webViewHelper.destroy()
    }
}

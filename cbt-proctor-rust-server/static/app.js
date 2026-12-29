(() => {
  const SYMBOLS = [
    "√", "∛", "∑", "∏", "∫", "∬", "π", "θ", "α", "β", "γ", "Δ", "λ", "μ", "σ",
    "±", "×", "÷", "≤", "≥", "≠", "≈", "∞", "∈", "∉", "⊂", "∀", "∃", "⇒", "⇔",
    "→", "⇌", "°", "H₂O", "CO₂", "♩", "♪", "♫", "♬", "♯", "♭", "♮", "𝄞", "𝄢"
  ];

  const state = {
    tab: location.pathname.startsWith("/guru") ? "guru" : "dashboard",
    drawerOpen: false,
    schools: [],
    users: [],
    exams: [],
    sessions: [],
    alerts: [],
    submissions: [],
    essayAnswers: [],
    analytics: null,
    geminiEnabled: false,
    // Filters
    userFilterText: "",
    userFilterSchool: "",
    userFilterRole: "",
    userFilterFace: "",
    editingUser: null,
    formFaceDataUri: "",
    faceTestUser: null,
    faceTestResult: null,
    // Guru / Word Editor
    activeTeacherId: "",
    examDraft: {
      id: "",
      school_id: "",
      title: "",
      subject: "",
      duration_minutes: 90,
      target_classes: "XI IPA 1",
      room_name: "Lab 1 / BYOD",
      scheduled_start_iso: "2026-12-30T08:00:00+07:00",
      scheduled_end_iso: "2026-12-30T09:30:00+07:00",
    },
    examQuestions: [],
    qDraft: {
      id: "",
      question_type: "multiple_choice",
      prompt: "",
      prompt_html: "",
      math_latex: "",
      image_b64: "",
      options: [
        { key: "A", label: "", label_html: "", image_b64: "", math_latex: "" },
        { key: "B", label: "", label_html: "", image_b64: "", math_latex: "" },
        { key: "C", label: "", label_html: "", image_b64: "", math_latex: "" },
        { key: "D", label: "", label_html: "", image_b64: "", math_latex: "" },
      ],
      correct_answer: "A",
      rubric_keywords_text: "",
      max_score: 10,
      allow_photo_answer: false,
    },
    editingQIndex: -1,
    // Simulators & LMS
    simResult: "",
    lmsPreview: "",
    // Webcam
    webcamStream: null,
    webcamTarget: null, // "form" | "test" | "essay"
    // Student CBT / ExamBrowser PC (/ujian)
    isExamBrowser: location.pathname.startsWith("/ujian"),
    isCbtRoute: location.pathname.startsWith("/ujian") || location.pathname.startsWith("/exam/"),
    cbtExamId: "",
    cbtManifest: null,
    cbtChunks: {}, // chunk_index -> questions[]
    cbtLoadingChunk: false,
    cbtStudentId: "202600123",
    cbtStudentName: "Budi Santoso",
    cbtStarted: false,
    cbtCurrentNum: 1,
    cbtAnswers: {}, // qid -> { value, image_b64, ocr_text }
    cbtOcrInfo: null,
    cbtRemainingSec: 0,
    cbtResult: null,
    cbtTimerId: null,
    pcViolations: 0,
    pcLocked: false,
    pcLockReason: "",
    pcSessionToken: "",
  };

  function esc(str) {
    return String(str ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function renderLatex(tex) {
    if (!tex) return "";
    if (window.katex && typeof window.katex.renderToString === "function") {
      try {
        return window.katex.renderToString(tex, { throwOnError: false, displayMode: false });
      } catch (_) {}
    }
    return `<code>${esc(tex)}</code>`;
  }

  function fmtTime(ms) {
    if (!ms) return "-";
    return new Date(ms).toLocaleString("id-ID", { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit" });
  }

  function showToast(msg) {
    const el = document.getElementById("toast");
    el.textContent = msg;
    el.classList.remove("hidden");
    clearTimeout(window.__toastTimer);
    window.__toastTimer = setTimeout(() => el.classList.add("hidden"), 3500);
  }

  async function api(path, opts = {}) {
    const res = await fetch(path, {
      headers: { "Content-Type": "application/json", ...(opts.headers || {}) },
      ...opts,
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.message || `HTTP ${res.status}`);
    return data;
  }

  function stopWebcam() {
    if (state.webcamStream) {
      state.webcamStream.getTracks().forEach((t) => t.stop());
      state.webcamStream = null;
      state.webcamTarget = null;
    }
  }

  function resizeImageFile(file, maxDim = 480, quality = 0.85) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const img = new Image();
        img.onload = () => {
          const scale = Math.min(1, maxDim / Math.max(img.width, img.height));
          const canvas = document.createElement("canvas");
          canvas.width = Math.max(1, Math.round(img.width * scale));
          canvas.height = Math.max(1, Math.round(img.height * scale));
          canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
          resolve(canvas.toDataURL("image/jpeg", quality));
        };
        img.onerror = reject;
        img.src = reader.result;
      };
      reader.onerror = reject;
      reader.readAsDataURL(file);
    });
  }

  async function startWebcam(target) {
    stopWebcam();
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: target === "essay" ? "environment" : "user", width: { ideal: 640 }, height: { ideal: 480 } },
        audio: false,
      });
      state.webcamStream = stream;
      state.webcamTarget = target;
      render();
      setTimeout(() => {
        const id = target === "form" ? "formWebcam" : target === "test" ? "testWebcam" : "essayWebcam";
        const v = document.getElementById(id);
        if (v) v.srcObject = stream;
      }, 60);
    } catch (e) {
      showToast("Gagal membuka kamera: " + e.message);
    }
  }

  function captureWebcam(target) {
    const id = target === "form" ? "formWebcam" : target === "test" ? "testWebcam" : "essayWebcam";
    const v = document.getElementById(id);
    if (!v || !v.videoWidth) return;
    const canvas = document.createElement("canvas");
    canvas.width = target === "essay" ? 640 : 360;
    canvas.height = Math.round((v.videoHeight / v.videoWidth) * canvas.width);
    canvas.getContext("2d").drawImage(v, 0, 0, canvas.width, canvas.height);
    const dataUri = canvas.toDataURL("image/jpeg", 0.88);
    stopWebcam();
    if (target === "form") {
      state.formFaceDataUri = dataUri;
      render();
    } else if (target === "test") {
      runFaceTest(dataUri);
    } else if (target === "essay") {
      handleEssayPhotoDataUri(dataUri);
    }
  }

  function lockBadge(status) {
    if (status === "ACTIVE") return `<span class="badge badge-green">ACTIVE</span>`;
    if (status === "LOCKED_CHEAT") return `<span class="badge badge-warn">LOCKED_CHEAT</span>`;
    if (status === "PERMANENT_LOCK") return `<span class="badge badge-red">PERMANENT_LOCK</span>`;
    return `<span class="badge badge-slate">${esc(status)}</span>`;
  }

  function typeBadge(t) {
    if (t === "essay") return `<span class="badge badge-purple">ESSAY</span>`;
    if (t === "short_answer") return `<span class="badge badge-warn">ISIAN SINGKAT</span>`;
    return `<span class="badge badge-blue">PG</span>`;
  }

  function verdictBadge(v) {
    if (v === "TEPAT") return `<span class="badge badge-green">TEPAT</span>`;
    if (v === "MENDEKATI_TEPAT") return `<span class="badge badge-blue">MENDEKATI TEPAT</span>`;
    if (v === "PARSIAL") return `<span class="badge badge-warn">PARSIAL</span>`;
    return `<span class="badge badge-red">KURANG TEPAT</span>`;
  }

  function detectPCOS() {
    const ua = navigator.userAgent.toLowerCase();
    if (ua.includes("linux") && !ua.includes("android")) return "Linux ExamBrowser";
    if (ua.includes("windows")) return "Windows ExamBrowser";
    if (ua.includes("android")) return "Android Locked WebView";
    return "Web ExamBrowser";
  }

  async function loadBootstrap() {
    const data = await api("/api/v1/admin/bootstrap");
    state.schools = data.schools || [];
    state.users = data.users || [];
    state.exams = data.exams || [];
    state.sessions = data.sessions || [];
    state.alerts = data.alerts || [];
    state.submissions = data.submissions || [];
    state.essayAnswers = data.essay_answers || [];
    state.analytics = data.analytics || null;
    state.geminiEnabled = !!data.gemini_enabled;
    if (!state.examDraft.school_id && state.schools[0]) state.examDraft.school_id = state.schools[0].id;
    const gurus = state.users.filter((u) => u.role === "GURU");
    if (!state.activeTeacherId && gurus[0]) state.activeTeacherId = gurus[0].id;
    render();
  }

  function initSSE() {
    try {
      const es = new EventSource("/api/v1/admin/stream");
      es.onmessage = () => { if (!state.isCbtRoute) loadBootstrap().catch(() => {}); };
    } catch (_) {}
  }

  // ===================== TAB 1: DASHBOARD & VIOLATION ANALYTICS =====================

  function renderDashboard() {
    const an = state.analytics || { total_alerts: 0, critical_count: 0, warn_count: 0, by_event_type: [], top_offenders: [], hardest_questions: [] };
    const enrolled = state.users.filter((u) => u.has_face_embedding).length;
    const locked = state.sessions.filter((s) => s.lock_status !== "ACTIVE").length;
    const gurus = state.users.filter((u) => u.role === "GURU").length;
    const maxEvt = an.by_event_type[0]?.count || 1;

    return `
      <div class="page-header">
        <div>
          <h2>Dashboard Proktor Live &amp; Analisis Kesalahan</h2>
          <div class="subtitle">Monitoring real-time (SSE) • Pantau jenis pelanggaran yang paling sering dilakukan siswa</div>
        </div>
        <div class="btn-row">
          <button class="btn btn-outline" onclick="app.refresh()">Refresh</button>
          <a class="btn btn-primary" href="/ujian/${esc(state.exams[0]?.id || "EX-2026-MTK-01")}">Buka /ujian (ExamBrowser PC)</a>
        </div>
      </div>

      <div class="kpi-grid">
        <div class="kpi"><div class="label">Total Sekolah / Guru</div><div class="value">${state.schools.length} <span style="font-size:14px;color:var(--primary)">(${gurus} guru)</span></div></div>
        <div class="kpi"><div class="label">User Terdaftar (Face OK)</div><div class="value">${state.users.length} <span style="font-size:14px;color:var(--success)">(${enrolled})</span></div></div>
        <div class="kpi"><div class="label">Sesi Aktif / Terkunci</div><div class="value">${state.sessions.length} <span style="font-size:14px;color:var(--danger)">(${locked})</span></div></div>
        <div class="kpi"><div class="label">Alert Anomali (Kritis)</div><div class="value">${an.total_alerts} <span style="font-size:14px;color:var(--danger)">(${an.critical_count})</span></div></div>
      </div>

      <div class="grid-2">
        <div class="card">
          <h3 style="margin:0 0 12px;font-size:16px">Kesalahan yang Sering Dilakukan Siswa</h3>
          ${an.by_event_type.length === 0 ? `<div style="color:var(--muted);font-size:13px">Belum ada data pelanggaran.</div>` :
            an.by_event_type.map((ev) => `
              <div class="bar-row">
                <div class="bar-meta">
                  <span><strong>${esc(ev.label_id)}</strong> <span class="mono" style="color:var(--muted)">(${esc(ev.event_type)})</span></span>
                  <span><strong>${ev.count}×</strong> • ${ev.percentage.toFixed(0)}% • ${ev.affected_students} siswa</span>
                </div>
                <div class="bar-track">
                  <div class="bar-fill" style="width:${Math.max(6, (ev.count / maxEvt) * 100)}%;background:${ev.severity === "CRITICAL" ? "var(--danger)" : "var(--warn)"}"></div>
                </div>
              </div>
            `).join("")}
        </div>

        <div class="card">
          <h3 style="margin:0 0 12px;font-size:16px">Siswa dengan Pelanggaran Terbanyak</h3>
          <div class="table-wrap">
            <table>
              <thead><tr><th>Siswa</th><th>Total</th><th>Pelanggaran Dominan</th><th>Status</th></tr></thead>
              <tbody>
                ${an.top_offenders.length === 0 ? `<tr><td colspan="4" style="color:var(--muted)">Belum ada data.</td></tr>` :
                  an.top_offenders.map((o) => `
                    <tr>
                      <td><strong>${esc(o.student_name)}</strong><div class="mono" style="color:var(--muted)">${esc(o.student_id)}</div></td>
                      <td><strong style="color:var(--danger)">${o.total_violations}×</strong></td>
                      <td class="mono" style="font-size:11px">${esc(o.dominant_event)}</td>
                      <td>${lockBadge(o.lock_status)}</td>
                    </tr>
                  `).join("")}
              </tbody>
            </table>
          </div>
        </div>
      </div>

      <div class="grid-2">
        <div class="card">
          <h3 style="margin:0 0 12px;font-size:16px">Soal Paling Sering Dijawab Salah</h3>
          <div class="table-wrap">
            <table>
              <thead><tr><th>Soal</th><th>Percobaan</th><th>Salah</th><th>Rasio Salah</th></tr></thead>
              <tbody>
                ${an.hardest_questions.length === 0 ? `<tr><td colspan="4" style="color:var(--muted)">Belum cukup jawaban masuk.</td></tr>` :
                  an.hardest_questions.map((hq) => `
                    <tr>
                      <td><strong class="mono">${esc(hq.question_id)}</strong> — ${esc(hq.prompt_preview)}</td>
                      <td>${hq.total_attempts}</td>
                      <td>${hq.wrong_count}</td>
                      <td><span class="badge ${hq.wrong_rate_pct >= 50 ? "badge-red" : "badge-warn"}">${hq.wrong_rate_pct.toFixed(0)}%</span></td>
                    </tr>
                  `).join("")}
              </tbody>
            </table>
          </div>
        </div>

        <div class="card">
          <h3 style="margin:0 0 12px;font-size:16px">Log Alert Real-Time (Terbaru)</h3>
          <div class="table-wrap">
            <table>
              <thead><tr><th>Waktu</th><th>NIS</th><th>Event</th><th>Level</th></tr></thead>
              <tbody>
                ${state.alerts.slice(0, 10).map((a) => `
                  <tr>
                    <td style="white-space:nowrap;font-size:12px">${fmtTime(a.timestamp_ms)}</td>
                    <td class="mono">${esc(a.student_id)}</td>
                    <td>${esc(a.event_type)}</td>
                    <td><span class="badge ${a.severity === "CRITICAL" ? "badge-red" : a.severity === "WARN" ? "badge-warn" : "badge-blue"}">${esc(a.severity)}</span></td>
                  </tr>
                `).join("")}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    `;
  }

  // ===================== TAB 2: PORTAL GURU (/guru) + WORD FULL EDITOR + LMS PULL =====================

  function renderGuru() {
    const gurus = state.users.filter((u) => u.role === "GURU");
    const activeGuru = gurus.find((g) => g.id === state.activeTeacherId) || gurus[0] || null;
    const d = state.qDraft;
    const myExams = state.exams.filter((e) => !activeGuru || e.created_by_user_id === activeGuru.id || !e.created_by_user_id);

    return `
      <div class="page-header">
        <div>
          <h2>Portal Guru — Editor Soal Word &amp; API Key LMS</h2>
          <div class="subtitle">Setiap guru memiliki API Key pribadi untuk memuat/mengelola soal &amp; menarik bank soal dari LMS mereka sendiri.</div>
        </div>
        <button class="btn btn-outline" onclick="app.newExamDraft()">Buat Paket Ujian Baru</button>
      </div>

      <div class="card">
        <div class="grid-2" style="align-items:center">
          <div>
            <label style="font-size:12px;font-weight:700">Akun Guru Aktif</label>
            <select style="margin-top:4px" onchange="app.selectTeacher(this.value)">
              ${gurus.length === 0 ? `<option>Belum ada user dengan role GURU</option>` :
                gurus.map((g) => `<option value="${esc(g.id)}" ${activeGuru?.id === g.id ? "selected" : ""}>${esc(g.full_name)} — ${esc(g.subject_specialty || "Umum")}</option>`).join("")}
            </select>
            ${activeGuru ? `
              <div style="margin-top:10px;display:flex;gap:10px;align-items:center;flex-wrap:wrap">
                ${activeGuru.face_image_b64 ? `<img src="${activeGuru.face_image_b64}" class="face-thumb-sm" />` : ""}
                <div>
                  <div style="font-size:12px;color:var(--muted)">API KEY PRIBADI GURU (<code>X-Teacher-Api-Key</code>)</div>
                  <div class="mono" style="font-weight:700">${esc(activeGuru.teacher_api_key)}</div>
                </div>
                <button class="btn btn-sm btn-outline" onclick="app.copy('${esc(activeGuru.teacher_api_key)}','Teacher API Key')">Salin</button>
                <button class="btn btn-sm btn-warn" onclick="app.rotateTeacherKey('${esc(activeGuru.id)}')">Rotate</button>
              </div>
            ` : ""}
          </div>

          <div style="background:var(--surface-alt);border:1px solid var(--border);border-radius:10px;padding:12px">
            <h4 style="margin:0 0 8px;font-size:14px">Tarik Bank Soal dari LMS Guru</h4>
            <form onsubmit="app.pullLmsQuestions(event)">
              <div class="field" style="margin-bottom:6px">
                <input name="lms_url" placeholder="https://lms.sekolah.sch.id/api/question-bank" value="${esc(activeGuru?.lms_question_bank_url || "")}" />
              </div>
              <div class="field" style="margin-bottom:8px">
                <input name="lms_api_key" placeholder="API Key LMS milik guru" value="${esc(activeGuru?.lms_api_key || "")}" />
              </div>
              <div class="btn-row">
                <button type="submit" class="btn btn-sm btn-primary">Tarik dari LMS</button>
                <button type="button" class="btn btn-sm btn-purple" onclick="app.pullLmsDemo()">Simulasi Impor LMS</button>
              </div>
            </form>
          </div>
        </div>
      </div>

      <!-- Exam Metadata & Schedule (Syncs to LMS Schedule API Key!) -->
      <div class="card">
        <h3 style="margin:0 0 10px;font-size:16px">1. Detail &amp; Jadwal Ujian (Otomatis Tampil ke LMS via API Key Admin)</h3>
        <div class="form-grid">
          <div class="field">
            <label>Sekolah / Tenant</label>
            <select onchange="app.setExamField('school_id', this.value)">
              ${state.schools.map((s) => `<option value="${esc(s.id)}" ${state.examDraft.school_id === s.id ? "selected" : ""}>${esc(s.name)}</option>`).join("")}
            </select>
          </div>
          <div class="field"><label>Judul Ujian *</label><input placeholder="PAS Matematika Kelas XI" value="${esc(state.examDraft.title)}" oninput="app.setExamField('title', this.value)" /></div>
          <div class="field"><label>Mata Pelajaran</label><input placeholder="Matematika / Seni Musik" value="${esc(state.examDraft.subject)}" oninput="app.setExamField('subject', this.value)" /></div>
          <div class="field"><label>Durasi (menit)</label><input type="number" min="5" value="${esc(state.examDraft.duration_minutes)}" oninput="app.setExamField('duration_minutes', Number(this.value))" /></div>
          <div class="field"><label>Kelas Target</label><input placeholder="XI IPA 1, XI IPA 2" value="${esc(state.examDraft.target_classes)}" oninput="app.setExamField('target_classes', this.value)" /></div>
          <div class="field"><label>Ruang / Mode</label><input placeholder="Lab 1 / BYOD" value="${esc(state.examDraft.room_name)}" oninput="app.setExamField('room_name', this.value)" /></div>
          <div class="field"><label>Mulai (ISO)</label><input value="${esc(state.examDraft.scheduled_start_iso)}" oninput="app.setExamField('scheduled_start_iso', this.value)" /></div>
          <div class="field"><label>Selesai (ISO)</label><input value="${esc(state.examDraft.scheduled_end_iso)}" oninput="app.setExamField('scheduled_end_iso', this.value)" /></div>
        </div>
        <div class="btn-row" style="margin-top:10px">
          <button class="btn btn-outline btn-sm" onclick="app.aiGenerateIntoDraft()">+ Generate Soal AI (Gemini)</button>
          <button class="btn btn-success" onclick="app.saveExamFromDraft()">Simpan Paket Ujian (${state.examQuestions.length} Soal)</button>
        </div>
      </div>

      <!-- Word Full System 1-by-1 Question Editor -->
      <div class="card">
        <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px;margin-bottom:10px">
          <h3 style="margin:0;font-size:16px">2. Editor Soal Manual 1 per 1 (Word Full System + Gambar + Rumus)</h3>
          <span class="badge badge-blue">${state.editingQIndex >= 0 ? `Mengedit Soal #${state.editingQIndex + 1}` : `Tambah Soal Baru (#${state.examQuestions.length + 1})`}</span>
        </div>

        <div class="form-grid" style="margin-bottom:10px">
          <div class="field">
            <label>Tipe Soal</label>
            <select onchange="app.setQDraft('question_type', this.value, true)">
              <option value="multiple_choice" ${d.question_type === "multiple_choice" ? "selected" : ""}>Pilihan Ganda (A-D + Gambar &amp; Rumus)</option>
              <option value="short_answer" ${d.question_type === "short_answer" ? "selected" : ""}>Jawaban Singkat</option>
              <option value="essay" ${d.question_type === "essay" ? "selected" : ""}>Essay / Uraian (AI Gemini + Foto OCR)</option>
            </select>
          </div>
          <div class="field"><label>Bobot Skor Maksimum</label><input type="number" min="1" value="${d.max_score}" oninput="app.setQDraft('max_score', Number(this.value))" /></div>
        </div>

        <div class="word-toolbar">
          <button type="button" class="tb-btn" onclick="app.execWord('bold')"><strong>B</strong></button>
          <button type="button" class="tb-btn" onclick="app.execWord('italic')"><em>I</em></button>
          <button type="button" class="tb-btn" onclick="app.execWord('underline')"><u>U</u></button>
          <button type="button" class="tb-btn" onclick="app.execWord('superscript')">x²</button>
          <button type="button" class="tb-btn" onclick="app.execWord('subscript')">x₂</button>
          <button type="button" class="tb-btn" onclick="app.execWord('insertUnorderedList')">• List</button>
          <button type="button" class="tb-btn" onclick="app.execWord('insertOrderedList')">1. List</button>
          <button type="button" class="tb-btn" onclick="app.insertTable()">Tabel</button>
          <label class="tb-btn" style="cursor:pointer">
            Sisipkan Gambar Inline
            <input type="file" accept="image/*" hidden onchange="app.insertInlineWordImage(event)" />
          </label>
          <label class="tb-btn" style="cursor:pointer;background:var(--primary-soft)">
            Gambar Utama Soal
            <input type="file" accept="image/*" hidden onchange="app.onQuestionImageFile(event)" />
          </label>
        </div>
        <div id="wordEditor" class="word-surface" contenteditable="true" oninput="app.syncWordHtml()">${d.prompt_html || esc(d.prompt)}</div>

        <div class="symbol-bar">
          <span style="font-size:11px;color:var(--muted);align-self:center;margin-right:4px">Simbol:</span>
          ${SYMBOLS.map((sym) => `<button type="button" class="sym-btn" onclick="app.insertSymbol('${sym}')">${sym}</button>`).join("")}
        </div>

        ${d.image_b64 ? `<div style="margin-top:8px"><img src="${d.image_b64}" class="q-img" /><button type="button" class="btn btn-sm btn-outline" onclick="app.setQDraft('image_b64','',true)">Hapus Gambar Soal</button></div>` : ""}

        <div class="form-grid" style="margin-top:10px">
          <div class="field full">
            <label>Rumus Matematika / LaTeX (contoh: <code>\\frac{x^2-4}{x-2}</code> atau <code>\\int_0^2 3x^2 dx</code>)</label>
            <input placeholder="\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}" value="${esc(d.math_latex)}" oninput="app.setQDraft('math_latex', this.value, false); app.updateMathPreview(this.value)" />
            <div id="mathPreview" class="math-box ${d.math_latex ? "" : "hidden"}">${renderLatex(d.math_latex)}</div>
          </div>
        </div>

        ${d.question_type === "multiple_choice" ? `
          <div style="margin-top:12px">
            <label style="font-size:12px;font-weight:700">Pilihan Jawaban (A–D, masing-masing bisa memuat teks, rumus LaTeX, dan gambar!)</label>
            ${d.options.map((opt, idx) => `
              <div class="card" style="padding:10px;margin:6px 0;background:var(--surface-alt)">
                <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center">
                  <label style="display:flex;align-items:center;gap:4px;font-weight:700">
                    <input type="radio" name="correctOpt" style="width:auto;min-height:auto" ${d.correct_answer === opt.key ? "checked" : ""} onchange="app.setQDraft('correct_answer','${opt.key}')" />
                    ${opt.key}
                  </label>
                  <input style="flex:2;min-width:160px" placeholder="Teks opsi ${opt.key}" value="${esc(opt.label)}" oninput="app.setOpt(${idx}, 'label', this.value)" />
                  <input style="flex:1;min-width:120px" placeholder="LaTeX (opsional)" value="${esc(opt.math_latex)}" oninput="app.setOpt(${idx}, 'math_latex', this.value)" />
                  <label class="btn btn-sm btn-outline" style="cursor:pointer">
                    Foto
                    <input type="file" accept="image/*" hidden onchange="app.onOptImage(event, ${idx})" />
                  </label>
                  ${opt.image_b64 ? `<img src="${opt.image_b64}" class="face-thumb-sm" />` : ""}
                </div>
              </div>
            `).join("")}
          </div>
        ` : `
          <div class="form-grid" style="margin-top:12px">
            <div class="field full">
              <label>Kunci Jawaban / Jawaban Seharusnya (acuan AI Gemini)</label>
              <textarea placeholder="Tuliskan jawaban yang benar / pembahasan pokok..." oninput="app.setQDraft('correct_answer', this.value)">${esc(d.correct_answer || "")}</textarea>
            </div>
            <div class="field">
              <label>Kata Kunci Pokok Soal (pisahkan koma)</label>
              <input placeholder="beda konstan, penjumlahan, rasio konstan" value="${esc(d.rubric_keywords_text)}" oninput="app.setQDraft('rubric_keywords_text', this.value)" />
            </div>
            <div class="field" style="justify-content:center">
              <label style="display:flex;align-items:center;gap:8px;cursor:pointer">
                <input type="checkbox" style="width:auto;min-height:auto" ${d.allow_photo_answer ? "checked" : ""} onchange="app.setQDraft('allow_photo_answer', this.checked)" />
                Izinkan siswa upload foto jawaban (OCR Matematika/Musik/Simbol)
              </label>
            </div>
          </div>
        `}

        <div class="btn-row" style="margin-top:12px">
          <button type="button" class="btn btn-primary" onclick="app.commitQDraft()">${state.editingQIndex >= 0 ? "Perbarui Soal Ini" : "+ Tambahkan ke Daftar Soal"}</button>
          ${state.editingQIndex >= 0 ? `<button type="button" class="btn btn-outline" onclick="app.resetQDraft()">Batal</button>` : ""}
        </div>
      </div>

      <!-- Current Questions in Draft Exam -->
      <div class="card">
        <h3 style="margin:0 0 10px;font-size:16px">3. Daftar Soal dalam Paket (${state.examQuestions.length})</h3>
        ${state.examQuestions.length === 0 ? `<div style="color:var(--muted);font-size:13px">Belum ada soal. Tambahkan manual di atas, tarik dari LMS, atau klik "Edit Paket" di daftar ujian bawah.</div>` :
          state.examQuestions.map((q, i) => `
            <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;padding:10px;border-bottom:1px solid var(--border);flex-wrap:wrap">
              <div style="flex:1;min-width:220px">
                <strong>#${i + 1}</strong> ${typeBadge(q.question_type)} ${q.image_b64 ? `<span class="badge badge-slate">Gambar</span>` : ""} ${q.math_latex ? `<span class="badge badge-purple">LaTeX</span>` : ""} ${q.allow_photo_answer ? `<span class="badge badge-green">OCR Foto</span>` : ""}
                <div style="margin-top:4px;font-size:13px">${esc(q.prompt.slice(0, 120))}</div>
              </div>
              <div class="btn-row">
                <button class="btn btn-sm btn-outline" onclick="app.editDraftQ(${i})">Edit</button>
                <button class="btn btn-sm btn-danger" onclick="app.removeDraftQ(${i})">Hapus</button>
              </div>
            </div>
          `).join("")}
      </div>

      <div class="card">
        <h3 style="margin:0 0 10px;font-size:16px">Paket Ujian Tersimpan (${myExams.length})</h3>
        ${myExams.map((ex) => `
          <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:10px;padding:10px;border-bottom:1px solid var(--border)">
            <div>
              <strong>${esc(ex.title)}</strong>
              <div class="mono" style="color:var(--muted)">${esc(ex.id)} • ${esc(ex.subject)} • ${ex.questions.length} soal • Kelas: ${esc(ex.target_classes || "-")} • Guru: ${esc(ex.teacher_name || "-")}</div>
            </div>
            <div class="btn-row">
              <button class="btn btn-sm btn-outline" onclick="app.loadExamIntoEditor('${esc(ex.id)}')">Edit Paket</button>
              <a class="btn btn-sm btn-primary" href="/ujian/${esc(ex.id)}">/ujian</a>
              <a class="btn btn-sm btn-outline" href="/exam/${esc(ex.id)}">/exam</a>
              <button class="btn btn-sm btn-danger" onclick="app.deleteExam('${esc(ex.id)}')">Hapus</button>
            </div>
          </div>
        `).join("")}
      </div>
    `;
  }

  // ===================== TAB 3: ESSAY AI GRADING (GEMINI) =====================

  function renderEssayGrading() {
    return `
      <div class="page-header">
        <div>
          <h2>Koreksi Cepat Essay &amp; Isian (AI Gemini)</h2>
          <div class="subtitle">Metode kemungkinan jawaban tepat → pokok soal → jawaban seharusnya → kedekatan hasil • Engine: ${state.geminiEnabled ? `<span class="badge badge-green">GEMINI 2.5 FLASH AKTIF</span>` : `<span class="badge badge-warn">FALLBACK LOKAL (Set GEMINI_API_KEY)</span>`}</div>
        </div>
        <button class="btn btn-outline" onclick="app.refresh()">Refresh</button>
      </div>

      ${state.essayAnswers.length === 0 ? `<div class="card" style="color:var(--muted)">Belum ada jawaban essay/isian dari siswa.</div>` :
        state.essayAnswers.map((ea) => {
          const g = ea.ai_grade;
          const pct = g ? Math.round(g.probability_correct * 100) : 0;
          return `
            <div class="card">
              <div style="display:flex;justify-content:space-between;flex-wrap:wrap;gap:8px;margin-bottom:8px">
                <div>
                  ${typeBadge(ea.question_type)} <strong>${esc(ea.student_name)}</strong> <span class="mono">(${esc(ea.student_id)})</span>
                  <div class="mono" style="color:var(--muted)">${esc(ea.exam_id)} • ${esc(ea.question_id)} • Skor Maks: ${ea.max_score}</div>
                </div>
                <button class="btn btn-sm btn-purple" onclick="app.gradeEssay('${esc(ea.exam_id)}','${esc(ea.student_id)}','${esc(ea.question_id)}')">Koreksi Cepat AI</button>
              </div>

              <div style="font-weight:600;margin-bottom:6px">${esc(ea.question_prompt)}</div>
              <div class="grid-2">
                <div style="background:var(--surface-alt);padding:10px;border-radius:8px;border:1px solid var(--border)">
                  <div style="font-size:11px;font-weight:700;color:var(--muted)">JAWABAN SISWA</div>
                  <div style="margin-top:4px;font-size:13.5px">${esc(ea.answer_value || "(kosong)")}</div>
                  ${ea.ocr_text ? `<div class="math-box" style="font-size:12px;margin-top:6px"><strong>OCR Foto:</strong> ${esc(ea.ocr_text)}</div>` : ""}
                  ${ea.answer_image_b64 ? `<img src="${ea.answer_image_b64}" class="q-img" />` : ""}
                </div>
                <div style="background:#eff6ff;padding:10px;border-radius:8px;border:1px solid #bfdbfe">
                  <div style="font-size:11px;font-weight:700;color:var(--primary-dark)">JAWABAN SEHARUSNYA &amp; POKOK SOAL</div>
                  <div style="margin-top:4px;font-size:13.5px">${esc(ea.expected_answer || "-")}</div>
                  ${ea.rubric_keywords?.length ? `<div style="margin-top:6px">${ea.rubric_keywords.map((k) => `<span class="badge badge-blue" style="margin:2px">${esc(k)}</span>`).join("")}</div>` : ""}
                </div>
              </div>

              ${g ? `
                <div style="margin-top:12px;padding:12px;border-radius:10px;background:var(--surface-alt);border:1px solid var(--border)">
                  <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:6px">
                    <div>${verdictBadge(g.verdict)} <strong>Kemungkinan Tepat: ${pct}%</strong> • Skor: <strong>${g.score_0_to_100.toFixed(0)}/100</strong> (${g.weighted_score.toFixed(1)}/${g.max_score})</div>
                    <span class="badge badge-slate">${esc(g.engine)}</span>
                  </div>
                  <div class="prob-bar"><div class="prob-fill" style="width:${pct}%;background:${pct >= 85 ? "var(--success)" : pct >= 65 ? "var(--primary)" : pct >= 35 ? "var(--warn)" : "var(--danger)"}"></div></div>
                  <div style="font-size:13px;margin-bottom:6px">${esc(g.feedback_id)}</div>
                  <div class="grid-2" style="font-size:12px">
                    <div><strong style="color:var(--success)">Pokok Cocok:</strong> ${g.core_points_matched?.length ? g.core_points_matched.map(esc).join(", ") : "-"}</div>
                    <div><strong style="color:var(--danger)">Pokok Kurang:</strong> ${g.core_points_missing?.length ? g.core_points_missing.map(esc).join(", ") : "-"}</div>
                  </div>
                </div>
              ` : ""}
            </div>
          `;
        }).join("")}
    `;
  }

  // ===================== TAB 4: DATA USER & FACE IMAGE =====================

  function renderUsers() {
    const q = state.userFilterText.toLowerCase();
    const filtered = state.users.filter((u) => {
      if (state.userFilterSchool && u.school_id !== state.userFilterSchool) return false;
      if (state.userFilterRole && u.role !== state.userFilterRole) return false;
      if (state.userFilterFace === "YES" && !u.has_face_embedding) return false;
      if (state.userFilterFace === "NO" && u.has_face_embedding) return false;
      if (q && !(u.full_name + u.user_code + u.email + u.class_name + u.subject_specialty).toLowerCase().includes(q)) return false;
      return true;
    });
    const eu = state.editingUser;
    const previewImg = state.formFaceDataUri || eu?.face_image_b64 || "";

    return `
      <div class="page-header">
        <div>
          <h2>Data User &amp; Face Image Master</h2>
          <div class="subtitle">Mendukung role SISWA, GURU (dengan API Key pribadi &amp; LMS), PENGAWAS, dan ADMIN + Upload/Webcam Wajah.</div>
        </div>
        <button class="btn btn-outline" onclick="app.exportUsersCsv()">Export CSV</button>
      </div>

      <div class="card">
        <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:10px">
          <h3 style="margin:0;font-size:16px">${eu ? `Edit User: ${esc(eu.full_name)}` : "Tambah User Baru + Foto Wajah"}</h3>
          ${eu ? `<button class="btn btn-sm btn-outline" onclick="app.cancelEditUser()">Batal</button>` : ""}
        </div>
        <form onsubmit="app.saveUser(event)" class="form-grid">
          <div class="field"><label>Sekolah *</label><select name="school_id">${state.schools.map((s) => `<option value="${esc(s.id)}" ${(eu?.school_id || state.schools[0]?.id) === s.id ? "selected" : ""}>${esc(s.name)}</option>`).join("")}</select></div>
          <div class="field"><label>NIS / NIP *</label><input name="user_code" required value="${esc(eu?.user_code || "")}" placeholder="202600125" /></div>
          <div class="field"><label>Nama Lengkap *</label><input name="full_name" required value="${esc(eu?.full_name || "")}" placeholder="Nama Lengkap" /></div>
          <div class="field"><label>Role *</label><select name="role">${["SISWA", "GURU", "PENGAWAS", "ADMIN"].map((r) => `<option value="${r}" ${(eu?.role || "SISWA") === r ? "selected" : ""}>${r}</option>`).join("")}</select></div>
          <div class="field"><label>Kelas / Ruang</label><input name="class_name" value="${esc(eu?.class_name || "")}" placeholder="XI IPA 1" /></div>
          <div class="field"><label>Mapel Spesialis (Khusus GURU)</label><input name="subject_specialty" value="${esc(eu?.subject_specialty || "")}" placeholder="Matematika / Seni Musik" /></div>
          <div class="field"><label>Email</label><input name="email" type="email" value="${esc(eu?.email || "")}" /></div>
          <div class="field"><label>No. HP</label><input name="phone" value="${esc(eu?.phone || "")}" /></div>
          <div class="field"><label>URL Bank Soal LMS Guru (opsional)</label><input name="lms_question_bank_url" value="${esc(eu?.lms_question_bank_url || "")}" placeholder="https://lms.sekolah.sch.id/api/bank-soal" /></div>
          <div class="field"><label>API Key LMS Guru (opsional)</label><input name="lms_api_key" value="${esc(eu?.lms_api_key || "")}" placeholder="lms_guru_xxxx" /></div>
          <div class="field"><label>Status</label><select name="status"><option value="ACTIVE" ${(eu?.status || "ACTIVE") === "ACTIVE" ? "selected" : ""}>ACTIVE</option><option value="SUSPENDED" ${eu?.status === "SUSPENDED" ? "selected" : ""}>SUSPENDED</option></select></div>

          <div class="field full">
            <label>Foto Wajah Master (Upload JPG/PNG/WebP atau Webcam)</label>
            <div class="face-box">
              <div class="face-preview-wrap">
                ${previewImg ? `<img src="${previewImg}" class="face-thumb" />` : `<div class="face-thumb" style="display:flex;align-items:center;justify-content:center;font-size:11px;color:var(--muted)">Kosong</div>`}
                <div class="btn-row">
                  <label class="btn btn-outline btn-sm" style="cursor:pointer">Upload JPG/PNG<input type="file" accept="image/*" hidden onchange="app.onFaceFileChange(event)" /></label>
                  ${state.webcamTarget === "form"
                    ? `<button type="button" class="btn btn-primary btn-sm" onclick="app.captureWebcam('form')">Ambil Foto</button><button type="button" class="btn btn-outline btn-sm" onclick="app.stopCamRender()">Tutup</button>`
                    : `<button type="button" class="btn btn-primary btn-sm" onclick="app.startWebcam('form')">Buka Webcam</button>`}
                </div>
              </div>
              ${state.webcamTarget === "form" ? `<video id="formWebcam" class="webcam-video" autoplay playsinline muted></video>` : ""}
            </div>
          </div>
          <div class="field full"><button class="btn btn-primary" type="submit">${eu ? "Simpan Perubahan User" : "Tambah User &amp; Daftarkan Wajah"}</button></div>
        </form>
      </div>

      <div class="card">
        <div class="form-grid" style="grid-template-columns:2fr 1fr 1fr 1fr;margin-bottom:12px">
          <input placeholder="Cari nama, NIS/NIP, mapel..." value="${esc(state.userFilterText)}" oninput="app.setUserFilter('userFilterText', this.value)" />
          <select onchange="app.setUserFilter('userFilterSchool', this.value)"><option value="">Semua Sekolah</option>${state.schools.map((s) => `<option value="${esc(s.id)}" ${state.userFilterSchool === s.id ? "selected" : ""}>${esc(s.name)}</option>`).join("")}</select>
          <select onchange="app.setUserFilter('userFilterRole', this.value)"><option value="">Semua Role</option>${["SISWA","GURU","PENGAWAS","ADMIN"].map((r) => `<option value="${r}" ${state.userFilterRole === r ? "selected" : ""}>${r}</option>`).join("")}</select>
          <select onchange="app.setUserFilter('userFilterFace', this.value)"><option value="">Semua Face</option><option value="YES">Face OK</option><option value="NO">Kosong</option></select>
        </div>
        <div class="table-wrap">
          <table>
            <thead><tr><th>Foto</th><th>NIS/NIP &amp; Nama</th><th>Role &amp; Kelas/Mapel</th><th>Teacher API Key</th><th>Face</th><th>Aksi</th></tr></thead>
            <tbody>
              ${filtered.map((u) => `
                <tr>
                  <td>${u.face_image_b64 ? `<img src="${u.face_image_b64}" class="face-thumb-sm" />` : "-"}</td>
                  <td><strong>${esc(u.full_name)}</strong><div class="mono" style="color:var(--muted)">${esc(u.user_code)}</div></td>
                  <td><span class="badge ${u.role === "GURU" ? "badge-purple" : "badge-blue"}">${esc(u.role)}</span><div style="font-size:12px;color:var(--muted)">${esc(u.subject_specialty || u.class_name || "-")}</div></td>
                  <td class="mono" style="font-size:11px">${u.teacher_api_key ? `${esc(u.teacher_api_key)} <button class="btn btn-sm btn-outline" onclick="app.copy('${esc(u.teacher_api_key)}','Teacher Key')">Copy</button>` : "-"}</td>
                  <td>${u.has_face_embedding ? `<span class="badge badge-green">${u.embedding_dim}-dim</span>` : `<span class="badge badge-warn">Kosong</span>`}</td>
                  <td>
                    <div class="btn-row">
                      <button class="btn btn-sm btn-outline" onclick="app.editUser('${esc(u.id)}')">Edit</button>
                      ${u.has_face_embedding ? `<button class="btn btn-sm btn-primary" onclick="app.openFaceTest('${esc(u.id)}')">Uji Wajah</button>` : ""}
                      <button class="btn btn-sm btn-danger" onclick="app.deleteUser('${esc(u.id)}')">Hapus</button>
                    </div>
                  </td>
                </tr>
              `).join("")}
            </tbody>
          </table>
        </div>
      </div>

      ${state.faceTestUser ? `
        <div class="modal-backdrop" onclick="if(event.target===this)app.closeFaceTest()">
          <div class="modal">
            <h3 style="margin:0 0 6px">Uji Verifikasi Wajah (Rust Cosine Similarity)</h3>
            <p style="margin:0 0 12px;color:var(--muted);font-size:13px">${esc(state.faceTestUser.full_name)}</p>
            <div class="face-preview-wrap" style="margin-bottom:10px">
              <img src="${state.faceTestUser.face_image_b64}" class="face-thumb" />
              <div class="btn-row">
                <label class="btn btn-outline btn-sm" style="cursor:pointer">Upload Foto<input type="file" accept="image/*" hidden onchange="app.onFaceTestFile(event)" /></label>
                ${state.webcamTarget === "test" ? `<button class="btn btn-primary btn-sm" onclick="app.captureWebcam('test')">Cek Snapshot</button>` : `<button class="btn btn-primary btn-sm" onclick="app.startWebcam('test')">Webcam</button>`}
                <button class="btn btn-success btn-sm" onclick="app.runFaceTestSame()">Tes Master (100%)</button>
              </div>
            </div>
            ${state.webcamTarget === "test" ? `<video id="testWebcam" class="webcam-video" autoplay playsinline muted></video>` : ""}
            ${state.faceTestResult ? `<div class="card" style="background:${state.faceTestResult.matched ? "var(--success-soft)" : "var(--danger-soft)"};margin:10px 0"><strong>${esc(state.faceTestResult.message)}</strong></div>` : ""}
            <div style="text-align:right"><button class="btn btn-outline" onclick="app.closeFaceTest()">Tutup</button></div>
          </div>
        </div>
      ` : ""}
    `;
  }

  // ===================== TAB 5: SEKOLAH, API KEY, GEMINI & LMS SCHEDULE BRIDGE =====================

  function renderSchools() {
    const origin = location.origin;
    return `
      <div class="page-header">
        <div>
          <h2>Sekolah, API Key, Gemini AI &amp; Integrasi Jadwal LMS</h2>
          <div class="subtitle">Server Base URL untuk APK &amp; ExamBrowser: <code class="mono">${esc(origin)}</code></div>
        </div>
        <button class="btn btn-outline" onclick="app.copy('${esc(origin)}','Server URL')">Salin Server URL</button>
      </div>

      <div class="card">
        <h3 style="margin:0 0 8px;font-size:16px">Konfigurasi Gemini API Key (Koreksi Essay AI + OCR Matematika/Musik/Simbol + Generate Soal)</h3>
        <form onsubmit="app.saveGeminiKey(event)" style="display:flex;gap:8px;flex-wrap:wrap;align-items:center">
          <input name="api_key" type="password" style="flex:1;min-width:240px" placeholder="AIzaSy... (disimpan di SQLite server)" />
          <button class="btn btn-purple" type="submit">Simpan Gemini Key</button>
          <span class="badge ${state.geminiEnabled ? "badge-green" : "badge-warn"}">${state.geminiEnabled ? "AKTIF" : "BELUM DISET (Fallback Lokal)"}</span>
        </form>
      </div>

      <div class="card">
        <h3 style="margin:0 0 10px;font-size:16px">Tambah Sekolah / Tenant Baru</h3>
        <form onsubmit="app.createSchool(event)" class="form-grid">
          <div class="field"><label>Nama Sekolah *</label><input name="name" required placeholder="SMA Harapan Bangsa" /></div>
          <div class="field"><label>Domain Ujian *</label><input name="domain" required placeholder="ujian.harapan.sch.id" /></div>
          <div class="field"><label>Mode local_face_key</label><select name="local_face_key_mode"><option value="SERVER_MASTER">SERVER_MASTER</option><option value="DEVICE_FALLBACK">DEVICE_FALLBACK</option></select></div>
          <div class="field"><label>Strict Face Match</label><select name="strict_face_match"><option value="false">Fleksibel</option><option value="true">Ketat (≥0.72)</option></select></div>
          <div class="field full"><button class="btn btn-primary" type="submit">Buat Sekolah &amp; Generate API Keys</button></div>
        </form>
      </div>

      ${state.schools.map((s) => `
        <div class="card">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;gap:10px;margin-bottom:10px">
            <div><h3 style="margin:0">${esc(s.name)}</h3><div class="mono" style="color:var(--muted)">ID: ${esc(s.id)} • Domain: ${esc(s.domain)}</div></div>
            <div class="btn-row">
              <button class="btn btn-sm btn-warn" onclick="app.rotateKey('${esc(s.id)}')">Rotate Semua Key</button>
              <button class="btn btn-sm btn-primary" onclick="app.simulateApk('${esc(s.api_key)}')">Simulasi APK (Chunk 5)</button>
              <button class="btn btn-sm btn-purple" onclick="app.previewLmsSchedules('${esc(s.lms_schedule_api_key)}')">Preview Jadwal LMS</button>
            </div>
          </div>
          <div class="grid-3">
            <div style="background:var(--surface-alt);padding:10px;border-radius:8px">
              <div style="font-size:11px;font-weight:700;color:var(--muted)">API KEY APK (API Key Mode)</div>
              <div class="mono" style="margin-top:4px">${esc(s.api_key)}</div>
              <button class="btn btn-sm btn-outline" style="margin-top:6px" onclick="app.copy('${esc(s.api_key)}','APK API Key')">Salin</button>
            </div>
            <div style="background:var(--surface-alt);padding:10px;border-radius:8px">
              <div style="font-size:11px;font-weight:700;color:var(--muted)">API KEY BALIK LMS (GET /api/v1/lms/schedules)</div>
              <div class="mono" style="margin-top:4px">${esc(s.lms_schedule_api_key)}</div>
              <button class="btn btn-sm btn-outline" style="margin-top:6px" onclick="app.copy('${esc(s.lms_schedule_api_key)}','LMS Schedule Key')">Salin</button>
            </div>
            <div style="background:var(--surface-alt);padding:10px;border-radius:8px">
              <div style="font-size:11px;font-weight:700;color:var(--muted)">TOKEN PENGAWAS (Offline Fallback)</div>
              <div class="mono" style="margin-top:4px">${esc(s.supervisor_token)}</div>
              <div class="mono" style="font-size:10px;color:var(--muted)">SHA-256: ${esc(s.supervisor_token_hash.slice(0, 24))}...</div>
            </div>
          </div>

          <form onsubmit="app.saveSchoolLms(event, '${esc(s.id)}')" class="form-grid" style="margin-top:12px;padding-top:12px;border-top:1px solid var(--border)">
            <div class="field"><label>Outbound LMS Webhook URL (Push Jadwal Ujian)</label><input name="lms_webhook_url" value="${esc(s.lms_webhook_url)}" placeholder="https://lms.sekolah.sch.id/api/cbt/schedules-webhook" /></div>
            <div class="field"><label>Outbound LMS Webhook API Key</label><input name="lms_webhook_api_key" value="${esc(s.lms_webhook_api_key)}" placeholder="lms_secret_key" /></div>
            <div class="field full btn-row">
              <button type="submit" class="btn btn-sm btn-outline">Simpan Konfigurasi Webhook LMS</button>
              <button type="button" class="btn btn-sm btn-success" onclick="app.pushSchedules('${esc(s.id)}')">Push Jadwal ke LMS</button>
            </div>
          </form>
        </div>
      `).join("")}

      ${state.simResult ? `<div class="card" style="background:#0f172a;color:#e2e8f0"><h4 style="margin:0 0 6px">Hasil Simulator APK (5-Question Chunk AES-256-GCM)</h4><pre class="mono" style="white-space:pre-wrap;margin:0">${esc(state.simResult)}</pre></div>` : ""}
      ${state.lmsPreview ? `<div class="card" style="background:#0f172a;color:#e2e8f0"><h4 style="margin:0 0 6px">Respons API Jadwal untuk LMS Server (GET /api/v1/lms/schedules)</h4><pre class="mono" style="white-space:pre-wrap;margin:0">${esc(state.lmsPreview)}</pre></div>` : ""}
    `;
  }

  // ===================== /ujian (EXAMBROWSER PC) & /exam/:id (5-PER-CHUNK CBT) =====================

  async function ensureChunkForQuestion(num) {
    const manifest = state.cbtManifest;
    if (!manifest) return;
    const chunkIdx = Math.floor((num - 1) / manifest.chunk_size);
    if (state.cbtChunks[chunkIdx]) return;
    const start = chunkIdx * manifest.chunk_size + 1;
    state.cbtLoadingChunk = true;
    render();
    try {
      const res = await api(`/api/v1/cbt/public/${manifest.exam_id}/chunk?start=${start}&limit=${manifest.chunk_size}`);
      state.cbtChunks[res.chunk_index] = res.questions || [];
      showToast(`Mengunduh paket soal ${res.start}–${res.end} (5 soal/paket)`);
    } catch (e) {
      showToast("Gagal memuat paket soal: " + e.message);
    } finally {
      state.cbtLoadingChunk = false;
      render();
    }
  }

  function findLoadedQuestion(num) {
    const chunkSize = state.cbtManifest?.chunk_size || 5;
    const chunkIdx = Math.floor((num - 1) / chunkSize);
    const arr = state.cbtChunks[chunkIdx] || [];
    return arr.find((q) => q.number === num) || null;
  }

  async function reportPcViolation(eventType, detail) {
    if (!state.cbtStarted || state.cbtResult || state.pcLocked) return;
    state.pcViolations += 1;
    state.pcLocked = true;
    state.pcLockReason = `${detail} (Pelanggaran ke-${state.pcViolations}/3)`;
    render();
    if (state.pcSessionToken) {
      api("/api/v1/proctor/alerts/sync", {
        method: "POST",
        headers: { Authorization: `Bearer ${state.pcSessionToken}` },
        body: JSON.stringify({
          student_id: state.cbtStudentId,
          alerts: [{
            local_id: Date.now(),
            timestamp_ms: Date.now(),
            event_type: eventType,
            severity: "CRITICAL",
            payload: { message: detail, violation_count: state.pcViolations, lock_status: state.pcViolations >= 3 ? "PERMANENT_LOCK" : "LOCKED_CHEAT" },
          }],
        }),
      }).catch(() => {});
    }
  }

  function bindExamBrowserGuards() {
    if (!state.isExamBrowser) return;
    document.addEventListener("contextmenu", (e) => { if (state.cbtStarted) { e.preventDefault(); } });
    document.addEventListener("copy", (e) => { if (state.cbtStarted) { e.preventDefault(); reportPcViolation("COPY_PASTE_ATTEMPT", "Mencoba menyalin teks soal"); } });
    document.addEventListener("keydown", (e) => {
      if (!state.cbtStarted) return;
      if (e.key === "F12" || (e.ctrlKey && e.shiftKey && ["I", "J", "C"].includes(e.key.toUpperCase())) || (e.ctrlKey && e.key.toUpperCase() === "U")) {
        e.preventDefault();
        reportPcViolation("DEVTOOLS_ATTEMPT", "Mencoba membuka DevTools/Inspect Element");
      }
    });
    document.addEventListener("visibilitychange", () => {
      if (document.hidden && state.cbtStarted && !state.cbtResult) {
        reportPcViolation("WINDOW_FOCUS_LOST", "Berpindah tab atau meminimalkan ExamBrowser PC");
      }
    });
    window.addEventListener("blur", () => {
      if (state.cbtStarted && !state.cbtResult && !state.webcamStream) {
        reportPcViolation("APP_BACKGROUNDED", "Fokus jendela ExamBrowser hilang");
      }
    });
  }

  async function handleEssayPhotoDataUri(dataUri) {
    const q = findLoadedQuestion(state.cbtCurrentNum);
    if (!q) return;
    const prev = state.cbtAnswers[q.id] || { value: "", image_b64: "", ocr_text: "" };
    state.cbtAnswers[q.id] = { ...prev, image_b64: dataUri };
    state.cbtOcrInfo = { loading: true };
    render();
    try {
      const ocr = await api("/api/v1/cbt/ocr", {
        method: "POST",
        body: JSON.stringify({
          image_b64: dataUri,
          subject_hint: state.cbtManifest?.subject || "Matematika/Sains/Musik",
          question_prompt: q.prompt,
        }),
      });
      state.cbtOcrInfo = ocr;
      const mergedText = [ocr.ocr_text, ocr.music_notation ? `[Notasi Musik]: ${ocr.music_notation}` : "", ocr.latex_formulas?.length ? `[LaTeX]: ${ocr.latex_formulas.join(" ; ")}` : ""]
        .filter(Boolean)
        .join("\n");
      state.cbtAnswers[q.id].ocr_text = mergedText;
      if (mergedText && !state.cbtAnswers[q.id].value.includes(mergedText)) {
        state.cbtAnswers[q.id].value = (state.cbtAnswers[q.id].value ? state.cbtAnswers[q.id].value + "\n" : "") + mergedText;
      }
      showToast(ocr.engine === "OFFLINE_IMAGE_ATTACHED" ? "Foto tersimpan (set Gemini Key untuk OCR otomatis)" : "OCR selesai!");
    } catch (e) {
      state.cbtOcrInfo = { note: "Error OCR: " + e.message };
    }
    render();
  }

  function renderStudentCbt() {
    const m = state.cbtManifest;
    if (!m) return `<div class="cbt-shell"><div class="card">Memuat paket ujian...</div></div>`;
    const osName = detectPCOS();

    if (state.cbtResult) {
      return `
        <div class="cbt-shell">
          <div class="card" style="text-align:center;padding:28px;margin-top:20px">
            <span class="badge badge-green" style="font-size:13px;padding:6px 14px">UJIAN SELESAI</span>
            <h2 style="margin:12px 0 4px">${esc(m.title)}</h2>
            <p style="color:var(--muted)">${esc(state.cbtResult.student_name)} (${esc(state.cbtResult.student_id)})</p>
            <div style="font-size:44px;font-weight:800;color:var(--primary);margin:10px 0">${state.cbtResult.score.toFixed(0)}</div>
            <div style="color:var(--muted);font-size:13px">Nilai PG/Isian Otomatis • Benar ${state.cbtResult.correct_count}/${state.cbtResult.total_mcq} • Soal Essay siap dikoreksi AI Gemini</div>
            <div class="btn-row" style="justify-content:center;margin-top:20px"><a class="btn btn-outline" href="/">Kembali ke Dashboard</a></div>
          </div>
        </div>
      `;
    }

    if (!state.cbtStarted) {
      return `
        <div class="cbt-shell">
          <div class="card" style="margin-top:24px">
            <div class="btn-row" style="margin-bottom:8px">
              <span class="badge badge-blue">${state.isExamBrowser ? `EXAMBROWSER /ujian • ${osName}` : "CBT LINK MODE (RWD)"}</span>
              <span class="badge badge-green">Download 5 Soal / Paket</span>
            </div>
            <h2 style="margin:6px 0 4px">${esc(m.title)}</h2>
            <p style="color:var(--muted);font-size:13px;margin:0 0 16px">${esc(m.subject)} • ${m.duration_minutes} menit • Total ${m.total_questions} soal (PG + Isian Singkat + Essay OCR)</p>
            <div class="form-grid">
              <div class="field"><label>NIS / ID Peserta</label><input id="cbtSid" value="${esc(state.cbtStudentId)}" /></div>
              <div class="field"><label>Nama Lengkap</label><input id="cbtName" value="${esc(state.cbtStudentName)}" /></div>
            </div>
            <button class="btn btn-primary" style="width:100%;margin-top:16px" onclick="app.startCbt()">${state.isExamBrowser ? "Masuk Fullscreen &amp; Mulai Ujian" : "Mulai Ujian (Unduh Paket 1–5)"}</button>
          </div>
        </div>
      `;
    }

    const totalChunks = Math.ceil(m.total_questions / m.chunk_size);
    const q = findLoadedQuestion(state.cbtCurrentNum);
    const min = Math.floor(state.cbtRemainingSec / 60);
    const sec = state.cbtRemainingSec % 60;
    const ansObj = q ? (state.cbtAnswers[q.id] || { value: "", image_b64: "", ocr_text: "" }) : null;

    return `
      <div class="cbt-shell">
        <div class="cbt-sticky">
          <div>
            <div style="font-size:13px;font-weight:700">${esc(m.title)}</div>
            <div style="font-size:11px;color:#bfdbfe">${esc(osName)} • ${esc(state.cbtStudentName)} (${esc(state.cbtStudentId)})</div>
          </div>
          <div class="cbt-timer">${String(min).padStart(2, "0")}:${String(sec).padStart(2, "0")}</div>
        </div>

        <div class="chunk-bar">
          ${Array.from({ length: totalChunks }, (_, idx) => {
            const s = idx * m.chunk_size + 1;
            const e = Math.min((idx + 1) * m.chunk_size, m.total_questions);
            const loaded = !!state.cbtChunks[idx];
            return `<span class="badge ${loaded ? "badge-green" : "badge-slate"}">Paket ${s}–${e} ${loaded ? "✓" : "(on-demand)"}</span>`;
          }).join("")}
        </div>

        <div class="q-pills">
          ${m.question_stubs.map((st) => {
            const idx = Math.floor((st.number - 1) / m.chunk_size);
            const cached = !!state.cbtChunks[idx];
            const answered = !!(state.cbtAnswers[st.id]?.value || state.cbtAnswers[st.id]?.image_b64);
            const cls = st.number === state.cbtCurrentNum ? "current" : answered ? "answered" : cached ? "cached" : "";
            return `<button class="q-pill ${cls}" onclick="app.goCbtQ(${st.number})">${st.number}</button>`;
          }).join("")}
        </div>

        ${state.cbtLoadingChunk || !q ? `<div class="card">Mengunduh paket soal 5-bagian dari server Rust...</div>` : `
          <div class="card">
            <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:6px;margin-bottom:8px">
              <span style="font-size:12px;font-weight:700;color:var(--primary)">SOAL ${q.number} DARI ${m.total_questions}</span>
              ${typeBadge(q.question_type)}
            </div>

            <div style="font-size:16px;margin-bottom:8px">${q.prompt_html || esc(q.prompt)}</div>
            ${q.image_b64 ? `<img src="${q.image_b64}" class="q-img" alt="Gambar soal" />` : ""}
            ${q.math_latex ? `<div class="math-box">${renderLatex(q.math_latex)}</div>` : ""}

            ${q.question_type === "multiple_choice" && q.options?.length ? q.options.map((opt) => `
              <label class="opt-card ${ansObj.value === opt.key ? "selected" : ""}">
                <input type="radio" name="cbtAns" ${ansObj.value === opt.key ? "checked" : ""} onchange="app.setCbtAns('${esc(q.id)}','${esc(opt.key)}',true)" />
                <div style="flex:1">
                  <div><strong>${esc(opt.key)}.</strong> ${esc(opt.label)}</div>
                  ${opt.math_latex ? `<div style="margin-top:4px">${renderLatex(opt.math_latex)}</div>` : ""}
                  ${opt.image_b64 ? `<img src="${opt.image_b64}" class="q-img" style="max-height:140px" />` : ""}
                </div>
              </label>
            `).join("") : q.question_type === "short_answer" ? `
              <input style="margin-top:10px" placeholder="Ketik jawaban singkat..." value="${esc(ansObj.value)}" oninput="app.setCbtAns('${esc(q.id)}', this.value, false)" />
            ` : `
              <textarea style="margin-top:10px;min-height:120px" placeholder="Tuliskan langkah penyelesaian atau gunakan foto OCR di bawah..." oninput="app.setCbtAns('${esc(q.id)}', this.value, false)">${esc(ansObj.value)}</textarea>
              ${q.allow_photo_answer ? `
                <div class="face-box" style="margin-top:12px">
                  <div style="font-size:12px;font-weight:700">Foto Jawaban Essay + OCR Matematika / Musik / Simbol</div>
                  <div class="btn-row">
                    <label class="btn btn-sm btn-outline" style="cursor:pointer">Upload Foto Jawaban<input type="file" accept="image/*" hidden onchange="app.onEssayFile(event)" /></label>
                    ${state.webcamTarget === "essay"
                      ? `<button class="btn btn-sm btn-primary" onclick="app.captureWebcam('essay')">Ambil Snapshot</button><button class="btn btn-sm btn-outline" onclick="app.stopCamRender()">Tutup</button>`
                      : `<button class="btn btn-sm btn-primary" onclick="app.startWebcam('essay')">Foto via Kamera</button>`}
                  </div>
                  ${state.webcamTarget === "essay" ? `<video id="essayWebcam" class="webcam-video" autoplay playsinline muted></video>` : ""}
                  ${ansObj.image_b64 ? `<img src="${ansObj.image_b64}" class="q-img" style="max-height:200px" />` : ""}
                  ${state.cbtOcrInfo?.loading ? `<div style="font-size:12px;color:var(--primary)">Memproses OCR rumus matematika/musik/simbol...</div>` : ""}
                  ${state.cbtOcrInfo?.note ? `<div style="font-size:12px;color:var(--muted)">${esc(state.cbtOcrInfo.note)}</div>` : ""}
                  ${ansObj.ocr_text ? `<div class="math-box" style="font-size:13px"><strong>Hasil OCR:</strong><br/>${esc(ansObj.ocr_text)}</div>` : ""}
                </div>
              ` : ""}
            `}

            <div class="btn-row" style="justify-content:space-between;margin-top:16px">
              <button class="btn btn-outline" ${state.cbtCurrentNum <= 1 ? "disabled" : ""} onclick="app.goCbtQ(${state.cbtCurrentNum - 1})">Sebelumnya</button>
              ${state.cbtCurrentNum < m.total_questions
                ? `<button class="btn btn-primary" onclick="app.goCbtQ(${state.cbtCurrentNum + 1})">Lanjut Soal Berikutnya →</button>`
                : `<button class="btn btn-success" onclick="app.submitCbt()">Selesai &amp; Kirim Jawaban</button>`}
            </div>
          </div>
        `}
      </div>

      ${state.pcLocked ? `
        <div class="lockdown-pc">
          <div class="lockdown-card">
            <h2 style="margin:0 0 6px">${state.pcViolations >= 3 ? "KUNCI PERMANEN" : "LAYAR UJIAN TERKUNCI"}</h2>
            <p style="margin:0 0 12px">${esc(state.pcLockReason)}</p>
            <input id="pcSupTok" type="password" placeholder="Masukkan token manual pengawas (contoh: PROCTOR-2026-99)" style="margin-bottom:10px" />
            <button class="btn btn-primary" style="width:100%" onclick="app.unlockPc()">Buka dengan Token Pengawas</button>
          </div>
        </div>
      ` : ""}
    `;
  }

  function render() {
    const root = document.getElementById("app");
    if (state.isCbtRoute) {
      root.innerHTML = renderStudentCbt();
      return;
    }

    const tabs = [
      ["dashboard", "Dashboard & Analisis"],
      ["guru", "Portal Guru & Word Soal"],
      ["essays", "Koreksi Essay AI"],
      ["users", "Data User & Face"],
      ["schools", "Sekolah, API & LMS"],
    ];
    let body = "";
    if (state.tab === "dashboard") body = renderDashboard();
    if (state.tab === "guru") body = renderGuru();
    if (state.tab === "essays") body = renderEssayGrading();
    if (state.tab === "users") body = renderUsers();
    if (state.tab === "schools") body = renderSchools();

    root.innerHTML = `
      <div class="mobile-topbar"><strong>CBT Proktor Rust</strong><button onclick="app.toggleDrawer()">☰</button></div>
      <div class="drawer-backdrop ${state.drawerOpen ? "open" : ""}" onclick="app.toggleDrawer(false)"></div>
      <div class="layout">
        <aside class="sidebar ${state.drawerOpen ? "open" : ""}">
          <div class="brand"><h1>CBT Proktor</h1><p>Full-Stack Rust • BYOD + PC</p></div>
          ${tabs.map(([id, label]) => `<button class="nav-btn ${state.tab === id ? "active" : ""}" onclick="app.switchTab('${id}')">${label}</button>`).join("")}
          <a class="nav-btn" href="/ujian/${esc(state.exams[0]?.id || "EX-2026-MTK-01")}">Buka /ujian (PC)</a>
          <div style="margin-top:auto;padding:10px;font-size:11px;color:#94a3b8;border-top:1px solid rgba(255,255,255,0.1)">
            SQLite • AES-256-GCM • Chunk 5<br/>Gemini AI + OCR Edukasi
          </div>
        </aside>
        <main class="main">${body}</main>
      </div>
    `;
  }

  window.app = {
    refresh: () => loadBootstrap().then(() => showToast("Data diperbarui")),
    copy: (txt, lbl) => navigator.clipboard?.writeText(txt).then(() => showToast(`${lbl} disalin`)),
    toggleDrawer: (v) => { state.drawerOpen = v ?? !state.drawerOpen; render(); },
    switchTab: (t) => { stopWebcam(); state.tab = t; state.drawerOpen = false; render(); },
    setUserFilter: (k, v) => { state[k] = v; render(); },
    stopCamRender: () => { stopWebcam(); render(); },
    startWebcam,
    captureWebcam,
    selectTeacher: (id) => { state.activeTeacherId = id; render(); },
    setExamField: (k, v) => { state.examDraft[k] = v; },
    setQDraft: (k, v, rerender = false) => { state.qDraft[k] = v; if (rerender) render(); },
    updateMathPreview: (tex) => {
      const box = document.getElementById("mathPreview");
      if (!box) return;
      if (!tex) { box.classList.add("hidden"); return; }
      box.classList.remove("hidden");
      box.innerHTML = renderLatex(tex);
    },
    execWord: (cmd) => { document.getElementById("wordEditor")?.focus(); document.execCommand(cmd, false, null); window.app.syncWordHtml(); },
    insertSymbol: (sym) => {
      const ed = document.getElementById("wordEditor");
      if (!ed) return;
      ed.focus();
      document.execCommand("insertText", false, sym);
      window.app.syncWordHtml();
    },
    insertTable: () => {
      const ed = document.getElementById("wordEditor");
      if (!ed) return;
      ed.focus();
      document.execCommand("insertHTML", false, `<table><tr><td>Sel 1</td><td>Sel 2</td></tr><tr><td>Sel 3</td><td>Sel 4</td></tr></table>`);
      window.app.syncWordHtml();
    },
    insertInlineWordImage: async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      const uri = await resizeImageFile(f, 520, 0.82);
      const ed = document.getElementById("wordEditor");
      ed?.focus();
      document.execCommand("insertHTML", false, `<img src="${uri}" alt="gambar" />`);
      window.app.syncWordHtml();
    },
    onQuestionImageFile: async (e) => {
      const f = e.target.files?.[0];
      if (!f) return;
      state.qDraft.image_b64 = await resizeImageFile(f, 560, 0.82);
      render();
    },
    syncWordHtml: () => {
      const ed = document.getElementById("wordEditor");
      if (!ed) return;
      state.qDraft.prompt_html = ed.innerHTML;
      state.qDraft.prompt = (ed.innerText || "").trim();
    },
    setOpt: (idx, key, val) => { state.qDraft.options[idx][key] = val; },
    onOptImage: async (e, idx) => {
      const f = e.target.files?.[0];
      if (!f) return;
      state.qDraft.options[idx].image_b64 = await resizeImageFile(f, 360, 0.82);
      render();
    },
    resetQDraft: () => {
      state.editingQIndex = -1;
      state.qDraft = {
        id: "",
        question_type: "multiple_choice",
        prompt: "",
        prompt_html: "",
        math_latex: "",
        image_b64: "",
        options: [
          { key: "A", label: "", label_html: "", image_b64: "", math_latex: "" },
          { key: "B", label: "", label_html: "", image_b64: "", math_latex: "" },
          { key: "C", label: "", label_html: "", image_b64: "", math_latex: "" },
          { key: "D", label: "", label_html: "", image_b64: "", math_latex: "" },
        ],
        correct_answer: "A",
        rubric_keywords_text: "",
        max_score: 10,
        allow_photo_answer: false,
      };
      render();
    },
    commitQDraft: () => {
      window.app.syncWordHtml();
      const d = state.qDraft;
      if (!d.prompt && !d.math_latex && !d.image_b64) { showToast("Isi teks soal, gambar, atau rumus terlebih dahulu."); return; }
      const item = {
        id: d.id || `q${Date.now().toString(36)}`,
        prompt: d.prompt || d.math_latex || "Soal bergambar",
        prompt_html: d.prompt_html,
        math_latex: d.math_latex,
        image_b64: d.image_b64,
        question_type: d.question_type,
        options: d.question_type === "multiple_choice" ? d.options.filter((o) => o.label || o.math_latex || o.image_b64) : [],
        correct_answer: d.correct_answer || null,
        rubric_keywords: d.rubric_keywords_text.split(",").map((s) => s.trim()).filter(Boolean),
        max_score: Number(d.max_score || 10),
        allow_photo_answer: !!d.allow_photo_answer || d.question_type === "essay",
      };
      if (state.editingQIndex >= 0) state.examQuestions[state.editingQIndex] = item;
      else state.examQuestions.push(item);
      showToast("Soal ditambahkan ke daftar paket");
      window.app.resetQDraft();
    },
    editDraftQ: (i) => {
      const q = state.examQuestions[i];
      state.editingQIndex = i;
      const baseOpts = ["A", "B", "C", "D"].map((k) => q.options?.find((o) => o.key === k) || { key: k, label: "", label_html: "", image_b64: "", math_latex: "" });
      state.qDraft = {
        id: q.id,
        question_type: q.question_type || "multiple_choice",
        prompt: q.prompt || "",
        prompt_html: q.prompt_html || esc(q.prompt || ""),
        math_latex: q.math_latex || "",
        image_b64: q.image_b64 || "",
        options: baseOpts,
        correct_answer: q.correct_answer || "A",
        rubric_keywords_text: (q.rubric_keywords || []).join(", "),
        max_score: q.max_score || 10,
        allow_photo_answer: !!q.allow_photo_answer,
      };
      render();
      document.getElementById("wordEditor")?.scrollIntoView({ behavior: "smooth" });
    },
    removeDraftQ: (i) => { state.examQuestions.splice(i, 1); render(); },
    newExamDraft: () => {
      state.examDraft = { id: "", school_id: state.schools[0]?.id || "", title: "", subject: "", duration_minutes: 90, target_classes: "", room_name: "BYOD / Lab", scheduled_start_iso: "2026-12-30T08:00:00+07:00", scheduled_end_iso: "2026-12-30T09:30:00+07:00" };
      state.examQuestions = [];
      window.app.resetQDraft();
    },
    loadExamIntoEditor: (id) => {
      const ex = state.exams.find((e) => e.id === id);
      if (!ex) return;
      state.examDraft = {
        id: ex.id, school_id: ex.school_id, title: ex.title, subject: ex.subject,
        duration_minutes: ex.duration_minutes, target_classes: ex.target_classes || "",
        room_name: ex.room_name || "", scheduled_start_iso: ex.scheduled_start_iso || "", scheduled_end_iso: ex.scheduled_end_iso || "",
      };
      state.examQuestions = JSON.parse(JSON.stringify(ex.questions || []));
      window.app.resetQDraft();
      showToast(`Memuat paket ${ex.title}`);
    },
    saveExamFromDraft: async () => {
      if (!state.examDraft.title.trim()) { showToast("Judul ujian wajib diisi"); return; }
      const guru = state.users.find((u) => u.id === state.activeTeacherId);
      try {
        await api("/api/v1/admin/exams", {
          method: "POST",
          body: JSON.stringify({
            ...state.examDraft,
            id: state.examDraft.id || null,
            created_by_user_id: guru?.id || "",
            teacher_name: guru?.full_name || "Admin",
            questions: state.examQuestions,
          }),
        });
        showToast("Paket ujian & jadwal tersimpan (otomatis siap ditarik LMS)!");
        await loadBootstrap();
      } catch (e) { showToast("Error: " + e.message); }
    },
    deleteExam: async (id) => { if (!confirm("Hapus paket ujian?")) return; await api(`/api/v1/admin/exams/${id}`, { method: "DELETE" }); await loadBootstrap(); },
    pullLmsQuestions: async (e) => {
      e.preventDefault();
      const fd = new FormData(e.target);
      try {
        const res = await api("/api/v1/teacher/lms/pull-questions", {
          method: "POST",
          body: JSON.stringify({ teacher_id: state.activeTeacherId, lms_url: fd.get("lms_url"), lms_api_key: fd.get("lms_api_key") }),
        });
        state.examQuestions.push(...(res.questions || []));
        showToast(`${res.count} soal berhasil ditarik dari LMS!`);
        render();
      } catch (err) { showToast("Gagal tarik LMS: " + err.message); }
    },
    pullLmsDemo: async () => {
      const res = await api("/api/v1/teacher/lms/pull-questions", { method: "POST", body: JSON.stringify({ demo_fallback: true }) });
      state.examQuestions.push(...(res.questions || []));
      showToast(`${res.count} soal simulasi LMS ditambahkan ke editor!`);
      render();
    },
    rotateTeacherKey: async (id) => { await api(`/api/v1/admin/users/${id}/rotate-teacher-key`, { method: "POST" }); showToast("Teacher API Key diperbarui"); await loadBootstrap(); },
    aiGenerateIntoDraft: async () => {
      const topic = prompt("Topik soal AI Gemini:", state.examDraft.subject || "Matematika Aljabar");
      if (!topic) return;
      try {
        const res = await api("/api/v1/admin/ai/generate-questions", { method: "POST", body: JSON.stringify({ topic, level: "SMA Kelas XI", count: 3 }) });
        state.examQuestions.push(...(res.questions || []));
        showToast(`${res.questions.length} soal Gemini ditambahkan`);
        render();
      } catch (e) { showToast(e.message); }
    },
    gradeEssay: async (exam_id, student_id, question_id) => {
      try {
        const g = await api("/api/v1/admin/ai/grade-essay", { method: "POST", body: JSON.stringify({ exam_id, student_id, question_id }) });
        showToast(`Koreksi selesai: ${g.verdict} (${Math.round(g.probability_correct * 100)}%)`);
        await loadBootstrap();
      } catch (e) { showToast("Error koreksi: " + e.message); }
    },
    onFaceFileChange: async (e) => { const f = e.target.files?.[0]; if (f) { state.formFaceDataUri = await resizeImageFile(f, 420); render(); } },
    editUser: (id) => { stopWebcam(); state.editingUser = state.users.find((u) => u.id === id) || null; state.formFaceDataUri = ""; render(); window.scrollTo({ top: 0, behavior: "smooth" }); },
    cancelEditUser: () => { stopWebcam(); state.editingUser = null; state.formFaceDataUri = ""; render(); },
    saveUser: async (e) => {
      e.preventDefault();
      const body = Object.fromEntries(new FormData(e.target).entries());
      if (state.formFaceDataUri) body.face_image_b64 = state.formFaceDataUri;
      try {
        if (state.editingUser) await api(`/api/v1/admin/users/${state.editingUser.id}`, { method: "PUT", body: JSON.stringify(body) });
        else await api("/api/v1/admin/users", { method: "POST", body: JSON.stringify(body) });
        stopWebcam(); state.editingUser = null; state.formFaceDataUri = "";
        showToast("User & foto wajah tersimpan");
        await loadBootstrap();
      } catch (err) { showToast("Error: " + err.message); }
    },
    deleteUser: async (id) => { if (!confirm("Hapus user?")) return; await api(`/api/v1/admin/users/${id}`, { method: "DELETE" }); await loadBootstrap(); },
    openFaceTest: (id) => { stopWebcam(); state.faceTestUser = state.users.find((u) => u.id === id) || null; state.faceTestResult = null; render(); },
    closeFaceTest: () => { stopWebcam(); state.faceTestUser = null; state.faceTestResult = null; render(); },
    onFaceTestFile: async (e) => { const f = e.target.files?.[0]; if (f) await runFaceTest(await resizeImageFile(f, 420)); },
    runFaceTestSame: async () => { if (state.faceTestUser?.face_image_b64) await runFaceTest(state.faceTestUser.face_image_b64); },
    exportUsersCsv: () => {
      const h = "NIS_NIP,Nama,Role,Sekolah,Kelas,Mapel,TeacherApiKey,Email,HP,FaceDim\n";
      const rows = state.users.map((u) => [u.user_code, u.full_name, u.role, u.school_name, u.class_name, u.subject_specialty, u.teacher_api_key, u.email, u.phone, u.embedding_dim].map((x) => `"${String(x ?? "").replace(/"/g, '""')}"`).join(",")).join("\n");
      const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([h + rows], { type: "text/csv" })); a.download = "data-users-cbt.csv"; a.click();
    },
    saveGeminiKey: async (e) => {
      e.preventDefault();
      const k = new FormData(e.target).get("api_key");
      await api("/api/v1/admin/settings/gemini", { method: "POST", body: JSON.stringify({ api_key: k }) });
      showToast("GEMINI_API_KEY disimpan");
      await loadBootstrap();
    },
    createSchool: async (e) => {
      e.preventDefault();
      const fd = new FormData(e.target);
      await api("/api/v1/admin/schools", { method: "POST", body: JSON.stringify({ name: fd.get("name"), domain: fd.get("domain"), local_face_key_mode: fd.get("local_face_key_mode"), strict_face_match: fd.get("strict_face_match") === "true" }) });
      showToast("Sekolah & API Keys dibuat");
      await loadBootstrap();
    },
    rotateKey: async (id) => { if (!confirm("Rotate semua key sekolah?")) return; await api(`/api/v1/admin/schools/${id}/rotate-key`, { method: "POST" }); await loadBootstrap(); },
    saveSchoolLms: async (e, id) => {
      e.preventDefault();
      const fd = new FormData(e.target);
      await api(`/api/v1/admin/schools/${id}/lms`, { method: "PATCH", body: JSON.stringify({ lms_webhook_url: fd.get("lms_webhook_url"), lms_webhook_api_key: fd.get("lms_webhook_api_key") }) });
      showToast("Konfigurasi LMS Webhook disimpan");
      await loadBootstrap();
    },
    pushSchedules: async (id) => {
      try {
        const res = await api(`/api/v1/admin/schools/${id}/push-schedules-to-lms`, { method: "POST" });
        state.lmsPreview = JSON.stringify(res, null, 2);
        showToast("Jadwal berhasil dikirim ke LMS!");
        render();
      } catch (e) { showToast(e.message); }
    },
    previewLmsSchedules: async (key) => {
      try {
        const res = await api(`/api/v1/lms/schedules`, { headers: { "X-LMS-Api-Key": key } });
        state.lmsPreview = JSON.stringify(res, null, 2);
        render();
      } catch (e) { showToast(e.message); }
    },
    simulateApk: async (apiKey) => {
      const auth = await api("/api/v1/proctor/verify-face", { method: "POST", body: JSON.stringify({ student_id: "202600123", mode: "API_KEY", api_key: apiKey, device_model: "Web Simulator", frames_jpeg_base64: [] }) });
      const manifest = await api("/api/v1/exam/manifest", { headers: { Authorization: `Bearer ${auth.session_token}`, "X-School-Api-Key": apiKey } });
      const c1 = await api("/api/v1/exam/chunk?start=1&limit=5", { headers: { Authorization: `Bearer ${auth.session_token}`, "X-School-Api-Key": apiKey } });
      const c2 = await api("/api/v1/exam/chunk?start=6&limit=5", { headers: { Authorization: `Bearer ${auth.session_token}`, "X-School-Api-Key": apiKey } });
      state.simResult = JSON.stringify({ verify_face: { status: auth.status, key_dim: auth.local_face_key?.length || 0 }, manifest: { total: manifest.total_questions, chunk_size: manifest.chunk_size }, chunk_1_5: { range: `${c1.start}-${c1.end}`, ct_len: c1.ciphertext_b64.length }, chunk_6_10: { range: `${c2.start}-${c2.end}`, ct_len: c2.ciphertext_b64.length } }, null, 2);
      showToast("Simulasi chunk 5-soal AES-256-GCM sukses!");
      await loadBootstrap();
    },
    // CBT Student / ExamBrowser
    startCbt: async () => {
      state.cbtStudentId = document.getElementById("cbtSid").value.trim() || "202600123";
      state.cbtStudentName = document.getElementById("cbtName").value.trim() || "Peserta";
      state.cbtStarted = true;
      state.cbtRemainingSec = (state.cbtManifest.duration_minutes || 90) * 60;
      if (state.isExamBrowser) {
        try { await document.documentElement.requestFullscreen?.(); } catch (_) {}
        try {
          const auth = await api("/api/v1/proctor/verify-face", { method: "POST", body: JSON.stringify({ student_id: state.cbtStudentId, mode: "LINK", exam_url: location.href, device_model: detectPCOS(), frames_jpeg_base64: [] }) });
          state.pcSessionToken = auth.session_token || "";
        } catch (_) {}
      }
      await ensureChunkForQuestion(1);
      clearInterval(state.cbtTimerId);
      state.cbtTimerId = setInterval(() => {
        if (state.cbtRemainingSec > 0) {
          state.cbtRemainingSec--;
          const t = document.querySelector(".cbt-timer");
          if (t) t.textContent = `${String(Math.floor(state.cbtRemainingSec / 60)).padStart(2, "0")}:${String(state.cbtRemainingSec % 60).padStart(2, "0")}`;
        }
      }, 1000);
      render();
    },
    goCbtQ: async (num) => {
      state.cbtCurrentNum = num;
      state.cbtOcrInfo = null;
      await ensureChunkForQuestion(num);
      render();
    },
    setCbtAns: (qid, val, rerender = true) => {
      const prev = state.cbtAnswers[qid] || { value: "", image_b64: "", ocr_text: "" };
      state.cbtAnswers[qid] = { ...prev, value: val };
      if (rerender) render();
    },
    onEssayFile: async (e) => {
      const f = e.target.files?.[0];
      if (f) await handleEssayPhotoDataUri(await resizeImageFile(f, 720, 0.85));
    },
    unlockPc: async () => {
      const tok = document.getElementById("pcSupTok").value.trim();
      try {
        await api("/api/v1/proctor/supervisor-unlock", { method: "POST", body: JSON.stringify({ student_id: state.cbtStudentId, supervisor_token: tok }) });
        state.pcLocked = false;
        showToast("Layar dibuka oleh pengawas");
        render();
      } catch (e) { showToast("Token pengawas tidak valid"); }
    },
    submitCbt: async () => {
      clearInterval(state.cbtTimerId);
      const answers = Object.entries(state.cbtAnswers).map(([question_id, obj]) => ({
        question_id,
        answer_value: obj.value || "",
        answer_image_b64: obj.image_b64 || "",
        ocr_text: obj.ocr_text || "",
        updated_at_ms: Date.now(),
      }));
      const res = await api(`/api/v1/cbt/public/${state.cbtManifest.exam_id}/submit`, {
        method: "POST",
        body: JSON.stringify({ student_id: state.cbtStudentId, student_name: state.cbtStudentName, answers }),
      });
      state.cbtResult = res.submission;
      state.cbtStarted = false;
      render();
    },
  };

  async function runFaceTest(imageB64) {
    if (!state.faceTestUser) return;
    try {
      state.faceTestResult = await api(`/api/v1/admin/users/${state.faceTestUser.id}/verify-face-test`, { method: "POST", body: JSON.stringify({ image_b64: imageB64, threshold: 0.72 }) });
      render();
    } catch (e) { showToast(e.message); }
  }

  // Boot router
  if (state.isCbtRoute) {
    bindExamBrowserGuards();
    const parts = location.pathname.split("/").filter(Boolean);
    const idParam = parts[1] || "EX-2026-MTK-01";
    state.cbtExamId = decodeURIComponent(idParam);
    render();
    api(`/api/v1/cbt/public/${state.cbtExamId}/manifest`)
      .then((m) => { state.cbtManifest = m; render(); })
      .catch((e) => showToast("Ujian tidak ditemukan: " + e.message));
  } else {
    render();
    loadBootstrap().catch((e) => showToast("Gagal memuat server: " + e.message));
    initSSE();
  }
})();

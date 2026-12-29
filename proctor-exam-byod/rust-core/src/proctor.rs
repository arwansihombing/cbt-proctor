use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LockStatus {
    Active,
    LockedCheat,
    PermanentLock,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LuminanceResult {
    pub mean_luma: f32,
    pub std_dev: f32,
    pub dark_ratio: f32,
    pub is_valid: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TriggeredAlert {
    pub event_type: String,
    pub severity: String,
    pub message: String,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProctorDecision {
    pub lock_status: LockStatus,
    pub violation_count: u32,
    pub max_biometric_unlocks: u32,
    pub recommended_interval_ms: i64,
    pub warning_hint: Option<String>,
    pub triggered_alert: Option<TriggeredAlert>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnlockDecision {
    pub unlocked: bool,
    pub lock_status: LockStatus,
    pub violation_count: u32,
    pub voice_passed: bool,
    pub message: String,
    pub triggered_alert: Option<TriggeredAlert>,
}

#[derive(Debug, Clone)]
pub struct ProctorConfig {
    pub no_face_ms: i64,
    pub multi_face_ms: i64,
    pub head_turn_deg: f32,
    pub head_turn_ms: i64,
    pub lens_covered_ms: i64,
    pub audio_speech_ms: i64,
    pub max_biometric_unlocks: u32,
    /// Adaptive FPS: ~1.5 FPS when normal to keep CPU cool on 2GB RAM.
    pub normal_interval_ms: i64,
    /// Adaptive FPS: ~4.5 FPS when anomaly starts forming.
    pub elevated_interval_ms: i64,
}

impl Default for ProctorConfig {
    fn default() -> Self {
        Self {
            no_face_ms: 3000,
            multi_face_ms: 1500,
            head_turn_deg: 25.0,
            head_turn_ms: 2500,
            lens_covered_ms: 2000,
            audio_speech_ms: 2000,
            max_biometric_unlocks: 2,
            normal_interval_ms: 650,
            elevated_interval_ms: 220,
        }
    }
}

/// Checks Y-plane luminance to detect covered/black/obstructed camera lenses.
/// Uses strided sampling (step=2) to minimize CPU cost.
pub fn check_camera_luminance(y_plane: &[u8], width: usize, height: usize) -> LuminanceResult {
    let expected = width.saturating_mul(height);
    if width == 0 || height == 0 || y_plane.len() < expected {
        return LuminanceResult {
            mean_luma: 0.0,
            std_dev: 0.0,
            dark_ratio: 1.0,
            is_valid: false,
            reason: "Buffer frame kamera tidak valid".to_string(),
        };
    }

    let step = 2usize;
    let mut count = 0u64;
    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut dark_count = 0u64;

    let mut y = 0usize;
    while y < height {
        let row_off = y * width;
        let mut x = 0usize;
        while x < width {
            let v = y_plane[row_off + x];
            let vf = v as f64;
            sum += vf;
            sum_sq += vf * vf;
            if v < 20 {
                dark_count += 1;
            }
            count += 1;
            x += step;
        }
        y += step;
    }

    if count == 0 {
        return LuminanceResult {
            mean_luma: 0.0,
            std_dev: 0.0,
            dark_ratio: 1.0,
            is_valid: false,
            reason: "Tidak ada sampel piksel kamera".to_string(),
        };
    }

    let n = count as f64;
    let mean = sum / n;
    let variance = (sum_sq / n - mean * mean).max(0.0);
    let std_dev = variance.sqrt();
    let dark_ratio = (dark_count as f64) / n;

    if mean < 22.0 || dark_ratio >= 0.90 {
        return LuminanceResult {
            mean_luma: mean as f32,
            std_dev: std_dev as f32,
            dark_ratio: dark_ratio as f32,
            is_valid: false,
            reason: "Lensa kamera terlalu gelap atau tertutup".to_string(),
        };
    }

    if std_dev < 6.0 {
        return LuminanceResult {
            mean_luma: mean as f32,
            std_dev: std_dev as f32,
            dark_ratio: dark_ratio as f32,
            is_valid: false,
            reason: "Gambar kamera datar (indikasi lensa tertutup benda/jari)".to_string(),
        };
    }

    LuminanceResult {
        mean_luma: mean as f32,
        std_dev: std_dev as f32,
        dark_ratio: dark_ratio as f32,
        is_valid: true,
        reason: "Pencahayaan kamera baik".to_string(),
    }
}

pub struct ProctorStateMachine {
    config: ProctorConfig,
    lock_status: LockStatus,
    violation_count: u32,
    voice_passed: bool,
    no_face_since: Option<i64>,
    multi_face_since: Option<i64>,
    head_turn_since: Option<i64>,
    lens_covered_since: Option<i64>,
    audio_speech_since: Option<i64>,
}

impl Default for ProctorStateMachine {
    fn default() -> Self {
        Self::new(ProctorConfig::default())
    }
}

impl ProctorStateMachine {
    pub fn new(config: ProctorConfig) -> Self {
        Self {
            config,
            lock_status: LockStatus::Active,
            violation_count: 0,
            voice_passed: false,
            no_face_since: None,
            multi_face_since: None,
            head_turn_since: None,
            lens_covered_since: None,
            audio_speech_since: None,
        }
    }

    pub fn lock_status(&self) -> LockStatus {
        self.lock_status
    }

    pub fn violation_count(&self) -> u32 {
        self.violation_count
    }

    pub fn max_biometric_unlocks(&self) -> u32 {
        self.config.max_biometric_unlocks
    }

    pub fn voice_passed(&self) -> bool {
        self.voice_passed
    }

    pub fn reset_timers(&mut self) {
        self.no_face_since = None;
        self.multi_face_since = None;
        self.head_turn_since = None;
        self.lens_covered_since = None;
        self.audio_speech_since = None;
    }

    pub fn reset_session(&mut self) {
        self.lock_status = LockStatus::Active;
        self.violation_count = 0;
        self.voice_passed = false;
        self.reset_timers();
    }

    fn escalate_violation(
        &mut self,
        event_type: &str,
        severity: &str,
        message: String,
        duration_ms: i64,
    ) -> TriggeredAlert {
        self.violation_count += 1;
        self.voice_passed = false;
        self.reset_timers();

        // Violations 1 & 2 -> LOCKED_CHEAT (biometric 2FA unlock allowed).
        // Violation 3+ -> PERMANENT_LOCK (supervisor manual token required).
        if self.violation_count > self.config.max_biometric_unlocks {
            self.lock_status = LockStatus::PermanentLock;
        } else {
            self.lock_status = LockStatus::LockedCheat;
        }

        TriggeredAlert {
            event_type: event_type.to_string(),
            severity: severity.to_string(),
            message,
            duration_ms,
        }
    }

    fn decision(
        &self,
        interval_ms: i64,
        warning_hint: Option<String>,
        triggered_alert: Option<TriggeredAlert>,
    ) -> ProctorDecision {
        ProctorDecision {
            lock_status: self.lock_status,
            violation_count: self.violation_count,
            max_biometric_unlocks: self.config.max_biometric_unlocks,
            recommended_interval_ms: interval_ms,
            warning_hint,
            triggered_alert,
        }
    }

    /// Processes a single front-camera frame with hysteresis timers and adaptive FPS guidance.
    pub fn process_front_frame(
        &mut self,
        timestamp_ms: i64,
        face_count: i32,
        head_yaw_deg: f32,
        luminance_valid: bool,
    ) -> ProctorDecision {
        if self.lock_status != LockStatus::Active {
            return self.decision(self.config.normal_interval_ms, None, None);
        }

        let mut elevated = false;
        let mut warning_hint: Option<String> = None;

        // 1. Check lens covered / too dark
        if !luminance_valid {
            elevated = true;
            warning_hint = Some("Lensa kamera depan tertutup/gelap".to_string());
            let start = *self.lens_covered_since.get_or_insert(timestamp_ms);
            let elapsed = timestamp_ms.saturating_sub(start);
            if elapsed >= self.config.lens_covered_ms {
                let alert = self.escalate_violation(
                    "FRONT_CAMERA_OBSTRUCTED",
                    "CRITICAL",
                    "Kamera depan tertutup atau terlalu gelap terlalu lama".to_string(),
                    elapsed,
                );
                return self.decision(self.config.normal_interval_ms, None, Some(alert));
            }
        } else {
            self.lens_covered_since = None;
        }

        // 2. Check no face (~3s hysteresis)
        if face_count <= 0 {
            elevated = true;
            warning_hint = Some("Wajah tidak terdeteksi".to_string());
            let start = *self.no_face_since.get_or_insert(timestamp_ms);
            let elapsed = timestamp_ms.saturating_sub(start);
            if elapsed >= self.config.no_face_ms {
                let alert = self.escalate_violation(
                    "NO_FACE_DETECTED",
                    "CRITICAL",
                    format!(
                        "Tidak ada wajah di kamera depan selama {:.1} detik",
                        elapsed as f32 / 1000.0
                    ),
                    elapsed,
                );
                return self.decision(self.config.normal_interval_ms, None, Some(alert));
            }
        } else {
            self.no_face_since = None;
        }

        // 3. Check multiple faces (~1.5s hysteresis)
        if face_count > 1 {
            elevated = true;
            warning_hint = Some(format!("Terdeteksi {} wajah di layar", face_count));
            let start = *self.multi_face_since.get_or_insert(timestamp_ms);
            let elapsed = timestamp_ms.saturating_sub(start);
            if elapsed >= self.config.multi_face_ms {
                let alert = self.escalate_violation(
                    "MULTI_FACE_DETECTED",
                    "CRITICAL",
                    format!(
                        "Terdeteksi {} wajah selama {:.1} detik",
                        face_count,
                        elapsed as f32 / 1000.0
                    ),
                    elapsed,
                );
                return self.decision(self.config.normal_interval_ms, None, Some(alert));
            }
        } else {
            self.multi_face_since = None;
        }

        // 4. Check head turn (>25 deg for ~2.5s hysteresis)
        let yaw_abs = head_yaw_deg.abs();
        if face_count == 1 && yaw_abs > 18.0 {
            elevated = true;
        }
        if face_count == 1 && yaw_abs > self.config.head_turn_deg {
            warning_hint = Some(format!("Kepala menoleh {:.0}°", yaw_abs));
            let start = *self.head_turn_since.get_or_insert(timestamp_ms);
            let elapsed = timestamp_ms.saturating_sub(start);
            if elapsed >= self.config.head_turn_ms {
                let alert = self.escalate_violation(
                    "HEAD_TURN_EXCESSIVE",
                    "CRITICAL",
                    format!(
                        "Wajah menoleh {:.0}° selama {:.1} detik",
                        yaw_abs,
                        elapsed as f32 / 1000.0
                    ),
                    elapsed,
                );
                return self.decision(self.config.normal_interval_ms, None, Some(alert));
            }
        } else {
            self.head_turn_since = None;
        }

        let next_interval = if elevated {
            self.config.elevated_interval_ms
        } else {
            self.config.normal_interval_ms
        };
        self.decision(next_interval, warning_hint, None)
    }

    /// Processes a periodic back-camera check frame (called every ~3 minutes).
    pub fn process_back_frame(
        &mut self,
        _timestamp_ms: i64,
        face_count: i32,
        luminance_valid: bool,
    ) -> ProctorDecision {
        if self.lock_status != LockStatus::Active {
            return self.decision(self.config.normal_interval_ms, None, None);
        }

        if face_count >= 1 {
            let alert = self.escalate_violation(
                "BACK_CAMERA_FACE_DETECTED",
                "CRITICAL",
                format!("Terdeteksi {} wajah di kamera belakang", face_count),
                0,
            );
            return self.decision(self.config.normal_interval_ms, None, Some(alert));
        }

        if !luminance_valid {
            let alert = self.escalate_violation(
                "BACK_CAMERA_OBSTRUCTED",
                "WARN",
                "Lensa kamera belakang tertutup atau terlalu gelap saat inspeksi".to_string(),
                0,
            );
            return self.decision(self.config.normal_interval_ms, None, Some(alert));
        }

        self.decision(self.config.normal_interval_ms, None, None)
    }

    /// Processes local VAD speech detection state with ~2s hysteresis.
    pub fn process_audio_vad(
        &mut self,
        timestamp_ms: i64,
        is_speech: bool,
        rms_db: f32,
    ) -> ProctorDecision {
        if self.lock_status != LockStatus::Active {
            return self.decision(self.config.normal_interval_ms, None, None);
        }

        if is_speech {
            let start = *self.audio_speech_since.get_or_insert(timestamp_ms);
            let elapsed = timestamp_ms.saturating_sub(start);
            if elapsed >= self.config.audio_speech_ms {
                let alert = self.escalate_violation(
                    "SUSPICIOUS_AUDIO",
                    "CRITICAL",
                    format!(
                        "Terdeteksi suara manusia mencurigakan ({:.1} dBFS) selama {:.1} detik",
                        rms_db,
                        elapsed as f32 / 1000.0
                    ),
                    elapsed,
                );
                return self.decision(self.config.normal_interval_ms, None, Some(alert));
            }
            return self.decision(
                self.config.elevated_interval_ms,
                Some("Suara terdeteksi di sekitar perangkat".to_string()),
                None,
            );
        } else {
            self.audio_speech_since = None;
        }

        self.decision(self.config.normal_interval_ms, None, None)
    }

    /// Records an immediate BYOD locking breach (background, focus lost, overlay, split-screen).
    pub fn record_byod_violation(
        &mut self,
        _timestamp_ms: i64,
        event_type: &str,
        detail: &str,
    ) -> ProctorDecision {
        let alert = self.escalate_violation(
            event_type,
            "CRITICAL",
            if detail.is_empty() {
                format!("Pelanggaran penguncian BYOD: {event_type}")
            } else {
                detail.to_string()
            },
            0,
        );
        self.decision(self.config.normal_interval_ms, None, Some(alert))
    }

    /// Marks Layer 1 (Confession Voice Verification) as passed.
    pub fn mark_voice_passed(&mut self) -> bool {
        if self.lock_status == LockStatus::LockedCheat {
            self.voice_passed = true;
            true
        } else {
            false
        }
    }

    /// Completes Layer 2 (Offline Face Verification).
    /// On mismatch, immediately escalates to `PermanentLock` (suspected impostor/joki).
    pub fn complete_face_unlock(&mut self, face_matched: bool) -> UnlockDecision {
        if self.lock_status == LockStatus::PermanentLock {
            return UnlockDecision {
                unlocked: false,
                lock_status: self.lock_status,
                violation_count: self.violation_count,
                voice_passed: self.voice_passed,
                message: "Ujian dikunci permanen. Hubungi pengawas untuk token manual.".to_string(),
                triggered_alert: None,
            };
        }
        if self.lock_status == LockStatus::Active {
            return UnlockDecision {
                unlocked: true,
                lock_status: self.lock_status,
                violation_count: self.violation_count,
                voice_passed: false,
                message: "Ujian sudah dalam keadaan aktif.".to_string(),
                triggered_alert: None,
            };
        }
        if !self.voice_passed {
            return UnlockDecision {
                unlocked: false,
                lock_status: self.lock_status,
                violation_count: self.violation_count,
                voice_passed: false,
                message: "Lapis 1 (pengakuan suara) wajib diselesaikan terlebih dahulu."
                    .to_string(),
                triggered_alert: None,
            };
        }

        if face_matched {
            self.lock_status = LockStatus::Active;
            self.voice_passed = false;
            self.reset_timers();
            UnlockDecision {
                unlocked: true,
                lock_status: self.lock_status,
                violation_count: self.violation_count,
                voice_passed: false,
                message: "Verifikasi 2 lapis berhasil. Ujian dilanjutkan.".to_string(),
                triggered_alert: Some(TriggeredAlert {
                    event_type: "LOCKDOWN_UNLOCKED_2FA".to_string(),
                    severity: "INFO".to_string(),
                    message: format!(
                        "Kunci dibuka dengan 2FA biometrik (kesempatan terpakai: {}/{})",
                        self.violation_count, self.config.max_biometric_unlocks
                    ),
                    duration_ms: 0,
                }),
            }
        } else {
            self.lock_status = LockStatus::PermanentLock;
            self.voice_passed = false;
            self.reset_timers();
            UnlockDecision {
                unlocked: false,
                lock_status: self.lock_status,
                violation_count: self.violation_count,
                voice_passed: false,
                message:
                    "Wajah tidak cocok dengan data siswa! Indikasi joki — ujian dikunci permanen."
                        .to_string(),
                triggered_alert: Some(TriggeredAlert {
                    event_type: "FACE_MISMATCH_IMPOSTOR".to_string(),
                    severity: "CRITICAL".to_string(),
                    message: "Gagal verifikasi wajah saat buka kunci; dinaikkan ke kunci permanen"
                        .to_string(),
                    duration_ms: 0,
                }),
            }
        }
    }

    /// Manual supervisor token unlock (works from both `LockedCheat` and `PermanentLock`).
    pub fn unlock_with_supervisor_token(&mut self, valid: bool) -> UnlockDecision {
        if !valid {
            return UnlockDecision {
                unlocked: false,
                lock_status: self.lock_status,
                violation_count: self.violation_count,
                voice_passed: self.voice_passed,
                message: "Token pengawas tidak valid.".to_string(),
                triggered_alert: None,
            };
        }

        self.lock_status = LockStatus::Active;
        self.voice_passed = false;
        self.reset_timers();
        UnlockDecision {
            unlocked: true,
            lock_status: self.lock_status,
            violation_count: self.violation_count,
            voice_passed: false,
            message: "Kunci berhasil dibuka dengan token pengawas.".to_string(),
            triggered_alert: Some(TriggeredAlert {
                event_type: "LOCKDOWN_UNLOCKED_SUPERVISOR".to_string(),
                severity: "INFO".to_string(),
                message: "Kunci dibuka secara manual menggunakan token pengawas".to_string(),
                duration_ms: 0,
            }),
        }
    }

    /// T5: Remote admin/proctor unlock clears lock while strictly preserving `violation_count`.
    pub fn apply_remote_admin_unlock(&mut self, actor_id: &str, reason: &str) -> UnlockDecision {
        self.lock_status = LockStatus::Active;
        self.voice_passed = false;
        self.reset_timers();
        let actor = if actor_id.trim().is_empty() {
            "admin"
        } else {
            actor_id.trim()
        };
        let detail = if reason.trim().is_empty() {
            "Remote admin unlock".to_string()
        } else {
            reason.trim().to_string()
        };
        UnlockDecision {
            unlocked: true,
            lock_status: self.lock_status,
            violation_count: self.violation_count,
            voice_passed: false,
            message: format!("Kunci dibuka dari server oleh {actor}."),
            triggered_alert: Some(TriggeredAlert {
                event_type: "ADMIN_REMOTE_UNLOCK".to_string(),
                severity: "INFO".to_string(),
                message: format!("Remote unlock by {actor}: {detail}"),
                duration_ms: 0,
            }),
        }
    }

    /// T18 / D3: Immediate `PermanentLock` on periodic offline face mismatch (suspected impostor).
    pub fn record_periodic_face_mismatch(
        &mut self,
        similarity: f32,
        threshold: f32,
    ) -> ProctorDecision {
        self.violation_count += 1;
        self.lock_status = LockStatus::PermanentLock;
        self.voice_passed = false;
        self.reset_timers();
        let alert = TriggeredAlert {
            event_type: "FACE_MISMATCH_IMPOSTOR".to_string(),
            severity: "CRITICAL".to_string(),
            message: format!(
                "Periodic face check mismatch (sim={:.2} < {:.2}); session permanently locked",
                similarity, threshold
            ),
            duration_ms: 0,
        };
        self.decision(self.config.normal_interval_ms, None, Some(alert))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luminance_detects_dark_flat_and_valid_frames() {
        let w = 64;
        let h = 48;
        let dark = vec![5u8; w * h];
        assert!(!check_camera_luminance(&dark, w, h).is_valid);

        let flat = vec![128u8; w * h];
        assert!(!check_camera_luminance(&flat, w, h).is_valid);

        let mut valid = vec![0u8; w * h];
        for (i, px) in valid.iter_mut().enumerate() {
            *px = ((i * 13) % 180 + 40) as u8;
        }
        assert!(check_camera_luminance(&valid, w, h).is_valid);
    }

    #[test]
    fn front_camera_hysteresis_prevents_false_alarms() {
        let mut sm = ProctorStateMachine::default();
        // Transient single frame with no face does NOT lock.
        let d1 = sm.process_front_frame(0, 0, 0.0, true);
        assert_eq!(d1.lock_status, LockStatus::Active);
        assert!(d1.triggered_alert.is_none());
        assert_eq!(d1.recommended_interval_ms, 220);

        // Recovery resets timer.
        let d2 = sm.process_front_frame(2000, 1, 0.0, true);
        assert_eq!(d2.lock_status, LockStatus::Active);
        assert_eq!(d2.recommended_interval_ms, 650);

        // Continuous no-face for >= 3000ms locks.
        assert!(sm
            .process_front_frame(3000, 0, 0.0, true)
            .triggered_alert
            .is_none());
        let d3 = sm.process_front_frame(6050, 0, 0.0, true);
        assert_eq!(d3.lock_status, LockStatus::LockedCheat);
        assert_eq!(d3.triggered_alert.unwrap().event_type, "NO_FACE_DETECTED");
    }

    #[test]
    fn multi_face_and_head_turn_hysteresis() {
        let mut sm = ProctorStateMachine::default();
        assert!(sm
            .process_front_frame(0, 2, 0.0, true)
            .triggered_alert
            .is_none());
        let d = sm.process_front_frame(1600, 2, 0.0, true);
        assert_eq!(d.lock_status, LockStatus::LockedCheat);
        assert_eq!(d.triggered_alert.unwrap().event_type, "MULTI_FACE_DETECTED");

        sm.reset_session();
        assert!(sm
            .process_front_frame(0, 1, 30.0, true)
            .triggered_alert
            .is_none());
        let d2 = sm.process_front_frame(2600, 1, -28.0, true);
        assert_eq!(d2.lock_status, LockStatus::LockedCheat);
        assert_eq!(
            d2.triggered_alert.unwrap().event_type,
            "HEAD_TURN_EXCESSIVE"
        );
    }

    #[test]
    fn back_camera_and_audio_vad_lock() {
        let mut sm = ProctorStateMachine::default();
        let d = sm.process_back_frame(1000, 1, true);
        assert_eq!(d.lock_status, LockStatus::LockedCheat);
        assert_eq!(
            d.triggered_alert.unwrap().event_type,
            "BACK_CAMERA_FACE_DETECTED"
        );

        sm.reset_session();
        assert!(sm
            .process_audio_vad(0, true, -20.0)
            .triggered_alert
            .is_none());
        let da = sm.process_audio_vad(2100, true, -18.0);
        assert_eq!(da.lock_status, LockStatus::LockedCheat);
        assert_eq!(da.triggered_alert.unwrap().event_type, "SUSPICIOUS_AUDIO");
    }

    #[test]
    fn third_violation_and_face_mismatch_trigger_permanent_lock() {
        let mut sm = ProctorStateMachine::default();

        // Violation 1 -> unlock ok
        sm.record_byod_violation(1, "APP_BACKGROUNDED", "Keluar aplikasi");
        assert_eq!(sm.lock_status(), LockStatus::LockedCheat);
        assert!(sm.mark_voice_passed());
        assert!(sm.complete_face_unlock(true).unlocked);

        // Violation 2 -> unlock ok
        sm.record_byod_violation(2, "WINDOW_FOCUS_LOST", "Fokus hilang");
        assert_eq!(sm.lock_status(), LockStatus::LockedCheat);
        assert!(sm.mark_voice_passed());
        assert!(sm.complete_face_unlock(true).unlocked);

        // Violation 3 -> PermanentLock!
        sm.record_byod_violation(3, "OVERLAY_DETECTED", "Overlay aktif");
        assert_eq!(sm.lock_status(), LockStatus::PermanentLock);
        assert!(!sm.mark_voice_passed());
        assert!(sm.unlock_with_supervisor_token(true).unlocked);

        // Face mismatch escalates immediately to PermanentLock
        sm.reset_session();
        sm.record_byod_violation(10, "NO_FACE_DETECTED", "Wajah hilang");
        assert!(sm.mark_voice_passed());
        let mismatch = sm.complete_face_unlock(false);
        assert!(!mismatch.unlocked);
        assert_eq!(mismatch.lock_status, LockStatus::PermanentLock);
        assert_eq!(
            mismatch.triggered_alert.unwrap().event_type,
            "FACE_MISMATCH_IMPOSTOR"
        );
    }

    #[test]
    fn remote_unlock_preserves_violation_count_and_periodic_mismatch_locks() {
        let mut sm = ProctorStateMachine::default();
        let mm = sm.record_periodic_face_mismatch(0.32, 0.60);
        assert_eq!(mm.lock_status, LockStatus::PermanentLock);
        assert_eq!(mm.violation_count, 1);
        assert_eq!(
            mm.triggered_alert.unwrap().event_type,
            "FACE_MISMATCH_IMPOSTOR"
        );

        let ul = sm.apply_remote_admin_unlock("admin_sman1", "Verified student ID card");
        assert!(ul.unlocked);
        assert_eq!(ul.lock_status, LockStatus::Active);
        assert_eq!(ul.violation_count, 1);
        assert_eq!(
            ul.triggered_alert.unwrap().event_type,
            "ADMIN_REMOTE_UNLOCK"
        );
    }
}

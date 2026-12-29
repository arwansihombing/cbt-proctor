pub mod db;
pub mod exam;
pub mod face;
pub mod proctor;
pub mod voice;

use crate::db::{ProctorDb, KV_LOCK_STATE, KV_SUPERVISOR_SECRET_HASH};
use crate::exam::{
    decrypt_exam_chunk, decrypt_exam_chunk_v2, decrypt_exam_payload, decrypt_local_blob,
    encrypt_local_blob, verify_supervisor_token,
};
use crate::face::{extract_y_plane_descriptor, verify_face};
use crate::proctor::{check_camera_luminance, LockStatus, ProctorStateMachine, TriggeredAlert};
use crate::voice::{verify_confession, verify_confession_lang};

use jni::objects::{JByteArray, JClass, JFloatArray, JString};
use jni::sys::{jboolean, jdouble, jfloat, jfloatArray, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use once_cell::sync::OnceCell;
use serde::Serialize;
use serde_json::json;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

struct CoreRuntime {
    db: ProctorDb,
    state_machine: ProctorStateMachine,
    supervisor_secret_hash: String,
}

static CORE: OnceCell<Mutex<CoreRuntime>> = OnceCell::new();

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn to_jstring(env: &mut JNIEnv<'_>, s: String) -> jstring {
    match env.new_string(s) {
        Ok(js) => js.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn json_err(msg: impl Into<String>) -> String {
    json!({ "ok": false, "error": msg.into() }).to_string()
}

fn read_jstring(env: &mut JNIEnv<'_>, js: &JString<'_>) -> Result<String, String> {
    env.get_string(js)
        .map(|s| s.into())
        .map_err(|e| format!("JNI get_string failed: {e}"))
}

fn read_byte_array(env: &JNIEnv<'_>, arr: &JByteArray<'_>) -> Result<Vec<u8>, String> {
    env.convert_byte_array(arr)
        .map_err(|e| format!("JNI convert_byte_array failed: {e}"))
}

fn read_float_array(env: &JNIEnv<'_>, arr: &JFloatArray<'_>) -> Result<Vec<f32>, String> {
    let len = env
        .get_array_length(arr)
        .map_err(|e| format!("JNI get_array_length failed: {e}"))? as usize;
    let mut buf = vec![0.0_f32; len];
    if len > 0 {
        env.get_float_array_region(arr, 0, &mut buf)
            .map_err(|e| format!("JNI get_float_array_region failed: {e}"))?;
    }
    Ok(buf)
}

fn with_core<T, F>(f: F) -> Result<T, String>
where
    F: FnOnce(&mut CoreRuntime) -> Result<T, String>,
{
    let cell = CORE
        .get()
        .ok_or_else(|| "proctor core not initialized; call nativeInit first".to_string())?;
    let mut guard = cell
        .lock()
        .map_err(|_| "proctor core mutex poisoned".to_string())?;
    f(&mut guard)
}

fn persist_alert_if_any(
    core: &CoreRuntime,
    timestamp_ms: i64,
    alert: Option<&TriggeredAlert>,
) -> Result<Option<i64>, String> {
    if let Some(a) = alert {
        let payload = json!({
            "message": a.message,
            "duration_ms": a.duration_ms,
            "violation_count": core.state_machine.violation_count(),
            "lock_status": core.state_machine.lock_status(),
        })
        .to_string();
        let row_id = core
            .db
            .insert_alert(timestamp_ms, &a.event_type, &a.severity, &payload)?;
        let state_json = json!({
            "lock_status": core.state_machine.lock_status(),
            "violation_count": core.state_machine.violation_count(),
            "voice_passed": core.state_machine.voice_passed(),
        })
        .to_string();
        let _ = core.db.set_kv(KV_LOCK_STATE, &state_json, timestamp_ms);
        return Ok(Some(row_id));
    }
    Ok(None)
}

#[derive(Serialize)]
struct LockStatePayload {
    ok: bool,
    lock_status: LockStatus,
    violation_count: u32,
    max_biometric_unlocks: u32,
    voice_passed: bool,
    has_local_face_key: bool,
    log_count: i64,
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeInit<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    db_path: JString<'local>,
    supervisor_secret_hash: JString<'local>,
) -> jstring {
    let path = match read_jstring(&mut env, &db_path) {
        Ok(p) => p,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let secret_hash = match read_jstring(&mut env, &supervisor_secret_hash) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let init_res = if let Some(cell) = CORE.get() {
        let mut guard = match cell.lock() {
            Ok(g) => g,
            Err(_) => return to_jstring(&mut env, json_err("mutex poisoned")),
        };
        if !secret_hash.trim().is_empty() {
            guard.supervisor_secret_hash = secret_hash.clone();
            let _ = guard
                .db
                .set_kv(KV_SUPERVISOR_SECRET_HASH, &secret_hash, now_ms());
        }
        Ok(json!({ "ok": true, "reinitialized": true, "log_count": guard.db.count_logs().unwrap_or(0) }).to_string())
    } else {
        ProctorDb::open(&path).map(|db| {
            let stored_hash = if !secret_hash.trim().is_empty() {
                let _ = db.set_kv(KV_SUPERVISOR_SECRET_HASH, &secret_hash, now_ms());
                secret_hash
            } else {
                db.get_kv(KV_SUPERVISOR_SECRET_HASH)
                    .unwrap_or(None)
                    .unwrap_or_default()
            };
            let count = db.count_logs().unwrap_or(0);
            let runtime = CoreRuntime {
                db,
                state_machine: ProctorStateMachine::default(),
                supervisor_secret_hash: stored_hash,
            };
            let _ = CORE.set(Mutex::new(runtime));
            json!({ "ok": true, "reinitialized": false, "log_count": count }).to_string()
        })
    };

    let out = init_res.unwrap_or_else(json_err);
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeCheckLuminance<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    y_plane: JByteArray<'local>,
    width: jint,
    height: jint,
) -> jstring {
    let out = match read_byte_array(&env, &y_plane) {
        Ok(bytes) => {
            let res = check_camera_luminance(&bytes, width.max(0) as usize, height.max(0) as usize);
            serde_json::to_string(&res).unwrap_or_else(|e| json_err(e.to_string()))
        }
        Err(e) => json_err(e),
    };
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeProcessFrontFrame<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    timestamp_ms: jlong,
    face_count: jint,
    head_yaw_deg: jfloat,
    y_plane: JByteArray<'local>,
    width: jint,
    height: jint,
) -> jstring {
    let bytes = match read_byte_array(&env, &y_plane) {
        Ok(b) => b,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let lum = check_camera_luminance(&bytes, width.max(0) as usize, height.max(0) as usize);

    let out = with_core(|core| {
        let decision = core.state_machine.process_front_frame(
            timestamp_ms,
            face_count,
            head_yaw_deg,
            lum.is_valid,
        );
        let alert_row_id =
            persist_alert_if_any(core, timestamp_ms, decision.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "decision": decision,
            "luminance": lum,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeProcessBackFrame<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    timestamp_ms: jlong,
    face_count: jint,
    y_plane: JByteArray<'local>,
    width: jint,
    height: jint,
) -> jstring {
    let bytes = match read_byte_array(&env, &y_plane) {
        Ok(b) => b,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let lum = check_camera_luminance(&bytes, width.max(0) as usize, height.max(0) as usize);

    let out = with_core(|core| {
        let decision =
            core.state_machine
                .process_back_frame(timestamp_ms, face_count, lum.is_valid);
        let alert_row_id =
            persist_alert_if_any(core, timestamp_ms, decision.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "decision": decision,
            "luminance": lum,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeProcessAudioVad<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    timestamp_ms: jlong,
    is_speech: jboolean,
    rms_db: jfloat,
) -> jstring {
    let speaking = is_speech == JNI_TRUE;
    let out = with_core(|core| {
        let decision = core
            .state_machine
            .process_audio_vad(timestamp_ms, speaking, rms_db);
        let alert_row_id =
            persist_alert_if_any(core, timestamp_ms, decision.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "decision": decision,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeRecordByodViolation<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    timestamp_ms: jlong,
    event_type: JString<'local>,
    detail: JString<'local>,
) -> jstring {
    let evt = match read_jstring(&mut env, &event_type) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let det = match read_jstring(&mut env, &detail) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let decision = core
            .state_machine
            .record_byod_violation(timestamp_ms, &evt, &det);
        let alert_row_id =
            persist_alert_if_any(core, timestamp_ms, decision.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "decision": decision,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeVerifyConfession<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    spoken_text: JString<'local>,
    threshold: jdouble,
) -> jstring {
    let text = match read_jstring(&mut env, &spoken_text) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let thresh_opt = if threshold > 0.0 {
        Some(threshold)
    } else {
        None
    };
    let res = verify_confession(&text, thresh_opt);

    let out = with_core(|core| {
        if res.matched {
            core.state_machine.mark_voice_passed();
        }
        Ok(json!({
            "ok": true,
            "result": res,
            "lock_status": core.state_machine.lock_status(),
            "voice_passed": core.state_machine.voice_passed(),
        })
        .to_string())
    })
    .unwrap_or_else(|_| {
        // Allow pure check even before DB init (useful for diagnostics).
        json!({ "ok": true, "result": res }).to_string()
    });

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeSaveLocalFaceKey<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    embedding: JFloatArray<'local>,
) -> jboolean {
    let vec = match read_float_array(&env, &embedding) {
        Ok(v) => v,
        Err(_) => return JNI_FALSE,
    };
    let ok = with_core(|core| {
        core.db.save_local_face_key(&vec, now_ms())?;
        Ok(())
    })
    .is_ok();
    if ok {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeVerifyLocalFace<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    candidate_embedding: JFloatArray<'local>,
    threshold: jfloat,
) -> jstring {
    let candidate = match read_float_array(&env, &candidate_embedding) {
        Ok(v) => v,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let stored = core
            .db
            .load_local_face_key()?
            .ok_or_else(|| "local_face_key belum tersimpan".to_string())?;
        let face_res = verify_face(&stored, &candidate, threshold)?;
        let unlock = core.state_machine.complete_face_unlock(face_res.matched);
        let alert_row_id = persist_alert_if_any(core, now_ms(), unlock.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "face_result": face_res,
            "unlock": unlock,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeExtractFaceDescriptor<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    y_plane: JByteArray<'local>,
    width: jint,
    height: jint,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
) -> jfloatArray {
    let bytes = match read_byte_array(&env, &y_plane) {
        Ok(b) => b,
        Err(_) => return std::ptr::null_mut(),
    };
    let desc = match extract_y_plane_descriptor(
        &bytes,
        width.max(0) as usize,
        height.max(0) as usize,
        left.max(0) as usize,
        top.max(0) as usize,
        right.max(0) as usize,
        bottom.max(0) as usize,
    ) {
        Ok(d) => d,
        Err(_) => return std::ptr::null_mut(),
    };

    let out_arr = match env.new_float_array(desc.len() as i32) {
        Ok(a) => a,
        Err(_) => return std::ptr::null_mut(),
    };
    if env.set_float_array_region(&out_arr, 0, &desc).is_err() {
        return std::ptr::null_mut();
    }
    out_arr.into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeVerifySupervisorToken<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    token: JString<'local>,
) -> jstring {
    let raw_token = match read_jstring(&mut env, &token) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let valid = verify_supervisor_token(&raw_token, &core.supervisor_secret_hash);
        let unlock = core.state_machine.unlock_with_supervisor_token(valid);
        let alert_row_id = persist_alert_if_any(core, now_ms(), unlock.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "valid": valid,
            "unlock": unlock,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeGetLockState<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let out = with_core(|core| {
        let has_key = core.db.load_local_face_key()?.is_some();
        let payload = LockStatePayload {
            ok: true,
            lock_status: core.state_machine.lock_status(),
            violation_count: core.state_machine.violation_count(),
            max_biometric_unlocks: core.state_machine.max_biometric_unlocks(),
            voice_passed: core.state_machine.voice_passed(),
            has_local_face_key: has_key,
            log_count: core.db.count_logs()?,
        };
        serde_json::to_string(&payload).map_err(|e| format!("serialize lock state failed: {e}"))
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeGetUnsyncedAlerts<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    limit: jint,
) -> jstring {
    let out = with_core(|core| {
        let alerts = core.db.get_unsynced_alerts(limit.max(1) as usize)?;
        serde_json::to_string(&alerts).map_err(|e| format!("serialize alerts failed: {e}"))
    })
    .unwrap_or_else(|_| "[]".to_string());

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeMarkAlertsSynced<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    ids_json: JString<'local>,
) -> jint {
    let raw = match read_jstring(&mut env, &ids_json) {
        Ok(s) => s,
        Err(_) => return -1,
    };
    let ids: Vec<i64> = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return -1,
    };
    with_core(|core| core.db.mark_alerts_synced(&ids))
        .map(|n| n as jint)
        .unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeStoreEncryptedExam<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    exam_id: JString<'local>,
    ciphertext_b64: JString<'local>,
    nonce_b64: JString<'local>,
    api_key: JString<'local>,
    salt: JString<'local>,
) -> jstring {
    let eid = match read_jstring(&mut env, &exam_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let ct = match read_jstring(&mut env, &ciphertext_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let nonce = match read_jstring(&mut env, &nonce_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let key = match read_jstring(&mut env, &api_key) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let salt_str = match read_jstring(&mut env, &salt) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let plain_json = decrypt_exam_payload(&ct, &nonce, &key, &salt_str)?;
        let local_blob = encrypt_local_blob(&plain_json, &key)?;
        core.db.save_exam_blob(&eid, &local_blob, now_ms())?;
        Ok(json!({ "ok": true, "exam_id": eid, "exam_json": plain_json }).to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeLoadExamJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    exam_id: JString<'local>,
    api_key: JString<'local>,
) -> jstring {
    let eid = match read_jstring(&mut env, &exam_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let key = match read_jstring(&mut env, &api_key) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let blob = core
            .db
            .load_exam_blob(&eid)?
            .ok_or_else(|| format!("exam_id={eid} tidak ditemukan di cache lokal"))?;
        let plain_json = decrypt_local_blob(&blob, &key)?;
        Ok(json!({ "ok": true, "exam_id": eid, "exam_json": plain_json }).to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeSaveExamAnswer<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    question_id: JString<'local>,
    answer_value: JString<'local>,
    timestamp_ms: jlong,
) -> jboolean {
    let qid = match read_jstring(&mut env, &question_id) {
        Ok(s) => s,
        Err(_) => return JNI_FALSE,
    };
    let val = match read_jstring(&mut env, &answer_value) {
        Ok(s) => s,
        Err(_) => return JNI_FALSE,
    };

    let ok = with_core(|core| core.db.save_answer(&qid, &val, timestamp_ms)).is_ok();
    if ok {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeGetUnsyncedAnswers<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let out = with_core(|core| {
        let answers = core.db.get_unsynced_answers()?;
        serde_json::to_string(&answers).map_err(|e| format!("serialize answers failed: {e}"))
    })
    .unwrap_or_else(|_| "[]".to_string());

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeMarkAnswersSynced<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    question_ids_json: JString<'local>,
) -> jint {
    let raw = match read_jstring(&mut env, &question_ids_json) {
        Ok(s) => s,
        Err(_) => return -1,
    };
    let qids: Vec<String> = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return -1,
    };
    with_core(|core| core.db.mark_answers_synced(&qids))
        .map(|n| n as jint)
        .unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeResetSession<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    supervisor_secret_hash: JString<'local>,
) -> jstring {
    let secret_hash = match read_jstring(&mut env, &supervisor_secret_hash) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        core.db.clear_session_data()?;
        core.state_machine.reset_session();
        if !secret_hash.trim().is_empty() {
            core.supervisor_secret_hash = secret_hash.clone();
            core.db
                .set_kv(KV_SUPERVISOR_SECRET_HASH, &secret_hash, now_ms())?;
        }
        Ok(json!({ "ok": true, "lock_status": core.state_machine.lock_status() }).to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeStoreEncryptedChunk<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    exam_id: JString<'local>,
    chunk_index: jint,
    ciphertext_b64: JString<'local>,
    nonce_b64: JString<'local>,
    api_key: JString<'local>,
    salt: JString<'local>,
) -> jstring {
    let eid = match read_jstring(&mut env, &exam_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let ct = match read_jstring(&mut env, &ciphertext_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let nonce = match read_jstring(&mut env, &nonce_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let key = match read_jstring(&mut env, &api_key) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let salt_str = match read_jstring(&mut env, &salt) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let plain_json = decrypt_exam_chunk(&ct, &nonce, &key, &salt_str)?;
        let local_blob = encrypt_local_blob(&plain_json, &key)?;
        core.db
            .save_exam_chunk_blob(&eid, chunk_index.max(0) as i64, &local_blob, now_ms())?;
        Ok(json!({ "ok": true, "exam_id": eid, "chunk_index": chunk_index, "chunk_json": plain_json }).to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeLoadChunkJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    exam_id: JString<'local>,
    chunk_index: jint,
    api_key: JString<'local>,
) -> jstring {
    let eid = match read_jstring(&mut env, &exam_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let key = match read_jstring(&mut env, &api_key) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let blob = core
            .db
            .load_exam_chunk_blob(&eid, chunk_index.max(0) as i64)?
            .ok_or_else(|| format!("chunk {chunk_index} belum tercache lokal"))?;
        let plain_json = decrypt_local_blob(&blob, &key)?;
        Ok(json!({ "ok": true, "exam_id": eid, "chunk_index": chunk_index, "chunk_json": plain_json }).to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

// ===================== v2.1.0 JNI Exports (T2, T5, T18, T19) =====================

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeStoreEncryptedChunkV2<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    exam_id: JString<'local>,
    chunk_index: jint,
    ciphertext_b64: JString<'local>,
    nonce_b64: JString<'local>,
    aad_b64: JString<'local>,
    session_dek_b64: JString<'local>,
) -> jstring {
    let eid = match read_jstring(&mut env, &exam_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let ct = match read_jstring(&mut env, &ciphertext_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let nonce = match read_jstring(&mut env, &nonce_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let aad = match read_jstring(&mut env, &aad_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let dek = match read_jstring(&mut env, &session_dek_b64) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let plain_json = decrypt_exam_chunk_v2(&ct, &nonce, &aad, &dek)?;
        let local_blob = encrypt_local_blob(&plain_json, &dek)?;
        core.db
            .save_exam_chunk_blob(&eid, chunk_index.max(0) as i64, &local_blob, now_ms())?;
        Ok(json!({ "ok": true, "exam_id": eid, "chunk_index": chunk_index, "chunk_json": plain_json }).to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeClearExamChunkCache<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    exam_id: JString<'local>,
    chunk_index: jint,
) -> jboolean {
    let eid = match read_jstring(&mut env, &exam_id) {
        Ok(s) => s,
        Err(_) => return JNI_FALSE,
    };
    let ok = with_core(|core| {
        if chunk_index < 0 {
            core.db.clear_exam_chunks(&eid)?;
        } else {
            core.db.clear_exam_chunk(&eid, chunk_index as i64)?;
        }
        Ok(())
    })
    .is_ok();
    if ok {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeVerifyPeriodicFace<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    stored_embedding: JFloatArray<'local>,
    candidate_embedding: JFloatArray<'local>,
    threshold: jfloat,
) -> jstring {
    let stored = match read_float_array(&env, &stored_embedding) {
        Ok(v) => v,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let candidate = match read_float_array(&env, &candidate_embedding) {
        Ok(v) => v,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let face_res = verify_face(&stored, &candidate, threshold)?;
        if !face_res.matched {
            let decision = core
                .state_machine
                .record_periodic_face_mismatch(face_res.similarity, face_res.threshold);
            let alert_row_id =
                persist_alert_if_any(core, now_ms(), decision.triggered_alert.as_ref())?;
            Ok(json!({
                "ok": true,
                "face_result": face_res,
                "decision": decision,
                "alert_row_id": alert_row_id,
            })
            .to_string())
        } else {
            Ok(json!({
                "ok": true,
                "face_result": face_res,
                "lock_status": core.state_machine.lock_status(),
            })
            .to_string())
        }
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeVerifyUnlockFaceDirect<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    stored_embedding: JFloatArray<'local>,
    candidate_embedding: JFloatArray<'local>,
    threshold: jfloat,
) -> jstring {
    let stored = match read_float_array(&env, &stored_embedding) {
        Ok(v) => v,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let candidate = match read_float_array(&env, &candidate_embedding) {
        Ok(v) => v,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let face_res = verify_face(&stored, &candidate, threshold)?;
        let unlock = core.state_machine.complete_face_unlock(face_res.matched);
        let alert_row_id = persist_alert_if_any(core, now_ms(), unlock.triggered_alert.as_ref())?;
        Ok(json!({
            "ok": true,
            "face_result": face_res,
            "unlock": unlock,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeApplyRemoteAdminUnlock<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    actor_id: JString<'local>,
    reason: JString<'local>,
) -> jstring {
    let actor = match read_jstring(&mut env, &actor_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let why = match read_jstring(&mut env, &reason) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };

    let out = with_core(|core| {
        let ts = now_ms();
        let unlock = core.state_machine.apply_remote_admin_unlock(&actor, &why);
        let alert_row_id = persist_alert_if_any(core, ts, unlock.triggered_alert.as_ref())?;
        let state_json = json!({
            "lock_status": core.state_machine.lock_status(),
            "violation_count": core.state_machine.violation_count(),
            "voice_passed": core.state_machine.voice_passed(),
        })
        .to_string();
        let _ = core.db.set_kv(KV_LOCK_STATE, &state_json, ts);
        Ok(json!({
            "ok": true,
            "unlock": unlock,
            "alert_row_id": alert_row_id,
        })
        .to_string())
    })
    .unwrap_or_else(json_err);

    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_proctor_exam_ProctorBridge_nativeVerifyConfessionLang<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    spoken_text: JString<'local>,
    lang: JString<'local>,
    threshold: jdouble,
) -> jstring {
    let text = match read_jstring(&mut env, &spoken_text) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let lang_str = match read_jstring(&mut env, &lang) {
        Ok(s) => s,
        Err(e) => return to_jstring(&mut env, json_err(e)),
    };
    let thresh_opt = if threshold > 0.0 {
        Some(threshold)
    } else {
        None
    };
    let res = verify_confession_lang(&text, &lang_str, thresh_opt);

    let out = with_core(|core| {
        if res.matched {
            core.state_machine.mark_voice_passed();
        }
        Ok(json!({
            "ok": true,
            "result": res,
            "lock_status": core.state_machine.lock_status(),
            "voice_passed": core.state_machine.voice_passed(),
        })
        .to_string())
    })
    .unwrap_or_else(|_| json!({ "ok": true, "result": res }).to_string());

    to_jstring(&mut env, out)
}

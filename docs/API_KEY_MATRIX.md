# API Key Matrix — 4 Directions

| Direction | Header | Key format | Owner | Scope | Endpoint examples |
|---|---|---|---|---|---|
| LMS → CBT | `X-LMS-Api-Key` | `lms_sched_<tenant>_<year>` | School (tenant) | `lms:schedule:read`, `lms:data:push` | `GET /api/v1/lms/schedules` |
| CBT → LMS | `lms_integration_key` (stored on CBT) | `lms_int_<tenant>_<year>` | School (tenant) | `lms:data:pull`, `lms:question_bank:pull` | `POST /api/v1/admin/schools/:id/lms/sync` |
| Teacher → CBT | `X-Teacher-Api-Key` | `guru_live_<slug>` | Teacher | `teacher:exam:*`, `teacher:question_bank:*` | `GET/POST /api/v1/teacher/exams` |
| Teacher → LMS | personal LMS token (BYOK) | (LMS's own format) | Teacher | (LMS decides) | `POST /api/v1/teacher/lms/pull-questions` (uses token) |
| Proctor → CBT | `X-Api-Key` | `proctor_<tenant>` | Proctor | `proctor:alert:*`, `proctor:unlock:*` | `POST /api/v1/proctor/alerts/sync` |
| Admin → CBT | `X-Admin-Key` | `admin_<tenant>` | Admin | `admin:*` | `/api/v1/admin/*` |
| APK → CBT | `X-Api-Key` | `sch_live_<tenant>_<year>` | School | `exam:session:*`, `exam:chunk:*` | `/api/v1/exam/*` |

**Scopes for LMS → CBT**: `lms:schedule:read` only. Reject any other scope with 403.
**Scopes for Teacher → CBT**: `teacher:exam:read`, `teacher:exam:write`, `teacher:question_bank:read`, `teacher:question_bank:write`, `teacher:ai_keys:*`.
**All keys**: argon2id hash + prefix (first 12 chars) + rotate/revoke + audit log + rate limit 60 rpm.

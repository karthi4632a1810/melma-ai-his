use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::AuthUser,
    db::{extract_client_meta, write_audit_log_ctx},
    error::{ApiEnvelope, AppError, AppResult},
    export::{
        build_patient_discharge_report_pdf, build_patient_lab_report_pdf, render_export,
    },
    his::ist_now_string,
    AppState,
};

const SUPPORTED_FORMATS: &[&str] = &["pdf", "html", "docx", "xlsx", "csv", "json", "txt", "xml"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/reports", get(list_stored_reports))
        .route("/api/v1/reports/lab/:order_id", get(fetch_and_store_lab_report))
        .route("/api/v1/reports/discharge/:ip_id", get(fetch_and_store_discharge_report))
        .route("/api/v1/reports/:id/preview", get(preview_stored_report))
        .route("/api/v1/reports/:id/download", get(download_stored_report))
}

#[derive(Debug, Deserialize)]
pub struct LabReportQuery {
    #[serde(default)]
    pub is_culture: Option<bool>,
    #[serde(default)]
    pub uhid: Option<String>,
    #[serde(default)]
    pub ip_no: Option<String>,
    #[serde(default)]
    pub patient_name: Option<String>,
    #[serde(default)]
    pub refresh: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct DischargeReportQuery {
    #[serde(default)]
    pub uhid: Option<String>,
    #[serde(default)]
    pub ip_no: Option<String>,
    #[serde(default)]
    pub patient_name: Option<String>,
    #[serde(default)]
    pub refresh: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct ReportFormatQuery {
    #[serde(default)]
    pub format: Option<String>,
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn sanitize_filename_token(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    cleaned
        .split('_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_")
        .chars()
        .take(48)
        .collect()
}

fn safe_id_digits(raw: &str, field: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 24 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::Validation(format!("Invalid {field} identifier.")));
    }
    Ok(trimmed.to_string())
}

fn build_lab_report_html(payload: &Value) -> String {
    let info = payload.get("patient").cloned().unwrap_or(json!({}));
    let order_id = payload.get("order_id").and_then(|v| v.as_str()).unwrap_or("");
    let status = payload.get("status").and_then(|v| v.as_str()).unwrap_or("Available");
    let analytes = payload
        .get("analytes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let culture_notes = payload
        .get("culture_notes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let fetched_at = payload
        .get("fetched_at_ist")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let p_name = info.get("patient_name").and_then(|v| v.as_str()).unwrap_or("—");
    let uhid = info.get("uhid").and_then(|v| v.as_str()).unwrap_or("—");
    let ip_no = info.get("ip_no").and_then(|v| v.as_str()).unwrap_or("—");
    let age_gender = info.get("age_gender").and_then(|v| v.as_str()).unwrap_or("—");
    let dept = info.get("department").and_then(|v| v.as_str()).unwrap_or("—");
    let doctor = info.get("doctor").and_then(|v| v.as_str()).unwrap_or("—");

    let mut rows_html = String::new();
    for a in &analytes {
        let section = html_escape(a.get("section").and_then(|v| v.as_str()).unwrap_or(""));
        let test = html_escape(a.get("test").and_then(|v| v.as_str()).unwrap_or(""));
        let val = html_escape(a.get("value").and_then(|v| v.as_str()).unwrap_or(""));
        let unit = html_escape(a.get("unit").and_then(|v| v.as_str()).unwrap_or(""));
        let ref_range = html_escape(a.get("reference_range").and_then(|v| v.as_str()).unwrap_or("—"));
        let flag = a.get("flag").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
        let res_dt = html_escape(a.get("result_date").and_then(|v| v.as_str()).unwrap_or(""));
        let (flag_html, row_cls) = match flag.as_str() {
            "high" => ("<span class=\"badge high\">HIGH</span>", " class=\"flag-high\""),
            "low" => ("<span class=\"badge low\">LOW</span>", " class=\"flag-low\""),
            "normal" => ("<span class=\"badge ok\">NORMAL</span>", ""),
            _ => ("<span class=\"muted\">—</span>", ""),
        };
        rows_html.push_str(&format!(
            "<tr{row_cls}><td>{section}</td><td class=\"strong\">{test}</td><td class=\"mono\">{val} {unit}</td><td>{ref_range}</td><td>{flag_html}</td><td class=\"muted\">{res_dt}</td></tr>"
        ));
    }

    let notes_html = if culture_notes.is_empty() {
        String::new()
    } else {
        let items: String = culture_notes
            .iter()
            .filter_map(|v| v.as_str())
            .map(|n| format!("<li>{}</li>", html_escape(n)))
            .collect();
        format!("<section class=\"notes\"><h3>Microbiology / Culture Notes</h3><ul>{items}</ul></section>")
    };

    let body_content = if analytes.is_empty() {
        "<div class=\"empty\">No finalized analyte values are recorded yet for this order.</div>".to_string()
    } else {
        format!(
            "<table><thead><tr><th>Section</th><th>Investigation</th><th>Result</th><th>Reference Range</th><th>Status</th><th>Date</th></tr></thead><tbody>{rows_html}</tbody></table>"
        )
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<title>Laboratory Report #{oid}</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; color: #0f172a; margin: 0; padding: 24px; background: #ffffff; font-size: 13px; line-height: 1.45; }}
  .header {{ display: flex; justify-content: space-between; align-items: flex-start; border-bottom: 2px solid #0e7c86; padding-bottom: 12px; margin-bottom: 16px; gap: 16px; }}
  .brand {{ font-size: 17px; font-weight: 700; color: #0f2a3d; }}
  .sub {{ font-size: 11px; color: #475569; margin-top: 2px; }}
  .pill {{ display: inline-block; padding: 3px 10px; border-radius: 999px; font-size: 11px; font-weight: 700; background: #e6f4f5; color: #0e7c86; }}
  .grid {{ display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px 16px; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 10px; padding: 12px 14px; margin-bottom: 16px; }}
  .lbl {{ font-size: 10px; text-transform: uppercase; letter-spacing: 0.06em; color: #64748b; font-weight: 700; }}
  .val {{ font-weight: 600; color: #0f172a; margin-top: 1px; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 12.5px; }}
  th {{ text-align: left; padding: 8px 10px; background: #0f2a3d; color: #ffffff; font-size: 11px; text-transform: uppercase; letter-spacing: 0.04em; }}
  td {{ padding: 8px 10px; border-bottom: 1px solid #e2e8f0; vertical-align: top; }}
  tr.flag-high {{ background: #fef2f2; }}
  tr.flag-low {{ background: #fffbeb; }}
  .strong {{ font-weight: 600; }}
  .mono {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-weight: 600; }}
  .muted {{ color: #64748b; }}
  .badge {{ display: inline-block; padding: 2px 7px; border-radius: 999px; font-size: 10px; font-weight: 700; }}
  .badge.high {{ background: #fee2e2; color: #b91c1c; }}
  .badge.low {{ background: #fef3c7; color: #b45309; }}
  .badge.ok {{ background: #dcfce7; color: #166534; }}
  .notes {{ margin-top: 16px; padding: 12px 14px; background: #f8fafc; border-left: 3px solid #0e7c86; border-radius: 6px; }}
  .notes h3 {{ margin: 0 0 6px; font-size: 12.5px; }}
  .empty {{ padding: 24px; text-align: center; color: #64748b; background: #f8fafc; border: 1px dashed #cbd5e1; border-radius: 10px; }}
  .footer {{ margin-top: 20px; padding-top: 10px; border-top: 1px solid #e2e8f0; font-size: 10.5px; color: #64748b; display: flex; justify-content: space-between; }}
</style>
</head>
<body>
  <div class="header">
    <div>
      <div class="brand">Adhiparasakthi Hospitals (MAPIMS) — Laboratory Report</div>
      <div class="sub">Source: AOSTA HIS (stored securely in application vault) · Order #{oid}</div>
    </div>
    <span class="pill">{status}</span>
  </div>
  <div class="grid">
    <div><div class="lbl">Patient</div><div class="val">{p_name}</div></div>
    <div><div class="lbl">UHID / IP No</div><div class="val">{uhid} / {ip_no}</div></div>
    <div><div class="lbl">Age / Gender</div><div class="val">{age_gender}</div></div>
    <div><div class="lbl">Department</div><div class="val">{dept}</div></div>
    <div><div class="lbl">Doctor</div><div class="val">{doctor}</div></div>
    <div><div class="lbl">Snapshot (IST)</div><div class="val">{fetched_at}</div></div>
  </div>
  {body_content}
  {notes_html}
  <div class="footer">
    <span>Melma AI · Read-Only Clinical Report Preview</span>
    <span>Stored in MinIO / S3 Object Storage</span>
  </div>
</body>
</html>"#,
        oid = html_escape(order_id),
        status = html_escape(status),
        p_name = html_escape(p_name),
        uhid = html_escape(uhid),
        ip_no = html_escape(ip_no),
        age_gender = html_escape(age_gender),
        dept = html_escape(dept),
        doctor = html_escape(doctor),
        fetched_at = html_escape(fetched_at),
    )
}

fn build_discharge_report_html(payload: &Value) -> String {
    let info = payload.get("patient").cloned().unwrap_or(json!({}));
    let ds = payload.get("discharge_summary").cloned().unwrap_or(json!({}));
    let fetched_at = payload
        .get("fetched_at_ist")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let p_name = info.get("patient_name").and_then(|v| v.as_str()).unwrap_or("—");
    let uhid = info.get("uhid").and_then(|v| v.as_str()).unwrap_or("—");
    let ip_no = ds.get("ip_no").and_then(|v| v.as_str()).or_else(|| info.get("ip_no").and_then(|v| v.as_str())).unwrap_or("—");
    let adm_dt = ds.get("admission_date").and_then(|v| v.as_str()).unwrap_or("—");
    let dis_dt = ds.get("discharge_date").and_then(|v| v.as_str()).unwrap_or("—");
    let is_signed = ds.get("is_signed").and_then(|v| v.as_bool()).unwrap_or(false);
    let diag = ds.get("final_diagnosis").and_then(|v| v.as_str()).unwrap_or("");
    let proc_s = ds.get("major_procedure").and_then(|v| v.as_str()).unwrap_or("");
    let meds = ds.get("medications").and_then(|v| v.as_str()).unwrap_or("");
    let raw_sanitized = ds.get("summary_html_sanitized").and_then(|v| v.as_str()).unwrap_or("");
    let safe_body = ammonia::clean(raw_sanitized);

    let section_html = |title: &str, val: &str| {
        if val.trim().is_empty() {
            String::new()
        } else {
            format!("<section class=\"box\"><h3>{title}</h3><p>{}</p></section>", html_escape(val))
        }
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<title>Discharge Summary {ip_no}</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; color: #0f172a; margin: 0; padding: 24px; background: #ffffff; font-size: 13px; line-height: 1.5; }}
  .header {{ display: flex; justify-content: space-between; align-items: flex-start; border-bottom: 2px solid #0e7c86; padding-bottom: 12px; margin-bottom: 16px; gap: 16px; }}
  .brand {{ font-size: 17px; font-weight: 700; color: #0f2a3d; }}
  .sub {{ font-size: 11px; color: #475569; margin-top: 2px; }}
  .pill {{ display: inline-block; padding: 3px 10px; border-radius: 999px; font-size: 11px; font-weight: 700; background: {badge_bg}; color: {badge_fg}; }}
  .grid {{ display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px 16px; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 10px; padding: 12px 14px; margin-bottom: 16px; }}
  .lbl {{ font-size: 10px; text-transform: uppercase; letter-spacing: 0.06em; color: #64748b; font-weight: 700; }}
  .val {{ font-weight: 600; color: #0f172a; margin-top: 1px; }}
  .box {{ border: 1px solid #e2e8f0; border-left: 3px solid #0e7c86; border-radius: 8px; padding: 10px 14px; margin-bottom: 12px; background: #ffffff; }}
  .box h3 {{ margin: 0 0 4px; font-size: 11.5px; text-transform: uppercase; letter-spacing: 0.05em; color: #0e7c86; }}
  .box p {{ margin: 0; white-space: pre-wrap; }}
  .narrative {{ border: 1px solid #e2e8f0; border-radius: 10px; padding: 14px 16px; background: #fcfdfd; margin-top: 12px; }}
  .narrative h3 {{ margin: 0 0 8px; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; color: #0f2a3d; }}
  .footer {{ margin-top: 20px; padding-top: 10px; border-top: 1px solid #e2e8f0; font-size: 10.5px; color: #64748b; display: flex; justify-content: space-between; }}
</style>
</head>
<body>
  <div class="header">
    <div>
      <div class="brand">Adhiparasakthi Hospitals (MAPIMS) — Discharge Summary</div>
      <div class="sub">Source: AOSTA HIS (stored securely in application vault) · IP {ip_no_esc}</div>
    </div>
    <span class="pill">{sign_label}</span>
  </div>
  <div class="grid">
    <div><div class="lbl">Patient</div><div class="val">{p_name_esc}</div></div>
    <div><div class="lbl">UHID</div><div class="val">{uhid_esc}</div></div>
    <div><div class="lbl">IP Number</div><div class="val">{ip_no_esc}</div></div>
    <div><div class="lbl">Admission Date</div><div class="val">{adm_esc}</div></div>
    <div><div class="lbl">Discharge Date</div><div class="val">{dis_esc}</div></div>
    <div><div class="lbl">Snapshot (IST)</div><div class="val">{fetched_esc}</div></div>
  </div>
  {diag_box}
  {proc_box}
  {meds_box}
  {narrative_box}
  <div class="footer">
    <span>Melma AI · Read-Only Clinical Discharge Preview</span>
    <span>Stored in MinIO / S3 Object Storage</span>
  </div>
</body>
</html>"#,
        badge_bg = if is_signed { "#dcfce7" } else { "#fef3c7" },
        badge_fg = if is_signed { "#166534" } else { "#b45309" },
        sign_label = if is_signed { "Signed" } else { "Draft / Unsigned" },
        p_name_esc = html_escape(p_name),
        uhid_esc = html_escape(uhid),
        ip_no_esc = html_escape(ip_no),
        adm_esc = html_escape(adm_dt),
        dis_esc = html_escape(dis_dt),
        fetched_esc = html_escape(fetched_at),
        diag_box = section_html("Final Diagnosis", diag),
        proc_box = section_html("Major Procedures", proc_s),
        meds_box = section_html("Discharge Medications", meds),
        narrative_box = if safe_body.trim().is_empty() {
            String::new()
        } else {
            format!("<section class=\"narrative\"><h3>Clinical Summary</h3><div>{safe_body}</div></section>")
        },
    )
}

async fn list_stored_reports(
    State(state): State<AppState>,
    user: AuthUser,
) -> AppResult<Json<ApiEnvelope<Vec<Value>>>> {
    if !user.role.can_access_clinical_data() {
        return Err(AppError::Forbidden("Not authorized to list stored reports.".into()));
    }
    let rows: Vec<(Uuid, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, String, i64, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, report_kind, order_id, ip_id, ip_no, uhid, patient_name, title, size_bytes, updated_at
            FROM stored_reports
            ORDER BY updated_at DESC
            LIMIT 50
            "#,
        )
        .fetch_all(&state.db)
        .await?;

    let items = rows
        .into_iter()
        .filter(|r| {
            if r.1 == "lab" {
                user.role.can_access_lab_results()
            } else {
                user.role.can_access_discharge_summary()
            }
        })
        .map(|r| {
            json!({
                "report_id": r.0,
                "report_kind": r.1,
                "order_id": r.2,
                "ip_id": r.3,
                "ip_no": r.4,
                "uhid": r.5,
                "patient_name": r.6,
                "title": r.7,
                "size_bytes": r.8,
                "preview_url": format!("/api/v1/reports/{}/preview", r.0),
                "download_base_url": format!("/api/v1/reports/{}/download", r.0),
                "formats": SUPPORTED_FORMATS,
                "storage_backend": "minio-s3",
                "updated_at": r.9
            })
        })
        .collect();
    Ok(ApiEnvelope::ok(items))
}

async fn fetch_and_store_lab_report(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(order_id): Path<String>,
    Query(q): Query<LabReportQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_lab_results() {
        return Err(AppError::Forbidden("Not authorized to view laboratory reports.".into()));
    }
    let oid = safe_id_digits(&order_id, "order_id")?;
    let is_culture = q.is_culture.unwrap_or(false);
    let refresh = q.refresh.unwrap_or(false);
    let (ip, ua) = extract_client_meta(&headers);

    if !refresh {
        let existing: Option<(Uuid, String, String, i64, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
            "SELECT id, title, object_key_json, size_bytes, sha256_hex, updated_at FROM stored_reports WHERE report_kind = 'lab' AND order_id = $1 LIMIT 1",
        )
        .bind(&oid)
        .fetch_optional(&state.db)
        .await?;

        if let Some((id, title, json_key, size_bytes, sha, updated_at)) = existing {
            if let Ok(json_bytes) = state.storage.get_object(&json_key).await {
                if let Ok(payload) = serde_json::from_slice::<Value>(&json_bytes) {
                    return Ok(ApiEnvelope::ok(json!({
                        "report_id": id,
                        "report_kind": "lab",
                        "order_id": oid,
                        "title": title,
                        "cached": true,
                        "storage_backend": "minio-s3",
                        "sha256_hex": sha,
                        "size_bytes": size_bytes,
                        "updated_at": updated_at,
                        "preview_url": format!("/api/v1/reports/{id}/preview"),
                        "preview_pdf_url": format!("/api/v1/reports/{id}/preview?format=pdf"),
                        "preview_html_url": format!("/api/v1/reports/{id}/preview?format=html"),
                        "download_base_url": format!("/api/v1/reports/{id}/download"),
                        "formats": SUPPORTED_FORMATS,
                        "payload": payload
                    })));
                }
            }
        }
    }

    // Fetch live from AOSTA HIS server-side (never exposes external URL to browser)
    let report = state.his.get_detailed_lab_report(&oid, is_culture).await?;

    // Optional patient metadata enrichment when UHID is known
    let mut patient_info = json!({
        "patient_name": q.patient_name.as_deref().unwrap_or(""),
        "uhid": q.uhid.as_deref().unwrap_or(""),
        "ip_no": q.ip_no.as_deref().unwrap_or(""),
        "age_gender": "",
        "department": "",
        "doctor": ""
    });
    if let Some(uhid_s) = q.uhid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(prof) = state.his.get_patient_profile(uhid_s, None, false, false, false).await {
            let latest_ip = prof.active_admission.as_ref().or_else(|| prof.ip_history.first());
            patient_info = json!({
                "patient_name": prof.patient_name,
                "uhid": prof.uhid,
                "ip_no": q.ip_no.as_deref().filter(|s| !s.is_empty()).or_else(|| latest_ip.map(|a| a.ip_no.as_str())).unwrap_or(""),
                "age_gender": format!("{} / {}", prof.age, prof.gender),
                "department": latest_ip.map(|a| a.department.as_str()).unwrap_or(""),
                "doctor": latest_ip.map(|a| a.doctor.as_str()).unwrap_or("")
            });
        }
    }

    let fetched_at_ist = ist_now_string();
    let analytes_json: Vec<Value> = report
        .analytes
        .iter()
        .map(|a| serde_json::to_value(a).unwrap_or(Value::Null))
        .collect();

    let payload = json!({
        "report_kind": "lab",
        "order_id": oid,
        "is_culture": is_culture,
        "status": report.status,
        "source": "AOSTA HIS",
        "fetched_at_ist": fetched_at_ist,
        "patient": patient_info,
        "analytes": analytes_json,
        "culture_notes": report.culture_notes
    });

    let pdf_bytes = build_patient_lab_report_pdf(&payload["patient"], &analytes_json, None);
    let json_bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| AppError::Internal(format!("Failed serializing lab report JSON: {e}")))?;
    let html_bytes = build_lab_report_html(&payload).into_bytes();

    state.storage.ensure_bucket().await;
    let key_pdf = format!("reports/lab/{oid}/report.pdf");
    let key_json = format!("reports/lab/{oid}/report.json");
    let key_html = format!("reports/lab/{oid}/report.html");
    let sha = state.storage.put_object(&key_pdf, &pdf_bytes, "application/pdf").await?;
    state.storage.put_object(&key_json, &json_bytes, "application/json; charset=utf-8").await?;
    state.storage.put_object(&key_html, &html_bytes, "text/html; charset=utf-8").await?;

    let p_name = payload["patient"]["patient_name"].as_str().filter(|s| !s.is_empty());
    let uhid_val = payload["patient"]["uhid"].as_str().filter(|s| !s.is_empty());
    let ip_val = payload["patient"]["ip_no"].as_str().filter(|s| !s.is_empty());
    let title = match p_name {
        Some(n) => format!("Lab Report #{oid} — {n}"),
        None => format!("Lab Report #{oid}"),
    };

    let (id, updated_at): (Uuid, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        r#"
        INSERT INTO stored_reports (
          report_kind, order_id, ip_no, uhid, patient_name, is_culture, title,
          object_key_pdf, object_key_json, object_key_html, sha256_hex, size_bytes, fetched_by
        )
        VALUES ('lab', $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
        ON CONFLICT (report_kind, order_id) WHERE report_kind = 'lab' AND order_id IS NOT NULL
        DO UPDATE SET
          title = EXCLUDED.title,
          ip_no = COALESCE(EXCLUDED.ip_no, stored_reports.ip_no),
          uhid = COALESCE(EXCLUDED.uhid, stored_reports.uhid),
          patient_name = COALESCE(EXCLUDED.patient_name, stored_reports.patient_name),
          is_culture = EXCLUDED.is_culture,
          object_key_pdf = EXCLUDED.object_key_pdf,
          object_key_json = EXCLUDED.object_key_json,
          object_key_html = EXCLUDED.object_key_html,
          sha256_hex = EXCLUDED.sha256_hex,
          size_bytes = EXCLUDED.size_bytes,
          fetched_by = EXCLUDED.fetched_by,
          updated_at = NOW()
        RETURNING id, updated_at
        "#,
    )
    .bind(&oid)
    .bind(ip_val)
    .bind(uhid_val)
    .bind(p_name)
    .bind(is_culture)
    .bind(&title)
    .bind(&key_pdf)
    .bind(&key_json)
    .bind(&key_html)
    .bind(&sha)
    .bind(pdf_bytes.len() as i64)
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;

    write_audit_log_ctx(
        &state.db,
        Some(user.id),
        Some(user.role.as_str()),
        "report.lab_stored_s3",
        "stored_reports",
        Some(&id.to_string()),
        uhid_val,
        true,
        "success",
        json!({ "order_id": oid, "analytes": analytes_json.len(), "size_bytes": pdf_bytes.len() }),
        ip.as_deref(),
        ua.as_deref(),
    )
    .await;

    Ok(ApiEnvelope::ok(json!({
        "report_id": id,
        "report_kind": "lab",
        "order_id": oid,
        "title": title,
        "cached": false,
        "storage_backend": "minio-s3",
        "sha256_hex": sha,
        "size_bytes": pdf_bytes.len(),
        "updated_at": updated_at,
        "preview_url": format!("/api/v1/reports/{id}/preview"),
        "preview_pdf_url": format!("/api/v1/reports/{id}/preview?format=pdf"),
        "preview_html_url": format!("/api/v1/reports/{id}/preview?format=html"),
        "download_base_url": format!("/api/v1/reports/{id}/download"),
        "formats": SUPPORTED_FORMATS,
        "payload": payload
    })))
}

async fn fetch_and_store_discharge_report(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(ip_id): Path<String>,
    Query(q): Query<DischargeReportQuery>,
) -> AppResult<Json<ApiEnvelope<Value>>> {
    if !user.role.can_access_discharge_summary() {
        return Err(AppError::Forbidden("Not authorized to view discharge summaries.".into()));
    }
    let clean_ip_id = safe_id_digits(&ip_id, "ip_id")?;
    let refresh = q.refresh.unwrap_or(false);
    let (ip, ua) = extract_client_meta(&headers);

    if !refresh {
        let existing: Option<(Uuid, String, String, i64, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
            "SELECT id, title, object_key_json, size_bytes, sha256_hex, updated_at FROM stored_reports WHERE report_kind = 'discharge' AND ip_id = $1 LIMIT 1",
        )
        .bind(&clean_ip_id)
        .fetch_optional(&state.db)
        .await?;

        if let Some((id, title, json_key, size_bytes, sha, updated_at)) = existing {
            if let Ok(json_bytes) = state.storage.get_object(&json_key).await {
                if let Ok(payload) = serde_json::from_slice::<Value>(&json_bytes) {
                    return Ok(ApiEnvelope::ok(json!({
                        "report_id": id,
                        "report_kind": "discharge",
                        "ip_id": clean_ip_id,
                        "title": title,
                        "cached": true,
                        "storage_backend": "minio-s3",
                        "sha256_hex": sha,
                        "size_bytes": size_bytes,
                        "updated_at": updated_at,
                        "preview_url": format!("/api/v1/reports/{id}/preview"),
                        "preview_pdf_url": format!("/api/v1/reports/{id}/preview?format=pdf"),
                        "preview_html_url": format!("/api/v1/reports/{id}/preview?format=html"),
                        "download_base_url": format!("/api/v1/reports/{id}/download"),
                        "formats": SUPPORTED_FORMATS,
                        "payload": payload
                    })));
                }
            }
        }
    }

    let lookup = q
        .ip_no
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| q.uhid.as_deref().filter(|s| !s.trim().is_empty()))
        .or_else(|| q.patient_name.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or(&clean_ip_id);

    let summaries = state.his.get_discharge_summaries(lookup, None).await?;
    let ds = summaries
        .into_iter()
        .find(|s| s.ip_id == clean_ip_id)
        .ok_or_else(|| AppError::NotFound("Discharge summary not found in AOSTA HIS.".into()))?;

    let patient_info = json!({
        "patient_name": ds.patient_name,
        "uhid": ds.reg_no,
        "ip_no": ds.ip_no,
        "admission_date": ds.admission_date,
        "discharge_date": ds.discharge_date
    });
    let ds_json = json!({
        "ip_id": ds.ip_id,
        "ip_no": ds.ip_no,
        "reg_no": ds.reg_no,
        "patient_name": ds.patient_name,
        "admission_date": ds.admission_date,
        "discharge_date": ds.discharge_date,
        "is_signed": ds.is_signed,
        "signed_date": ds.signed_date,
        "final_diagnosis": ds.final_diagnosis,
        "major_procedure": ds.major_procedure,
        "medications": ds.medications,
        "summary_html_sanitized": ds.summary_html_sanitized,
        "summary_text": ds.summary_text,
        "height": ds.height,
        "weight": ds.weight,
        "review_date": ds.review_date,
        "summary_available": ds.summary_available
    });

    let payload = json!({
        "report_kind": "discharge",
        "ip_id": clean_ip_id,
        "source": "AOSTA HIS",
        "fetched_at_ist": ist_now_string(),
        "patient": patient_info,
        "discharge_summary": ds_json
    });

    let pdf_bytes = build_patient_discharge_report_pdf(&payload["patient"], Some(&payload["discharge_summary"]), None);
    let json_bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| AppError::Internal(format!("Failed serializing discharge JSON: {e}")))?;
    let html_bytes = build_discharge_report_html(&payload).into_bytes();

    state.storage.ensure_bucket().await;
    let key_pdf = format!("reports/discharge/{clean_ip_id}/report.pdf");
    let key_json = format!("reports/discharge/{clean_ip_id}/report.json");
    let key_html = format!("reports/discharge/{clean_ip_id}/report.html");
    let sha = state.storage.put_object(&key_pdf, &pdf_bytes, "application/pdf").await?;
    state.storage.put_object(&key_json, &json_bytes, "application/json; charset=utf-8").await?;
    state.storage.put_object(&key_html, &html_bytes, "text/html; charset=utf-8").await?;

    let title = format!("Discharge Summary — {} ({})", ds.patient_name, ds.ip_no);

    let (id, updated_at): (Uuid, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        r#"
        INSERT INTO stored_reports (
          report_kind, ip_id, ip_no, uhid, patient_name, title,
          object_key_pdf, object_key_json, object_key_html, sha256_hex, size_bytes, fetched_by
        )
        VALUES ('discharge', $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
        ON CONFLICT (report_kind, ip_id) WHERE report_kind = 'discharge' AND ip_id IS NOT NULL
        DO UPDATE SET
          title = EXCLUDED.title,
          ip_no = EXCLUDED.ip_no,
          uhid = EXCLUDED.uhid,
          patient_name = EXCLUDED.patient_name,
          object_key_pdf = EXCLUDED.object_key_pdf,
          object_key_json = EXCLUDED.object_key_json,
          object_key_html = EXCLUDED.object_key_html,
          sha256_hex = EXCLUDED.sha256_hex,
          size_bytes = EXCLUDED.size_bytes,
          fetched_by = EXCLUDED.fetched_by,
          updated_at = NOW()
        RETURNING id, updated_at
        "#,
    )
    .bind(&clean_ip_id)
    .bind(&ds.ip_no)
    .bind(&ds.reg_no)
    .bind(&ds.patient_name)
    .bind(&title)
    .bind(&key_pdf)
    .bind(&key_json)
    .bind(&key_html)
    .bind(&sha)
    .bind(pdf_bytes.len() as i64)
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;

    write_audit_log_ctx(
        &state.db,
        Some(user.id),
        Some(user.role.as_str()),
        "report.discharge_stored_s3",
        "stored_reports",
        Some(&id.to_string()),
        Some(&ds.reg_no),
        true,
        "success",
        json!({ "ip_id": clean_ip_id, "ip_no": ds.ip_no, "size_bytes": pdf_bytes.len() }),
        ip.as_deref(),
        ua.as_deref(),
    )
    .await;

    Ok(ApiEnvelope::ok(json!({
        "report_id": id,
        "report_kind": "discharge",
        "ip_id": clean_ip_id,
        "title": title,
        "cached": false,
        "storage_backend": "minio-s3",
        "sha256_hex": sha,
        "size_bytes": pdf_bytes.len(),
        "updated_at": updated_at,
        "preview_url": format!("/api/v1/reports/{id}/preview"),
        "preview_pdf_url": format!("/api/v1/reports/{id}/preview?format=pdf"),
        "preview_html_url": format!("/api/v1/reports/{id}/preview?format=html"),
        "download_base_url": format!("/api/v1/reports/{id}/download"),
        "formats": SUPPORTED_FORMATS,
        "payload": payload
    })))
}

async fn load_authorized_report_row(
    state: &AppState,
    user: &AuthUser,
    id: Uuid,
) -> AppResult<(String, String, Option<String>, Option<String>, String, String, String)> {
    let row: Option<(String, String, Option<String>, Option<String>, String, String, String)> = sqlx::query_as(
        "SELECT report_kind, title, order_id, ip_no, object_key_pdf, object_key_json, object_key_html FROM stored_reports WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let r = row.ok_or_else(|| AppError::NotFound("Stored report not found.".into()))?;
    if r.0 == "lab" && !user.role.can_access_lab_results() {
        return Err(AppError::Forbidden("Not authorized to view laboratory reports.".into()));
    }
    if r.0 == "discharge" && !user.role.can_access_discharge_summary() {
        return Err(AppError::Forbidden("Not authorized to view discharge summaries.".into()));
    }
    Ok(r)
}

async fn preview_stored_report(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Query(q): Query<ReportFormatQuery>,
) -> Result<Response, AppError> {
    let (kind, title, order_id, ip_no, key_pdf, _key_json, key_html) =
        load_authorized_report_row(&state, &user, id).await?;
    let fmt = q.format.as_deref().unwrap_or("html").trim().to_ascii_lowercase();
    let stem = sanitize_filename_token(&format!(
        "{}_{}",
        if kind == "lab" { "Lab_Report" } else { "Discharge_Summary" },
        order_id.as_deref().or(ip_no.as_deref()).unwrap_or(&title)
    ));

    if fmt == "pdf" {
        let bytes = state.storage.get_object(&key_pdf).await?;
        Ok((
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/pdf".to_string()),
                (header::CONTENT_DISPOSITION, format!("inline; filename=\"{stem}.pdf\"")),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'self'; frame-ancestors 'self';".to_string(),
                ),
                (header::X_FRAME_OPTIONS, "SAMEORIGIN".to_string()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
            bytes,
        )
            .into_response())
    } else {
        let bytes = state.storage.get_object(&key_html).await?;
        Ok((
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; frame-ancestors 'self';".to_string(),
                ),
                (header::X_FRAME_OPTIONS, "SAMEORIGIN".to_string()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
            bytes,
        )
            .into_response())
    }
}

async fn download_stored_report(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Query(q): Query<ReportFormatQuery>,
) -> Result<Response, AppError> {
    let (ip, ua) = extract_client_meta(&headers);
    let (kind, title, order_id, ip_no, key_pdf, key_json, key_html) =
        load_authorized_report_row(&state, &user, id).await?;
    let fmt = q.format.as_deref().unwrap_or("pdf").trim().to_ascii_lowercase();
    let stem = sanitize_filename_token(&format!(
        "{}_{}",
        if kind == "lab" { "Lab_Report" } else { "Discharge_Summary" },
        order_id.as_deref().or(ip_no.as_deref()).unwrap_or(&title)
    ));

    let (filename, content_type, bytes) = match fmt.as_str() {
        "pdf" => (
            format!("{stem}.pdf"),
            "application/pdf".to_string(),
            state.storage.get_object(&key_pdf).await?,
        ),
        "html" | "htm" => (
            format!("{stem}.html"),
            "text/html; charset=utf-8".to_string(),
            state.storage.get_object(&key_html).await?,
        ),
        "json" => (
            format!("{stem}.json"),
            "application/json; charset=utf-8".to_string(),
            state.storage.get_object(&key_json).await?,
        ),
        other => {
            let json_bytes = state.storage.get_object(&key_json).await?;
            let payload: Value = serde_json::from_slice(&json_bytes)
                .map_err(|_| AppError::Internal("Corrupted stored report JSON.".into()))?;
            let rows: Vec<Value> = if kind == "lab" {
                let p = &payload["patient"];
                let arr = payload["analytes"].as_array().cloned().unwrap_or_default();
                if arr.is_empty() {
                    vec![json!({
                        "Order ID": payload["order_id"],
                        "Patient": p["patient_name"],
                        "UHID": p["uhid"],
                        "Status": payload["status"],
                        "Note": "No finalized analyte values recorded yet."
                    })]
                } else {
                    arr.into_iter()
                        .map(|a| {
                            json!({
                                "Section": a["section"],
                                "Test": a["test"],
                                "Value": a["value"],
                                "Unit": a["unit"],
                                "Reference Range": a["reference_range"],
                                "Flag": a["flag"],
                                "Result Date": a["result_date"],
                                "Patient": p["patient_name"],
                                "UHID": p["uhid"],
                                "Order ID": payload["order_id"]
                            })
                        })
                        .collect()
                }
            } else {
                let ds = &payload["discharge_summary"];
                vec![
                    json!({ "Field": "Patient Name", "Value": ds["patient_name"] }),
                    json!({ "Field": "UHID", "Value": ds["reg_no"] }),
                    json!({ "Field": "IP Number", "Value": ds["ip_no"] }),
                    json!({ "Field": "Admission Date", "Value": ds["admission_date"] }),
                    json!({ "Field": "Discharge Date", "Value": ds["discharge_date"] }),
                    json!({ "Field": "Signed", "Value": if ds["is_signed"].as_bool().unwrap_or(false) { "Yes" } else { "No (Draft)" } }),
                    json!({ "Field": "Final Diagnosis", "Value": ds["final_diagnosis"] }),
                    json!({ "Field": "Major Procedure", "Value": ds["major_procedure"] }),
                    json!({ "Field": "Medications", "Value": ds["medications"] }),
                    json!({ "Field": "Clinical Summary", "Value": ds["summary_text"] }),
                ]
            };
            let rendered = render_export(&rows, other, &stem, None, None, None)?;
            (rendered.filename, rendered.content_type, rendered.bytes)
        }
    };

    write_audit_log_ctx(
        &state.db,
        Some(user.id),
        Some(user.role.as_str()),
        "report.downloaded",
        "stored_reports",
        Some(&id.to_string()),
        None,
        true,
        "success",
        json!({ "format": fmt, "filename": filename, "size_bytes": bytes.len() }),
        ip.as_deref(),
        ua.as_deref(),
    )
    .await;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        bytes,
    )
        .into_response())
}

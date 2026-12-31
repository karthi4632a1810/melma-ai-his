use std::io::{Cursor, Write};

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

use crate::{
    error::{AppError, AppResult},
    his::ist_now_string,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnSpec {
    pub source: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub date_format: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExportRequest {
    pub format: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<Uuid>,
    #[serde(default)]
    pub result_numbers: Vec<usize>,
    #[serde(default)]
    pub rows: Option<Vec<Value>>,
    #[serde(default)]
    pub columns: Option<Vec<Value>>, // accepts strings OR ColumnSpec objects
    #[serde(default)]
    pub date_format: Option<String>,
    #[serde(default)]
    pub include_answers: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportResultMeta {
    pub export_id: Uuid,
    pub filename: String,
    pub format: String,
    pub content_type: String,
    pub row_count: usize,
    pub size_bytes: usize,
    pub columns: Vec<String>,
    pub preview_rows: Vec<Value>,
    pub download_url: String,
    pub date_format_applied: Option<String>,
}

pub struct RenderedExport {
    pub filename: String,
    pub format: String,
    pub content_type: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub json_rows: Vec<Value>,
    pub bytes: Vec<u8>,
}

/// Normalizes format aliases: word/doc/docs -> docx, excel -> xlsx, text/plain -> txt.
pub fn normalize_format(raw: &str) -> AppResult<(&'static str, &'static str, &'static str)> {
    match raw.trim().to_ascii_lowercase().trim_start_matches('.') {
        "pdf" => Ok(("pdf", "pdf", "application/pdf")),
        "xlsx" | "excel" | "xls" => Ok((
            "xlsx",
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        )),
        "docx" | "word" | "doc" | "docs" => Ok((
            "docx",
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        )),
        "csv" => Ok(("csv", "csv", "text/csv; charset=utf-8")),
        "json" => Ok(("json", "json", "application/json; charset=utf-8")),
        "txt" | "text" | "plain" | "plaintext" => Ok(("txt", "txt", "text/plain; charset=utf-8")),
        "xml" => Ok(("xml", "xml", "application/xml; charset=utf-8")),
        "png" | "image" | "img" | "jpg" | "jpeg" => Ok(("png", "png", "image/png")),
        other => Err(AppError::Validation(format!(
            "Unsupported export format '{other}'. Supported formats: pdf, png (image), xlsx (excel), docx (word/docs), csv, json, txt, xml."
        ))),
    }
}

/// Resolves human-friendly aliases or custom token patterns to a chrono strftime string.
/// Supported user tokens: YYYY, YY, MMMM, MMM, MM, M, DD, D, HH, H, hh, h, mm, ss, A/a, dddd, ddd.
pub fn resolve_date_pattern(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let low = trimmed.to_ascii_lowercase();
    match low.as_str() {
        "india" | "indian" | "in" | "india_date" => return "%d-%m-%Y".into(),
        "india_slash" => return "%d/%m/%Y".into(),
        "india_short" | "india_2y" | "short_year" | "two_digit_year" | "2_digit_year" => {
            return "%d-%m-%y".into()
        }
        "india_time" | "india_12h" | "india_ampm" => return "%d-%m-%Y %I:%M %p".into(),
        "india_24h" => return "%d-%m-%Y %H:%M".into(),
        "india_short_time" => return "%d-%m-%y %I:%M %p".into(),
        "iso" | "ymd" | "year-month-day" => return "%Y-%m-%d".into(),
        "iso_time" | "ymd_time" | "year-month-day time" | "year-month-day_time" => {
            return "%Y-%m-%d %H:%M".into()
        }
        "day_time" | "day and time" | "day_and_time" | "day only and time" => {
            return "%d %H:%M".into()
        }
        "day_12h" | "day and 12h time" => return "%d %I:%M %p".into(),
        "time" | "time_only" | "time only" => return "%H:%M".into(),
        "time_12h" => return "%I:%M %p".into(),
        "month_year" => return "%b %Y".into(),
        "year_2digit" | "last_two_year" | "yy" => return "%y".into(),
        "year" | "yyyy" => return "%Y".into(),
        _ => {}
    }

    // If already contains chrono '%' specifiers, keep them verbatim.
    if trimmed.contains('%') {
        return trimmed.to_string();
    }

    // Translate case-sensitive common tokens (longest first to avoid partial clashes).
    static TOKEN_RE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(
            r"YYYY|yyyy|YY|yy|MMMM|mmmm|MMM|mmm|dddd|ddd|MM|DD|dd|HH|hh|mm|ss|M|D|H|h|A|a",
        )
        .unwrap()
    });
    TOKEN_RE
        .replace_all(trimmed, |caps: &regex::Captures| {
            let m = &caps[0];
            match m {
                "YYYY" | "yyyy" => "%Y",
                "YY" | "yy" => "%y",
                "MMMM" | "mmmm" => "%B",
                "MMM" | "mmm" => "%b",
                "dddd" => "%A",
                "ddd" => "%a",
                "MM" => "%m",
                "M" => "%-m",
                "DD" | "dd" => "%d",
                "D" => "%-d",
                "HH" => "%H",
                "H" => "%-H",
                "hh" => "%I",
                "h" => "%-I",
                "mm" => "%M",
                "ss" => "%S",
                "A" | "a" => "%p",
                _ => "",
            }
            .to_string()
        })
        .into_owned()
}

pub fn parse_his_datetime(raw: &str) -> Option<(NaiveDateTime, bool)> {
    let s = raw.trim();
    if s.is_empty() || s.len() < 8 || s.len() > 40 {
        return None;
    }
    // Skip plain numbers / UHIDs / phones / IP numbers.
    if s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    // RFC3339 / ISO with timezone offset
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some((dt.naive_local(), true));
    }

    // Full datetime formats (true = input had time component)
    let dt_formats = [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%d-%m-%Y %H:%M:%S",
        "%d-%m-%Y %H:%M",
        "%d/%m/%Y %H:%M:%S",
        "%d/%m/%Y %H:%M",
        "%d-%m-%Y %I:%M:%S %p",
        "%d-%m-%Y %I:%M %p",
        "%d/%m/%Y %I:%M:%S %p",
        "%d/%m/%Y %I:%M %p",
        "%d-%m-%y %H:%M",
        "%d/%m/%y %H:%M",
        "%d-%m-%y %I:%M %p",
        "%d/%m/%y %I:%M %p",
        "%m/%d/%Y %H:%M:%S",
        "%m/%d/%Y %H:%M",
        "%m/%d/%Y %I:%M:%S %p",
        "%m/%d/%Y %I:%M %p",
        "%d %b %Y %H:%M",
        "%d %b %Y %I:%M %p",
    ];
    for fmt in dt_formats {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some((dt, true));
        }
    }

    // Date-only formats
    let d_formats = [
        "%Y-%m-%d",
        "%d-%m-%Y",
        "%d/%m/%Y",
        "%d-%m-%y",
        "%d/%m/%y",
        "%d %b %Y",
        "%d %B %Y",
        "%m/%d/%Y",
    ];
    for fmt in d_formats {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some((d.and_time(NaiveTime::from_hms_opt(0, 0, 0)?), false));
        }
    }

    None
}

pub fn format_date_value(raw: &str, pattern: &str) -> String {
    if pattern.trim().is_empty() {
        return raw.to_string();
    }
    let Some((dt, _has_time)) = parse_his_datetime(raw) else {
        return raw.to_string();
    };
    let strftime = resolve_date_pattern(pattern);
    let formatted = dt.format(&strftime).to_string();
    // Preserve clean lowercase am/pm if user literally asked for lowercase 'a' token
    if pattern.contains(" a") && !pattern.contains(" A") {
        formatted.replace(" AM", " am").replace(" PM", " pm")
    } else {
        formatted
    }
}

fn is_likely_date_column(col: &str) -> bool {
    let low = col.to_ascii_lowercase();
    low.contains("date")
        || low.contains("time")
        || low.ends_with("_dt")
        || low.contains("discharg")
        || low.contains("admiss")
        || low.contains("admitt")
        || low.contains("visit")
        || low.contains("created_at")
}

/// Flattens any structured AI card into table rows suitable for custom exporting.
pub fn extract_rows_from_card(card: &Value) -> Vec<Value> {
    let ctype = card.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let data = card.get("data");
    match (ctype, data) {
        (_, Some(Value::Array(arr))) => arr.clone(),
        ("patient_profile", Some(Value::Object(obj))) => {
            vec![json!({
                "uhid": obj.get("uhid").cloned().unwrap_or(json!("")),
                "patient_name": obj.get("patient_name").cloned().unwrap_or(json!("")),
                "age": obj.get("age").cloned().unwrap_or(json!("")),
                "gender": obj.get("gender").cloned().unwrap_or(json!("")),
                "patient_type": obj.get("patient_type").or_else(|| obj.get("classification")).cloned().unwrap_or(json!("")),
                "currently_admitted": obj.get("currently_admitted").cloned().unwrap_or(json!(false)),
                "op_visits": obj.get("op_history").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
                "ip_admissions": obj.get("ip_history").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
                "lab_orders": obj.get("lab_orders").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
            })]
        }
        ("lab_results" | "lab_detail", Some(Value::Object(obj))) => obj
            .get("results")
            .or_else(|| obj.get("analytes"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        ("op_stats", Some(Value::Object(obj))) => {
            if let Some(arr) = obj.get("by_department").and_then(|v| v.as_array()) {
                if !arr.is_empty() {
                    return arr.clone();
                }
            }
            vec![Value::Object(obj.clone())]
        }
        ("ip_census", Some(Value::Object(obj))) => {
            if let Some(arr) = obj.get("rows").and_then(|v| v.as_array()) {
                if !arr.is_empty() {
                    return arr.clone();
                }
            }
            obj.get("totals").map(|t| vec![t.clone()]).unwrap_or_default()
        }
        ("pharmacy_sales", Some(Value::Object(obj))) => obj
            .get("by_store")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_else(|| obj.get("totals").map(|t| vec![t.clone()]).unwrap_or_default()),
        ("billing_stats", Some(Value::Object(obj))) => {
            let mut rows = Vec::new();
            for key in ["op_billing", "ip_billing", "advances", "concessions_and_refunds"] {
                if let Some(Value::Object(sub)) = obj.get(key) {
                    let mut m = serde_json::Map::new();
                    m.insert("section".into(), json!(key));
                    for (k, v) in sub {
                        m.insert(k.clone(), v.clone());
                    }
                    rows.push(Value::Object(m));
                }
            }
            rows
        }
        ("chart", Some(Value::Object(obj))) => {
            let labels = obj.get("labels").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let values = obj.get("values").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            labels
                .into_iter()
                .zip(values.into_iter())
                .map(|(l, v)| json!({ "label": l, "value": v }))
                .collect()
        }
        (_, Some(Value::Object(obj))) => vec![Value::Object(obj.clone())],
        _ => Vec::new(),
    }
}

/// Resolves human column requests like "UHID", "PATIENT", "Discharged" against actual JSON keys.
fn resolve_source_key(row: &serde_json::Map<String, Value>, requested: &str) -> Option<String> {
    if row.contains_key(requested) {
        return Some(requested.to_string());
    }
    let norm = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let req_n = norm(requested);
    for k in row.keys() {
        if norm(k) == req_n {
            return Some(k.clone());
        }
    }
    let aliases: &[(&[&str], &[&str])] = &[
        (&["uhid", "uhis", "regno", "registrationno", "patientid"], &["reg_no", "uhid", "patient_id"]),
        (&["patient", "patientname", "name", "patname"], &["patient_name", "name"]),
        (&["ip", "ipno", "ipnumber", "admissionno"], &["ip_no", "ip_id"]),
        (&["discharged", "dischargedate", "dischargedat", "dischdt", "ddate"], &["discharge_date", "discharge_dt"]),
        (&["admitted", "admissiondate", "admitdate", "admdate", "admdt"], &["admission_date", "admission_dt"]),
        (&["dept", "department"], &["department", "dept"]),
        (&["doc", "doctor", "consultant"], &["doctor", "consultant", "consulting_doctor"]),
        (&["bed", "bedno"], &["bed_no", "bed"]),
        (&["ward", "wardname"], &["ward", "ward_name"]),
        (&["sex", "gender"], &["gender", "sex"]),
        (&["visit", "visitdate"], &["visit_date"]),
        (&["result", "val", "value"], &["value", "result"]),
        (&["test", "testname", "procedure"], &["test", "procedure_name"]),
        (&["ref", "reference", "refrange", "referencerange"], &["reference_range"]),
        (&["status", "flag"], &["flag", "status"]),
        (&["type", "dischargetype", "visittype"], &["discharge_type", "visit_type", "classification"]),
    ];
    for (names, targets) in aliases {
        if names.iter().any(|a| *a == req_n) {
            for t in *targets {
                if row.contains_key(*t) {
                    return Some((*t).to_string());
                }
            }
        }
    }
    // Partial contains fallback
    for k in row.keys() {
        let kn = norm(k);
        if kn.contains(&req_n) || (!req_n.is_empty() && req_n.contains(&kn)) {
            return Some(k.clone());
        }
    }
    None
}

fn parse_column_specs(raw_cols: Option<&Vec<Value>>) -> Vec<ColumnSpec> {
    let Some(list) = raw_cols else {
        return Vec::new();
    };
    let mut specs = Vec::new();
    for item in list {
        match item {
            Value::String(s) if !s.trim().is_empty() => {
                specs.push(ColumnSpec {
                    source: s.trim().to_string(),
                    label: None,
                    date_format: None,
                });
            }
            Value::Object(_) => {
                if let Ok(mut spec) = serde_json::from_value::<ColumnSpec>(item.clone()) {
                    if !spec.source.trim().is_empty() {
                        spec.source = spec.source.trim().to_string();
                        specs.push(spec);
                    }
                }
            }
            _ => {}
        }
    }
    specs
}

fn value_to_display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => if *b { "Yes".into() } else { "No".into() },
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn humanize_header(col: &str) -> String {
    col.split('_')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let low = w.to_ascii_lowercase();
            match low.as_str() {
                "uhid" | "ip" | "op" | "id" | "no" | "tat" | "gst" | "po" | "grn" | "mrp" => {
                    low.to_ascii_uppercase()
                }
                _ => {
                    let mut chars = w.chars();
                    match chars.next() {
                        None => String::new(),
                        Some(c) => c.to_ascii_uppercase().to_string() + chars.as_str(),
                    }
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_filename_base(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let collapsed = clean.split('_').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("_");
    if collapsed.is_empty() {
        "aph_export".into()
    } else {
        collapsed.chars().take(64).collect()
    }
}

pub fn render_export(
    raw_rows: &[Value],
    format_raw: &str,
    title: &str,
    raw_cols: Option<&Vec<Value>>,
    global_date_fmt: Option<&str>,
    answers_text: Option<&str>,
) -> AppResult<RenderedExport> {
    let (fmt, ext, content_type) = normalize_format(format_raw)?;
    let specs = parse_column_specs(raw_cols);

    // Collect ordered union of keys from rows if user did not specify custom columns.
    let mut auto_keys: Vec<String> = Vec::new();
    for r in raw_rows {
        if let Some(obj) = r.as_object() {
            for k in obj.keys() {
                if !auto_keys.contains(k) {
                    auto_keys.push(k.clone());
                }
            }
        }
    }

    let col_defs: Vec<(String, String, Option<String>)> = if !specs.is_empty() {
        specs
            .into_iter()
            .map(|s| {
                let header = s
                    .label
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| {
                        if s.source.contains(' ') || s.source.chars().any(|c| c.is_ascii_uppercase()) {
                            s.source.clone()
                        } else {
                            humanize_header(&s.source)
                        }
                    });
                (s.source, header, s.date_format)
            })
            .collect()
    } else {
        auto_keys
            .into_iter()
            .map(|k| (k.clone(), humanize_header(&k), None))
            .collect()
    };

    let headers: Vec<String> = col_defs.iter().map(|(_, h, _)| h.clone()).collect();
    let global_df = global_date_fmt.map(str::trim).filter(|s| !s.is_empty());

    let mut rows: Vec<Vec<String>> = Vec::with_capacity(raw_rows.len());
    let mut json_rows: Vec<Value> = Vec::with_capacity(raw_rows.len());

    for r in raw_rows {
        let Some(obj) = r.as_object() else {
            continue;
        };
        let mut row_cells = Vec::with_capacity(col_defs.len());
        let mut json_obj = serde_json::Map::new();

        for (src, header, col_df) in &col_defs {
            let resolved_key = resolve_source_key(obj, src);
            let mut val_str = resolved_key
                .as_ref()
                .and_then(|k| obj.get(k))
                .map(value_to_display)
                .unwrap_or_default();

            let active_df = col_df
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let key_check = resolved_key.as_deref().unwrap_or(src);
                    if is_likely_date_column(key_check) || is_likely_date_column(header) {
                        global_df
                    } else {
                        None
                    }
                });

            if let Some(df) = active_df {
                val_str = format_date_value(&val_str, df);
            }

            json_obj.insert(header.clone(), Value::String(val_str.clone()));
            row_cells.push(val_str);
        }

        rows.push(row_cells);
        json_rows.push(Value::Object(json_obj));
    }

    let generated_ist = ist_now_string();
    let bytes = match fmt {
        "csv" => build_csv(&headers, &rows),
        "json" => build_json(title, &generated_ist, &headers, &json_rows, answers_text),
        "txt" => build_txt(title, &generated_ist, &headers, &rows, answers_text),
        "xml" => build_xml(title, &generated_ist, &headers, &rows, answers_text),
        "xlsx" => build_xlsx(title, &generated_ist, &headers, &rows)?,
        "docx" => build_docx(title, &generated_ist, &headers, &rows, answers_text)?,
        "pdf" => build_pdf(title, &generated_ist, &headers, &rows, answers_text),
        "png" => {
            let pdf = build_pdf(title, &generated_ist, &headers, &rows, answers_text);
            pdf_bytes_to_png(&pdf)?
        }
        _ => unreachable!(),
    };

    let filename = format!("{}.{}", sanitize_filename_base(title), ext);
    Ok(RenderedExport {
        filename,
        format: fmt.to_string(),
        content_type: content_type.to_string(),
        headers,
        rows,
        json_rows,
        bytes,
    })
}

/// Renders page 1 of a generated PDF into a crisp 180-DPI PNG via `pdftoppm` (poppler-utils)
/// so patient details, lab tables, and reports can be shared as exact, readable images
/// without sending PHI to external image-generation clouds or garbling digits.
pub fn pdf_bytes_to_png(pdf_bytes: &[u8]) -> AppResult<Vec<u8>> {
    let tmp_dir = std::env::temp_dir().join(format!("aph_exp_png_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|e| AppError::Internal(format!("Could not create temp dir for PNG export: {e}")))?;
    let pdf_path = tmp_dir.join("in.pdf");
    let out_prefix = tmp_dir.join("out");
    let out_png = tmp_dir.join("out.png");

    let res = (|| -> AppResult<Vec<u8>> {
        std::fs::write(&pdf_path, pdf_bytes)
            .map_err(|e| AppError::Internal(format!("Could not write temp PDF: {e}")))?;
        let status = std::process::Command::new("pdftoppm")
            .args([
                "-png",
                "-r",
                "180",
                "-f",
                "1",
                "-l",
                "1",
                "-singlefile",
                pdf_path.to_str().unwrap_or(""),
                out_prefix.to_str().unwrap_or(""),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| AppError::Internal(format!("pdftoppm not available for PNG rendering: {e}")))?;
        if !status.success() {
            return Err(AppError::Internal("pdftoppm failed rendering PDF to PNG.".into()));
        }
        std::fs::read(&out_png)
            .map_err(|e| AppError::Internal(format!("Could not read rendered PNG: {e}")))
    })();

    let _ = std::fs::remove_dir_all(&tmp_dir);
    res
}

/// Fetches numbered result cards (`#1`, `#2`, ...) from a conversation's stored AI messages.
pub async fn load_conversation_cards(
    pool: &PgPool,
    user_id: Uuid,
    conversation_id: Uuid,
) -> AppResult<(Vec<Value>, Vec<(String, String)>)> {
    let owns: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM ai_conversations WHERE id = $1 AND user_id = $2",
    )
    .bind(conversation_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    if owns.is_none() {
        return Err(AppError::Forbidden("Conversation not accessible.".into()));
    }

    let msgs: Vec<(String, String, Value)> = sqlx::query_as(
        "SELECT role, content, structured_cards FROM ai_messages WHERE conversation_id = $1 ORDER BY created_at ASC",
    )
    .bind(conversation_id)
    .fetch_all(pool)
    .await?;

    let mut cards = Vec::new();
    let mut qa = Vec::new();
    for (role, content, sc) in msgs {
        if !content.trim().is_empty() && (role == "user" || role == "assistant") {
            qa.push((role, content));
        }
        if let Value::Array(arr) = sc {
            for c in arr {
                if c.get("type").and_then(|v| v.as_str()) != Some("export_file") {
                    cards.push(c);
                }
            }
        }
    }
    Ok((cards, qa))
}

pub async fn store_export_file(
    pool: &PgPool,
    storage: &crate::storage::StorageClient,
    user_id: Uuid,
    conversation_id: Option<Uuid>,
    rendered: RenderedExport,
    date_format_applied: Option<String>,
    contains_phi: bool,
) -> AppResult<ExportResultMeta> {
    if rendered.bytes.len() > 10 * 1024 * 1024 {
        return Err(AppError::Validation("Export file exceeds 10 MB limit.".into()));
    }
    let id = Uuid::new_v4();
    let size_bytes = rendered.bytes.len();
    let row_count = rendered.rows.len();

    // Persist binary payload in RustFS/MinIO object storage rather than PostgreSQL BYTEA.
    let ext = rendered
        .filename
        .rsplit('.')
        .next()
        .filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric()) && s.len() <= 8)
        .unwrap_or("bin");
    let object_key = format!("exports/{user_id}/{id}.{ext}");
    storage.ensure_bucket().await;
    storage
        .put_object(&object_key, &rendered.bytes, &rendered.content_type)
        .await?;

    let db_res = sqlx::query(
        r#"
        INSERT INTO export_files
          (id, user_id, conversation_id, filename, format, content_type, row_count, size_bytes, contains_phi, object_key, data)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, NULL)
        "#,
    )
    .bind(id)
    .bind(user_id)
    .bind(conversation_id)
    .bind(&rendered.filename)
    .bind(&rendered.format)
    .bind(&rendered.content_type)
    .bind(row_count as i32)
    .bind(size_bytes as i32)
    .bind(contains_phi)
    .bind(&object_key)
    .execute(pool)
    .await;

    if let Err(err) = db_res {
        storage.delete_object(&object_key).await;
        return Err(err.into());
    }

    // Opportunistic cleanup of expired exports (> 7 days old) in both object storage and PostgreSQL.
    if let Ok(expired) = sqlx::query_as::<_, (Uuid, Option<String>)>(
        "SELECT id, object_key FROM export_files WHERE created_at < NOW() - INTERVAL '7 days' LIMIT 100",
    )
    .fetch_all(pool)
    .await
    {
        for (eid, okey) in expired {
            if let Some(k) = okey {
                storage.delete_object(&k).await;
            }
            let _ = sqlx::query("DELETE FROM export_files WHERE id = $1").bind(eid).execute(pool).await;
        }
    }

    Ok(ExportResultMeta {
        export_id: id,
        filename: rendered.filename,
        format: rendered.format,
        content_type: rendered.content_type,
        row_count,
        size_bytes,
        columns: rendered.headers,
        preview_rows: rendered.json_rows.into_iter().take(10).collect(),
        download_url: format!("/api/v1/exports/{id}/download"),
        date_format_applied,
    })
}

// ─── Format Builders ─────────────────────────────────────────────────────────

fn build_csv(headers: &[String], rows: &[Vec<String>]) -> Vec<u8> {
    let esc = |s: &str| {
        // Neutralize spreadsheet formula injection while preserving plain negative numbers.
        let safe = match s.chars().next() {
            Some('=' | '+' | '@' | '\t' | '\r') => format!("'{s}"),
            Some('-') if s.len() > 1 && s.trim().parse::<f64>().is_err() => format!("'{s}"),
            _ => s.to_string(),
        };
        if safe.contains(',') || safe.contains('"') || safe.contains('\n') || safe.contains('\r') {
            format!("\"{}\"", safe.replace('"', "\"\""))
        } else {
            safe
        }
    };
    let mut out = String::from("\u{FEFF}"); // UTF-8 BOM for Excel compatibility
    out.push_str(&headers.iter().map(|h| esc(h)).collect::<Vec<_>>().join(","));
    out.push_str("\r\n");
    for r in rows {
        out.push_str(&r.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

fn build_json(
    title: &str,
    generated_at: &str,
    headers: &[String],
    rows: &[Value],
    answers: Option<&str>,
) -> Vec<u8> {
    let mut obj = serde_json::Map::new();
    obj.insert("title".into(), json!(title));
    obj.insert("generated_at_ist".into(), json!(generated_at));
    obj.insert("columns".into(), json!(headers));
    obj.insert("row_count".into(), json!(rows.len()));
    obj.insert("rows".into(), Value::Array(rows.to_vec()));
    if let Some(a) = answers.filter(|s| !s.trim().is_empty()) {
        obj.insert("notes".into(), json!(a));
    }
    serde_json::to_vec_pretty(&Value::Object(obj)).unwrap_or_default()
}

fn build_txt(
    title: &str,
    generated_at: &str,
    headers: &[String],
    rows: &[Vec<String>],
    answers: Option<&str>,
) -> Vec<u8> {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate() {
            if let Some(w) = widths.get_mut(i) {
                *w = (*w).max(c.chars().count().min(48));
            }
        }
    }
    let sep = format!(
        "+-{}-+\n",
        widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join("-+-")
    );
    let fmt_row = |cells: &[String]| -> String {
        let cols: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let w = widths.get(i).copied().unwrap_or(10);
                let truncated: String = c.replace(['\n', '\r'], " ").chars().take(w).collect();
                let pad = w.saturating_sub(truncated.chars().count());
                format!("{truncated}{}", " ".repeat(pad))
            })
            .collect();
        format!("| {} |\n", cols.join(" | "))
    };

    let mut out = format!("{title}\nGenerated: {generated_at} | Rows: {}\n\n", rows.len());
    if !headers.is_empty() {
        out.push_str(&sep);
        out.push_str(&fmt_row(headers));
        out.push_str(&sep);
        for r in rows {
            out.push_str(&fmt_row(r));
        }
        out.push_str(&sep);
    }
    if let Some(a) = answers.filter(|s| !s.trim().is_empty()) {
        out.push_str("\n--- Notes / Answers ---\n");
        out.push_str(a);
        out.push('\n');
    }
    out.into_bytes()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn xml_tag(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if out.is_empty() || out.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        out.insert_str(0, "col_");
    }
    out
}

fn build_xml(
    title: &str,
    generated_at: &str,
    headers: &[String],
    rows: &[Vec<String>],
    answers: Option<&str>,
) -> Vec<u8> {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<export title=\"{}\" generated_at=\"{}\" row_count=\"{}\">\n  <columns>\n",
        xml_escape(title),
        xml_escape(generated_at),
        rows.len()
    );
    for h in headers {
        out.push_str(&format!("    <column>{}</column>\n", xml_escape(h)));
    }
    out.push_str("  </columns>\n  <rows>\n");
    for r in rows {
        out.push_str("    <row>\n");
        for (h, c) in headers.iter().zip(r.iter()) {
            let tag = xml_tag(h);
            out.push_str(&format!("      <{tag}>{}</{tag}>\n", xml_escape(c)));
        }
        out.push_str("    </row>\n");
    }
    out.push_str("  </rows>\n");
    if let Some(a) = answers.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("  <notes>{}</notes>\n", xml_escape(a)));
    }
    out.push_str("</export>\n");
    out.into_bytes()
}

fn excel_col_name(idx: usize) -> String {
    let mut n = idx;
    let mut out = String::new();
    loop {
        out.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out
}

fn build_xlsx(title: &str, generated_at: &str, headers: &[String], rows: &[Vec<String>]) -> AppResult<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let mut add = |name: &str, content: &str| -> AppResult<()> {
            zip.start_file(name, opts).map_err(|e| AppError::Internal(format!("xlsx zip error: {e}")))?;
            zip.write_all(content.as_bytes()).map_err(|e| AppError::Internal(format!("xlsx write error: {e}")))?;
            Ok(())
        };

        add("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
</Types>"#)?;

        add("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#)?;

        let sheet_name: String = title
            .chars()
            .filter(|c| !['\\', '/', '?', '*', '[', ']', ':'].contains(c))
            .take(28)
            .collect();
        let sheet_name = if sheet_name.trim().is_empty() { "Export".into() } else { sheet_name };

        add("xl/workbook.xml", &format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#, xml_escape(&sheet_name)))?;

        add("xl/_rels/workbook.xml.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#)?;

        // Styles: 0=default, 1=title bold, 2=teal header white bold, 3=data bordered, 4=zebra bordered
        add("xl/styles.xml", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="3">
    <font><sz val="10"/><name val="Calibri"/></font>
    <font><b/><sz val="13"/><color rgb="FF0F4C5C"/><name val="Calibri"/></font>
    <font><b/><sz val="10"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font>
  </fonts>
  <fills count="4">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="gray125"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FF0F766E"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFF2F7F6"/></patternFill></fill>
  </fills>
  <borders count="2">
    <border><left/><right/><top/><bottom/><diagonal/></border>
    <border>
      <left style="thin"><color rgb="FFD0DBDA"/></left>
      <right style="thin"><color rgb="FFD0DBDA"/></right>
      <top style="thin"><color rgb="FFD0DBDA"/></top>
      <bottom style="thin"><color rgb="FFD0DBDA"/></bottom>
      <diagonal/>
    </border>
  </borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="5">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>
    <xf numFmtId="0" fontId="2" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1" applyAlignment="1"><alignment vertical="center" wrapText="1"/></xf>
    <xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1" applyAlignment="1"><alignment vertical="center" wrapText="1"/></xf>
    <xf numFmtId="0" fontId="0" fillId="3" borderId="1" xfId="0" applyFill="1" applyBorder="1" applyAlignment="1"><alignment vertical="center" wrapText="1"/></xf>
  </cellXfs>
</styleSheet>"#)?;

        // Auto column widths
        let mut widths: Vec<f64> = headers.iter().map(|h| (h.chars().count() as f64 + 4.0).max(12.0)).collect();
        for r in rows {
            for (i, c) in r.iter().enumerate() {
                if let Some(w) = widths.get_mut(i) {
                    *w = w.max((c.chars().count() as f64 + 3.0).min(48.0));
                }
            }
        }
        let mut cols_xml = String::new();
        for (i, w) in widths.iter().enumerate() {
            cols_xml.push_str(&format!("<col min=\"{}\" max=\"{}\" width=\"{:.1}\" customWidth=\"1\"/>", i + 1, i + 1, w));
        }

        let mut sheet = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetViews><sheetView workbookViewId="0"><pane ySplit="4" topLeftCell="A5" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>
  <cols>{cols_xml}</cols>
  <sheetData>
    <row r="1" ht="22" customHeight="1"><c r="A1" t="inlineStr" s="1"><is><t>{}</t></is></c></row>
    <row r="2"><c r="A2" t="inlineStr" s="0"><is><t>Generated: {} | Rows: {}</t></is></c></row>
    <row r="3"/>
    <row r="4" ht="20" customHeight="1">"#,
            xml_escape(title),
            xml_escape(generated_at),
            rows.len()
        );
        for (ci, h) in headers.iter().enumerate() {
            let cref = format!("{}4", excel_col_name(ci));
            sheet.push_str(&format!("<c r=\"{cref}\" t=\"inlineStr\" s=\"2\"><is><t>{}</t></is></c>", xml_escape(h)));
        }
        sheet.push_str("</row>\n");

        for (ri, r) in rows.iter().enumerate() {
            let excel_r = ri + 5;
            let style = if ri % 2 == 1 { 4 } else { 3 };
            sheet.push_str(&format!("<row r=\"{excel_r}\">"));
            for (ci, val) in r.iter().enumerate() {
                let cref = format!("{}{excel_r}", excel_col_name(ci));
                sheet.push_str(&format!(
                    "<c r=\"{cref}\" t=\"inlineStr\" s=\"{style}\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml_escape(val)
                ));
            }
            sheet.push_str("</row>\n");
        }
        sheet.push_str("</sheetData></worksheet>");
        add("xl/worksheets/sheet1.xml", &sheet)?;

        zip.finish().map_err(|e| AppError::Internal(format!("xlsx finish error: {e}")))?;
    }
    Ok(buf.into_inner())
}

fn build_docx(
    title: &str,
    generated_at: &str,
    headers: &[String],
    rows: &[Vec<String>],
    answers: Option<&str>,
) -> AppResult<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let mut add = |name: &str, content: &str| -> AppResult<()> {
            zip.start_file(name, opts).map_err(|e| AppError::Internal(format!("docx zip error: {e}")))?;
            zip.write_all(content.as_bytes()).map_err(|e| AppError::Internal(format!("docx write error: {e}")))?;
            Ok(())
        };

        add("[Content_Types].xml", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#)?;

        add("_rels/.rels", r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#)?;

        let landscape = headers.len() > 5;
        let pg_sz = if landscape {
            "<w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/>"
        } else {
            "<w:pgSz w:w=\"11906\" w:h=\"16838\"/>"
        };

        let mut body = format!(
            r#"<w:p><w:r><w:rPr><w:b/><w:color w:val="0F4C5C"/><w:sz w:val="32"/></w:rPr><w:t>{}</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:color w:val="55686F"/><w:sz w:val="18"/></w:rPr><w:t>Generated: {} | Rows: {} | Melma AI</w:t></w:r></w:p><w:p/>"#,
            xml_escape(title),
            xml_escape(generated_at),
            rows.len()
        );

        if !headers.is_empty() {
            body.push_str(r#"<w:tbl><w:tblPr>
<w:tblW w:w="5000" w:type="pct"/>
<w:tblBorders>
  <w:top w:val="single" w:sz="4" w:color="CBD5D4"/>
  <w:left w:val="single" w:sz="4" w:color="CBD5D4"/>
  <w:bottom w:val="single" w:sz="4" w:color="CBD5D4"/>
  <w:right w:val="single" w:sz="4" w:color="CBD5D4"/>
  <w:insideH w:val="single" w:sz="4" w:color="D8E2E0"/>
  <w:insideV w:val="single" w:sz="4" w:color="D8E2E0"/>
</w:tblBorders></w:tblPr><w:tr><w:trPr><w:tblHeader/></w:trPr>"#);

            for h in headers {
                body.push_str(&format!(
                    r#"<w:tc><w:tcPr><w:shd w:val="clear" w:fill="0F766E"/></w:tcPr><w:p><w:r><w:rPr><w:b/><w:color w:val="FFFFFF"/><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p></w:tc>"#,
                    xml_escape(h)
                ));
            }
            body.push_str("</w:tr>");

            for (ri, r) in rows.iter().enumerate() {
                let fill = if ri % 2 == 1 { "F2F7F6" } else { "FFFFFF" };
                body.push_str("<w:tr>");
                for val in r {
                    body.push_str(&format!(
                        r#"<w:tc><w:tcPr><w:shd w:val="clear" w:fill="{fill}"/></w:tcPr><w:p><w:r><w:rPr><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p></w:tc>"#,
                        xml_escape(val)
                    ));
                }
                body.push_str("</w:tr>");
            }
            body.push_str("</w:tbl>");
        }

        if let Some(a) = answers.filter(|s| !s.trim().is_empty()) {
            body.push_str(r#"<w:p/><w:p><w:r><w:rPr><w:b/><w:color w:val="0F4C5C"/><w:sz w:val="22"/></w:rPr><w:t>Notes / Answers</w:t></w:r></w:p>"#);
            for line in a.lines().take(200) {
                body.push_str(&format!(
                    r#"<w:p><w:r><w:rPr><w:sz w:val="18"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
                    xml_escape(line)
                ));
            }
        }

        let doc = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>{body}<w:sectPr>{pg_sz}<w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720"/></w:sectPr></w:body>
</w:document>"#
        );
        add("word/document.xml", &doc)?;

        zip.finish().map_err(|e| AppError::Internal(format!("docx finish error: {e}")))?;
    }
    Ok(buf.into_inner())
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let ascii = match ch {
            '₹' => {
                out.push_str("Rs.");
                continue;
            }
            '–' | '—' => '-',
            '’' | '‘' => '\'',
            '“' | '”' => '"',
            '·' => '|',
            c if c.is_ascii() && c >= ' ' && c <= '~' => c,
            c if c == '\t' => ' ',
            _ => '?',
        };
        if ascii == '\\' || ascii == '(' || ascii == ')' {
            out.push('\\');
        }
        out.push(ascii);
    }
    out
}

fn build_pdf(
    title: &str,
    generated_at: &str,
    headers: &[String],
    rows: &[Vec<String>],
    answers: Option<&str>,
) -> Vec<u8> {
    let landscape = headers.len() > 5;
    let (pw, ph) = if landscape { (842.0f32, 595.0f32) } else { (595.0f32, 842.0f32) };
    let margin = 32.0f32;
    let table_w = pw - margin * 2.0;
    let col_count = headers.len().max(1);
    let col_w = table_w / col_count as f32;
    let font_sz = if col_count > 7 { 7.0f32 } else if col_count > 5 { 7.8f32 } else { 8.5f32 };
    let max_chars = ((col_w - 6.0) / (font_sz * 0.52)).max(6.0) as usize;
    let row_h = 18.0f32;
    let header_h = 21.0f32;

    let mut pages: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut y = ph - margin;

    let draw_page_header = |buf: &mut String, y: &mut f32, first: bool| {
        if first {
            buf.push_str(&format!(
                "0.06 0.30 0.36 rg BT /F2 14 Tf {margin:.1} {:.1} Td ({}) Tj ET\n",
                *y - 12.0,
                pdf_escape(title)
            ));
            *y -= 20.0;
            buf.push_str(&format!(
                "0.33 0.41 0.44 rg BT /F1 8 Tf {margin:.1} {:.1} Td (Generated: {}  |  Rows: {}  |  Melma AI) Tj ET\n",
                *y - 8.0,
                pdf_escape(generated_at),
                rows.len()
            ));
            *y -= 20.0;
        }
        if !headers.is_empty() {
            buf.push_str(&format!(
                "0.06 0.46 0.43 rg {margin:.1} {:.1} {table_w:.1} {header_h:.1} re f\n",
                *y - header_h
            ));
            buf.push_str("1 1 1 rg\n");
            for (ci, h) in headers.iter().enumerate() {
                let x = margin + ci as f32 * col_w + 4.0;
                let txt: String = h.chars().take(max_chars).collect();
                buf.push_str(&format!(
                    "BT /F2 {font_sz:.1} Tf {x:.1} {:.1} Td ({}) Tj ET\n",
                    *y - 13.5,
                    pdf_escape(&txt)
                ));
            }
            *y -= header_h;
        }
    };

    draw_page_header(&mut cur, &mut y, true);

    for (ri, r) in rows.iter().enumerate() {
        if y - row_h < margin + 22.0 {
            pages.push(cur);
            cur = String::new();
            y = ph - margin;
            draw_page_header(&mut cur, &mut y, false);
        }
        if ri % 2 == 1 {
            cur.push_str(&format!(
                "0.95 0.97 0.96 rg {margin:.1} {:.1} {table_w:.1} {row_h:.1} re f\n",
                y - row_h
            ));
        }
        cur.push_str(&format!(
            "0.82 0.86 0.85 RG 0.4 w {margin:.1} {:.1} m {:.1} {:.1} l S\n",
            y - row_h,
            margin + table_w,
            y - row_h
        ));
        cur.push_str("0.10 0.16 0.18 rg\n");
        for (ci, val) in r.iter().enumerate() {
            let x = margin + ci as f32 * col_w + 4.0;
            let flat = val.replace(['\n', '\r'], " ");
            let txt: String = flat.chars().take(max_chars).collect();
            cur.push_str(&format!(
                "BT /F1 {font_sz:.1} Tf {x:.1} {:.1} Td ({}) Tj ET\n",
                y - 12.2,
                pdf_escape(&txt)
            ));
        }
        y -= row_h;
    }

    if let Some(a) = answers.filter(|s| !s.trim().is_empty()) {
        let max_line_chars = ((table_w - 8.0) / 4.4) as usize;
        y -= 14.0;
        if y < margin + 36.0 {
            pages.push(cur);
            cur = String::new();
            y = ph - margin;
        }
        cur.push_str(&format!(
            "0.06 0.30 0.36 rg BT /F2 9.5 Tf {margin:.1} {y:.1} Td (Notes / Answers) Tj ET\n"
        ));
        y -= 13.0;
        cur.push_str("0.15 0.20 0.22 rg\n");
        for line in a.lines().take(120) {
            let line_chars: Vec<char> = line.chars().collect();
            let chunk_sz = max_line_chars.max(20);
            let chunks: Vec<String> = if line_chars.is_empty() {
                vec![String::new()]
            } else {
                line_chars.chunks(chunk_sz).map(|c| c.iter().collect()).collect()
            };
            for ch in chunks {
                if y < margin + 22.0 {
                    pages.push(cur);
                    cur = String::new();
                    y = ph - margin;
                    cur.push_str("0.15 0.20 0.22 rg\n");
                }
                cur.push_str(&format!(
                    "BT /F1 8 Tf {margin:.1} {y:.1} Td ({}) Tj ET\n",
                    pdf_escape(&ch)
                ));
                y -= 11.0;
            }
        }
    }
    pages.push(cur);

    let total_pages = pages.len();
    for (pi, p) in pages.iter_mut().enumerate() {
        p.push_str(&format!(
            "0.45 0.52 0.55 rg BT /F1 7.5 Tf {:.1} 16.0 Td (Page {} of {}) Tj ET\n",
            pw - margin - 52.0,
            pi + 1,
            total_pages
        ));
    }

    // Assemble PDF 1.4 object table
    // 1: Catalog, 2: Pages, 3: Helvetica, 4: Helvetica-Bold
    // For each page i: (5 + 2*i) = Page, (6 + 2*i) = Content stream
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..total_pages).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), total_pages));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into());

    for (i, stream) in pages.iter().enumerate() {
        let content_id = 6 + 2 * i;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.0} {ph:.0}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_id} 0 R >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            stream.len(),
            stream
        ));
    }

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize];
    for (idx, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", idx + 1).as_bytes());
    }
    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

fn wrap_chars(text: &str, max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let max_c = max_chars.max(12);
    for para in text.lines() {
        let p = para.trim();
        if p.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        for word in p.split_whitespace() {
            if line.is_empty() {
                if word.chars().count() > max_c {
                    let chars: Vec<char> = word.chars().collect();
                    for chunk in chars.chunks(max_c) {
                        out.push(chunk.iter().collect());
                    }
                } else {
                    line.push_str(word);
                }
            } else if line.chars().count() + 1 + word.chars().count() <= max_c {
                line.push(' ');
                line.push_str(word);
            } else {
                out.push(std::mem::take(&mut line));
                line.push_str(word);
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

fn finish_pdf_pages(pages: &mut [String], pw: f32, ph: f32, margin: f32) -> Vec<u8> {
    let total_pages = pages.len();
    for (pi, p) in pages.iter_mut().enumerate() {
        p.push_str(&format!(
            "0.45 0.52 0.55 rg BT /F1 7.5 Tf {:.1} 16.0 Td (Melma AI Read-Only Export  |  Page {} of {}) Tj ET\n",
            margin,
            pi + 1,
            total_pages
        ));
        let _ = pw;
    }
    let mut objects: Vec<String> = Vec::new();
    let kids: Vec<String> = (0..total_pages).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), total_pages));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into());
    for (i, stream) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.0} {ph:.0}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            6 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{}endstream", stream.len(), stream));
    }
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize];
    for (idx, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", idx + 1).as_bytes());
    }
    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n", objects.len() + 1).as_bytes());
    pdf
}

fn draw_patient_banner(buf: &mut String, y: &mut f32, margin: f32, w: f32, doc_tag: &str, info: &Value) {
    let gs = |k: &str| info.get(k).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or("-");
    buf.push_str(&format!("0.06 0.30 0.36 rg BT /F2 13.5 Tf {margin:.1} {:.1} Td (Adhiparasakthi Hospitals \\(MAPIMS\\)) Tj ET\n", *y - 12.0));
    buf.push_str(&format!("0.06 0.46 0.43 rg {:.1} {:.1} 126 19 re f\n", margin + w - 126.0, *y - 15.0));
    buf.push_str(&format!("1 1 1 rg BT /F2 8.2 Tf {:.1} {:.1} Td ({}) Tj ET\n", margin + w - 118.0, *y - 8.5, pdf_escape(doc_tag)));
    *y -= 20.0;
    buf.push_str(&format!("0.33 0.41 0.44 rg BT /F1 7.6 Tf {margin:.1} {:.1} Td (Source: AOSTA HIS Read-Only  |  Generated: {}) Tj ET\n", *y - 7.0, pdf_escape(&ist_now_string())));
    *y -= 14.0;
    buf.push_str(&format!("0.06 0.46 0.43 RG 1.8 w {margin:.1} {y:.1} m {:.1} {y:.1} l S\n", margin + w));
    *y -= 8.0;

    // Patient metadata box
    let box_h = 56.0f32;
    buf.push_str(&format!("0.95 0.97 0.97 rg 0.78 0.85 0.84 RG 0.6 w {margin:.1} {:.1} {w:.1} {box_h:.1} re B\n", *y - box_h));
    let lines = [
        format!("Patient: {}   |   UHID: {}   |   IP No: {}", gs("patient_name"), gs("uhid"), gs("ip_no")),
        format!("Age / Gender: {} / {}   |   Type: {}   |   ABHA ID: {}", gs("age"), gs("gender"), gs("classification"), gs("abha_id")),
        format!("Dept: {}   |   Ward / Bed: {} / {}   |   Doctor: {}", gs("department"), gs("ward"), gs("bed_no"), gs("doctor")),
        format!("Relation: {} {}   |   Mobile: {}   |   Adm / Dis: {} -> {}", gs("relation"), gs("relation_name"), gs("mobile"), gs("admission_date"), gs("discharge_date")),
    ];
    let mut ly = *y - 12.0;
    buf.push_str("0.10 0.16 0.18 rg\n");
    for (i, line) in lines.iter().enumerate() {
        let f = if i == 0 { "/F2" } else { "/F1" };
        let clipped: String = line.chars().take(108).collect();
        buf.push_str(&format!("BT {f} 7.9 Tf {:.1} {ly:.1} Td ({}) Tj ET\n", margin + 8.0, pdf_escape(&clipped)));
        ly -= 12.2;
    }
    *y -= box_h + 10.0;
}

fn draw_custom_summary_box(
    pages: &mut Vec<String>,
    cur: &mut String,
    y: &mut f32,
    ph: f32,
    margin: f32,
    w: f32,
    summary: &str,
) {
    let wrapped = wrap_chars(summary, 102);
    if wrapped.is_empty() { return; }
    let box_h = 20.0 + (wrapped.len().min(18) as f32 * 10.5);
    if *y - box_h < margin + 30.0 {
        pages.push(std::mem::take(cur));
        *y = ph - margin;
    }
    cur.push_str(&format!("1.00 0.98 0.92 rg 0.95 0.78 0.30 RG 0.8 w {margin:.1} {:.1} {w:.1} {box_h:.1} re B\n", *y - box_h));
    cur.push_str(&format!("0.47 0.21 0.06 rg BT /F2 8.2 Tf {:.1} {:.1} Td (Custom Summary Note \\(Staff / AI Summary - Non-Diagnostic\\)) Tj ET\n", margin + 8.0, *y - 11.5));
    let mut ly = *y - 23.0;
    cur.push_str("0.20 0.18 0.12 rg\n");
    for line in wrapped.iter().take(18) {
        cur.push_str(&format!("BT /F1 7.8 Tf {:.1} {ly:.1} Td ({}) Tj ET\n", margin + 8.0, pdf_escape(line)));
        ly -= 10.5;
    }
    *y -= box_h + 10.0;
}

/// Builds a hospital-grade multi-page PDF named <UHID>_<PATIENT_NAME>_Lab_Report.pdf.
pub fn build_patient_lab_report_pdf(
    info: &Value,
    analytes: &[Value],
    custom_summary: Option<&str>,
) -> Vec<u8> {
    let (pw, ph, margin) = (595.0f32, 842.0f32, 30.0f32);
    let w = pw - margin * 2.0;
    let mut pages = Vec::new();
    let mut cur = String::new();
    let mut y = ph - margin;

    draw_patient_banner(&mut cur, &mut y, margin, w, "LABORATORY REPORT", info);
    if let Some(cs) = custom_summary.map(str::trim).filter(|s| !s.is_empty()) {
        draw_custom_summary_box(&mut pages, &mut cur, &mut y, ph, margin, w, cs);
    }

    if analytes.is_empty() {
        cur.push_str(&format!("0.96 0.98 0.98 rg 0.62 0.71 0.69 RG 0.7 w {margin:.1} {:.1} {w:.1} 34 re B\n", y - 34.0));
        cur.push_str(&format!("0.24 0.32 0.35 rg BT /F1 8.5 Tf {:.1} {:.1} Td (No finalized lab analyte results recorded in AOSTA HIS KMCH_Lab for this search window.) Tj ET\n", margin + 10.0, y - 21.0));
        pages.push(cur);
        return finish_pdf_pages(&mut pages, pw, ph, margin);
    }

    // Group analytes by section preserving order
    let mut sec_order: Vec<String> = Vec::new();
    let mut by_sec: std::collections::HashMap<String, Vec<&Value>> = std::collections::HashMap::new();
    for a in analytes {
        let sec = a.get("section_name").and_then(|v| v.as_str()).unwrap_or("LABORATORY").trim();
        let key = if sec.is_empty() { "LABORATORY".to_string() } else { sec.to_string() };
        if !by_sec.contains_key(&key) {
            sec_order.push(key.clone());
        }
        by_sec.entry(key).or_default().push(a);
    }

    let col_x = [margin, margin + 165.0, margin + 258.0, margin + 314.0, margin + 394.0, margin + 436.0];
    let col_labels = ["Test Name", "Result", "Unit", "Reference", "Flag", "Date / Order"];
    let row_h = 15.0f32;

    let draw_tbl_hdr = |buf: &mut String, y: &mut f32| {
        buf.push_str(&format!("0.06 0.46 0.43 rg {margin:.1} {:.1} {w:.1} 17 re f\n", *y - 17.0));
        buf.push_str("1 1 1 rg\n");
        for (i, lbl) in col_labels.iter().enumerate() {
            buf.push_str(&format!("BT /F2 7.5 Tf {:.1} {:.1} Td ({lbl}) Tj ET\n", col_x[i] + 3.0, *y - 11.5));
        }
        *y -= 17.0;
    };

    for sec in sec_order {
        let rows = &by_sec[&sec];
        if y - 48.0 < margin + 26.0 {
            pages.push(std::mem::take(&mut cur));
            y = ph - margin;
        }
        cur.push_str(&format!("0.90 0.95 0.94 rg {margin:.1} {:.1} {w:.1} 16 re f\n", y - 16.0));
        cur.push_str(&format!("0.06 0.30 0.36 rg BT /F2 8.2 Tf {:.1} {:.1} Td ({} \\({}\\)) Tj ET\n", margin + 6.0, y - 11.0, pdf_escape(&sec), rows.len()));
        y -= 18.0;
        draw_tbl_hdr(&mut cur, &mut y);

        for (ri, r) in rows.iter().take(450).enumerate() {
            if y - row_h < margin + 24.0 {
                pages.push(std::mem::take(&mut cur));
                y = ph - margin;
                draw_tbl_hdr(&mut cur, &mut y);
            }
            if ri % 2 == 1 {
                cur.push_str(&format!("0.96 0.98 0.97 rg {margin:.1} {:.1} {w:.1} {row_h:.1} re f\n", y - row_h));
            }
            let gv = |k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let nv = r.get("num_val").map(|v| match v { Value::String(s) => s.trim().to_string(), Value::Null => String::new(), x => x.to_string() }).unwrap_or_default();
            let pref = gv("num_prefix");
            let dv = gv("desc_val");
            let val_s = if !nv.is_empty() && nv != "0" { format!("{pref} {nv}").trim().to_string() } else if !dv.is_empty() { dv } else if !nv.is_empty() { nv.clone() } else { "-".into() };
            let lo = r.get("low_val").map(|v| match v { Value::String(s) => s.trim().to_string(), Value::Null => String::new(), x => x.to_string() }).unwrap_or_default();
            let hi = r.get("high_val").map(|v| match v { Value::String(s) => s.trim().to_string(), Value::Null => String::new(), x => x.to_string() }).unwrap_or_default();
            let ref_s = if !lo.is_empty() && !hi.is_empty() && !(lo == "0" && hi == "0") { format!("{lo}-{hi}") } else if !lo.is_empty() { lo.clone() } else if !hi.is_empty() { hi.clone() } else { "-".into() };
            let mut flag_txt = "";
            let mut flag_col = "0.10 0.16 0.18";
            if let Ok(n) = nv.parse::<f64>() {
                let hi_f = hi.parse::<f64>().unwrap_or(0.0);
                let lo_f = lo.parse::<f64>().unwrap_or(0.0);
                if hi_f > 0.0 && n > hi_f { flag_txt = "HIGH"; flag_col = "0.73 0.11 0.11"; }
                else if lo_f > 0.0 && n < lo_f { flag_txt = "LOW"; flag_col = "0.71 0.33 0.04"; }
                else if hi_f > 0.0 || lo_f > 0.0 { flag_txt = "Normal"; flag_col = "0.02 0.47 0.34"; }
            }
            let rdt = gv("result_dt");
            let rdt_short = if rdt.len() >= 16 { format!("{} #{}", &rdt[0..16], gv("order_id")) } else { format!("{} #{}", rdt, gv("order_id")) };
            let tname: String = gv("test_name").chars().take(34).collect();
            let val_c: String = val_s.chars().take(18).collect();
            let uom_c: String = gv("uom").chars().take(11).collect();
            let ref_c: String = ref_s.chars().take(16).collect();
            let dt_c: String = rdt_short.chars().take(24).collect();

            cur.push_str(&format!("0.10 0.16 0.18 rg BT /F1 7.2 Tf {:.1} {:.1} Td ({}) Tj ET\n", col_x[0] + 3.0, y - 10.6, pdf_escape(&tname)));
            cur.push_str(&format!("BT /F2 7.2 Tf {:.1} {:.1} Td ({}) Tj ET\n", col_x[1] + 3.0, y - 10.6, pdf_escape(&val_c)));
            cur.push_str(&format!("BT /F1 7.0 Tf {:.1} {:.1} Td ({}) Tj ET\n", col_x[2] + 3.0, y - 10.6, pdf_escape(&uom_c)));
            cur.push_str(&format!("BT /F1 7.0 Tf {:.1} {:.1} Td ({}) Tj ET\n", col_x[3] + 3.0, y - 10.6, pdf_escape(&ref_c)));
            if !flag_txt.is_empty() {
                cur.push_str(&format!("{flag_col} rg BT /F2 6.9 Tf {:.1} {:.1} Td ({flag_txt}) Tj ET\n", col_x[4] + 3.0, y - 10.6));
            }
            cur.push_str(&format!("0.30 0.37 0.40 rg BT /F1 6.7 Tf {:.1} {:.1} Td ({}) Tj ET\n", col_x[5] + 3.0, y - 10.6, pdf_escape(&dt_c)));
            y -= row_h;
        }
        y -= 8.0;
    }

    pages.push(cur);
    finish_pdf_pages(&mut pages, pw, ph, margin)
}

/// Builds a hospital-grade multi-page PDF named <UHID>_<PATIENT_NAME>_Discharge_Report.pdf.
pub fn build_patient_discharge_report_pdf(
    info: &Value,
    discharge_summary: Option<&Value>,
    custom_summary: Option<&str>,
) -> Vec<u8> {
    let (pw, ph, margin) = (595.0f32, 842.0f32, 30.0f32);
    let w = pw - margin * 2.0;
    let mut pages = Vec::new();
    let mut cur = String::new();
    let mut y = ph - margin;

    draw_patient_banner(&mut cur, &mut y, margin, w, "DISCHARGE REPORT", info);
    if let Some(cs) = custom_summary.map(str::trim).filter(|s| !s.is_empty()) {
        draw_custom_summary_box(&mut pages, &mut cur, &mut y, ph, margin, w, cs);
    }

    fn gs<'a>(v: &'a Value, k: &str) -> &'a str {
        v.get(k)
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Not recorded")
    }

    if let Some(ds) = discharge_summary {
        let signed = if ds.get("is_signed").and_then(|v| v.as_bool()).unwrap_or(false) { "Signed" } else { "Draft / Unsigned" };
        cur.push_str(&format!("0.90 0.95 0.94 rg {margin:.1} {:.1} {w:.1} 17 re f\n", y - 17.0));
        cur.push_str(&format!("0.06 0.30 0.36 rg BT /F2 8.5 Tf {:.1} {:.1} Td (Official AOSTA HIS Discharge Summary  |  Status: {signed}) Tj ET\n", margin + 6.0, y - 12.0));
        y -= 24.0;

        for (label, key) in [
            ("Final Diagnosis", "final_diag"),
            ("Major Procedure", "major_proc"),
            ("Discharge Medications", "meds"),
            ("Signature Date", "sign_dt"),
        ] {
            let val = gs(ds, key);
            if val == "Not recorded" && key != "final_diag" { continue; }
            for (li, line) in wrap_chars(&format!("{label}: {val}"), 98).into_iter().enumerate() {
                if y < margin + 28.0 {
                    pages.push(std::mem::take(&mut cur));
                    y = ph - margin;
                }
                let f = if li == 0 { "/F2" } else { "/F1" };
                cur.push_str(&format!("0.10 0.16 0.18 rg BT {f} 8.0 Tf {:.1} {y:.1} Td ({}) Tj ET\n", margin + 6.0, pdf_escape(&line)));
                y -= 11.2;
            }
            y -= 2.0;
        }

        let summary_txt = ds.get("summary_text").and_then(|v| v.as_str()).unwrap_or("").trim();
        if !summary_txt.is_empty() {
            y -= 6.0;
            cur.push_str(&format!("0.90 0.95 0.94 rg {margin:.1} {:.1} {w:.1} 16 re f\n", y - 16.0));
            cur.push_str(&format!("0.06 0.30 0.36 rg BT /F2 8.2 Tf {:.1} {:.1} Td (Clinical Summary) Tj ET\n", margin + 6.0, y - 11.0));
            y -= 24.0;
            for line in wrap_chars(summary_txt, 102).into_iter().take(400) {
                if y < margin + 26.0 {
                    pages.push(std::mem::take(&mut cur));
                    y = ph - margin;
                }
                cur.push_str(&format!("0.13 0.19 0.21 rg BT /F1 7.9 Tf {:.1} {y:.1} Td ({}) Tj ET\n", margin + 6.0, pdf_escape(&line)));
                y -= 10.6;
            }
        }
    } else {
        cur.push_str(&format!("1.00 0.98 0.92 rg 0.95 0.78 0.30 RG 0.8 w {margin:.1} {:.1} {w:.1} 28 re B\n", y - 28.0));
        cur.push_str(&format!("0.47 0.21 0.06 rg BT /F1 8.0 Tf {:.1} {:.1} Td (Official Mast_Dis_Summary is not yet raised in AOSTA HIS. Verified admission/discharge metadata follows.) Tj ET\n", margin + 8.0, y - 17.5));
        y -= 38.0;
    }

    // Verified metadata table
    y -= 10.0;
    if y < margin + 80.0 {
        pages.push(std::mem::take(&mut cur));
        y = ph - margin;
    }
    cur.push_str(&format!("0.06 0.46 0.43 rg {margin:.1} {:.1} {w:.1} 17 re f\n", y - 17.0));
    cur.push_str(&format!("1 1 1 rg BT /F2 8.0 Tf {:.1} {:.1} Td (Verified AOSTA HIS Patient & Discharge Record) Tj ET\n", margin + 6.0, y - 11.5));
    y -= 17.0;

    let pairs = [
        ("UHID / REG NO", "uhid"),
        ("IP Number", "ip_no"),
        ("Patient Name", "patient_name"),
        ("Age / Gender", "age_gender"),
        ("Classification", "classification"),
        ("Department", "department"),
        ("Ward / Bed", "ward_bed"),
        ("Consulting Doctor", "doctor"),
        ("Admission Date", "admission_date"),
        ("Discharge Date", "discharge_date"),
        ("Discharge Type", "discharge_type"),
        ("ABHA ID", "abha_id"),
        ("Relation", "relation_full"),
        ("Mobile / WhatsApp", "mobile_wa"),
        ("Email", "email"),
        ("Address", "address"),
        ("DOB", "dob"),
        ("MLC / Record No", "mlc"),
    ];
    for (ri, (lbl, k)) in pairs.iter().enumerate() {
        if y - 16.0 < margin + 24.0 {
            pages.push(std::mem::take(&mut cur));
            y = ph - margin;
        }
        if ri % 2 == 1 {
            cur.push_str(&format!("0.96 0.98 0.97 rg {margin:.1} {:.1} {w:.1} 16 re f\n", y - 16.0));
        }
        let val: String = gs(info, k).chars().take(74).collect();
        cur.push_str(&format!("0.10 0.16 0.18 rg BT /F2 7.6 Tf {:.1} {:.1} Td ({}) Tj ET\n", margin + 6.0, y - 11.0, pdf_escape(lbl)));
        cur.push_str(&format!("0.13 0.19 0.21 rg BT /F1 7.6 Tf {:.1} {:.1} Td ({}) Tj ET\n", margin + 150.0, y - 11.0, pdf_escape(&val)));
        y -= 16.0;
    }

    pages.push(cur);
    finish_pdf_pages(&mut pages, pw, ph, margin)
}

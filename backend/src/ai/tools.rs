use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    ai::{
        analytics_tools::{
            compute_correlation, compute_data_statistics, compute_linear_forecast, csv_from_rows,
            detect_anomalies, get_db_tables_metadata, get_infra_status,
        },
        integrations as integ,
        knowledge::retrieve_relevant_chunks,
        registry::{all_tool_specs, find_spec, is_tool_allowed_in_db},
    },
    auth::AuthUser,
    his::{guard::assert_iso_date, ist_today, pharmacy_billing::default_today_iso},
    AppState,
};

#[derive(Debug, Clone)]
pub struct ToolExecutionOutput {
    #[allow(dead_code)]
    pub tool_name: String,
    pub status: &'static str, // ok | denied | error
    pub phi_accessed: bool,
    pub patient_ref: Option<String>,
    pub llm_content: String,
    pub ui_card: Option<Value>,
    pub result_summary: Value,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub discovered_tools: Vec<String>,
    pub updated_patient_context: Option<(String, Option<String>, String, String, String)>, // (uhid, ip_no, name, cls, dept)
}

pub fn human_status_label(tool_name: &str) -> &'static str {
    if matches!(
        tool_name,
        "export_data" | "export_results" | "generate_pdf" | "generate_excel" | "generate_docx" | "generate_csv" | "generate_json" | "generate_txt" | "generate_xml" | "generate_patient_lab_pdf" | "generate_patient_discharge_pdf"
    ) {
        return "Generating hospital PDF / export file";
    }
    if tool_name == "get_patient_visit_history" {
        return "Checking 1y -> 3y -> 5y visit history";
    }
    if let Some(spec) = find_spec(tool_name) {
        return match spec.category.as_str() {
            "patient" => "Searching patient records",
            "op" => "Retrieving OP records",
            "ip" => "Retrieving IP records & census",
            "lab" => "Searching laboratory results",
            "radiology" => "Checking radiology & PACS",
            "discharge" => "Retrieving discharge records",
            "pharmacy" => "Querying pharmacy & stock",
            "billing" => "Querying billing & revenue",
            "masters" => "Loading hospital masters",
            "analytics" => "Computing hospital analytics",
            "data" => "Running data analysis",
            "documents" => "Searching/generating documents",
            "conversation" => "Searching your chat history",
            "hrms" => "Checking HRMS & user access records",
            "database" => "Inspecting database metadata",
            "infrastructure" => "Checking system health",
            "agent" => "Coordinating agent tools",
            _ => "Running hospital lookup",
        };
    }
    "Running hospital lookup"
}

fn opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn opt_f64_vec(args: &Value, key: &str) -> Vec<f64> {
    args.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_default()
}

fn base_out(
    tool_name: &str,
    status: &'static str,
    phi_accessed: bool,
    patient_ref: Option<String>,
    payload: Value,
    ui_card: Option<Value>,
    summary: Value,
    error_code: Option<String>,
    error_message: Option<String>,
) -> ToolExecutionOutput {
    let mut llm_content = payload.to_string();
    if llm_content.len() > 3500 {
        let mut end = 3500;
        while !llm_content.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        llm_content.truncate(end);
        llm_content.push_str("...(truncated for context budget)");
    }
    ToolExecutionOutput {
        tool_name: tool_name.to_string(),
        status,
        phi_accessed,
        patient_ref,
        llm_content,
        ui_card,
        result_summary: summary,
        error_code,
        error_message,
        discovered_tools: Vec::new(),
        updated_patient_context: None,
    }
}

fn ok_out(
    tool_name: &str,
    data: Value,
    phi: bool,
    pat_ref: Option<String>,
    card: Option<Value>,
    summary: Value,
) -> ToolExecutionOutput {
    base_out(tool_name, "ok", phi, pat_ref, json!({ "success": true, "data": data }), card, summary, None, None)
}

fn err_out(tool_name: &str, code: &str, msg: &str) -> ToolExecutionOutput {
    base_out(
        tool_name,
        "error",
        false,
        None,
        json!({ "success": false, "error": { "code": code, "message": msg } }),
        None,
        json!({ "error": code }),
        Some(code.into()),
        Some(msg.into()),
    )
}

fn denied_out(tool_name: &str, msg: &str) -> ToolExecutionOutput {
    base_out(
        tool_name,
        "denied",
        false,
        None,
        json!({ "success": false, "error": { "code": "FORBIDDEN", "message": msg } }),
        None,
        json!({ "denied": msg }),
        Some("FORBIDDEN".into()),
        Some(msg.into()),
    )
}

pub async fn execute_tool_with_state(
    tool_name: &str,
    raw_args: &str,
    user: &AuthUser,
    state: &AppState,
    conversation_id: Uuid,
    active_uhid: Option<&str>,
    turn_cards: &[Value],
) -> ToolExecutionOutput {
    let Some(spec) = find_spec(tool_name) else {
        return err_out(tool_name, "UNKNOWN_TOOL", &format!("Tool '{tool_name}' is not registered."));
    };

    if let Err(msg) = is_tool_allowed_in_db(&state.db, tool_name, user.role.as_str()).await {
        return denied_out(tool_name, &msg);
    }

    let args: Value = match serde_json::from_str::<Value>(raw_args) {
        Ok(v) if v.is_object() => v,
        Ok(Value::Null) | Err(_) if raw_args.trim().is_empty() || raw_args.trim() == "{}" => json!({}),
        _ => return err_out(tool_name, "INVALID_ARGUMENTS", "Tool arguments must be a valid JSON object."),
    };

    let today_s = default_today_iso();
    let default_from_90 = (ist_today() - chrono::Duration::days(90)).format("%Y-%m-%d").to_string();
    let default_from_30 = (ist_today() - chrono::Duration::days(30)).format("%Y-%m-%d").to_string();
    let his = &state.his;

    let pat_or_ctx = |keys: &[&str]| -> Option<String> {
        for k in keys {
            if let Some(s) = opt_str(&args, k) {
                return Some(s.to_string());
            }
        }
        active_uhid.map(|s| s.to_string())
    };

    match spec.handler_key.as_str() {
        "find_patient" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to search patients.");
            }
            let Some(query) = opt_str(&args, "query").or_else(|| opt_str(&args, "id")) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'query' argument.");
            };
            let date = opt_str(&args, "date");
            if let Some(d) = date {
                if let Err(e) = assert_iso_date(d) {
                    return err_out(tool_name, "INVALID_ARGUMENTS", &e.to_string());
                }
            }
            let include_z = args.get("include_zpatient").and_then(|v| v.as_bool()).unwrap_or(false)
                || opt_str(&args, "patient_type").map(|p| p.eq_ignore_ascii_case("all") || p.eq_ignore_ascii_case("zpatient")).unwrap_or(false);
            match his.find_patient(query, date).await {
                Ok(mut matches) => {
                    let mut z_excluded = 0usize;
                    if !include_z {
                        let before = matches.len();
                        let orig_only: Vec<_> = matches.iter().filter(|m| m.classification != "ZPATIENT").cloned().collect();
                        if !orig_only.is_empty() {
                            z_excluded = before - orig_only.len();
                            matches = orig_only;
                        }
                    }
                    let count = matches.len();
                    let mut out = ok_out(
                        tool_name,
                        json!({
                            "query": query,
                            "classification_filter": if include_z { "all" } else { "original (high priority; excludes ZPATIENT ID 62)" },
                            "zpatient_excluded_count": z_excluded,
                            "count": count,
                            "multiple_matches": count > 1,
                            "matches": matches
                        }),
                        true,
                        Some(query.to_string()),
                        Some(json!({ "type": "patient_matches", "title": format!("Patient matches for \"{query}\""), "data": matches })),
                        json!({ "match_count": count, "zpatient_excluded": z_excluded }),
                    );
                    if count == 1 {
                        let m = &matches[0];
                        out.updated_patient_context = Some((
                            m.uhid.clone(),
                            m.ip_numbers.last().cloned(),
                            m.patient_name.clone(),
                            m.classification.clone(),
                            m.department.clone(),
                        ));
                    }
                    out
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "patient_details" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to view patient details.");
            }
            let Some(id) = pat_or_ctx(&["id", "patient_id", "query"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient identifier (UHID, IP NO, or name).");
            };
            match his
                .get_patient_profile(
                    &id,
                    opt_str(&args, "date"),
                    user.can_view_sensitive(),
                    user.role.can_access_lab_results(),
                    user.role.can_access_discharge_summary(),
                )
                .await
            {
                Ok(profile) => {
                    let val = serde_json::to_value(&profile).unwrap_or(Value::Null);
                    // Compact prioritized LLM view so contact (ABHA ID, relation_name, mobile, WA, address) NEVER gets truncated!
                    let llm_view = json!({
                        "uhid": profile.uhid,
                        "pat_id": profile.pat_id,
                        "patient_name": profile.patient_name,
                        "age": profile.age,
                        "gender": profile.gender,
                        "patient_type": profile.patient_type,
                        "classification": profile.classification,
                        "currently_admitted": profile.currently_admitted,
                        "contact": profile.contact,
                        "active_admission": profile.active_admission.as_ref().map(|a| json!({ "ip_no": a.ip_no, "department": a.department, "ward": a.ward, "bed_no": a.bed_no, "doctor": a.doctor, "admission_date": a.admission_date })),
                        "op_visit_count_180d": profile.op_history.len(),
                        "ip_admission_count_180d": profile.ip_history.len(),
                        "recent_ip": profile.ip_history.iter().take(3).map(|a| json!({ "ip_no": a.ip_no, "admission_date": a.admission_date, "discharge_date": a.discharge_date, "discharge_type": a.discharge_type, "department": a.department, "ward": a.ward, "bed_no": a.bed_no, "doctor": a.doctor, "ip_diagnosis": a.ip_diagnosis, "abha_id": a.abha_id, "mobile": a.mobile })).collect::<Vec<_>>(),
                        "lab_order_count_30d": profile.lab_orders.len(),
                        "discharge_summary_count": profile.discharge_summaries.len(),
                        "availability": profile.availability
                    });
                    let mut out = ok_out(
                        tool_name,
                        llm_view,
                        true,
                        Some(profile.uhid.clone()),
                        Some(json!({ "type": "patient_profile", "title": profile.patient_name, "data": val })),
                        json!({
                            "uhid": profile.uhid,
                            "op_visits": profile.op_history.len(),
                            "ip_admissions": profile.ip_history.len(),
                            "labs": profile.lab_orders.len(),
                            "currently_admitted": profile.currently_admitted
                        }),
                    );
                    out.updated_patient_context = Some((
                        profile.uhid.clone(),
                        profile.active_admission.as_ref().map(|a| a.ip_no.clone()).or_else(|| profile.ip_history.first().map(|a| a.ip_no.clone())),
                        profile.patient_name.clone(),
                        profile.classification.clone(),
                        profile.active_admission.as_ref().map(|a| a.department.clone()).unwrap_or_default(),
                    ));
                    out
                }
                Err(e) => err_out(tool_name, "PATIENT_LOOKUP_FAILED", &e.to_string()),
            }
        }
        "discharge_report" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to view discharged patient lists.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s).to_string();
            let to = opt_str(&args, "to").unwrap_or(&from).to_string();
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            let dep_f = opt_str(&args, "department").map(|s| s.to_ascii_lowercase());
            let doc_f = opt_str(&args, "doctor").map(|s| s.to_ascii_lowercase());
            let srch_f = opt_str(&args, "search").map(|s| s.to_ascii_lowercase());
            match his.get_ip_movements(&from, &to, "1", "", "", "", "0", "0", pt, user.can_view_sensitive()).await {
                Ok(mut rows) => {
                    rows.retain(|r| {
                        dep_f.as_ref().map(|d| r.department.to_ascii_lowercase().contains(d)).unwrap_or(true)
                            && doc_f.as_ref().map(|d| r.doctor.to_ascii_lowercase().contains(d)).unwrap_or(true)
                            && srch_f.as_ref().map(|q| {
                                r.patient_name.to_ascii_lowercase().contains(q)
                                    || r.reg_no.to_ascii_lowercase().contains(q)
                                    || r.ip_no.to_ascii_lowercase().contains(q)
                                    || r.ward.to_ascii_lowercase().contains(q)
                            }).unwrap_or(true)
                    });
                    let total = rows.len();
                    let with_abha: Vec<_> = rows
                        .iter()
                        .filter(|r| !r.abha_id.trim().is_empty() && r.abha_id != "Restricted")
                        .map(|r| json!({ "reg_no": r.reg_no, "ip_no": r.ip_no, "patient_name": r.patient_name, "abha_id": r.abha_id }))
                        .collect();
                    let compact_patients: Vec<_> = rows
                        .iter()
                        .take(25)
                        .map(|r| json!({
                            "reg_no": r.reg_no,
                            "ip_no": r.ip_no,
                            "patient_name": r.patient_name,
                            "age": r.age,
                            "gender": r.gender,
                            "department": r.department,
                            "ward": r.ward,
                            "bed_no": r.bed_no,
                            "doctor": r.doctor,
                            "admission_date": r.admission_date,
                            "discharge_date": r.discharge_date,
                            "discharge_type": r.discharge_type,
                            "abha_id": r.abha_id,
                            "mobile": r.mobile,
                            "classification": r.classification
                        }))
                        .collect();
                    let mut by_dept: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
                    for r in &rows {
                        *by_dept.entry(r.department.clone()).or_insert(0) += 1;
                    }
                    ok_out(
                        tool_name,
                        json!({
                            "range": format!("{from} to {to}"),
                            "patient_type": pt,
                            "total": total,
                            "with_abha_count": with_abha.len(),
                            "patients_with_abha": with_abha,
                            "by_department": by_dept,
                            "patients": compact_patients
                        }),
                        true,
                        None,
                        Some(json!({ "type": "discharge_report", "title": format!("Discharged patients ({total}, {pt})"), "data": rows.iter().take(50).collect::<Vec<_>>() })),
                        json!({ "discharged_count": total, "with_abha_count": with_abha.len(), "patient_type": pt }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "list_admissions" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to view IP admission lists.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s).to_string();
            let to = opt_str(&args, "to").unwrap_or(&from).to_string();
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            let dep_f = opt_str(&args, "department").map(|s| s.to_ascii_lowercase());
            let ward_f = opt_str(&args, "ward").map(|s| s.to_ascii_lowercase());
            let srch_f = opt_str(&args, "search").map(|s| s.to_ascii_lowercase());
            let pid_opt = opt_str(&args, "patient_id").or_else(|| opt_str(&args, "id"));
            let (reg_q, ip_q, name_q) = match pid_opt {
                Some(p) if p.to_ascii_uppercase().starts_with("IP") => ("", p, ""),
                Some(p) if p.chars().all(|c| c.is_ascii_digit()) => (p, "", ""),
                Some(p) => ("", "", p),
                None => ("", "", ""),
            };
            match his.get_ip_movements(&from, &to, "0", reg_q, ip_q, name_q, "0", "0", pt, user.can_view_sensitive()).await {
                Ok(mut rows) => {
                    rows.retain(|r| {
                        dep_f.as_ref().map(|d| r.department.to_ascii_lowercase().contains(d)).unwrap_or(true)
                            && ward_f.as_ref().map(|w| r.ward.to_ascii_lowercase().contains(w)).unwrap_or(true)
                            && srch_f.as_ref().map(|q| {
                                r.patient_name.to_ascii_lowercase().contains(q)
                                    || r.reg_no.to_ascii_lowercase().contains(q)
                                    || r.ip_no.to_ascii_lowercase().contains(q)
                                    || r.doctor.to_ascii_lowercase().contains(q)
                            }).unwrap_or(true)
                    });
                    let total = rows.len();
                    ok_out(
                        tool_name,
                        json!({ "range": format!("{from} to {to}"), "patient_type": pt, "total": total, "patients": rows.iter().take(20).collect::<Vec<_>>() }),
                        true,
                        None,
                        Some(json!({ "type": "ip_admissions", "title": format!("IP admissions ({total}, {pt})"), "data": rows.iter().take(50).collect::<Vec<_>>() })),
                        json!({ "admission_count": total, "patient_type": pt }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "list_op_patients" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to view OP patient lists.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s).to_string();
            let to = opt_str(&args, "to").unwrap_or(&from).to_string();
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            let dep_f = opt_str(&args, "department").map(|s| s.to_ascii_lowercase());
            let doc_f = opt_str(&args, "doctor").map(|s| s.to_ascii_lowercase());
            let srch_f = opt_str(&args, "search").map(|s| s.to_ascii_lowercase());
            match his.get_op_visits(&from, &to, "", "", "0", pt, user.can_view_sensitive()).await {
                Ok(mut rows) => {
                    rows.retain(|r| {
                        dep_f.as_ref().map(|d| r.department.to_ascii_lowercase().contains(d)).unwrap_or(true)
                            && doc_f.as_ref().map(|d| r.doctor.to_ascii_lowercase().contains(d)).unwrap_or(true)
                            && srch_f.as_ref().map(|q| r.name.to_ascii_lowercase().contains(q) || r.reg_no.to_ascii_lowercase().contains(q)).unwrap_or(true)
                    });
                    let total = rows.len();
                    ok_out(
                        tool_name,
                        json!({ "range": format!("{from} to {to}"), "patient_type": pt, "total": total, "patients": rows.iter().take(20).collect::<Vec<_>>() }),
                        true,
                        None,
                        Some(json!({ "type": "op_history", "title": format!("OP visits ({total}, {pt})"), "data": rows.iter().take(50).collect::<Vec<_>>() })),
                        json!({ "visit_count": total, "patient_type": pt }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_top_patients" => {
            // Hospital-wide rank: ORIGINAL OP patients by visit count in the range.
            // ZPATIENT (ID 62) is excluded unless include_zpatient=true.
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to view OP patient lists.");
            }
            let from = opt_str(&args, "from").unwrap_or(&default_from_90).to_string();
            let to = opt_str(&args, "to").unwrap_or(&from).to_string();
            let pt = match args.get("include_zpatient").and_then(|v| v.as_bool()) {
                Some(true) => "all",
                _ => "original",
            };
            let top_n = args
                .get("top_n")
                .and_then(|v| v.as_i64())
                .unwrap_or(10)
                .clamp(1, 100) as usize;
            match his.get_op_visits(&from, &to, "", "", "0", pt, user.can_view_sensitive()).await {
                Ok(rows) => {
                    let mut counts: std::collections::BTreeMap<String, (i64, String, String)> = std::collections::BTreeMap::new();
                    for r in &rows {
                        let key = r.reg_no.clone();
                        let e = counts.entry(key).or_insert_with(|| (0, r.name.clone(), r.reg_no.clone()));
                        e.0 += 1;
                    }
                    let mut ranked: Vec<(i64, String, String)> = counts.into_values().collect();
                    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
                    let total_patients = ranked.len();
                    let total_visits: i64 = ranked.iter().map(|x| x.0).sum();
                    let top: Vec<Value> = ranked.iter().take(top_n).map(|(n, name, reg)| json!({ "name": name, "reg_no": reg, "op_visits": n })).collect();
                    ok_out(
                        tool_name,
                        json!({ "range": format!("{from} to {to}"), "patient_type": pt, "top_n": top_n, "unique_patients": total_patients, "total_visits": total_visits, "patients": top }),
                        true,
                        None,
                        Some(json!({ "type": "top_patients", "title": format!("Top ORIGINAL patients by OP visits ({from} to {to}, {pt})"), "data": top })),
                        json!({ "unique_patients": total_patients, "total_visits": total_visits, "top_patients": top.iter().take(10).map(|v| v.clone()).collect::<Vec<_>>() }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_op_details" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id (or select a patient first).");
            };
            let from = opt_str(&args, "from").unwrap_or(&default_from_90);
            let to = opt_str(&args, "to").unwrap_or(&today_s);
            let (reg, name) = if pid.chars().all(|c| c.is_ascii_digit()) { (pid.as_str(), "") } else { ("", pid.as_str()) };
            match his.get_op_visits(from, to, reg, name, "0", "all", user.can_view_sensitive()).await {
                Ok(visits) => ok_out(
                    tool_name,
                    json!({ "from": from, "to": to, "count": visits.len(), "visits": visits.iter().take(25).collect::<Vec<_>>() }),
                    true,
                    Some(pid),
                    Some(json!({ "type": "op_history", "title": format!("OP visits ({})", visits.len()), "data": visits.iter().take(40).collect::<Vec<_>>() })),
                    json!({ "visit_count": visits.len() }),
                ),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_ip_details" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id.");
            };
            let from = opt_str(&args, "from").unwrap_or(&default_from_90);
            let to = opt_str(&args, "to").unwrap_or(&today_s);
            let (reg, ip, name) = if pid.to_ascii_uppercase().starts_with("IP") { ("", pid.as_str(), "") } else if pid.chars().all(|c| c.is_ascii_digit()) { (pid.as_str(), "", "") } else { ("", "", pid.as_str()) };
            match tokio::try_join!(
                his.get_ip_movements(from, to, "0", reg, ip, name, "0", "0", "all", user.can_view_sensitive()),
                his.get_ip_movements(from, to, "1", reg, ip, name, "0", "0", "all", user.can_view_sensitive())
            ) {
                Ok((a, d)) => ok_out(
                    tool_name,
                    json!({ "from": from, "to": to, "admissions": a, "discharges": d }),
                    true,
                    Some(pid),
                    Some(json!({ "type": "ip_admissions", "title": format!("IP admissions ({})", a.len()), "data": a })),
                    json!({ "admissions": a.len(), "discharges": d.len() }),
                ),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "search_lab_results" => {
            if !user.role.can_access_lab_results() {
                return denied_out(tool_name, "Not authorized to search laboratory results.");
            }
            let Some(test) = opt_str(&args, "test") else {
                // Do not run an all-tests scan. Return guidance with a successful status so the
                // assistant asks for a test name or uses the patient's lab report history.
                return ok_out(
                    tool_name,
                    json!({
                        "needs_test_name": true,
                        "message": "No search was run. A specific lab test name is required (for example creatinine, haemoglobin, glucose). For previous results of an active patient, read the patient's lab report history or reuse the test name already shown in this conversation."
                    }),
                    false,
                    None,
                    None,
                    json!({ "needs_test_name": true }),
                );
            };
            let pat = opt_str(&args, "patient").or(active_uhid);
            match his
                .search_lab_results(
                    test,
                    pat,
                    opt_str(&args, "ip_no"),
                    opt_str(&args, "from"),
                    opt_str(&args, "to"),
                    args.get("min").and_then(|v| v.as_f64()),
                    args.get("max").and_then(|v| v.as_f64()),
                    opt_str(&args, "status"),
                    opt_str(&args, "value"),
                )
                .await
            {
                Ok(mut res) => {
                    let count = res.get("results").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    if let Some(obj) = res.as_object_mut() {
                        obj.insert("export_hint".into(), json!("To export ALL rows without truncation, call export_data with result_numbers and OMIT rows."));
                    }
                    ok_out(
                        tool_name,
                        res.clone(),
                        true,
                        pat.map(|s| s.to_string()),
                        Some(json!({ "type": "lab_results", "title": format!("Lab search: {test}"), "data": res })),
                        json!({ "result_count": count }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_lab_report" => {
            if !user.role.can_access_lab_results() {
                return denied_out(tool_name, "Not authorized.");
            }
            if let Some(oid) = opt_str(&args, "order_id") {
                return match his.get_detailed_lab_report(oid, false).await {
                    Ok(report) => {
                        let val = serde_json::to_value(&report).unwrap_or(Value::Null);
                        ok_out(tool_name, val.clone(), true, active_uhid.map(|s| s.into()), Some(json!({ "type": "lab_detail", "title": format!("Lab Order #{oid}"), "data": val })), json!({ "analytes": report.analytes.len() }))
                    }
                    Err(e) => err_out(tool_name, "LAB_DETAIL_ERROR", &e.to_string()),
                };
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Provide patient_id or order_id.");
            };
            let from = opt_str(&args, "from").unwrap_or(&default_from_30);
            let to = opt_str(&args, "to").unwrap_or(&today_s);
            let scope = opt_str(&args, "scope").unwrap_or("all");
            let (reg, ip, name) = if pid.to_ascii_uppercase().starts_with("IP") { ("", pid.as_str(), "") } else if pid.chars().all(|c| c.is_ascii_digit()) { (pid.as_str(), "", "") } else { ("", "", pid.as_str()) };
            match his.get_lab_orders(from, to, reg, ip, name, scope, true).await {
                Ok(orders) => ok_out(
                    tool_name,
                    json!({ "from": from, "to": to, "scope": scope, "count": orders.len(), "orders": orders.iter().take(25).collect::<Vec<_>>() }),
                    true,
                    Some(pid),
                    Some(json!({ "type": "lab_orders", "title": format!("Lab orders ({})", orders.len()), "data": orders.iter().take(40).collect::<Vec<_>>() })),
                    json!({ "order_count": orders.len() }),
                ),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_discharge_summary" => {
            if !user.role.can_access_discharge_summary() {
                return denied_out(tool_name, "Not authorized to view discharge summaries.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id.");
            };
            match his.get_discharge_summaries(&pid, opt_str(&args, "ip_no")).await {
                Ok(summaries) => ok_out(
                    tool_name,
                    json!({ "count": summaries.len(), "summaries": summaries }),
                    true,
                    Some(pid),
                    Some(json!({ "type": "discharge_summaries", "title": "Discharge summary", "data": summaries })),
                    json!({ "count": summaries.len() }),
                ),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "search_diagnosis_history" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to search patient diagnosis history.");
            }
            let Some(q) = opt_str(&args, "query") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'query' (disease or condition keyword).");
            };
            let to = opt_str(&args, "to").unwrap_or(&today_s).to_string();
            let from = opt_str(&args, "from")
                .unwrap_or(&(ist_today() - chrono::Duration::days(365)).format("%Y-%m-%d").to_string())
                .to_string();
            if let Err(e) = assert_iso_date(&from) { return err_out(tool_name, "INVALID_ARGUMENTS", &e.to_string()); }
            if let Err(e) = assert_iso_date(&to) { return err_out(tool_name, "INVALID_ARGUMENTS", &e.to_string()); }
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            let terms: Vec<String> = q.to_ascii_lowercase().split_whitespace().map(String::from).collect();
            if terms.is_empty() {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'query' (disease or condition keyword).");
            }
            let (adm, dis) = tokio::join!(
                his.get_ip_movements(&from, &to, "0", "", "", "", "0", "0", pt, user.can_view_sensitive()),
                his.get_ip_movements(&from, &to, "1", "", "", "", "0", "0", pt, user.can_view_sensitive())
            );
            let (adm, dis) = match (adm, dis) {
                (Ok(a), Ok(d)) => (a, d),
                (Err(e), _) | (_, Err(e)) => return err_out(tool_name, "HIS_ERROR", &e.to_string()),
            };
            let matches_diag = |txt: &str| -> bool {
                let low = txt.to_ascii_lowercase();
                !low.trim().is_empty() && terms.iter().any(|t| low.contains(t.as_str()))
            };
            let doc_type = |txt: &str| -> &'static str {
                let low = txt.to_ascii_lowercase();
                if low.contains("suspect") || low.contains("provisional") || low.contains("probably") || low.contains("likely") || low.contains('?')
                    || low.contains("query") || low.contains("r/o") {
                    "suspected/provisional (source wording)"
                } else {
                    "documented (source wording)"
                }
            };
            let mut by_ip: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
            for r in adm.iter() {
                if matches_diag(&r.ip_diagnosis) {
                    by_ip.insert(r.ip_no.clone(), json!({
                        "patient_name": r.patient_name, "uhid": r.reg_no, "ip_no": r.ip_no,
                        "department": r.department, "admission_date": r.admission_date, "discharge_date": r.discharge_date,
                        "diagnosis_text": r.ip_diagnosis, "documentation_type": doc_type(&r.ip_diagnosis),
                        "source": "admission record"
                    }));
                }
            }
            for r in dis.iter() {
                if matches_diag(&r.ip_diagnosis) {
                    by_ip.insert(r.ip_no.clone(), json!({
                        "patient_name": r.patient_name, "uhid": r.reg_no, "ip_no": r.ip_no,
                        "department": r.department, "admission_date": r.admission_date, "discharge_date": r.discharge_date,
                        "diagnosis_text": r.ip_diagnosis, "documentation_type": doc_type(&r.ip_diagnosis),
                        "source": "discharge record"
                    }));
                }
            }
            let mut by_dept: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for v in by_ip.values() {
                let d = v.get("department").and_then(|x| x.as_str()).unwrap_or("").to_string();
                *by_dept.entry(if d.is_empty() { "Unknown".into() } else { d }).or_insert(0) += 1;
            }
            let matches: Vec<Value> = by_ip.values().cloned().collect();
            let total = matches.len();
            ok_out(
                tool_name,
                json!({
                    "query": q,
                    "range": format!("{from} to {to}"),
                    "patient_type": pt,
                    "distinct_admissions": total,
                    "by_department": by_dept,
                    "matches": matches.iter().take(60).collect::<Vec<_>>(),
                    "note": "Diagnosis text is shown as recorded in IP admission/discharge records. Documented vs suspected/provisional is decided only from the source wording. Diagnosis is never inferred from lab values. Monthly counts can be derived from admission_date."
                }),
                true,
                None,
                Some(json!({ "type": "data_table", "title": format!("Diagnosis history matches: {q}"), "data": matches.iter().take(60).collect::<Vec<_>>() })),
                json!({ "distinct_admissions": total, "range": format!("{from}..{to}") }),
            )
        }
        "search_conversations" => {
            let q = opt_str(&args, "query").unwrap_or("").trim().to_string();
            let from = match opt_str(&args, "from") {
                Some(d) => match assert_iso_date(d) { Ok(v) => Some(v), Err(e) => return err_out(tool_name, "INVALID_ARGUMENTS", &e.to_string()) },
                None => None,
            };
            let to = match opt_str(&args, "to") {
                Some(d) => match assert_iso_date(d) { Ok(v) => Some(v), Err(e) => return err_out(tool_name, "INVALID_ARGUMENTS", &e.to_string()) },
                None => None,
            };
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(10).clamp(1, 25);
            let like = if q.is_empty() {
                String::new()
            } else {
                format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
            };
            let ist = chrono::FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
            let fetched: Result<Vec<(Uuid, String, chrono::DateTime<chrono::Utc>, Option<String>)>, sqlx::Error> = sqlx::query_as(
                r#"
                SELECT c.id, c.title, c.updated_at,
                       (SELECT m.content FROM ai_messages m
                         WHERE m.conversation_id = c.id AND m.role IN ('user', 'assistant')
                           AND ($2 = '' OR m.content ILIKE $2 ESCAPE '\')
                         ORDER BY m.created_at DESC LIMIT 1) AS excerpt
                FROM ai_conversations c
                WHERE c.user_id = $1 AND c.is_archived = FALSE AND c.id <> $6
                  AND ($2 = '' OR c.title ILIKE $2 ESCAPE '\' OR EXISTS (
                        SELECT 1 FROM ai_messages m2 WHERE m2.conversation_id = c.id AND m2.content ILIKE $2 ESCAPE '\'))
                  AND ($3::date IS NULL OR (c.updated_at AT TIME ZONE 'Asia/Kolkata')::date >= $3::date)
                  AND ($4::date IS NULL OR (c.updated_at AT TIME ZONE 'Asia/Kolkata')::date <= $4::date)
                ORDER BY c.updated_at DESC
                LIMIT $5
                "#,
            )
            .bind(user.id)
            .bind(&like)
            .bind(from)
            .bind(to)
            .bind(limit)
            .bind(conversation_id)
            .fetch_all(&state.db)
            .await;
            match fetched {
                Ok(rows) => {
                    let items: Vec<Value> = rows.into_iter().map(|(id, title, updated_at, excerpt)| {
                        let mut ex = excerpt.unwrap_or_default();
                        ex = ex.split_whitespace().collect::<Vec<_>>().join(" ");
                        if ex.chars().count() > 240 { ex = ex.chars().take(240).collect::<String>() + "..."; }
                        json!({
                            "conversation_id": id,
                            "title": title,
                            "updated_at": updated_at.with_timezone(&ist).format("%d-%m-%Y %H:%M IST").to_string(),
                            "excerpt": ex
                        })
                    }).collect();
                    let count = items.len();
                    ok_out(
                        tool_name,
                        json!({
                            "query": q,
                            "from": from.map(|d| d.to_string()),
                            "to": to.map(|d| d.to_string()),
                            "match_count": count,
                            "matches": items,
                            "note": "Only the signed-in user's own earlier chats are searched. This tool cannot open or switch the chat on screen; give the matched title and date and ask the user to open it from the chat history sidebar."
                        }),
                        true,
                        None,
                        Some(json!({ "type": "data_table", "title": "Matching earlier conversations", "data": items.iter().take(25).collect::<Vec<_>>() })),
                        json!({ "match_count": count }),
                    )
                }
                Err(e) => err_out(tool_name, "CONVERSATION_SEARCH_FAILED", &e.to_string()),
            }
        }
        "get_conversation_details" => {
            let Some(cid_s) = opt_str(&args, "conversation_id") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing conversation_id.");
            };
            let Ok(cid) = Uuid::parse_str(cid_s) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "conversation_id must be a valid UUID.");
            };
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(30).clamp(1, 60);
            let ist = chrono::FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
            let conv: Result<Option<(String, chrono::DateTime<chrono::Utc>)>, sqlx::Error> = sqlx::query_as(
                "SELECT title, updated_at FROM ai_conversations WHERE id = $1 AND user_id = $2 AND is_archived = FALSE",
            )
            .bind(cid)
            .bind(user.id)
            .fetch_optional(&state.db)
            .await;
            let (title, updated_at) = match conv {
                Ok(Some(v)) => v,
                Ok(None) => return err_out(tool_name, "NOT_FOUND", "No earlier conversation with this ID belongs to your account."),
                Err(e) => return err_out(tool_name, "CONVERSATION_READ_FAILED", &e.to_string()),
            };
            let fetched: Result<Vec<(String, String, chrono::DateTime<chrono::Utc>)>, sqlx::Error> = sqlx::query_as(
                r#"
                SELECT role, content, created_at FROM (
                    SELECT role, content, created_at FROM ai_messages
                    WHERE conversation_id = $1 AND role IN ('user', 'assistant') AND content <> ''
                    ORDER BY created_at DESC LIMIT $2
                ) s ORDER BY created_at ASC
                "#,
            )
            .bind(cid)
            .bind(limit)
            .fetch_all(&state.db)
            .await;
            match fetched {
                Ok(rows) => {
                    let messages: Vec<Value> = rows.into_iter().map(|(role, content, at)| {
                        let c = if content.chars().count() > 1200 {
                            content.chars().take(1200).collect::<String>() + "..."
                        } else {
                            content
                        };
                        json!({
                            "role": role,
                            "at": at.with_timezone(&ist).format("%d-%m-%Y %H:%M IST").to_string(),
                            "content": c
                        })
                    }).collect();
                    let count = messages.len();
                    ok_out(
                        tool_name,
                        json!({
                            "conversation_id": cid,
                            "title": title,
                            "updated_at": updated_at.with_timezone(&ist).format("%d-%m-%Y %H:%M IST").to_string(),
                            "message_count": count,
                            "messages": messages,
                            "note": "Read-only history of an earlier conversation owned by this user. This tool cannot open or switch the chat on screen."
                        }),
                        true,
                        None,
                        Some(json!({ "type": "data_table", "title": format!("Earlier conversation: {title}"), "data": messages.iter().take(60).collect::<Vec<_>>() })),
                        json!({ "message_count": count, "title": title }),
                    )
                }
                Err(e) => err_out(tool_name, "CONVERSATION_READ_FAILED", &e.to_string()),
            }
        }
        "hrms_workforce_overview" => {
            const CACHE_KEY: &str = "aph:hrms:overview";
            let data = if let Some(cached) = state.realtime.cache_get(CACHE_KEY).await {
                serde_json::from_str::<Value>(&cached).ok()
            } else {
                None
            };
            let resolved = match data {
                Some(v) => Ok(v),
                None => match his.hrms_workforce_overview().await {
                    Ok(v) => {
                        if let Ok(s) = serde_json::to_string(&v) {
                            state.realtime.cache_set(CACHE_KEY, &s, 120).await;
                        }
                        Ok(v)
                    }
                    Err(e) => Err(e),
                },
            };
            match resolved {
                Ok(data) => ok_out(
                    tool_name,
                    json!({
                        "today_ist": today_s,
                        "overview": data,
                        "notes": {
                            "employee_scope": "The user-admin employee master and the HR master are separate. For HR employees, always check the resignation flag as well as the active flag.",
                            "stale_logins": "The login log keeps stale rows from browsers closed without logout; today's count uses the HIS server date.",
                            "attendance_payroll": "Live attendance and salary records are empty; the live category-entry table is not a per-employee daily attendance log."
                        }
                    }),
                    false,
                    None,
                    None,
                    json!({ "fo_users_active": data.get("fo_users_active"), "hr_employees_active": data.get("hr_employees_active") }),
                ),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_department_headcount" => match his.hrms_department_headcount(opt_str(&args, "department")).await {
            Ok(rows) => {
                let count = rows.len();
                let top: Vec<Value> = rows.iter().take(30).cloned().collect();
                ok_out(
                    tool_name,
                    json!({
                        "count": count,
                        "departments": rows.iter().take(200).collect::<Vec<_>>(),
                        "note": "Counts include all employees in the department; active_not_resigned uses ISNULL(bResign_Flag,0)=0 AND bActive=1."
                    }),
                    false,
                    None,
                    Some(json!({ "type": "data_table", "title": "HRMS department headcount", "data": top })),
                    json!({ "departments": count }),
                )
            }
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "hrms_employee_directory" => {
            if user.role.as_str() != "admin" {
                return denied_out(tool_name, "Only admin role can view the employee directory.");
            }
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50).clamp(1, 200) as usize;
            let active_only = args.get("active_only").and_then(|v| v.as_bool()).unwrap_or(true);
            let linked_only = args.get("linked_only").and_then(|v| v.as_bool()).unwrap_or(false);
            match his.hrms_employee_directory(
                opt_str(&args, "search"),
                opt_str(&args, "department"),
                opt_str(&args, "hr_department"),
                opt_str(&args, "branch"),
                active_only,
                linked_only,
                limit,
            ).await {
                Ok((rows, truncated)) => {
                    let count = rows.len();
                    ok_out(
                        tool_name,
                        json!({
                            "count": count,
                            "truncated": truncated,
                            "filters": { "active_only": active_only, "linked_only": linked_only },
                            "employees": rows,
                            "note": "Safe directory columns only. FrontOffice fields and HR fields are shown side by side when the employee has an HR link. Personal address, phone, DOB, bank, tax/government IDs, salary, password and medical details are never returned."
                        }),
                        true,
                        None,
                        Some(json!({ "type": "data_table", "title": "Employee directory", "data": rows })),
                        json!({ "count": count, "truncated": truncated }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_doctor_directory" => {
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50).clamp(1, 200) as usize;
            let active_only = args.get("active_only").and_then(|v| v.as_bool()).unwrap_or(true);
            let is_admin = user.role.as_str() == "admin";
            match his.hrms_doctor_directory(opt_str(&args, "search"), opt_str(&args, "department"), active_only, limit).await {
                Ok((mut rows, truncated)) => {
                    // Protect internal login usernames and roles from non-admin staff enumeration.
                    if !is_admin {
                        for row in &mut rows {
                            if let Some(obj) = row.as_object_mut() {
                                obj.remove("iUser_id");
                                obj.remove("login_name");
                                obj.remove("role_name");
                                obj.remove("user_active");
                            }
                        }
                    }
                    let count = rows.len();
                    ok_out(
                        tool_name,
                        json!({
                            "count": count,
                            "truncated": truncated,
                            "logins_included": is_admin,
                            "doctors": rows,
                            "note": if is_admin {
                                "Active doctor directory with linked user login accounts where present. Safe columns only."
                            } else {
                                "Public clinical doctor directory (internal login names and roles restricted to admin)."
                            }
                        }),
                        is_admin,
                        None,
                        Some(json!({ "type": "data_table", "title": if is_admin { "Doctor directory with logins" } else { "Doctor directory" }, "data": rows })),
                        json!({ "count": count, "truncated": truncated, "logins_included": is_admin }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_masters" => {
            let kind_opt = opt_str(&args, "kind");
            let cache_suffix: String = kind_opt
                .unwrap_or("all")
                .trim()
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(24)
                .collect();
            let cache_key = format!("aph:hrms:masters:{}", if cache_suffix.is_empty() { "all" } else { &cache_suffix });
            let cached = state
                .realtime
                .cache_get(&cache_key)
                .await
                .and_then(|s| serde_json::from_str::<Value>(&s).ok());
            let resolved = match cached {
                Some(v) => Ok(v),
                None => match his.hrms_masters(kind_opt).await {
                    Ok(v) => {
                        if let Ok(s) = serde_json::to_string(&v) {
                            state.realtime.cache_set(&cache_key, &s, 600).await;
                        }
                        Ok(v)
                    }
                    Err(e) => Err(e),
                },
            };
            match resolved {
                Ok(data) => {
                    let summary = data.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), json!(v.as_array().map(|a| a.len()).unwrap_or(0)))).collect::<serde_json::Map<String, Value>>()).unwrap_or_default();
                    ok_out(
                        tool_name,
                        json!({ "masters": data, "counts": summary }),
                        false,
                        None,
                        None,
                        json!({ "counts": summary }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_user_accounts" => {
            if user.role.as_str() != "admin" {
                return denied_out(tool_name, "Only admin role can view user login accounts.");
            }
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50).clamp(1, 200) as usize;
            let active_only = args.get("active_only").and_then(|v| v.as_bool()).unwrap_or(true);
            let superuser_qb = args.get("superuser_qb").and_then(|v| v.as_bool()).unwrap_or(false);
            match his.hrms_user_accounts(
                opt_str(&args, "search"),
                opt_str(&args, "role"),
                opt_str(&args, "user_type"),
                active_only,
                superuser_qb,
                limit,
            ).await {
                Ok((rows, truncated)) => {
                    let count = rows.len();
                    ok_out(
                        tool_name,
                        json!({
                            "count": count,
                            "truncated": truncated,
                            "filters": { "active_only": active_only, "superuser_qb": superuser_qb },
                            "accounts": rows,
                            "note": "Safe account columns only; passwords, password hashes, session tokens, digital signatures and secret identifiers are never returned."
                        }),
                        true,
                        None,
                        Some(json!({ "type": "data_table", "title": "User login accounts", "data": rows })),
                        json!({ "count": count, "truncated": truncated }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_user_360" => {
            if user.role.as_str() != "admin" {
                return denied_out(tool_name, "Only admin role can view full user 360 profiles.");
            }
            let Some(login) = opt_str(&args, "login") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'login'.");
            };
            match his.hrms_user_360(login).await {
                Ok(Some(data)) => ok_out(
                    tool_name,
                    data.clone(),
                    true,
                    None,
                    Some(json!({ "type": "data_table", "title": format!("User 360: {login}"), "data": data.get("account").cloned().map(|a| vec![a]).unwrap_or_default() })),
                    json!({ "found": true }),
                ),
                Ok(None) => ok_out(
                    tool_name,
                    json!({ "found": false, "login": login, "note": "No user account matched this login name." }),
                    false,
                    None,
                    None,
                    json!({ "found": false }),
                ),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_active_sessions" => {
            if user.role.as_str() != "admin" {
                return denied_out(tool_name, "Only admin role can view login sessions.");
            }
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100).clamp(1, 500) as usize;
            let hours = args.get("hours").and_then(|v| v.as_i64());
            match his.hrms_active_sessions(opt_str(&args, "date"), hours, opt_str(&args, "login"), opt_str(&args, "role"), limit).await {
                Ok((rows, summary)) => {
                    let count = rows.len();
                    ok_out(
                        tool_name,
                        json!({
                            "count": count,
                            "summary": summary,
                            "sessions": rows,
                            "note": "The login log is not cleared when users close the browser without logout, so stale rows from earlier days exist. Session tokens are never returned. Filter by date or hours for genuine recent sessions."
                        }),
                        true,
                        None,
                        Some(json!({ "type": "data_table", "title": "Recent login sessions with IP", "data": rows })),
                        json!({ "count": count }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_leave_records" => {
            if user.role.as_str() != "admin" {
                return denied_out(tool_name, "Only admin role can view HRMS leave records.");
            }
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100).clamp(1, 300) as usize;
            match his.hrms_leave_records(opt_str(&args, "employee"), opt_str(&args, "leave_type"), opt_str(&args, "from"), opt_str(&args, "to"), limit).await {
                Ok((rows, freshness)) => {
                    let count = rows.len();
                    ok_out(
                        tool_name,
                        json!({
                            "count": count,
                            "data_freshness": freshness,
                            "leave_records": rows,
                            "note": "HR leave records are historical and not currently updated. Always state the latest leave date from data_freshness and say the leave data is historical."
                        }),
                        true,
                        None,
                        Some(json!({ "type": "data_table", "title": "HRMS leave records (historical)", "data": rows })),
                        json!({ "count": count, "freshness": freshness }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "hrms_duty_roster" => {
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100).clamp(1, 300) as usize;
            match his.hrms_duty_roster(opt_str(&args, "from"), opt_str(&args, "to"), opt_str(&args, "shift"), limit).await {
                Ok((rows, freshness)) => {
                    let count = rows.len();
                    ok_out(
                        tool_name,
                        json!({
                            "count": count,
                            "data_freshness": freshness,
                            "roster_entries": rows,
                            "note": "HR duty roster day entries are historical and not currently updated. They have no employee id column, so filtering is by date or shift only. State the latest duty date and say the data is historical."
                        }),
                        false,
                        None,
                        Some(json!({ "type": "data_table", "title": "Duty roster (historical)", "data": rows })),
                        json!({ "count": count, "freshness": freshness }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        },
        "patient_journey" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id.");
            };
            match his.get_patient_journey(&pid, user.role.can_access_lab_results(), user.role.can_access_discharge_summary()).await {
                Ok(events) => ok_out(tool_name, json!({ "patient_id": pid, "events": events }), true, Some(pid.clone()), Some(json!({ "type": "patient_journey", "title": format!("Timeline for {pid}"), "data": events })), json!({ "events": events.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "compare_patients" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized.");
            }
            let Some(pa) = pat_or_ctx(&["patient_a", "a"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_a.");
            };
            match his.compare_patients(&pa, opt_str(&args, "patient_b"), opt_str(&args, "test"), opt_str(&args, "a_date"), opt_str(&args, "b_date")).await {
                Ok(cmp) => ok_out(tool_name, cmp, true, Some(pa), None, json!({ "compared": true })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_op_statistics" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            match his.get_op_statistics(from, to, opt_str(&args, "department"), pt).await {
                Ok(stats) => {
                    let mut compact = stats.clone();
                    compact.by_department.truncate(12);
                    ok_out(tool_name, serde_json::to_value(&compact).unwrap_or(Value::Null), false, None, Some(json!({ "type": "op_stats", "title": format!("OP statistics ({from} to {to})"), "data": stats })), json!({ "original": stats.original_visits, "zpatient": stats.zpatient_visits }))
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_ip_census" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            let rpt = if opt_str(&args, "ward").is_some() || tool_name.contains("ward") { "2" } else { "1" };
            match his.get_ip_census(from, to, rpt, "0", "0", pt).await {
                Ok(mut census) => {
                    if let Some(d) = opt_str(&args, "department").map(|s| s.to_ascii_lowercase()) {
                        census.rows.retain(|r| r.label.to_ascii_lowercase().contains(&d));
                    }
                    if let Some(w) = opt_str(&args, "ward").map(|s| s.to_ascii_lowercase()) {
                        census.rows.retain(|r| r.label.to_ascii_lowercase().contains(&w));
                    }
                    let mut compact = census.clone();
                    compact.rows.retain(|r| r.active_current > 0 || r.adm_total > 0 || r.dis_total > 0);
                    compact.rows.truncate(15);
                    ok_out(tool_name, serde_json::to_value(&compact).unwrap_or(Value::Null), false, None, Some(json!({ "type": "ip_census", "title": format!("IP census ({pt})"), "data": census })), json!({ "opening": census.totals.opening, "adm": census.totals.adm_total, "dis": census.totals.dis_total, "active": census.totals.active_current }))
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_active_inpatients" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized.");
            }
            let date = opt_str(&args, "date").unwrap_or(&today_s);
            let pt = opt_str(&args, "patient_type").unwrap_or("original");
            match his.get_active_inpatients(date, opt_str(&args, "department"), opt_str(&args, "ward"), pt).await {
                Ok(rows) => ok_out(tool_name, json!({ "date": date, "patient_type": pt, "count": rows.len(), "sample_inpatients": rows.iter().take(12).collect::<Vec<_>>() }), true, None, Some(json!({ "type": "active_inpatients", "title": format!("Active inpatients ({})", rows.len()), "data": rows.iter().take(40).collect::<Vec<_>>() })), json!({ "active_count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_bed_availability" => match his.get_bed_availability(opt_str(&args, "ward")).await {
            Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "data_table", "title": "Ward bed availability", "data": data.get("by_ward").cloned().unwrap_or(json!([])) })), json!({ "total_beds": data.get("total_beds") })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "list_lab_tests" => match his.list_lab_tests(opt_str(&args, "query").unwrap_or("")).await {
            Ok(tests) => ok_out(tool_name, json!({ "count": tests.len(), "tests": tests }), false, None, None, json!({ "count": tests.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_lab_daily_statistics" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_lab_daily_statistics(from, to).await {
                Ok(data) => {
                    let row = data.get("stats").cloned().unwrap_or_else(|| json!({}));
                    let mut row_obj = row;
                    if let Some(obj) = row_obj.as_object_mut() {
                        obj.insert("from".into(), json!(from));
                        obj.insert("to".into(), json!(to));
                    }
                    ok_out(
                        tool_name,
                        data.clone(),
                        false,
                        None,
                        Some(json!({ "type": "data_table", "title": format!("Lab statistics ({from} to {to})"), "data": [row_obj] })),
                        json!({ "range": format!("{from}..{to}") }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        // ─── Radiology & PACS ────────────────────────────────────────────────
        "search_radiology_reports" => {
            if !user.role.can_access_radiology() {
                return denied_out(tool_name, "Not authorized to view radiology records.");
            }
            let from = opt_str(&args, "from").unwrap_or(&default_from_30);
            let to = opt_str(&args, "to").unwrap_or(&today_s);
            match his.search_radiology_reports(opt_str(&args, "patient").or(active_uhid), from, to, opt_str(&args, "modality"), opt_str(&args, "status")).await {
                Ok(data) => ok_out(tool_name, data.clone(), true, opt_str(&args, "patient").map(|s| s.into()), Some(json!({ "type": "data_table", "title": "Radiology & PACS studies", "data": data.get("studies").cloned().unwrap_or(json!([])) })), json!({ "count": data.get("count") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_radiology_statistics" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_radiology_statistics(from, to).await {
                Ok(data) => {
                    let card_data = data.get("by_modality").cloned().unwrap_or_else(|| json!([]));
                    ok_out(
                        tool_name,
                        data,
                        false,
                        None,
                        Some(json!({ "type": "data_table", "title": format!("Radiology statistics ({from} to {to})"), "data": card_data })),
                        json!({ "range": format!("{from}..{to}") }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        // ─── Pharmacy ────────────────────────────────────────────────────────
        "search_medications" => match his.search_medications(opt_str(&args, "query").unwrap_or("")).await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "medications": rows }), false, None, Some(json!({ "type": "data_table", "title": "Drug catalog matches", "data": rows.iter().take(25).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_patient_medications" => {
            if !user.role.can_access_pharmacy() {
                return denied_out(tool_name, "Not authorized to view patient medications.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id.");
            };
            match his.get_patient_medications(&pid).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "medications": rows.iter().take(25).collect::<Vec<_>>() }), true, Some(pid), Some(json!({ "type": "data_table", "title": "Dispensed medications", "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_pharmacy_stock" => match his.get_pharmacy_stock(opt_str(&args, "drug"), opt_str(&args, "store_id")).await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "batches": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": "Pharmacy batch stock", "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "batches": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_low_stock_items" => match his.get_low_stock_items(opt_str(&args, "store_id")).await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "items": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": "Low stock items (<= Reorder)", "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_expired_stock" => {
            let days = args.get("days").and_then(|v| v.as_i64()).unwrap_or(90) as i32;
            let inc_exp = args.get("include_expired").and_then(|v| v.as_bool()).unwrap_or(false);
            match his.get_expired_or_expiring_stock(days, inc_exp, opt_str(&args, "store_id")).await {
                Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "data_table", "title": if inc_exp { "Expired stock batches" } else { "Near-expiry batches" }, "data": data.get("items").cloned().unwrap_or(json!([])) })), json!({ "summary": data.get("summary") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_pharmacy_sales" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let inc_z = args.get("include_zpatient").and_then(|v| v.as_bool()).unwrap_or(false);
            match his.get_pharmacy_sales_summary(from, to, inc_z).await {
                Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "pharmacy_sales", "title": format!("Pharmacy sales ({from} to {to})"), "data": data })), json!({ "totals": data.get("totals") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_pharmacy_returns" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_pharmacy_returns(from, to).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "returns": rows }), false, None, Some(json!({ "type": "data_table", "title": "Pharmacy sales returns", "data": rows })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_pharmacy_stores" => match his.get_pharmacy_stores().await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "stores": rows.iter().take(40).collect::<Vec<_>>() }), false, None, None, json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_purchase_orders" => match his.get_purchase_orders(args.get("days").and_then(|v| v.as_i64()).unwrap_or(30) as i32).await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "purchase_orders": rows }), false, None, Some(json!({ "type": "data_table", "title": "Recent purchase orders", "data": rows.iter().take(25).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_grn_receipts" => match his.get_grn_receipts(args.get("days").and_then(|v| v.as_i64()).unwrap_or(30) as i32).await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "grn_receipts": rows }), false, None, Some(json!({ "type": "data_table", "title": "Recent GRN receipts", "data": rows.iter().take(25).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_store_directory" => match his.get_store_directory().await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "stores": rows.iter().take(200).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": "Active stores", "data": rows.iter().take(50).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_store_hierarchy" => match his.get_store_hierarchy().await {
            Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "by_type": rows }), false, None, Some(json!({ "type": "data_table", "title": "Stock by store type tier", "data": rows })), json!({ "count": rows.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_store_valuation" => {
            let sid = opt_str(&args, "store_id");
            match his.get_store_valuation(sid.and_then(|v| v.parse::<i32>().ok())).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "stores": rows }), false, None, Some(json!({ "type": "data_table", "title": "Stock valuation by store", "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_batch_stock" => {
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(60) as i32;
            match his.get_store_batch_stock(opt_str(&args, "drug"), opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "batches": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": "Batch stock", "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "batches": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_flow" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let sid = opt_str(&args, "store_id").and_then(|v| v.parse::<i32>().ok());
            match his.get_store_flow_by_store(from, to, sid).await {
                Ok(rows) => {
                    let sum = |k: &str| rows.iter().filter_map(|r| r.get(k).and_then(|v| v.as_i64())).sum::<i64>();
                    let totals = json!({
                        "pos": sum("pos"),
                        "grns": sum("grns"),
                        "indents": sum("indents"),
                        "transfers": sum("transfers"),
                        "dispenses": sum("dispenses")
                    });
                    let card = json!({ "type": "data_table", "title": format!("Store flow ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() });
                    ok_out(tool_name, json!({ "from": from, "to": to, "stores": rows.iter().take(40).collect::<Vec<_>>(), "totals": totals }), false, None, Some(card), json!({ "count": rows.len() }))
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_reorder" => {
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50) as i32;
            match his.get_store_reorder(opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "items": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": "Reorder / low stock items", "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_expired_batches" => {
            let days = args.get("days").and_then(|v| v.as_i64()).unwrap_or(90) as i32;
            let inc = args.get("include_expired").and_then(|v| v.as_bool()).unwrap_or(false);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100) as i32;
            match his.get_store_expired_batches(days, inc, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "batches": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": if inc { "Expired batches" } else { "Near-expiry batches" }, "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_stock_as_of" => {
            let date = opt_str(&args, "date").unwrap_or(&today_s);
            match his.get_stock_as_of(date, opt_str(&args, "store_id")).await {
                Ok(rows) => ok_out(tool_name, json!({ "date": date, "count": rows.len(), "rows": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("Stock snapshot as of {date}"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len(), "date": date })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_ledger" => {
            let date = opt_str(&args, "date").unwrap_or(&today_s);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100) as i32;
            match his.get_store_ledger(date, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "date": date, "count": rows.len(), "movements": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("Stock ledger ({date})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len(), "date": date })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_department_usage" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100) as i32;
            match his.get_store_department_usage(from, to, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "from": from, "to": to, "count": rows.len(), "usage": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("Department usage ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_adjustments" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100) as i32;
            match his.get_store_adjustments(from, to, limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "from": from, "to": to, "count": rows.len(), "adjustments": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("Stock adjustments ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_indent_pipeline" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50) as i32;
            match his.get_indent_pipeline(from, to, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "from": from, "to": to, "count": rows.len(), "indents": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("Indent pipeline ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_grn_trace" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(100) as i32;
            match his.get_grn_trace(from, to, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "from": from, "to": to, "count": rows.len(), "trace": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("GRN to batch trace ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_purchase_orders_by_store" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50) as i32;
            match his.get_purchase_orders_by_store(from, to, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "from": from, "to": to, "count": rows.len(), "purchase_orders": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("Purchase orders ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_grn_receipts_by_store" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(50) as i32;
            match his.get_grn_receipts_by_store(from, to, opt_str(&args, "store_id"), limit).await {
                Ok(rows) => ok_out(tool_name, json!({ "from": from, "to": to, "count": rows.len(), "grn_receipts": rows.iter().take(25).collect::<Vec<_>>() }), false, None, Some(json!({ "type": "data_table", "title": format!("GRN receipts ({from} to {to})"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_movement_types" => {
            let days = args.get("days").and_then(|v| v.as_i64()).unwrap_or(30) as i32;
            match his.get_movement_types(days).await {
                Ok(rows) => ok_out(tool_name, json!({ "days": days, "count": rows.len(), "types": rows }), false, None, Some(json!({ "type": "data_table", "title": format!("Stock movement types (last {days} days)"), "data": rows.iter().take(30).collect::<Vec<_>>() })), json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_store_dashboard" => match his.get_store_dashboard().await {
            Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "table_generate", "title": "Store dashboard snapshot", "rows": data.get("by_store").cloned().unwrap_or(json!([])) })), json!({ "dashboard": true })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        // ─── Billing ─────────────────────────────────────────────────────────
        "get_patient_bill" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized to view billing details.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id.");
            };
            match his.get_patient_bills(&pid).await {
                Ok(data) => ok_out(tool_name, data, true, Some(pid), None, json!({ "fetched": true })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_ip_running_charges" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized.");
            }
            let Some(ip) = opt_str(&args, "ip_no") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing ip_no.");
            };
            match his.get_ip_running_charges(ip).await {
                Ok(data) => ok_out(tool_name, data.clone(), true, Some(ip.into()), Some(json!({ "type": "data_table", "title": format!("Running IP charges ({ip})"), "data": data.get("charges").cloned().unwrap_or(json!([])) })), json!({ "unbilled_total": data.get("unbilled_total") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_billing_statistics" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_billing_statistics(from, to).await {
                Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "billing_stats", "title": format!("Billing summary ({from} to {to})"), "data": data })), json!({ "range": format!("{from}..{to}") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_daily_collection" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_billing_collections(from, to).await {
                Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "data_table", "title": format!("Collections ({from} to {to})"), "data": data.get("breakdown").cloned().unwrap_or(json!([])) })), json!({ "total_collected": data.get("total_collected") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_department_revenue" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_department_revenue(from, to).await {
                Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "data_table", "title": format!("Revenue matrix ({from} to {to})"), "data": data.get("groups").cloned().unwrap_or(json!([])) })), json!({ "total_revenue": data.get("total_revenue") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_outstanding_balance" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized.");
            }
            match his.get_outstanding_receivables().await {
                Ok(data) => ok_out(tool_name, data.clone(), false, None, Some(json!({ "type": "data_table", "title": "Outstanding receivables", "data": data.get("by_source").cloned().unwrap_or(json!([])) })), json!({ "total_balance_due": data.get("total_balance_due") })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "get_refund_history" => {
            if !user.role.can_access_billing() {
                return denied_out(tool_name, "Not authorized.");
            }
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            match his.get_refund_history(from, to).await {
                Ok(rows) => ok_out(tool_name, json!({ "count": rows.len(), "refunds": rows }), false, None, None, json!({ "count": rows.len() })),
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        // ─── Masters ─────────────────────────────────────────────────────────
        "get_departments" => match his.get_departments().await {
            Ok(d) => ok_out(tool_name, json!({ "count": d.len(), "departments": d }), false, None, None, json!({ "count": d.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_doctors" => match his.get_doctors(opt_str(&args, "department")).await {
            Ok(d) => ok_out(tool_name, json!({ "count": d.len(), "doctors": d.iter().take(60).collect::<Vec<_>>() }), false, None, None, json!({ "count": d.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_wards" => match his.get_wards(opt_str(&args, "department")).await {
            Ok(w) => ok_out(tool_name, json!({ "count": w.len(), "wards": w }), false, None, None, json!({ "count": w.len() })),
            Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
        },
        "get_hospital_masters" => {
            let (d, w, doc, s, pt) = tokio::join!(his.get_departments(), his.get_wards(None), his.get_doctors(None), his.get_pharmacy_stores(), his.get_patient_types());
            ok_out(tool_name, json!({
                "departments": d.map(|x| x.len()).unwrap_or(0),
                "wards": w.map(|x| x.len()).unwrap_or(0),
                "doctors": doc.map(|x| x.len()).unwrap_or(0),
                "pharmacy_stores": s.map(|x| x.len()).unwrap_or(0),
                "patient_types": pt.unwrap_or_default()
            }), false, None, None, json!({ "masters": true }))
        }
        // ─── Hospital Analytics ──────────────────────────────────────────────
        "get_hospital_overview" => {
            let from = opt_str(&args, "from").unwrap_or(&today_s);
            let to = opt_str(&args, "to").unwrap_or(from);
            let (op, ip, lab, ph, rev) = tokio::join!(
                his.get_op_statistics(from, to, None, "original"),
                his.get_ip_census(from, to, "1", "0", "0", "original"),
                his.get_lab_daily_statistics(from, to),
                his.get_pharmacy_sales_summary(from, to, false),
                his.get_department_revenue(from, to)
            );
            let out_val = json!({
                "range": format!("{from} to {to}"),
                "op": op.ok().map(|o| json!({"original": o.original_visits, "zpatient": o.zpatient_visits, "new": o.original_new, "review": o.original_review})),
                "ip": ip.ok().map(|i| i.totals),
                "lab": lab.ok(),
                "pharmacy": ph.ok().and_then(|p| p.get("totals").cloned()),
                "revenue_total": if user.role.can_access_billing() { rev.ok().and_then(|r| r.get("total_revenue").cloned()) } else { Some(json!("Restricted")) }
            });
            ok_out(tool_name, out_val, false, None, None, json!({ "overview": true }))
        }
        "compare_reporting_periods" => {
            let fa = opt_str(&args, "from_a").unwrap_or(&today_s);
            let ta = opt_str(&args, "to_a").unwrap_or(fa);
            let fb = opt_str(&args, "from_b").unwrap_or(&today_s);
            let tb = opt_str(&args, "to_b").unwrap_or(fb);
            let (op_a, op_b) = tokio::join!(his.get_op_statistics(fa, ta, None, "original"), his.get_op_statistics(fb, tb, None, "original"));
            ok_out(tool_name, json!({
                "period_a": op_a.ok().map(|o| json!({"range": format!("{fa}..{ta}"), "original": o.original_visits, "zpatient": o.zpatient_visits})),
                "period_b": op_b.ok().map(|o| json!({"range": format!("{fb}..{tb}"), "original": o.original_visits, "zpatient": o.zpatient_visits}))
            }), false, None, None, json!({ "compared": true }))
        }
        // ─── Data Analytics, Docs, DB Metadata, Infra, Agent ─────────────────
        "data_statistics" => ok_out(tool_name, compute_data_statistics(&opt_f64_vec(&args, "values")), false, None, None, json!({ "computed": true })),
        "data_correlation" => ok_out(tool_name, compute_correlation(&opt_f64_vec(&args, "x"), &opt_f64_vec(&args, "y")), false, None, None, json!({ "computed": true })),
        "data_anomaly_detection" => ok_out(tool_name, detect_anomalies(&opt_f64_vec(&args, "values"), args.get("z_threshold").and_then(|v| v.as_f64()).unwrap_or(2.0)), false, None, None, json!({ "computed": true })),
        "data_forecast" => ok_out(tool_name, compute_linear_forecast(&opt_f64_vec(&args, "values"), args.get("periods").and_then(|v| v.as_u64()).unwrap_or(3) as usize), false, None, None, json!({ "computed": true })),
        "chart_generate" => {
            let title = opt_str(&args, "title").unwrap_or("Chart");
            let chart_type = opt_str(&args, "chart_type").unwrap_or("bar");
            let labels: Vec<String> = args.get("labels").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let values = opt_f64_vec(&args, "values");
            ok_out(tool_name, json!({ "title": title, "chart_type": chart_type, "points": labels.len() }), false, None, Some(json!({ "type": "chart", "title": title, "data": { "chart_type": chart_type, "labels": labels, "values": values } })), json!({ "points": labels.len() }))
        }
        "table_generate" => {
            let title = opt_str(&args, "title").unwrap_or("Data table");
            let rows = args.get("rows").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            ok_out(tool_name, json!({ "title": title, "rows": rows.len() }), false, None, Some(json!({ "type": "data_table", "title": title, "data": rows })), json!({ "rows": rows.len() }))
        }
        "document_search" => {
            let q = opt_str(&args, "query").unwrap_or("");
            let chunks = retrieve_relevant_chunks(&state.db, q, 6).await;
            ok_out(tool_name, json!({ "matches": chunks.into_iter().map(|c| json!({"title": c.0, "category": c.1, "excerpt": c.2})).collect::<Vec<_>>() }), false, None, None, json!({ "searched": true }))
        }
        "get_patient_visit_history" => {
            if !user.role.can_access_clinical_data() {
                return denied_out(tool_name, "Not authorized to view patient visit history.");
            }
            let Some(pid) = pat_or_ctx(&["patient_id", "id", "query"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id (UHID, IP number, or name).");
            };
            let inc_z = args.get("include_zpatient").and_then(|v| v.as_bool()).unwrap_or(false);
            let min_y = args.get("min_years").and_then(|v| v.as_i64());
            match his.get_patient_visit_history_progressive(&pid, inc_z, min_y).await {
                Ok(data) => {
                    let mut out = ok_out(
                        tool_name,
                        data.clone(),
                        true,
                        data.get("uhid").and_then(|v| v.as_str()).map(String::from),
                        Some(json!({
                            "type": "data_table",
                            "title": format!("Visit history: {} ({} total in last {}y)", data.get("patient_name").and_then(|v| v.as_str()).unwrap_or(""), data.get("total_visits_in_window").and_then(|v| v.as_u64()).unwrap_or(0), data.get("matched_window_years").and_then(|v| v.as_i64()).unwrap_or(1)),
                            "data": data.get("recent_visits").cloned().unwrap_or(json!([]))
                        })),
                        json!({
                            "window_years": data.get("matched_window_years"),
                            "op_visits": data.get("op_visits_in_window"),
                            "ip_admissions": data.get("ip_admissions_in_window"),
                            "all_time_total": data.get("all_time_total_visits")
                        }),
                    );
                    if let (Some(u), Some(nm)) = (data.get("uhid").and_then(|v| v.as_str()), data.get("patient_name").and_then(|v| v.as_str())) {
                        out.updated_patient_context = Some((u.into(), None, nm.into(), "ORIGINAL".into(), String::new()));
                    }
                    out
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "generate_patient_lab_pdf" | "generate_patient_discharge_pdf" => {
            let is_lab_pdf = spec.handler_key == "generate_patient_lab_pdf";
            if is_lab_pdf && !user.role.can_access_lab_results() {
                return denied_out(tool_name, "Not authorized to export laboratory reports.");
            }
            if !is_lab_pdf && !user.role.can_access_discharge_summary() {
                return denied_out(tool_name, "Not authorized to export discharge summaries.");
            }
            let Some(pid_arg) = pat_or_ctx(&["patient_id", "id", "uhid", "ip_no"]) else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing patient_id (UHID, IP number, or name).");
            };
            let custom_summary = opt_str(&args, "custom_summary");
            let profile = match his.get_patient_profile(&pid_arg, None, user.can_view_sensitive(), true, true).await {
                Ok(p) => p,
                Err(e) => return err_out(tool_name, "PATIENT_LOOKUP_FAILED", &e.to_string()),
            };
            let latest_ip = profile.active_admission.as_ref().or_else(|| profile.ip_history.first());
            let clean_name: String = profile.patient_name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>().split('_').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("_");
            let c_get = |k: &str| profile.contact.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let info = json!({
                "patient_name": profile.patient_name,
                "uhid": profile.uhid,
                "ip_no": latest_ip.map(|a| a.ip_no.as_str()).unwrap_or(""),
                "age": profile.age,
                "gender": profile.gender,
                "age_gender": format!("{} / {}", profile.age, profile.gender),
                "classification": format!("{} ({})", profile.classification, profile.patient_type),
                "department": latest_ip.map(|a| a.department.as_str()).unwrap_or(""),
                "ward": latest_ip.map(|a| a.ward.as_str()).unwrap_or(""),
                "bed_no": latest_ip.map(|a| a.bed_no.as_str()).unwrap_or(""),
                "ward_bed": latest_ip.map(|a| format!("{} / Bed {}", a.ward, a.bed_no)).unwrap_or_default(),
                "doctor": latest_ip.map(|a| a.doctor.as_str()).unwrap_or(""),
                "admission_date": latest_ip.map(|a| a.admission_date.as_str()).unwrap_or(""),
                "discharge_date": latest_ip.map(|a| a.discharge_date.as_str()).unwrap_or(""),
                "discharge_type": latest_ip.map(|a| a.discharge_type.as_str()).unwrap_or(""),
                "abha_id": c_get("abha_id"),
                "relation": c_get("relation"),
                "relation_name": c_get("relation_name"),
                "relation_full": format!("{} {}", c_get("relation"), c_get("relation_name")).trim().to_string(),
                "mobile": c_get("mobile"),
                "mobile_wa": format!("Mob: {} | WA: {}", c_get("mobile"), c_get("whatsapp_no")),
                "email": c_get("email"),
                "address": c_get("address"),
                "dob": c_get("dob"),
                "mlc": format!("{} / {}", c_get("mlc"), c_get("mlc_record_number"))
            });

            let pat_id_val = profile.pat_id.clone().unwrap_or_default();
            let (filename, pdf_bytes, row_count) = if is_lab_pdf {
                let f_iso = opt_str(&args, "from").unwrap_or(&default_from_90);
                let t_iso = opt_str(&args, "to").unwrap_or(&today_s);
                let analytes = if !pat_id_val.is_empty() {
                    his.fetch_patient_lab_analytes_for_pdf(&pat_id_val, f_iso, t_iso).await.unwrap_or_default()
                } else {
                    Vec::new()
                };
                let bytes = crate::export::build_patient_lab_report_pdf(&info, &analytes, custom_summary);
                (format!("{}_{}_Lab_Report.pdf", profile.uhid, clean_name), bytes, analytes.len())
            } else {
                let ds_opt = if !pat_id_val.is_empty() {
                    his.fetch_patient_discharge_for_pdf(&pat_id_val, opt_str(&args, "ip_no")).await.ok().flatten()
                } else {
                    None
                };
                let bytes = crate::export::build_patient_discharge_report_pdf(&info, ds_opt.as_ref(), custom_summary);
                (format!("{}_{}_Discharge_Report.pdf", profile.uhid, clean_name), bytes, if ds_opt.is_some() { 1 } else { 0 })
            };

            let rendered = crate::export::RenderedExport {
                filename: filename.clone(),
                format: "pdf".into(),
                content_type: "application/pdf".into(),
                headers: vec!["UHID".into(), "Patient".into(), "Type".into()],
                rows: vec![vec![profile.uhid.clone(), profile.patient_name.clone(), if is_lab_pdf { "Lab Report" } else { "Discharge Report" }.into()]],
                json_rows: vec![],
                bytes: pdf_bytes,
            };
            match crate::export::store_export_file(&state.db, &state.storage, user.id, Some(conversation_id), rendered, None, true).await {
                Ok(mut meta) => {
                    meta.row_count = row_count;
                    let mv = serde_json::to_value(&meta).unwrap_or(Value::Null);
                    let mut out = ok_out(
                        tool_name,
                        json!({
                            "export_id": meta.export_id,
                            "filename": meta.filename,
                            "format": "pdf",
                            "patient_uhid": profile.uhid,
                            "records_included": row_count,
                            "size_bytes": meta.size_bytes,
                            "download_url": meta.download_url,
                            "custom_summary_included": custom_summary.is_some(),
                            "note": "Hospital PDF report card is now displayed on screen for download."
                        }),
                        true,
                        Some(profile.uhid.clone()),
                        Some(json!({ "type": "export_file", "title": filename, "data": mv })),
                        json!({ "pdf": if is_lab_pdf { "lab" } else { "discharge" }, "records": row_count, "bytes": meta.size_bytes }),
                    );
                    out.updated_patient_context = Some((profile.uhid.clone(), latest_ip.map(|a| a.ip_no.clone()), profile.patient_name.clone(), profile.classification.clone(), latest_ip.map(|a| a.department.clone()).unwrap_or_default()));
                    out
                }
                Err(e) => err_out(tool_name, "EXPORT_STORAGE_FAILED", &e.to_string()),
            }
        }
        "export_data" => {
            let inferred_fmt = match tool_name {
                "generate_pdf" => "pdf",
                "generate_excel" => "xlsx",
                "generate_docx" => "docx",
                "generate_csv" => "csv",
                "generate_json" => "json",
                "generate_txt" => "txt",
                "generate_xml" => "xml",
                _ => "pdf",
            };
            let format = opt_str(&args, "format").unwrap_or(inferred_fmt);
            let result_numbers: Vec<usize> = args
                .get("result_numbers")
                .or_else(|| args.get("results"))
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect())
                .unwrap_or_default();
            let raw_cols: Option<Vec<Value>> = args.get("columns").and_then(|v| v.as_array()).cloned();
            let global_df = opt_str(&args, "date_format");
            let include_answers = args.get("include_answers").and_then(|v| v.as_bool()).unwrap_or(false);

            let mut rows: Vec<Value> = Vec::new();
            let mut answers_text: Option<String> = None;
            let mut contains_phi = false;
            let mut default_title = "APH_HIS_Export".to_string();

            if let Some(direct_rows) = args.get("rows").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) {
                rows = direct_rows.clone();
                contains_phi = rows.iter().any(|r| r.get("uhid").is_some() || r.get("reg_no").is_some() || r.get("patient_name").is_some() || r.get("ip_no").is_some());
            } else {
                let (mut cards, qa) = crate::export::load_conversation_cards(&state.db, user.id, conversation_id)
                    .await
                    .unwrap_or_default();
                for tc in turn_cards {
                    if tc.get("type").and_then(|v| v.as_str()) != Some("export_file") {
                        cards.push(tc.clone());
                    }
                }
                let selected: Vec<&Value> = if result_numbers.is_empty() {
                    cards.iter().collect()
                } else {
                    cards
                        .iter()
                        .enumerate()
                        .filter(|(idx, c)| {
                            let num = c.get("resultNumber").and_then(|v| v.as_u64()).map(|n| n as usize).unwrap_or(idx + 1);
                            result_numbers.contains(&num)
                        })
                        .map(|(_, c)| c)
                        .collect()
                };
                if selected.is_empty() {
                    return err_out(tool_name, "NO_DATA_TO_EXPORT", "No result table found yet in this conversation. Retrieve the patient/report data first, or pass 'rows' directly.");
                }
                if let Some(t) = selected.last().and_then(|c| c.get("title").and_then(|v| v.as_str())) {
                    default_title = t.to_string();
                }
                // If user didn't pass result_numbers, default to the latest result table unless include_answers is true.
                let use_cards: Vec<&Value> = if result_numbers.is_empty() && !include_answers && selected.len() > 1 {
                    vec![*selected.last().unwrap()]
                } else {
                    selected
                };
                for c in use_cards {
                    let ct = c.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if matches!(ct, "discharge_report" | "ip_admissions" | "op_history" | "patient_matches" | "patient_profile" | "lab_results" | "lab_detail" | "lab_orders" | "active_inpatients" | "discharge_summaries" | "patient_journey") {
                        contains_phi = true;
                    }
                    rows.extend(crate::export::extract_rows_from_card(c));
                }
                if include_answers && !qa.is_empty() {
                    answers_text = Some(qa.into_iter().map(|(r, c)| format!("[{}]: {}", if r == "user" { "Question" } else { "Melma" }, c)).collect::<Vec<_>>().join("\n\n"));
                }
            }

            if rows.is_empty() {
                return err_out(tool_name, "NO_ROWS", "The selected result has 0 rows to export.");
            }
            let title = opt_str(&args, "title").unwrap_or(&default_title);
            let rendered = match crate::export::render_export(&rows, format, title, raw_cols.as_ref(), global_df, answers_text.as_deref()) {
                Ok(r) => r,
                Err(e) => return err_out(tool_name, "EXPORT_FAILED", &e.to_string()),
            };
            // When exporting as PNG image, also store in ai_attachments so it renders inline
            // with full-screen zoom/rotate/download preview (and zero external cloud PHI exposure).
            let png_bytes_opt = if rendered.format == "png" {
                Some((rendered.filename.clone(), rendered.bytes.clone()))
            } else {
                None
            };
            match crate::export::store_export_file(&state.db, &state.storage, user.id, Some(conversation_id), rendered, global_df.map(String::from), contains_phi).await {
                Ok(meta) => {
                    let meta_val = serde_json::to_value(&meta).unwrap_or(Value::Null);
                    let mut ui_card = json!({ "type": "export_file", "title": meta.filename, "data": meta_val });
                    let mut note = "A downloadable file card is now displayed on screen.".to_string();
                    if let Some((png_name, png_bytes)) = png_bytes_opt {
                        state.storage.ensure_bucket().await;
                        let obj_key = format!("ai/{conversation_id}/{}-{png_name}", uuid::Uuid::new_v4());
                        if let Ok(sha) = state.storage.put_object(&obj_key, &png_bytes, "image/png").await {
                            if let Ok((att_id,)) = sqlx::query_as::<_, (uuid::Uuid,)>(
                                r#"
                                INSERT INTO ai_attachments
                                  (conversation_id, user_id, object_key, original_name, mime_type, size_bytes, sha256_hex, extracted_kind)
                                VALUES ($1, $2, $3, $4, 'image/png', $5, $6, 'image')
                                RETURNING id
                                "#,
                            )
                            .bind(conversation_id)
                            .bind(user.id)
                            .bind(&obj_key)
                            .bind(&png_name)
                            .bind(png_bytes.len() as i64)
                            .bind(&sha)
                            .fetch_one(&state.db)
                            .await
                            {
                                note = "An exact, readable PNG image card is now displayed on screen (click to view full-screen or download). No patient data was sent to external image clouds.".to_string();
                                ui_card = json!({
                                    "type": "generated_image",
                                    "data": {
                                        "id": att_id,
                                        "original_name": png_name,
                                        "mime_type": "image/png",
                                        "size_bytes": png_bytes.len(),
                                        "download_url": format!("/api/v1/ai/attachments/{att_id}/download"),
                                        "is_image": true,
                                        "prompt": format!("Exact data render: {title}"),
                                        "provider": "local-renderer",
                                        "model": "pdftoppm-180dpi",
                                        "size": "PNG"
                                    }
                                });
                            }
                        }
                    }
                    ok_out(
                        tool_name,
                        json!({
                            "export_id": meta.export_id,
                            "filename": meta.filename,
                            "format": meta.format,
                            "row_count": meta.row_count,
                            "size_bytes": meta.size_bytes,
                            "columns": meta.columns,
                            "date_format_applied": meta.date_format_applied,
                            "download_url": meta.download_url,
                            "note": "A downloadable file card is now displayed on screen."
                        }),
                        contains_phi,
                        None,
                        Some(json!({ "type": "export_file", "title": meta.filename, "data": meta_val })),
                        json!({ "format": meta.format, "rows": meta.row_count, "bytes": meta.size_bytes }),
                    )
                }
                Err(e) => err_out(tool_name, "EXPORT_STORAGE_FAILED", &e.to_string()),
            }
        }
        "generate_csv" => {
            let rows = args.get("rows").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let csv = csv_from_rows(&rows);
            ok_out(tool_name, json!({ "rows": rows.len(), "csv": csv }), false, None, None, json!({ "rows": rows.len() }))
        }
        "generate_report" => ok_out(tool_name, args.clone(), false, None, None, json!({ "report": true })),
        "database_list" => ok_out(tool_name, json!({ "databases": ["postgres (aph_his_chat)", "kmch_frontoffice (read-only)", "KMCH_Lab (read-only)", "KMCH_Pharmacy (read-only)", "KMCH_Billing (read-only)", "KMCH_Radiology (read-only)"] }), false, None, None, json!({ "count": 6 })),
        "database_tables" => ok_out(tool_name, get_db_tables_metadata(state, opt_str(&args, "database").unwrap_or("postgres")).await, false, None, None, json!({ "inspected": true })),
        "system_health" => ok_out(tool_name, get_infra_status(state).await, false, None, None, json!({ "checked": true })),
        "tool_discover" => {
            let q = opt_str(&args, "query").unwrap_or("").to_ascii_lowercase();
            let toks: Vec<&str> = q.split_whitespace().collect();
            let matches: Vec<Value> = all_tool_specs()
                .into_iter()
                .filter(|s| s.implementation_status == "implemented" && s.enabled)
                .filter(|s| {
                    if toks.is_empty() { return true; }
                    let hay = format!("{} {} {}", s.tool_name, s.category, s.description).to_ascii_lowercase();
                    toks.iter().any(|t| hay.contains(t))
                })
                .take(12)
                .map(|s| json!({ "tool_name": s.tool_name, "category": s.category, "description": s.description }))
                .collect();
            let names: Vec<String> = matches.iter().filter_map(|v| v.get("tool_name").and_then(|x| x.as_str()).map(String::from)).collect();
            let mut out = ok_out(tool_name, json!({ "discovered": matches, "note": "Discovered tools are now loaded and callable in the next step." }), false, None, None, json!({ "count": names.len() }));
            out.discovered_tools = names;
            out
        }
        "agent_memory_save" => {
            let topic = opt_str(&args, "topic").unwrap_or("note");
            let content = opt_str(&args, "content").unwrap_or("");
            if content.is_empty() {
                return err_out(tool_name, "INVALID_ARGUMENTS", "content is required");
            }
            let _ = sqlx::query("INSERT INTO agent_memories (user_id, topic, content) VALUES ($1, $2, $3)")
                .bind(user.id)
                .bind(topic)
                .bind(content)
                .execute(&state.db)
                .await;
            ok_out(tool_name, json!({ "saved": true, "topic": topic }), false, None, None, json!({ "saved": true }))
        }
        "agent_memory_search" => {
            let q = format!("%{}%", opt_str(&args, "query").unwrap_or(""));
            let rows: Vec<(String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
                "SELECT topic, content, created_at FROM agent_memories WHERE user_id = $1 AND (topic ILIKE $2 OR content ILIKE $2) ORDER BY created_at DESC LIMIT 10",
            )
            .bind(user.id)
            .bind(&q)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
            ok_out(tool_name, json!({ "memories": rows.into_iter().map(|r| json!({"topic": r.0, "content": r.1, "created_at": r.2})).collect::<Vec<_>>() }), false, None, None, json!({ "searched": true }))
        }
        "agent_trace" => {
            let lim = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(15).clamp(1, 50);
            let rows: Vec<(String, String, Option<i32>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
                "SELECT tool_name, status, duration_ms, created_at FROM ai_tool_calls WHERE conversation_id = $1 ORDER BY created_at DESC LIMIT $2",
            )
            .bind(conversation_id)
            .bind(lim)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
            ok_out(tool_name, json!({ "trace": rows.into_iter().map(|r| json!({"tool_name": r.0, "status": r.1, "duration_ms": r.2, "created_at": r.3})).collect::<Vec<_>>() }), false, None, None, json!({ "checked": true }))
        }
        "plan_task" => ok_out(tool_name, args.clone(), false, None, None, json!({ "planned": true })),
        // ─── Radiology DICOM metadata & comparison ───────────────────────────
        "get_dicom_study_details" => {
            if !user.role.can_access_radiology() {
                return denied_out(tool_name, "Not authorized to view radiology records.");
            }
            let patient = opt_str(&args, "patient").or(active_uhid);
            let from = opt_str(&args, "from").unwrap_or(&default_from_90);
            let to = opt_str(&args, "to").unwrap_or(&today_s);
            let order_filter = opt_str(&args, "order_id");
            match his.search_radiology_reports(patient, from, to, opt_str(&args, "modality"), None).await {
                Ok(data) => {
                    let mut studies = data.get("studies").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                    if let Some(oid) = order_filter {
                        studies.retain(|s| {
                            s.get("order_id")
                                .and_then(|v| v.as_str())
                                .map(|x| x == oid || x.contains(oid))
                                .unwrap_or(false)
                        });
                    }
                    let meta: Vec<Value> = studies
                        .iter()
                        .take(20)
                        .map(|s| {
                            json!({
                                "study_instance": s.get("rad_no").cloned().unwrap_or(Value::Null),
                                "order_id": s.get("order_id").cloned().unwrap_or(Value::Null),
                                "study_date": s.get("order_dt").cloned().unwrap_or(Value::Null),
                                "modality": s.get("modality").cloned().unwrap_or(Value::Null),
                                "procedure": s.get("procedure_name").cloned().unwrap_or(Value::Null),
                                "description": s.get("scan_description").cloned().unwrap_or(Value::Null),
                                "approved": s.get("approved").cloned().unwrap_or(Value::Null),
                                "urgent": s.get("is_urgent").cloned().unwrap_or(Value::Null),
                                "pacs_status": s.get("pacs_status").cloned().unwrap_or(Value::Null),
                                "pacs_sent_dt": s.get("pacs_sent_dt").cloned().unwrap_or(Value::Null),
                                "source": "EMR_Rad_Orders + PACS_Denormalize_info_Log"
                            })
                        })
                        .collect();
                    let count = meta.len();
                    let note = if count == 0 {
                        "No matching PACS/DICOM study metadata found for these filters. Binary DICOM retrieval (DICOMweb) is not configured; only live PACS dispatch metadata is shown."
                    } else {
                        "Live PACS dispatch metadata from hospital HIS. Binary DICOM files are not downloaded."
                    };
                    ok_out(
                        tool_name,
                        json!({ "order_id": order_filter, "from": from, "to": to, "count": count, "dicom_studies": meta, "note": note }),
                        true,
                        patient.map(|s| s.to_string()),
                        Some(json!({ "type": "data_table", "title": "DICOM study metadata", "data": meta })),
                        json!({ "count": count }),
                    )
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        "compare_radiology_reports" => {
            if !user.role.can_access_radiology() {
                return denied_out(tool_name, "Not authorized to view radiology records.");
            }
            let Some(pa) = opt_str(&args, "patient_a") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'patient_a' argument.");
            };
            let pb = opt_str(&args, "patient_b");
            let modality = opt_str(&args, "modality");
            let from_a = opt_str(&args, "from_a").or_else(|| opt_str(&args, "from")).unwrap_or(&default_from_90);
            let to_a = opt_str(&args, "to_a").or_else(|| opt_str(&args, "to")).unwrap_or(&today_s);
            let from_b = opt_str(&args, "from_b").unwrap_or(from_a);
            let to_b = opt_str(&args, "to_b").unwrap_or(to_a);
            let (res_a, res_b) = tokio::join!(
                his.search_radiology_reports(Some(pa), from_a, to_a, modality, None),
                async {
                    if let Some(pb) = pb {
                        his.search_radiology_reports(Some(pb), from_b, to_b, modality, None).await.ok()
                    } else {
                        None
                    }
                }
            );
            match res_a {
                Ok(a) => {
                    let pick = |v: &Value| -> Vec<Value> {
                        v.get("studies").and_then(|x| x.as_array()).map(|arr| arr.iter().take(10).cloned().collect()).unwrap_or_default()
                    };
                    let studies_a = pick(&a);
                    let studies_b = res_b.as_ref().map(pick).unwrap_or_default();
                    let latest = |list: &[Value]| -> Value {
                        list.first().map(|s| json!({
                            "order_id": s.get("order_id"), "order_dt": s.get("order_dt"), "modality": s.get("modality"),
                            "procedure": s.get("procedure_name"), "description": s.get("scan_description"), "approved": s.get("approved")
                        })).unwrap_or(Value::Null)
                    };
                    let summary = json!({
                        "a_count": a.get("showing").cloned().unwrap_or(json!(studies_a.len())),
                        "b_count": res_b.as_ref().and_then(|b| b.get("showing")).cloned().unwrap_or(json!(studies_b.len())),
                        "a_latest": latest(&studies_a),
                        "b_latest": latest(&studies_b)
                    });
                    let mut data = json!({
                        "patient_a": pa,
                        "range_a": format!("{from_a}..{to_a}"),
                        "patient_b": pb,
                        "range_b": if pb.is_some() { json!(format!("{from_b}..{to_b}")) } else { Value::Null },
                        "studies_a": studies_a,
                        "studies_b": studies_b,
                        "comparison": summary
                    });
                    if res_b.is_none() && pb.is_some() {
                        if let Some(obj) = data.as_object_mut() {
                            obj.insert("note_b".into(), json!("Could not fetch or find studies for patient_b with the given filters."));
                        }
                    }
                    ok_out(tool_name, data, true, Some(pa.to_string()), None, json!({ "compared": true }))
                }
                Err(e) => err_out(tool_name, "HIS_ERROR", &e.to_string()),
            }
        }
        // ─── Document parsing / OCR / Speech ─────────────────────────────────
        "read_xlsx" => match integ::load_file_arg(state, &state.db, conversation_id, &args).await {
            Ok((filename, _mime, bytes)) => match integ::extract_xlsx(&bytes) {
                Ok(workbook) => {
                    let sheets = workbook.get("sheet_count").cloned().unwrap_or(json!(0));
                    let rows = workbook.get("total_rows").cloned().unwrap_or(json!(0));
                    ok_out(
                        tool_name,
                        json!({ "filename": filename, "workbook": workbook }),
                        true,
                        None,
                        None,
                        json!({ "sheets": sheets, "rows": rows }),
                    )
                }
                Err(e) => err_out(tool_name, "DOCUMENT_PARSE_ERROR", &e),
            },
            Err(e) => err_out(tool_name, "INVALID_ARGUMENTS", &e),
        },
        "read_pptx" => match integ::load_file_arg(state, &state.db, conversation_id, &args).await {
            Ok((filename, _mime, bytes)) => match integ::extract_pptx(&bytes) {
                Ok(deck) => {
                    let slides = deck.get("slide_count").cloned().unwrap_or(json!(0));
                    ok_out(
                        tool_name,
                        json!({ "filename": filename, "deck": deck }),
                        true,
                        None,
                        None,
                        json!({ "slides": slides }),
                    )
                }
                Err(e) => err_out(tool_name, "DOCUMENT_PARSE_ERROR", &e),
            },
            Err(e) => err_out(tool_name, "INVALID_ARGUMENTS", &e),
        },
        "read_scanned_pdf" => match integ::load_file_arg(state, &state.db, conversation_id, &args).await {
            Ok((filename, mime, bytes)) => {
                let extracted = integ::extract_pdf_text(&bytes);
                let (text, source) = match extracted {
                    Ok(t) if t.trim().chars().count() >= 40 => (t, "embedded_text"),
                    _ => {
                        let mime_clean = if mime.contains("pdf") { mime.as_str() } else { "application/pdf" };
                        match integ::ocr_document_via_vision(state, &bytes, mime_clean, &filename).await {
                            Ok(t) => (t, "vision_ocr"),
                            Err(e) => {
                                return err_out(
                                    tool_name,
                                    "OCR_FAILED",
                                    &format!("No embedded text could be extracted from this PDF and vision OCR failed: {e}"),
                                )
                            }
                        }
                    }
                };
                let chars = text.chars().count();
                ok_out(
                    tool_name,
                    json!({ "filename": filename, "source": source, "chars": chars, "text": text }),
                    true,
                    None,
                    None,
                    json!({ "source": source, "chars": chars }),
                )
            }
            Err(e) => err_out(tool_name, "INVALID_ARGUMENTS", &e),
        },
        "image_ocr" => match integ::load_file_arg(state, &state.db, conversation_id, &args).await {
            Ok((filename, mime, bytes)) => {
                let mime_clean = if mime.is_empty() || mime == "application/octet-stream" { integ::guess_mime(&filename) } else { &mime };
                match integ::ocr_document_via_vision(state, &bytes, mime_clean, &filename).await {
                    Ok(text) => {
                        let chars = text.chars().count();
                        ok_out(
                            tool_name,
                            json!({ "filename": filename, "mime_type": mime_clean, "chars": chars, "text": text }),
                            true,
                            None,
                            None,
                            json!({ "chars": chars }),
                        )
                    }
                    Err(e) => err_out(tool_name, "OCR_FAILED", &e),
                }
            }
            Err(e) => err_out(tool_name, "INVALID_ARGUMENTS", &e),
        },
        "speech_to_text" => match integ::load_file_arg(state, &state.db, conversation_id, &args).await {
            Ok((filename, mime, bytes)) => {
                let mime_clean = if mime.is_empty() || mime == "application/octet-stream" { integ::guess_mime(&filename) } else { &mime };
                match integ::transcribe_audio(state, &bytes, &filename, mime_clean, opt_str(&args, "language"), opt_str(&args, "model")).await {
                    Ok(data) => {
                        let text = data.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        ok_out(
                            tool_name,
                            json!({ "filename": filename, "transcription": data, "text": text }),
                            true,
                            None,
                            None,
                            json!({ "chars": text.chars().count() }),
                        )
                    }
                    Err(e) => err_out(tool_name, "TRANSCRIPTION_FAILED", &e),
                }
            }
            Err(e) => err_out(tool_name, "INVALID_ARGUMENTS", &e),
        },
        "text_to_speech" => {
            let Some(text) = opt_str(&args, "text") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'text' argument.");
            };
            match integ::text_to_speech(text, opt_str(&args, "language_code"), opt_str(&args, "speaker"), args.get("pace").and_then(|v| v.as_f64())).await {
                Ok(data) => {
                    if data.get("configured").and_then(|v| v.as_bool()) == Some(false) {
                        return err_out(
                            tool_name,
                            "CONFIG_REQUIRED",
                            data.get("message").and_then(|v| v.as_str()).unwrap_or("Text-to-speech is not configured."),
                        );
                    }
                    let chars = text.chars().count();
                    ok_out(tool_name, data, false, None, None, json!({ "chars": chars }))
                }
                Err(e) => err_out(tool_name, "TTS_FAILED", &e),
            }
        }
        "image_generate" => {
            let Some(prompt) = opt_str(&args, "prompt") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'prompt' argument.");
            };
            match integ::generate_image(prompt, opt_str(&args, "size")).await {
                Ok(mut data) => {
                    let b64 = data.get("image_base64").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let mime = data.get("mime_type").and_then(|v| v.as_str()).unwrap_or("image/jpeg").to_string();
                    let ext = data.get("ext").and_then(|v| v.as_str()).unwrap_or("jpg").to_string();
                    let provider = data.get("provider").and_then(|v| v.as_str()).unwrap_or("cloudflare").to_string();
                    let model = data.get("model").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let size = data.get("size").and_then(|v| v.as_str()).unwrap_or("1024x1024").to_string();

                    // Persist generated image to MinIO + ai_attachments so it renders cleanly in a UI card
                    // without stuffing large base64 strings back into the LLM context.
                    let mut card: Option<Value> = None;
                    if !b64.is_empty() {
                        if let Ok(img_bytes) = integ::b64_decode(&b64) {
                            if !img_bytes.is_empty() {
                                state.storage.ensure_bucket().await;
                                let fname = format!("generated_{}.{}", &uuid::Uuid::new_v4().simple().to_string()[..8], ext);
                                let obj_key = format!("ai/{conversation_id}/{}-{fname}", uuid::Uuid::new_v4());
                                if let Ok(sha) = state.storage.put_object(&obj_key, &img_bytes, &mime).await {
                                    if let Ok((att_id,)) = sqlx::query_as::<_, (uuid::Uuid,)>(
                                        r#"
                                        INSERT INTO ai_attachments
                                          (conversation_id, user_id, object_key, original_name, mime_type, size_bytes, sha256_hex, extracted_kind)
                                        VALUES ($1, $2, $3, $4, $5, $6, $7, 'image')
                                        RETURNING id
                                        "#,
                                    )
                                    .bind(conversation_id)
                                    .bind(user.id)
                                    .bind(&obj_key)
                                    .bind(&fname)
                                    .bind(&mime)
                                    .bind(img_bytes.len() as i64)
                                    .bind(&sha)
                                    .fetch_one(&state.db)
                                    .await
                                    {
                                        let dl = format!("/api/v1/ai/attachments/{att_id}/download");
                                        if let Some(obj) = data.as_object_mut() {
                                            obj.remove("image_base64");
                                            obj.insert("attachment_id".into(), json!(att_id));
                                            obj.insert("filename".into(), json!(fname));
                                            obj.insert("download_url".into(), json!(dl));
                                            obj.insert("size_bytes".into(), json!(img_bytes.len()));
                                        }
                                        card = Some(json!({
                                            "type": "generated_image",
                                            "data": {
                                                "id": att_id,
                                                "original_name": fname,
                                                "mime_type": mime,
                                                "size_bytes": img_bytes.len(),
                                                "download_url": dl,
                                                "is_image": true,
                                                "prompt": prompt,
                                                "provider": provider,
                                                "model": model,
                                                "size": size
                                            }
                                        }));
                                    }
                                }
                            }
                        }
                    }
                    ok_out(tool_name, data, false, None, card, json!({ "generated": true, "provider": provider, "model": model }))
                }
                Err(e) => err_out(tool_name, "IMAGE_GEN_FAILED", &e),
            }
        }
        // ─── Web / GitHub / Communication integrations ───────────────────────
        "web_search" => {
            let Some(query) = opt_str(&args, "query") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'query' argument.");
            };
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
            match integ::web_search(query, limit).await {
                Ok(data) => {
                    let count = data.get("count").cloned().unwrap_or(json!(0));
                    ok_out(tool_name, data, false, None, None, json!({ "results": count }))
                }
                Err(e) => err_out(tool_name, "WEB_SEARCH_FAILED", &e),
            }
        }
        "web_fetch" => {
            let Some(url) = opt_str(&args, "url") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'url' argument.");
            };
            match integ::web_fetch(url).await {
                Ok(data) => ok_out(tool_name, data, false, None, None, json!({ "fetched": true })),
                Err(e) => err_out(tool_name, "WEB_FETCH_FAILED", &e),
            }
        }
        "github_pr_review" => match integ::github_pr_review(&args).await {
            Ok(data) => {
                let notes = data.get("review_notes").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                ok_out(tool_name, data, false, None, None, json!({ "review_notes": notes }))
            }
            Err(e) => err_out(tool_name, "GITHUB_ERROR", &e),
        },
        "send_email" => match integ::send_email(&args).await {
            Ok(data) => ok_out(tool_name, data, true, None, None, json!({ "sent": true })),
            Err(e) => err_out(tool_name, "EMAIL_FAILED", &e),
        },
        "send_whatsapp_message" => match integ::send_whatsapp_message(&args).await {
            Ok(data) => ok_out(tool_name, data, true, None, None, json!({ "sent": true })),
            Err(e) => err_out(tool_name, "WHATSAPP_FAILED", &e),
        },
        "send_sms" => match integ::send_sms(&args).await {
            Ok(data) => ok_out(tool_name, data, true, None, None, json!({ "sent": true })),
            Err(e) => err_out(tool_name, "SMS_FAILED", &e),
        },
        "create_calendar_event" => match integ::create_calendar_event(&args).await {
            Ok(data) => ok_out(tool_name, data, false, None, None, json!({ "created": true })),
            Err(e) => err_out(tool_name, "CALENDAR_FAILED", &e),
        },
        _ => err_out(tool_name, "NOT_IMPLEMENTED", &format!("Handler '{}' is not active or requires external credentials.", spec.handler_key)),
    }
}
        "generate_image" => {
            let Some(prompt) = opt_str(&args, "prompt") else {
                return err_out(tool_name, "INVALID_ARGUMENTS", "Missing required 'prompt' argument.");
            };
            let provider_req = opt_str(&args, "provider").unwrap_or("auto");
            let width = args.get("width").and_then(|v| v.as_i64()).unwrap_or(1024).clamp(256, 2048);
            let height = args.get("height").and_then(|v| v.as_i64()).unwrap_or(1024).clamp(256, 2048);
            let count = args.get("count").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 4);

            let base_url = std::env::var("IMAGE_CONNECTOR_URL")
                .ok()
                .map(|s| s.trim().trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "http://image-connector:8095".to_string());
            let internal_key = std::env::var("IMAGE_CONNECTOR_INTERNAL_KEY").unwrap_or_default();
            if internal_key.trim().is_empty() {
                return err_out(tool_name, "IMAGE_CONNECTOR_UNCONFIGURED", "IMAGE_CONNECTOR_INTERNAL_KEY is not configured.");
            }

            let client = match reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
            {
                Ok(c) => c,
                Err(e) => return err_out(tool_name, "HTTP_CLIENT_ERROR", &e.to_string()),
            };

            let submit = client
                .post(format!("{base_url}/api/images/generate"))
                .header("x-internal-service-key", internal_key.trim())
                .header("x-user-id", user.id.to_string())
                .header("x-user-role", user.role.as_str())
                .header("x-username", &user.username)
                .header("x-user-name", &user.full_name)
                .json(&json!({
                    "prompt": prompt,
                    "provider": provider_req,
                    "conversation_id": conversation_id,
                    "width": width,
                    "height": height,
                    "count": count
                }))
                .send()
                .await;

            let resp = match submit {
                Ok(r) => r,
                Err(e) => return err_out(tool_name, "IMAGE_CONNECTOR_UNREACHABLE", &format!("Could not reach image-connector: {e}")),
            };
            let status_code = resp.status();
            let env_val: Value = resp.json().await.unwrap_or(Value::Null);
            if !status_code.is_success() {
                let msg = env_val.pointer("/error/message").and_then(|v| v.as_str()).unwrap_or("Image generation request failed.");
                return err_out(tool_name, "IMAGE_GEN_FAILED", msg);
            }

            let mut job = env_val.get("data").cloned().unwrap_or(Value::Null);
            let job_id = job.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mut job_status = job.get("status").and_then(|v| v.as_str()).unwrap_or("queued").to_string();

            // Wait briefly for instant API providers (pollinations/gemini-api) to complete in-turn.
            if (job_status == "queued" || job_status == "running") && !job_id.is_empty() {
                for _ in 0..10 {
                    tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                    if let Ok(pr) = client
                        .get(format!("{base_url}/api/images/jobs/{job_id}"))
                        .header("x-internal-service-key", internal_key.trim())
                        .header("x-user-id", user.id.to_string())
                        .header("x-user-role", user.role.as_str())
                        .send()
                        .await
                    {
                        if let Ok(pv) = pr.json::<Value>().await {
                            if let Some(d) = pv.get("data") {
                                job = d.clone();
                                job_status = job.get("status").and_then(|v| v.as_str()).unwrap_or(&job_status).to_string();
                                if matches!(job_status.as_str(), "completed" | "failed" | "cancelled" | "waiting_for_user") {
                                    break;
                                }
                            }
                        }
                    }
                }
            }

            let prov = job.get("provider_id").and_then(|v| v.as_str()).unwrap_or(provider_req);
            let card = json!({
                "type": "generated_image_job",
                "data": job
            });
            let note = match job_status.as_str() {
                "completed" => format!("Image generated via {prov} and displayed on screen."),
                "waiting_for_user" => format!("Google Flow job {job_id} is waiting for you to approve, generate, and download the image in Image Studio."),
                "failed" => job.get("error_message").and_then(|v| v.as_str()).unwrap_or("Generation failed.").to_string(),
                _ => format!("Image generation job {job_id} is {job_status} via {prov}. Live progress is shown in the card."),
            };
            ok_out(
                tool_name,
                json!({ "job": job, "status": job_status, "provider": prov, "message": note }),
                false,
                None,
                Some(card),
                json!({ "job_id": job_id, "provider": prov, "status": job_status }),
            )
        }

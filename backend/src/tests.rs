use chrono::NaiveDate;

use crate::{
    ai::{
        analytics_tools::{compute_correlation, compute_data_statistics, compute_linear_forecast, csv_from_rows, detect_anomalies},
        knowledge::{chunk_text, extract_text_from_upload},
        provider::parse_completion_response,
        registry::{all_tool_specs, select_openai_tools_for_query},
    },
    auth::Role,
    config::LlmProviderConfig,
    his::{
        classify_lab_scope,
        client::parse_lab_html,
        evaluate_lab_flag, extract_order_link, extract_pat_id,
        guard::{
            assert_iso_date, assert_readonly_endpoint, assert_readonly_sql, clamp_date_range,
            sanitize_ip_no, sanitize_sql_text,
        },
        his_dt_to_display, is_zpatient_label, iso_to_display_dmy, iso_to_his_mdy,
        mask_sensitive_value, parse_numeric_value, resolve_natural_date_range,
        sanitize_discharge_html, strip_html,
    },
    storage::validate_upload,
};

#[test]
fn test_sql_readonly_guard_blocks_writes_and_injection() {
    assert!(assert_readonly_sql("Use kmch_frontoffice; SELECT COUNT(*) FROM OPStatisticsView").is_ok());
    assert!(assert_readonly_sql("Use kmch_frontoffice EXEC CensusRpt_KMCTC_new @Fromdate='12/26/2026 00:00'").is_ok());
    assert!(assert_readonly_sql("Use KMCH_Lab EXEC LabTestResultHistoryQB @FromDate='12/26/2026 00:00'").is_ok());

    assert!(assert_readonly_sql("DELETE FROM Mast_Patient WHERE iPat_id = 1").is_err());
    assert!(assert_readonly_sql("INSERT INTO Mast_Patient VALUES (1)").is_err());
    assert!(assert_readonly_sql("UPDATE Mast_Patient SET cPat_Name='x'").is_err());
    assert!(assert_readonly_sql("DROP TABLE Mast_Patient").is_err());
    assert!(assert_readonly_sql("SELECT * FROM Mast_Patient -- comment").is_err());
    assert!(assert_readonly_sql("EXEC xp_cmdshell 'whoami'").is_err());
    assert!(assert_readonly_sql("EXEC sp_arbitrary_write_proc").is_err());
}

#[test]
fn test_endpoint_guard_blocks_write_asmx() {
    assert!(assert_readonly_endpoint("https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1").is_ok());
    assert!(assert_readonly_endpoint("https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/fnsave").is_err());
    assert!(assert_readonly_endpoint("https://emr.mapims.edu.in/BB15SE/Lab/wsLabServices.asmx/Uploadfile").is_err());
    assert!(assert_readonly_endpoint("https://emr.mapims.edu.in/BB15SE/ward/WebService/IPSearchWard.asmx/fnDeletePressore").is_err());
}

#[test]
fn test_sanitization_and_date_rules() {
    assert_eq!(iso_to_his_mdy("2026-12-26").unwrap(), "12/26/2026");
    assert_eq!(iso_to_display_dmy("2026-12-26"), "26-12-2026");
    assert_eq!(his_dt_to_display("2026-12-26 14:35:00"), "26-12-2026 14:35");
    assert!(assert_iso_date("2026-13-01").is_err());
    assert_eq!(sanitize_sql_text("Arun'; DROP TABLE x;--", 40), "Arun DROP TABLE x--");
    assert_eq!(sanitize_ip_no("ip 0012345").unwrap(), "IP0012345");

    let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
    let (f, t) = resolve_natural_date_range("last 7 days", today).unwrap();
    assert_eq!(f.format("%Y-%m-%d").to_string(), "2026-12-20");
    assert_eq!(t.format("%Y-%m-%d").to_string(), "2026-12-26");
    assert!(clamp_date_range(f, t, 7).is_ok());
    assert!(clamp_date_range(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), today, 90).is_err());
}

#[test]
fn test_zpatient_and_html_stripping() {
    assert!(is_zpatient_label("ZPATIENT"));
    assert!(is_zpatient_label(" zpatient "));
    assert!(!is_zpatient_label("General"));

    let cell = r#"<div><a href="javascript:fnOpen('../FrontOfficeCS/PatientDemographic.aspx?patid=998877')">SYNTHETIC PATIENT</a></div>"#;
    assert_eq!(strip_html(cell), "SYNTHETIC PATIENT");
    assert_eq!(extract_pat_id(cell).as_deref(), Some("998877"));

    let dirty_summary = "<p>Final Diagnosis: Viral Fever</p><script>alert(1)</script><iframe src='evil'></iframe>";
    let clean = sanitize_discharge_html(dirty_summary);
    assert!(clean.contains("Viral Fever"));
    assert!(!clean.contains("<script"));
    assert!(!clean.contains("<iframe"));
}

#[test]
fn test_lab_order_link_scope_and_flagging() {
    let routine = r#"<a href="javascript:fnViewDataURL('LAB RESULT VIEW','../Lab/LabResultHis.aspx?action=Search&Orderid=555123');">555123</a>"#;
    let info = extract_order_link("https://emr.mapims.edu.in/BB15SE", routine);
    assert_eq!(info.order_id.as_deref(), Some("555123"));
    assert!(!info.is_culture);
    assert!(info.report_url.unwrap().contains("LabResultHis.aspx?action=Search&Orderid=555123"));

    let culture = r#"<a href="../Lab/LabCultureResultHis.aspx?action=Search&Orderid=777999">777999</a>"#;
    let cinfo = extract_order_link("https://emr.mapims.edu.in/BB15SE", culture);
    assert!(cinfo.is_culture);

    let none_info = extract_order_link("https://emr.mapims.edu.in/BB15SE", "");
    assert!(none_info.order_id.is_none());
    assert!(none_info.report_url.is_none());

    assert_eq!(classify_lab_scope("OP"), ("OP", None));
    assert_eq!(classify_lab_scope("IP IP00012345"), ("IP", Some("IP00012345".into())));

    assert_eq!(parse_numeric_value("3.8"), Some(3.8));
    assert_eq!(evaluate_lab_flag("3.8", "0.7 - 1.3 mg/dL"), Some("high"));
    assert_eq!(evaluate_lab_flag("0.4", "0.7 - 1.3 mg/dL"), Some("low"));
    assert_eq!(evaluate_lab_flag("1.0", "0.7 - 1.3 mg/dL"), Some("normal"));
    assert_eq!(evaluate_lab_flag("150", "< 140 mg/dL"), Some("high"));
    assert_eq!(evaluate_lab_flag("45", "> 60 mL/min"), Some("low"));
}

#[test]
fn test_lab_html_table_parsing() {
    let html = r#"
      <html><body>
        <table id="OrdID">
          <tr><td>BIOCHEMISTRY</td></tr>
          <tr class="trtest"><td>skip</td><td>skip</td><td>skip</td></tr>
          <tr><td>Serum Creatinine</td><td>3.4</td><td>0.7 - 1.3 mg/dL</td></tr>
          <tr><td>Blood Urea</td><td>28</td><td>15 - 45 mg/dL</td></tr>
        </table>
      </body></html>
    "#;
    let (analytes, _) = parse_lab_html(html, "12345", false);
    assert_eq!(analytes.len(), 2);
    assert_eq!(analytes[0].section, "BIOCHEMISTRY");
    assert_eq!(analytes[0].test, "Serum Creatinine");
    assert_eq!(analytes[0].numeric_value, Some(3.4));
    assert_eq!(analytes[0].flag.as_deref(), Some("high"));
    assert_eq!(analytes[1].flag.as_deref(), Some("normal"));
}

#[test]
fn test_openai_tool_call_parsing_preserves_extra_content() {
    let provider = LlmProviderConfig {
        id: "gemini".into(),
        name: "Gemini".into(),
        base_url: "https://example.invalid".into(),
        api_key: "dummy".into(),
        model: "gemini-3.5-flash-lite".into(),
        is_local: false,
        supports_tools: true,
    };
    let sample = r#"{
      "model": "gemini-3.5-flash-lite",
      "choices": [{
        "finish_reason": "tool_calls",
        "message": {
          "role": "assistant",
          "tool_calls": [{
            "id": "call_123",
            "type": "function",
            "extra_content": { "google": { "thought_signature": "sig_abc" } },
            "function": {
              "name": "search_lab_results",
              "arguments": "{\"test\":\"serum creatinine\",\"min\":3}"
            }
          }]
        }
      }],
      "usage": { "prompt_tokens": 120, "completion_tokens": 25 }
    }"#;

    let res = parse_completion_response(sample, &provider, &["Groq".into()]).unwrap();
    assert_eq!(res.finish_reason, "tool_calls");
    assert_eq!(res.tool_calls.len(), 1);
    assert_eq!(res.tool_calls[0].function.name, "search_lab_results");
    assert!(res.tool_calls[0].extra_content.is_some());
    assert_eq!(res.switched_from, vec!["Groq".to_string()]);

    // Foreign tool_calls (no Gemini thought_signature) must flatten before failing over into Gemini.
    let foreign_msgs = vec![
        crate::ai::provider::ChatCompletionMessage {
            role: "assistant".into(),
            content: None,
            tool_calls: Some(vec![crate::ai::provider::ToolCallItem {
                id: "call_g1".into(),
                kind: "function".into(),
                function: crate::ai::provider::ToolFunctionCall {
                    name: "get_op_statistics".into(),
                    arguments: "{}".into(),
                },
                extra_content: None,
            }]),
            tool_call_id: None,
        },
        crate::ai::provider::ChatCompletionMessage {
            role: "tool".into(),
            content: Some("{\"original_visits\":100}".into()),
            tool_calls: None,
            tool_call_id: Some("call_g1".into()),
        },
    ];
    let flattened = crate::ai::provider::flatten_foreign_tool_history(&foreign_msgs);
    assert_eq!(flattened.len(), 2);
    assert!(flattened[0].tool_calls.is_none());
    assert_eq!(flattened[1].role, "user");
    assert!(flattened[1].content.as_deref().unwrap_or("").contains("original_visits"));

    // Native Gemini tool_calls with thought_signature must remain intact.
    let native_msgs = vec![crate::ai::provider::ChatCompletionMessage {
        role: "assistant".into(),
        content: None,
        tool_calls: Some(res.tool_calls.clone()),
        tool_call_id: None,
    }];
    let preserved = crate::ai::provider::flatten_foreign_tool_history(&native_msgs);
    assert!(preserved[0].tool_calls.is_some());
}

#[test]
fn test_tool_registry_and_rbac_matrix() {
    let specs = all_tool_specs();
    let impl_count = specs.iter().filter(|s| s.implementation_status == "implemented").count();
    let ext_count = specs.iter().filter(|s| s.implementation_status != "implemented").count();
    assert!(impl_count >= 180, "expected >=180 implemented tools, got {impl_count}");
    assert!(ext_count >= 3, "expected genuinely unavailable tools tracked honestly");
    assert!(specs.iter().all(|s| s.implementation_status == "implemented" || !s.enabled));
    for name in [
        "read_xlsx", "read_pptx", "read_scanned_pdf", "image_ocr", "speech_to_text", "text_to_speech",
        "video_transcribe", "web_search", "web_fetch", "image_generate", "github_pr_review", "send_email",
        "send_whatsapp_message", "send_sms", "create_calendar_event", "get_dicom_study_details",
        "get_dicom_study_metadata", "compare_radiology_reports",
    ] {
        let spec = specs.iter().find(|s| s.tool_name == name).unwrap_or_else(|| panic!("missing tool {name}"));
        assert_eq!(spec.implementation_status, "implemented", "{name} should be implemented");
        assert!(spec.enabled, "{name} should be enabled");
        assert_ne!(spec.handler_key, "unconfigured", "{name} should have a live handler");
    }
    assert_eq!(specs.iter().find(|s| s.tool_name == "database_query").unwrap().implementation_status, "disabled");
    assert_eq!(specs.iter().find(|s| s.tool_name == "docker_logs").unwrap().implementation_status, "disabled");

    let pharm_tools = select_openai_tools_for_query("Check pharmacy stock and near expiry", &Default::default());
    assert!(pharm_tools.iter().any(|v| v["function"]["name"] == "get_pharmacy_stock"));
    assert!(pharm_tools.len() <= 16, "expected compact tool pack, got {}", pharm_tools.len());
    let bill_tools = select_openai_tools_for_query("Show today revenue and billing collections", &Default::default());
    assert!(bill_tools.iter().any(|v| v["function"]["name"] == "get_department_revenue"));
    assert!(bill_tools.len() <= 16, "expected compact tool pack, got {}", bill_tools.len());

    let store_tools = ["get_store_directory", "get_store_hierarchy", "get_store_valuation", "get_store_batch_stock",
        "get_store_flow", "get_store_reorder", "get_store_expired_batches", "get_stock_as_of", "get_store_ledger",
        "get_store_department_usage", "get_store_adjustments", "get_indent_pipeline", "get_grn_trace",
        "get_purchase_orders_by_store", "get_grn_receipts_by_store", "get_movement_types", "get_store_dashboard"];
    for name in store_tools {
        let spec = specs.iter().find(|s| s.tool_name == name).unwrap_or_else(|| panic!("missing store tool {name}"));
        assert_eq!(spec.implementation_status, "implemented", "{name} should be implemented");
        assert!(spec.enabled, "{name} should be enabled");
        assert_ne!(spec.handler_key, "unconfigured", "{name} should have a live handler");
    }
    let movement_spec = specs.iter().find(|s| s.tool_name == "get_movement_types").unwrap();
    let days = movement_spec.input_schema
        .get("properties")
        .and_then(|p| p.get("days"))
        .and_then(|d| d.get("description"))
        .and_then(|d| d.as_str())
        .unwrap_or("");
    assert!(days.contains("90"), "movement lookback should be capped at 90 days, got: {days}");

    let store_pack = select_openai_tools_for_query("Which store has the most stock and low stock items", &Default::default());
    assert!(store_pack.iter().any(|v| v["function"]["name"] == "get_store_valuation"));
    assert!(store_pack.len() <= 16, "expected compact tool pack, got {}", store_pack.len());

    let overall_pack = select_openai_tools_for_query("Who visited the most patients in the last year and which ward has the most inpatients today", &Default::default());
    assert!(overall_pack.iter().any(|v| v["function"]["name"] == "get_top_patients"), "hospital-wide ranking tool should be selected");
    assert!(overall_pack.iter().any(|v| v["function"]["name"] == "get_ip_census"));
    assert!(overall_pack.len() <= 16, "expected compact tool pack, got {}", overall_pack.len());
    // A normal single-department question must not pull the whole hospital pack.
    let single_pack = select_openai_tools_for_query("Show today OP statistics for medicine", &Default::default());
    assert!(single_pack.iter().any(|v| v["function"]["name"] == "get_op_statistics"));
    assert!(!single_pack.iter().any(|v| v["function"]["name"] == "get_top_patients"), "single-department query must not trigger the ranking tool");

    assert!(assert_readonly_sql("Use KMCH_Billing; EXEC ASTIL_RevenueReport_QB_New @Fromdate='12/26/2026'").is_ok());

    let stats = compute_data_statistics(&[10.0, 20.0, 30.0, 40.0]);
    assert_eq!(stats["mean"], 25.0);
    let corr = compute_correlation(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]);
    assert_eq!(corr["pearson_r"], 1.0);
    let fc = compute_linear_forecast(&[10.0, 20.0, 30.0], 2);
    assert_eq!(fc["forecast"][0], 40.0);
    let anom = detect_anomalies(&[10.0, 10.0, 10.0, 10.0, 100.0], 1.5);
    assert_eq!(anom["anomalies"].as_array().unwrap().len(), 1);
    let csv = csv_from_rows(&[serde_json::json!({"dept": "MED", "cnt": 5})]);
    assert!(csv.contains("cnt,dept") && csv.contains("5,MED"), "unexpected csv: {csv}");

    assert!(Role::Doctor.can_access_clinical_data());
    assert!(Role::Doctor.can_access_discharge_summary());
    assert!(Role::LabTech.can_access_lab_results());
    assert!(!Role::LabTech.can_access_discharge_summary());
    assert!(!Role::Staff.can_access_clinical_data());
    assert!(Role::Admin.can_manage_knowledge());
    assert!(!Role::Nurse.can_manage_knowledge());

    assert_eq!(mask_sensitive_value("9876543210", false), "Restricted");
    assert_eq!(mask_sensitive_value("9876543210", true), "9876543210");
}

#[test]
fn test_cloud_phi_redaction() {
    let raw = serde_json::json!({
        "success": true,
        "data": {
            "uhid": "9000001",
            "department": "GENERAL MEDICINE",
            "mobile": "9000000001",
            "whatsapp_no": "9000000002",
            "abha_id": "91000000000001",
            "email": "synthetic@example.invalid",
            "address": "12 Synthetic Street",
            "mlc_record_number": "",
            "nested": {
                "relation_mobile_no": "9000000003",
                "count": 4
            }
        }
    })
    .to_string();

    let out = crate::ai::provider::redact_phi_for_cloud_json(&raw);
    let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["data"]["mobile"], "[REDACTED_FOR_CLOUD]");
    assert_eq!(parsed["data"]["whatsapp_no"], "[REDACTED_FOR_CLOUD]");
    assert_eq!(parsed["data"]["abha_id"], "[REDACTED_FOR_CLOUD]");
    assert_eq!(parsed["data"]["email"], "[REDACTED_FOR_CLOUD]");
    assert_eq!(parsed["data"]["address"], "[REDACTED_FOR_CLOUD]");
    assert_eq!(parsed["data"]["nested"]["relation_mobile_no"], "[REDACTED_FOR_CLOUD]");
    assert_eq!(parsed["data"]["mlc_record_number"], "");
    assert_eq!(parsed["data"]["department"], "GENERAL MEDICINE");
    assert_eq!(parsed["data"]["nested"]["count"], 4);
    assert_eq!(crate::ai::provider::redact_phi_for_cloud_json("plain text"), "plain text");
}

#[test]
fn test_phase4_cookie_csrf_helpers() {
    use axum::http::{header, HeaderMap, HeaderValue};
    let mut headers = HeaderMap::new();
    headers.append(
        header::COOKIE,
        HeaderValue::from_static("aph_session=jwt123; aph_csrf=tok456"),
    );
    assert_eq!(
        crate::auth::extract_cookie_value(&headers, crate::auth::SESSION_COOKIE_NAME).as_deref(),
        Some("jwt123")
    );
    assert_eq!(
        crate::auth::extract_cookie_value(&headers, crate::auth::CSRF_COOKIE_NAME).as_deref(),
        Some("tok456")
    );
    assert!(crate::auth::constant_time_eq("tok456", "tok456"));
    assert!(!crate::auth::constant_time_eq("tok456", "tok457"));
    assert!(!crate::auth::constant_time_eq("", ""));
    assert!(!crate::auth::constant_time_eq("abc", "abcd"));

    let cleared = crate::auth::clear_auth_cookie(
        &crate::config::AppConfig {
            host: "0.0.0.0".into(),
            port: 8080,
            database_url: "postgres://x".into(),
            redis_url: "redis://x".into(),
            jwt_secret: "x".repeat(40),
            jwt_ttl_hours: 12,
            cookie_secure: true,
            cors_allowed_origins: vec![],
            bootstrap_admin_email: "a@b.c".into(),
            bootstrap_admin_username: "admin".into(),
            bootstrap_admin_password: "StrongPassword123!".into(),
            bootstrap_admin_name: "Admin".into(),
            bootstrap_reset_admin_password: false,
            allow_self_registration: false,
            emr_base_url: "https://example.invalid".into(),
            emr_lan_base_url: "http://example.invalid".into(),
            emr_username: String::new(),
            emr_password: String::new(),
            emr_log_opt: "2".into(),
            his_timeout_secs: 30,
            original_patient_types: "1".into(),
            zpatient_type_id: "62".into(),
            hospital_timezone: "Asia/Kolkata".into(),
            ai_providers: vec![],
            ai_temperature: 0.2,
            ai_max_tokens: 1024,
            ai_max_tool_iterations: 4,
            ai_request_timeout_secs: 30,
            ai_tool_timeout_secs: 30,
            ai_phi_retention_days: 90,
            ai_local_only_mode: false,
            ai_redact_phi_for_cloud: false,
            system_prompt_path: "prompts/hospital_assistant.md".into(),
            minio_endpoint: "http://minio:9000".into(),
            minio_public_endpoint: "http://localhost:6022".into(),
            minio_bucket: "aph".into(),
            minio_access_key: "k".into(),
            minio_secret_key: "s".into(),
            minio_region: "us-east-1".into(),
            max_upload_bytes: 1024,
        },
        crate::auth::SESSION_COOKIE_NAME,
        true,
    );
    assert!(cleared.contains("HttpOnly"));
    assert!(cleared.contains("SameSite=Lax"));
    assert!(cleared.contains("Secure"));
    assert!(cleared.contains("Max-Age=0"));
}

#[test]
fn test_phase5_circuit_breaker_and_metrics() {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let now = Instant::now();
    let mut cb = crate::ai::provider::CircuitState::default();
    assert!(!cb.is_open(now));
    cb.record_failure(now);
    cb.record_failure(now);
    assert!(!cb.is_open(now));
    cb.record_failure(now);
    assert!(cb.is_open(now));
    assert!(!cb.is_open(now + Duration::from_secs(61)));
    cb.record_success();
    assert_eq!(cb.consecutive_failures, 0);
    assert!(!cb.is_open(now));

    let m = crate::metrics::AppMetrics::new();
    m.http_requests_total.fetch_add(7, Ordering::Relaxed);
    m.ws_connections_active.fetch_add(2, Ordering::Relaxed);
    let rendered = m.render_prometheus();
    assert!(rendered.contains("aph_http_requests_total 7"));
    assert!(rendered.contains("aph_ws_connections_active 2"));
    assert!(rendered.contains("aph_llm_circuit_open_skips_total 0"));
}

#[test]
fn test_sanitize_user_facing_text_targeted() {
    let raw = "[Executed tool `find_patient`]\nI checked `search_lab_results` and patient_details for `serum_creatinine` (value 3.4 mg/dl).";
    let clean = crate::ai::agent::sanitize_user_facing_text(raw);
    assert!(!clean.contains("Executed tool"));
    assert!(!clean.contains("search_lab_results"));
    assert!(!clean.contains("patient_details"));
    assert!(clean.contains("`serum_creatinine`"), "must preserve non-tool backticked snake_case: {clean}");
}

#[test]
fn test_hrms_security_and_sanitizer() {
    assert!(assert_readonly_sql("Use KMCH_HR; SELECT COUNT(*) FROM Mast_Employee").is_ok());
    assert!(assert_readonly_sql("Use KMCH_HR; DELETE FROM Emp_Leave").is_err());

    // Ensure hrms.rs never selects forbidden credential/secret/PII columns.
    let hrms_src = include_str!("his/hrms.rs");
    for forbidden in [
        "cPassword", "cPassWord", "cSession_Id", "cToken", "cPAN", "cAadhar", "cAadhaar",
        "cBank", "cIFSC", "cPF_No", "cESI_No", "cPhoto", "cDigital_Sign", "cMobile",
    ] {
        // Ignore documentation comments mentioning these words.
        let code_lines = hrms_src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code_lines.contains(forbidden),
            "hrms.rs code must not reference forbidden column/field '{forbidden}'"
        );
    }

    // Word-boundary replacement must clean raw identifiers without corrupting superstrings.
    let clean = crate::ai::agent::sanitize_user_facing_text(
        "Mast_Log_User shows bActive=1 while custom subActive and docLoginName stay intact."
    );
    assert!(clean.contains("the login log"));
    assert!(clean.contains("active status=1"));
    assert!(clean.contains("subActive"));
    assert!(clean.contains("docLoginName"));
}

#[test]
fn test_upload_validation_and_knowledge_chunking() {
    assert!(validate_upload("report.pdf", "application/pdf", 1024, 5 * 1024 * 1024).is_ok());
    assert!(validate_upload("shell.exe", "application/x-msdownload", 1024, 5 * 1024 * 1024).is_err());
    assert!(validate_upload("huge.pdf", "application/pdf", 99 * 1024 * 1024, 5 * 1024 * 1024).is_err());

    let chunks = chunk_text("Paragraph one.\n\nParagraph two with extra details.", 25);
    assert!(chunks.len() >= 2);
    let (src, text) = extract_text_from_upload("rules.md", b"# ZPATIENT\nID 62 is dummy.").unwrap();
    assert_eq!(src, "markdown");
    assert!(text.contains("ZPATIENT"));
}

#[test]
fn test_xlsx_pptx_and_base64_parsers() {
    use crate::ai::integrations::{b64_decode, b64_encode, extract_pptx, extract_xlsx};
    use std::io::Write;

    assert_eq!(b64_decode(&b64_encode(b"hello world")).unwrap(), b"hello world".to_vec());
    assert_eq!(b64_decode("data:text/plain;base64,aGk=").unwrap(), b"hi".to_vec());
    assert!(b64_decode("***not-base64***").is_err());

    // Minimal XLSX fixture with shared strings + one sheet.
    let mut xbuf = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut xbuf));
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("xl/workbook.xml", opts).unwrap();
        zw.write_all(br#"<workbook><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#).unwrap();
        zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        zw.write_all(br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#).unwrap();
        zw.start_file("xl/sharedStrings.xml", opts).unwrap();
        zw.write_all(br#"<sst><si><t>Name</t></si><si><t>Count</t></si><si><t>OP</t></si></sst>"#).unwrap();
        zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        zw.write_all(br#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>42</v></c></row></sheetData></worksheet>"#).unwrap();
        zw.finish().unwrap();
    }
    let wb = extract_xlsx(&xbuf).unwrap();
    assert_eq!(wb["sheet_count"], 1);
    assert_eq!(wb["sheets"][0]["rows"][1][0], "OP");
    assert_eq!(wb["sheets"][0]["rows"][1][1], "42");

    // Minimal PPTX fixture with two slides.
    let mut pbuf = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut pbuf));
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("ppt/slides/slide1.xml", opts).unwrap();
        zw.write_all(br#"<p:sld><p:cSld><p:spTree><a:p><a:r><a:t>Welcome deck</a:t></a:r></a:p></p:spTree></p:cSld></p:sld>"#).unwrap();
        zw.start_file("ppt/slides/slide2.xml", opts).unwrap();
        zw.write_all(br#"<p:sld><p:cSld><p:spTree><a:p><a:r><a:t>Second slide</a:t></a:r></a:p></p:spTree></p:cSld></p:sld>"#).unwrap();
        zw.finish().unwrap();
    }
    let deck = extract_pptx(&pbuf).unwrap();
    assert_eq!(deck["slide_count"], 2);
    assert_eq!(deck["slides"][0]["text"], "Welcome deck");
    assert_eq!(deck["slides"][1]["slide"], 2);
}

#[test]
fn test_custom_multi_format_exports_and_date_patterns() {
    use crate::export::{format_date_value, render_export};
    use std::io::Cursor;

    // Date formatting across India / ISO / 2-digit year / day+time / natural aliases
    assert_eq!(format_date_value("26-12-2026 13:22", "YYYY-MM-DD HH:mm"), "2026-12-26 13:22");
    assert_eq!(format_date_value("2026-12-26 13:22:00", "DD-MM-YY"), "26-12-26");
    assert_eq!(format_date_value("26-12-2026 15:09", "DD HH:mm"), "26 15:09");
    assert_eq!(format_date_value("26-12-2026 13:22", "DD/MM/YYYY hh:mm A"), "26/12/2026 01:22 PM");
    assert_eq!(format_date_value("26-12-2026 13:22", "DD-MM-YY hh:mm a"), "26-12-26 01:22 pm");
    assert_eq!(format_date_value("2026-12-26 13:22:00", "india_12h"), "26-12-2026 01:22 PM");
    assert_eq!(format_date_value("2026-12-26", "year_2digit"), "26");

    let rows = vec![serde_json::json!({
        "reg_no": "9990001",
        "patient_name": "SYNTHETIC PATIENT",
        "ip_no": "IP000001",
        "discharge_date": "26-12-2026 13:22"
    })];
    let cols = vec![
        serde_json::json!({ "source": "UHIS", "label": "UHID" }),
        serde_json::json!({ "source": "patient", "label": "PATIENT" }),
        serde_json::json!({ "source": "discharged", "label": "Discharged", "date_format": "DD-MM-YY HH:mm" }),
    ];

    // PDF
    let pdf = render_export(&rows, "pdf", "Custom Discharge", Some(&cols), None, Some("Summary note")).unwrap();
    assert!(pdf.bytes.starts_with(b"%PDF-1.4"));
    assert_eq!(pdf.headers, vec!["UHID", "PATIENT", "Discharged"]);
    assert_eq!(pdf.rows[0], vec!["9990001", "SYNTHETIC PATIENT", "26-12-26 13:22"]);

    // Excel (.xlsx)
    let xlsx = render_export(&rows, "excel", "Custom Discharge", Some(&cols), None, None).unwrap();
    assert!(xlsx.filename.ends_with(".xlsx"));
    let mut xz = zip::ZipArchive::new(Cursor::new(xlsx.bytes)).unwrap();
    assert!(xz.by_name("xl/worksheets/sheet1.xml").is_ok());

    // Word (.docx)
    let docx = render_export(&rows, "docs", "Custom Discharge", Some(&cols), None, Some("Note")).unwrap();
    assert!(docx.filename.ends_with(".docx"));
    let mut dz = zip::ZipArchive::new(Cursor::new(docx.bytes)).unwrap();
    assert!(dz.by_name("word/document.xml").is_ok());

    // CSV (with UTF-8 BOM)
    let csv = render_export(&rows, "csv", "Custom Discharge", Some(&cols), None, None).unwrap();
    let csv_s = String::from_utf8(csv.bytes).unwrap();
    assert!(csv_s.starts_with('\u{FEFF}'));
    assert!(csv_s.contains("UHID,PATIENT,Discharged"));
    assert!(csv_s.contains("9990001,SYNTHETIC PATIENT,26-12-26 13:22"));

    // JSON
    let js = render_export(&rows, "json", "Custom Discharge", Some(&cols), None, None).unwrap();
    let jv: serde_json::Value = serde_json::from_slice(&js.bytes).unwrap();
    assert_eq!(jv["rows"][0]["Discharged"], "26-12-26 13:22");

    // Plain TXT
    let txt = render_export(&rows, "txt", "Custom Discharge", Some(&cols), None, None).unwrap();
    let txt_s = String::from_utf8(txt.bytes).unwrap();
    assert!(txt_s.contains("SYNTHETIC PATIENT") && txt_s.contains("26-12-26 13:22"));

    // XML
    let xml = render_export(&rows, "xml", "Custom Discharge", Some(&cols), None, None).unwrap();
    let xml_s = String::from_utf8(xml.bytes).unwrap();
    assert!(xml_s.starts_with("<?xml version=\"1.0\""));
    assert!(xml_s.contains("<Discharged>26-12-26 13:22</Discharged>"));

    // Patient Lab Report PDF & Discharge Report PDF with custom summary (synthetic fixture only!)
    let info = serde_json::json!({
        "patient_name": "SYNTHETIC PATIENT",
        "uhid": "9990001",
        "ip_no": "IP000001",
        "age": "45 Y",
        "gender": "M",
        "age_gender": "45 Y / M",
        "classification": "ORIGINAL",
        "department": "GENERAL MEDICINE",
        "ward": "WARD A",
        "bed_no": "12",
        "doctor": "DR TEST",
        "abha_id": "00000000000000",
        "relation": "S/O",
        "relation_name": "SYNTHETIC RELATION",
        "mobile": "9000000000",
        "admission_date": "24-12-2026",
        "discharge_date": "26-12-2026"
    });
    let analytes = vec![serde_json::json!({
        "section_name": "BIOCHEMISTRY",
        "test_name": "CREATININE",
        "num_val": "3.4",
        "low_val": "0.7",
        "high_val": "1.2",
        "uom": "mg/dl",
        "result_dt": "2026-12-26 10:00:00",
        "order_id": "12345"
    })];
    let lab_pdf = crate::export::build_patient_lab_report_pdf(&info, &analytes, Some("Key finding: elevated creatinine."));
    assert!(lab_pdf.starts_with(b"%PDF-1.4") && lab_pdf.len() > 800);

    let ds = serde_json::json!({
        "is_signed": true,
        "sign_dt": "26-12-2026 12:00",
        "final_diag": "Synthetic diagnosis",
        "major_proc": "None",
        "summary_text": "Synthetic clinical course for test."
    });
    let dis_pdf = crate::export::build_patient_discharge_report_pdf(&info, Some(&ds), Some("Discharge overview note."));
    assert!(dis_pdf.starts_with(b"%PDF-1.4") && dis_pdf.len() > 800);
}

#[test]
fn test_config_secret_validation() {
    use crate::config::validate_required_secrets;

    let strong_jwt = "a".repeat(40);
    assert!(validate_required_secrets("postgres://u:p@h/db", &strong_jwt, "StrongPass#2026").is_ok());
    assert!(validate_required_secrets("", &strong_jwt, "StrongPass#2026").is_err());
    assert!(validate_required_secrets("postgres://u:p@h/db", "short", "StrongPass#2026").is_err());
    assert!(validate_required_secrets(
        "postgres://u:p@h/db",
        "CHANGE_ME_USE_A_32_BYTE_RANDOM_SECRET_IN_PROD",
        "StrongPass#2026"
    )
    .is_err());
    assert!(validate_required_secrets("postgres://u:p@h/db", &strong_jwt, "ChangeMe@APH2026!").is_err());
    assert!(validate_required_secrets("postgres://u:p@h/db", &strong_jwt, "tiny").is_err());
}

#[test]
fn test_phase2_sql_upload_and_csv_security() {
    use crate::export::render_export;
    use crate::storage::validate_upload_bytes;

    // Tightened SQL guard: block stacked queries, non-allowlisted USE, inline EXEC, null bytes
    assert!(assert_readonly_sql("Use kmch_frontoffice; SELECT 1; SELECT 2").is_err());
    assert!(assert_readonly_sql("Use master; SELECT * FROM sys.sql_logins").is_err());
    assert!(assert_readonly_sql("SELECT 1 EXEC sp_who").is_err());
    assert!(assert_readonly_sql("SELECT 1\0").is_err());
    assert!(assert_readonly_sql("Use KMCH_Pharmacy; SELECT TOP 5 * FROM Pharma_Store").is_ok());

    // Magic-byte upload validation: accept matching signatures, reject spoofed files
    assert!(validate_upload_bytes("lab.pdf", "application/pdf", b"%PDF-1.4\nbody", 1024 * 1024).is_ok());
    assert!(validate_upload_bytes("lab.pdf", "application/pdf", b"<html><script>evil</script></html>", 1024 * 1024).is_err());
    assert!(validate_upload_bytes("scan.png", "image/png", b"\x89PNG\r\n\x1a\npayload", 1024 * 1024).is_ok());
    assert!(validate_upload_bytes("scan.png", "image/png", b"MZ\x90\x00exe", 1024 * 1024).is_err());
    assert!(validate_upload_bytes("notes.txt", "text/plain", b"hello\0binary", 1024 * 1024).is_err());
    assert!(validate_upload_bytes("notes.txt", "text/plain", b"valid utf8 note", 1024 * 1024).is_ok());

    // CSV formula neutralization (preserve plain negative numbers and single dash)
    let rows = vec![serde_json::json!({
        "a": "=CMD|'/C calc'!A0",
        "b": "-3.5",
        "c": "-",
        "d": "@SUM(1+1)"
    })];
    let csv = String::from_utf8(render_export(&rows, "csv", "Safety", None, None, None).unwrap().bytes).unwrap();
    assert!(csv.contains("'=CMD"), "formula not neutralized: {csv}");
    assert!(csv.contains("'@SUM"), "formula not neutralized: {csv}");
    assert!(csv.contains("-3.5"), "negative number corrupted: {csv}");
    assert!(csv.contains(",-,"), "single dash corrupted: {csv}");
}

#[test]
fn test_chat_attachment_validation_and_extraction() {
    use crate::ai::integrations::{extract_attachment_content, extract_docx_text};
    use crate::storage::{is_safe_inline_mime, safe_download_headers, validate_chat_attachment};
    use std::io::Write;

    let max = 15 * 1024 * 1024;
    // Allow images, PDF, CSV, legacy XLS, archives, and unknown safe extensions.
    let (name, mime) = validate_chat_attachment("Lab Report (1).pdf", "application/octet-stream", b"%PDF-1.4\nabc", max).unwrap();
    assert_eq!(name, "Lab_Report_1.pdf");
    assert_eq!(mime, "application/pdf");
    assert!(validate_chat_attachment("photo.png", "image/png", b"\x89PNG\r\n\x1a\nxxx", max).is_ok());
    assert!(validate_chat_attachment("legacy.xls", "application/vnd.ms-excel", b"\xD0\xCF\x11\xE0data", max).is_ok());
    assert!(validate_chat_attachment("archive.zip", "application/octet-stream", b"PK\x03\x04zipdata", max).is_ok());
    assert!(validate_chat_attachment("scan.dcm", "", b"DICMpayload", max).is_ok());
    assert!(validate_chat_attachment("notes.csv", "application/octet-stream", b"a,b\n1,2\n", max).is_ok());

    // Block executables & spoofed files.
    assert!(validate_chat_attachment("virus.exe", "application/octet-stream", b"MZ\x90\x00", max).is_err());
    assert!(validate_chat_attachment("script.sh", "text/plain", b"#!/bin/sh", max).is_err());
    assert!(validate_chat_attachment("fake.pdf", "application/pdf", b"<html>bad</html>", max).is_err());
    assert!(validate_chat_attachment("disguised.txt", "text/plain", b"\x7fELF\x02\x01", max).is_err());

    // Safe inline vs forced attachment download headers.
    assert!(is_safe_inline_mime("image/png"));
    assert!(is_safe_inline_mime("application/pdf"));
    assert!(!is_safe_inline_mime("image/svg+xml"));
    assert!(!is_safe_inline_mime("text/html"));
    let svg_hdrs = safe_download_headers("evil.svg", "image/svg+xml");
    assert!(svg_hdrs.iter().any(|(k, v)| k == "content-disposition" && v.starts_with("attachment;")));
    assert!(svg_hdrs.iter().any(|(k, v)| k == "content-type" && v == "application/octet-stream"));

    // Minimal DOCX fixture with paragraph + table.
    let mut dbuf = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut dbuf));
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("word/document.xml", opts).unwrap();
        zw.write_all(br#"<w:document><w:body><w:p><w:r><w:t>Discharge Summary</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Hb</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>11.2</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#).unwrap();
        zw.finish().unwrap();
    }
    let docx_text = extract_docx_text(&dbuf).unwrap();
    assert!(docx_text.contains("Discharge Summary") && docx_text.contains("Hb\t11.2"), "got: {docx_text}");
    let (kind, preview) = extract_attachment_content("summary.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", &dbuf);
    assert_eq!(kind, "docx");
    assert!(preview.unwrap().contains("11.2"));

    let (ikind, ipreview) = extract_attachment_content("xray.png", "image/png", b"\x89PNG\r\n\x1a\n");
    assert_eq!(ikind, "image");
    assert!(ipreview.is_none());
}

#[test]
fn test_pdf_junk_guard_and_attachment_patient_override() {
    use crate::ai::integrations::{
        attachment_differs_from_active_patient, extract_patient_identifiers_from_attachment,
        looks_like_pdf_junk,
    };

    // Real corrupted FlateDecode artifact from the reported bug must be rejected.
    let junk = "<</Title (Summary Preview)\n:hhhhhhhhhhhhhhhhhhhh\n<</Filter /FlateDecode\n<</Filter /FlateDecode";
    assert!(looks_like_pdf_junk(junk));
    assert!(looks_like_pdf_junk("tiny"));

    let clean_pdf_text = "Adhiparasakthi Hospitals\nDISCHARGE SUMMARY\nPATIENT\nMrs.ARUNA W/O LATE NANJAPPA SHETTY\nUHID\n6265955\nIP NUMBER\nIP07043293\nFINAL DIAGNOSIS\nCOMPOUND GRADE 1 FRACTURE OF LEFT DISTAL FEMUR";
    assert!(!looks_like_pdf_junk(clean_pdf_text));

    // Extract IP from filename even if text were unavailable.
    let fn_only = extract_patient_identifiers_from_attachment("IP07043293-summary.pdf", None);
    assert_eq!(fn_only.ip_nos, vec!["IP07043293"]);
    assert!(attachment_differs_from_active_patient(&fn_only, Some("6267325"), Some("IP07043377")));

    // Extract UHID, IP, and patient name from multiline discharge summary header.
    let full = extract_patient_identifiers_from_attachment("IP07043293-summary.pdf", Some(clean_pdf_text));
    assert_eq!(full.ip_nos, vec!["IP07043293"]);
    assert_eq!(full.uhids, vec!["6265955"]);
    assert!(full.patient_names.iter().any(|n| n.to_ascii_uppercase().contains("ARUNA")), "got: {:?}", full.patient_names);
    assert!(attachment_differs_from_active_patient(&full, Some("6267325"), Some("IP07043377")));
    assert!(!attachment_differs_from_active_patient(&full, Some("6265955"), Some("IP07043293")));
}

#[test]
fn test_attachment_preview_payloads_and_csp_headers() {
    use crate::ai::integrations::build_attachment_preview_json;
    use crate::storage::safe_download_headers;

    // PDF inline preview allows same-origin iframe framing (frame-ancestors 'self').
    let pdf_hdrs = safe_download_headers("summary.pdf", "application/pdf");
    assert!(pdf_hdrs.iter().any(|(k, v)| k == "content-disposition" && v.starts_with("inline;")));
    assert!(pdf_hdrs.iter().any(|(k, v)| k == "content-security-policy" && v.contains("frame-ancestors 'self'")));

    // HTML/SVG forced attachment + strict sandbox CSP.
    let svg_hdrs = safe_download_headers("icon.svg", "image/svg+xml");
    assert!(svg_hdrs.iter().any(|(k, v)| k == "content-disposition" && v.starts_with("attachment;")));
    assert!(svg_hdrs.iter().any(|(k, v)| k == "content-security-policy" && v.contains("sandbox")));

    // Audio/video allow safe inline media playback with sandbox.
    let mp4_hdrs = safe_download_headers("clip.mp4", "video/mp4");
    assert!(mp4_hdrs.iter().any(|(k, v)| k == "content-disposition" && v.starts_with("inline;")));
    assert!(mp4_hdrs.iter().any(|(k, v)| k == "content-security-policy" && v.contains("media-src 'self'")));

    // Quoted CSV -> structured sheets table payload.
    let csv = b"Name,Notes\n\"ARUNA, Mrs.\",\"Fracture, Left\"\n";
    let p_csv = build_attachment_preview_json("labs.csv", "text/csv", csv.len() as i64, None, csv);
    assert_eq!(p_csv["kind"], "sheets");
    assert_eq!(p_csv["sheets"][0]["rows"][1][0], "ARUNA, Mrs.");
    assert_eq!(p_csv["sheets"][0]["rows"][1][1], "Fracture, Left");

    // Pretty-printed JSON preview.
    let p_json = build_attachment_preview_json("data.json", "application/json", 12, None, br#"{"a":1,"b":2}"#);
    assert_eq!(p_json["kind"], "text");
    assert!(p_json["text"].as_str().unwrap().contains("\n"));

    // SVG previewed safely as source text (never inline DOM).
    let p_svg = build_attachment_preview_json("badge.svg", "image/svg+xml", 20, None, b"<svg></svg>");
    assert_eq!(p_svg["kind"], "text");
    assert!(p_svg["note"].as_str().unwrap().contains("security"));

    // PDF / image / unsupported binary.
    assert_eq!(build_attachment_preview_json("doc.pdf", "application/pdf", 10, None, b"%PDF-1.4")["kind"], "pdf");
    assert_eq!(build_attachment_preview_json("pic.png", "image/png", 10, None, b"\x89PNG\r\n\x1a\n")["kind"], "image");
    assert_eq!(build_attachment_preview_json("old.xls", "application/vnd.ms-excel", 10, None, b"bin")["kind"], "unsupported");

    // Exact phrase from user screenshot must expose export_data (exact local PNG card)
    // and withhold Cloudflare image_generate so patient PHI is never sent to a diffusion model.
    let img_tools = select_openai_tools_for_query("ok now generate the this patient detil only in image", &Default::default());
    assert!(img_tools.iter().any(|v| v["function"]["name"] == "export_data"), "export_data missing");
    assert!(!img_tools.iter().any(|v| v["function"]["name"] == "image_generate"), "image_generate must not run on patient data");

    // Creative image requests MUST still expose Cloudflare image_generate.
    let creative_tools = select_openai_tools_for_query("generate an image of a calm modern lobby in daylight", &Default::default());
    assert!(creative_tools.iter().any(|v| v["function"]["name"] == "image_generate"), "image_generate missing for creative prompt");
    assert_eq!(crate::export::normalize_format("image").unwrap().0, "png");
    assert_eq!(crate::export::normalize_format("png").unwrap().2, "image/png");
}

#[test]
fn test_ensure_original_transcript_block() {
    use crate::ai::agent::ensure_original_transcript_block;

    let tamil_clip = "Presenta Anterior grade 1 FHR 152. சர்விக்கல் 3.6 சென்டிமீட்டர் ஓகேவா வந்து சொல்லுங்க. Single live intra you trans just station 23 to 24 weeks.";
    let summary = "This is an obstetrics ultrasound report describing a 23–24 week gestation.";
    let out = ensure_original_transcript_block(
        summary,
        &[("combined-2-clips.mp3".to_string(), tamil_clip.to_string())],
    );
    assert!(out.starts_with("### Original Transcription\n\n**`combined-2-clips.mp3`**\n> Presenta Anterior grade 1 FHR 152."));
    assert!(out.contains("சர்விக்கல் 3.6 சென்டிமீட்டர்"));
    assert!(out.contains("\n\n---\n\n### Summary\nThis is an obstetrics ultrasound report"));

    // Do not duplicate when the verbatim transcript is already present in the LLM response.
    let already_quoted = format!("Original:\n{tamil_clip}\n\nSummary:\nAll good.");
    assert_eq!(
        ensure_original_transcript_block(
            &already_quoted,
            &[("combined-2-clips.mp3".to_string(), tamil_clip.to_string())],
        ),
        already_quoted
    );

    // Do not stack headings when the LLM reply already starts with a heading/bold title.
    let headed = "**Translation**\nFetal heart rate 152 bpm.";
    let headed_out = ensure_original_transcript_block(
        headed,
        &[("clip.mp3".to_string(), "FHR 152".to_string())],
    );
    assert!(headed_out.contains("---\n\n**Translation**"));
    assert!(!headed_out.contains("### Summary"));

    // No-op when there are no audio attachments.
    assert_eq!(ensure_original_transcript_block("plain reply", &[]), "plain reply");
}

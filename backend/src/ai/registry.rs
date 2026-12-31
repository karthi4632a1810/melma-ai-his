use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub tool_name: String,
    pub category: String,
    pub description: String,
    pub input_schema: Value,
    pub enabled: bool,
    pub implementation_status: String, // implemented | needs_configuration | unsupported | disabled
    pub required_roles: Vec<String>,
    pub audit_phi: bool,
    pub requires_approval: bool,
    pub status_note: String,
    /// Internal handler alias when multiple user-facing tool names map cleanly to one shared live backend handler.
    pub handler_key: String,
}

fn roles(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

fn t(
    name: &str,
    category: &str,
    handler: &str,
    desc: &str,
    schema: Value,
    req_roles: &[&str],
    phi: bool,
) -> ToolSpec {
    ToolSpec {
        tool_name: name.into(),
        category: category.into(),
        description: desc.into(),
        input_schema: schema,
        enabled: true,
        implementation_status: "implemented".into(),
        required_roles: roles(req_roles),
        audit_phi: phi,
        requires_approval: false,
        status_note: "Live handler ready".into(),
        handler_key: handler.into(),
    }
}

fn ta(
    name: &str,
    category: &str,
    handler: &str,
    desc: &str,
    schema: Value,
    req_roles: &[&str],
    phi: bool,
) -> ToolSpec {
    let mut spec = t(name, category, handler, desc, schema, req_roles, phi);
    spec.requires_approval = true;
    spec.status_note = "Live handler ready (explicit approval required)".into();
    spec
}

fn file_input_schema(extra: Value) -> Value {
    let mut props = serde_json::Map::new();
    props.insert("attachment_id".into(), json!({ "type": "string", "description": "Uploaded attachment UUID from this conversation" }));
    props.insert("content_base64".into(), json!({ "type": "string", "description": "Base64 file content (alternative to attachment_id)" }));
    props.insert("filename".into(), json!({ "type": "string", "description": "Original filename with extension" }));
    props.insert("mime_type".into(), json!({ "type": "string", "description": "Optional MIME type" }));
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            props.insert(k.clone(), v.clone());
        }
    }
    json!({ "type": "object", "properties": props })
}

fn ext(name: &str, category: &str, desc: &str, status: &str, note: &str, approval: bool) -> ToolSpec {
    ToolSpec {
        tool_name: name.into(),
        category: category.into(),
        description: desc.into(),
        input_schema: json!({ "type": "object", "properties": {} }),
        enabled: false,
        implementation_status: status.into(),
        required_roles: roles(&["admin"]),
        audit_phi: false,
        requires_approval: approval,
        status_note: note.into(),
        handler_key: "unconfigured".into(),
    }
}

const CLINICAL: &[&str] = &["admin", "doctor", "nurse", "lab_tech", "front_office"];
const LAB: &[&str] = &["admin", "doctor", "nurse", "lab_tech"];
const DISCHARGE: &[&str] = &["admin", "doctor", "nurse"];
const PHARMACY: &[&str] = &["admin", "doctor", "nurse", "front_office"];
const BILLING: &[&str] = &["admin", "front_office", "doctor"];
const ALL: &[&str] = &["admin", "doctor", "nurse", "lab_tech", "front_office", "staff"];
const ADMIN: &[&str] = &["admin"];

fn query_schema(desc: &str) -> Value {
    json!({ "type": "object", "properties": { "query": { "type": "string", "description": desc }, "date": { "type": "string", "description": "Optional YYYY-MM-DD" } }, "required": ["query"] })
}
fn id_schema(desc: &str) -> Value {
    json!({ "type": "object", "properties": { "id": { "type": "string", "description": desc }, "date": { "type": "string", "description": "Optional YYYY-MM-DD" } }, "required": ["id"] })
}
fn range_schema(extra: Value) -> Value {
    let mut props = serde_json::Map::new();
    props.insert("from".into(), json!({ "type": "string", "description": "Start date YYYY-MM-DD (default today IST)" }));
    props.insert("to".into(), json!({ "type": "string", "description": "End date YYYY-MM-DD (default = from)" }));
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            props.insert(k.clone(), v.clone());
        }
    }
    json!({ "type": "object", "properties": props })
}
fn patient_range_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "patient_id": { "type": "string", "description": "Patient UHID, IP number, or name (defaults to active patient context)" },
            "from": { "type": "string", "description": "Optional YYYY-MM-DD" },
            "to": { "type": "string", "description": "Optional YYYY-MM-DD" }
        }
    })
}

/// Canonical full tool catalog covering categories A through U.
pub fn all_tool_specs() -> Vec<ToolSpec> {
    vec![
        // ─── A. Patient Intelligence (15 implemented) ────────────────────────
        t("find_patient", "patient", "find_patient", "Search ORIGINAL OP/IP patients by name, UHID, IP number, mobile/WhatsApp, or ward (excludes ZPATIENT ID 62 unless include_zpatient=true).", json!({"type":"object","properties":{"query":{"type":"string"},"date":{"type":"string","description":"Optional YYYY-MM-DD"},"include_zpatient":{"type":"boolean","description":"Default false (ORIGINAL patients only). Set true ONLY when user explicitly asks for ZPATIENT/camp/dummy or all."}},"required":["query"]}), CLINICAL, true),
        t("get_patient_visit_history", "patient", "get_patient_visit_history", "Count & list how many times a patient visited OP/IP using progressive search: checks last 1 year first; if 0 visits, expands to last 3 years; if still 0, expands to last 5 years. Returns checked_windows steps and all-time totals (ORIGINAL only by default).", json!({"type":"object","properties":{"patient_id":{"type":"string","description":"UHID, IP number, or patient name (defaults to active patient context)"},"include_zpatient":{"type":"boolean"},"min_years":{"type":"integer","description":"Optional minimum window (1, 3, or 5)"}}}), CLINICAL, true),
        t("generate_patient_lab_pdf", "documents", "generate_patient_lab_pdf", "Generate a downloadable hospital Laboratory Report PDF named <UHID>_<PATIENT_NAME>_Lab_Report.pdf from real live KMCH_Lab analyte results, with optional custom_summary text note.", json!({"type":"object","properties":{"patient_id":{"type":"string","description":"UHID, IP number, or patient name (defaults to active patient context)"},"from":{"type":"string","description":"Optional start date YYYY-MM-DD"},"to":{"type":"string","description":"Optional end date YYYY-MM-DD"},"custom_summary":{"type":"string","description":"Optional custom staff/AI summary note printed in the PDF header box (non-diagnostic)"}}}), LAB, true),
        t("generate_patient_discharge_pdf", "documents", "generate_patient_discharge_pdf", "Generate a downloadable hospital Discharge Report PDF named <UHID>_<PATIENT_NAME>_Discharge_Report.pdf from real live Mast_Dis_Summary / Ward_GetSummaryinfo + verified discharge metadata, with optional custom_summary text note.", json!({"type":"object","properties":{"patient_id":{"type":"string","description":"UHID, IP number, or patient name (defaults to active patient context)"},"ip_no":{"type":"string","description":"Optional IP number"},"custom_summary":{"type":"string","description":"Optional custom staff/AI summary note printed in the PDF header box (non-diagnostic)"}}}), DISCHARGE, true),
        t("patient_details", "patient", "patient_details", "Full authorized patient profile (demographics, OP/IP history, active status, labs, discharge summary).", id_schema("Exact UHID, IP number, or unambiguous name"), CLINICAL, true),
        t("get_patient_details", "patient", "patient_details", "Alias for patient_details returning full authorized OP/IP/lab/discharge profile.", id_schema("Exact UHID, IP number, or unambiguous name"), CLINICAL, true),
        t("get_patient_demographics", "patient", "patient_details", "Authorized patient demographics (name, UHID, age, gender, classification).", id_schema("UHID or IP number"), CLINICAL, true),
        t("get_patient_identifiers", "patient", "find_patient", "Resolve UHID, pat_id, and IP numbers for a patient.", query_schema("Patient name, UHID, or IP number"), CLINICAL, true),
        t("get_patient_contact_details", "patient", "patient_details", "Authorized contact details (masked as Restricted unless privileged role).", id_schema("UHID or IP number"), BILLING, true),
        t("find_patient_by_name", "patient", "find_patient", "Find patients by full or partial name.", query_schema("Full or partial name"), CLINICAL, true),
        t("find_patient_by_uhid", "patient", "find_patient", "Find patient record by exact UHID / REG NO.", query_schema("UHID digits"), CLINICAL, true),
        t("find_patient_by_ip_number", "patient", "find_patient", "Find inpatient record by IP number (e.g. IP00012345).", query_schema("IP number"), CLINICAL, true),
        t("find_patient_by_mobile", "patient", "find_patient", "Find patient by mobile or WhatsApp number.", query_schema("Mobile / WhatsApp digits"), CLINICAL, true),
        t("find_patient_by_lab_order", "patient", "get_lab_report", "Lookup order & patient details from a lab Order ID.", json!({"type":"object","properties":{"order_id":{"type":"string"}},"required":["order_id"]}), LAB, true),
        t("search_patient_history", "patient", "patient_journey", "Search chronological OP/IP/lab/discharge history for a patient.", patient_range_schema(), CLINICAL, true),
        t("get_patient_registration_history", "patient", "get_op_details", "Retrieve patient OP registration & visit history.", patient_range_schema(), CLINICAL, true),
        t("get_patient_timeline", "patient", "patient_journey", "Chronological patient timeline combining OP, IP, labs, and discharge summaries.", patient_range_schema(), CLINICAL, true),
        t("patient_journey", "patient", "patient_journey", "Chronological patient journey events.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), CLINICAL, true),
        t("compare_patients", "patient", "compare_patients", "Compare two patients or one patient's lab values across two dates.", json!({"type":"object","properties":{"patient_a":{"type":"string"},"patient_b":{"type":"string"},"test":{"type":"string"},"a_date":{"type":"string"},"b_date":{"type":"string"}},"required":["patient_a"]}), CLINICAL, true),

        // ─── B. OP Intelligence (14 implemented) ─────────────────────────────
        t("get_op_details", "op", "get_op_details", "OP visit history for a patient.", patient_range_schema(), CLINICAL, true),
        t("get_op_history", "op", "get_op_details", "Historical OP visits for a patient.", patient_range_schema(), CLINICAL, true),
        t("get_op_visits", "op", "list_op_patients", "List OP visits for a date range and filters.", range_schema(json!({"department":{"type":"string"},"doctor":{"type":"string"},"search":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("list_op_patients", "op", "list_op_patients", "List Outpatient (OP) visits with name, UHID, visit type, department, doctor, token, and patient type.", range_schema(json!({"department":{"type":"string"},"doctor":{"type":"string"},"search":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("search_op_patients", "op", "list_op_patients", "Search OP patients within a date range.", range_schema(json!({"search":{"type":"string"},"department":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_op_summary", "op", "get_op_statistics", "OP summary counts separating Original vs ZPATIENT (62).", range_schema(json!({"department":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_op_statistics", "op", "get_op_statistics", "Fast OP visit counts & department breakdown with ZPATIENT (62) cleanly separated.", range_schema(json!({"department":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_op_daily_report", "op", "get_op_statistics", "Daily OP report counts by department.", range_schema(json!({"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_op_monthly_report", "op", "get_op_statistics", "Monthly OP report counts (up to 93 days).", range_schema(json!({"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_op_department_statistics", "op", "get_op_statistics", "OP department-wise breakdown.", range_schema(json!({"department":{"type":"string"}})), ALL, false),
        t("get_op_doctor_statistics", "op", "list_op_patients", "OP visits filtered by doctor.", range_schema(json!({"doctor":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_op_new_patients", "op", "get_op_statistics", "New OP visit counts separating ZPATIENT.", range_schema(json!({"department":{"type":"string"}})), ALL, false),
        t("get_op_review_patients", "op", "get_op_statistics", "Review OP visit counts separating ZPATIENT.", range_schema(json!({"department":{"type":"string"}})), ALL, false),
        t("compare_op_visits", "op", "compare_reporting_periods", "Compare OP statistics across two date periods.", json!({"type":"object","properties":{"from_a":{"type":"string"},"to_a":{"type":"string"},"from_b":{"type":"string"},"to_b":{"type":"string"}},"required":["from_a","to_a","from_b","to_b"]}), ALL, false),

        // ─── C. IP Intelligence (18 implemented) ─────────────────────────────
        t("get_ip_details", "ip", "get_ip_details", "IP admissions, discharges, and active status for a patient.", patient_range_schema(), CLINICAL, true),
        t("get_ip_history", "ip", "get_ip_details", "Historical IP admissions for a patient.", patient_range_schema(), CLINICAL, true),
        t("get_ip_admission_details", "ip", "get_ip_details", "Details for a patient's IP admission.", patient_range_schema(), CLINICAL, true),
        t("get_ip_discharge_details", "ip", "discharge_report", "Details for discharged IP patients.", range_schema(json!({"search":{"type":"string"},"department":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_active_inpatients", "ip", "get_active_inpatients", "Live active occupied inpatient list (MIS_Occ_Census_FO + admissions - discharges).", json!({"type":"object","properties":{"date":{"type":"string"},"department":{"type":"string"},"ward":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}}}), CLINICAL, true),
        t("get_ip_census", "ip", "get_ip_census", "Authoritative IP census (OPENING + ADM - DIS = ACTIVE) via CensusRpt_KMCTC_new.", range_schema(json!({"department":{"type":"string"},"ward":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_ip_department_census", "ip", "get_ip_census", "Department-wise IP census counts.", range_schema(json!({"department":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_ip_ward_census", "ip", "get_ip_census", "Ward-wise IP bed census & occupancy.", range_schema(json!({"ward":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("search_diagnosis_history", "ip", "search_diagnosis_history", "Search recorded IP admission/discharge diagnosis text for a disease or condition keyword over a date range (IST, max 90 days per call). Counts distinct admissions; documented vs suspected/provisional comes only from source wording; never infers diagnosis from lab values.", json!({"type":"object","properties":{"query":{"type":"string","description":"Disease or condition keyword, e.g. dengue"},"from":{"type":"string","description":"Start date YYYY-MM-DD (default 365 days back)"},"to":{"type":"string","description":"End date YYYY-MM-DD (default today IST)"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}},"required":["query"]}), CLINICAL, true),
        t("get_ip_bed_details", "ip", "get_bed_availability", "Ward bed occupancy & vacancy counts from Mast_BedMaster.", json!({"type":"object","properties":{"ward":{"type":"string"}}}), ALL, false),
        t("get_ip_bed_occupancy", "ip", "get_bed_availability", "Hospital-wide live bed occupancy percentage.", json!({"type":"object","properties":{"ward":{"type":"string"}}}), ALL, false),
        t("list_admissions", "ip", "list_admissions", "List IP admissions during a date range with UHID, IP NO, ward, bed, doctor, and diagnosis.", range_schema(json!({"department":{"type":"string"},"ward":{"type":"string"},"search":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_ip_admissions", "ip", "list_admissions", "List IP admissions in a date range.", range_schema(json!({"department":{"type":"string"},"ward":{"type":"string"},"search":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_ip_discharges", "ip", "discharge_report", "List IP discharges in a date range.", range_schema(json!({"department":{"type":"string"},"doctor":{"type":"string"},"search":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_ip_statistics", "ip", "get_ip_census", "IP census statistics summary.", range_schema(json!({"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_ip_daily_report", "ip", "get_ip_census", "Daily IP census report.", range_schema(json!({"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_ip_monthly_report", "ip", "get_ip_census", "Monthly IP census report.", range_schema(json!({"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("get_ip_length_of_stay", "ip", "discharge_report", "Inspect length-of-stay / duration on discharged IP records.", range_schema(json!({"search":{"type":"string"},"department":{"type":"string"}})), CLINICAL, true),
        t("get_ip_readmission_history", "ip", "get_ip_details", "Inspect repeat IP admissions for a patient.", patient_range_schema(), CLINICAL, true),

        // ─── D. Laboratory Intelligence (21 implemented, ZERO login!) ────────
        t("search_lab_results", "lab", "search_lab_results", "Search live numeric/qualitative lab results (TRY_CAST zero-login AOSTA HIS SQL) with strict min/max thresholds, units, reference ranges, and H/L flags.", json!({"type":"object","properties":{"test":{"type":"string"},"patient":{"type":"string"},"ip_no":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"},"min":{"type":"number"},"max":{"type":"number"},"status":{"type":"string","enum":["high","low","abnormal","normal"]},"value":{"type":"string"}},"required":["test"]}), LAB, true),
        t("get_lab_results", "lab", "search_lab_results", "Retrieve numeric/qualitative lab results matching a test name or patient.", json!({"type":"object","properties":{"test":{"type":"string"},"patient":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"}},"required":["test"]}), LAB, true),
        t("get_lab_report", "lab", "get_lab_report", "Retrieve OP/IP lab order history or full analyte report by Order ID (zero login required).", json!({"type":"object","properties":{"patient_id":{"type":"string"},"order_id":{"type":"string"},"scope":{"type":"string","enum":["op","ip","all"]},"from":{"type":"string"},"to":{"type":"string"}}}), LAB, true),
        t("get_lab_report_by_order_id", "lab", "get_lab_report", "Fetch complete numeric analyte table for a specific lab Orderid.", json!({"type":"object","properties":{"order_id":{"type":"string"}},"required":["order_id"]}), LAB, true),
        t("get_patient_lab_history", "lab", "get_lab_report", "Full OP/IP lab order history for a patient (last 30-90 days).", patient_range_schema(), LAB, true),
        t("get_latest_lab_results", "lab", "search_lab_results", "Latest matching lab results for a test/patient.", json!({"type":"object","properties":{"test":{"type":"string"},"patient":{"type":"string"}},"required":["test"]}), LAB, true),
        t("get_pending_lab_results", "lab", "get_lab_daily_statistics", "Pending lab test counts and TAT stats.", range_schema(json!({})), LAB, false),
        t("get_completed_lab_results", "lab", "get_lab_daily_statistics", "Completed lab test counts.", range_schema(json!({})), LAB, false),
        t("get_abnormal_lab_results", "lab", "search_lab_results", "Find abnormal (high or low) numeric results for a lab test.", json!({"type":"object","properties":{"test":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"}},"required":["test"]}), LAB, true),
        t("get_critical_lab_results", "lab", "search_lab_results", "Check critical numeric thresholds for a test (pass min/max).", json!({"type":"object","properties":{"test":{"type":"string"},"min":{"type":"number"},"max":{"type":"number"},"from":{"type":"string"},"to":{"type":"string"}},"required":["test"]}), LAB, true),
        t("get_lab_order_details", "lab", "get_lab_report", "Detailed analytes for a lab Order ID.", json!({"type":"object","properties":{"order_id":{"type":"string"}},"required":["order_id"]}), LAB, true),
        t("get_lab_order_status", "lab", "get_lab_report", "Status of lab orders for a patient.", patient_range_schema(), LAB, true),
        t("get_lab_specimen_status", "lab", "get_lab_report", "Specimen collection/receive status for a patient's lab orders.", patient_range_schema(), LAB, true),
        t("get_lab_test_history", "lab", "search_lab_results", "Historical values for a test on a patient.", json!({"type":"object","properties":{"test":{"type":"string"},"patient":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"}},"required":["test"]}), LAB, true),
        t("list_lab_tests", "lab", "list_lab_tests", "Search active lab procedure catalog in KMCH_Lab.", json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}), ALL, false),
        t("get_lab_test_reference_range", "lab", "search_lab_results", "Retrieve observed biological reference range and units for a test.", json!({"type":"object","properties":{"test":{"type":"string"}},"required":["test"]}), LAB, false),
        t("compare_lab_results", "lab", "compare_patients", "Compare lab values for two patients or one patient over two dates.", json!({"type":"object","properties":{"patient_a":{"type":"string"},"patient_b":{"type":"string"},"test":{"type":"string"},"a_date":{"type":"string"},"b_date":{"type":"string"}},"required":["patient_a"]}), LAB, true),
        t("compare_lab_results_by_date", "lab", "compare_patients", "Compare one patient's lab test across two dates.", json!({"type":"object","properties":{"patient_a":{"type":"string"},"test":{"type":"string"},"a_date":{"type":"string"},"b_date":{"type":"string"}},"required":["patient_a","test"]}), LAB, true),
        t("get_lab_daily_statistics", "lab", "get_lab_daily_statistics", "Daily lab total/completed/pending test counts and avg turnaround time.", range_schema(json!({})), ALL, false),
        t("get_lab_monthly_statistics", "lab", "get_lab_daily_statistics", "Lab volume & TAT stats up to 31 days.", range_schema(json!({})), ALL, false),
        t("get_lab_turnaround_time", "lab", "get_lab_daily_statistics", "Average lab turnaround time (minutes) for a date range.", range_schema(json!({})), ALL, false),

        // ─── E. Radiology & PACS (implemented SQL + DICOM external) ──────────
        t("search_radiology_reports", "radiology", "search_radiology_reports", "Search live radiology orders/reports (kmch_frontoffice EMR_Rad_Orders + PACS dispatch log) by date range, patient name/UHID/IP, modality (DX, US, CT, MR, FUNCTIONAL TEST), or status (pending, approved, urgent).", range_schema(json!({"patient":{"type":"string"},"modality":{"type":"string","description":"DX/X-ray, US/ultrasound, CT, MR/MRI, FUNCTIONAL TEST"},"status":{"type":"string","enum":["pending","approved","urgent"]}})), LAB, true),
        t("get_radiology_report", "radiology", "search_radiology_reports", "Retrieve live radiology order/report details for a patient.", range_schema(json!({"patient":{"type":"string"},"modality":{"type":"string"},"status":{"type":"string"}})), LAB, true),
        t("get_radiology_history", "radiology", "search_radiology_reports", "Radiology history for a patient.", range_schema(json!({"patient":{"type":"string"},"modality":{"type":"string"}})), LAB, true),
        t("get_radiology_order_details", "radiology", "search_radiology_reports", "Radiology order status details (urgent/approved/PACS dispatch).", range_schema(json!({"patient":{"type":"string"},"modality":{"type":"string"},"status":{"type":"string"}})), LAB, true),
        t("get_radiology_order_status", "radiology", "get_radiology_statistics", "Approved vs pending radiology orders count by modality.", range_schema(json!({})), LAB, false),
        t("get_pacs_study_history", "radiology", "search_radiology_reports", "Radiology order history with PACS dispatch status.", range_schema(json!({"patient":{"type":"string"},"modality":{"type":"string"},"status":{"type":"string"}})), LAB, true),
        t("get_radiology_statistics", "radiology", "get_radiology_statistics", "Radiology study counts (total, approved, pending).", range_schema(json!({})), ALL, false),
        t("get_dicom_study_details", "radiology", "get_dicom_study_details", "Fetch DICOM study metadata from live PACS dispatch data (EMR_Rad_Orders + PACS_Denormalize_info_Log).", json!({"type":"object","properties":{"patient":{"type":"string","description":"Patient name, UHID, or IP number"},"order_id":{"type":"string","description":"Optional radiology order ID"},"from":{"type":"string"},"to":{"type":"string"},"modality":{"type":"string"}}}), LAB, true),
        t("get_dicom_study_metadata", "radiology", "get_dicom_study_details", "Fetch DICOM tags / study metadata from live PACS dispatch data.", json!({"type":"object","properties":{"patient":{"type":"string"},"order_id":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"},"modality":{"type":"string"}}}), LAB, true),
        t("compare_radiology_reports", "radiology", "compare_radiology_reports", "Side-by-side comparison of radiology study metadata and descriptions for two patients or two date windows.", json!({"type":"object","properties":{"patient_a":{"type":"string"},"patient_b":{"type":"string"},"from_a":{"type":"string"},"to_a":{"type":"string"},"from_b":{"type":"string"},"to_b":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"},"modality":{"type":"string"}},"required":["patient_a"]}), LAB, true),

        // ─── F. Discharge Intelligence (10 implemented) ──────────────────────
        t("discharge_report", "discharge", "discharge_report", "List patients discharged in a date range with name, UHID, IP NO, department, ward, doctor, admission & discharge date/time, diagnosis, discharge type.", range_schema(json!({"department":{"type":"string"},"doctor":{"type":"string"},"search":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_discharge_summary", "discharge", "get_discharge_summary", "Retrieve sanitized IP discharge summary (diagnosis, procedures, medications, discharge date, signature status).", json!({"type":"object","properties":{"patient_id":{"type":"string"},"ip_no":{"type":"string"}},"required":["patient_id"]}), DISCHARGE, true),
        t("search_discharge_summaries", "discharge", "get_discharge_summary", "Search active discharge summaries by patient name, UHID, or IP number.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), DISCHARGE, true),
        t("get_discharge_diagnosis", "discharge", "get_discharge_summary", "Extract final diagnosis from discharge summary.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), DISCHARGE, true),
        t("get_discharge_medications", "discharge", "get_discharge_summary", "Extract discharge medications from discharge summary.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), DISCHARGE, true),
        t("get_discharge_procedures", "discharge", "get_discharge_summary", "Extract major procedures from discharge summary.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), DISCHARGE, true),
        t("get_discharge_advice", "discharge", "get_discharge_summary", "Extract clinical discharge advice and review date.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), DISCHARGE, true),
        t("get_discharge_history", "discharge", "discharge_report", "Historical discharge records for a date range or patient.", range_schema(json!({"search":{"type":"string"},"department":{"type":"string"}})), CLINICAL, true),
        t("generate_discharge_report", "discharge", "discharge_report", "Structured discharge report summary with department breakdown.", range_schema(json!({"department":{"type":"string"},"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), CLINICAL, true),
        t("get_discharge_statistics", "discharge", "get_ip_census", "Discharge counts separated by Original vs ZPATIENT.", range_schema(json!({"patient_type":{"type":"string","enum":["original","all","zpatient"]}})), ALL, false),
        t("compare_discharge_summaries", "discharge", "compare_patients", "Compare two patients' admission/discharge summaries.", json!({"type":"object","properties":{"patient_a":{"type":"string"},"patient_b":{"type":"string"}},"required":["patient_a","patient_b"]}), DISCHARGE, true),

        // ─── G. Pharmacy Intelligence (15 implemented!) ──────────────────────
        t("search_medications", "pharmacy", "search_medications", "Search KMCH_Pharmacy Drug_Brand & Drug_Generic master catalog.", json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}), PHARMACY, false),
        t("get_patient_medications", "pharmacy", "get_patient_medications", "Retrieve medications dispensed to a patient by UHID, IP number, or name.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), PHARMACY, true),
        t("get_medication_history", "pharmacy", "get_patient_medications", "Historical pharmacy dispensing bills for a patient.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), PHARMACY, true),
        t("get_prescription_details", "pharmacy", "get_patient_medications", "Dispensed prescription line items for a patient.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), PHARMACY, true),
        t("get_prescription_history", "pharmacy", "get_patient_medications", "Prescription dispensing history.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), PHARMACY, true),
        t("get_pharmacy_stock", "pharmacy", "get_pharmacy_stock", "Live batch-wise pharmacy stock on hand (store 1=Central, 5=IP, 6=OP, 3194=Uthiramerur).", json!({"type":"object","properties":{"drug":{"type":"string"},"store_id":{"type":"string"}}}), PHARMACY, false),
        t("get_medication_availability", "pharmacy", "get_pharmacy_stock", "Check live availability and batch stock for a drug name.", json!({"type":"object","properties":{"drug":{"type":"string"},"store_id":{"type":"string"}},"required":["drug"]}), PHARMACY, false),
        t("get_low_stock_items", "pharmacy", "get_low_stock_items", "Items at or below reorder level in Item_Stk_Detail.", json!({"type":"object","properties":{"store_id":{"type":"string"}}}), PHARMACY, false),
        t("get_expired_stock", "pharmacy", "get_expired_stock", "Expired or near-expiry pharmacy batches with MRP value.", json!({"type":"object","properties":{"days":{"type":"integer","description":"Near-expiry window in days (default 90)"},"include_expired":{"type":"boolean","description":"true = already expired batches"},"store_id":{"type":"string"}}}), PHARMACY, false),
        t("get_pharmacy_sales", "pharmacy", "get_pharmacy_sales", "Pharmacy dispensing sales summary by store & issue type (Gross, Discount, Tax, Net; excludes ZPATIENT 62 by default).", range_schema(json!({"include_zpatient":{"type":"boolean"}})), PHARMACY, false),
        t("get_pharmacy_statistics", "pharmacy", "get_pharmacy_sales", "Daily/period pharmacy billing totals & store breakdown.", range_schema(json!({"include_zpatient":{"type":"boolean"}})), PHARMACY, false),
        t("get_pharmacy_returns", "pharmacy", "get_pharmacy_returns", "Pharmacy sales returns & refund amounts.", range_schema(json!({})), PHARMACY, false),
        t("get_pharmacy_stores", "pharmacy", "get_pharmacy_stores", "List active pharmacy stores (Central, OP, IP, OT, CSSD, Uthiramerur).", json!({"type":"object","properties":{}}), ALL, false),
        t("get_purchase_orders", "pharmacy", "get_purchase_orders", "Recent pharmacy purchase orders (PO_Hdr).", json!({"type":"object","properties":{"days":{"type":"integer"}}}), BILLING, false),
        t("get_store_directory", "pharmacy", "get_store_directory", "All active store master records (175 stores) with iStr_Type tier (1 ward / 2 department / 3 main pharmacy / 5 inventory-OT-CSSD), parent store, department, iBilling and iRaise_PO flags.", json!({"type":"object","properties":{}}), ALL, false),
        t("get_store_hierarchy", "pharmacy", "get_store_hierarchy", "Stock by store type tier: active stores, distinct items, batches, total units, cost and MRP value, expired and expiring-90-day batches.", json!({"type":"object","properties":{}}), ALL, false),
        t("get_store_valuation", "pharmacy", "get_store_valuation", "Stock valuation per store: active batches, units, cost value, MRP value, margin value, expired batches, expiring-90-day batches and reorder batches. Optional store_id.", json!({"type":"object","properties":{"store_id":{"type":"string","description":"Optional store iPharma_Str_id; omit for all stores"}}}), ALL, false),
        t("get_store_batch_stock", "pharmacy", "get_store_batch_stock", "Live batch-wise stock for a drug and/or store: batch number, expiry, days to expiry, on-hand qty, free qty, purchase rate, MRP and cost value.", json!({"type":"object","properties":{"drug":{"type":"string","description":"Drug brand or generic name fragment"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 60, max 300"}}}), PHARMACY, false),
        t("get_store_flow", "pharmacy", "get_store_flow", "Procurement and dispensing volume per store for a date range: purchase orders, GRNs, indents, transfer notes and patient dispensing (ZPATIENT 62 excluded). Optional store_id.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id"}}}), PHARMACY, false),
        t("get_store_reorder", "pharmacy", "get_store_reorder", "Reorder / low stock items per store from Item_Stk_Detail: on-hand, reorder level, reorder qty, min/max stock and last issue/GRN dates. Optional store_id.", json!({"type":"object","properties":{"store_id":{"type":"string","description":"Optional store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 50, max 200"}}}), PHARMACY, false),
        t("get_store_expired_batches", "pharmacy", "get_store_expired_batches", "Expired or near-expiry batches per store with days to expiry, on-hand qty and MRP value. Optional store_id.", json!({"type":"object","properties":{"days":{"type":"integer","description":"Near-expiry window in days, default 90"},"include_expired":{"type":"boolean","description":"true = already expired batches only"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 100, max 300"}}}), PHARMACY, false),
        t("get_stock_as_of", "pharmacy", "get_stock_as_of", "Stock snapshot for a past date from ASTIL_Stock..PH_Item_Batchwise_StkDailyBackup (latest 2026-12-29). Optional store_id.", json!({"type":"object","properties":{"date":{"type":"string","description":"Snapshot date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id"}},"required":["date"]}), PHARMACY, false),
        t("get_store_ledger", "pharmacy", "get_store_ledger", "Stock_Ctrl_Register movements for one date and optional store: movement type, store from/to, batch, qty and balance after.", json!({"type":"object","properties":{"date":{"type":"string","description":"Date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 100, max 300"}},"required":["date"]}), PHARMACY, false),
        t("get_store_department_usage", "pharmacy", "get_store_department_usage", "StkDept_Usage department consumption for a date range and optional store: drug, usage qty, reason, type and IP id.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 100, max 300"}},"required":["from","to"]}), PHARMACY, false),
        t("get_store_adjustments", "pharmacy", "get_store_adjustments", "Stk_Adj stock adjustments for a date range: opening, transferred and closing stock, reason and mode.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"limit":{"type":"integer","description":"Max rows, default 100, max 300"}},"required":["from","to"]}), PHARMACY, false),
        t("get_indent_pipeline", "pharmacy", "get_indent_pipeline", "Indent -> approval -> transfer note pipeline for a date range and optional store: requesting/supplying store, qty, approval qty and transfer qty.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional store iPharma_Str_id (requesting or supplying)"},"limit":{"type":"integer","description":"Max rows, default 50, max 200"}},"required":["from","to"]}), PHARMACY, false),
        t("get_grn_trace", "pharmacy", "get_grn_trace", "PO -> temp GRN -> final GRN -> live batch stock trace for a date range and optional store: PO no, temp GRN no, gate pass, GRN no, invoice, supplier, item, batch, qty received, current on-hand and sent-to-accounts flag.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional receiving store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 100, max 300"}},"required":["from","to"]}), PHARMACY, false),
        t("get_purchase_orders_by_store", "pharmacy", "get_purchase_orders_by_store", "Purchase orders for a date range and optional issuing store: supplier, status, PO raised, signed, net, tax, total cost, line items and pending lines.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional issuing store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 50, max 200"}},"required":["from","to"]}), PHARMACY, false),
        t("get_grn_receipts_by_store", "pharmacy", "get_grn_receipts_by_store", "GRN headers for a date range and optional receiving store: supplier, invoice/DC no, net, tax, total, sent-to-accounts flag and PO link status.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"store_id":{"type":"string","description":"Optional receiving store iPharma_Str_id"},"limit":{"type":"integer","description":"Max rows, default 50, max 200"}},"required":["from","to"]}), PHARMACY, false),
        t("get_movement_types", "pharmacy", "get_movement_types", "Distinct Stock_Ctrl_Register movement types for a date window with move count and total qty.", json!({"type":"object","properties":{"days":{"type":"integer","description":"Lookback days, default 30, max 90 (the table has 2.53M rows)"}}}), PHARMACY, false),
        t("get_store_dashboard", "pharmacy", "get_store_dashboard", "Store dashboard snapshot: active store count, total stock value and units, expired/expiring/reorder batch counts, top store by cost and top 12 stores.", json!({"type":"object","properties":{}}), ALL, false),
        t("get_grn_receipts", "pharmacy", "get_grn_receipts", "Recent pharmacy GRN goods receipts (GRN_Hdr).", json!({"type":"object","properties":{"days":{"type":"integer"}}}), BILLING, false),

        // ─── H. Billing Intelligence (14 implemented!) ───────────────────────
        t("get_patient_bill", "billing", "get_patient_bill", "Retrieve OP and IP bills for a patient by UHID, IP number, or name.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), BILLING, true),
        t("get_bill_details", "billing", "get_patient_bill", "Bill totals, tax, and outstanding status for a patient.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), BILLING, true),
        t("get_invoice_details", "billing", "get_patient_bill", "Invoice lookup for a patient.", json!({"type":"object","properties":{"patient_id":{"type":"string"}},"required":["patient_id"]}), BILLING, true),
        t("get_ip_running_charges", "billing", "get_ip_running_charges", "Live interim / unbilled IP running charges from IP_Service_Log.", json!({"type":"object","properties":{"ip_no":{"type":"string"}},"required":["ip_no"]}), BILLING, true),
        t("get_payment_history", "billing", "get_daily_collection", "Payment mode receipt breakdown (Cash, UPI, Card, EFT) from live Bill_Rept.", range_schema(json!({})), BILLING, false),
        t("get_pending_payments", "billing", "get_outstanding_balance", "Unpaid credit/corporate/insurance balances from Bill_Outstanding.", json!({"type":"object","properties":{}}), BILLING, false),
        t("get_outstanding_balance", "billing", "get_outstanding_balance", "Total unpaid receivable balance grouped by source.", json!({"type":"object","properties":{}}), BILLING, false),
        t("get_refund_history", "billing", "get_refund_history", "OP billing refund records (Bill_Refund_Dtl).", range_schema(json!({})), BILLING, false),
        t("get_billing_statistics", "billing", "get_billing_statistics", "Live intraday OP/IP billing, advances, concessions, and refunds (excludes ZPATIENT 62).", range_schema(json!({})), BILLING, false),
        t("get_daily_collection", "billing", "get_daily_collection", "Live intraday collections by payment mode (OP/IP, Advance vs Bill Receipt).", range_schema(json!({})), BILLING, false),
        t("get_monthly_collection", "billing", "get_daily_collection", "Period collection summary by payment mode (up to 93 days).", range_schema(json!({})), BILLING, false),
        t("get_department_revenue", "billing", "get_department_revenue", "Live header-group revenue matrix from ASTIL_RevenueReport_QB_New.", range_schema(json!({})), BILLING, false),

        // ─── I. Hospital Masters (11 implemented) ────────────────────────────
        t("get_doctors", "masters", "get_doctors", "List active internal doctors, optionally filtered by department.", json!({"type":"object","properties":{"department":{"type":"string"}}}), ALL, false),
        t("search_doctors", "masters", "get_doctors", "Search active doctors by department.", json!({"type":"object","properties":{"department":{"type":"string"}}}), ALL, false),
        t("get_doctor_details", "masters", "get_doctors", "Doctor directory lookup.", json!({"type":"object","properties":{"department":{"type":"string"}}}), ALL, false),
        t("get_departments", "masters", "get_departments", "List active clinical departments from AOSTA HIS Mast_Dept.", json!({"type":"object","properties":{}}), ALL, false),
        t("get_department_details", "masters", "get_departments", "Clinical department list with codes.", json!({"type":"object","properties":{}}), ALL, false),
        t("get_wards", "masters", "get_wards", "List active wards from Mast_Ward.", json!({"type":"object","properties":{"department":{"type":"string"}}}), ALL, false),
        t("get_ward_details", "masters", "get_wards", "Ward directory details.", json!({"type":"object","properties":{"department":{"type":"string"}}}), ALL, false),
        t("get_beds", "masters", "get_bed_availability", "Ward bed totals, occupied, and vacant counts.", json!({"type":"object","properties":{"ward":{"type":"string"}}}), ALL, false),
        t("get_bed_availability", "masters", "get_bed_availability", "Real-time bed availability & occupancy % by ward.", json!({"type":"object","properties":{"ward":{"type":"string"}}}), ALL, false),
        t("get_specialities", "masters", "get_departments", "List clinical specialities/departments.", json!({"type":"object","properties":{}}), ALL, false),
        t("get_hospital_masters", "masters", "get_hospital_masters", "Summary counts of departments, wards, doctors, pharmacy stores, and patient types.", json!({"type":"object","properties":{}}), ALL, false),

        // ─── J. Hospital Analytics (12 implemented) ──────────────────────────
        t("get_hospital_overview", "analytics", "get_hospital_overview", "Parallel executive snapshot: OP stats, IP census, lab stats, pharmacy sales, and billing revenue.", range_schema(json!({})), ALL, false),
        t("get_daily_hospital_statistics", "analytics", "get_hospital_overview", "Daily hospital KPI overview (ZPATIENT excluded).", range_schema(json!({})), ALL, false),
        t("get_monthly_hospital_statistics", "analytics", "get_hospital_overview", "Multi-day hospital KPI snapshot.", range_schema(json!({})), ALL, false),
        t("get_op_ip_comparison", "analytics", "get_hospital_overview", "Compare OP visits vs IP census side by side.", range_schema(json!({})), ALL, false),
        t("get_department_performance", "analytics", "get_op_statistics", "Department OP visit volume breakdown.", range_schema(json!({})), ALL, false),
        t("get_admission_trends", "analytics", "get_ip_census", "IP admission/discharge/active census metrics.", range_schema(json!({})), ALL, false),
        t("get_discharge_trends", "analytics", "get_ip_census", "IP discharge census metrics.", range_schema(json!({})), ALL, false),
        t("get_occupancy_trends", "analytics", "get_bed_availability", "Live ward bed occupancy % snapshot.", json!({"type":"object","properties":{"ward":{"type":"string"}}}), ALL, false),
        t("get_lab_statistics", "analytics", "get_lab_daily_statistics", "Lab volume & TAT analytics.", range_schema(json!({})), ALL, false),
        t("get_revenue_trends", "analytics", "get_department_revenue", "Revenue group matrix across dates.", range_schema(json!({})), BILLING, false),
        t("get_hospital_kpis", "analytics", "get_hospital_overview", "Unified KPI snapshot (OP, IP, Labs, Pharmacy, Billing).", range_schema(json!({})), ALL, false),
        t("compare_reporting_periods", "analytics", "compare_reporting_periods", "Compare OP/IP statistics between two date windows.", json!({"type":"object","properties":{"from_a":{"type":"string"},"to_a":{"type":"string"},"from_b":{"type":"string"},"to_b":{"type":"string"}},"required":["from_a","to_a","from_b","to_b"]}), ALL, false),
        t("get_top_patients", "analytics", "list_op_patients", "Rank ORIGINAL patients by total OP visits in a date range. Sort key is visit count; ZPATIENT ID 62 is excluded unless include_zpatient=true. Use for 'who visited the most' and top-patient lists.", json!({"type":"object","properties":{"from":{"type":"string","description":"Start date YYYY-MM-DD"},"to":{"type":"string","description":"End date YYYY-MM-DD"},"top_n":{"type":"integer","description":"How many patients to return (default 10, max 100)"},"include_zpatient":{"type":"boolean","description":"Default false (ORIGINAL patients only)."}},"required":["from","to"]}), ALL, false),

        // ─── K. File & Document Intelligence (real pure-Rust exports + external OCR) ───
        t("document_search", "documents", "document_search", "Search indexed hospital AI knowledge documents using PostgreSQL FTS.", json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}), ALL, false),
        t("export_data", "documents", "export_data", "Export ANY retrieved result card (#1, #2, ...) or custom JSON rows as pdf, png (exact readable image card — use for patient/hospital data as an image!), xlsx (excel), docx (word/docs), csv, json, txt (plain text), or xml. Supports custom column selection/order/renaming and custom date/time format patterns (e.g. 'YYYY-MM-DD HH:mm', 'DD-MM-YY', 'DD HH:mm', 'DD-MM-YYYY hh:mm A', 'india', 'india_12h').", json!({
            "type": "object",
            "properties": {
                "format": { "type": "string", "enum": ["pdf", "png", "image", "jpg", "xlsx", "excel", "docx", "word", "doc", "docs", "csv", "json", "txt", "xml"], "description": "Output file format ('png' or 'image' renders an exact readable PNG image card locally)" },
                "title": { "type": "string", "description": "Document title / filename base" },
                "result_numbers": { "type": "array", "items": { "type": "integer" }, "description": "Card numbers like [1] or [1, 2]; omit or [] for all results in this chat" },
                "columns": {
                    "type": "array",
                    "description": "Custom columns in exact output order. Each entry can be a string (e.g. 'reg_no') or object {'source':'reg_no','label':'UHID','date_format':'DD-MM-YY HH:mm'}.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "source": { "type": "string", "description": "Source field or alias (uhid, reg_no, patient_name, ip_no, discharge_date, department, ward, bed_no, etc.)" },
                            "label": { "type": "string", "description": "Custom output column header" },
                            "date_format": { "type": "string", "description": "Optional per-column date format pattern" }
                        },
                        "required": ["source"]
                    }
                },
                "date_format": { "type": "string", "description": "Global date/time format for date columns, e.g. 'YYYY-MM-DD HH:mm', 'DD-MM-YY', 'DD HH:mm', 'DD/MM/YYYY hh:mm A', 'DD MMM YY', 'india', 'india_12h'" },
                "rows": { "type": "array", "items": { "type": "object" }, "description": "Optional direct custom rows instead of referencing a prior result card" },
                "include_answers": { "type": "boolean", "description": "Include Q&A notes in PDF/DOCX/TXT/XML/JSON" }
            },
            "required": ["format"]
        }), ALL, true),
        t("export_results", "documents", "export_data", "Alias for export_data to export numbered chat results (#1, #2, ...) as pdf, xlsx, docx, csv, json, txt, or xml with custom columns and date format.", json!({"type":"object","properties":{"format":{"type":"string"},"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"date_format":{"type":"string"},"columns":{"type":"array"},"include_answers":{"type":"boolean"}},"required":["format"]}), ALL, true),
        t("generate_pdf", "documents", "export_data", "Generate a styled downloadable PDF (portrait/landscape auto-layout, custom columns & date formats).", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}},"include_answers":{"type":"boolean"}}}), ALL, true),
        t("generate_excel", "documents", "export_data", "Generate a formatted downloadable Excel (.xlsx) workbook with custom columns & date formats.", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}}}}), ALL, true),
        t("generate_docx", "documents", "export_data", "Generate a formatted downloadable Word (.docx) document with custom table columns & date formats.", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}},"include_answers":{"type":"boolean"}}}), ALL, true),
        t("generate_csv", "documents", "export_data", "Generate a downloadable UTF-8 CSV file with custom columns & date formats.", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}}}}), ALL, true),
        t("generate_json", "documents", "export_data", "Generate a downloadable formatted JSON file with custom columns & date formats.", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}}}}), ALL, true),
        t("generate_txt", "documents", "export_data", "Generate a downloadable aligned plain-text (.txt) table file.", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}}}}), ALL, true),
        t("generate_xml", "documents", "export_data", "Generate a downloadable valid XML file with custom columns & date formats.", json!({"type":"object","properties":{"title":{"type":"string"},"result_numbers":{"type":"array","items":{"type":"integer"}},"columns":{"type":"array"},"date_format":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}}}}), ALL, true),
        t("generate_report", "documents", "generate_report", "Format a structured Markdown hospital report block.", json!({"type":"object","properties":{"title":{"type":"string"},"sections":{"type":"array","items":{"type":"object"}}},"required":["title"]}), ALL, false),
        t("read_scanned_pdf", "documents", "read_scanned_pdf", "Extract text from a PDF attachment: embedded text first, vision-provider OCR fallback for scanned image PDFs.", file_input_schema(json!({})), ALL, true),
        t("read_xlsx", "documents", "read_xlsx", "Parse Excel XLSX workbooks from an uploaded attachment or base64 content into sheet rows.", file_input_schema(json!({})), ALL, true),
        t("read_pptx", "documents", "read_pptx", "Parse PowerPoint PPTX decks from an uploaded attachment or base64 content into slide text.", file_input_schema(json!({})), ALL, true),

        // ─── P. Data Analytics (real Rust math + UI charts!) ──────────────────
        t("data_statistics", "data", "data_statistics", "Compute mean, median, min, max, sum, and std dev over numeric values.", json!({"type":"object","properties":{"values":{"type":"array","items":{"type":"number"}}},"required":["values"]}), ALL, false),
        t("data_correlation", "data", "data_correlation", "Compute Pearson correlation r between two numeric arrays.", json!({"type":"object","properties":{"x":{"type":"array","items":{"type":"number"}},"y":{"type":"array","items":{"type":"number"}}},"required":["x","y"]}), ALL, false),
        t("data_anomaly_detection", "data", "data_anomaly_detection", "Detect statistical z-score anomalies in a numeric series.", json!({"type":"object","properties":{"values":{"type":"array","items":{"type":"number"}},"z_threshold":{"type":"number"}},"required":["values"]}), ALL, false),
        t("data_forecast", "data", "data_forecast", "Linear regression trend forecast for N future periods.", json!({"type":"object","properties":{"values":{"type":"array","items":{"type":"number"}},"periods":{"type":"integer"}},"required":["values"]}), ALL, false),
        t("chart_generate", "data", "chart_generate", "Emit an interactive chart card rendered directly inside the chat UI. chart_type: bar (compare categories), line (time trend), pie or donut (part-to-whole shares of a real total); values must be the real computed numbers.", json!({"type":"object","properties":{"title":{"type":"string"},"chart_type":{"type":"string","enum":["bar","line","pie","donut"]},"labels":{"type":"array","items":{"type":"string"}},"values":{"type":"array","items":{"type":"number"}}},"required":["title","labels","values"]}), ALL, false),
        t("table_generate", "data", "table_generate", "Emit a structured data table card inside the chat UI.", json!({"type":"object","properties":{"title":{"type":"string"},"rows":{"type":"array","items":{"type":"object"}}},"required":["title","rows"]}), ALL, false),

        // ─── Q. Database Intelligence (strictly read-only metadata!) ──────────
        t("database_list", "database", "database_list", "List allowlisted read-only hospital & chat databases.", json!({"type":"object","properties":{}}), ADMIN, false),
        t("database_tables", "database", "database_tables", "List table metadata for postgres, kmch_frontoffice, KMCH_Lab, KMCH_Pharmacy, KMCH_Billing, or KMCH_Radiology.", json!({"type":"object","properties":{"database":{"type":"string"}},"required":["database"]}), ADMIN, false),
        ext("database_query", "database", "Arbitrary SQL execution (permanently disabled for safety).", "disabled", "Blocked by hospital read-only policy — use predefined tools only", true),

        // ─── T. Safe Infrastructure Intelligence (no shell!) ──────────────────
        t("system_health", "infrastructure", "system_health", "Live health check of PostgreSQL, Redis, AOSTA HIS, and LLM providers.", json!({"type":"object","properties":{}}), ADMIN, false),
        t("system_info", "infrastructure", "system_health", "OS, architecture, memory, CPU load, and service status.", json!({"type":"object","properties":{}}), ADMIN, false),
        t("memory_usage", "infrastructure", "system_health", "Backend container memory usage (/proc/meminfo).", json!({"type":"object","properties":{}}), ADMIN, false),
        t("cpu_usage", "infrastructure", "system_health", "Backend container CPU load average (/proc/loadavg).", json!({"type":"object","properties":{}}), ADMIN, false),
        t("service_status", "infrastructure", "system_health", "Live dependency connectivity status.", json!({"type":"object","properties":{}}), ADMIN, false),
        ext("docker_logs", "infrastructure", "Read Docker container logs.", "disabled", "Disabled for security (no Docker socket mounted)", true),
        t("github_pr_review", "infrastructure", "github_pr_review", "Fetch GitHub PR summary/files and heuristic review notes; optionally post a review comment (requires GITHUB_TOKEN).", json!({"type":"object","properties":{"pr_url":{"type":"string","description":"https://github.com/<owner>/<repo>/pull/<number>"},"owner":{"type":"string"},"repo":{"type":"string"},"pull_number":{"type":"integer"},"comment":{"type":"string","description":"Optional comment text to post on the PR"}}}), ADMIN, false),

        // ─── Conversation history (own chats only, read-only) ───────────────
        t("search_conversations", "conversation", "search_conversations", "Search the signed-in user's own earlier AI conversations by patient/topic keywords and optional IST date range (from/to YYYY-MM-DD). Returns conversation IDs, titles, updated timestamps and short excerpts. Cannot open or switch the chat on screen.", json!({"type":"object","properties":{"query":{"type":"string","description":"Patient name, topic or phrase; omit for date-only search"},"from":{"type":"string","description":"Optional start date YYYY-MM-DD (IST)"},"to":{"type":"string","description":"Optional end date YYYY-MM-DD (IST)"},"limit":{"type":"integer","description":"Max matches (default 10, max 25)"}}}), ALL, true),
        t("get_conversation_details", "conversation", "get_conversation_details", "Read messages of one earlier AI conversation owned by the signed-in user, for summarizing or continuing that discussion. Cannot open or switch the chat on screen.", json!({"type":"object","properties":{"conversation_id":{"type":"string","description":"Conversation UUID from search_conversations"},"limit":{"type":"integer","description":"Max messages (default 30, max 60)"}},"required":["conversation_id"]}), ALL, true),

        // ─── HRMS, Employee & User Admin Access (read-only, safe column allowlists) ──
        t("hrms_workforce_overview", "hrms", "hrms_workforce_overview", "Single-row HRMS and user-admin overview counts: FrontOffice employees (total/active/HR-linked), doctors, user logins (E/D, active, QueryBuilder superusers), roles, login-log rows (total/today), HRMS employees (active, resigned, active-not-resigned), departments, designations, shifts, branches, categories, leave types, leave records, roster entries, and empty legacy tables (attendance, salary).", json!({"type":"object","properties":{}}), ALL, false),
        t("hrms_department_headcount", "hrms", "hrms_department_headcount", "HRMS department headcount summary with total employees, active not resigned, and resigned counts per department, ordered by active count.", json!({"type":"object","properties":{"department":{"type":"string","description":"Optional department name filter"}}}), ALL, false),
        t("hrms_employee_directory", "hrms", "hrms_employee_directory", "Read-only employee directory merging kmch_frontoffice.Mast_Employee with KMCH_HR.Mast_Employee via iHR_Emp_id. Safe columns only (no address, phone, DOB, bank, PAN, Aadhaar, PF, salary, password, or medical columns). Supports search by name/code, department, HR department, branch, active/linked filters.", json!({"type":"object","properties":{"search":{"type":"string"},"department":{"type":"string","description":"FrontOffice department filter"},"hr_department":{"type":"string","description":"HRMS department filter"},"branch":{"type":"string"},"active_only":{"type":"boolean","description":"Default true"},"linked_only":{"type":"boolean","description":"Only employees linked and matched to KMCH_HR"},"limit":{"type":"integer","description":"Default 50, max 200"}}}), ADMIN, true),
        t("hrms_doctor_directory", "hrms", "hrms_doctor_directory", "Active doctor directory with department and linked user login account (login name, role, active status). Safe columns only; no PAN, digital signature, or DOB.", json!({"type":"object","properties":{"search":{"type":"string","description":"Doctor name or code"},"department":{"type":"string"},"active_only":{"type":"boolean","description":"Default true"},"limit":{"type":"integer","description":"Default 50, max 200"}}}), ALL, false),
        t("hrms_masters", "hrms", "hrms_masters", "HRMS and user-admin master lookups: branches, employee categories, shifts (with duration/times), leave types, designations, departments, and user roles. Filter by kind or fetch all.", json!({"type":"object","properties":{"kind":{"type":"string","enum":["all","branches","categories","shifts","leaves","designations","departments","roles"],"description":"Which master list to load (default all)"}}}), ALL, false),
        t("hrms_user_accounts", "hrms", "hrms_user_accounts", "Read-only user login accounts from kmch_frontoffice.Mast_Users with role, display name, staff code, superuser flags, active status, created date and expiry. Explicit safe columns only — never returns passwords, password hashes, tokens, GUIDs, or digital signatures. Filter by login/name/code search, role name, user type E=Employee or D=Doctor, active only, QueryBuilder superuser.", json!({"type":"object","properties":{"search":{"type":"string"},"role":{"type":"string","description":"Role name contains filter, e.g. ADMIN ACT"},"user_type":{"type":"string","enum":["E","D"]},"active_only":{"type":"boolean","description":"Default true"},"superuser_qb":{"type":"boolean","description":"Only QueryBuilder superusers (bSuperUserQB=1)"},"limit":{"type":"integer","description":"Default 50, max 200"}}}), ADMIN, false),
        t("hrms_user_360", "hrms", "hrms_user_360", "Complete read-only 360 profile for one login: account details, role, reporting manager, creator/updater, linked employee/department, other logins of the same employee, module mappings, company rights, company access, department mappings, and accounts last updated by this user. No secrets or tokens.", json!({"type":"object","properties":{"login":{"type":"string","description":"Exact login name (LTRIM/RTRIM matched, case-insensitive)"}},"required":["login"]}), ADMIN, false),
        t("hrms_active_sessions", "hrms", "hrms_active_sessions", "Recent login session rows from Mast_Log_User with login name, role, IP address and login time today IST (or a date or last N hours). Never returns cSession_Id. Includes stale-row summary because closed browsers may not logout. Filter by login or role.", json!({"type":"object","properties":{"date":{"type":"string","description":"Optional YYYY-MM-DD (default today IST)"},"hours":{"type":"integer","description":"Optional recent N hours instead of a date (max 8784)"},"login":{"type":"string"},"role":{"type":"string"},"limit":{"type":"integer","description":"Default 100, max 500"}}}), ADMIN, true),
        t("hrms_leave_records", "hrms", "hrms_leave_records", "Historical HRMS leave records (KMCH_HR.Emp_Leave) joined with employee, department and leave type. Emp_Leave is not currently updated — report the latest date and say the data is historical. Filter by employee name/code, leave type, from/to date range.", json!({"type":"object","properties":{"employee":{"type":"string"},"leave_type":{"type":"string","description":"e.g. CL, SL, LOP"},"from":{"type":"string","description":"YYYY-MM-DD"},"to":{"type":"string","description":"YYYY-MM-DD"},"limit":{"type":"integer","description":"Default 100, max 300"}}}), ADMIN, true),
        t("hrms_duty_roster", "hrms", "hrms_duty_roster", "Historical duty roster day entries (KMCH_HR.Emp_DutyRoster_Day) with shift name, duty/present/approved flags. Not currently updated — report latest duty date. Can filter by date range or shift name only (the day table has no employee id column).", json!({"type":"object","properties":{"from":{"type":"string","description":"YYYY-MM-DD"},"to":{"type":"string","description":"YYYY-MM-DD"},"shift":{"type":"string"},"limit":{"type":"integer","description":"Default 100, max 300"}}}), ALL, false),

        // ─── U. Advanced Agent Tools ─────────────────────────────────────────
        t("tool_discover", "agent", "tool_discover", "Discover additional implemented tools across patient, op, ip, lab, radiology, discharge, pharmacy, billing, masters, analytics, data, documents, database, and infra.", json!({"type":"object","properties":{"query":{"type":"string","description":"Keywords like pharmacy, billing, radiology, stock, revenue, bed, forecast, chart"}}}), ALL, false),
        t("agent_memory_save", "agent", "agent_memory_save", "Save a non-PHI user workflow preference or hospital note into agent memory.", json!({"type":"object","properties":{"topic":{"type":"string"},"content":{"type":"string"}},"required":["topic","content"]}), ALL, false),
        t("agent_memory_search", "agent", "agent_memory_search", "Search saved agent workflow memories.", json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}), ALL, false),
        t("agent_trace", "agent", "agent_trace", "Fetch recent tool execution trace summary from PostgreSQL.", json!({"type":"object","properties":{"limit":{"type":"integer"}}}), ADMIN, false),
        t("plan_task", "agent", "plan_task", "Structure a multi-step read-only hospital investigation plan.", json!({"type":"object","properties":{"goal":{"type":"string"},"steps":{"type":"array","items":{"type":"string"}}},"required":["goal","steps"]}), ALL, false),

        // ─── L/M/N/O/R/S External Integrations (live handlers; optional credentials via env) ──
        t("web_search", "web", "web_search", "Search public web sources (DuckDuckGo). Never include patient identifiers in the query.", json!({"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer","description":"Max results (default 8, max 15)"}},"required":["query"]}), ALL, false),
        t("web_fetch", "web", "web_fetch", "Fetch and extract visible text from a public webpage. Blocks private/local/metadata hosts; optional WEB_FETCH_ALLOWLIST.", json!({"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}), ALL, false),
        t("image_generate", "image", "image_generate", "Generate CREATIVE/ILLUSTRATIVE images only via Cloudflare Workers AI (posters, artwork, scenes, logos). NEVER use for patient details, lab reports, discharge summaries, or hospital tables — use export_data with format='png' instead.", json!({"type":"object","properties":{"prompt":{"type":"string","description":"Detailed creative image prompt (no patient PHI)"},"size":{"type":"string","description":"e.g. 1024x1024 (flux-1-schnell outputs 1024x1024)"}},"required":["prompt"]}), ALL, false),
        t("generate_image", "image", "generate_image", "Generate a CREATIVE/ILLUSTRATIVE image using an available provider on the independent image connector (pollinations, gemini-api, or experimental user-operated flow-experimental). NEVER use for patient PHI, lab reports, or hospital tables — use export_data with format='png' instead.", json!({"type":"object","properties":{"prompt":{"type":"string","description":"Creative image prompt (no patient PHI)"},"provider":{"type":"string","enum":["auto","pollinations","gemini-api","flow-experimental"],"description":"Provider ID (default auto)"},"width":{"type":"integer","description":"Width in pixels (256-2048, default 1024)"},"height":{"type":"integer","description":"Height in pixels (256-2048, default 1024)"},"count":{"type":"integer","description":"Number of images (1-4, default 1)"}},"required":["prompt"]}), ALL, false),
        t("image_ocr", "image", "image_ocr", "OCR text extraction from uploaded images using the configured vision AI provider.", file_input_schema(json!({})), ALL, true),
        t("speech_to_text", "audio", "speech_to_text", "Transcribe audio recordings locally via tinyasr (Tamil/Telugu/Kannada/Malayalam + inline English) with Sarvam AI / Groq Whisper fallback.", file_input_schema(json!({"audio_base64":{"type":"string"},"language":{"type":"string","description":"Optional ISO language code e.g. ta, ta-IN, te, kn, ml"},"model":{"type":"string"}})), CLINICAL, true),
        t("text_to_speech", "audio", "text_to_speech", "Convert text replies to spoken WAV audio via Sarvam AI (SARVAM_API_URL / SARVAM_API_KEY).", json!({"type":"object","properties":{"text":{"type":"string"},"language_code":{"type":"string","description":"e.g. ta-IN or en-IN (default en-IN)"},"speaker":{"type":"string","description":"e.g. anushka"},"pace":{"type":"number"}},"required":["text"]}), ALL, false),
        t("video_transcribe", "video", "speech_to_text", "Transcribe audio from video files (mp4/webm/m4a sent to the configured speech provider; no FFmpeg needed).", file_input_schema(json!({"video_base64":{"type":"string"},"language":{"type":"string"}})), CLINICAL, true),
        ext("browser_open", "browser", "Automated Playwright browser control.", "unsupported", "Playwright not bundled in backend container; use web_fetch for public pages", true),
        ta("send_email", "communication", "send_email", "Send email via configured email relay/SMTP gateway (EMAIL_API_URL / EMAIL_API_KEY / EMAIL_FROM).", json!({"type":"object","properties":{"to":{"type":"string","description":"Recipient email(s), comma separated"},"subject":{"type":"string"},"body":{"type":"string"}},"required":["to","subject","body"]}), ALL, true),
        ta("send_whatsapp_message", "communication", "send_whatsapp_message", "Send WhatsApp message via WATI (WATI_BASE_URL / WATI_API_KEY).", json!({"type":"object","properties":{"phone":{"type":"string","description":"Phone number with country code"},"message":{"type":"string"}},"required":["phone","message"]}), ALL, true),
        ta("send_sms", "communication", "send_sms", "Send SMS notifications via configured gateway (SMS_GATEWAY_URL / SMS_API_KEY / SMS_SENDER).", json!({"type":"object","properties":{"to":{"type":"string"},"message":{"type":"string"},"sender":{"type":"string"}},"required":["to","message"]}), ALL, true),
        ta("create_calendar_event", "communication", "create_calendar_event", "Create a staff calendar event via configured calendar endpoint (CALENDAR_API_URL / CALENDAR_API_KEY).", json!({"type":"object","properties":{"title":{"type":"string"},"start":{"type":"string","description":"ISO datetime"},"end":{"type":"string"},"description":{"type":"string"},"location":{"type":"string"},"attendees":{"type":"array","items":{"type":"string"}}},"required":["title","start"]}), ALL, false),
    ]
}

pub fn find_spec(name: &str) -> Option<ToolSpec> {
    all_tool_specs().into_iter().find(|s| s.tool_name == name)
}

pub async fn sync_registry_to_db(pool: &PgPool) {
    for spec in all_tool_specs() {
        let _ = sqlx::query(
            r#"
            INSERT INTO tool_registry
              (tool_name, category, description, input_schema, enabled, implementation_status, required_roles, audit_phi, requires_approval, status_note)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            ON CONFLICT (tool_name) DO UPDATE
              SET category = EXCLUDED.category,
                  description = EXCLUDED.description,
                  input_schema = EXCLUDED.input_schema,
                  implementation_status = EXCLUDED.implementation_status,
                  enabled = CASE WHEN tool_registry.implementation_status <> EXCLUDED.implementation_status THEN EXCLUDED.enabled ELSE tool_registry.enabled END,
                  required_roles = CASE WHEN tool_registry.implementation_status <> EXCLUDED.implementation_status THEN EXCLUDED.required_roles ELSE tool_registry.required_roles END,
                  audit_phi = EXCLUDED.audit_phi,
                  requires_approval = EXCLUDED.requires_approval,
                  status_note = EXCLUDED.status_note,
                  updated_at = NOW()
            "#,
        )
        .bind(&spec.tool_name)
        .bind(&spec.category)
        .bind(&spec.description)
        .bind(&spec.input_schema)
        .bind(spec.enabled)
        .bind(&spec.implementation_status)
        .bind(&spec.required_roles)
        .bind(spec.audit_phi)
        .bind(spec.requires_approval)
        .bind(&spec.status_note)
        .execute(pool)
        .await;
    }
}

/// Checks live DB registry overrides so admin enable/disable & role controls apply immediately.
pub async fn is_tool_allowed_in_db(pool: &PgPool, tool_name: &str, user_role: &str) -> Result<(), String> {
    let row: Option<(bool, String, Vec<String>)> = sqlx::query_as(
        "SELECT enabled, implementation_status, required_roles FROM tool_registry WHERE tool_name = $1",
    )
    .bind(tool_name)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();

    let Some((enabled, status, req_roles)) = row else {
        return Err(format!("Tool '{tool_name}' is not registered."));
    };
    if status != "implemented" {
        return Err(format!("Tool '{tool_name}' is not active (status: {status})."));
    }
    if !enabled {
        return Err(format!("Tool '{tool_name}' is currently disabled by an administrator."));
    }
    if !req_roles.is_empty() && !req_roles.iter().any(|r| r == user_role) {
        return Err(format!("Role '{user_role}' does not have permission to execute '{tool_name}'."));
    }
    Ok(())
}

/// Smart intent-aware tool pack selection keeping each LLM turn compact (typically 8–16 tools)
/// so Groq (7k ITPM), Gemini, and FreeAI all stay fast and within token budgets.
/// The agent can always call `tool_discover` to expand any additional tool on demand.
pub fn select_openai_tools_for_query(query: &str, extra_names: &HashSet<String>) -> Vec<Value> {
    let low = query.to_ascii_lowercase();
    let is_pharmacy = contains_any(&low, &["pharmacy", "drug", "medicine", "medication", "stock", "expiry", "expired", "reorder", "grn", "purchase", "po ", "prescription", "return", "store"]);
    let is_billing = contains_any(&low, &["bill", "revenue", "collection", "payment", "refund", "outstanding", "advance", "concession", "invoice", "charge", "unbilled", "cash", "upi", "money"]);
    let is_radiology = contains_any(&low, &["radio", "x-ray", "xray", "ct ", "mri", "scan", "pacs", "ultrasound", "usg"]);
    let is_beds_masters = contains_any(&low, &["bed", "ward", "doctor", "department", "master", "vacant", "occupancy"]);
    let is_stats = contains_any(&low, &["overview", "kpi", "dashboard", "stat", "census", "count", "how many", "active ip", "active inpatient", "compare", "tat", "turnaround", "today", "yesterday", "month", "year", "trend", "growth", "admission", "discharge", "total"]);    let is_hospital_analytics = contains_any(&low, &["hospital overall", "overall hospital", "hospital-wide", "hospital wide", "who visited the most", "most visits", "top patients", "top patient", "patients with the most", "most inpatients", "peak", "who has the most", "most admissions", "most discharges", "most visits", "overall analysis", "whole hospital", "across the hospital"]);
    let is_analytics = contains_any(&low, &["chart", "graph", "forecast", "anomaly", "correlation", "mean", "median", "std", "descriptive", "pie", "donut", "percentage", "percent", "average", "ratio"]);
    let is_compare = contains_any(&low, &["compare", "comparison", "versus", " vs ", "difference", "last two patients", "which one", "which patient has"]);
    let is_chat_history = contains_any(&low, &["conversation", "previous chat", "old chat", "last chat", "earlier chat", "find the chat", "find that chat", "that chat", "search my chat", "chat history", "we discussed", "we talked", "we were talking", "yesterday's chat", "yesterday chat", "previous discussion", "continue from where"]);
    let is_diagnosis = contains_any(&low, &["diagnosis", "diagnosed", "dengue", "disease history", "who has had", "patients with"]);
    let is_hrms = contains_any(&low, &[
        "hrms", "employee", "employees", "workforce", "headcount", "designation",
        "resigned", "resign", "user account", "user login", "user admin", "login",
        "logged in", "logged-in", "session", "ip address", "roles", "superuser",
        "super user", "on leave", "leave record", "leave type", "leave history",
        "casual leave", "sick leave", "lop leave", "duty roster", "roster",
        "work shift", "shift master", "attendance", "account last",
        "last updated by", "created by admin", "hr branch", "hospital branch",
        "branches", "hr staff", "staff directory", "staff count",
    ]) || (low.contains("role") && !contains_any(&low, &["cholesterol", "control"]))
       || (low.contains("shift") && !contains_any(&low, &["discharge"]))
       || (low.contains("leave") && contains_any(&low, &["hr", "emp", "staff", "doctor", "nurse", "cl ", "sl ", "balance", "approved", "applied"]));
    let is_export = contains_any(&low, &["export", "download", "pdf", "png", "excel", "xlsx", "word", "docx", "docs", "doc ", "csv", "json", "xml", "txt", "plain text", "text file", "custom", "format", "rename column", "only column", "two digit", "2 digit", "yy", "in image", "as image", "as an image", "to image"]);
    let is_infra = contains_any(&low, &["memory", "remember", "schema", "database", "postgres", "table", "system", "health", "cpu", "redis", "disk", "plan"]);
    let is_docs_ext = contains_any(&low, &[
        "xlsx", "xls", "excel", "spreadsheet", "csv", "tsv", "pptx", "powerpoint", "slide",
        "docx", "doc ", "word doc", "odt", "rtf", "ocr", "scanned", "image text", "image",
        "photo", "picture", "screenshot", "transcribe", "transcript", "translate", "audio", "voice", "recording", "speech", "read pdf",
        "attached", "attachment", "uploaded", "file", "wav", "mp3", "m4a", "ogg", "mp4", "video",
    ]);
    let is_web = contains_any(&low, &["web search", "search the web", "internet", "online", "webpage", "website", "url", "http://", "https://", "web fetch"]);
    let has_img_word = contains_any(&low, &["image", "img", "png", "jpg", "picture", "photo", "poster", "illustration", "artwork", "diagram"]);
    let has_gen_verb = contains_any(&low, &["generate", "create", "make", "render", "draw", "export", "convert", "turn into", "show", "give", "send", "only in", "as a", "as an"]);
    let is_image_gen = (has_img_word && has_gen_verb)
        || contains_any(&low, &["in image", "as image", "as an image", "to image", "as png", "as jpg", "image of ", "draw ", "poster", "artwork"]);
    let is_lab = contains_any(&low, &["lab", "creatinine", "glucose", "hb", "haemoglobin", "hemoglobin", "test", "culture", "cbc", "report", "order", "specimen", "mg/dl"]);
    let is_discharge = contains_any(&low, &["discharge", "summary", "discharged"]);
    let is_patient = contains_any(&low, &["patient", "uhid", "ip0", "find ", "who ", "his ", "her ", "profile", "detail", "journey", "timeline", "admission", "admitted", "op visit", "visited", "how many time", "abha", "relation", "phone", "mobile", "whatsapp", "father", "husband", "wife", "mother", "address", "year"]);

    let mut chosen: Vec<&'static str> = Vec::new();
    let specialized = is_pharmacy || is_billing || is_radiology || is_beds_masters || is_stats || is_analytics || is_infra || is_export || is_hrms;

    if is_export {
        chosen.extend(["export_data"]);
    }
    if is_chat_history {
        chosen.extend(["search_conversations", "get_conversation_details"]);
    }
    if is_compare {
        chosen.extend(["compare_patients", "compare_lab_results"]);
    }
    if is_diagnosis {
        chosen.extend(["search_diagnosis_history"]);
    }
    if is_analytics {
        chosen.push("chart_generate");
    }
    if is_hrms {
        chosen.extend([
            "hrms_workforce_overview",
            "hrms_department_headcount",
            "hrms_employee_directory",
            "hrms_user_accounts",
            "hrms_user_360",
            "hrms_active_sessions",
            "hrms_masters",
        ]);
        if contains_any(&low, &["doctor", "dr ", "physician"]) {
            chosen.insert(0, "hrms_doctor_directory");
        }
        if contains_any(&low, &["leave", "cl ", "sl ", "lop"]) {
            chosen.insert(0, "hrms_leave_records");
        }
        if contains_any(&low, &["roster", "shift", "duty"]) {
            chosen.insert(0, "hrms_duty_roster");
        }
    }

    if is_patient || is_discharge || !specialized {
        chosen.extend(["find_patient", "patient_details", "discharge_report", "list_admissions", "list_op_patients"]);
    }
    if is_patient || is_discharge {
        chosen.extend(["get_patient_visit_history", "get_discharge_summary", "get_lab_report"]);
    }
    if is_export && (is_patient || is_discharge || is_lab || contains_any(&low, &["lab report", "discharge report", "discharge summary", "pdf"])) {
        chosen.extend(["generate_patient_lab_pdf", "generate_patient_discharge_pdf"]);
    }
    if is_lab || !specialized {
        chosen.extend(["search_lab_results", "get_lab_report", "get_lab_daily_statistics"]);
    }
    if is_stats || !specialized {
        chosen.extend(["get_op_statistics", "get_ip_census", "get_active_inpatients", "get_lab_daily_statistics"]);
    }
    if is_pharmacy {
        if contains_any(&low, &["sales", "stat", "revenue", "today"]) {
            chosen.extend(["get_pharmacy_sales", "get_pharmacy_returns"]);
        } else {
            chosen.extend(["search_medications", "get_patient_medications", "get_pharmacy_stock", "get_low_stock_items", "get_expired_stock", "get_pharmacy_sales", "get_purchase_orders", "get_grn_receipts"]);
        }
    }
    if is_billing {
        if contains_any(&low, &["patient", "uhid", "ip0", "running", "unbilled"]) {
            chosen.extend(["get_patient_bill", "get_ip_running_charges"]);
        }
        chosen.extend(["get_billing_statistics", "get_daily_collection", "get_department_revenue", "get_outstanding_balance"]);
    }
    if is_radiology {
        chosen.extend(["search_radiology_reports", "get_radiology_statistics"]);
    }
    if is_beds_masters {
        chosen.extend(["get_bed_availability", "get_departments", "get_wards", "get_doctors"]);
    }
    // Store / inventory intent: valuation, batch stock, reorder, expiry, flow, ledger, indent pipeline, GRN trace, dashboard.
    if contains_any(&low, &[
        "store", "inventory", "stock on hand", "stock value", "valuation", "batch",
        "reorder", "near-expiry", "near expiry", "expired stock", "as of", "ledger",
        "indent", "transfer note", "grn trace", "po to", "receipt", "movement",
        "dashboard", "warehouse", "ward store", "department sub-store",
    ]) && !is_billing {
        chosen.extend([
            "get_store_directory", "get_store_hierarchy", "get_store_valuation",
            "get_store_batch_stock", "get_store_reorder", "get_store_expired_batches",
            "get_store_flow", "get_store_ledger", "get_indent_pipeline",
            "get_grn_trace", "get_purchase_orders_by_store", "get_grn_receipts_by_store",
            "get_stock_as_of", "get_store_department_usage", "get_store_adjustments",
            "get_movement_types", "get_store_dashboard",
        ]);
    }
    if is_hospital_analytics {
        // Hospital-wide rank first, then the supporting census / KPI tools.
        chosen.insert(0, "get_top_patients");
        chosen.extend(["get_hospital_kpis", "get_ip_census", "get_active_inpatients", "get_op_statistics", "get_department_performance"]);
    }
    if is_patient && !is_hospital_analytics {
        // A single patient history needs per-patient tools, not the hospital-wide rank.
        chosen.push("get_top_patients");
    }
    if is_analytics {
        chosen.extend(["data_statistics", "data_forecast", "data_anomaly_detection", "chart_generate", "generate_csv"]);
    }
    if is_infra {
        chosen.extend(["system_health", "database_list", "database_tables", "agent_memory_save", "agent_memory_search"]);
    }
    if is_docs_ext {
        chosen.extend(["read_xlsx", "read_pptx", "read_scanned_pdf", "image_ocr", "speech_to_text", "video_transcribe", "text_to_speech"]);
    }
    let is_data_image_request = is_image_gen
        && (is_patient
            || is_lab
            || is_discharge
            || is_billing
            || is_pharmacy
            || is_radiology
            || is_hrms
            || contains_any(&low, &["this patient", "patient det", "record", "table", "report", "summary", "census", "detail", "detil", "invoice", "bill", "uhid", "ip0", "stock"]));
    if is_image_gen {
        chosen.insert(0, "export_data");
        if !is_data_image_request {
            chosen.insert(1, "generate_image");
            chosen.insert(2, "image_generate");
        }
    }
    if is_web {
        chosen.extend(["web_search", "web_fetch"]);
    }
    chosen.push("tool_discover");

    let specs = all_tool_specs();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let hard_cap = 16usize;

    for name in chosen {
        if seen.len() >= hard_cap {
            break;
        }
        if !seen.insert(name.to_string()) {
            continue;
        }
        if let Some(spec) = specs.iter().find(|s| s.tool_name == name && s.implementation_status == "implemented" && s.enabled) {
            out.push(json!({
                "type": "function",
                "function": {
                    "name": spec.tool_name,
                    "description": spec.description,
                    "parameters": spec.input_schema
                }
            }));
        }
    }

    for name in extra_names {
        if seen.len() >= 20 {
            break;
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some(spec) = specs.iter().find(|s| s.tool_name == *name && s.implementation_status == "implemented" && s.enabled) {
            out.push(json!({
                "type": "function",
                "function": {
                    "name": spec.tool_name,
                    "description": spec.description,
                    "parameters": spec.input_schema
                }
            }));
        }
    }

    out
}

fn contains_any(text: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| text.contains(k))
}

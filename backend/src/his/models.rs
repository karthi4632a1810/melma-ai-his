use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatientTypeItem {
    pub id: i32,
    pub label: String,
    pub classification: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepartmentItem {
    pub id: i32,
    pub name: String,
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WardItem {
    pub id: i32,
    pub name: String,
    pub short_name: String,
    pub location: String,
    pub department_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorItem {
    pub id: i32,
    pub name: String,
    pub code: String,
    pub department_id: Option<i32>,
    pub gender: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatientMatch {
    pub patient_name: String,
    pub uhid: String,
    pub pat_id: Option<String>,
    pub ip_numbers: Vec<String>,
    pub matching_reason: String,
    pub patient_type: String,
    pub classification: String,
    pub department: String,
    pub doctor: String,
    pub op_visit_count: usize,
    pub ip_admission_count: usize,
    pub currently_admitted: bool,
    pub ward: Option<String>,
    pub bed_no: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpVisitRecord {
    pub reg_no: String,
    pub token_no: String,
    pub visit_date: String,
    pub visit_type: String,
    pub name: String,
    pub age: String,
    pub gender: String,
    pub department: String,
    pub doctor: String,
    pub referral_doctor: String,
    pub patient_type: String,
    pub classification: String,
    pub bill_status: String,
    pub mobile: String,
    pub whatsapp_no: String,
    pub email: String,
    pub address: String,
    pub city: String,
    pub abha_id: String,
    pub religion: String,
    pub mlc: String,
    pub mlc_record_number: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpDepartmentStat {
    pub department: String,
    pub orig_new: i64,
    pub orig_review: i64,
    pub orig_total: i64,
    pub zpatient_total: i64,
    pub grand_total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpStatistics {
    pub from: String,
    pub to: String,
    pub patient_type_filter: String,
    pub total_visits: i64,
    pub unique_patients: i64,
    pub original_visits: i64,
    pub original_new: i64,
    pub original_review: i64,
    pub zpatient_visits: i64,
    pub by_department: Vec<OpDepartmentStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpCensusRow {
    pub label: String,
    pub opening: i64,
    pub adm_child: i64,
    pub adm_male: i64,
    pub adm_female: i64,
    pub adm_total: i64,
    pub dis_child: i64,
    pub dis_male: i64,
    pub dis_female: i64,
    pub dis_total: i64,
    pub active_current: i64,
    pub bed_available: Option<i64>,
    pub vacant_beds: Option<i64>,
    pub occupancy_rate_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpCensusTotals {
    pub opening: i64,
    pub adm_total: i64,
    pub dis_total: i64,
    pub active_current: i64,
    pub accounting_verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpCensusReport {
    pub from: String,
    pub to: String,
    pub report_type: String,
    pub patient_type_filter: String,
    pub totals: IpCensusTotals,
    pub rows: Vec<IpCensusRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpAdmissionRecord {
    pub reg_no: String,
    pub ip_no: String,
    pub pat_id: Option<String>,
    pub patient_name: String,
    pub age: String,
    pub gender: String,
    pub patient_type: String,
    pub classification: String,
    pub admission_date: String,
    pub discharge_date: String,
    pub discharge_type: String,
    pub status: String,
    pub department: String,
    pub ward: String,
    pub bed_no: String,
    pub floor: String,
    pub doctor: String,
    pub secondary_doctor: String,
    pub ip_diagnosis: String,
    pub duration: String,
    pub mobile: String,
    pub whatsapp_no: String,
    pub email: String,
    pub address: String,
    pub abha_id: String,
    pub religion: String,
    pub mlc: String,
    pub mlc_record_number: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveInpatientRow {
    pub ip_no: String,
    pub ip_id: String,
    pub reg_no: String,
    pub patient_name: String,
    pub gender: String,
    pub department: String,
    pub ward: String,
    pub bed_no: String,
    pub doctor: String,
    pub classification: String,
    pub admission_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabOrderRecord {
    pub reg_no: String,
    pub scope: String,
    pub ip_no: Option<String>,
    pub order_id: Option<String>,
    pub is_culture: bool,
    pub report_url: Option<String>,
    pub patient_name: String,
    pub age_gender: String,
    pub patient_type: String,
    pub procedure_name: String,
    pub inline_result: String,
    pub numeric_value: Option<f64>,
    pub status: String,
    pub request_date: String,
    pub completed_date: String,
    pub ordering_doctor: String,
    pub ordering_department: String,
    pub ward: String,
    pub bed_no: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabAnalyteValue {
    pub section: String,
    pub test: String,
    pub value: String,
    pub numeric_value: Option<f64>,
    pub reference_range: String,
    pub unit: Option<String>,
    pub flag: Option<String>,
    pub order_id: Option<String>,
    pub result_date: String,
    pub patient_name: Option<String>,
    pub uhid: Option<String>,
    pub ip_no: Option<String>,
    pub department: Option<String>,
    pub scope: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetailedLabReport {
    pub order_id: String,
    pub is_culture: bool,
    pub report_url: String,
    pub status: String,
    pub analytes: Vec<LabAnalyteValue>,
    pub culture_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DischargeSummaryRecord {
    pub ip_id: String,
    pub ip_no: String,
    pub reg_no: String,
    pub patient_name: String,
    pub admission_date: String,
    pub discharge_date: String,
    pub is_signed: bool,
    pub signed_date: String,
    pub final_diagnosis: String,
    pub major_procedure: String,
    pub medications: String,
    pub summary_html_sanitized: String,
    pub summary_text: String,
    pub height: String,
    pub weight: String,
    pub review_date: String,
    pub preview_url: String,
    pub summary_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatientProfile {
    pub status: String,
    pub patient_name: String,
    pub uhid: String,
    pub pat_id: Option<String>,
    pub age: String,
    pub gender: String,
    pub patient_type: String,
    pub classification: String,
    pub currently_admitted: bool,
    pub active_admission: Option<IpAdmissionRecord>,
    pub contact: serde_json::Value,
    pub sensitive_fields_restricted: bool,
    pub op_history: Vec<OpVisitRecord>,
    pub ip_history: Vec<IpAdmissionRecord>,
    pub lab_orders: Vec<LabOrderRecord>,
    pub discharge_summaries: Vec<DischargeSummaryRecord>,
    pub availability: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JourneyEvent {
    pub timestamp: String,
    pub display_date: String,
    pub category: String,
    pub title: String,
    pub details: String,
    pub reference: Option<String>,
}

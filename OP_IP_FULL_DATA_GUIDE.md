# MAPIMS / BB15SE HIS — Complete OP, IP, Lab Report & Discharge Summary Integration Guide

> **Purpose:** Self-contained technical specification for building another website or backend service that fetches **live hospital data** from the MAPIMS / BackBone HIS (`BB15SE`):
> - **OP** counts, department/visit breakdowns, and full patient-level visit details
> - **IP** daily census (opening, admissions, discharges, active current), ward occupancy, and full patient-level admission / discharge / active details
> - **OP Lab Reports** (order history, clickable report URLs, parsed analyte values & culture reports)
> - **IP Lab Reports** (order history, clickable report URLs, parsed analyte values & culture reports)
> - **IP Discharge Summaries** (direct SQL HTML/fields + authenticated print-preview URL)
>
> **Important:** This file contains **zero real patient records and zero credentials**. All examples use synthetic placeholders (`<UHID>`, `<IP_NO>`, `<IPID>`, `<ORDER_ID>`, `<HIS_USERNAME>`, `<HIS_PASSWORD>`). Always call the BB15SE HIS from a **server-side backend** (never directly from browser JavaScript).

---

## Table of Contents

1. [Architecture & Base URLs](#1-architecture--base-urls)
2. [Authentication & Endpoint Matrix](#2-authentication--endpoint-matrix)
3. [Data Model & Join Keys (OP / IP / Lab / Discharge Summary)](#3-data-model--join-keys-op--ip--lab--discharge-summary)
4. [Mandatory Business Rules](#4-mandatory-business-rules)
5. [Master Lookups (Patient Types, Departments, Wards, Doctors)](#5-master-lookups-patient-types-departments-wards-doctors)
6. [OP Data — Counts & Full Patient Details](#6-op-data--counts--full-patient-details)
7. [IP Data — Census Counts, Ward Occupancy & Full Patient Details](#7-ip-data--census-counts-ward-occupancy--full-patient-details)
8. [OP & IP Lab Reports — Order History, URLs & Parsed Results](#8-op--ip-lab-reports--order-history-urls--parsed-results)
9. [IP Discharge Summaries — Direct SQL & Print Preview](#9-ip-discharge-summaries--direct-sql--print-preview)
10. [Ward Fast Lookup & IPID Resolver (No SQL)](#10-ward-fast-lookup--ipid-resolver-no-sql)
11. [Ready-to-Use Backend Code (Node.js / Express, Python, cURL)](#11-ready-to-use-backend-code-nodejs--express-python-curl)
12. [Environment Variables & Website API Design](#12-environment-variables--website-api-design)
13. [Security, Read-Only Guardrails & Production Checklist](#13-security-read-only-guardrails--production-checklist)
14. [Live Verification Snapshot & Troubleshooting](#14-live-verification-snapshot--troubleshooting)

---

## 1. Architecture & Base URLs

Direct SQL Server port `1433` is firewalled. All reads go over HTTP/HTTPS to the IIS/ASP.NET **BB15SE** web application:

| Environment | Base URL | Protocol | Status (Verified 2026-12-26) |
| :--- | :--- | :--- | :--- |
| **Preferred (Domain / TLS)** | `https://emr.mapims.edu.in/BB15SE` | HTTPS (443) | Live & Working |
| **Internal Hospital LAN** | `http://192.168.103.37/BB15SE` | HTTP (80) | Live & Working |

> **Why backend proxy is mandatory for another website:**
> 1. Browsers cannot safely send HIS credentials or store `ASP.NET_SessionId` cross-origin.
> 2. Calling `http://192.168.103.37/...` from an `https://` website triggers **Mixed Content** blocks and fails outside the LAN.
> 3. Exposing the QueryBuilder endpoint directly to clients allows arbitrary SQL execution. Always put your own validated REST API in front of it.

```mermaid
flowchart LR
  Browser["Your Website (Browser)"] --> Backend["Your Backend API (Node/Python)"]
  Backend -->|"POST JSON (No Login)"| QB["wsQueryBuilder.asmx/Getdataset1"]
  Backend -->|"POST JSON (No Login)"| WardWS["IPSearchWard.asmx/*"]
  Backend -->|"POST JSON (No Login)"| LabWS["wsLabServices.asmx/RETDatatable"]
  Backend -->|"POST Login -> Session Cookie"| Login["wsLogin.asmx/chkLoginNew"]
  Backend -->|"GET + ASP.NET_SessionId"| Pages["LabResultHis.aspx / LabCultureResultHis.aspx / pSummary.aspx"]
  QB --> SQL["SQL Server (BB_CONSTR)"]
```

### Standard Request / Response Envelope (ASMX JSON Endpoints)

- **HTTP Method:** `POST`
- **Headers:** `Content-Type: application/json; charset=UTF-8`
- **QueryBuilder Request Body:**
  ```json
  {
    "strQuery": "Use kmch_frontoffice; SELECT CONVERT(varchar(19), GETDATE(), 120) AS server_dt",
    "strCon": "BB_CONSTR"
  }
  ```
- **QueryBuilder Response Body (double-encoded JSON):**
  ```json
  {
    "d": "[{\"server_dt\":\"2026-12-26 12:52:32\"}]"
  }
  ```
  Always parse `response.d` with `JSON.parse()` (JS) / `json.loads()` (Python) when `typeof d === 'string'`.

---

## 2. Authentication & Endpoint Matrix

### Read-Only Endpoints (Allowed)

| Purpose | Path (append to Base URL) | Method | Auth | Data Returned |
| :--- | :--- | :---: | :---: | :--- |
| **Primary SQL / SP Read API** | `/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | `POST` | None | JSON string of row array in `d` (OP, IP, Census, Lab History, Discharge Summary SQL, Masters) |
| **Alternate SQL Read API** | `/QueryBuilder/wsQueryBuilder.asmx/GetdatasetAll` | `POST` | None | Wrapped DataSet (`{"Table": [...]}`) |
| **Lab Test Package Hierarchy** | `/Lab/wsLabServices.asmx/RETDatatable` | `POST` | None | Test-to-panel/package mapping (`Mast_Proc`, `Mast_SubProc`) |
| **Fast IP Lookup (No SQL)** | `/ward/WebService/IPSearchWard.asmx/fnPatDtl` | `POST` | None | Core inpatient snapshot by `IPregno` |
| **IP Search / IPID Resolver** | `/ward/WebService/IPSearchWard.asmx/GetPatdetail` | `POST` | None | Multi-filter IP search returning `IPID` |
| **HIS Session Login** | `/wsLogin.asmx/chkLoginNew` | `POST` | Credentials | Sets `ASP.NET_SessionId` cookie; returns `{"d":"\"1\""}` on success |
| **Routine Lab Result HTML** | `/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>` | `GET` | Cookie | HTML table `#OrdID` with test names, values, reference ranges |
| **Culture & Sensitivity HTML** | `/Lab/LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>` | `GET` | Cookie | Microbiology organism ID & antibiotic sensitivity HTML |
| **Discharge Summary Preview** | `/ward/pSummary.aspx?Action=Print&preview=yes&opt=0&Sign=0&ipid=<IPID>&Companyid=undefined` | `GET` | Cookie + JS* | Full rendered discharge summary document (*client-side JS populates shell; use Headless Chromium for PDF, or query `Mast_Dis_Summary` / `Ward_GetSummaryinfo` directly via SQL!) |
| **Patient Demographics HTML** | `/FrontOfficeCS/PatientDemographic.aspx?patid=<PATID>` | `GET` | Cookie | Full patient registration & demographic page |

### Write / DML Endpoints (NEVER USE)

Block these in your app config and never invoke them:
- `wsQueryBuilder.asmx/fnsave`, `fnUpdate`, `fnDelete`
- `wsLabServices.asmx/insert`, `Uploadfile`, `Attachfile`
- `IPSearchWard.asmx/fnDel`, `fnDeletePressore`
- `wsLogin.asmx/Delete_LogUser`

### Databases Available via `BB_CONSTR`

Primary databases for OP/IP/Lab/Discharge:
- `kmch_frontoffice` — Patients, OP/IP admissions, census, wards, beds, doctors, departments, discharges, discharge summaries
- `KMCH_Lab` — Lab order history, test catalog (`Mast_Proc`), sub-procedures (`Mast_SubProc`)
- `kmch_billing` — Patient/concession types (`mast_concessionsource`), billing statements (`Bill_Statement`)
- `KMCH_Radiology` — Radiology procedures & PACS metadata
- `KMCH_Pharmacy`, `KMCH_OT`, `KMCH_Cardiology`, `KMCH_Dietary`

---

## 3. Data Model & Join Keys (OP / IP / Lab / Discharge Summary)

```mermaid
flowchart LR
  MP["kmch_frontoffice.Mast_Patient<br/>PK: iPat_id | UHID: iReg_No"]
  MOP["Mast_OP_Admission<br/>PK: iOP_id | FK: iPat_id"]
  MIP["Mast_IP_Admission<br/>PK: iIP_id | IP NO: iIP_Reg_No | FK: iPat_id"]
  MDIS["Mast_Pat_Discharge<br/>FK: iIP_id | dDischarge_Dt"]
  MSUM["Mast_Dis_Summary<br/>PK: iDisChrg_id | FK: iIP_id<br/>cSummary (HTML), cFinal_Diag, cMeds"]
  LAB["KMCH_Lab.LabTestResultHistoryQB<br/>Match: REG No or IP NO<br/>IP/OP/OT = 'OP' or 'IP &lt;IP_NO&gt;'"]
  LRPT["LabResultHis.aspx / LabCultureResultHis.aspx<br/>Param: Orderid (from REQ NO href)"]
  PSUM["ward/pSummary.aspx<br/>Param: ipid (iIP_id)"]

  MP --> MOP
  MP --> MIP
  MIP --> MDIS
  MIP --> MSUM
  MIP --> PSUM
  MP --> LAB
  MIP --> LAB
  LAB --> LRPT
```

| Identifier | Meaning | Where It Appears |
| :--- | :--- | :--- |
| **`REG NO` / `iReg_No`** | Hospital UHID (unique patient ID across OP & IP) | OP report, IP report, Lab history (`REG No`), `Mast_Patient`, `fnPatDtl` |
| **`iPat_id`** | Internal numeric patient PK | `Mast_Patient`, `PatientDemographic.aspx?patid=<iPat_id>`, `Mast_OP_Admission`, `Mast_IP_Admission` |
| **`iOP_id`** | Internal OP visit PK | `Mast_OP_Admission`, `OPStatisticsView`, `Bill_Statement` |
| **`IP NO` / `iIP_Reg_No`** | Inpatient episode number (e.g. `IP00000000`) | IP report, Lab history (`IP/OP/OT` as `"IP <IP_NO>"`), `fnPatDtl` |
| **`iIP_id` / `IPID`** | Internal numeric IP admission PK | `Mast_IP_Admission`, `Mast_Pat_Discharge`, `Mast_Dis_Summary`, `Ward_GetSummaryinfo`, `pSummary.aspx?ipid=<iIP_id>` |
| **`Orderid`** | Lab requisition order ID (embedded in `REQ NO` HTML link) | `LabTestResultHistoryQB` → `LabResultHis.aspx?action=Search&Orderid=<Orderid>` or `LabCultureResultHis.aspx` |

---

## 4. Mandatory Business Rules

1. **`ZPATIENT` ID is ALWAYS `62`** (`kmch_billing..mast_concessionsource.iconcession_source_id = 62`).
   - These are dummy/camp/test records and **must be separated** when reporting real hospital counts.
   - **Original patients only:**
     - In `CensusRpt_KMCTC_new`: pass `@PatientType = '1,2,3,4,6,10,52'` (all active non-`62` IDs; verify dynamically if new IDs are added).
     - In `Fo_Rpt_OPPatdetailsprint_QB`: subtract `@PatType = '62'` from `@PatType = '0'`, or filter rows where `String(row['PATIENT TYPE']).trim().toUpperCase() !== 'ZPATIENT'`.
     - In `Fo_Rpt_IPPatdetailsprint_QB`: filter rows where `String(row['PATIENT TYPE']).trim().toUpperCase() !== 'ZPATIENT'` (note: `@PatType = '62'` isolates `ZPATIENT`).
   - **Isolate `ZPATIENT`:** pass `@PatientType = '62'` / `@PatType = '62'`.
2. **Authoritative Report Sources:**
   - **IP Daily Census counts:** `kmch_frontoffice..CensusRpt_KMCTC_new` (`@ReportType = '1'` dept-wise, `@ReportType = '2'` ward-wise).
   - **IP Admissions / Discharges patient rows:** `kmch_frontoffice..Fo_Rpt_IPPatdetailsprint_QB` (`@Status = '0'` = admitted in date range; `@Status = '1'` = discharged in date range).
     > **Critical distinction:** `@Status = '0'` returns **admissions during `@frmdate..@todate`**, NOT the total currently active inpatients (`OPENING + ADM - DIS`). Confirmed live on 2026-12-26: `CensusRpt_KMCTC_new` had `OPENING=647, ADM=115, DIS=69, ACTIVE=693`; `Fo_Rpt_IPPatdetailsprint_QB @Status='0'` returned exactly `115` rows and `@Status='1'` returned exactly `69` rows.
   - **OP Attendance & Visits:** `kmch_frontoffice..Fo_Rpt_OPPatdetailsprint_QB`.
   - **Lab Orders (OP & IP):** `KMCH_Lab..LabTestResultHistoryQB`.
   - **IP Discharge Summary:** `kmch_frontoffice..Mast_Dis_Summary` / `Ward_GetSummaryinfo` (SQL HTML) and `ward/pSummary.aspx` (print view).
3. **Date Formats & Timezone:**
   - Server timezone is **IST (`+05:30`)**. Verify via `SELECT CONVERT(varchar(19), GETDATE(), 120) AS server_dt, CONVERT(varchar(10), GETDATE(), 101) AS mmddyyyy`.
   - Stored procedure date params expect **`MM/DD/YYYY`** (e.g. `'12/26/2026'`).
   - Stored procedure datetime params (`CensusRpt_KMCTC_new`, `LabTestResultHistoryQB`) expect **`MM/DD/YYYY HH:mm`** (e.g. `'12/26/2026 00:00'` to `'12/26/2026 23:59'`).
4. **HTML Stripping & Link Extraction:**
   - `Fo_Rpt_IPPatdetailsprint_QB` returns `PATIENT NAME` wrapped in HTML:
     `<div><a href="javascript:...('../FrontOfficeCS/PatientDemographic.aspx?patid=<PATID>')">NAME</a></div>`
     Strip tags for plain text, and optionally regex-extract `patid=(\d+)` for demographic link/lookup.
   - `LabTestResultHistoryQB` returns `REQ NO` (when order is processed/approved) wrapped in HTML:
     `<a href="javascript:fnViewDataURL('LAB RESULT VIEW','../Lab/LabResultHis.aspx?action=Search&Orderid=<ID>');" title="View Detail Report"><ID></a>`
     (Orders with `STATUS = 'SPECIMEN YET TO BE COLLECTED'` have `REQ NO = null`.)
5. **Lab Deduplication & OP/IP Split:**
   - `LabTestResultHistoryQB` returns **one row per test/analyte**, not one row per order.
   - For order-level summaries, deduplicate by `(PATIENT_NAME_CLEAN, ORDERING_DOCTOR, Orderid)`.
   - Split OP vs IP lab rows using column `IP/OP/OT`:
     - `'OP'` → Outpatient lab order
     - Starts with `'IP '` (e.g. `'IP IP00000000'`) → Inpatient lab order (strip leading `'IP '` to get `IP NO`)
6. **Custom Column Aliasing:** When exporting or displaying a requested subset of columns (e.g. `P_NAME | DOC | LAB_REPORT_LINK`), project strictly those columns with exact requested headers.

---

## 5. Master Lookups (Patient Types, Departments, Wards, Doctors)

### 5.1 Patient / Concession Types (`kmch_billing..mast_concessionsource`)

```sql
Use kmch_billing;
SELECT iconcession_source_id, cconcession_source, bActive, bPat_type_Active
FROM mast_concessionsource
ORDER BY iconcession_source_id;
```

Verified live on 2026-12-26:

| ID | Label | `bActive` | `bPat_type_Active` | Classification |
| :---: | :--- | :---: | :---: | :--- |
| `1` | General | `1` | `1` | Original |
| `2` | Employee | `1` | `1` | Original |
| `3` | Doctor | `1` | `1` | Original |
| `4` | Corporate | `1` | `1` | Original |
| `6` | Camp | `1` | `1` | Original |
| `10` | Employee Relative | `1` | `1` | Original |
| `52` | LOYALTY PROGRAM | `1` | `0` | Original |
| **`62`** | **`ZPATIENT`** | `1` | `0` | **Dummy / Test / Camp (exclude for original counts)** |

### 5.2 Clinical Departments, Wards & Doctors

```sql
-- Clinical Departments (87 active rows verified 2026-12-26)
Use kmch_frontoffice;
SELECT iDept_id, cDept_Name, cDept_Code
FROM Mast_Dept
WHERE bActive = 1 AND iDept_Type_id = 12
ORDER BY cDept_Name;

-- Active Wards (44 active rows verified 2026-12-26)
Use kmch_frontoffice;
SELECT iWard_id, cWard_Desc, cWard_Short_Name, cLocation, iDept_id
FROM Mast_Ward
WHERE bActive = 1
ORDER BY cWard_Desc;

-- Active Internal Doctors (345 active rows verified 2026-12-26)
Use kmch_frontoffice;
SELECT iDoc_id, cDocName, cDocCode, iDept_id, cSex
FROM Mast_Doctor
WHERE bActive = 1 AND bBlocked = 0 AND cDoctorType IN ('I')
ORDER BY cDocName;
```

#### Frequently Used Department IDs (`@DeptId` / `@depid`)

| Department | `iDept_id` | Department | `iDept_id` |
| :--- | :---: | :--- | :---: |
| GENERAL MEDICINE | `206` | OPHTHALMOLOGY | `1249` |
| GENERAL SURGERY | `246` | OTORHINOLARYNGOLOGY (ENT) | `1252` |
| PAEDIATRICS | `1254` | CARDIOLOGY | `159` |
| ORTHOPAEDICS | `1250` | DERMATOLOGY | `238` |
| OBSTETRICS AND GYNAECOLOGY | `268` | PSYCHIATRY | `1261` |
| EMERGENCY MEDICINE | `1219` | RESPIRATORY MEDICINE | `1266` |
| NEPHROLOGY | `263` | UROLOGY | `291` |
| PLASTIC SURGERY | `1259` | ANAESTHESIOLOGY | `219` |
| PRIMECLINIC | `4311` | UTHIRAMERUR SPECIALITY CLINIC | `4312` |

---

## 6. OP Data — Counts & Full Patient Details

### 6.1 Stored Procedure: `kmch_frontoffice..Fo_Rpt_OPPatdetailsprint_QB`

Returns **full patient-level OP attendance rows** (and you compute total, original, ZPATIENT, new/review, gender, department, and doctor counts directly from the rows — or via `@PatType = '62'` / SQL below).

```sql
Use kmch_frontoffice;
EXEC Fo_Rpt_OPPatdetailsprint_QB
  @frmdate = '12/26/2026',
  @todate = '12/26/2026',
  @regno = '',
  @patname = '',
  @docid = '0',
  @IncludingDirectIP = '1',
  @Visittype = '0',
  @PatType = '0',
  @MatrixFormat = '0',
  @ReferredSource = '0',
  @Type = '0',
  @ClassId = '0',
  @CorporateId = '0',
  @Corporate_type = '0',
  @depid = '0',
  @RefDocCity = '0',
  @ReligionId = '0',
  @RefDocDays = '0',
  @RefDocId = '0',
  @VisitCategory = '';
```

#### Key Parameters

| Parameter | Format / Values | Notes |
| :--- | :--- | :--- |
| `@frmdate`, `@todate` | `'MM/DD/YYYY'` | Inclusive date range |
| `@regno` | `''` or UHID string | Filter single patient by UHID |
| `@patname` | `''` or partial name | `LIKE '%<patname>%'` |
| `@depid` | `'0'` or `Mast_Dept.iDept_id` | Department filter |
| `@docid` | `'0'` or `Mast_Doctor.iDoc_id` | Doctor filter |
| `@UnitId` | `0` or unit ID | Optional unit filter (default `0`) |
| `@IncludingDirectIP` | `'1'` (Yes) / `'0'` (No) | Include OP visits converted directly to IP |
| `@Visittype` | `'0'` All, `'1'` New, `'2'` Review, `'3'` Cross Consultation, `'4'` MHC Primary, `'5'` Renew/Review, `'6'` Review only | Visit classification |
| `@PatType` | `'0'` All, `'1'` General, `'4'` Corporate, **`'62'` ZPATIENT** | Single concession ID only; subtract `'62'` from `'0'` for original |
| `@VisitCategory` | `''` or CSV of `1` MHC, `2` VIP, `3` MLC, `4` Referral Doctor | Optional visit category filter |

#### Full Verified Response Schema (38 Columns, Live 2026-12-26)

| Column | Description | Column | Description |
| :--- | :--- | :--- | :--- |
| `REG NO` | Patient UHID | `CORPORATE` | Corporate / scheme name |
| `TOKEN NO` | Clinic token number | `CORPORATE TYPE` | Corporate category |
| `VISIT DATE` | `DD-MM-YYYY HH:mm` | `CAMP` | Camp name (if any) |
| `VISIT TYPE` | `NEW` / `REVIEW` / etc. | `CREATED USER` | Registration user |
| `ABHA ID` | ABHA ID (sensitive — restrict!) | `CaseType` | Case type |
| `NAME` | Patient full name | `Nationality` | Nationality |
| `AGE` | Formatted age (e.g. `45 Y`) | `Cross Consultant Doctor` | Cross-consult physician |
| `GENDER` | `MALE`, `FEMALE`, `MALE(T)`, `FEMALE(T)` | `UNIT` | Clinical unit |
| `DEPARTMENT` | Clinical department name | `REFERRAL DOCTOR CITY` | Referral city |
| `DOCTOR` | Consulting doctor | `RELIGION` | Religion (sensitive — restrict!) |
| `REFERRAL DOCTOR` | Referring doctor | `MLC` | Medico-legal flag |
| `Referral Doctor Address` | Referrer address | `BillStatus` | Receipt / paid status / fee |
| `Referral Status` | Referral status | `AREA / VILLAGE` | Area or village |
| `Referred Source` | Referral source type | `PATIENT TYPE` | `General`, `Corporate`, `ZPATIENT`, etc. |
| `Referred Source Name` | Source remarks | `MLC RECORD NUMBER` | MLC number (sensitive — restrict!) |
| `MOBILE` | Primary mobile | `RELATION OCCUPATION` | Relative occupation |
| `Address` | Full street address | `WhatsApp No` | WhatsApp mobile number |
| `City`, `District`, `State`, `EMAIL` | Location & email | | |

### 6.2 Fast OP Count-Only SQL (Lightweight Dashboard Cards)

Use `OPStatisticsView` directly when your website only needs counts (much faster than fetching thousands of full rows):

```sql
Use kmch_frontoffice;
SELECT
  COUNT(*) AS total_visits,
  COUNT(DISTINCT iReg_No) AS unique_patients,
  SUM(CASE WHEN iOP_Pat_Type_Id <> 62 THEN 1 ELSE 0 END) AS original_visits,
  SUM(CASE WHEN iOP_Pat_Type_Id = 62 THEN 1 ELSE 0 END) AS zpatient_visits,
  SUM(CASE WHEN iOP_Pat_Type_Id <> 62 AND bNew = 1 THEN 1 ELSE 0 END) AS original_new,
  SUM(CASE WHEN iOP_Pat_Type_Id <> 62 AND bNew = 0 THEN 1 ELSE 0 END) AS original_review
FROM OPStatisticsView
WHERE CONVERT(date, dOP_dt) BETWEEN CONVERT(date, '2026-12-26') AND CONVERT(date, '2026-12-26');
```

Department-wise OP counts (original vs ZPATIENT):

```sql
Use kmch_frontoffice;
SELECT
  Department,
  SUM(CASE WHEN iOP_Pat_Type_Id <> 62 AND bNew = 1 THEN 1 ELSE 0 END) AS orig_new,
  SUM(CASE WHEN iOP_Pat_Type_Id <> 62 AND bNew = 0 THEN 1 ELSE 0 END) AS orig_review,
  SUM(CASE WHEN iOP_Pat_Type_Id <> 62 THEN 1 ELSE 0 END) AS orig_total,
  SUM(CASE WHEN iOP_Pat_Type_Id = 62 THEN 1 ELSE 0 END) AS zpatient_total,
  COUNT(*) AS grand_total
FROM OPStatisticsView
WHERE CONVERT(date, dOP_dt) = CONVERT(date, '2026-12-26')
GROUP BY Department
ORDER BY grand_total DESC;
```

> **Note:** `OPStatisticsView` also exposes `iOP_id`, `iDept_id`, `idoc_id`, `iUnit_Id`, `iAdmission_Cat`, `dOP_dt`, `VisitDateTime`, `cABHAId`, `Mobile`, `cWhatsApp_No`, `BillStatus`, `PATIENT TYPE` — ideal for server-side pagination and filtering. If you want strict 100% parity with the BackBone OP report UI, keep `Fo_Rpt_OPPatdetailsprint_QB` as the canonical reference.

### 6.3 Shift / Time-Window Filtering on OP

`Fo_Rpt_OPPatdetailsprint_QB` takes date-level bounds. To filter e.g. `08:00–12:00`, filter `VISIT DATE` (`DD-MM-YYYY HH:mm`) on the backend after fetch, or add `AND CAST(dOP_dt AS time) BETWEEN '08:00:00' AND '12:00:00'` on `OPStatisticsView`.

---

## 7. IP Data — Census Counts, Ward Occupancy & Full Patient Details

### 7.1 Department-Wise IP Census Counts (`CensusRpt_KMCTC_new`, `@ReportType = '1'`)

```sql
Use kmch_frontoffice;
EXEC CensusRpt_KMCTC_new
  @Fromdate = '12/26/2026 00:00',
  @Todate = '12/26/2026 23:59',
  @DeptId = '0',
  @wardid = '0',
  @ReportType = '1',
  @PatientType = '1,2,3,4,6,10,52';
```

- `@PatientType = ''` → All patients (including `ZPATIENT = 62`)
- `@PatientType = '1,2,3,4,6,10,52'` → **Original patients only** (excluding `62`)
- `@PatientType = '62'` → **`ZPATIENT` only**

**Accounting invariant:** `ACTIVECURRENTDATE = OPENING + ADM-TOTAL - DIS-TOTAL`

**Columns (11):**
`Department`, `OPENING`, `ADM-CHILD`, `ADM-MALE`, `ADM-FEMALE`, `ADM-TOTAL`, `DIS-CHILD`, `DIS-MALE`, `DIS-FEMALE`, `DIS-TOTAL`, `ACTIVECURRENTDATE`

### 7.2 Ward-Wise Bed Occupancy & Vacancy (`CensusRpt_KMCTC_new`, `@ReportType = '2'`)

Same call with `@ReportType = '2'`.

**Columns (17):**
`Date`, `Ward`, `PREV REM`, `ADM-CHILD`, `ADM-MALE`, `ADM-FEMALE`, `ADM-TOTAL`, `DIS-CHILD`, `DIS-MALE`, `DIS-FEMALE`, `DIS-TOTAL`, `TRANS IN`, `TRANS OUT`, `TOT OCC`, `BED AVAL`, `NO OF VACC`, `OCC RATE %`

### 7.3 Full Patient-Level IP Admissions (`@Status = '0'`) & Discharges (`@Status = '1'`)

```sql
Use kmch_frontoffice;
EXEC Fo_Rpt_IPPatdetailsprint_QB
  @frmdate = '12/26/2026',
  @todate = '12/26/2026',
  @patname = '',
  @regno = '',
  @ipno = '',
  @docid = '0',
  @MatrixFormat = '0',
  @wardid = '0',
  @Status = '0',          -- '0' = Admissions in date range | '1' = Discharges in date range
  @PatType = '0',         -- '0' = All | '62' = ZPATIENT only | '1' = General | '4' = Corporate
  @Corporate_type = '0',
  @depid = '0',
  @BedId = '0',
  @RegDocCity = '0',
  @optoip = '0',
  @ReligionId = '0',
  @RefDocDays = '0',
  @VisitCategory = '',
  @CorporateId = '',
  @unit = '0',
  @grpby = '0';
```

#### Full Verified Response Schema (47 Columns for `@Status='0'`, 48 Columns for `@Status='1'`)

`REG NO`, `IP NO`, `ADMISSION DATE`, `ER to IP Convert`, `ABHA ID`, `PATIENT NAME` *(HTML link — strip tags!)*, `PATIENT TYPE`, `AGE`, `GENDER`, `RELATION`, `RELATION NAME`, `Relation occupation`, `MOBILE`, `ADDRESS`, `City`, `District`, `State`, `EMAIL`, `DEPARTMENT`, `DOCTOR`, `SECONDARY DOCTOR`, `REFERRAL DOCTOR`, `Referral Status`, `Referred Source`, `Referred Source Name`, `CAMP`, `CORPORATE`, `FLOOR`, `WARD`, `BED NO`, `DISCHARGE DATE`, **`DISCHARGE TYPE`** *(present on `@Status='1'`)*, `DURATION`, `CREATED USER`, `CaseType`, `Nationality`, `DOCTOR1`, `Coodinator`, `CaseManager`, `IP_Diagnosis`, `OP to IP`, `REFERRAL DOCTOR CITY`, `MLC`, `RELIGION`, `AREA / VILLAGE`, `MLC RECORD NUMBER`, `WhatsApp No`, `IPVISIT`

### 7.4 Patient-Level Opening / Active Inpatients Snapshot

Because `Fo_Rpt_IPPatdetailsprint_QB @Status = '0'` only lists **new admissions** in the date range, use `MIS_Occ_Census_FO` (which matched `OPENING = 647` exactly on 2026-12-26) to list the **previous midnight's occupying patients** at patient level:

```sql
Use kmch_frontoffice;
SELECT
  c.cIPNo AS ip_no,
  c.iIPId AS ip_id,
  mp.iReg_No AS reg_no,
  mp.cPat_Name AS patient_name,
  mp.cSex AS sex,
  md.cDept_Name AS department,
  mw.cWard_Desc AS ward,
  mb.cBed_No AS bed_no,
  doc.cDocName AS doctor,
  ip.iIP_pat_Type_id AS pat_type_id,
  CASE WHEN ip.iIP_pat_Type_id = 62 THEN 'ZPATIENT' ELSE 'ORIGINAL' END AS classification,
  CONVERT(varchar(19), ip.dIP_dt, 120) AS admission_dt
FROM MIS_Occ_Census_FO c
INNER JOIN IPStatisticsView_census ip ON ip.iip_id = c.iIPId
LEFT JOIN Mast_Patient mp ON mp.iPat_id = ip.iPat_id
LEFT JOIN Mast_Dept md ON md.iDept_id = ip.iDept_id
LEFT JOIN Mast_Ward mw ON mw.iWard_id = c.iWard_id
LEFT JOIN Mast_BedMaster mb ON mb.iBed_id = c.iAlloc_Bed_ID
LEFT JOIN Mast_Doctor doc ON doc.iDoc_id = c.iDoc_ID
WHERE CONVERT(date, c.dCDate) = DATEADD(day, -1, CONVERT(date, '2026-12-26'))
  AND ip.iIP_pat_Type_id <> 62 -- remove this line to include ZPATIENT (62)
ORDER BY md.cDept_Name, mw.cWard_Desc, mb.cBed_No;
```

> To build the **live currently active patient list**, union the opening patients above with today's admissions (`Fo_Rpt_IPPatdetailsprint_QB @Status='0'`, or `Mast_IP_Admission` where `CONVERT(date, dIP_dt) = '2026-12-26'`), deduplicate by `ip_no`, and remove today's discharges (`Fo_Rpt_IPPatdetailsprint_QB @Status='1'`).

---

## 8. OP & IP Lab Reports — Order History, URLs & Parsed Results

### 8.1 Step 1 — Fetch Lab Order History (`KMCH_Lab..LabTestResultHistoryQB`)

Works for **both OP and IP** patients (no login required):

```sql
Use KMCH_Lab;
EXEC LabTestResultHistoryQB
  @FromDate = '12/26/2026 00:00',
  @ToDate = '12/26/2026 23:59',
  @RegNo = '',          -- Pass UHID to fetch a single OP or IP patient's labs
  @RequestNo = '',
  @IPNO = '',           -- Pass IP NO (e.g. 'IP00000000') for IP-only labs
  @BillNo = '',
  @PatName = '',
  @BedNo = '',
  @Dept = '',           -- Keep empty unless exact lab dept matches; avoid wide multi-day scans (may HTTP 500)
  @Doc = '0',
  @Proc = '0',
  @PatCategory = '1,2,3',
  @Status = '0',
  @bDiscaintimation = '1',
  @PatType = '0',
  @Result = '1';
```

> **Lookup tip for a patient ID (OP or IP):**
> - If input starts with `IP`, try `@IPNO = '<IP_NO>'`, then stripped digits without `IP`, then fallback to `@RegNo`.
> - If input is digits (UHID), try `@RegNo = '<UHID>'`, then fallback to `@IPNO = '<UHID>'`, then `'IP<UHID>'`.
> - To keep queries fast, query smaller date windows (e.g., 4–24 hours for hospital-wide lists, or up to 30 days for a single patient).

#### Full Verified Response Schema (25 Columns, Live 2026-12-26)

| Column | Notes |
| :--- | :--- |
| `REG No` | Patient UHID |
| `IP/OP/OT` | **`'OP'`** for Outpatient labs; **`'IP <IP_NO>'`** (e.g. `'IP IP00000000'`) for Inpatient labs |
| `REQ NO` | HTML link containing `Orderid=<ID>` (or `null` if specimen not yet collected) |
| `REQUEST DATE` | Order timestamp |
| `DEPT RECEIVE DATE` | Lab receive timestamp |
| `WAITING TAT` | Turnaround wait time |
| `PATIENT NAME` | Patient name (trim trailing commas/spaces) |
| `AGE / GENDER` | Formatted age and gender |
| `PATIENT TYPE` | `General`, `Corporate`, `ZPATIENT`, etc. |
| `SOURCE NAME` | Referral / source |
| `PROCEDURE` | Test / panel name (often includes `[PACKAGE]` in brackets) |
| `RESULT` | Inline summary result text (if single-value) |
| `STATUS` | Verified values: `RESULT APPROVED`, `RESULT ENTERED`, `COMPLETED`, `IN PROCESS`, `DEPT RECEIVE PENDING`, `SPECIMEN YET TO BE COLLECTED`, `CANCELLED` |
| `ORDERING DOCTOR` | Ordering physician |
| `ORDERING DEPARTMENT` | Ordering clinical department |
| `WARD`, `BED NO` | Populated for IP; blank/`-` for OP |
| `BILL NO`, `BILL DATE` | Lab billing reference |
| `COMPLETED DATE`, `COMP BY`, `RUN BY` | Validation timestamps & staff |
| `MOBILE` | Contact number |
| `REVERT REASON`, `REVERT USER` | Reversion audit info |

### 8.2 Step 2 — Extract `Orderid` & Build Clickable Report URLs

From `row['REQ NO']` (or `row['PROCEDURE']` fallback):
- Regex: `/Orderid=(\d+)/i`
- Route:
  - If string contains `LabCultureResultHis` → **Culture & Sensitivity URL:**
    `https://emr.mapims.edu.in/BB15SE/Lab/LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>`
    *(LAN equivalent: `http://192.168.103.37/BB15SE/Lab/LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>`)*
  - Otherwise → **Routine Lab Result URL:**
    `https://emr.mapims.edu.in/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>`
    *(LAN equivalent: `http://192.168.103.37/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>`)*

Markdown format for tables / reports:
```markdown
[View Report (<ORDER_ID>)](https://emr.mapims.edu.in/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>)
```

Deduplicate order-level tables by `(cleanPatientName, orderingDoctor, orderId)`.

### 8.3 Step 3 — Fetch Detailed Test Values (Authenticated HTML Scraping)

1. `POST https://emr.mapims.edu.in/BB15SE/wsLogin.asmx/chkLoginNew`
   ```json
   { "UsrName": "<HIS_USERNAME>", "UsrPwd": "<HIS_PASSWORD>", "LogOpt": 2 }
   ```
   Save `Set-Cookie: ASP.NET_SessionId=...` in a cookie jar. Success returns `d` not equal to `""`, `"0"`, `"-1"`, `0`, or `-1` (typically `"\"1\""`).
2. `GET https://emr.mapims.edu.in/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>` with the session cookie.
3. Parse HTML table **`#OrdID`** (e.g. with `cheerio` / `BeautifulSoup`):
   - Ignore `tr.trtest`.
   - Rows with `< 3` `<td>` cells → section header (`{ section: td[0] }`).
   - Rows with `>= 3` `<td>` cells → analyte row:
     - `td[0]` = test name
     - `td[1]` = result value
     - `td[2]` = biological reference range / unit
4. Optional package grouping (no login): `POST /Lab/wsLabServices.asmx/RETDatatable` using recursive CTE over `KMCH_Lab..Mast_Proc` and `KMCH_Lab..Mast_SubProc` (`sp.iProc_id` → `sp.iReports_To`, `sp.bActive = 1`).
5. For microbiology cultures, `GET .../LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>` with the same session cookie to extract organism & antibiotic sensitivity tables.

### 8.4 Step 4 — Generate a Formatted Lab Report PDF ("Diagnostics Summary")

To produce a multi-date, color-flagged **Lab Report PDF** from the HIS URL (matching the Diagnostics Summary Portal pipeline):

1. **Fetch orders (`LabTestResultHistoryQB`):**
   - For **OP / UHID lookup:** query `@RegNo = '<UHID>'` across the desired window (default last 30 days).
   - For **IP discharged patients:** start **1 week before admission** (pre-admission buffer) through discharge date; if `@IPNO` returns nothing, fall back to `@RegNo = '<UHID>'`.
   - Extract `Orderid` from `REQ NO`, skipping smear/narrative-only rows (e.g. `PERIPHERAL SMEAR`) when building a numeric chart table.
2. **Fetch package/panel grouping (optional, no login):**
   `POST /Lab/wsLabServices.asmx/RETDatatable` with:
   ```sql
   Use KMCH_Lab;
   WITH ProcHierarchy AS (
     SELECT p.iProc_id AS TestId, p.cProc_Name AS TestName, p.iProc_id AS PkgId, p.cProc_Name AS PackageName, 0 AS Depth
     FROM Mast_Proc p
     UNION ALL
     SELECT ph.TestId, ph.TestName, parent.iProc_id AS PkgId, parent.cProc_Name AS PackageName, ph.Depth + 1 AS Depth
     FROM ProcHierarchy ph
     JOIN Mast_SubProc sp ON ph.PkgId = sp.iProc_id
     JOIN Mast_Proc parent ON sp.iReports_To = parent.iProc_id
     WHERE sp.bActive = 1
   )
   SELECT p.cProc_Name AS TestName, ph.PackageName AS CategoryName
   FROM Mast_Proc p
   JOIN (
     SELECT TestId, PackageName, ROW_NUMBER() OVER (PARTITION BY TestId ORDER BY Depth DESC) AS rn
     FROM ProcHierarchy WHERE Depth > 0
   ) ph ON p.iProc_id = ph.TestId AND ph.rn = 1;
   ```
   Ignore generic lab department names (`HAEMATOLOGY`, `BIOCHEMISTRY`, `CLINICAL PATHOLOGY`, `SEROLOGY`, `MICROBIOLOGY`, `HISTOPATHOLOGY`, `CYTOLOGY`, `MOLECULAR BIOLOGY`, `IMMUNOLOGY`, `BLOOD BANK`) so tests group under panel names (e.g. `COMPLETE BLOOD COUNT`, `LIVER FUNCTION TEST`).
3. **Login & fetch each order's HTML (`chkLoginNew` → `LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>`):**
   - Parse `#OrdID` rows (`test`, `value`, `range`). Ignore narrative remarks (`CLINICAL DETAILS`, `CRITICAL VALUE`, `IMPRESSION`, `REMARK`, `COMMENT`, `NOTE`, values/ranges > 30 chars).
   - **Same-day repeats:** if a test already has a value on `DD-MM-YYYY`, append a second row (`__rep2`, `__rep3`) labeled with the order time (`H:MM AM/PM`) so no result is overwritten.
   - **Flagging rule (`getStatusColor`):**
     - `min - max` → `< min` = `L` (low), `> max` = `H` (high), else normal.
     - `> limit` → `<= limit` = `L`, else normal.
     - `< limit` / `upto limit` / `up to limit` → `> limit` = `H`, else normal.
   - **Layout:** Chunk date columns (`DD-MM-YYYY`) into **4 dates per A4 portrait block** (`page-break-after: always`), render hospital letterhead + patient card (UHID, IP/OP, Bed, Ward, Unit, Report Period, Blood Group if present) + grouped table + H/L legend + disclaimer at the end.
4. **Render HTML to PDF via Headless Chromium (`renderHtmlToPdf`):**
   Always pass a unique `--user-data-dir` per call (prevents `SingletonLock` collisions on concurrent requests) and enforce a hard timeout with `SIGKILL`:
   ```javascript
   import fs from 'fs';
   import os from 'os';
   import path from 'path';
   import crypto from 'crypto';
   import { execFile } from 'child_process';
   import { promisify } from 'util';

   const execFileAsync = promisify(execFile);
   const CHROME_BIN = process.env.CHROME_PATH || '/usr/bin/chromium';

   export function getStatusColor(val, rangeStr) {
     if (!val || !rangeStr || val === '—' || val === '--') return null;
     const numVal = parseFloat(String(val).replace(/[<>=\s]/g, ''));
     if (Number.isNaN(numVal)) return null;
     const s = String(rangeStr);
     const rangeMatch = s.match(/([0-9.]+)\s*-\s*([0-9.]+)/);
     if (rangeMatch) {
       if (numVal < parseFloat(rangeMatch[1])) return 'low';
       if (numVal > parseFloat(rangeMatch[2])) return 'high';
       return 'normal';
     }
     const gt = s.match(/>\s*([0-9.]+)/);
     if (gt) return numVal <= parseFloat(gt[1]) ? 'low' : 'normal';
     const lt = s.match(/<\s*([0-9.]+)|up\s*to\s*([0-9.]+)/i);
     if (lt) return numVal > parseFloat(lt[1] || lt[2]) ? 'high' : 'normal';
     return null;
   }

   export async function renderHtmlToPdf(html, outPath) {
     const tmpHtml = path.join(os.tmpdir(), `report-${crypto.randomUUID()}.html`);
     const profileDir = path.join(os.tmpdir(), `chrome-profile-${crypto.randomUUID()}`);
     fs.writeFileSync(tmpHtml, html, 'utf8');
     try {
       await execFileAsync(
         CHROME_BIN,
         [
           '--headless=new',
           '--disable-gpu',
           '--disable-software-rasterizer',
           '--disable-dev-shm-usage',
           '--disable-setuid-sandbox',
           '--no-sandbox',
           `--user-data-dir=${profileDir}`,
           '--virtual-time-budget=8000',
           `--print-to-pdf=${outPath}`,
           '--no-pdf-header-footer',
           `file://${tmpHtml}`,
         ],
         { timeout: 60_000, killSignal: 'SIGKILL' },
       );
       if (!fs.existsSync(outPath)) throw new Error('Chrome exited without producing a PDF file');
     } finally {
       fs.rmSync(tmpHtml, { force: true });
       try { fs.rmSync(profileDir, { recursive: true, force: true }); } catch {}
     }
   }
   ```
   - **Pending/uncollected orders:** If `LabResultHis.aspx` lacks `#OrdID`, check `STATUS` (`SPECIMEN YET TO BE COLLECTED`, `IN PROCESS`, `DEPT RECEIVE PENDING`, `CANCELLED`) and report it cleanly instead of failing.
   - **Culture reports:** Render the HTML fetched from `LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>` separately (sanitized) with `renderHtmlToPdf`.

---

## 9. IP Discharge Summaries — Direct SQL & Print Preview

There are **two ways** to fetch an IP Discharge Summary. Prefer **Option A (Direct SQL)** for fast JSON/HTML inside your website, and use **Option B (`pSummary.aspx`)** only when you need the HIS's exact client-rendered print PDF.

### Option A — Direct SQL via QueryBuilder (Fast, No Login, No Headless Browser)

Verified live on 2026-12-26: `kmch_frontoffice..Mast_Dis_Summary` contains **61,449** records (**61,274** active with non-empty `cSummary` HTML; **737** discharged patients in the last 7 days have an active summary; `cSumPdf` is populated on `0` rows — do **not** rely on `cSumPdf`).

#### Schema: `kmch_frontoffice..Mast_Dis_Summary` (25 Columns)

`iDisChrg_id` (int), `iIP_id` (int), `iPat_id` (int), `iAge` (int), `dDisChrg_dt` (datetime), `cMajor_Proce` (nvarchar(max)), `cFinal_Diag` (nvarchar(max)), `cSummary` (nvarchar(max) — **HTML**), `iUser_id` (int), `bSign` (int), `iDis_Doc_id` (int), `dCreated` (datetime), `bActive` (int), `iAdmit_DocId` (int), `bReview_dt` (datetime), `iHeight` (varchar), `iWeight` (varchar), `cMeds` (varchar(max)), `cFooterCnt` (varchar(5000)), `iDisdateUpdt` (tinyint), `cContactHosp` (varchar(5000)), `dSign_Dt` (datetime), `iSignUser_Id` (int), `cSumPdf` (nvarchar(max)), `cPdfStatus` (varchar(250))

> **Related tables:**
> - `Mast_Pat_Discharge`: `iIP_id`, `dDischarge_Dt`, `dAdvice_Dis_dt`, `iDischarge_Type_id`, `iDC_Summ_Raised`, `iPat_DC_Summ_id`, `bActive`
> - `Mast_Dis_Summary_Sign_Dtl`: digital signature metadata (`bSign`, `dCreated`, `cZoho_*`, `cSigndesk*`, `cPDFBytes`)
> - `Mast_Dissummary_Attach`: attached files (`iDisChrg_id`, `cFileName`, `bActive`, `cAttach_file`)

#### Query 1 — Using Existing Stored Procedure `Ward_GetSummaryinfo`

```sql
-- @opt = 1 returns full HTML summary in column [Summary]
Use kmch_frontoffice;
EXEC Ward_GetSummaryinfo @ipid = <IPID>, @opt = 1;

-- @opt = 2 returns [MajorProc], [FinDiag] (may be empty if embedded inside HTML Summary)
Use kmch_frontoffice;
EXEC Ward_GetSummaryinfo @ipid = <IPID>, @opt = 2;
```

#### Query 2 — Full Metadata + Summary HTML by `IP NO` or Date Range

```sql
Use kmch_frontoffice;
SELECT
  ip.iIP_id,
  ip.iIP_Reg_No AS ip_no,
  mp.iReg_No AS reg_no,
  mp.cPat_Name AS patient_name,
  CONVERT(varchar(19), ip.dIP_dt, 120) AS admission_dt,
  CONVERT(varchar(19), s.dDisChrg_dt, 120) AS discharge_dt,
  s.bSign AS is_signed,
  CONVERT(varchar(19), s.dSign_Dt, 120) AS signed_dt,
  s.cFinal_Diag AS final_diagnosis,
  s.cMajor_Proce AS major_procedure,
  s.cMeds AS medications,
  s.cSummary AS summary_html,
  CONVERT(varchar(19), s.bReview_dt, 120) AS review_dt,
  s.iHeight, s.iWeight
FROM Mast_Dis_Summary s
INNER JOIN Mast_IP_Admission ip ON ip.iIP_id = s.iIP_id
INNER JOIN Mast_Patient mp ON mp.iPat_id = ip.iPat_id
WHERE s.bActive = 1
  AND ip.iIP_Reg_No = 'IP00000000'; -- or filter ip.iIP_pat_Type_id <> 62 and date range on s.dDisChrg_dt
```

> **XSS Safety:** `cSummary` / `Summary` is raw HTML from the HIS. **Always sanitize HTML** (e.g., DOMPurify / `sanitize-html`) or render inside a sandboxed `<iframe sandbox="">` before displaying it on your website!
>
> **Generating a PDF from Option A:** Wrap the sanitized `summary_html` in a styled A4 print template (hospital letterhead + patient metadata + `@page { size: A4 portrait; margin: 9mm 10mm; }`) and pass it to `renderHtmlToPdf(html, outPath)` from Section 8.4 — no live `pSummary.aspx` browser load required.

### Option B — Generate Discharge Summary PDF from `pSummary.aspx` (Headless Chromium)

Use this when you need the HIS's exact client-side rendered print view:

1. **Login** via `POST https://emr.mapims.edu.in/BB15SE/wsLogin.asmx/chkLoginNew` and capture the `ASP.NET_SessionId` cookie.
2. **Resolve internal `IPID`** from `IP NO` via `POST /ward/WebService/IPSearchWard.asmx/GetPatdetail` (see Section 10.2) → read `rows[0].IPID`.
3. **Open the print URL in headless Chromium with the session cookie** (plain HTTP `GET` only returns an empty JS shell):
   ```text
   https://emr.mapims.edu.in/BB15SE/ward/pSummary.aspx?Action=Print&preview=yes&opt=0&Sign=0&ipid=<IPID>&Companyid=undefined
   ```
4. **Wait for JavaScript to populate the DOM**, verify patient/clinical content exists (if empty, mark `summaryDataMissing: true` → **"No Summary"** and do **not** send to patients), optionally inject hospital letterhead/print CSS, and export A4 PDF.

Example using **Playwright** (`npm install playwright`):

```javascript
import { chromium } from 'playwright';
import axios from 'axios';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');

export async function generateDischargeSummaryPdf(ipNo, outPath) {
  // 1. Resolve IPID (no SQL)
  const { data: search } = await axios.post(
    `${BASE_URL}/ward/WebService/IPSearchWard.asmx/GetPatdetail`,
    {
      Opt: 1, Patname: '', Relname: '', Regno: '', IPno: ipNo,
      Wardid: 0, Bedtype: 0, Bedno: '', Phy: 0, Age: 0, Aflg: 0, Agetwo: 0,
      Sex: '', Pattype: 1, Admfrmdt: '', Admtodt: '', Disfrmdt: '', Distodt: '',
      DOBdt: '', UsrId: '0', Cityid: 0,
    },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: 30_000 },
  );
  const rows = typeof search?.d === 'string' ? JSON.parse(search.d) : (search?.d || []);
  const ipid = rows[0]?.IPID;
  if (!ipid) return { ok: false, reason: 'IPID not found' };

  // 2. Authenticate and extract ASP.NET_SessionId
  const loginRes = await axios.post(
    `${BASE_URL}/wsLogin.asmx/chkLoginNew`,
    { UsrName: process.env.EMR_USERNAME, UsrPwd: process.env.EMR_PASSWORD, LogOpt: process.env.EMR_LOG_OPT || '2' },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: 30_000 },
  );
  const setCookie = (loginRes.headers['set-cookie'] || []).find((c) => c.startsWith('ASP.NET_SessionId='));
  if (!setCookie) throw new Error('Missing ASP.NET_SessionId cookie from chkLoginNew');
  const sessionValue = setCookie.split(';')[0].split('=')[1];
  const parsedUrl = new URL(BASE_URL);

  // 3. Render pSummary.aspx in headless Chromium with session cookie
  const browser = await chromium.launch({
    headless: true,
    args: ['--no-sandbox', '--disable-setuid-sandbox', '--disable-dev-shm-usage', '--disable-gpu'],
  });
  try {
    const context = await browser.newContext();
    await context.addCookies([{
      name: 'ASP.NET_SessionId',
      value: sessionValue,
      domain: parsedUrl.hostname,
      path: '/',
      httpOnly: true,
      secure: parsedUrl.protocol === 'https:',
    }]);
    const page = await context.newPage();
    const summaryUrl = `${BASE_URL}/ward/pSummary.aspx?Action=Print&preview=yes&opt=0&Sign=0&ipid=${encodeURIComponent(ipid)}&Companyid=undefined`;
    await page.goto(summaryUrl, { waitUntil: 'networkidle', timeout: 60_000 });
    await page.waitForTimeout(1000);

    const bodyText = (await page.evaluate(() => document.body.innerText || '')).trim();
    if (bodyText.length < 50) {
      return { ok: false, summaryDataMissing: true, ipid }; // "No Summary" — never send to patient
    }
    await page.pdf({ path: outPath, format: 'A4', printBackground: true, margin: { top: '9mm', right: '10mm', bottom: '9mm', left: '10mm' } });
    return { ok: true, summaryDataMissing: false, ipid, outPath };
  } finally {
    await browser.close();
  }
}
```

---

## 10. Ward Fast Lookup & IPID Resolver (No SQL)

When your user searches by `IP NO` and you need `iIP_id` (`IPID`) for `Ward_GetSummaryinfo` or `pSummary.aspx` without writing SQL:

### 10.1 `POST /ward/WebService/IPSearchWard.asmx/fnPatDtl`

Request:
```json
{ "IPregno": "IP00000000" }
```

Verified response keys (16):
`iPat_id`, `iReg_No`, `iIp_Reg_No`, `iIp_id`, `PatName`, `Age`, `cAdmit_DocName`, `DOA`, `BedNoWard`, `iMLC`, `DischargeDate`, `iNewFile_Mrd_Status`, `iDoc_id`, `iBed_id`, `curBedType`, `iBed_Type_id`

### 10.2 `POST /ward/WebService/IPSearchWard.asmx/GetPatdetail`

Request:
```json
{
  "Opt": 1, "Patname": "", "Relname": "", "Regno": "", "IPno": "IP00000000",
  "Wardid": 0, "Bedtype": 0, "Bedno": "", "Phy": 0, "Age": 0, "Aflg": 0,
  "Agetwo": 0, "Sex": "", "Pattype": 1, "Admfrmdt": "", "Admtodt": "",
  "Disfrmdt": "", "Distodt": "", "DOBdt": "", "UsrId": "0", "Cityid": 0
}
```

Verified response keys (43):
`docid`, `ibed_type_id`, `DocName`, `ipat_id`, `regno`, `IPID`, `IPRegNo`, `ipdate`, `dreg_dt`, `csal`, `PatientName`, `iAge`, `csex`, `city`, `cbed_no`, `bedtype`, `ward`, `Wardid`, `PatientStatus`, `Patient Status`, `Patientbedstatus`, `Paymentcomplete`, `mstatus`, `dob`, `crphone`, `city1`, `crelationname`, `relation`, `status`, `currentbed`, `curbedid`, `bSign`, `imgSign`, `Patientnamelnk`, `isBlocked`, `BlockRemarks`, `cMobile`, `Disdocid`, `Bedid`, `ERPatient`, `downimg`, `Disintimid`, `Exbedcount`

---

## 11. Ready-to-Use Backend Code (Node.js / Express, Python, cURL)

### 11.1 Node.js (`hisClient.js` — ESM, Node 20+)

Dependencies: `npm install axios axios-cookiejar-support tough-cookie cheerio express dotenv`

```javascript
import axios from 'axios';
import { wrapper } from 'axios-cookiejar-support';
import { CookieJar } from 'tough-cookie';
import * as cheerio from 'cheerio';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');
const QB_URL = `${BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`;
const LOGIN_URL = `${BASE_URL}/wsLogin.asmx/chkLoginNew`;
const TIMEOUT_MS = Number(process.env.HIS_TIMEOUT_MS || 60_000);
const ORIGINAL_PATIENT_TYPES = '1,2,3,4,6,10,52'; // Excludes ZPATIENT (62)

const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;
const INT_RE = /^\d{1,10}$/;
const ID_RE = /^(IP)?\d{4,12}$/i;

function assertDate(iso) {
  if (!DATE_RE.test(iso)) throw new Error('Date must be YYYY-MM-DD');
  return `${iso.slice(5, 7)}/${iso.slice(8, 10)}/${iso.slice(0, 4)}`; // MM/DD/YYYY
}
function assertInt(v, name = 'id') {
  const s = String(v ?? '0').trim();
  if (!INT_RE.test(s)) throw new Error(`Invalid integer for ${name}`);
  return s;
}
function safeSqlText(v) {
  return String(v ?? '').replace(/[';\0\r\n]/g, '').trim().slice(0, 40);
}
export function stripHtml(v) {
  return String(v ?? '').replace(/<[^>]*>/g, '').trim();
}
export function extractOrderLink(rawHtml) {
  const raw = String(rawHtml ?? '');
  const m = raw.match(/Orderid=(\d+)/i);
  if (!m) return { orderId: '', isCulture: false, url: '' };
  const orderId = m[1];
  const isCulture = /LabCultureResultHis/i.test(raw);
  const page = isCulture ? 'LabCultureResultHis.aspx' : 'LabResultHis.aspx';
  return { orderId, isCulture, url: `${BASE_URL}/Lab/${page}?action=Search&Orderid=${orderId}` };
}

export async function runQuery(strQuery) {
  const res = await axios.post(
    QB_URL,
    { strQuery, strCon: 'BB_CONSTR' },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: TIMEOUT_MS },
  );
  const raw = res.data?.d;
  const parsed = typeof raw === 'string' && raw.trim() ? JSON.parse(raw) : raw;
  return Array.isArray(parsed) ? parsed : [];
}

// 1. OP full patient-level register + computed counts
export async function getOpData(fromIso, toIso = fromIso, { deptId = '0', docId = '0', visitType = '0', includeDirectIp = '1', patType = '0' } = {}) {
  const frm = assertDate(fromIso);
  const to = assertDate(toIso);
  const sql = `Use kmch_frontoffice EXEC Fo_Rpt_OPPatdetailsprint_QB ` +
    `@frmdate='${frm}', @todate='${to}', @regno='', @patname='', @docid='${assertInt(docId, 'docId')}', ` +
    `@IncludingDirectIP='${includeDirectIp === '0' ? '0' : '1'}', @Visittype='${assertInt(visitType, 'visitType')}', ` +
    `@PatType='${assertInt(patType, 'patType')}', @MatrixFormat='0', @ReferredSource='0', @Type='0', @ClassId='0', ` +
    `@CorporateId='0', @Corporate_type='0', @depid='${assertInt(deptId, 'deptId')}', @RefDocCity='0', ` +
    `@ReligionId='0', @RefDocDays='0', @RefDocId='0', @VisitCategory=''`;
  const rows = await runQuery(sql);
  const isZpat = (r) => String(r['PATIENT TYPE'] ?? '').trim().toUpperCase() === 'ZPATIENT';
  const original = rows.filter((r) => !isZpat(r));
  const zpatient = rows.filter(isZpat);
  return {
    counts: {
      total: rows.length,
      original: original.length,
      zpatient: zpatient.length,
      uniqueRegNoTotal: new Set(rows.map((r) => r['REG NO'])).size,
      uniqueRegNoOriginal: new Set(original.map((r) => r['REG NO'])).size,
    },
    rows,
  };
}

// 2. IP Census counts (@ReportType: '1' dept-wise, '2' ward-wise)
export async function getIpCensus(fromIso, toIso = fromIso, { reportType = '1', deptId = '0', wardId = '0', patientType = 'original' } = {}) {
  const frm = `${assertDate(fromIso)} 00:00`;
  const to = `${assertDate(toIso)} 23:59`;
  const pt = patientType === 'original' ? ORIGINAL_PATIENT_TYPES : patientType === 'zpatient' ? '62' : '';
  const sql = `Use kmch_frontoffice EXEC CensusRpt_KMCTC_new ` +
    `@Fromdate='${frm}', @Todate='${to}', @DeptId='${assertInt(deptId, 'deptId')}', ` +
    `@wardid='${assertInt(wardId, 'wardId')}', @ReportType='${reportType === '2' ? '2' : '1'}', @PatientType='${pt}'`;
  const rows = await runQuery(sql);
  const totals = reportType === '2'
    ? null
    : rows.reduce((acc, r) => {
        for (const k of ['OPENING', 'ADM-CHILD', 'ADM-MALE', 'ADM-FEMALE', 'ADM-TOTAL', 'DIS-CHILD', 'DIS-MALE', 'DIS-FEMALE', 'DIS-TOTAL', 'ACTIVECURRENTDATE']) {
          acc[k] = (acc[k] || 0) + Number(r[k] || 0);
        }
        return acc;
      }, {});
  return { totals, rows };
}

// 3. IP patient-level Admissions (@status='0') or Discharges (@status='1')
export async function getIpDetails(fromIso, toIso = fromIso, { status = '0', deptId = '0', wardId = '0', onlyOriginal = true } = {}) {
  const frm = assertDate(fromIso);
  const to = assertDate(toIso);
  const sql = `Use kmch_frontoffice EXEC Fo_Rpt_IPPatdetailsprint_QB ` +
    `@frmdate='${frm}', @todate='${to}', @patname='', @regno='', @ipno='', @docid='0', @MatrixFormat='0', ` +
    `@wardid='${assertInt(wardId, 'wardId')}', @Status='${status === '1' ? '1' : '0'}', @PatType='0', ` +
    `@Corporate_type='0', @depid='${assertInt(deptId, 'deptId')}', @BedId='0', @RegDocCity='0', @optoip='0', ` +
    `@ReligionId='0', @RefDocDays='0', @VisitCategory='', @CorporateId='', @unit='0', @grpby='0'`;
  const raw = await runQuery(sql);
  const rows = raw.map((r) => {
    const rawName = String(r['PATIENT NAME'] ?? '');
    const patIdMatch = rawName.match(/patid=(\d+)/i);
    return { ...r, 'PATIENT NAME': stripHtml(rawName), PAT_ID: patIdMatch ? patIdMatch[1] : null };
  });
  return onlyOriginal
    ? rows.filter((r) => String(r['PATIENT TYPE'] ?? '').trim().toUpperCase() !== 'ZPATIENT')
    : rows;
}

// 4. OP / IP Lab order history (deduplicated 1-row-per-order option)
export async function getLabOrders(fromIso, toIso = fromIso, { fromTime = '00:00', toTime = '23:59', regNo = '', ipNo = '', scope = 'all', dedup = true } = {}) {
  const frm = `${assertDate(fromIso)} ${safeSqlText(fromTime)}`;
  const to = `${assertDate(toIso)} ${safeSqlText(toTime)}`;
  const sql = `Use KMCH_Lab EXEC LabTestResultHistoryQB ` +
    `@FromDate='${frm}', @ToDate='${to}', @RegNo='${safeSqlText(regNo)}', @RequestNo='', ` +
    `@IPNO='${safeSqlText(ipNo)}', @BillNo='', @PatName='', @BedNo='', @Dept='', @Doc='0', ` +
    `@Proc='0', @PatCategory='1,2,3', @Status='0', @bDiscaintimation='1', @PatType='0', @Result='1'`;
  let rows = await runQuery(sql);
  if (scope === 'op') rows = rows.filter((r) => String(r['IP/OP/OT'] ?? '').trim().toUpperCase() === 'OP');
  if (scope === 'ip') rows = rows.filter((r) => String(r['IP/OP/OT'] ?? '').trim().toUpperCase().startsWith('IP'));

  if (!dedup) return rows;
  const seen = new Set();
  const out = [];
  for (const r of rows) {
    const pName = String(r['PATIENT NAME'] ?? '').trim().replace(/,+$/, '').trim();
    const doc = String(r['ORDERING DOCTOR'] ?? '').trim();
    const link = extractOrderLink(r['REQ NO'] || r['PROCEDURE']);
    const key = `${pName}|${doc}|${link.orderId}`;
    if (link.orderId && seen.has(key)) continue;
    if (link.orderId) seen.add(key);
    out.push({
      P_NAME: pName,
      DOC: doc,
      ORDER_ID: link.orderId,
      IS_CULTURE: link.isCulture,
      REPORT_URL: link.url,
      LAB_REPORT_LINK: link.orderId ? `[View Report (${link.orderId})](${link.url})` : 'N/A',
      REG_NO: r['REG No'],
      VISIT_SCOPE: r['IP/OP/OT'],
      STATUS: r['STATUS'],
      REQUEST_DATE: r['REQUEST DATE'],
      DEPARTMENT: r['ORDERING DEPARTMENT'],
    });
  }
  return out;
}

// 5. Authenticated Lab Result parser (#OrdID HTML table)
export async function createHisSession() {
  const jar = new CookieJar();
  const client = wrapper(axios.create({ jar, withCredentials: true, timeout: TIMEOUT_MS }));
  const { data } = await client.post(
    LOGIN_URL,
    { UsrName: process.env.EMR_USERNAME, UsrPwd: process.env.EMR_PASSWORD, LogOpt: process.env.EMR_LOG_OPT || '2' },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' } },
  );
  let val = data?.d;
  if (typeof val === 'string') { try { val = JSON.parse(val); } catch {} }
  if (!val || ['0', '-1', 0, -1, ''].includes(val)) throw new Error('BB15SE login failed');
  return client;
}

export async function fetchParsedLabResult(orderId, { culture = false } = {}) {
  const oid = assertInt(orderId, 'orderId');
  const client = await createHisSession();
  const page = culture ? 'LabCultureResultHis.aspx' : 'LabResultHis.aspx';
  const { data: html } = await client.get(`${BASE_URL}/Lab/${page}?action=Search&Orderid=${oid}`);
  const $ = cheerio.load(html);
  const results = [];
  let section = '';
  $('#OrdID tr').each((_, tr) => {
    const $tr = $(tr);
    if (($tr.attr('class') || '').includes('trtest')) return;
    const tds = $tr.find('td');
    const clean = (el) => el.text().replace(/\s+/g, ' ').trim();
    if (tds.length < 3) {
      if (tds.length >= 1 && clean(tds.eq(0))) section = clean(tds.eq(0));
      return;
    }
    results.push({ section, test: clean(tds.eq(0)), value: clean(tds.eq(1)), range: clean(tds.eq(2)) });
  });
  return { orderId: oid, culture, results };
}

// 6. IP Discharge Summary directly via SQL (HTML sanitized on frontend!)
export async function getDischargeSummaryByIpNo(ipNo) {
  const clean = String(ipNo ?? '').replace(/\s+/g, '').toUpperCase();
  if (!ID_RE.test(clean)) throw new Error('Invalid IP number');
  const sql = `Use kmch_frontoffice;
    SELECT ip.iIP_id, ip.iIP_Reg_No AS ip_no, mp.iReg_No AS reg_no, mp.cPat_Name AS patient_name,
      CONVERT(varchar(19), ip.dIP_dt, 120) AS admission_dt,
      CONVERT(varchar(19), s.dDisChrg_dt, 120) AS discharge_dt,
      s.bSign AS is_signed, s.cFinal_Diag AS final_diagnosis, s.cMajor_Proce AS major_procedure,
      s.cMeds AS medications, s.cSummary AS summary_html
    FROM Mast_Dis_Summary s
    INNER JOIN Mast_IP_Admission ip ON ip.iIP_id = s.iIP_id
    INNER JOIN Mast_Patient mp ON mp.iPat_id = ip.iPat_id
    WHERE s.bActive = 1 AND ip.iIP_Reg_No = '${clean}'`;
  const rows = await runQuery(sql);
  if (!rows.length) return null;
  const row = rows[0];
  return {
    ...row,
    previewUrl: `${BASE_URL}/ward/pSummary.aspx?Action=Print&preview=yes&opt=0&Sign=0&ipid=${row.iIP_id}&Companyid=undefined`,
  };
}
```

### 11.2 Python 3 Quick Client

```python
import json, re, urllib.request

BASE_URL = "https://emr.mapims.edu.in/BB15SE"
QB_URL = f"{BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1"

def his_query(sql: str, timeout: int = 60):
    body = json.dumps({"strQuery": sql, "strCon": "BB_CONSTR"}).encode("utf-8")
    req = urllib.request.Request(QB_URL, data=body, headers={"Content-Type": "application/json; charset=UTF-8"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        outer = json.loads(resp.read().decode("utf-8"))
        d = outer.get("d", "[]")
        return json.loads(d) if isinstance(d, str) else d

def extract_lab_url(html_cell: str) -> str:
    m = re.search(r"Orderid=(\d+)", html_cell or "", re.I)
    if not m:
        return ""
    page = "LabCultureResultHis.aspx" if "LabCultureResultHis" in html_cell else "LabResultHis.aspx"
    return f"{BASE_URL}/Lab/{page}?action=Search&Orderid={m.group(1)}"

# Example: Today's date from SQL Server + Original IP Census
today_mdy = his_query("SELECT CONVERT(varchar(10), GETDATE(), 101) AS d")[0]["d"]
ip_orig = his_query(
    f"Use kmch_frontoffice EXEC CensusRpt_KMCTC_new "
    f"@Fromdate='{today_mdy} 00:00', @Todate='{today_mdy} 23:59', "
    f"@DeptId='0', @wardid='0', @ReportType='1', @PatientType='1,2,3,4,6,10,52'"
)
print("Original IP Active:", sum(r["ACTIVECURRENTDATE"] for r in ip_orig))
```

### 11.3 cURL Smoke Tests

```bash
# 1. Verify connectivity & SQL Server IST date
curl -sS -X POST "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"strCon":"BB_CONSTR","strQuery":"SELECT CONVERT(varchar(19), GETDATE(), 120) AS server_dt"}'

# 2. Fast IP lookup (no SQL)
curl -sS -X POST "https://emr.mapims.edu.in/BB15SE/ward/WebService/IPSearchWard.asmx/fnPatDtl" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"IPregno":"<IP_NO>"}'

# 3. BB15SE HIS login & save session cookie
curl -sS -c his_cookies.txt -X POST "https://emr.mapims.edu.in/BB15SE/wsLogin.asmx/chkLoginNew" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"UsrName":"<HIS_USERNAME>","UsrPwd":"<HIS_PASSWORD>","LogOpt":2}'

# 4. Fetch lab result HTML using saved session cookie
curl -sS -b his_cookies.txt \
  "https://emr.mapims.edu.in/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>"
```

---

## 12. Environment Variables & Website API Design

### `.env.example` for Your New Website Backend

```env
EMR_BASE_URL=https://emr.mapims.edu.in/BB15SE
EMR_LOGIN_URL=https://emr.mapims.edu.in/BB15SE/wsLogin.asmx/chkLoginNew
EMR_QUERY_BUILDER_URL=https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1
EMR_RET_DATATABLE_URL=https://emr.mapims.edu.in/BB15SE/Lab/wsLabServices.asmx/RETDatatable
EMR_LAB_URL_TEMPLATE=https://emr.mapims.edu.in/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=
EMR_USERNAME=replace-me
EMR_PASSWORD=replace-me
EMR_LOG_OPT=2
HIS_TIMEOUT_MS=60000
```

### Recommended REST API Endpoints to Expose to Your Frontend

| Your Website Endpoint | Calls Underneath | Auth |
| :--- | :--- | :--- |
| `GET /api/op/summary?from=YYYY-MM-DD&to=YYYY-MM-DD` | `OPStatisticsView` aggregate SQL | Role-checked |
| `GET /api/op/patients?from=&to=&deptId=&visitType=&includeZpat=false` | `Fo_Rpt_OPPatdetailsprint_QB` | Role-checked |
| `GET /api/ip/census?from=&to=&reportType=1&patientType=original` | `CensusRpt_KMCTC_new` | Role-checked |
| `GET /api/ip/admissions?from=&to=&deptId=&onlyOriginal=true` | `Fo_Rpt_IPPatdetailsprint_QB @Status='0'` | Role-checked |
| `GET /api/ip/discharges?from=&to=&deptId=&onlyOriginal=true` | `Fo_Rpt_IPPatdetailsprint_QB @Status='1'` | Role-checked |
| `GET /api/ip/active?date=YYYY-MM-DD&onlyOriginal=true` | `MIS_Occ_Census_FO` + admissions − discharges | Role-checked |
| `GET /api/lab/orders?from=&to=&scope=op\|ip\|all&regNo=&ipNo=` | `LabTestResultHistoryQB` (deduped + URLs) | Role-checked |
| `GET /api/lab/result/:orderId?culture=false` | `chkLoginNew` + `LabResultHis.aspx` (`#OrdID`) | Role-checked |
| `GET /api/ip/discharge-summary/:ipNo` | `Mast_Dis_Summary` / `Ward_GetSummaryinfo` | Role-checked |
| `GET /api/masters/departments\|wards\|doctors\|patient-types` | `Mast_Dept` / `Mast_Ward` / `Mast_Doctor` / `mast_concessionsource` | Authenticated |

---

## 13. Security, Read-Only Guardrails & Production Checklist

- **Never expose `wsQueryBuilder.asmx` to browsers.** Always expose narrow parameterized REST endpoints from your backend.
- **Read-only SQL guard:** Reject any query containing `INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`, `CREATE`, `MERGE`, `GRANT`, `REVOKE`, `XP_CMDSHELL`, or write ASMX methods.
- **Input validation:** Strictly validate dates (`YYYY-MM-DD`), integer IDs (`/^\d+$/`), and escape/strip quotes & semicolons before composing T-SQL strings.
- **Sanitize HIS HTML:** Both `Mast_Dis_Summary.cSummary` and `PATIENT NAME` cells contain raw HTML. Strip tags for plain text, sanitize HTML (DOMPurify) or use `<iframe sandbox="">` for discharge summaries.
- **PHI & Sensitive Fields:** Mask or role-gate `ABHA ID`, `MOBILE`, `WhatsApp No`, `EMAIL`, `ADDRESS`, `RELIGION`, `MLC`, and `MLC RECORD NUMBER`. Never send PHI to public web searches or commit patient JSON/CSV exports to Git.
- **Session & Timeouts:** Cache `ASP.NET_SessionId` safely server-side (re-login on redirect to login page / 401), and set HTTP timeouts (30–60 s) so slow hospital-wide queries never hang your API server.
- **Rate / Date-Range Limits:** Cap hospital-wide lab or OP queries to short windows (e.g. 1–7 days) to avoid overloading SQL Server.

---

## 14. Live Verification Snapshot & Troubleshooting

### Verified Point-in-Time Reference (2026-12-26 IST, Counts Only — Zero PHI)

Use these shapes/relationships to verify your integration returns mathematically consistent data:

- **11:19 IST:**
  - OP (`Fo_Rpt_OPPatdetailsprint_QB`): `548` Original (`462` General + `86` Corporate; `243` New + `305` Review) + `792` `ZPATIENT` = **`1,340`** total (`1,306` unique `REG NO`).
  - IP Census (`CensusRpt_KMCTC_new`, `@ReportType='1'`):
    - Original (`1,2,3,4,6,10,52`): `187` Opening + `15` Adm − `0` Dis = **`202`** Active.
    - All (`''`): `647` Opening + `64` Adm − `41` Dis = **`670`** Active.
- **12:52 IST:**
  - IP Census (All): `647` Opening + `115` Adm − `69` Dis = **`693`** Active.
  - `Fo_Rpt_IPPatdetailsprint_QB @Status='0'`: **`115`** rows (`23` Original + `92` `ZPATIENT`) — matches `ADM-TOTAL`.
  - `Fo_Rpt_IPPatdetailsprint_QB @Status='1'`: **`69`** rows (`0` Original + `69` `ZPATIENT`) — matches `DIS-TOTAL`.
  - `MIS_Occ_Census_FO` (`2026-12-25`): **`647`** rows — matches `OPENING`.
  - `LabTestResultHistoryQB` (`00:00–12:00`): **`5,845`** raw test rows (`3,069` OP, `2,776` IP).

### Common Issues & Fixes

| Symptom | Likely Cause | Fix |
| :--- | :--- | :--- |
| `d` is a string, not an array | Double-encoded ASP.NET JSON | Parse `JSON.parse(res.data.d)` |
| `HTTP 500` on `LabTestResultHistoryQB` | Wide date range or unsupported `@Dept` filter | Narrow `@FromDate..@ToDate` (e.g. 4–12 hrs) and leave `@Dept=''` |
| `REQ NO` is `null` in lab history | Order is still `SPECIMEN YET TO BE COLLECTED` | Show status instead of link; only build URL when `Orderid=(\d+)` matches |
| Duplicate rows per patient in lab table | One row per analyte/parameter | Deduplicate by `(P_NAME, DOC, Orderid)` for order summaries |
| `LabResultHis.aspx` redirects or lacks `#OrdID` | Missing/expired `ASP.NET_SessionId` | Re-run `wsLogin.asmx/chkLoginNew` and resend cookie |
| `pSummary.aspx` looks blank via `GET` | Clinical text loads via client-side JS | Use `Mast_Dis_Summary` / `Ward_GetSummaryinfo` via SQL, or render `pSummary.aspx` in Headless Chromium |
| `PATIENT NAME` shows `<div...><a...>` in IP report | Raw HTML cell from HIS | Strip HTML tags before display; regex-extract `patid=(\d+)` if needed |
| IP `@Status='0'` count < Active Census | `@Status='0'` returns admissions in range, not opening + admissions | Use `CensusRpt_KMCTC_new` for counts, and `MIS_Occ_Census_FO` + admissions − discharges for full active list |
| Mixed-content / CORS error in browser | Browser calling HIS directly | Proxy all requests through your own backend server |

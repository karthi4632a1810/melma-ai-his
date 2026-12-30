# MAPIMS / BB15SE HIS — Complete Ward, Lab, OT, Radiology & Diet Integration Guide

> **Purpose:** Self-contained technical specification for building another website or backend service that fetches **live operational & clinical-support data** from the MAPIMS / BackBone HIS (`BB15SE`) across 5 modules:
> 1. **Ward & Bed Management** (`kmch_frontoffice`: wards, beds, bed types, occupancy, vacancy, allocations, transfers, cleaning logs)
> 2. **Laboratory** (`KMCH_Lab`: test catalog, live orders, OP/IP split, analyte results, microbiology cultures & antibiotic sensitivity, report URLs, digital signing, outside labs, Lab PDF generation)
> 3. **Operation Theatre (OT)** (`KMCH_OT`: theatres, bookings, cancellations, performed surgeries, surgeons, anaesthetists, anaesthesia types, Cath Lab schema)
> 4. **Radiology & PACS** (`kmch_frontoffice` live orders + `KMCH_Radiology` masters/PACS sync: DX/X-Ray, US, CT, MR, Functional Tests, radiologists, contrast, film usage)
> 5. **Dietary** (`kmch_frontoffice` live diet orders + `KMCH_Dietary` masters: diet groups, meal sessions, fixed menus, starvation/NPO, counselling, auto-post logs)
>
> **Important:**
> - Contains **zero real patient records and zero credentials**. All examples use synthetic placeholders (`<UHID>`, `<IP_NO>`, `<ORDER_ID>`, `<WARD_ID>`, `<BOOKING_ID>`, `<HIS_USERNAME>`, `<HIS_PASSWORD>`).
> - Always call BB15SE HIS from a **server-side backend** (never directly from browser JavaScript).
> - **Never use the `KMCH_EMR` module.** Note: tables named `EMR_Diet*` and `EMR_Rad_Order*` documented below reside inside **`kmch_frontoffice`**, NOT `KMCH_EMR`.

---

## Table of Contents

1. [Connection, Base URLs & Cross-Module Join Map](#1-connection-base-urls--cross-module-join-map)
2. [Module 1 — Ward & Bed Management (`kmch_frontoffice`)](#2-module-1--ward--bed-management-kmch_frontoffice)
3. [Module 2 — Laboratory (`KMCH_Lab`)](#3-module-2--laboratory-kmch_lab)
4. [Module 3 — Operation Theatre (`KMCH_OT`)](#4-module-3--operation-theatre-kmch_ot)
5. [Module 4 — Radiology & PACS (`kmch_frontoffice` + `KMCH_Radiology`)](#5-module-4--radiology--pacs-kmch_frontoffice--kmch_radiology)
6. [Module 5 — Dietary (`kmch_frontoffice` + `KMCH_Dietary`)](#6-module-5--dietary-kmch_frontoffice--kmch_dietary)
7. [Ready-to-Use Backend Code (Node.js, Python, cURL)](#7-ready-to-use-backend-code-nodejs-python-curl)
8. [Recommended Website REST API & `.env.example`](#8-recommended-website-rest-api--envexample)
9. [Security, Privacy & Read-Only Guardrails](#9-security-privacy--read-only-guardrails)
10. [Live Verification Snapshot (2026-12-28) & Troubleshooting](#10-live-verification-snapshot-2026-12-28--troubleshooting)

---

## 1. Connection, Base URLs & Cross-Module Join Map

| Service | Endpoint (append to Base URL) | Method | Auth |
| :--- | :--- | :---: | :---: |
| **Base URL (HTTPS Preferred)** | `https://emr.mapims.edu.in/BB15SE` | — | — |
| **Base URL (Internal LAN)** | `http://192.168.103.37/BB15SE` | — | — |
| **Primary SQL / SP Read API** | `/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | `POST` | None |
| **Lab Package Hierarchy API** | `/Lab/wsLabServices.asmx/RETDatatable` | `POST` | None |
| **Ward Fast IP Lookup** | `/ward/WebService/IPSearchWard.asmx/fnPatDtl` | `POST` | None |
| **Ward IP Search / IPID Resolver** | `/ward/WebService/IPSearchWard.asmx/GetPatdetail` | `POST` | None |
| **Session Login (Cookie)** | `/wsLogin.asmx/chkLoginNew` | `POST` | Credentials |
| **Routine Lab Result HTML** | `/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>` | `GET` | `ASP.NET_SessionId` |
| **Culture & Sensitivity HTML** | `/Lab/LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>` | `GET` | `ASP.NET_SessionId` |

- **ASMX JSON Header:** `Content-Type: application/json; charset=UTF-8`
- **QueryBuilder Payload:** `{ "strCon": "BB_CONSTR", "strQuery": "Use <DB>; <SELECT or EXEC>" }`
- **Double-Encoded Response:** `{ "d": "[{...}]" }` — always parse `JSON.parse(res.d)` / `json.loads(res["d"])`.
- **Blocked Write / DML Endpoints (NEVER USE):** `fnsave`, `fnUpdate`, `fnDelete`, `insert`, `Uploadfile`, `Attachfile`, `fnDel`, `fnDeletePressore`, `Delete_LogUser`, plus any `INSERT`/`UPDATE`/`DELETE`/`DROP`/`ALTER`/`TRUNCATE`/`CREATE`/`MERGE` SQL.
- **ZPATIENT Rule:** `ZPATIENT` is always concession ID **`62`** (`kmch_billing..mast_concessionsource.iconcession_source_id = 62`). Exclude `62` (`<> 62`) for real/original hospital counts.
- **Date Formats:** Stored procedures require **`MM/DD/YYYY`** (or **`MM/DD/YYYY HH:mm`**). Server clock is **IST (`+05:30`)**.

```mermaid
flowchart LR
  MP["kmch_frontoffice.Mast_Patient<br/>iPat_id | iReg_No (UHID)"]
  MIP["Mast_IP_Admission<br/>iIP_id | iIP_Reg_No (IP NO)"]
  WARD["Ward / Beds (kmch_frontoffice)<br/>Mast_Ward -> Mast_BedMaster<br/>Mast_Pat_Bed_Allocation / Bed_Transfer_Log"]
  LAB["Lab (KMCH_Lab)<br/>LabTestResultHistoryQB -> Orderid<br/>Task_List_Dtl -> Proc_Result / Culture_Isolate"]
  OT["OT (KMCH_OT)<br/>Pat_OT_Booking -> Pat_OT_Job<br/>Mast_Theater / Mast_Surgery / Mast_Anaes"]
  RAD["Radiology<br/>kmch_frontoffice.EMR_Rad_Orders / Dtl<br/>KMCH_Radiology.Mast_Proc / Proc_Group / PACS_Log"]
  DIET["Dietary<br/>kmch_frontoffice.EMR_Diet / Dtl<br/>KMCH_Dietary.Mast_DietSession / Proc_Group"]

  MP --> MIP
  MIP --> WARD
  MP --> LAB
  MIP --> LAB
  MIP --> OT
  MP --> RAD
  MIP --> RAD
  MIP --> DIET
```

### Live Database Inventory (Verified 2026-12-28)

| Module | Database | Tables | Views | Stored Procedures |
| :--- | :--- | :---: | :---: | :---: |
| Ward & Beds | `kmch_frontoffice` | Shared | Shared | `CensusRpt_KMCTC_new`, `Ward_*` |
| Lab | `KMCH_Lab` | `154` | `5` | `1,122` |
| OT | `KMCH_OT` | `102` | `5` | `322` |
| Radiology | `KMCH_Radiology` | `49` | `1` | `234` |
| Diet | `KMCH_Dietary` | `40` | `3` | `196` |

---

## 2. Module 1 — Ward & Bed Management (`kmch_frontoffice`)

### 2.1 Core Tables & Verified Columns

| Table | Rows | Key Columns |
| :--- | :---: | :--- |
| **`Mast_Ward`** | `50` (`44` active) | `iWard_id`, `cWard_Desc`, `cWard_Short_Name`, `cLocation`, `iDept_id`, `iWard_Grp_id`, `bWard_Sort_Order`, `iCovid_ward`, `bActive` |
| **`Mast_BedMaster`** | `1,305` (`1,196` active) | `iBed_id`, `cBed_No`, `cBedMast_Desc`, `iBed_Type_id`, `iWard_id`, `bOccStatus` (**`1` = Vacant, `2` = Occupied**), `bBedStatus`, `iTempBed`, `bCradle`, `bActive` |
| **`Mast_BedType`** | `39` (`3` active) | `iBed_Type_id`, `cBed_Desc`, `cSht_Bed_Desc`, `mRoomCharge`, `mNursingCharge`, `mServiceCharge`, `mDietary`, `iSecurity_Deposit`, `bEmergency`, `bDaycare`, `bActive` |
| **`Mast_Pat_Bed_Allocation`** | `192,839` | `iPat_Bed_Alloc_id`, `iIP_id`, `iAlloc_Bed_id`, `iReq_Bed_Type_id`, `dAllocApp_dt`, `dAlloc_dt`, `dDepartApp_dt`, `dDepart_dt`, `bPat_Bed`, `bStatus`, `ibillable_bed_id`, `bActive` |
| **`Bed_Transfer_Log`** | `61,354` | `iBed_Transfer_Log_Id`, `iIP_Id`, `iBed_Id_From`, `iBed_Id_To`, `dCreate_dt`, `iUser_Id`, `bActive` |
| **`Bed_Clean_Log`** | `13,410` | `iBedClean_Log_Id`, `iBed_Id`, `iIP_Id`, `cRemarks`, `iUser_Id`, `dCreate_dt` |
| **`MIS_Bed_Daily_Status`** | `1,133,376` | `iBed_ID`, `cBed_No`, `iBed_Type_Id`, `iWard_Id`, `bOccStatus`, `bBedStatus`, `dCreated_dt` *(daily snapshot; latest `2026-12-27`)* |
| **`MIS_Occ_Census_FO`** | `583,893` | `iIPId`, `cIPNo`, `dCDate`, `iWard_id`, `iBed_Type_id`, `iAlloc_Bed_ID`, `iDoc_ID`, `iCount`, `bOccstatus` |

Active **Bed Types** (verified live 2026-12-28): `1` General Ward (`GENERAL`), `21` ICU Ward (`ICU`), `33` Special Ward (`SPECIAL`).

### 2.2 Ready-to-Use Ward SQL Queries

```sql
-- 1. Live Ward-wise Bed Strength, Occupied & Vacant Counts
Use kmch_frontoffice;
SELECT
  mw.iWard_id,
  mw.cWard_Desc AS ward_name,
  mw.cWard_Short_Name AS short_name,
  md.cDept_Name AS department,
  COUNT(mb.iBed_id) AS total_beds,
  SUM(CASE WHEN mb.bOccStatus = 2 THEN 1 ELSE 0 END) AS occupied_beds,
  SUM(CASE WHEN mb.bOccStatus = 1 THEN 1 ELSE 0 END) AS vacant_beds,
  CAST(ROUND(100.0 * SUM(CASE WHEN mb.bOccStatus = 2 THEN 1 ELSE 0 END) / NULLIF(COUNT(mb.iBed_id), 0), 1) AS decimal(5,1)) AS occ_pct
FROM Mast_Ward mw
INNER JOIN Mast_BedMaster mb ON mb.iWard_id = mw.iWard_id AND mb.bActive = 1 AND ISNULL(mb.iTempBed, 0) = 0
LEFT JOIN Mast_Dept md ON md.iDept_id = mw.iDept_id
WHERE mw.bActive = 1
GROUP BY mw.iWard_id, mw.cWard_Desc, mw.cWard_Short_Name, md.cDept_Name
ORDER BY occupied_beds DESC;

-- 2. Ward Occupancy Census Report (Authoritative SP — @ReportType = '2')
Use kmch_frontoffice;
EXEC CensusRpt_KMCTC_new
  @Fromdate = '12/28/2026 00:00',
  @Todate = '12/28/2026 23:59',
  @DeptId = '0',
  @wardid = '0',
  @ReportType = '2',
  @PatientType = ''; -- or '1,2,3,4,6,10,52' for original patients only
-- Returns: Date, Ward, PREV REM, ADM-CHILD/MALE/FEMALE/TOTAL, DIS-CHILD/MALE/FEMALE/TOTAL, TRANS IN, TRANS OUT, TOT OCC, BED AVAL, NO OF VACC, OCC RATE %

-- 3. Bed Transfers Today (with From/To Ward & Bed)
Use kmch_frontoffice;
SELECT
  btl.iBed_Transfer_Log_Id,
  CONVERT(varchar(19), btl.dCreate_dt, 120) AS transfer_dt,
  mip.iIP_Reg_No AS ip_no,
  mp.iReg_No AS reg_no,
  mp.cPat_Name AS patient_name,
  wf.cWard_Desc AS from_ward, bf.cBed_No AS from_bed,
  wt.cWard_Desc AS to_ward, bt.cBed_No AS to_bed
FROM Bed_Transfer_Log btl
INNER JOIN Mast_IP_Admission mip ON mip.iIP_id = btl.iIP_Id
LEFT JOIN Mast_Patient mp ON mp.iPat_id = mip.iPat_id
LEFT JOIN Mast_BedMaster bf ON bf.iBed_id = btl.iBed_Id_From
LEFT JOIN Mast_Ward wf ON wf.iWard_id = bf.iWard_id
LEFT JOIN Mast_BedMaster bt ON bt.iBed_id = btl.iBed_Id_To
LEFT JOIN Mast_Ward wt ON wt.iWard_id = bt.iWard_id
WHERE btl.bActive = 1
  AND ISNULL(mip.iIP_Pat_Type_Id, 0) <> 62
  AND CONVERT(date, btl.dCreate_dt) = CONVERT(date, '2026-12-28')
ORDER BY btl.dCreate_dt DESC;
```

### 2.3 Ward Stored Procedure Signatures & Fast Lookup API

| Procedure / API | Verified Parameters |
| :--- | :--- |
| `Ward_BedOccVac_Rpt` | `@frmDate(varchar), @todate(varchar), @Wardid(int), @Compid(int), @Flag(varchar)` |
| `Ward_BedstatusMIS_Rpt` | `@wardid(int), @Opt(int)` |
| `WARD_BEDTRANSFER_RPT` | `@Fromdate(datetime), @Todate(datetime), @Status(int), @ipno(varchar)` |
| `Ward_BedcleanTAT_Rpt` | `@Fromdate(date), @Todate(date), @Wardid(int), @Bedid(int), @Bedtype(int)` |
| `ward_Bedcensus` | `@Wardid(int), @Userid(int)` |
| `IPSearchWard.asmx/fnPatDtl` | POST `{ "IPregno": "<IP_NO>" }` (no login, returns `iPat_id`, `iReg_No`, `iIp_Reg_No`, `iIp_id`, `PatName`, `DOA`, `BedNoWard`, `DischargeDate`) |
| `IPSearchWard.asmx/GetPatdetail` | POST `{ "Opt": 1, "IPno": "<IP_NO>", ... }` (no login, resolves `IPID`) |

---

## 3. Module 2 — Laboratory (`KMCH_Lab`)

### 3.1 Core Tables & Active Lab Groups

| Table | Rows | Key Columns |
| :--- | :---: | :--- |
| **`Mast_Proc`** | `1,067` (`1,046` active) | `iProc_id`, `cProc_Name`, `iParent_id`, `iProc_Group_id`, `iEquip_Grp_id`, `iPrice`, `iHeader_id`, `iService_Code`, `iDuration`, `iSTAT_Duration`, `bActive` |
| **`Mast_SubProc`** | — | `iSub_Proc_id`, `iProc_id`, `iReports_To`, `iSort_Order`, `bActive` |
| **`Proc_Group`** | `11` active non-path | `1` BLOOD BANK, `3` BIOCHEMISTRY, `4` CLINICALPATHOLOGY, `5` HAEMATOLOGY, `6` MICROBIOLOGY, `7` HISTOPATHOLOGY, `12` CYTOLOGY, `14` SEROLOGY, `15` MOLECULAR BIOLOGY, `16` MOLECULAR PATHOLOGY, `1003` Parasitology |
| **`Mast_Specimen`** | `56` active | specimen master types |
| **`Task_List`** | `641,938` | `iTask_list_id`, `iEMR_Order_Dtl_id`, `iProc_id` |
| **`Task_List_Dtl`** | `6,929,435` | `iTask_list_Dtl_id`, `iEMR_Order_Dtl_id`, `iProc_id`, `iEquip_id`, `bProc_Status` (**`0`=Pending, `1`=Received/In Process, `2`=Entered, `3`=Approved**), `bApproved`, `bDept_Receive`, `dDept_Receive_Dt`, `dApprove_time`, `bLabDigitalSign`, `bOutSideLabSent`, `dCreate_dt` |
| **`Task_List_Specimen`** | `6,929,293` | `iTask_Specimen_id`, `iTask_list_Dtl_id`, `dSpecimen_dt`, `iSpecimen_type_id`, `iQty`, `iSpecimen_User_id` |
| **`Proc_Result`** | `6,742,618` | `iProc_Result_id`, `iTask_List_Dtl_id`, `iResult_val`, `cResult_Descriptive`, `cUOM`, `iProc_Low_Val`, `iProc_High_Val`, `cPath_Impression`, `bResult_amendment`, `bReportStatus`, `dCreate_dt`, `bActive` |
| **`Digital_Sign_dtl`** | `8,169,079` | signed lab reports log (`4,637` signed today) |
| **`Culture_Isolate`** | `26,872` (`1,244` / 30d) | `iCulture_Isolate_id`, `iTask_list_Dtl_id`, `iSpecimen_id`, `cInvestigation`, `cDirect_Observation`, `cMicroscopy`, `iIsolate1..3`, `cGrowth1..3`, `cColonyCount1..3`, `cComments`, `dCreate_dt` |
| **`Culture_Result_Antibiotic`** | `92,758` | `iCulture_Isolate_id`, `iCul_Master_id`, `cAntibiotic_Isolate1..3`, `iZone_Isolate1..3`, `cMIC1..3`, `cZone_val1..3`, `cUOM1..3` |
| **`Specimen_Revert`** | `15,945` | rejected/reverted specimens |
| **`Outside_Lab_sent`** | `2,226` | send-out tests (latest `2026-12-19`) |

### 3.2 Live Lab Orders, URLs & Custom 3-Column Projection

```sql
Use KMCH_Lab;
EXEC LabTestResultHistoryQB
  @FromDate = '12/28/2026 00:00',
  @ToDate = '12/28/2026 12:00',
  @RegNo = '',          -- pass UHID for single OP or IP patient
  @RequestNo = '',
  @IPNO = '',           -- pass IP NO for single IP episode
  @BillNo = '',
  @PatName = '',
  @BedNo = '',
  @Dept = '',
  @Doc = '0',
  @Proc = '0',
  @PatCategory = '1,2,3',
  @Status = '0',
  @bDiscaintimation = '1',
  @PatType = '0',
  @Result = '1';
```

- **25 columns returned:** `REG No`, `IP/OP/OT` (`'OP'` vs `'IP <IP_NO>'`), `REQ NO` (HTML link with `Orderid=<ID>`, `null` if specimen not yet collected), `REQUEST DATE`, `DEPT RECEIVE DATE`, `WAITING TAT`, `PATIENT NAME`, `AGE / GENDER`, `PATIENT TYPE`, `SOURCE NAME`, `PROCEDURE`, `RESULT`, `STATUS`, `ORDERING DOCTOR`, `ORDERING DEPARTMENT`, `WARD`, `BED NO`, `BILL NO`, `BILL DATE`, `COMPLETED DATE`, `COMP BY`, `RUN BY`, `MOBILE`, `REVERT REASON`, `REVERT USER`.
- **Report Link Templates (extract `Orderid=(\d+)` from `REQ NO`):**
  - Routine: `https://emr.mapims.edu.in/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>` *(LAN: `http://192.168.103.37/BB15SE/Lab/LabResultHis.aspx?action=Search&Orderid=<ORDER_ID>`)*
  - Culture: `https://emr.mapims.edu.in/BB15SE/Lab/LabCultureResultHis.aspx?action=Search&Orderid=<ORDER_ID>`
- **Deduplication rule:** Deduplicate by `(P_NAME, DOC, Orderid)` for 1-row-per-order summaries (`| P_NAME | DOC | LAB_REPORT_LINK |`).
- **Parsed Results & PDF Generation:** Login via `wsLogin.asmx/chkLoginNew`, `GET LabResultHis.aspx`, parse `#OrdID` table (`td[0]`=test, `td[1]`=value, `td[2]`=range, ignore `tr.trtest`), group packages via `wsLabServices.asmx/RETDatatable`, apply H/L flags, and print via headless Chromium. *(Full `getStatusColor` + `renderHtmlToPdf` code is in [OP_IP_FULL_DATA_GUIDE.md](OP_IP_FULL_DATA_GUIDE.md#84-step-4--generate-a-formatted-lab-report-pdf-diagnostics-summary).)*

### 3.3 Daily Lab Workload & TAT SQL + Stored Procedures

```sql
-- Daily Lab task status breakdown (fast, indexed on dCreate_dt)
Use KMCH_Lab;
SELECT
  pg.cGroup_Name AS lab_section,
  COUNT(*) AS total_tests,
  SUM(CASE WHEN t.bProc_Status = 0 THEN 1 ELSE 0 END) AS pending,
  SUM(CASE WHEN t.bProc_Status = 1 THEN 1 ELSE 0 END) AS in_process,
  SUM(CASE WHEN t.bProc_Status = 2 THEN 1 ELSE 0 END) AS result_entered,
  SUM(CASE WHEN t.bProc_Status = 3 AND t.bApproved = 1 THEN 1 ELSE 0 END) AS approved
FROM Task_List_Dtl t
INNER JOIN Mast_Proc mp ON mp.iProc_id = t.iProc_id
LEFT JOIN Proc_Group pg ON pg.iProc_Group_id = mp.iProc_Group_id
WHERE CONVERT(date, t.dCreate_dt) = CONVERT(date, '2026-12-28')
GROUP BY pg.cGroup_Name
ORDER BY total_tests DESC;
```

| Stored Procedure | Verified Parameters |
| :--- | :--- |
| `LabTestResultHistoryQB` | `@FromDate(datetime), @ToDate(datetime), @RegNo(varchar), @RequestNo(varchar), @IPNO(varchar), @BillNo(varchar), @PatName(varchar), @Dept(varchar), @Doc(int), @Proc(int), @Result(int), @BedNo(varchar), @Status(int), @PatCategory(varchar), @UserID(int), @bDiscaintimation(int), @PatType(int)` |
| `A00061_LABTESTCOUNT` | `@OPT(int), @FromDt(datetime), @ToDt(datetime), @DateType(int), @DeptID(int), @ProcID(int), @ProcGroupID(int), @LabDeptID(int), @PatType(int)` |
| `A00061_TOTTESTCOUNT` | `@FromDt(datetime), @ToDt(datetime), @DeptID(int), @Opt(int)` |
| `A00061_EquipmentwiseSummary` | `@frmDt(datetime), @toDt(datetime), @DeptID(int), @EquipID(int)` |
| `A00061_CultureIsolateReportHis` | `@OrderDtlID(int)` |

> Also available: `LabTestTAT`, `LabPackageReportQB`, `QBSP_CultureReport`, `QBSP_Infection_Control_Report`, `QBSP_LabRequestSTATTest`, `QBSP_YTDLabTestCount`, `OutSideLabTestStatusReportQB`, `SpecimenRevertReportQB`, `ReAgentStockUsageRptQB`.

---

## 4. Module 3 — Operation Theatre (`KMCH_OT`)

### 4.1 Active Theatres (`Mast_Theater` — 19 Active Verified 2026-12-28)

| ID | Theatre | ID | Theatre | ID | Theatre |
| :---: | :--- | :---: | :--- | :---: | :--- |
| `32` | `OT-I` | `39` | `OPTHALMOLOGY` | `45` | `OT-IX` |
| `33` | `OT-II` | `40` | `OT-VI` | `46` | `CTVS -OT` |
| `34` | `OT-III` | `41` | `EMERGENCY OT I` | `47` | `CASUALTY MINOR OT` |
| `35` | `LABOUR OT -I` | `42` | `OPD MINOR OT` | `48` | `CATH LAB` |
| `36` | `EMERGENCY OT-II` | `43` | `OT-VII` | `49` | `OG OT-I` |
| `37` | `OT-IV` | `44` | `OT-VIII` | `50` | `OG OT-II` |
| `38` | `OT-V` | | | | |

### 4.2 Core OT Tables & Verified Columns

| Table | Rows | Key Columns |
| :--- | :---: | :--- |
| **`Pat_OT_Booking`** | `28,254` | `iPat_OT_Booking_id`, `iPat_id`, `iReg_No`, `iIP_id`, `iIp_Reg_No`, `iOP_id`, `cPat_Name`, `iAge`, `cSex`, `cBed_No`, `iTheater_id`, `dReq_Frm_Dt`, `dReq_To_Dt`, `iPrimary_Surg_id`, `iSurgery_id`, `iAnaes_id`, `cProbable_Time`, `bStatus`, `dCreate_dt`, `bActive` |
| **`OT_Booking_Proc`** / **`OT_Booking_Surgeon`** / **`OT_Booking_AneasDoc`** / **`OT_Booking_Department`** | `28,708` / `28,643` / `24,037` / `192` | procedures, surgeons, anaesthetists, departments per booking |
| **`Pat_OT_Job`** | `21,013` | `iPat_OT_Job_id`, `iPat_OT_Booking_id`, `iActual_Surgery_id`, `iAcutal_iAnaes_id`, `iActual_Theater_id`, `iActual_Surgen_id`, `iAnaesthetist_id`, `dActual_St_dt`, `dActual_End_dt`, `iMaj_Min`, `cBld_Grp`, `cBld_Used`, `cPre_Operative_Note`, `cPost_Operative_Note`, `dAnaesthesia_Start_dt`, `dAnaesthesia_End_dt`, `iTot_Mops`/`iUsed_Mops`/`iRemoved_Mops` |
| **`Pat_OT_Job_Proc`** / **`Pat_OT_Job_Primary_Surgeon`** | `21,343` / `21,338` | actual performed procedures & primary surgeons |
| **`Pat_OT_Book_Cancel`** | `3,344` | `iPat_OT_Booking_id`, `dPat_OT_Can_Req_Dt`, `cReason`, `bCancel_Status`, `iReason_Id` |
| **`Pat_OT_Assessment`** | `346,576` | pre-op / PAC assessments |
| **`Mast_Surgery`** | `1,646` | `iSurgery_id`, `cSurgery_Name`, `iDept_id`, `iHeader_id`, `iSurgery_Amount`, `iAsstSurgeon_Fee`, `iAneasthetist_Fee`, `iOT_Charge`, `iEquipment_Charge`, `bDayCare_Surgery`, `bGynacology_Surgery`, `bActive` |
| **`Mast_Anaes`** | — | `iAnaes_id`, `cAnaes_Type` (`1`=GA, `2`=SA, `3`=LA, `4`=EA, `5`=MAC, `6`=Block, `7`=TIVA, `9`=EPISPINAL, `10`=TIVA-CAUDAL, `11`=EPI-GA, `12`=GA-BLOCK, `13`=PERIBULBAR BLOCK, `15`=Caudal Block), `bActive` |
| **`CathLab_Booking`** / **`CathLab_Job`** | `0` / `0` | schema exists; currently **no rows logged** in this instance |

### 4.3 Ready-to-Use OT SQL Queries & Stored Procedures

```sql
-- 1. OT Bookings Schedule (Date Range)
Use KMCH_OT;
SELECT
  b.iPat_OT_Booking_id AS booking_id,
  CONVERT(varchar(19), b.dReq_Frm_Dt, 120) AS sched_start,
  CONVERT(varchar(19), b.dReq_To_Dt, 120) AS sched_end,
  th.cTheater_Name AS theatre,
  b.iReg_No AS reg_no, b.iIp_Reg_No AS ip_no, b.cPat_Name AS patient_name,
  b.iAge AS age, b.cSex AS sex, b.cBed_No AS bed_no,
  ms.cSurgery_Name AS surgery_name,
  doc.cDocName AS primary_surgeon,
  an.cAnaes_Type AS anaesthesia_type,
  b.bStatus AS status
FROM Pat_OT_Booking b
LEFT JOIN Mast_Theater th ON th.iTheater_id = b.iTheater_id
LEFT JOIN Mast_Surgery ms ON ms.iSurgery_id = b.iSurgery_id
LEFT JOIN Mast_Anaes an ON an.iAnaes_id = b.iAnaes_id
LEFT JOIN kmch_frontoffice.dbo.Mast_Doctor doc ON doc.iDoc_id = b.iPrimary_Surg_id
WHERE b.bActive = 1
  AND CONVERT(date, b.dReq_Frm_Dt) BETWEEN CONVERT(date, '2026-12-28') AND CONVERT(date, '2026-12-28')
ORDER BY th.cTheater_Name, b.dReq_Frm_Dt;

-- 2. Theatre-wise Bookings vs Completed Surgeries (Last 30 Days)
Use KMCH_OT;
SELECT
  th.cTheater_Name AS theatre,
  COUNT(DISTINCT b.iPat_OT_Booking_id) AS bookings_30d,
  COUNT(DISTINCT j.iPat_OT_Job_id) AS performed_30d,
  COUNT(DISTINCT c.iPat_OT_Booking_id) AS cancelled_30d
FROM Mast_Theater th
LEFT JOIN Pat_OT_Booking b ON b.iTheater_id = th.iTheater_id AND b.bActive = 1
  AND CONVERT(date, b.dReq_Frm_Dt) >= DATEADD(day, -30, CONVERT(date, GETDATE()))
LEFT JOIN Pat_OT_Job j ON j.iPat_OT_Booking_id = b.iPat_OT_Booking_id
LEFT JOIN Pat_OT_Book_Cancel c ON c.iPat_OT_Booking_id = b.iPat_OT_Booking_id
WHERE th.bActive = 1
GROUP BY th.cTheater_Name
ORDER BY bookings_30d DESC;
```

| Stored Procedure | Verified Parameters |
| :--- | :--- |
| `OTSurgeryReportQB` | `@frmDate(datetime), @ToDate(datetime), @Deptid(varchar), @SurgeryMode(int), @SurgeryType(int)` |
| `SurgeryPerformedListQB` | `@FromDate(datetime), @ToDate(datetime), @Theater(int), @Anaes(int), @SurgeryType(int), @Proc(int), @Surgeon(int), @Dept(varchar), @Anaesthetist(int), @Unit(int), @CompID(int), @UserId(int), @IPNo(varchar), @PatSource(varchar)` |
| `TheatreBookingListQB` | `@FromDate(datetime), @ToDate(datetime), @RegNo(varchar), @BookingNo(varchar), @Theater(int), @PatSource(varchar), @SurgeryType(varchar), @Opt(int), @Dept(int)` |
| `OTUtilisationReport` | `@FromDate(datetime), @ToDate(datetime), @Theater(int), @Opt(int)` |
| `OTPACReportQB` | `@FromDate(datetime), @ToDate(datetime), @RegNo(varchar), @IPNo(varchar)` |
| `QBSP_OT_Schedule_List` | `@Frmdt(datetime), @todt(datetime), @Surgid(int)` |
| `OTAssessmentEntryReportQB` | `@FromDate(datetime), @ToDate(datetime), @RegNo(varchar), @BookingID(varchar), @pgid(int)` |
| `TablewisePerformanceQB` | `@FromDate(datetime), @ToDate(datetime), @TheatreId(int), @TheatreTableId(int)` |
| `A00037_OTDeptSummary` | `@FromDate(datetime), @ToDate(datetime), @DeptID(int)` |
| `A00037_OTDeptwiseSurgeryTypeRpt` | `@FromDate(datetime), @ToDate(datetime), @DeptID(int)` |

---

## 5. Module 4 — Radiology & PACS (`kmch_frontoffice` + `KMCH_Radiology`)

> [!IMPORTANT]
> **Critical Live Finding (Verified 2026-12-28):**
> - **Live Radiology orders** are written to **`kmch_frontoffice..EMR_Rad_Orders`** and **`EMR_Rad_Order_Dtl`** (`14,307` procedure orders in the last 30 days; `120` orders today). *(These live in `kmch_frontoffice`, NOT `KMCH_EMR`.)*
> - **`KMCH_Radiology..PACS_Denormalize_info_Log`** receives live PACS dispatch rows (`14,089` in last 30 days; `77` today).
> - **`KMCH_Radiology..PACS_Denormalize_info`** and **`PACS_Result_info`** currently have **`0` rows**, and **`KMCH_Radiology..Task_List_Dtl`** is historical only (latest `dApprove_time = 2026-05-18`).

### 5.1 Active Modalities (`KMCH_Radiology..Proc_Group`)

| `iProc_Group_id` | Modality | `bActive` | 30-Day Orders (Verified) |
| :---: | :--- | :---: | :---: |
| `1001` | **`DX`** (Digital X-Ray) | `1` | `8,873` |
| `3` | **`US`** (Ultrasound) | `1` | `3,112` |
| `1` | **`CT`** (CT Scan) | `1` | `1,409` |
| `2` | **`MR`** (MRI) | `1` | `613` |
| `6` | **`FUNCTIONAL TEST`** | `1` | `300` |
| `5` | `CARDIOLOGY` | `1` | `0` *(check `KMCH_Cardiology`)* |
| `1002` | `CR` | `1` | `0` |

Masters: **`KMCH_Radiology..Mast_Proc`** (`377` total / `335` active), **`Mast_Radiologist`** (`9` rows), **`Mast_Contrast`** (`4` rows), **`Mast_Xray_Film`** (`2` rows), **`Mast_Proc_Impression`** (`48` rows).

### 5.2 Live Radiology Order Queries (Counts & Patient-Level Details)

```sql
-- 1. Modality-wise live Radiology counts (OP vs IP)
Use kmch_frontoffice;
SELECT
  pg.cGroup_Name AS modality,
  COUNT(*) AS total_items,
  SUM(CASE WHEN ISNULL(o.iIP_id, 0) > 0 THEN 1 ELSE 0 END) AS ip_items,
  SUM(CASE WHEN ISNULL(o.iIP_id, 0) = 0 THEN 1 ELSE 0 END) AS op_items,
  SUM(CASE WHEN d.bUrgent = 1 THEN 1 ELSE 0 END) AS urgent_items,
  SUM(CASE WHEN d.bApproved = 1 THEN 1 ELSE 0 END) AS approved_items
FROM EMR_Rad_Orders o
INNER JOIN EMR_Rad_Order_Dtl d ON d.iEMR_Rad_Order_id = o.iEMR_Rad_Order_id
LEFT JOIN KMCH_Radiology.dbo.Mast_Proc mp ON mp.iProc_id = d.iProc_id
LEFT JOIN KMCH_Radiology.dbo.Proc_Group pg ON pg.iProc_Group_id = mp.iProc_Group_id
WHERE o.bActive = 1
  AND CONVERT(date, o.dEMR_Rad_Order_Dt) BETWEEN CONVERT(date, '2026-12-28') AND CONVERT(date, '2026-12-28')
GROUP BY pg.cGroup_Name
ORDER BY total_items DESC;

-- 2. Patient-level Radiology Orders + PACS Sync Status
Use kmch_frontoffice;
SELECT TOP 200
  o.iEMR_Rad_Order_id AS order_id,
  o.cEMR_RadNo AS rad_no,
  CONVERT(varchar(19), o.dEMR_Rad_Order_Dt, 120) AS order_dt,
  CASE WHEN ISNULL(o.iIP_id, 0) > 0 THEN 'IP' ELSE 'OP' END AS scope,
  mp.iReg_No AS reg_no, ISNULL(mip.iIP_Reg_No, '') AS ip_no, mp.cPat_Name AS patient_name,
  pg.cGroup_Name AS modality, rp.cProc_Name AS procedure_name,
  o.cDoc_Name AS ordering_doctor, d.bUrgent AS is_urgent,
  d.bFrontOffice_Approval AS fo_approved, d.bApproved AS approved,
  d.cScan_Description AS scan_description,
  pacs.bPACS_Status AS pacs_status, CONVERT(varchar(19), pacs.dSent_dt, 120) AS pacs_sent_dt
FROM EMR_Rad_Orders o
INNER JOIN EMR_Rad_Order_Dtl d ON d.iEMR_Rad_Order_id = o.iEMR_Rad_Order_id
LEFT JOIN Mast_Patient mp ON mp.iPat_id = o.iPat_id
LEFT JOIN Mast_IP_Admission mip ON mip.iIP_id = o.iIP_id
LEFT JOIN KMCH_Radiology.dbo.Mast_Proc rp ON rp.iProc_id = d.iProc_id
LEFT JOIN KMCH_Radiology.dbo.Proc_Group pg ON pg.iProc_Group_id = rp.iProc_Group_id
LEFT JOIN KMCH_Radiology.dbo.PACS_Denormalize_info_Log pacs ON pacs.iEMR_Rad_Order_Dtl_id = d.iEMR_Rad_Order_Dtl_id
WHERE o.bActive = 1
  AND CONVERT(date, o.dEMR_Rad_Order_Dt) = CONVERT(date, '2026-12-28')
ORDER BY o.dEMR_Rad_Order_Dt DESC;
```

### 5.3 Radiology Stored Procedure Signatures (`KMCH_Radiology`)

| Stored Procedure | Verified Parameters |
| :--- | :--- |
| `RadiologyPerformanceQB` | `@OPT(int), @FromDate(datetime), @ToDate(datetime), @TypeView(int)` |
| `RadiologyPerformanceDTQb` | `@OPT(int), @FromDate(datetime), @ToDate(datetime), @TypeView(int)` |
| `QBSP_YTDRadTestCount` | `@Type(int), @dType(int), @idept_id(int), @FromDate(datetime), @todate(datetime), @DocDept(int)` |
| `RadDispatchStatus` | `@FrmDt(varchar), @ToDt(varchar)` |
| `RadCancelReqQB` | `@Frmdt(datetime), @Todt(datetime)` |
| `RadDeptPerformanceReport` | `@frmdate(datetime), @todate(datetime), @OrdDept(int), @GroupBy(int), @PatType(int), @MatrixFrmt(int), @Investigation(int), @Status(int), @ProcGroup(int), @Proc(int), @ERPat(int)` |

---

## 6. Module 5 — Dietary (`kmch_frontoffice` + `KMCH_Dietary`)

> **Note:** Live inpatient diet orders are stored in **`kmch_frontoffice..EMR_Diet`** and **`EMR_Diet_Dtl`** (NOT `KMCH_EMR`), linked to diet masters and meal sessions in **`KMCH_Dietary`**.

### 6.1 Active Diet Categories & Meal Sessions (`KMCH_Dietary`)

- **Active `Proc_Group` (Diet Types):** `2` `LIQUID DIET`, `1002` `DIABETIC DIET`, `1004` `HIGH PROTEIN DIET`, `1006` `SRD DIET` (Salt-Restricted), `1010` `NORMAL DIET`, `1011` `NPO` (Nil Per Oral).
- **Active `Mast_DietSession`:** `1` `BREAK FAST`, `3` `LUNCH`, `7` `DINNER` *(also hourly sessions `8 AM`–`6 PM` configured inactive for liquid diets)*.
- **Catalog counts:** `Mast_Proc` (`110` total / `30` active), `Diet_Fixed_Menu` (`105` rows), `Diet_Auto_Post_Log` (`477,167` rows, `207` today).

### 6.2 Core Diet Tables

- **`kmch_frontoffice..EMR_Diet`** (`409,777` rows): `iEMR_Diet_id`, `dEMR_Diet_Dt`, `iPat_Diet_id`, `iPat_id`, `iOP_id`, `iIP_id`, `WardId`, `bPay_Mode`, `bStatus`, `bStat`, `bDiet_Cancel`, `bDirect_Billing`, `iDiet_Auto_Post_Group_id`, `cBatch_NO`, `bActive`
- **`kmch_frontoffice..EMR_Diet_Dtl`** (`408,791` rows): `iEMR_Diet_Dtl_id`, `iEMR_Diet_id`, `iDiet_id`, `iQty`, `iAmount`, `bUrgent`, `bPat`, `bCharge`, `iSession`, `dReqd_Dt`, `cDiet_Value`, `dOrder_Kitchen_dt`, `bProc_Status`, `dDeliver_dt`, `bDiet_Receive`, `dDiet_Receive_dt`, `bDiet_Auto_Post`, `bLiquid_diet_Auto_Post`, `iSupplementaryItem_id`, `cDietRemark`
- **`KMCH_Dietary..Diet_Counselling_Req`** (`3` rows), **`Pat_Starvation_Diet`** (`1` row), **`Mast_LiquidDietSession`** (`5` rows).

### 6.3 Ready-to-Use Diet SQL Queries & Stored Procedures

```sql
-- 1. Daily Diet Summary by Session & Diet Category
Use kmch_frontoffice;
SELECT
  ds.cSessionName AS meal_session,
  ISNULL(pg.cGroup_Name, dp.cProc_Name) AS diet_type,
  COUNT(*) AS orders_count,
  SUM(CASE WHEN d.dDeliver_dt IS NOT NULL THEN 1 ELSE 0 END) AS delivered_count,
  SUM(CASE WHEN d.bDiet_Receive = 1 THEN 1 ELSE 0 END) AS ward_received_count
FROM EMR_Diet_Dtl d
INNER JOIN EMR_Diet h ON h.iEMR_Diet_id = d.iEMR_Diet_id
LEFT JOIN KMCH_Dietary.dbo.Mast_DietSession ds ON ds.iSession_ID = d.iSession
LEFT JOIN KMCH_Dietary.dbo.Mast_Proc dp ON dp.iProc_id = d.iDiet_id
LEFT JOIN KMCH_Dietary.dbo.Proc_Group pg ON pg.iProc_Group_id = dp.iProc_Group_id
WHERE h.bActive = 1 AND ISNULL(h.bDiet_Cancel, 0) = 0
  AND CONVERT(date, d.dReqd_Dt) = CONVERT(date, '2026-12-28')
GROUP BY ds.cSessionName, ISNULL(pg.cGroup_Name, dp.cProc_Name)
ORDER BY meal_session, orders_count DESC;

-- 2. Ward-wise Patient Diet Distribution List (for Kitchen Sheet)
Use kmch_frontoffice;
SELECT
  mw.cWard_Desc AS ward_name,
  mip.iIP_Reg_No AS ip_no, mp.iReg_No AS reg_no, mp.cPat_Name AS patient_name,
  ds.cSessionName AS meal_session, dp.cProc_Name AS diet_item,
  d.iQty AS qty, d.cDietRemark AS remarks,
  CONVERT(varchar(19), d.dOrder_Kitchen_dt, 120) AS kitchen_dt,
  CONVERT(varchar(19), d.dDeliver_dt, 120) AS delivered_dt
FROM EMR_Diet_Dtl d
INNER JOIN EMR_Diet h ON h.iEMR_Diet_id = d.iEMR_Diet_id
LEFT JOIN Mast_IP_Admission mip ON mip.iIP_id = h.iIP_id
LEFT JOIN Mast_Patient mp ON mp.iPat_id = h.iPat_id
LEFT JOIN Mast_Ward mw ON mw.iWard_id = h.WardId
LEFT JOIN KMCH_Dietary.dbo.Mast_DietSession ds ON ds.iSession_ID = d.iSession
LEFT JOIN KMCH_Dietary.dbo.Mast_Proc dp ON dp.iProc_id = d.iDiet_id
WHERE h.bActive = 1 AND ISNULL(h.bDiet_Cancel, 0) = 0
  AND ISNULL(mip.iIP_Pat_Type_Id, 0) <> 62
  AND CONVERT(date, d.dReqd_Dt) = CONVERT(date, '2026-12-28')
ORDER BY mw.cWard_Desc, ds.cSessionName;
```

| Stored Procedure (`KMCH_Dietary`) | Verified Parameters |
| :--- | :--- |
| `DietReportQB` | `@fdate(datetime), @tdate(datetime), @patName(varchar), @Dietid(int), @RegNo(varchar), @ipno(varchar), @wardid(int)` |
| `DietAssessmentRptQB` | `@fdate(datetime), @tdate(datetime), @RegNo(varchar), @ipno(varchar), @wardid(int), @Docid(int)` |
| `DietAmendedRptQB` | `@iRegNo(varchar), @iiPRegNo(varchar), @DocId(int), @FromDT(varchar), @ToDt(varchar)` |
| `DietCounselingQB` | `@FromDate(datetime), @ToDate(datetime), @RegNo(varchar), @IPNO(varchar), @PatType(varchar)` |
| `CancelledItemReportQB` | `@FromDate(datetime), @ToDate(datetime), @ItemID(int), @RegNo(varchar), @IPNO(varchar), @WardID(int)` |
| `A00061_DietItemCount` | `@FromDt(datetime), @ToDt(datetime), @ProcId(int), @Session(int), @Type(int)` |

---

## 7. Ready-to-Use Backend Code (Node.js, Python, cURL)

### 7.1 Node.js (`opsModulesClient.js` — ESM, Node 20+)

```javascript
import axios from 'axios';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');
const QB_URL = `${BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`;
const TIMEOUT_MS = Number(process.env.HIS_TIMEOUT_MS || 60_000);
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;

function assertIso(d) {
  if (!DATE_RE.test(d)) throw new Error('Expected YYYY-MM-DD');
  return d;
}

export async function runQuery(strQuery) {
  const { data } = await axios.post(
    QB_URL,
    { strCon: 'BB_CONSTR', strQuery },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: TIMEOUT_MS },
  );
  const raw = data?.d;
  const parsed = typeof raw === 'string' && raw.trim() ? JSON.parse(raw) : raw;
  return Array.isArray(parsed) ? parsed : [];
}

// 1. Live Ward bed occupancy
export const getWardBedStatus = () => runQuery(`
  Use kmch_frontoffice;
  SELECT mw.iWard_id, mw.cWard_Desc AS ward_name, COUNT(mb.iBed_id) AS total_beds,
    SUM(CASE WHEN mb.bOccStatus = 2 THEN 1 ELSE 0 END) AS occupied_beds,
    SUM(CASE WHEN mb.bOccStatus = 1 THEN 1 ELSE 0 END) AS vacant_beds
  FROM Mast_Ward mw
  INNER JOIN Mast_BedMaster mb ON mb.iWard_id = mw.iWard_id AND mb.bActive = 1 AND ISNULL(mb.iTempBed,0)=0
  WHERE mw.bActive = 1
  GROUP BY mw.iWard_id, mw.cWard_Desc
  ORDER BY occupied_beds DESC;
`);

// 2. Daily Lab workload by section
export const getLabWorkload = (dayIso) => {
  const d = assertIso(dayIso);
  return runQuery(`
    Use KMCH_Lab;
    SELECT pg.cGroup_Name AS lab_section, COUNT(*) AS total_tests,
      SUM(CASE WHEN t.bProc_Status = 0 THEN 1 ELSE 0 END) AS pending,
      SUM(CASE WHEN t.bProc_Status = 1 THEN 1 ELSE 0 END) AS in_process,
      SUM(CASE WHEN t.bProc_Status = 2 THEN 1 ELSE 0 END) AS entered,
      SUM(CASE WHEN t.bProc_Status = 3 AND t.bApproved = 1 THEN 1 ELSE 0 END) AS approved
    FROM Task_List_Dtl t
    INNER JOIN Mast_Proc mp ON mp.iProc_id = t.iProc_id
    LEFT JOIN Proc_Group pg ON pg.iProc_Group_id = mp.iProc_Group_id
    WHERE CONVERT(date, t.dCreate_dt) = CONVERT(date, '${d}')
    GROUP BY pg.cGroup_Name ORDER BY total_tests DESC;
  `);
};

// 3. OT schedule for a date
export const getOtSchedule = (dayIso) => {
  const d = assertIso(dayIso);
  return runQuery(`
    Use KMCH_OT;
    SELECT b.iPat_OT_Booking_id AS booking_id, CONVERT(varchar(19), b.dReq_Frm_Dt, 120) AS sched_start,
      th.cTheater_Name AS theatre, b.iReg_No AS reg_no, b.iIp_Reg_No AS ip_no,
      b.cPat_Name AS patient_name, ms.cSurgery_Name AS surgery_name, an.cAnaes_Type AS anaesthesia_type
    FROM Pat_OT_Booking b
    LEFT JOIN Mast_Theater th ON th.iTheater_id = b.iTheater_id
    LEFT JOIN Mast_Surgery ms ON ms.iSurgery_id = b.iSurgery_id
    LEFT JOIN Mast_Anaes an ON an.iAnaes_id = b.iAnaes_id
    WHERE b.bActive = 1 AND CONVERT(date, b.dReq_Frm_Dt) = CONVERT(date, '${d}')
    ORDER BY th.cTheater_Name, b.dReq_Frm_Dt;
  `);
};

// 4. Radiology live counts by modality
export const getRadiologySummary = (dayIso) => {
  const d = assertIso(dayIso);
  return runQuery(`
    Use kmch_frontoffice;
    SELECT pg.cGroup_Name AS modality, COUNT(*) AS total_items,
      SUM(CASE WHEN ISNULL(o.iIP_id,0)>0 THEN 1 ELSE 0 END) AS ip_items,
      SUM(CASE WHEN ISNULL(o.iIP_id,0)=0 THEN 1 ELSE 0 END) AS op_items,
      SUM(CASE WHEN d.bUrgent=1 THEN 1 ELSE 0 END) AS urgent_items
    FROM EMR_Rad_Orders o
    INNER JOIN EMR_Rad_Order_Dtl d ON d.iEMR_Rad_Order_id = o.iEMR_Rad_Order_id
    LEFT JOIN KMCH_Radiology.dbo.Mast_Proc mp ON mp.iProc_id = d.iProc_id
    LEFT JOIN KMCH_Radiology.dbo.Proc_Group pg ON pg.iProc_Group_id = mp.iProc_Group_id
    WHERE o.bActive = 1 AND CONVERT(date, o.dEMR_Rad_Order_Dt) = CONVERT(date, '${d}')
    GROUP BY pg.cGroup_Name ORDER BY total_items DESC;
  `);
};

// 5. Diet session & type counts
export const getDietSummary = (dayIso) => {
  const d = assertIso(dayIso);
  return runQuery(`
    Use kmch_frontoffice;
    SELECT ds.cSessionName AS meal_session, ISNULL(pg.cGroup_Name, dp.cProc_Name) AS diet_type,
      COUNT(*) AS orders_count, SUM(CASE WHEN d.dDeliver_dt IS NOT NULL THEN 1 ELSE 0 END) AS delivered_count
    FROM EMR_Diet_Dtl d
    INNER JOIN EMR_Diet h ON h.iEMR_Diet_id = d.iEMR_Diet_id
    LEFT JOIN KMCH_Dietary.dbo.Mast_DietSession ds ON ds.iSession_ID = d.iSession
    LEFT JOIN KMCH_Dietary.dbo.Mast_Proc dp ON dp.iProc_id = d.iDiet_id
    LEFT JOIN KMCH_Dietary.dbo.Proc_Group pg ON pg.iProc_Group_id = dp.iProc_Group_id
    WHERE h.bActive = 1 AND ISNULL(h.bDiet_Cancel,0)=0 AND CONVERT(date, d.dReqd_Dt) = CONVERT(date, '${d}')
    GROUP BY ds.cSessionName, ISNULL(pg.cGroup_Name, dp.cProc_Name)
    ORDER BY meal_session, orders_count DESC;
  `);
};
```

### 7.2 Python 3 & cURL Quick Test

```python
import json, urllib.request

QB_URL = "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1"

def his_query(sql: str, timeout: int = 45):
    body = json.dumps({"strCon": "BB_CONSTR", "strQuery": sql}).encode("utf-8")
    req = urllib.request.Request(QB_URL, data=body, headers={"Content-Type": "application/json; charset=UTF-8"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        d = json.loads(resp.read().decode("utf-8")).get("d", "[]")
        return json.loads(d) if isinstance(d, str) else d

print("Beds:", his_query("Use kmch_frontoffice; SELECT bOccStatus, COUNT(*) AS cnt FROM Mast_BedMaster WHERE bActive=1 GROUP BY bOccStatus"))
```

```bash
curl -sS -X POST "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"strCon":"BB_CONSTR","strQuery":"Use KMCH_OT; SELECT COUNT(*) AS active_theatres FROM Mast_Theater WHERE bActive=1"}'
```

---

## 8. Recommended Website REST API & `.env.example`

| Website Endpoint | Backing Source |
| :--- | :--- |
| `GET /api/ward/beds/status` | `Mast_Ward` + `Mast_BedMaster` |
| `GET /api/ward/census?from=&to=&patientType=original` | `CensusRpt_KMCTC_new @ReportType='2'` |
| `GET /api/ward/transfers?date=` | `Bed_Transfer_Log` |
| `GET /api/lab/workload?date=` | `KMCH_Lab..Task_List_Dtl` + `Proc_Group` |
| `GET /api/lab/orders?from=&to=&regNo=&ipNo=` | `KMCH_Lab..LabTestResultHistoryQB` |
| `GET /api/lab/result/:orderId?culture=false` | `chkLoginNew` + `LabResultHis.aspx` / `LabCultureResultHis.aspx` |
| `GET /api/ot/schedule?date=` | `KMCH_OT..Pat_OT_Booking` |
| `GET /api/ot/summary?from=&to=` | `Pat_OT_Booking` + `Pat_OT_Job` + `Pat_OT_Book_Cancel` |
| `GET /api/radiology/summary?date=` | `kmch_frontoffice..EMR_Rad_Orders` + `KMCH_Radiology..Proc_Group` |
| `GET /api/radiology/orders?date=` | `EMR_Rad_Orders` + `PACS_Denormalize_info_Log` |
| `GET /api/diet/summary?date=` | `kmch_frontoffice..EMR_Diet` + `KMCH_Dietary` masters |
| `GET /api/diet/kitchen-sheet?date=&wardId=` | `EMR_Diet_Dtl` + `Mast_Ward` |

```env
EMR_BASE_URL=https://emr.mapims.edu.in/BB15SE
EMR_USERNAME=replace-me
EMR_PASSWORD=replace-me
EMR_LOG_OPT=2
HIS_TIMEOUT_MS=60000
```

---

## 9. Security, Privacy & Read-Only Guardrails

- **Backend proxy only** — never expose `wsQueryBuilder.asmx` directly to browser JavaScript.
- **Role-based access & PHI masking** — gate patient names, UHIDs, IP numbers, clinical notes (`cPre_Operative_Note`, `cPost_Operative_Note`, `cScan_Description`, lab results), and contact info behind authenticated staff roles.
- **Read-only SQL enforcement** — reject all DML/DDL keywords and strictly validate dates (`YYYY-MM-DD`) and integer IDs.
- **Bounded queries** — always include date filters on high-volume tables (`Task_List_Dtl` 6.9M, `Proc_Result` 6.7M, `Digital_Sign_dtl` 8.2M, `MIS_Bed_Daily_Status` 1.1M, `EMR_Diet` 410K, `PACS_Denormalize_info_Log` 381K).

---

## 10. Live Verification Snapshot (2026-12-28) & Troubleshooting

### Verified Point-in-Time Non-PHI Snapshot (~10:50 IST)

- **Ward:** `44` active wards (`50` total), `1,196` active permanent beds (`575` vacant `bOccStatus=1`, `621` occupied `bOccStatus=2`), `3` active bed types (`General`, `ICU`, `Special`), `15` transfers today; `CensusRpt_KMCTC_new @ReportType='1'`: `612` Opening + `60` Adm − `50` Dis = **`622` Active** (`21` wards in `@ReportType='2'`).
- **Lab (`KMCH_Lab`):** `1,046` active tests (`1,067` total), `56` active specimens; today `Task_List_Dtl`: `1,009` pending (`0`), `1,569` in process (`1`), `257` entered (`2`), `4,611` approved (`3`); `4,637` digital signs today; `1,244` culture isolates in last 30d.
- **OT (`KMCH_OT`):** `19` active theatres, `1,646` surgery master items, `1,863` bookings in last 30d (`79` scheduled today), `543` performed jobs in last 30d, Cath Lab `0` bookings/jobs.
- **Radiology:** `335` active procedures (`377` total), `9` radiologists; live orders in `kmch_frontoffice..EMR_Rad_Orders`: **`14,307` procedure items / 30d** (`DX` `8,873`, `US` `3,112`, `CT` `1,409`, `MR` `613`, `FUNCTIONAL TEST` `300`) and **`120` orders today** (`97` OP, `23` IP); `PACS_Denormalize_info_Log`: `14,089` / 30d (`77` today).
- **Diet:** `30` active diet items (`110` total), `6` active diet groups (`LIQUID`, `DIABETIC`, `HIGH PROTEIN`, `SRD`, `NORMAL`, `NPO`), `105` fixed menus, `207` auto-post logs today, `4,182` diet orders in last 7d (`163` Breakfast orders today — all `163` delivered).

### Common Gotchas & Fixes

| Symptom | Cause | Fix |
| :--- | :--- | :--- |
| `KMCH_Radiology..PACS_Result_info` / `Task_List_Dtl` returns 0 recent rows | Stale / unused tables in this instance (`Task_List_Dtl` stopped `2026-05-18`) | Query `kmch_frontoffice..EMR_Rad_Orders` + `EMR_Rad_Order_Dtl` + `KMCH_Radiology..PACS_Denormalize_info_Log` |
| `Mast_Radiologist.bActive` throws HTTP 500 | No `bActive` column on `Mast_Radiologist` | Remove `WHERE bActive=1` on that table |
| `EMR_Diet.dDiet_Dt` throws HTTP 500 | Wrong column name | Use `dEMR_Diet_Dt` (header) and `dReqd_Dt` (detail) |
| `Mast_Anaes.cAnaes_Name` throws HTTP 500 | Wrong column name | Use `cAnaes_Type` |
| `Task_List.dCreate_dt` throws HTTP 500 | Date is on detail table, not header | Filter `Task_List_Dtl.dCreate_dt` |
| `bOccStatus` confused in Ward | `1` = Vacant, `2` = Occupied (not `0`/`1`) | Verify against `CensusRpt_KMCTC_new @ReportType='2'` |
| `KMCH_OT..CathLab_*` empty | Module unused in this instance | Show "No Cath Lab records" gracefully |

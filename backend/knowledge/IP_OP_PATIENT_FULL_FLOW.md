# MAPIMS / BB15SE HIS — IP & OP Patient Full Flow (`KMCH_EMR` Excluded)

> **Purpose:** Standalone end-to-end architecture and query flow showing how an **IP patient** and an **OP patient** move through every BackBone HIS (`BB15SE`) module from registration to discharge/completion — **completely skipping the `KMCH_EMR` module**.
>
> **Rules & Notes:**
> - **Do NOT use `KMCH_EMR`:** `KMCH_EMR` tables/notes are excluded everywhere. Tables named `EMR_Rad_Orders*` and `EMR_Diet*` below reside inside **`kmch_frontoffice`**, NOT `KMCH_EMR`.
> - **`ZPATIENT` ID is always `62`** (`KMCH_Billing..Mast_ConcessionSource.iConcession_Source_Id = 62`). Exclude `62` for genuine/original hospital patients.
> - **Zero real patient data & zero credentials:** All examples use synthetic placeholders (`<UHID>`, `<IP_NO>`, `<IPID>`, `<ORDER_ID>`, `<HIS_USERNAME>`, `<HIS_PASSWORD>`).
> - **Backend proxy only:** Call `https://emr.mapims.edu.in/BB15SE` (or LAN `http://192.168.103.37/BB15SE`) from your backend server, never directly from browser JS.
> - **Companion Module Guides:**
>   - [OP_IP_FULL_DATA_GUIDE.md](OP_IP_FULL_DATA_GUIDE.md) — OP, IP, Lab Report PDF & Discharge Summary PDF
>   - [PHARMACY_BILLING_FULL_DATA_GUIDE.md](PHARMACY_BILLING_FULL_DATA_GUIDE.md) — Pharmacy & Billing
>   - [WARD_LAB_OT_RADIOLOGY_DIET_FULL_DATA_GUIDE.md](WARD_LAB_OT_RADIOLOGY_DIET_FULL_DATA_GUIDE.md) — Ward, Lab, OT, Radiology & Diet

---

## Table of Contents

1. [End-to-End IP Patient Full Flow](#1-end-to-end-ip-patient-full-flow)
2. [IP Stage-by-Stage Table, API & Join Key Reference](#2-ip-stage-by-stage-table-api--join-key-reference)
3. [End-to-End OP Patient Full Flow](#3-end-to-end-op-patient-full-flow)
4. [OP Stage-by-Stage Table, API & Join Key Reference](#4-op-stage-by-stage-table-api--join-key-reference)
5. [Cross-Database Identifier & Join Key Map](#5-cross-database-identifier--join-key-map)
6. [Live-Verified 360° Lifecycle SQL Queries (IP & OP)](#6-live-verified-360-lifecycle-sql-queries-ip--op)
7. [Ready-to-Use Node.js Flow Orchestrator](#7-ready-to-use-nodejs-flow-orchestrator)
8. [Key Data Gotchas & Read-Only Guardrails](#8-key-data-gotchas--read-only-guardrails)

---

## 1. End-to-End IP Patient Full Flow

```mermaid
flowchart TD
  S1["1. Patient Registration (Mast_Patient: iPat_id, iReg_No / UHID)"]
  S2["2. Entry: Direct IP, ER, or OP Visit (Mast_OP_Admission: iOP_id)"]
  S3["3. IP Admission (Mast_IP_Admission: iIP_id, iIP_Reg_No / IP NO)"]
  S4["4. Ward & Bed Allocation (Mast_Pat_Bed_Allocation -> Mast_BedMaster / Mast_Ward)"]
  S5["5. Bed Transfers & Daily Census (Bed_Transfer_Log / MIS_Occ_Census_FO / CensusRpt_KMCTC_new)"]

  subgraph CARE["6. Parallel Inpatient Care Modules (linked by iIP_id or iIP_Reg_No)"]
    L["6a. Lab (KMCH_Lab): LabTestResultHistoryQB -> Orderid -> LabResultHis / Culture HTML & PDF"]
    R["6b. Radiology: kmch_frontoffice.EMR_Rad_Orders / Dtl -> PACS_Denormalize_info_Log"]
    O["6c. OT / Surgery (KMCH_OT): Pat_OT_Booking -> Pat_OT_Job / Mast_Surgery / Mast_Anaes"]
    D["6d. Diet: kmch_frontoffice.EMR_Diet / Dtl -> KMCH_Dietary Masters"]
    P["6e. Pharmacy (KMCH_Pharmacy): PatMeds_Issue / Dtl -> Item_Batchwise_Stk / Sales_Return"]
  end

  S7["7. Running Charges & Deposits (IP_Service_Log / Advance_Payment / Bill_Deposit_Usage)"]
  S8["8. Final IP Bill & Settlement (IP_Bill_Header / Dtl -> IP_Bill_Concession -> Bill_Rept / Bill_Outstanding)"]
  S9["9. Discharge (Mast_Pat_Discharge: dDischarge_Dt | Fo_Rpt_IPPatdetailsprint_QB @Status=1)"]
  S10["10. Discharge Summary (Mast_Dis_Summary / Ward_GetSummaryinfo or pSummary.aspx PDF)"]
  S11["11. Bed Cleaning & Release (Bed_Clean_Log -> Mast_BedMaster.bOccStatus = 1)"]

  S1 --> S2 --> S3 --> S4 --> S5
  S4 --> CARE
  S5 --> CARE
  CARE --> S7 --> S8 --> S9 --> S10
  S9 --> S11
```

---

## 2. IP Stage-by-Stage Table, API & Join Key Reference

| Stage | Database | Primary Tables / Stored Procedures / URLs | Key Columns / Notes | Join Key |
| :--- | :--- | :--- | :--- | :--- |
| **1. Registration** | `kmch_frontoffice` | `Mast_Patient`<br/>`FrontOfficeCS/PatientDemographic.aspx?patid=<PATID>` | `iPat_id`, `iReg_No` (UHID), `cPat_Name`, `cSex`, `dDob`, `cABHAId` | `iPat_id`, `iReg_No` |
| **2. Entry (OP / ER / Direct)** | `kmch_frontoffice` | `Mast_OP_Admission`<br/>`Fo_Rpt_OPPatdetailsprint_QB` (`@IncludingDirectIP='1'`) | Optional prior OP/ER visit (`iAdmission_Cat`) | `iPat_id` → `iOP_id` |
| **3. IP Admission** | `kmch_frontoffice` | `Mast_IP_Admission`<br/>`Fo_Rpt_IPPatdetailsprint_QB @Status='0'`<br/>`IPSearchWard.asmx/fnPatDtl` & `GetPatdetail` | `dIP_dt`, `iAdmit_Doc_id`, `iDept_id`, `iIP_Pat_Type_Id` (`<> 62` for original) | `iIP_id`, `iIP_Reg_No` (`IP NO`) |
| **4. Ward & Bed Allocation** | `kmch_frontoffice` | `Mast_Pat_Bed_Allocation` → `Mast_BedMaster` → `Mast_Ward`, `Mast_BedType` | `bOccStatus`: **`1`=Vacant, `2`=Occupied**; `iBed_Type_id`: `1`=General, `21`=ICU, `33`=Special | `iIP_id`, `iAlloc_Bed_id` |
| **5. Transfers & Census** | `kmch_frontoffice` | `Bed_Transfer_Log`, `MIS_Occ_Census_FO`, `CensusRpt_KMCTC_new` (`@ReportType='1'` dept / `'2'` ward) | `iBed_Id_From`, `iBed_Id_To`, `OPENING + ADM - DIS = ACTIVECURRENTDATE` | `iIP_id` |
| **6a. Lab Orders & Reports** | `KMCH_Lab` | `LabTestResultHistoryQB` (1-wk pre-admission buffer) → `Task_List_Dtl` / `Proc_Result` / `Culture_Isolate` → `LabResultHis.aspx` / `LabCultureResultHis.aspx` | `IP/OP/OT` = `'IP <IP_NO>'`; extract `Orderid=(\d+)` from `REQ NO`; deduplicate by `(P_NAME, DOC, Orderid)` | `REG No` / `IP NO` → `Orderid` |
| **6b. Radiology & PACS** | `kmch_frontoffice` + `KMCH_Radiology` | `EMR_Rad_Orders` + `EMR_Rad_Order_Dtl` → `Mast_Proc`, `Proc_Group` (`DX`, `US`, `CT`, `MR`, `FUNCTIONAL TEST`) → `PACS_Denormalize_info_Log` | Use `EMR_Rad_Orders` (NOT empty `PACS_Result_info` or stale `KMCH_Radiology..Task_List_Dtl`) | `iIP_id`, `iEMR_Rad_Order_Dtl_id` |
| **6c. OT / Surgery** | `KMCH_OT` | `Pat_OT_Booking` → `OT_Booking_Proc` / `Surgeon` / `AneasDoc` → `Pat_OT_Job` / `Pat_OT_Book_Cancel` | `Mast_Theater` (19 active), `Mast_Surgery`, `Mast_Anaes.cAnaes_Type` (`CathLab_*` = 0 rows) | `iIP_id`, `iPat_OT_Booking_id` |
| **6d. Diet Orders** | `kmch_frontoffice` + `KMCH_Dietary` | `EMR_Diet` + `EMR_Diet_Dtl` → `Mast_DietSession` (`BREAK FAST`, `LUNCH`, `DINNER`), `Mast_Proc`, `Proc_Group` | `dEMR_Diet_Dt` (header), `dReqd_Dt` (detail), `dDeliver_dt`, `bDiet_Receive` | `iIP_id`, `iEMR_Diet_id` |
| **6e. Pharmacy Dispensing** | `KMCH_Pharmacy` | `PatMeds_Issue` + `PatMeds_Issue_Dtl` → `Item_Batchwise_Stk` / `Drug_Brand` → `Sales_Return` | Typically store `5` (`MAPIMS IP PHARMACY`), `iIssue_Type_id = 5` (`Credit`) | `iIP_id`, `iPatMeds_Issue_id` |
| **7. Running Charges & Deposits** | `KMCH_Billing` | `IP_Service_Log`, `Advance_Payment`, `Bill_Deposit_Usage` | `IP_Service_Log.iBill_Hdr_id` empty/`0` = unbilled live interim charge | `iIP_id`, `iAdv_Receipt_Id` |
| **8. Final IP Bill & Settlement** | `KMCH_Billing` | `IP_Bill_Header` + `IP_Bill_Dtl` → `IP_Bill_Concession` → `Bill_Rept` (`bBill_Type=0`) / `Bill_Outstanding` | Exclude `Bill_Statement` for today (nightly batch); use `Bill_Rept` for intraday | `iIP_id`, `iBill_Hdr_id` |
| **9. Discharge** | `kmch_frontoffice` | `Mast_Pat_Discharge`<br/>`Fo_Rpt_IPPatdetailsprint_QB @Status='1'` | `dDischarge_Dt`, `iDischarge_Type_id`, `iDC_Summ_Raised`, `DURATION` (LOS) | `iIP_id` |
| **10. Discharge Summary** | `kmch_frontoffice` | `Mast_Dis_Summary` (`cSummary` HTML) / `Ward_GetSummaryinfo @ipid=<IPID>, @opt=1`<br/>`ward/pSummary.aspx?...&ipid=<IPID>` (Headless Chromium PDF) | Sanitize HTML before rendering; `cSumPdf` is populated on `0` rows | `iIP_id` |
| **11. Bed Cleaning & Release** | `kmch_frontoffice` | `Bed_Clean_Log` → `Mast_BedMaster` | Bed flips back to `bOccStatus = 1` (Vacant) | `iIP_id`, `iBed_id` |

---

## 3. End-to-End OP Patient Full Flow

```mermaid
flowchart TD
  OP1["1. Registration (Mast_Patient: iPat_id, iReg_No / UHID)"]
  OP2["2. OP Visit & Token (Mast_OP_Admission / Fo_Rpt_OPPatdetailsprint_QB)"]
  OP3["3. OP Billing, Concession & Receipt (Bill_Header / Bill_Dtl / Bill_Concession / Bill_Rept bBill_Type=1)"]

  subgraph OPSERV["4. Outpatient Support Modules"]
    OL["4a. OP Lab (KMCH_Lab: LabTestResultHistoryQB IP/OP/OT='OP' -> Orderid -> PDF)"]
    OR["4b. OP Radiology (kmch_frontoffice.EMR_Rad_Orders iIP_id=0 -> PACS_Denormalize_info_Log)"]
    OP["4c. OP Pharmacy (KMCH_Pharmacy: PatMeds_Issue, store 6 / 3194, iIP_id=0 -> Bill_Rept)"]
  end

  OP5["5. Optional Review Visit (Mast_OP_Admission, bNew=0)"]
  OP6["6. Optional Direct OP -> IP Conversion (Mast_IP_Admission: iIP_id)"]

  OP1 --> OP2 --> OP3
  OP2 --> OPSERV
  OP2 --> OP5
  OP2 --> OP6
```

---

## 4. OP Stage-by-Stage Table, API & Join Key Reference

| Stage | Database | Primary Tables / Procedures | Key Notes | Join Key |
| :--- | :--- | :--- | :--- | :--- |
| **1. Registration** | `kmch_frontoffice` | `Mast_Patient` | Shared UHID across OP & IP | `iPat_id`, `iReg_No` |
| **2. OP Visit & Token** | `kmch_frontoffice` | `Mast_OP_Admission` / `OPStatisticsView` / `Fo_Rpt_OPPatdetailsprint_QB` | `bNew=1` New, `bNew=0` Review; exclude `iOP_Pat_Type_Id = 62` (`ZPATIENT`) | `iOP_id`, `iPat_id` |
| **3. OP Billing & Receipts** | `KMCH_Billing` | `Bill_Header` + `Bill_Dtl` → `Bill_Concession` → `Bill_Rept` (`bBill_Type=1`) / `Bill_Refund_Dtl` | Filter `bActive=1 AND ISNULL(bBill_Cancel,0)=0` | `iOP_Id`, `iBill_Hdr_id` |
| **4a. OP Lab Orders & PDF** | `KMCH_Lab` | `LabTestResultHistoryQB` (`@RegNo='<UHID>'`) → `LabResultHis.aspx` / `LabCultureResultHis.aspx` | Filter `IP/OP/OT = 'OP'`; parse `#OrdID` for PDF | `REG No` → `Orderid` |
| **4b. OP Radiology** | `kmch_frontoffice` + `KMCH_Radiology` | `EMR_Rad_Orders` (`ISNULL(iIP_id,0)=0`) + `EMR_Rad_Order_Dtl` → `PACS_Denormalize_info_Log` | `DX`, `US`, `CT`, `MR`, `FUNCTIONAL TEST` | `iPat_id`, `dEMR_Rad_Order_Dt` |
| **4c. OP Pharmacy** | `KMCH_Pharmacy` | `PatMeds_Issue` + `PatMeds_Issue_Dtl` + `Bill_Rept` + `Sales_Return` | **Gotcha:** `iOP_id` is stored as `0`; match by `iPat_id` + date + store `6` (OP) or `3194` (Uthiramerur) | `iPat_id`, `dPatMeds_Issue_dt` |
| **5. Direct OP → IP** | `kmch_frontoffice` | `Mast_IP_Admission` | Transition point into Section 1 (`IP Flow`) | `iPat_id` → `iIP_id` |

---

## 5. Cross-Database Identifier & Join Key Map

```mermaid
flowchart LR
  UHID["iPat_id / iReg_No (UHID)"]
  OPID["iOP_id (OP Visit PK)"]
  IPID["iIP_id / iIP_Reg_No (IP Episode)"]
  LABID["Orderid (from REQ NO HTML)"]
  PHID["iPatMeds_Issue_id (Pharmacy Bill)"]
  OTID["iPat_OT_Booking_id (OT Booking)"]
  RADID["iEMR_Rad_Order_Dtl_id (Rad Item)"]
  DIETID["iEMR_Diet_id (Diet Order)"]
  BILLID["iBill_Hdr_id (OP or IP Bill)"]

  UHID --> OPID
  UHID --> IPID
  UHID --> LABID
  UHID --> PHID
  OPID --> BILLID
  IPID --> BILLID
  IPID --> LABID
  IPID --> PHID
  IPID --> OTID
  IPID --> RADID
  IPID --> DIETID
```

---

## 6. Live-Verified 360° Lifecycle SQL Queries (IP & OP)

Run via `POST https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` with `{ "strCon": "BB_CONSTR", "strQuery": "..." }`.

### 6.1 Single IP Episode 360° Summary Counts (Verified 2026-12-28)

```sql
Use kmch_frontoffice;
SELECT
  ip.iIP_id, ip.iIP_Reg_No AS ip_no, ip.iPat_id,
  (SELECT COUNT(*) FROM Mast_Pat_Bed_Allocation ba WHERE ba.iIP_id = ip.iIP_id AND ba.bActive = 1) AS bed_allocs,
  (SELECT COUNT(*) FROM Bed_Transfer_Log bt WHERE bt.iIP_Id = ip.iIP_id AND bt.bActive = 1) AS transfers,
  (SELECT COUNT(*) FROM Bed_Clean_Log bc WHERE bc.iIP_Id = ip.iIP_id) AS bed_cleans,
  (SELECT COUNT(*) FROM EMR_Rad_Orders ro WHERE ro.iIP_id = ip.iIP_id AND ro.bActive = 1) AS rad_orders,
  (SELECT COUNT(*) FROM EMR_Diet ed WHERE ed.iIP_id = ip.iIP_id AND ed.bActive = 1) AS diet_orders,
  (SELECT COUNT(*) FROM KMCH_OT.dbo.Pat_OT_Booking ob WHERE ob.iIP_id = ip.iIP_id AND ob.bActive = 1) AS ot_bookings,
  (SELECT COUNT(*) FROM KMCH_OT.dbo.Pat_OT_Job oj
     INNER JOIN KMCH_OT.dbo.Pat_OT_Booking ob2 ON ob2.iPat_OT_Booking_id = oj.iPat_OT_Booking_id
     WHERE ob2.iIP_id = ip.iIP_id) AS ot_jobs,
  (SELECT COUNT(*) FROM KMCH_Pharmacy.dbo.PatMeds_Issue pm WHERE pm.iIP_id = ip.iIP_id AND pm.bActive = 1) AS pharm_issues,
  (SELECT COUNT(*) FROM KMCH_Billing.dbo.IP_Service_Log sl WHERE sl.iIP_id = ip.iIP_id AND sl.bActive = 1) AS ip_services,
  (SELECT COUNT(*) FROM KMCH_Billing.dbo.Advance_Payment ap WHERE ap.iIP_Id = ip.iIP_id AND ap.bActive = 1) AS advances,
  (SELECT COUNT(*) FROM KMCH_Billing.dbo.IP_Bill_Header ib WHERE ib.iIP_Id = ip.iIP_id AND ib.bActive = 1) AS ip_bills,
  (SELECT COUNT(*) FROM KMCH_Billing.dbo.IP_Bill_Concession ic
     INNER JOIN KMCH_Billing.dbo.IP_Bill_Header ib2 ON ib2.iBill_Hdr_id = ic.iBill_Hdr_id
     WHERE ib2.iIP_Id = ip.iIP_id AND ic.bActive = 1) AS ip_concessions,
  (SELECT COUNT(*) FROM Mast_Pat_Discharge pd WHERE pd.iIP_id = ip.iIP_id AND pd.bActive = 1) AS discharges,
  (SELECT COUNT(*) FROM Mast_Dis_Summary ds WHERE ds.iIP_id = ip.iIP_id AND ds.bActive = 1) AS dis_summaries
FROM Mast_IP_Admission ip
WHERE ip.bActive = 1 AND ip.iIP_Pat_Type_Id <> 62
  AND ip.iIP_Reg_No = '<IP_NO>';
```

*(Then fetch Lab orders separately: `USE KMCH_Lab; EXEC LabTestResultHistoryQB @FromDate='<ADM_DATE - 7d>', @ToDate='<DIS_DATE>', @IPNO='<IP_NO>', @RegNo='', @RequestNo='', @BillNo='', @PatName='', @BedNo='', @Dept='', @Doc='0', @Proc='0', @PatCategory='1,2,3', @Status='0', @bDiscaintimation='1', @PatType='0', @Result='1'`.)*

### 6.2 Single OP Visit 360° Summary Counts (Verified 2026-12-28)

```sql
Use kmch_frontoffice;
SELECT
  oa.iOP_id, oa.iPat_id, CONVERT(varchar(19), oa.dOP_dt, 120) AS visit_dt,
  (SELECT COUNT(*) FROM KMCH_Billing.dbo.Bill_Header bh WHERE bh.iOP_Id = oa.iOP_id AND bh.bActive = 1 AND ISNULL(bh.bBill_Cancel, 0) = 0) AS op_bills,
  (SELECT COUNT(*) FROM EMR_Rad_Orders ro WHERE ro.iPat_id = oa.iPat_id AND ISNULL(ro.iIP_id, 0) = 0 AND ro.bActive = 1 AND CONVERT(date, ro.dEMR_Rad_Order_Dt) = CONVERT(date, oa.dOP_dt)) AS rad_orders,
  (SELECT COUNT(*) FROM KMCH_Pharmacy.dbo.PatMeds_Issue pm WHERE pm.iPat_id = oa.iPat_id AND ISNULL(pm.iIP_id, 0) = 0 AND pm.bActive = 1 AND CONVERT(date, pm.dPatMeds_Issue_dt) = CONVERT(date, oa.dOP_dt)) AS pharm_issues,
  (SELECT COUNT(*) FROM Mast_IP_Admission ip WHERE ip.iPat_id = oa.iPat_id AND ip.bActive = 1 AND CONVERT(date, ip.dIP_dt) = CONVERT(date, oa.dOP_dt)) AS converted_to_ip
FROM Mast_OP_Admission oa
INNER JOIN Mast_Patient mp ON mp.iPat_id = oa.iPat_id
WHERE oa.bActive = 1 AND oa.iOP_Pat_Type_Id <> 62
  AND mp.iReg_No = '<UHID>'
  AND CONVERT(date, oa.dOP_dt) = CONVERT(date, '2026-12-28');
```

---

## 7. Ready-to-Use Node.js Flow Orchestrator

```javascript
import axios from 'axios';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');
const QB_URL = `${BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`;
const IP_RE = /^(IP)?\d{4,12}$/i;
const DATE_RE = /^\d{4}-\d{2}-\d{2}$/;

async function runQuery(strQuery) {
  const { data } = await axios.post(
    QB_URL,
    { strCon: 'BB_CONSTR', strQuery },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: 60_000 },
  );
  const raw = data?.d;
  const parsed = typeof raw === 'string' && raw.trim() ? JSON.parse(raw) : raw;
  return Array.isArray(parsed) ? parsed : [];
}

const toMdy = (iso) => `${iso.slice(5, 7)}/${iso.slice(8, 10)}/${iso.slice(0, 4)}`;

export async function getIpPatientJourney(ipNo, { labFromIso, labToIso }) {
  const cleanIp = String(ipNo || '').replace(/\s+/g, '').toUpperCase();
  if (!IP_RE.test(cleanIp)) throw new Error('Invalid IP number');
  if (!DATE_RE.test(labFromIso) || !DATE_RE.test(labToIso)) throw new Error('Dates must be YYYY-MM-DD');

  const [countsRows, labRows] = await Promise.all([
    runQuery(`
      Use kmch_frontoffice;
      SELECT ip.iIP_id, ip.iIP_Reg_No AS ip_no, ip.iPat_id,
        (SELECT COUNT(*) FROM Mast_Pat_Bed_Allocation ba WHERE ba.iIP_id = ip.iIP_id AND ba.bActive = 1) AS bed_allocs,
        (SELECT COUNT(*) FROM Bed_Transfer_Log bt WHERE bt.iIP_Id = ip.iIP_id AND bt.bActive = 1) AS transfers,
        (SELECT COUNT(*) FROM Bed_Clean_Log bc WHERE bc.iIP_Id = ip.iIP_id) AS bed_cleans,
        (SELECT COUNT(*) FROM EMR_Rad_Orders ro WHERE ro.iIP_id = ip.iIP_id AND ro.bActive = 1) AS rad_orders,
        (SELECT COUNT(*) FROM EMR_Diet ed WHERE ed.iIP_id = ip.iIP_id AND ed.bActive = 1) AS diet_orders,
        (SELECT COUNT(*) FROM KMCH_OT.dbo.Pat_OT_Booking ob WHERE ob.iIP_id = ip.iIP_id AND ob.bActive = 1) AS ot_bookings,
        (SELECT COUNT(*) FROM KMCH_Pharmacy.dbo.PatMeds_Issue pm WHERE pm.iIP_id = ip.iIP_id AND pm.bActive = 1) AS pharm_issues,
        (SELECT COUNT(*) FROM KMCH_Billing.dbo.IP_Service_Log sl WHERE sl.iIP_id = ip.iIP_id AND sl.bActive = 1) AS ip_services,
        (SELECT COUNT(*) FROM KMCH_Billing.dbo.Advance_Payment ap WHERE ap.iIP_Id = ip.iIP_id AND ap.bActive = 1) AS advances,
        (SELECT COUNT(*) FROM KMCH_Billing.dbo.IP_Bill_Header ib WHERE ib.iIP_Id = ip.iIP_id AND ib.bActive = 1) AS ip_bills,
        (SELECT COUNT(*) FROM Mast_Pat_Discharge pd WHERE pd.iIP_id = ip.iIP_id AND pd.bActive = 1) AS discharges,
        (SELECT COUNT(*) FROM Mast_Dis_Summary ds WHERE ds.iIP_id = ip.iIP_id AND ds.bActive = 1) AS dis_summaries
      FROM Mast_IP_Admission ip
      WHERE ip.bActive = 1 AND ip.iIP_Pat_Type_Id <> 62 AND ip.iIP_Reg_No = '${cleanIp}';
    `),
    runQuery(
      `USE KMCH_Lab; EXEC LabTestResultHistoryQB ` +
      `@FromDate='${toMdy(labFromIso)} 00:00', @ToDate='${toMdy(labToIso)} 23:59', ` +
      `@RegNo='', @RequestNo='', @IPNO='${cleanIp}', @BillNo='', @PatName='', ` +
      `@BedNo='', @Dept='', @Doc='0', @Proc='0', @PatCategory='1,2,3', ` +
      `@Status='0', @bDiscaintimation='1', @PatType='0', @Result='1'`,
    ),
  ]);

  if (!countsRows.length) return null;
  const orderIds = [...new Set(
    labRows
      .map((r) => String(r['REQ NO'] || '').match(/Orderid=(\d+)/i)?.[1])
      .filter(Boolean),
  )];
  return {
    summary: countsRows[0],
    lab: { rawRows: labRows.length, uniqueOrderIds: orderIds },
    dischargeSummaryUrl: `${BASE_URL}/ward/pSummary.aspx?Action=Print&preview=yes&opt=0&Sign=0&ipid=${countsRows[0].iIP_id}&Companyid=undefined`,
  };
}
```

---

## 8. Key Data Gotchas & Read-Only Guardrails

- **No `KMCH_EMR`:** Never query `KMCH_EMR.*`. Both `EMR_Rad_Orders*` and `EMR_Diet*` live inside **`kmch_frontoffice`**.
- **OP Pharmacy `iOP_id = 0`:** Match OP pharmacy dispensing by `iPat_id` + date + `iPharma_Str_id` (`6` or `3194`), not `iOP_id > 0`.
- **Radiology stale tables:** Use `kmch_frontoffice..EMR_Rad_Orders` / `EMR_Rad_Order_Dtl` + `KMCH_Radiology..PACS_Denormalize_info_Log` (not empty `PACS_Result_info` or stale `KMCH_Radiology..Task_List_Dtl`).
- **Billing nightly batch:** Do NOT use `KMCH_Billing..Bill_Statement` for live today numbers — use `Bill_Header`, `IP_Bill_Header`, `Bill_Rept`, and `ASTIL_RevenueReport_QB_New`.
- **IP Census vs Detail:** `Fo_Rpt_IPPatdetailsprint_QB @Status='0'` lists **admissions in date range**, not total active midnight census (`CensusRpt_KMCTC_new @ReportType='1'`).
- **HTML & XSS:** Strip HTML from `Fo_Rpt_IPPatdetailsprint_QB`'s `PATIENT NAME` cell and sanitize `Mast_Dis_Summary.cSummary` HTML before displaying it in a browser.
- **Read-only only:** Never call `fnsave`, `fnUpdate`, `fnDelete`, `insert`, `Uploadfile`, `Attachfile`, `fnDel`, or execute DML/DDL SQL; always enforce RBAC, input validation, and backend proxying.

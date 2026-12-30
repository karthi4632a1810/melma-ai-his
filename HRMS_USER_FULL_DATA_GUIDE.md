# MAPIMS / BB15SE HIS — Complete HRMS, Employee & User Detail Integration Guide

> **Purpose:** Self-contained technical specification for building another website or backend service that fetches **live Employee, HR, Doctor, User Login, Role, Access Rights, and Active Session (IP) data** from the MAPIMS / BackBone HIS (`BB15SE`):
> - **HRMS (`KMCH_HR`):** Employee master, departments, designations, branches, categories, shifts, leave types & history, duty rosters, emergency contacts/addresses, MIS attendance entries, QB/report stored procedures
> - **User Admin & Employee Bridge (`kmch_frontoffice`):** `Mast_Employee` (linked to `KMCH_HR` via `iHR_Emp_id`), `Mast_Doctor`, `Mast_Users`, `Mast_Role`, `Mast_User_Dept`, `Mast_Company_User_Rights`, `Mast_User_CompAccess`, `Mast_User_Module_Mapping`, `Mast_Log_User` (logged-in users & IPs), `Mast_users_log` (audit)
>
> **Critical Security Rules:**
> - Contains **zero real employee records, zero passwords, zero session tokens, and zero credentials**. All examples use synthetic placeholders (`<LOGIN>`, `<USER_ID>`, `<EMP_ID>`, `<EMP_CODE>`, `<ROLE_NAME>`).
> - **NEVER select, log, return, or export** password hashes, session tokens, digital signatures, bank/tax/government IDs, or medical history columns (see Section 3 for the mandatory blocklist).
> - Always call BB15SE HIS from a **server-side backend** with **strict RBAC** — never from browser JavaScript.
> - **Never use the `KMCH_EMR` module.**

---

## Table of Contents

1. [Connection, Base URLs & Cross-Database Join Map](#1-connection-base-urls--cross-database-join-map)
2. [Live Database Inventory & Freshness Matrix](#2-live-database-inventory--freshness-matrix)
3. [Mandatory Sensitive Column & Table Blocklist](#3-mandatory-sensitive-column--table-blocklist)
4. [FrontOffice Employee, Doctor & User-Admin Schemas (`kmch_frontoffice`)](#4-frontoffice-employee-doctor--user-admin-schemas-kmch_frontoffice)
5. [HRMS Schemas & Master Lookups (`KMCH_HR`)](#5-hrms-schemas--master-lookups-kmch_hr)
6. [Ready-to-Use Employee & Directory SQL Queries](#6-ready-to-use-employee--directory-sql-queries)
7. [Ready-to-Use User Login, Role, Audit & Live Session (IP) SQL Queries](#7-ready-to-use-user-login-role-audit--live-session-ip-sql-queries)
8. [HR Leave, Shift, Roster & Stored Procedure Signatures](#8-hr-leave-shift-roster--stored-procedure-signatures)
9. [Ready-to-Use Backend Code (Node.js, Python, cURL)](#9-ready-to-use-backend-code-nodejs-python-curl)
10. [Recommended Website REST API & `.env.example`](#10-recommended-website-rest-api--envexample)
11. [Security, Privacy & Read-Only Guardrails](#11-security-privacy--read-only-guardrails)
12. [Live Verification Snapshot (2026-12-29) & Troubleshooting](#12-live-verification-snapshot-2026-12-29--troubleshooting)

---

## 1. Connection, Base URLs & Cross-Database Join Map

| Environment | QueryBuilder POST Endpoint | Auth | Status (2026-12-29) |
| :--- | :--- | :---: | :--- |
| **Preferred (HTTPS Domain)** | `https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | None | Live & Working |
| **Internal Hospital LAN** | `http://192.168.103.37/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1` | None | Live & Working |

- **HTTP Method:** `POST`
- **Header:** `Content-Type: application/json; charset=UTF-8`
- **Request Body:** `{ "strCon": "BB_CONSTR", "strQuery": "Use kmch_frontoffice; SELECT ..." }`
- **Response Body (double-encoded JSON):** `{ "d": "[{...}]" }` — always parse `JSON.parse(res.d)` / `json.loads(res["d"])`.
- **Blocked Write / DML Endpoints (NEVER USE):** `fnsave`, `fnUpdate`, `fnDelete`, `insert`, `Uploadfile`, `Attachfile`, `fnDel`, `fnDeletePressore`, `Delete_LogUser`, and all `INSERT`/`UPDATE`/`DELETE`/`DROP`/`ALTER`/`TRUNCATE`/`CREATE`/`MERGE` SQL.
- **Server Clock:** **IST (`+05:30`)**. Stored procedures require **`MM/DD/YYYY`** (or ISO `date` where noted).

```mermaid
flowchart LR
  subgraph HR["KMCH_HR (HRMS Database)"]
    HRE["Mast_Employee<br/>PK: iEmp_id (128 cols)"]
    HRD["Mast_Department (104)"]
    HRDG["Mast_Designation (157)"]
    HRB["Mast_Branch (3) / Mast_Shift (15)"]
    HRA["Mast_Emp_Addr / Emergency"]
    HRL["Emp_Leave / Emp_DutyRoster_Day / Mast_Leave"]
  end

  subgraph FO["kmch_frontoffice (User Admin & Clinical Bridge)"]
    FEE["Mast_Employee<br/>PK: iEmp_id | FK: iHR_Emp_id"]
    DOC["Mast_Doctor<br/>PK: iDoc_id"]
    USR["Mast_Users<br/>PK: iUser_id | cLogin<br/>FK: iEmp_id / iDoc_id / iRole_id"]
    ROLE["Mast_Role<br/>PK: iRole_id | cRole_Name"]
    RIGHTS["Mast_User_Dept / Mast_Company_User_Rights<br/>Mast_User_CompAccess / Mast_User_Module_Mapping"]
    SESS["Mast_Log_User (Active IPs & Login Time)<br/>Mast_users_log (Account Audit)"]
  end

  HRE --> HRD
  HRE --> HRDG
  HRE --> HRB
  HRE --> HRA
  HRE --> HRL
  FEE -->|"iHR_Emp_id = iEmp_id<br/>(855/857 matched)"| HRE
  USR -->|"bUserType='E'"| FEE
  USR -->|"bUserType='D'"| DOC
  USR --> ROLE
  USR --> RIGHTS
  USR --> SESS
```

---

## 2. Live Database Inventory & Freshness Matrix

Verified live on **2026-12-29**:

- **`KMCH_HR`:** `282` tables, `9` views, `987` stored procedures, `43` scalar functions, `24` TVFs.
- **Populated vs Empty / Historical Tables (Critical!):**

| Table | Rows | Latest Date | Status |
| :--- | :---: | :---: | :--- |
| `kmch_frontoffice..Mast_Users` | `2,012` (`1,267` active) | Live | **Active** (`1,694` `E`, `318` `D`, `393` active `bSuperUserQB=1`) |
| `kmch_frontoffice..Mast_Role` | `301` (`298` active) | Live | **Active** |
| `kmch_frontoffice..Mast_Employee` | `2,264` (`2,147` active) | Live | **Active** (`857` carry `iHR_Emp_id`; `855` match `KMCH_HR`) |
| `kmch_frontoffice..Mast_Doctor` | `665` (`640` active) | Live | **Active** |
| `kmch_frontoffice..Mast_Log_User` | `787` (`178` today) | `2026-12-29` | **Active** *(retains stale un-logged-out rows back to 2023)* |
| `KMCH_HR..Mast_Employee` | `1,911` (`1,911` active) | Live | **Active** *(check `bResign_Flag` as well as `bActive`!)* |
| `KMCH_HR..Mast_Department` | `104` (`104` active) | Live | **Active** |
| `KMCH_HR..Mast_Designation` | `157` (`157` active) | Live | **Active** |
| `KMCH_HR..MIS_Category_Datewise_Entry` | `69,072` | `2026-12-28` | **Live** |
| `KMCH_HR..Mast_Employee_Log` | `78` | `2026-11-10` | Low-volume audit log |
| `KMCH_HR..Emp_DutyRoster_Day` | `93` | `2025-04-30` | **Historical / Not currently updated** |
| `KMCH_HR..Emp_Leave` | `4,057` | `2025-04-03` | **Historical / Not currently updated** |
| `KMCH_HR..Emp_Attendance` | `0` | — | **Empty** |
| `KMCH_HR..A00061_Emp_Salary` | `0` | — | **Empty** |
| `KMCH_HR..A00061_Emp_Earning_Salary` | `0` | — | **Empty** |

---

## 3. Mandatory Sensitive Column & Table Blocklist

**NEVER include these in `SELECT *`, API responses, CSV exports, or logs:**

| Table | Forbidden Columns / Tables | Reason |
| :--- | :--- | :--- |
| `kmch_frontoffice..Mast_Users` & `Mast_users_log` | `cPassword`, `PwdEnc`, `bTrnPwdEnc`, `LabDigitalSign`, `cMast_Users_GUID` | Credentials, password hashes, binary signatures |
| `kmch_frontoffice..Mast_Users_PassLog` | Entire table (`5,843` rows) | Password history |
| `kmch_frontoffice..Mast_Log_User` | `cSession_Id` | Live session token (hijacking risk) |
| `kmch_frontoffice..Mast_Doctor` | `cPanNo`, `imgDocDigitalSign` | Tax ID, digital signature image |
| `KMCH_HR..Mast_Employee` | `cPassword`, `cBank_AccNo`, `cBank_IFSC_Code`, `cbank_name`, `cPan_No`, `cAadhar_No`, `cPassport_No`, `cSocialSecurity_No`, `cPF_No`, `cPF_UAN_No`, `iESI_No`, `iInESI_NO`, `iEDLI_No`, `iGratuity_No`, `iPayScale`, `iPayScale_Three_Decimal`, `cScaleofPay`, `iDepositAdvance`, `cMedical_History_*`, `dResident_ID_Aadhaar_No_Expiry_dt` | Auth secret, banking, government IDs, salary, medical PHI |
| `KMCH_HR..Mast_EmpImage` | Binary photo BLOBs | Heavy/private biometric asset |
| `KMCH_HR..Mast_Emp_Addr` / `Emergency` | `cAddress1..3`, `cPhone_No`, `cMobile_No`, `cNeigh_PhNo`, `dDOB` | Restrict strictly to HR Admin role only |

> **Golden Rule:** Always use **explicit column allowlists** — **never `SELECT *`** on `Mast_Users`, `Mast_users_log`, `Mast_Employee`, `Mast_Doctor`, or `Mast_Log_User`!

---

## 4. FrontOffice Employee, Doctor & User-Admin Schemas (`kmch_frontoffice`)

| Table | Cols | Safe Operational Columns |
| :--- | :---: | :--- |
| **`Mast_Users`** | `27` | `iUser_id`, `cLogin`, `bUserType` (`E`=Employee, `D`=Doctor), `iDoc_id`, `iEmp_id`, `iRole_id`, `iReports_to`, `bSuperUser`, `bSuperUserQB`, `bAuth_User`, `bAuth`, `bGlobal_User`, `bActive`, `dCreate_dt`, `dUpdate_Date`, `iUpdate_User_Id`, `dInActive_dt`, `dFLogin_Date`, `dLogin_ExpDate`, `iIsTrnPwd_Req` |
| **`Mast_Role`** | `9` | `iRole_id`, `cRole_Name`, `cHomePage`, `iModule_id`, `iHomeMenu_id`, `bActive`, `bBlocked`, `bIsPublic`, `dCreate_dt` |
| **`Mast_Employee`** | `20` | `iEmp_id`, `cEmpCode`, `cEmpName`, `cSex`, `dDateOfJoining`, `cDesignation`, `iDesignation_id`, `iDept_id`, `iDept_Group_id`, `iCompany_id`, `iHR_Emp_id`, `cEmp_DisplayDetail`, `bAuthorize`, `bconc_auth`, `bActive`, `dCreated_Dt` *(gate `dDateofBirth`, `cMobileNo`)* |
| **`Mast_Doctor`** | `66` | `iDoc_id`, `cDocCode`, `cSal`, `cDocName`, `iDept_id`, `cSex`, `cDoctorType` (`'I'`=internal), `cDesignation`, `cRoomNo`, `iCompany_id`, `bBlocked`, `bActive`, `dCreated_dt` *(exclude `cPanNo`, `imgDocDigitalSign`, `dDOB`)* |
| **`Mast_User_Dept`** | `5` | `iUser_Dept_id`, `iUser_id`, `iDept_id`, `bActive`, `dCreate_dt` |
| **`Mast_Company_User_Rights`** | `7` | `iCompany_User_Rights_ID`, `iCompany_id`, `iComp_User_Id` *(FK → `iUser_id`)*, `iDef_Company_id`, `bActive`, `iUser_Id` *(creator)*, `dCreate_Dt` |
| **`Mast_User_CompAccess`** | `9` | `iUser_CompAccess_id`, `iUser_id`, `iCompany_id`, `iDefault_Company_id`, `iMenu_Id`, `bActive`, `dCreate_dt`, `dUpdate_dt`, `iUpdt_UserId` |
| **`Mast_User_Module_Mapping`** | `5` | `iMast_User_Module_Mapping_id`, `iLogin_User_id` *(FK → `iUser_id`)*, `iModule_id`, `bActive`, `dCreate_dt` |
| **`Mast_Log_User`** | `6` | `iLog_User_id`, `iUser_id`, `dLogin_Time`, `cIPaddress`, `cMacId` *(exclude `cSession_Id`!)* |
| **`Mast_users_log`** | `28` | Same safe columns as `Mast_Users` + `dlog_dt` *(exclude password/sign/GUID cols!)* |

---

## 5. HRMS Schemas & Master Lookups (`KMCH_HR`)

### 5.1 Core Tables & Safe Columns

| Table | Cols | Safe Operational Columns |
| :--- | :---: | :--- |
| **`Mast_Employee`** | `128` | `iEmp_id`, `cEmp_Code`, `cSal`, `cEmp_Name`, `iSex`, `dJoin_Dt`, `iDept_id`, `iDesignation_id`, `iEmp_Cat_id`, `iemp_category_id`, `iEmployment_Type`, `ibranch_id`, `iward_id`, `cPunchCard_No`, `cPunch_Code`, `bResign_Flag`, `ihold_flg`, `bOverTime_Applicable`, `bActive`, `dProbation_Periodst`, `dProbation_PeriodEnd`, `cContract_periodSt`, `cContract_periodEnd`, `dEmp_Rejoin_dt`, `dPromotion_dt`, `dDesignation_Date`, `dRetire_date`, `bIdCardStatus`, `dCreate_dt`, `dModify_dt` *(gate DOB/personal/contact; **block** bank/PAN/Aadhaar/PF/ESI/salary/password/medical cols)* |
| **`Mast_Department`** | `14` | `iDept_id`, `cDept_Name`, `cDept_Code`, `iHOD_id`, `iGroup_id`, `iWorkingDays_Cal`, `iMin_Hrs`, `iMax_Hrs`, `bNursing_Department`, `iDept_GraceTime`, `bActive` |
| **`Mast_Designation`** | `9` | `iDesignation_id`, `cDesignation`, `iDesignation_hierarchy_Order`, `cJob_Description`, `bIncentives_Applicable`, `iOT_Applicable_X_Times`, `bActive` |
| **`Mast_Dept_Group`** | `6` | `iGroup_id`, `cGroup_Name`, `iHOD_id`, `bActive` |
| **`Mast_Branch`** | `17` | `iBranch_id`, `cBranch_Name`, `cPrint_Name`, `cShrt_Name`, `bOT_Calc_Applicable`, `bActive` |
| **`Mast_Emp_Category`** | `10` | `iEmp_Cat_id`, `iEmp_Type_id`, `cEmp_Category`, `iDefault_Shift_id`, `bActive` |
| **`Mast_Shift`** | `15` | `iShift_id`, `cShift_Desc`, `cShift_Short_Name`, `bDN_Flg`, `cDuration`, `dStart_Time`, `dEnd_Time`, `dIN_Time`, `dOut_Time`, `bActive` |
| **`Mast_Leave`** | `21` | `iLeave_id`, `cLeave_Desc`, `cShrt_Name`, `iNo_Days`, `icarry_flg`, `iyearly_leave`, `imax_leave`, `iEncash_flg`, `bLOP_Leave`, `bActive` |
| **`Emp_Leave`** | `28` | `iEmp_Leave_id`, `iEmp_id`, `iLeave_id`, `dLeave_Dt`, `dLeave_FromDt`, `dLeave_ToDt`, `bNoon_Flg`, `dApplied_Dt`, `iApproved_By`, `dApproved_Dt`, `iAuthorized_By`, `bAuthorized_Flg`, `bLeaveStatus`, `bLOP_Flg`, `dCancel_dt`, `cRemarks`, `bActive` |
| **`Emp_DutyRoster_Day`** | `18` | `iDuty_Day_id`, `iEmpDR_id`, `dDuty_Dt`, `iShift_id`, `iMonth`, `iYear`, `bDuty_Flg`, `bPresent`, `bApproved`, `bActive` |

### 5.2 Verified Live Master Values

- **Branches (`Mast_Branch`):** `1` `BRANCH 1` (`MAPIMS`), `1001` `MAPIMS` (`TVS`), `2001` `Adhiparasakthi Hospitals`
- **Employee Categories (`Mast_Emp_Category`):** `1` `Category A`, `1001` `Full time employees`
- **Leave Types (`Mast_Leave`):** `2` `LOP` (Loss of Pay), `3` `CL` (Casual Leave), `4` `SL` (Sick Leave), `5` `COF` (Comp Off), `6` `MTL` (Maternity Leave) *(plus id `1`)*
- **Active Shifts (`Mast_Shift`, `15` active):** `FS` (`First shift`, 9h), `NM1` (`8.5h`), `NM2` (`6h`), `NA2` (`8h`), `NA5` (`6h`), `NA6` (`7h`), `NG1` (`8.5h`), `NG2` (`8.5h`), `TG1` (`6h`), `TG4` (`7.5h`), `TG6` (`7h`), `NN2` (`Night`, 8h), `NG5` (`Rotational`, 12h), `TN2` (`24h`), `TN5` (`24h`)

---

## 6. Ready-to-Use Employee & Directory SQL Queries

### 6.1 Unified Employee Directory (`kmch_frontoffice` + `KMCH_HR` — Safe Columns Only)

```sql
Use kmch_frontoffice;
SELECT
  fe.iEmp_id AS fo_emp_id,
  fe.iHR_Emp_id AS hr_emp_id,
  fe.cEmpCode AS emp_code,
  fe.cEmpName AS emp_name,
  fe.cSex AS sex,
  fd.cDept_Name AS fo_department,
  fe.cDesignation AS fo_designation,
  CONVERT(varchar(10), fe.dDateOfJoining, 121) AS doj,
  fe.bActive AS fo_active,
  -- HR enrichments (when linked via iHR_Emp_id)
  hd.cDept_Name AS hr_department,
  hdg.cDesignation AS hr_designation,
  hb.cBranch_Name AS hr_branch,
  hc.cEmp_Category AS hr_category,
  he.bResign_Flag AS hr_resigned,
  he.bActive AS hr_active
FROM Mast_Employee fe
LEFT JOIN Mast_Dept fd ON fd.iDept_id = fe.iDept_id
LEFT JOIN KMCH_HR.dbo.Mast_Employee he ON he.iEmp_id = fe.iHR_Emp_id
LEFT JOIN KMCH_HR.dbo.Mast_Department hd ON hd.iDept_id = he.iDept_id
LEFT JOIN KMCH_HR.dbo.Mast_Designation hdg ON hdg.iDesignation_id = he.iDesignation_id
LEFT JOIN KMCH_HR.dbo.Mast_Branch hb ON hb.iBranch_id = he.ibranch_id
LEFT JOIN KMCH_HR.dbo.Mast_Emp_Category hc ON hc.iEmp_Cat_id = he.iEmp_Cat_id
WHERE fe.bActive = 1
ORDER BY fe.cEmpName;
```

### 6.2 Doctor Directory Linked to User Logins

```sql
Use kmch_frontoffice;
SELECT
  d.iDoc_id, d.cDocCode, d.cDocName, d.cSex, d.cDoctorType,
  d.cDesignation, md.cDept_Name AS department, d.bBlocked, d.bActive,
  u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, r.cRole_Name AS role_name, u.bActive AS user_active
FROM Mast_Doctor d
LEFT JOIN Mast_Dept md ON md.iDept_id = d.iDept_id
LEFT JOIN Mast_Users u ON u.iDoc_id = d.iDoc_id AND u.bUserType = 'D'
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
WHERE d.bActive = 1
ORDER BY d.cDocName;
```

### 6.3 Department Headcount Summary (`KMCH_HR`)

```sql
Use KMCH_HR;
SELECT
  d.iDept_id, d.cDept_Name AS department, d.cDept_Code AS dept_code,
  COUNT(e.iEmp_id) AS total_employees,
  SUM(CASE WHEN ISNULL(e.bResign_Flag, 0) = 0 AND e.bActive = 1 THEN 1 ELSE 0 END) AS active_not_resigned,
  SUM(CASE WHEN ISNULL(e.bResign_Flag, 0) = 1 THEN 1 ELSE 0 END) AS resigned_count
FROM Mast_Department d
LEFT JOIN Mast_Employee e ON e.iDept_id = d.iDept_id
WHERE d.bActive = 1
GROUP BY d.iDept_id, d.cDept_Name, d.cDept_Code
ORDER BY active_not_resigned DESC;
```

---

## 7. Ready-to-Use User Login, Role, Audit & Live Session (IP) SQL Queries

### 7.1 All Active Users With Role & Display Name (No Passwords!)

```sql
Use kmch_frontoffice;
SELECT
  u.iUser_id,
  LTRIM(RTRIM(u.cLogin)) AS login_name,
  u.bUserType AS user_type, -- 'E' = Employee, 'D' = Doctor
  COALESCE(e.cEmpName, d.cDocName, '') AS display_name,
  ISNULL(e.cEmpCode, d.cDocCode) AS staff_code,
  u.iRole_id,
  r.cRole_Name AS role_name,
  r.cHomePage AS home_page,
  u.bSuperUser,
  u.bSuperUserQB,
  u.bGlobal_User,
  u.bAuth_User,
  CONVERT(varchar(19), u.dCreate_dt, 120) AS created_dt,
  CONVERT(varchar(10), u.dLogin_ExpDate, 121) AS expiry_dt
FROM Mast_Users u
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
LEFT JOIN Mast_Employee e ON e.iEmp_id = u.iEmp_id AND u.bUserType = 'E'
LEFT JOIN Mast_Doctor d ON d.iDoc_id = u.iDoc_id AND u.bUserType = 'D'
WHERE u.bActive = 1
ORDER BY u.cLogin ASC;
```

*(Filter examples: add `AND UPPER(LTRIM(RTRIM(r.cRole_Name))) = 'ADMIN ACT'` for a specific role, `AND LOWER(u.cLogin) LIKE '%v15%'` for login pattern, or `AND u.bSuperUserQB = 1` for QueryBuilder super users.)*

### 7.2 Currently Logged-In Users & IPs (No `cSession_Id`!)

```sql
Use kmch_frontoffice;
SELECT
  l.iLog_User_id,
  l.iUser_id,
  LTRIM(RTRIM(u.cLogin)) AS login_name,
  ISNULL(r.cRole_Name, '') AS role_name,
  u.bUserType AS user_type,
  u.bActive AS user_active,
  u.bSuperUserQB,
  LTRIM(RTRIM(ISNULL(l.cIPaddress, ''))) AS ip_address,
  CONVERT(varchar(19), l.dLogin_Time, 120) AS login_time
FROM Mast_Log_User l
LEFT JOIN Mast_Users u ON u.iUser_id = l.iUser_id
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
WHERE CONVERT(date, l.dLogin_Time) = CONVERT(date, GETDATE()) -- remove to see stale rows too
ORDER BY l.dLogin_Time DESC;
```

> **Stale Session Caveat:** `Mast_Log_User` is **not** cleaned up when users close their browser without clicking Logout (rows exist back to `2023`). Filter by `dLogin_Time` (e.g., today or last N hours) to show real recent sessions.

### 7.3 Complete Single-User 360° Audit (Account + Linked Logins + Admin Edits)

```sql
-- 1. Account + employee + role + creator/updater + manager
Use kmch_frontoffice;
SELECT
  u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, u.bUserType, u.bActive,
  u.iRole_id, r.cRole_Name, r.cHomePage, r.iModule_id,
  u.iReports_to, mgr.cLogin AS reports_to_login,
  u.bSuperUser, u.bSuperUserQB, u.bGlobal_User, u.bAuth_User, u.iIsTrnPwd_Req,
  u.iUpdate_User_Id, upd.cLogin AS updated_by_login,
  CONVERT(varchar(19), u.dCreate_dt, 120) AS dCreate_dt,
  CONVERT(varchar(19), u.dUpdate_Date, 120) AS dUpdate_Date,
  CONVERT(varchar(19), u.dInActive_dt, 120) AS dInActive_dt,
  CONVERT(varchar(19), u.dLogin_ExpDate, 120) AS dLogin_ExpDate,
  e.iEmp_id, e.cEmpCode, e.cEmpName, e.cDesignation, md.cDept_Name
FROM Mast_Users u
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
LEFT JOIN Mast_Users mgr ON mgr.iUser_id = u.iReports_to
LEFT JOIN Mast_Users upd ON upd.iUser_id = u.iUpdate_User_Id
LEFT JOIN Mast_Employee e ON e.iEmp_id = u.iEmp_id
LEFT JOIN Mast_Dept md ON md.iDept_id = e.iDept_id
WHERE LOWER(LTRIM(RTRIM(u.cLogin))) = '<LOGIN>';

-- 2. All other logins belonging to the same employee
Use kmch_frontoffice;
SELECT u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, r.cRole_Name, u.bActive, u.bSuperUser, u.bSuperUserQB,
  CONVERT(varchar(19), u.dCreate_dt, 120) AS created_dt
FROM Mast_Users u
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
WHERE u.iEmp_id = <EMP_ID>
ORDER BY u.iUser_id;

-- 3. Accounts last updated by this admin user
Use kmch_frontoffice;
SELECT TOP 50 u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, u.bActive, r.cRole_Name,
  CONVERT(varchar(19), u.dUpdate_Date, 120) AS updated_dt
FROM Mast_Users u
LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
WHERE u.iUpdate_User_Id = <USER_ID>
ORDER BY u.dUpdate_Date DESC;
```

> **Note:** BB15SE does not always bump `Mast_Users.dUpdate_Date` when toggling `bActive`, so check `iUpdate_User_Id` and `Mast_users_log` when auditing status flips.

---

## 8. HR Leave, Shift, Roster & Stored Procedure Signatures

### 8.1 Verified `KMCH_HR` Stored Procedure Signatures (`sys.parameters`)

| Stored Procedure | Verified Parameters |
| :--- | :--- |
| `A00061_HR_EmployeeDetails` | `@EmpID(int), @Date(date)` |
| `Attendance_Report` | `@FromDate(date), @ToDate(date), @BranchId(int), @EmployeeId(int), @DepartmentId(int), @CategoryId(int), @ReportType(int), @UserId(int), @EmployeeStatus(int), @WageCategoryId(int), @DesignationID(int), @HODEmpId(int), @LeaveOndutyStatus(int)` |
| `DutyRoster_Report` | `@FromDate(date), @ToDate(date), @BranchId(int), @EmployeeId(int), @DepartmentId(int), @CategoryId(int), @ReportType(int), @BranchGroupId(int), @UserId(int), @WardId(int), @DesignationID(int)` |
| `Attendance_Leave_Cumulative_Report` | Same 13 parameters as `Attendance_Report` |
| `A00061_EmpLeaveStatusDisp` | `@emp_id(int), @LeaveYear(int)` |
| `A00070_PayRegister` | `@BranchID(int), @Empid(int), @MonthYear(varchar), @EmpCategory(int), @EmpType(int), @DepartmentId(int)` |

**Additional `*_QB` procedures discovered in `KMCH_HR`:**
`EmpBasicDetailList_QB`, `EmpBasicDetailJoinerList_QB`, `SP_NewJoinerResigner_QB`, `LeaveBalanceReport_QB`, `sp_qb_Leave_Not_approved`, `SP_ELLeaveReport_QB`, `QB_DutyRoster_Report`, `SP_QB_Absenteeism_report`, `SP_QB_All_Punches_In_A_Day`, `QB_EMP_ATT_MODIFY_RPT_new`, `Sp_Qb_Rpt_EmployeeTraining`, `EmpDeduction_QB`, `QB_SalaryHoldReport`, `ATM_Bank_Statement_QB` *(strictly RBAC-lock payroll/bank SPs!)*.

---

## 9. Ready-to-Use Backend Code (Node.js, Python, cURL)

### 9.1 Node.js (`hrmsUserClient.js` — ESM, Node 20+)

```javascript
import axios from 'axios';

const BASE_URL = (process.env.EMR_BASE_URL || 'https://emr.mapims.edu.in/BB15SE').replace(/\/+$/, '');
const QB_URL = `${BASE_URL}/QueryBuilder/wsQueryBuilder.asmx/Getdataset1`;
const TIMEOUT_MS = Number(process.env.HIS_TIMEOUT_MS || 60_000);

const safeToken = (v) => String(v ?? '').replace(/[^a-zA-Z0-9_. -]/g, '').trim().slice(0, 60);

async function runQuery(strQuery) {
  const { data } = await axios.post(
    QB_URL,
    { strCon: 'BB_CONSTR', strQuery },
    { headers: { 'Content-Type': 'application/json; charset=UTF-8' }, timeout: TIMEOUT_MS },
  );
  const raw = data?.d;
  const parsed = typeof raw === 'string' && raw.trim() ? JSON.parse(raw) : raw;
  return Array.isArray(parsed) ? parsed : [];
}

// 1. Unified Employee Directory (safe columns only)
export const getEmployees = ({ activeOnly = true } = {}) => runQuery(`
  Use kmch_frontoffice;
  SELECT fe.iEmp_id AS fo_emp_id, fe.iHR_Emp_id AS hr_emp_id, fe.cEmpCode AS emp_code,
    fe.cEmpName AS emp_name, fe.cSex AS sex, fd.cDept_Name AS fo_department,
    fe.cDesignation AS fo_designation, CONVERT(varchar(10), fe.dDateOfJoining, 121) AS doj,
    hd.cDept_Name AS hr_department, hdg.cDesignation AS hr_designation,
    hb.cBranch_Name AS hr_branch, he.bResign_Flag AS hr_resigned, fe.bActive
  FROM Mast_Employee fe
  LEFT JOIN Mast_Dept fd ON fd.iDept_id = fe.iDept_id
  LEFT JOIN KMCH_HR.dbo.Mast_Employee he ON he.iEmp_id = fe.iHR_Emp_id
  LEFT JOIN KMCH_HR.dbo.Mast_Department hd ON hd.iDept_id = he.iDept_id
  LEFT JOIN KMCH_HR.dbo.Mast_Designation hdg ON hdg.iDesignation_id = he.iDesignation_id
  LEFT JOIN KMCH_HR.dbo.Mast_Branch hb ON hb.iBranch_id = he.ibranch_id
  ${activeOnly ? 'WHERE fe.bActive = 1' : ''}
  ORDER BY fe.cEmpName;
`);

// 2. User Login List (explicit non-secret columns only — zero passwords!)
export const getUsers = ({ activeOnly = true, role = '', search = '' } = {}) => {
  const filters = [];
  if (activeOnly) filters.push('u.bActive = 1');
  if (role) filters.push(`UPPER(LTRIM(RTRIM(r.cRole_Name))) = '${safeToken(role).toUpperCase()}'`);
  if (search) filters.push(`LOWER(u.cLogin) LIKE '%${safeToken(search).toLowerCase()}%'`);
  const where = filters.length ? `WHERE ${filters.join(' AND ')}` : '';
  return runQuery(`
    Use kmch_frontoffice;
    SELECT u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, u.bUserType,
      COALESCE(e.cEmpName, d.cDocName, '') AS display_name,
      u.iRole_id, r.cRole_Name AS role_name, u.bSuperUser, u.bSuperUserQB,
      u.bActive, CONVERT(varchar(19), u.dCreate_dt, 120) AS created_dt
    FROM Mast_Users u
    LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
    LEFT JOIN Mast_Employee e ON e.iEmp_id = u.iEmp_id AND u.bUserType = 'E'
    LEFT JOIN Mast_Doctor d ON d.iDoc_id = u.iDoc_id AND u.bUserType = 'D'
    ${where}
    ORDER BY u.cLogin ASC;
  `);
};

// 3. Currently Logged-In Users & IPs (strictly excludes cSession_Id)
export const getLoggedInToday = () => runQuery(`
  Use kmch_frontoffice;
  SELECT l.iLog_User_id, l.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name,
    ISNULL(r.cRole_Name, '') AS role_name, u.bActive,
    LTRIM(RTRIM(ISNULL(l.cIPaddress, ''))) AS ip_address,
    CONVERT(varchar(19), l.dLogin_Time, 120) AS login_time
  FROM Mast_Log_User l
  LEFT JOIN Mast_Users u ON u.iUser_id = l.iUser_id
  LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id
  WHERE CONVERT(date, l.dLogin_Time) = CONVERT(date, GETDATE())
  ORDER BY l.dLogin_Time DESC;
`);
```

### 9.2 Python 3 & cURL Quick Test

```python
import json, urllib.request

QB_URL = "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1"

def his_query(sql: str, timeout: int = 30):
    body = json.dumps({"strCon": "BB_CONSTR", "strQuery": sql}).encode("utf-8")
    req = urllib.request.Request(QB_URL, data=body, headers={"Content-Type": "application/json; charset=UTF-8"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        d = json.loads(resp.read().decode("utf-8")).get("d", "[]")
        return json.loads(d) if isinstance(d, str) else d

print("Roles:", his_query("Use kmch_frontoffice; SELECT COUNT(*) AS active_roles FROM Mast_Role WHERE bActive=1"))
```

```bash
curl -sS -X POST "https://emr.mapims.edu.in/BB15SE/QueryBuilder/wsQueryBuilder.asmx/Getdataset1" \
  -H "Content-Type: application/json; charset=UTF-8" \
  -d '{"strCon":"BB_CONSTR","strQuery":"Use KMCH_HR; SELECT COUNT(*) AS total_hr_emp FROM Mast_Employee"}'
```

---

## 10. Recommended Website REST API & `.env.example`

| Website Endpoint | Backing Source | Required Role |
| :--- | :--- | :--- |
| `GET /api/hrms/employees?activeOnly=true` | `kmch_frontoffice.Mast_Employee` + `KMCH_HR` | HR / Admin |
| `GET /api/hrms/doctors?activeOnly=true` | `Mast_Doctor` + `Mast_Users` | Authenticated |
| `GET /api/hrms/departments\|designations\|shifts\|leaves\|branches` | `KMCH_HR` master tables | Authenticated |
| `GET /api/users?activeOnly=true&role=&search=` | `Mast_Users` + `Mast_Role` *(no secrets)* | Admin |
| `GET /api/users/:login` | Full 360° profile + linked logins + edits | Admin |
| `GET /api/users/sessions/today` | `Mast_Log_User` *(no `cSession_Id`)* | Super Admin |
| `GET /api/users/roles` | `Mast_Role` | Admin |

```env
EMR_BASE_URL=https://emr.mapims.edu.in/BB15SE
HIS_TIMEOUT_MS=60000
```

---

## 11. Security, Privacy & Read-Only Guardrails

- **Backend proxy + RBAC mandatory:** Never expose `wsQueryBuilder.asmx`, user lists, or IP sessions to unauthenticated users or browser JS.
- **Explicit column allowlists only:** Never run `SELECT *` on HR/user/doctor/session tables — enforce the Section 3 blocklist in code reviews and SQL guards.
- **Never commit exports:** Do not commit user CSVs, employee directories, or session logs to Git.
- **Read-only SQL guard & input validation:** Block all DML/DDL keywords (`INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`, `TRUNCATE`, `CREATE`, `MERGE`, `GRANT`, `REVOKE`) and sanitize all string/date/integer filters.
- **Audit logging:** Log every admin query against employee/user/session endpoints (who requested what and when).

---

## 12. Live Verification Snapshot (2026-12-29) & Troubleshooting

### Verified Non-PHI Counts (2026-12-29)

- **FrontOffice (`kmch_frontoffice`):** `Mast_Employee`: `2,264` total (`2,147` active, `857` linked to HR with `855` matched in `KMCH_HR`) | `Mast_Doctor`: `665` (`640` active) | `Mast_Users`: `2,012` (`1,267` active; `1,694` `E`, `318` `D`; `393` active `bSuperUserQB=1`) | `Mast_Role`: `301` (`298` active) | `Mast_Log_User`: `787` total (`178` today).
- **HRMS (`KMCH_HR`):** `Mast_Employee`: `1,911` (`1,911` `bActive=1` — check `bResign_Flag` too) | `Mast_Department`: `104` | `Mast_Designation`: `157` | `Mast_Shift`: `15` active | `Mast_Branch`: `3` | `Mast_Emp_Category`: `2` | `MIS_Category_Datewise_Entry`: `69,072` (latest `2026-12-28`) | `Emp_Leave`: `4,057` (historical, latest `2025-04-03`) | `Emp_DutyRoster_Day`: `93` (historical, latest `2025-04-30`) | `Emp_Attendance`, `A00061_Emp_Salary`, `A00061_Emp_Earning_Salary`: `0` rows.

### Common Gotchas & Fixes

| Symptom | Cause | Fix |
| :--- | :--- | :--- |
| `Mast_Employee` column mismatch (`cEmpName` vs `cEmp_Name`) | Different naming in FO vs HR | `kmch_frontoffice` uses `cEmpName`/`cEmpCode`; `KMCH_HR` uses `cEmp_Name`/`cEmp_Code` |
| `Mast_Company_User_Rights` returns 0 on `iUser_id` | `iUser_id` is creator, not target user | Filter `iComp_User_Id = <TARGET_USER_ID>` |
| `Mast_User_Module_Mapping` returns 0 on `iUser_id` | Different FK column name | Filter `iLogin_User_id = <TARGET_USER_ID>` |
| `Mast_Log_User` shows logins from 2023/2024 | Stale rows from un-logged-out browsers | Filter `CONVERT(date, dLogin_Time) = CONVERT(date, GETDATE())` (or last N hours) |
| `Emp_Attendance` / `A00061_Emp_Salary` return `0` | Unused/externalized payroll & attendance | Check `MIS_Category_Datewise_Entry` (live) and confirm external biometric/payroll system |
| `dUpdate_Date` looks older than recent status flip | BB15SE may not update `dUpdate_Date` on deactivation | Cross-check `iUpdate_User_Id` and `Mast_users_log` |

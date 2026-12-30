//! Read-only HRMS / User-Admin access layer for the Melma assistant.
//!
//! Uses strictly explicit column allowlists from the HRMS integration guide.
//! Never selects passwords, session tokens, digital signatures, bank/tax/government
//! IDs, salary columns, medical history, address/contact tables, or photo BLOBs.

use serde_json::{json, Value};

use crate::{
    error::AppResult,
    his::{
        guard::{assert_iso_date, sanitize_sql_text}, json_i64, json_str, service::HisService, ist_today,
    },
};

fn clean_opt(v: Option<&str>) -> Option<String> {
    v.map(|s| sanitize_sql_text(s, 60)).filter(|s| !s.is_empty())
}

impl HisService {
    /// Single-row workforce and identity overview across FrontOffice and HRMS.
    pub async fn hrms_workforce_overview(&self) -> AppResult<Value> {
        let sql = "Use kmch_frontoffice; SELECT \
            (SELECT COUNT(*) FROM Mast_Employee) AS fo_employees_total, \
            (SELECT COUNT(*) FROM Mast_Employee WHERE bActive = 1) AS fo_employees_active, \
            (SELECT COUNT(*) FROM Mast_Employee WHERE iHR_Emp_id IS NOT NULL) AS fo_employees_linked_hr, \
            (SELECT COUNT(*) FROM Mast_Employee fe WHERE fe.iHR_Emp_id IS NOT NULL AND EXISTS (SELECT 1 FROM KMCH_HR.dbo.Mast_Employee he WHERE he.iEmp_id = fe.iHR_Emp_id)) AS fo_employees_hr_matched, \
            (SELECT COUNT(*) FROM Mast_Doctor) AS fo_doctors_total, \
            (SELECT COUNT(*) FROM Mast_Doctor WHERE bActive = 1) AS fo_doctors_active, \
            (SELECT COUNT(*) FROM Mast_Users) AS fo_users_total, \
            (SELECT COUNT(*) FROM Mast_Users WHERE bActive = 1) AS fo_users_active, \
            (SELECT COUNT(*) FROM Mast_Users WHERE bActive = 1 AND bUserType = 'E') AS fo_active_employee_users, \
            (SELECT COUNT(*) FROM Mast_Users WHERE bActive = 1 AND bUserType = 'D') AS fo_active_doctor_users, \
            (SELECT COUNT(*) FROM Mast_Users WHERE bActive = 1 AND bSuperUserQB = 1) AS fo_active_qb_superusers, \
            (SELECT COUNT(*) FROM Mast_Role) AS fo_roles_total, \
            (SELECT COUNT(*) FROM Mast_Role WHERE bActive = 1) AS fo_roles_active, \
            (SELECT COUNT(*) FROM Mast_Log_User) AS fo_login_log_rows_total, \
            (SELECT COUNT(*) FROM Mast_Log_User WHERE CONVERT(date, dLogin_Time) = CONVERT(date, GETDATE())) AS fo_logged_in_today_rows, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Employee) AS hr_employees_total, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Employee WHERE bActive = 1) AS hr_employees_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Employee WHERE bActive = 1 AND ISNULL(bResign_Flag, 0) = 0) AS hr_employees_active_not_resigned, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Employee WHERE ISNULL(bResign_Flag, 0) = 1) AS hr_employees_resigned, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Department WHERE bActive = 1) AS hr_departments_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Designation WHERE bActive = 1) AS hr_designations_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Shift WHERE bActive = 1) AS hr_shifts_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Branch WHERE bActive = 1) AS hr_branches_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Emp_Category WHERE bActive = 1) AS hr_categories_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Mast_Leave WHERE bActive = 1) AS hr_leave_types_active, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Emp_Leave) AS hr_leave_rows, \
            (SELECT CONVERT(varchar(10), MAX(dLeave_Dt), 121) FROM KMCH_HR.dbo.Emp_Leave) AS hr_leave_latest_date, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Emp_DutyRoster_Day) AS hr_roster_day_rows, \
            (SELECT CONVERT(varchar(10), MAX(dDuty_Dt), 121) FROM KMCH_HR.dbo.Emp_DutyRoster_Day) AS hr_roster_latest_date, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.Emp_Attendance) AS hr_attendance_rows, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.A00061_Emp_Salary) AS hr_salary_rows, \
            (SELECT COUNT(*) FROM KMCH_HR.dbo.MIS_Category_Datewise_Entry) AS hr_mis_category_entry_rows";
        let rows = self.client.run_query(sql).await?;
        Ok(rows.into_iter().next().unwrap_or_else(|| json!({})))
    }

    /// Department headcount summary from HRMS Mast_Department + Mast_Employee.
    pub async fn hrms_department_headcount(&self, department: Option<&str>) -> AppResult<Vec<Value>> {
        let dept_sql = clean_opt(department)
            .map(|d| format!(" AND d.cDept_Name LIKE '%{d}%'"))
            .unwrap_or_default();
        let sql = format!(
            "Use KMCH_HR; SELECT d.iDept_id, d.cDept_Name AS department, d.cDept_Code AS dept_code, \
             COUNT(e.iEmp_id) AS total_employees, \
             SUM(CASE WHEN ISNULL(e.bResign_Flag, 0) = 0 AND e.bActive = 1 THEN 1 ELSE 0 END) AS active_not_resigned, \
             SUM(CASE WHEN ISNULL(e.bResign_Flag, 0) = 1 THEN 1 ELSE 0 END) AS resigned_count \
             FROM Mast_Department d \
             LEFT JOIN Mast_Employee e ON e.iDept_id = d.iDept_id \
             WHERE d.bActive = 1{dept_sql} \
             GROUP BY d.iDept_id, d.cDept_Name, d.cDept_Code \
             ORDER BY active_not_resigned DESC, total_employees DESC"
        );
        self.client.run_query(&sql).await
    }

    /// Unified FrontOffice + KMCH_HR employee directory (safe columns only).
    pub async fn hrms_employee_directory(
        &self,
        search: Option<&str>,
        department: Option<&str>,
        hr_department: Option<&str>,
        branch: Option<&str>,
        active_only: bool,
        linked_only: bool,
        limit: usize,
    ) -> AppResult<(Vec<Value>, bool)> {
        let mut filters = String::new();
        if active_only {
            filters.push_str(" AND fe.bActive = 1");
        }
        if linked_only {
            filters.push_str(" AND fe.iHR_Emp_id IS NOT NULL AND he.iEmp_id IS NOT NULL");
        }
        if let Some(s) = clean_opt(search) {
            filters.push_str(&format!(
                " AND (fe.cEmpName LIKE '%{s}%' OR fe.cEmpCode LIKE '%{s}%')"
            ));
        }
        if let Some(d) = clean_opt(department) {
            filters.push_str(&format!(" AND fd.cDept_Name LIKE '%{d}%'"));
        }
        if let Some(d) = clean_opt(hr_department) {
            filters.push_str(&format!(" AND hd.cDept_Name LIKE '%{d}%'"));
        }
        if let Some(b) = clean_opt(branch) {
            filters.push_str(&format!(" AND hb.cBranch_Name LIKE '%{b}%'"));
        }
        let fetch = limit + 1;
        let sql = format!(
            "Use kmch_frontoffice; SELECT TOP {fetch} \
             fe.iEmp_id AS fo_emp_id, fe.iHR_Emp_id AS hr_emp_id, fe.cEmpCode AS emp_code, \
             fe.cEmpName AS emp_name, fe.cSex AS sex, fd.cDept_Name AS fo_department, \
             fe.cDesignation AS fo_designation, CONVERT(varchar(10), fe.dDateOfJoining, 121) AS doj, \
             fe.bActive AS fo_active, hd.cDept_Name AS hr_department, \
             hdg.cDesignation AS hr_designation, hb.cBranch_Name AS hr_branch, \
             hc.cEmp_Category AS hr_category, he.bResign_Flag AS hr_resigned, he.bActive AS hr_active \
             FROM Mast_Employee fe \
             LEFT JOIN Mast_Dept fd ON fd.iDept_id = fe.iDept_id \
             LEFT JOIN KMCH_HR.dbo.Mast_Employee he ON he.iEmp_id = fe.iHR_Emp_id \
             LEFT JOIN KMCH_HR.dbo.Mast_Department hd ON hd.iDept_id = he.iDept_id \
             LEFT JOIN KMCH_HR.dbo.Mast_Designation hdg ON hdg.iDesignation_id = he.iDesignation_id \
             LEFT JOIN KMCH_HR.dbo.Mast_Branch hb ON hb.iBranch_id = he.ibranch_id \
             LEFT JOIN KMCH_HR.dbo.Mast_Emp_Category hc ON hc.iEmp_Cat_id = he.iEmp_Cat_id \
             WHERE 1=1{filters} ORDER BY fe.cEmpName"
        );
        let mut rows = self.client.run_query(&sql).await?;
        let truncated = rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        Ok((rows, truncated))
    }

    /// Doctor directory with linked user logins (safe columns only).
    pub async fn hrms_doctor_directory(
        &self,
        search: Option<&str>,
        department: Option<&str>,
        active_only: bool,
        limit: usize,
    ) -> AppResult<(Vec<Value>, bool)> {
        let mut filters = String::new();
        if active_only {
            filters.push_str(" AND d.bActive = 1");
        }
        if let Some(s) = clean_opt(search) {
            filters.push_str(&format!(
                " AND (d.cDocName LIKE '%{s}%' OR d.cDocCode LIKE '%{s}%')"
            ));
        }
        if let Some(d) = clean_opt(department) {
            filters.push_str(&format!(" AND md.cDept_Name LIKE '%{d}%'"));
        }
        let fetch = limit + 1;
        let sql = format!(
            "Use kmch_frontoffice; SELECT TOP {fetch} \
             d.iDoc_id, d.cDocCode AS doc_code, d.cDocName AS doctor_name, d.cSex AS sex, \
             d.cDoctorType AS doctor_type, d.cDesignation AS designation, \
             md.cDept_Name AS department, d.bBlocked AS blocked, d.bActive AS doctor_active, \
             u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, r.cRole_Name AS role_name, \
             u.bActive AS user_active \
             FROM Mast_Doctor d \
             LEFT JOIN Mast_Dept md ON md.iDept_id = d.iDept_id \
             LEFT JOIN Mast_Users u ON u.iDoc_id = d.iDoc_id AND u.bUserType = 'D' \
             LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id \
             WHERE 1=1{filters} ORDER BY d.cDocName"
        );
        let mut rows = self.client.run_query(&sql).await?;
        let truncated = rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        Ok((rows, truncated))
    }

    /// HRMS / FrontOffice master lookups: branches, categories, shifts, leave types,
    /// designations, departments and roles.
    pub async fn hrms_masters(&self, kind: Option<&str>) -> AppResult<Value> {
        let k = kind.unwrap_or("all").trim().to_ascii_lowercase();
        let all = k.is_empty() || k == "all";
        let want = |name: &str| all || k == name;

        let branches_sql = "Use KMCH_HR; SELECT iBranch_id, cBranch_Name, cPrint_Name, cShrt_Name, bOT_Calc_Applicable, bActive FROM Mast_Branch WHERE bActive = 1 ORDER BY cBranch_Name";
        let categories_sql = "Use KMCH_HR; SELECT iEmp_Cat_id, iEmp_Type_id, cEmp_Category, iDefault_Shift_id, bActive FROM Mast_Emp_Category WHERE bActive = 1 ORDER BY cEmp_Category";
        let shifts_sql = "Use KMCH_HR; SELECT iShift_id, cShift_Desc, cShift_Short_Name, bDN_Flg, cDuration, CONVERT(varchar(5), dStart_Time, 108) AS start_time, CONVERT(varchar(5), dEnd_Time, 108) AS end_time, bActive FROM Mast_Shift WHERE bActive = 1 ORDER BY cShift_Desc";
        let leaves_sql = "Use KMCH_HR; SELECT iLeave_id, cLeave_Desc, cShrt_Name, iNo_Days, icarry_flg, iyearly_leave, imax_leave, iEncash_flg, bLOP_Leave, bActive FROM Mast_Leave WHERE bActive = 1 ORDER BY cLeave_Desc";
        let designations_sql = "Use KMCH_HR; SELECT TOP 250 iDesignation_id, cDesignation, iDesignation_hierarchy_Order, bIncentives_Applicable, iOT_Applicable_X_Times, bActive FROM Mast_Designation WHERE bActive = 1 ORDER BY cDesignation";
        let departments_sql = "Use KMCH_HR; SELECT iDept_id, cDept_Name, cDept_Code, iHOD_id, iGroup_id, iWorkingDays_Cal, iMin_Hrs, iMax_Hrs, bNursing_Department, bActive FROM Mast_Department WHERE bActive = 1 ORDER BY cDept_Name";
        let roles_sql = "Use kmch_frontoffice; SELECT TOP 350 iRole_id, cRole_Name, cHomePage, iModule_id, iHomeMenu_id, bActive, bBlocked, bIsPublic FROM Mast_Role WHERE bActive = 1 ORDER BY cRole_Name";

        let (branches, categories, shifts, leaves, designations, departments, roles) = tokio::join!(
            async { if want("branches") || want("branch") { self.client.run_query(branches_sql).await } else { Ok(Vec::new()) } },
            async { if want("categories") || want("category") { self.client.run_query(categories_sql).await } else { Ok(Vec::new()) } },
            async { if want("shifts") || want("shift") { self.client.run_query(shifts_sql).await } else { Ok(Vec::new()) } },
            async { if want("leaves") || want("leave") || want("leave_types") { self.client.run_query(leaves_sql).await } else { Ok(Vec::new()) } },
            async { if want("designations") || want("designation") { self.client.run_query(designations_sql).await } else { Ok(Vec::new()) } },
            async { if want("departments") || want("department") { self.client.run_query(departments_sql).await } else { Ok(Vec::new()) } },
            async { if want("roles") || want("role") { self.client.run_query(roles_sql).await } else { Ok(Vec::new()) } },
        );

        let mut out = serde_json::Map::new();
        if want("branches") || want("branch") { out.insert("branches".into(), json!(branches?)); }
        if want("categories") || want("category") { out.insert("categories".into(), json!(categories?)); }
        if want("shifts") || want("shift") { out.insert("shifts".into(), json!(shifts?)); }
        if want("leaves") || want("leave") || want("leave_types") { out.insert("leave_types".into(), json!(leaves?)); }
        if want("designations") || want("designation") { out.insert("designations".into(), json!(designations?)); }
        if want("departments") || want("department") { out.insert("departments".into(), json!(departments?)); }
        if want("roles") || want("role") { out.insert("roles".into(), json!(roles?)); }
        Ok(Value::Object(out))
    }

    /// User login accounts with role and display name (no secret columns).
    pub async fn hrms_user_accounts(
        &self,
        search: Option<&str>,
        role: Option<&str>,
        user_type: Option<&str>,
        active_only: bool,
        superuser_qb: bool,
        limit: usize,
    ) -> AppResult<(Vec<Value>, bool)> {
        let mut filters = String::new();
        if active_only {
            filters.push_str(" AND u.bActive = 1");
        }
        if superuser_qb {
            filters.push_str(" AND u.bSuperUserQB = 1");
        }
        if let Some(s) = clean_opt(search) {
            let lower = s.to_ascii_lowercase();
            filters.push_str(&format!(
                " AND (LOWER(u.cLogin) LIKE '%{lower}%' OR LOWER(ISNULL(e.cEmpName, d.cDocName, '')) LIKE '%{lower}%' OR LOWER(ISNULL(e.cEmpCode, d.cDocCode, '')) LIKE '%{lower}%')"
            ));
        }
        if let Some(r) = clean_opt(role) {
            let upper = r.to_ascii_uppercase();
            filters.push_str(&format!(" AND UPPER(LTRIM(RTRIM(r.cRole_Name))) LIKE '%{upper}%'"));
        }
        if let Some(t) = clean_opt(user_type) {
            let upper = t.to_ascii_uppercase();
            if upper == "E" || upper == "D" {
                filters.push_str(&format!(" AND u.bUserType = '{upper}'"));
            }
        }
        let fetch = limit + 1;
        let sql = format!(
            "Use kmch_frontoffice; SELECT TOP {fetch} \
             u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, u.bUserType AS user_type, \
             COALESCE(e.cEmpName, d.cDocName, '') AS display_name, \
             ISNULL(e.cEmpCode, d.cDocCode) AS staff_code, \
             u.iRole_id, r.cRole_Name AS role_name, r.cHomePage AS home_page, \
             u.bSuperUser, u.bSuperUserQB, u.bGlobal_User, u.bAuth_User, u.bActive, \
             CONVERT(varchar(19), u.dCreate_dt, 120) AS created_dt, \
             CONVERT(varchar(10), u.dLogin_ExpDate, 121) AS expiry_dt \
             FROM Mast_Users u \
             LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id \
             LEFT JOIN Mast_Employee e ON e.iEmp_id = u.iEmp_id AND u.bUserType = 'E' \
             LEFT JOIN Mast_Doctor d ON d.iDoc_id = u.iDoc_id AND u.bUserType = 'D' \
             WHERE 1=1{filters} ORDER BY u.cLogin ASC"
        );
        let mut rows = self.client.run_query(&sql).await?;
        let truncated = rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        Ok((rows, truncated))
    }

    /// Complete single-user 360 audit (account, linked logins, modules, company rights,
    /// department access, and accounts last edited by this user).
    pub async fn hrms_user_360(&self, login: &str) -> AppResult<Option<Value>> {
        let clean = sanitize_sql_text(login, 60).to_ascii_lowercase();
        if clean.is_empty() {
            return Ok(None);
        }
        let account_sql = format!(
            "Use kmch_frontoffice; SELECT TOP 1 \
             u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, u.bUserType AS user_type, u.bActive AS user_active, \
             u.iRole_id, r.cRole_Name AS role_name, r.cHomePage AS home_page, r.iModule_id AS role_module_id, \
             u.iReports_to, mgr.cLogin AS reports_to_login, \
             u.bSuperUser, u.bSuperUserQB, u.bGlobal_User, u.bAuth_User, u.iIsTrnPwd_Req AS trn_pwd_required, \
             u.iUpdate_User_Id, upd.cLogin AS updated_by_login, \
             CONVERT(varchar(19), u.dCreate_dt, 120) AS created_dt, \
             CONVERT(varchar(19), u.dUpdate_Date, 120) AS updated_dt, \
             CONVERT(varchar(19), u.dInActive_dt, 120) AS inactive_dt, \
             CONVERT(varchar(19), u.dLogin_ExpDate, 120) AS login_expiry_dt, \
             u.iEmp_id, e.cEmpCode AS emp_code, e.cEmpName AS emp_name, e.cDesignation AS emp_designation, md.cDept_Name AS emp_department \
             FROM Mast_Users u \
             LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id \
             LEFT JOIN Mast_Users mgr ON mgr.iUser_id = u.iReports_to \
             LEFT JOIN Mast_Users upd ON upd.iUser_id = u.iUpdate_User_Id \
             LEFT JOIN Mast_Employee e ON e.iEmp_id = u.iEmp_id \
             LEFT JOIN Mast_Dept md ON md.iDept_id = e.iDept_id \
             WHERE LOWER(LTRIM(RTRIM(u.cLogin))) = '{clean}'"
        );
        let rows = self.client.run_query(&account_sql).await?;
        let Some(account) = rows.into_iter().next() else {
            return Ok(None);
        };
        let user_id = json_i64(&account, &["iUser_id"]);
        if user_id <= 0 {
            return Ok(None);
        }
        let emp_id = json_i64(&account, &["iEmp_id"]);

        let other_logins_sql = if emp_id > 0 {
            format!(
                "Use kmch_frontoffice; SELECT u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, r.cRole_Name AS role_name, \
                 u.bActive, u.bSuperUser, u.bSuperUserQB, CONVERT(varchar(19), u.dCreate_dt, 120) AS created_dt \
                 FROM Mast_Users u LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id \
                 WHERE u.iEmp_id = {emp_id} ORDER BY u.iUser_id"
            )
        } else {
            String::new()
        };
        let modules_sql = format!(
            "Use kmch_frontoffice; SELECT iMast_User_Module_Mapping_id, iModule_id, bActive, CONVERT(varchar(19), dCreate_dt, 120) AS created_dt \
             FROM Mast_User_Module_Mapping WHERE iLogin_User_id = {user_id} ORDER BY iModule_id"
        );
        let rights_sql = format!(
            "Use kmch_frontoffice; SELECT iCompany_User_Rights_ID, iCompany_id, iDef_Company_id, bActive, CONVERT(varchar(19), dCreate_Dt, 120) AS created_dt \
             FROM Mast_Company_User_Rights WHERE iComp_User_Id = {user_id} ORDER BY iCompany_id"
        );
        let access_sql = format!(
            "Use kmch_frontoffice; SELECT iUser_CompAccess_id, iCompany_id, iDefault_Company_id, iMenu_Id, bActive, CONVERT(varchar(19), dCreate_dt, 120) AS created_dt \
             FROM Mast_User_CompAccess WHERE iUser_id = {user_id} ORDER BY iCompany_id, iMenu_Id"
        );
        let depts_sql = format!(
            "Use kmch_frontoffice; SELECT iUser_Dept_id, iDept_id, bActive, CONVERT(varchar(19), dCreate_dt, 120) AS created_dt \
             FROM Mast_User_Dept WHERE iUser_id = {user_id} ORDER BY iDept_id"
        );
        let edited_sql = format!(
            "Use kmch_frontoffice; SELECT TOP 51 u.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, u.bActive, r.cRole_Name AS role_name, \
             CONVERT(varchar(19), u.dUpdate_Date, 120) AS updated_dt \
             FROM Mast_Users u LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id \
             WHERE u.iUpdate_User_Id = {user_id} ORDER BY u.dUpdate_Date DESC"
        );

        let (other_logins, modules, rights, access, depts, edited) = tokio::join!(
            async { if other_logins_sql.is_empty() { Ok(Vec::new()) } else { self.client.run_query(&other_logins_sql).await } },
            self.client.run_query(&modules_sql),
            self.client.run_query(&rights_sql),
            self.client.run_query(&access_sql),
            self.client.run_query(&depts_sql),
            self.client.run_query(&edited_sql),
        );

        let mut edited_rows = edited.unwrap_or_default();
        let edited_truncated = edited_rows.len() > 50;
        if edited_truncated {
            edited_rows.truncate(50);
        }

        Ok(Some(json!({
            "account": account,
            "other_logins_same_employee": other_logins.unwrap_or_default(),
            "module_mappings": modules.unwrap_or_default(),
            "company_rights": rights.unwrap_or_default(),
            "company_access": access.unwrap_or_default(),
            "department_mappings": depts.unwrap_or_default(),
            "accounts_last_updated_by_this_user": edited_rows,
            "accounts_last_updated_truncated": edited_truncated,
            "note": "Status toggles may not bump the last updated date. Cross-check the last updated by user and the account audit trail for status changes."
        })))
    }

    /// Today's (or recent) login session rows with IP address, never selecting cSession_Id.
    pub async fn hrms_active_sessions(
        &self,
        date: Option<&str>,
        hours: Option<i64>,
        login: Option<&str>,
        role: Option<&str>,
        limit: usize,
    ) -> AppResult<(Vec<Value>, Value)> {
        let mut time_filter = if let Some(h) = hours.filter(|h| *h > 0 && *h <= 24 * 366) {
            format!("l.dLogin_Time >= DATEADD(hour, -{h}, GETDATE())")
        } else if let Some(d) = date {
            let iso = assert_iso_date(d)?;
            format!(
                "CONVERT(date, l.dLogin_Time) = CONVERT(date, '{}')",
                iso.format("%Y-%m-%d")
            )
        } else {
            "CONVERT(date, l.dLogin_Time) = CONVERT(date, GETDATE())".to_string()
        };
        if let Some(l) = clean_opt(login) {
            let lower = l.to_ascii_lowercase();
            time_filter.push_str(&format!(" AND LOWER(LTRIM(RTRIM(u.cLogin))) LIKE '%{lower}%'"));
        }
        if let Some(r) = clean_opt(role) {
            let upper = r.to_ascii_uppercase();
            time_filter.push_str(&format!(" AND UPPER(LTRIM(RTRIM(ISNULL(r.cRole_Name, '')))) LIKE '%{upper}%'"));
        }
        let fetch = limit + 1;
        let sql = format!(
            "Use kmch_frontoffice; SELECT TOP {fetch} \
             l.iLog_User_id, l.iUser_id, LTRIM(RTRIM(u.cLogin)) AS login_name, \
             ISNULL(r.cRole_Name, '') AS role_name, u.bUserType AS user_type, u.bActive AS user_active, \
             u.bSuperUserQB, LTRIM(RTRIM(ISNULL(l.cIPaddress, ''))) AS ip_address, \
             CONVERT(varchar(19), l.dLogin_Time, 120) AS login_time \
             FROM Mast_Log_User l \
             LEFT JOIN Mast_Users u ON u.iUser_id = l.iUser_id \
             LEFT JOIN Mast_Role r ON r.iRole_id = u.iRole_id \
             WHERE {time_filter} ORDER BY l.dLogin_Time DESC"
        );
        let mut rows = self.client.run_query(&sql).await?;
        let truncated = rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        let summary_sql = "Use kmch_frontoffice; SELECT \
            (SELECT COUNT(*) FROM Mast_Log_User) AS total_log_rows, \
            (SELECT COUNT(*) FROM Mast_Log_User WHERE CONVERT(date, dLogin_Time) = CONVERT(date, GETDATE())) AS logged_today_rows, \
            (SELECT COUNT(*) FROM Mast_Log_User WHERE CONVERT(date, dLogin_Time) <> CONVERT(date, GETDATE())) AS other_day_rows, \
            (SELECT CONVERT(varchar(10), MIN(dLogin_Time), 121) FROM Mast_Log_User) AS earliest_login_date, \
            (SELECT CONVERT(varchar(10), MAX(dLogin_Time), 121) FROM Mast_Log_User) AS latest_login_date";
        let mut summary = self
            .client
            .run_query(summary_sql)
            .await
            .ok()
            .and_then(|r| r.into_iter().next())
            .unwrap_or_else(|| json!({}));
        if let Some(obj) = summary.as_object_mut() {
            obj.insert("truncated".into(), json!(truncated));
            obj.insert("showing".into(), json!(rows.len()));
        }
        Ok((rows, summary))
    }

    /// Historical HRMS leave records (Emp_Leave is not currently updated).
    pub async fn hrms_leave_records(
        &self,
        employee: Option<&str>,
        leave_type: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
        limit: usize,
    ) -> AppResult<(Vec<Value>, Value)> {
        let mut filters = String::new();
        if let Some(e) = clean_opt(employee) {
            filters.push_str(&format!(
                " AND (e.cEmp_Name LIKE '%{e}%' OR e.cEmp_Code LIKE '%{e}%')"
            ));
        }
        if let Some(t) = clean_opt(leave_type) {
            filters.push_str(&format!(
                " AND (lt.cLeave_Desc LIKE '%{t}%' OR lt.cShrt_Name LIKE '%{t}%')"
            ));
        }
        let from_d = from.map(assert_iso_date).transpose()?;
        let to_d = to.map(assert_iso_date).transpose()?;
        if let (Some(fd), Some(td)) = (from_d, to_d) {
            crate::his::guard::clamp_date_range(fd, td, 3660)?;
        }
        if let Some(d) = from_d {
            filters.push_str(&format!(" AND l.dLeave_Dt >= '{}'", d.format("%Y-%m-%d")));
        }
        if let Some(d) = to_d {
            filters.push_str(&format!(" AND l.dLeave_Dt <= '{}'", d.format("%Y-%m-%d")));
        }
        let fetch = limit + 1;
        let sql = format!(
            "Use KMCH_HR; SELECT TOP {fetch} \
             l.iEmp_Leave_id, e.cEmp_Code AS emp_code, e.cEmp_Name AS emp_name, \
             d.cDept_Name AS department, lt.cLeave_Desc AS leave_type, lt.cShrt_Name AS leave_short, \
             CONVERT(varchar(10), l.dLeave_Dt, 121) AS leave_date, \
             CONVERT(varchar(10), ISNULL(l.dLeave_FromDt, l.dLeave_Dt), 121) AS from_date, \
             CONVERT(varchar(10), ISNULL(l.dLeave_ToDt, l.dLeave_Dt), 121) AS to_date, \
             l.bNoon_Flg AS half_day, l.bLeaveStatus AS leave_status, \
             l.bAuthorized_Flg AS authorized, l.bLOP_Flg AS lop, \
             CONVERT(varchar(19), l.dApplied_Dt, 120) AS applied_dt, \
             CONVERT(varchar(19), l.dApproved_Dt, 120) AS approved_dt, \
             CONVERT(varchar(19), l.dCancel_dt, 120) AS cancel_dt, \
             l.cRemarks AS remarks \
             FROM Emp_Leave l \
             LEFT JOIN Mast_Employee e ON e.iEmp_id = l.iEmp_id \
             LEFT JOIN Mast_Department d ON d.iDept_id = e.iDept_id \
             LEFT JOIN Mast_Leave lt ON lt.iLeave_id = l.iLeave_id \
             WHERE 1=1{filters} ORDER BY l.dLeave_Dt DESC"
        );
        let mut rows = self.client.run_query(&sql).await?;
        let truncated = rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        let freshness_sql = "Use KMCH_HR; SELECT COUNT(*) AS total_leave_rows, \
            CONVERT(varchar(10), MAX(dLeave_Dt), 121) AS latest_leave_date, \
            CONVERT(varchar(10), MAX(dApplied_Dt), 121) AS latest_applied_date FROM Emp_Leave";
        let mut freshness = self
            .client
            .run_query(freshness_sql)
            .await
            .ok()
            .and_then(|r| r.into_iter().next())
            .unwrap_or_else(|| json!({}));
        if let Some(obj) = freshness.as_object_mut() {
            obj.insert("truncated".into(), json!(truncated));
            obj.insert("showing".into(), json!(rows.len()));
        }
        Ok((rows, freshness))
    }

    /// Historical duty roster day entries (Emp_DutyRoster_Day is not currently updated).
    pub async fn hrms_duty_roster(
        &self,
        from: Option<&str>,
        to: Option<&str>,
        shift: Option<&str>,
        limit: usize,
    ) -> AppResult<(Vec<Value>, Value)> {
        let mut filters = String::new();
        let from_d = from.map(assert_iso_date).transpose()?;
        let to_d = to.map(assert_iso_date).transpose()?;
        if let (Some(fd), Some(td)) = (from_d, to_d) {
            crate::his::guard::clamp_date_range(fd, td, 3660)?;
        }
        if let Some(d) = from_d {
            filters.push_str(&format!(" AND r.dDuty_Dt >= '{}'", d.format("%Y-%m-%d")));
        }
        if let Some(d) = to_d {
            filters.push_str(&format!(" AND r.dDuty_Dt <= '{}'", d.format("%Y-%m-%d")));
        }
        if let Some(s) = clean_opt(shift) {
            filters.push_str(&format!(
                " AND (s.cShift_Desc LIKE '%{s}%' OR s.cShift_Short_Name LIKE '%{s}%')"
            ));
        }
        let fetch = limit + 1;
        let sql = format!(
            "Use KMCH_HR; SELECT TOP {fetch} \
             r.iDuty_Day_id, r.iEmpDR_id, CONVERT(varchar(10), r.dDuty_Dt, 121) AS duty_date, \
             s.cShift_Desc AS shift_name, s.cShift_Short_Name AS shift_short, \
             r.iMonth, r.iYear, r.bDuty_Flg AS duty_flag, r.bPresent AS present, \
             r.bApproved AS approved, r.bActive AS active \
             FROM Emp_DutyRoster_Day r \
             LEFT JOIN Mast_Shift s ON s.iShift_id = r.iShift_id \
             WHERE 1=1{filters} ORDER BY r.dDuty_Dt DESC"
        );
        let mut rows = self.client.run_query(&sql).await?;
        let truncated = rows.len() > limit;
        if truncated {
            rows.truncate(limit);
        }
        let freshness_sql = "Use KMCH_HR; SELECT COUNT(*) AS total_roster_day_rows, \
            COUNT(DISTINCT iEmpDR_id) AS distinct_roster_employees, \
            CONVERT(varchar(10), MAX(dDuty_Dt), 121) AS latest_duty_date FROM Emp_DutyRoster_Day";
        let mut freshness = self
            .client
            .run_query(freshness_sql)
            .await
            .ok()
            .and_then(|r| r.into_iter().next())
            .unwrap_or_else(|| json!({}));
        if let Some(obj) = freshness.as_object_mut() {
            obj.insert("truncated".into(), json!(truncated));
            obj.insert("showing".into(), json!(rows.len()));
        }
        Ok((rows, freshness))
    }

    /// Today's IST date as ISO string for HRMS tool payloads.
    pub fn hrms_today() -> String {
        ist_today().format("%Y-%m-%d").to_string()
    }

    /// Returns the user's login role name only when present (used for optional hints).
    #[allow(dead_code)]
    pub fn hrms_role_hint(row: &Value) -> String {
        json_str(row, &["role_name"])
    }
}

#!/usr/bin/env python3
"""
Synthetic Integration, API, RBAC, IDOR, Lockout, CSRF & WS Revocation tests
for APH HIS AI Chat (runs against live stack on http://127.0.0.1:1022).
Zero real PHI; zero hardcoded secrets; cleans up all synthetic rows in finally.
"""
import base64
import hashlib
import hmac
import http.cookiejar
import json
import os
import socket
import subprocess
import time
import urllib.error
import urllib.request
import uuid

BASE = os.environ.get("APH_TEST_BASE_URL", "http://127.0.0.1:1022")
PG_CONTAINER = os.environ.get("PG_CONTAINER", "aph-his-postgres")


def load_env():
    env = {}
    with open(".env") as f:
        for line in f:
            s = line.strip()
            if not s or s.startswith("#") or "=" not in s:
                continue
            k, v = s.split("=", 1)
            env[k.strip()] = v.strip().strip('"').strip("'")
    return env


def b64u(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def mint_hs256_jwt(secret: str, uid: str, username: str, role: str, can_phi: bool = False) -> str:
    now = int(time.time())
    header = b64u(json.dumps({"alg": "HS256", "typ": "JWT"}, separators=(",", ":")).encode())
    payload = b64u(
        json.dumps(
            {
                "sub": uid,
                "username": username,
                "email": f"{username}@synthetic.invalid",
                "full_name": f"Synthetic {role}",
                "role": role,
                "department_ids": [],
                "can_view_sensitive_phi": can_phi,
                "iat": now,
                "exp": now + 120,
            },
            separators=(",", ":"),
        ).encode()
    )
    sig = hmac.new(secret.encode(), f"{header}.{payload}".encode(), hashlib.sha256).digest()
    return f"{header}.{payload}.{b64u(sig)}"


def psql(sql: str):
    cmd = [
        "docker", "exec", "-i", PG_CONTAINER, "sh", "-c",
        'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -v ON_ERROR_STOP=1 -q',
    ]
    res = subprocess.run(cmd, input=sql.encode(), capture_output=True)
    if res.returncode != 0:
        raise RuntimeError(f"psql failed: {res.stderr.decode(errors='replace')}")


def http_req(method: str, path: str, token: str = None, body=None, opener=None, headers=None):
    data = json.dumps(body).encode() if body is not None else None
    h = {"Content-Type": "application/json"}
    if token:
        h["Authorization"] = f"Bearer {token}"
    if headers:
        h.update(headers)
    req = urllib.request.Request(BASE + path, data=data, headers=h, method=method)
    fn = opener.open if opener else urllib.request.urlopen
    try:
        with fn(req, timeout=20) as resp:
            raw = resp.read()
            return resp.status, raw
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def ws_upgrade(query: str) -> str:
    s = socket.create_connection(("127.0.0.1", 1022), timeout=5)
    key = base64.b64encode(os.urandom(16)).decode()
    raw = (
        f"GET /ws{query} HTTP/1.1\r\n"
        f"Host: 127.0.0.1:1022\r\n"
        f"Upgrade: websocket\r\n"
        f"Connection: Upgrade\r\n"
        f"Sec-WebSocket-Key: {key}\r\n"
        f"Sec-WebSocket-Version: 13\r\n\r\n"
    )
    s.sendall(raw.encode())
    resp = s.recv(1024).decode(errors="replace")
    s.close()
    return resp.splitlines()[0] if resp else ""


def main():
    env = load_env()
    secret = env["JWT_SECRET"]

    # 1. Unauthenticated access must return 401
    for path in ["/api/v1/auth/me", "/api/v1/conversations", "/api/v1/patients/search?q=test", "/api/v1/admin/users"]:
        st, _ = http_req("GET", path)
        assert st == 401, f"Expected 401 for unauth {path}, got {st}"
    print("PASS: unauthenticated routes return 401")

    # 2. Public /metrics must NOT be exposed through Nginx
    st, _ = http_req("GET", "/metrics")
    assert st == 404, f"Expected 404 for public /metrics, got {st}"
    print("PASS: public /metrics blocked (404)")

    # 3. Create 2 synthetic test users (staff + lab_tech)
    uid_staff = str(uuid.uuid4())
    uid_lab = str(uuid.uuid4())
    uname_staff = f"synth_staff_{uid_staff[:8]}"
    uname_lab = f"synth_lab_{uid_lab[:8]}"
    dummy_hash = "$argon2id$v=19$m=19456,t=2,p=1$c3ludGhldGljc2FsdDEyMw$dGhpcy1pcy1hLXN5bnRoZXRpYy1ub24tbWF0Y2hpbmctaGFzaA"
    conv_id = None
    export_id = None

    try:
        psql(
            f"INSERT INTO users (id, email, username, full_name, password_hash, role, can_view_sensitive_phi, is_active) VALUES "
            f"('{uid_staff}', '{uname_staff}@synthetic.invalid', '{uname_staff}', 'Synth Staff', '{dummy_hash}', 'staff', FALSE, TRUE), "
            f"('{uid_lab}', '{uname_lab}@synthetic.invalid', '{uname_lab}', 'Synth Lab', '{dummy_hash}', 'lab_tech', FALSE, TRUE);"
        )
        tok_staff = mint_hs256_jwt(secret, uid_staff, uname_staff, "staff")
        tok_lab = mint_hs256_jwt(secret, uid_lab, uname_lab, "lab_tech")

        # 4. RBAC: staff cannot access clinical, knowledge, billing, pharmacy, or admin endpoints
        for p in [
            "/api/v1/patients/search?q=synth",
            "/api/v1/billing/revenue",
            "/api/v1/pharmacy/sales",
            "/api/v1/ai/knowledge/prompts",
            "/api/v1/admin/users",
            "/api/v1/tools/history",
        ]:
            st, _ = http_req("GET", p, tok_staff)
            assert st == 403, f"Expected 403 for staff on {p}, got {st}"
        # lab_tech cannot view discharge summary or billing
        for p in ["/api/v1/patients/999999/discharge", "/api/v1/billing/revenue"]:
            st, _ = http_req("GET", p, tok_lab)
            assert st == 403, f"Expected 403 for lab_tech on {p}, got {st}"
        print("PASS: RBAC denies staff & lab_tech unauthorized routes (403)")

        # 5. IDOR: lab_tech cannot read staff's conversation or download staff's export
        st, raw = http_req("POST", "/api/v1/conversations", tok_staff, {"title": "synth-idor", "kind": "group"})
        assert st == 200, f"create conv failed: {st}"
        conv_id = json.loads(raw.decode())["data"]["id"]
        st, _ = http_req("GET", f"/api/v1/conversations/{conv_id}/messages", tok_lab)
        assert st == 403, f"Expected 403 IDOR conversation read, got {st}"

        st, raw = http_req("POST", "/api/v1/exports/generate", tok_staff, {
            "format": "csv",
            "title": "synth_idor_exp",
            "rows": [{"col": "synthetic"}],
        })
        assert st == 200, f"export failed: {st}"
        export_id = json.loads(raw.decode())["data"]["export_id"]
        st, _ = http_req("GET", f"/api/v1/exports/{export_id}/download", tok_lab)
        assert st == 403, f"Expected 403 IDOR export download, got {st}"
        print("PASS: IDOR blocked across conversations and exports (403)")

        # 6. Per-account brute-force lockout: 5 failed logins -> 6th returns 429
        for i in range(5):
            st, _ = http_req("POST", "/api/v1/auth/login", body={"identifier": uname_staff, "password": "wrong-password-123"})
            assert st == 401, f"Attempt {i+1}: expected 401, got {st}"
        st, _ = http_req("POST", "/api/v1/auth/login", body={"identifier": uname_staff, "password": "wrong-password-123"})
        assert st == 429, f"Attempt 6: expected 429 lockout, got {st}"
        print("PASS: account brute-force lockout triggers 429 after 5 failures")

        # 7. Disabled-user revocation: REST /me and WS ticket upgrade both return 401 immediately
        st, raw = http_req("POST", "/api/v1/auth/ws-ticket", tok_lab, {})
        assert st == 200
        ticket = json.loads(raw.decode())["data"]["ticket"]
        psql(f"UPDATE users SET is_active = FALSE WHERE id = '{uid_lab}';")
        st_me, _ = http_req("GET", "/api/v1/auth/me", tok_lab)
        ws_line = ws_upgrade(f"?ticket={ticket}")
        assert st_me == 401, f"Expected 401 for disabled user /me, got {st_me}"
        assert "401" in ws_line, f"Expected 401 for disabled user WS, got {ws_line}"
        print("PASS: disabled user immediately revoked on REST and WS (401)")

        # 8. Internal backend /metrics endpoint returns Prometheus counters
        with urllib.request.urlopen("http://127.0.0.1:3022/metrics", timeout=5) as r:
            mbody = r.read().decode()
            assert "aph_http_requests_total" in mbody and "aph_ws_connections_active" in mbody
        print("PASS: internal backend /metrics returns Prometheus counters")

        # 9. Cookie + CSRF flow check via admin login
        cj = http.cookiejar.CookieJar()
        opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(cj))
        st, _ = http_req("POST", "/api/v1/auth/login", body={
            "identifier": env["BOOTSTRAP_ADMIN_USERNAME"],
            "password": env["BOOTSTRAP_ADMIN_PASSWORD"],
        }, opener=opener)
        assert st == 200
        cookies = {c.name: c.value for c in cj}
        st_no_csrf, _ = http_req("POST", "/api/v1/auth/ws-ticket", body={}, opener=opener)
        assert st_no_csrf == 403
        st_ok_csrf, _ = http_req("POST", "/api/v1/auth/ws-ticket", body={}, opener=opener, headers={"X-CSRF-Token": cookies["aph_csrf"]})
        assert st_ok_csrf == 200
        http_req("POST", "/api/v1/auth/logout", body={}, opener=opener, headers={"X-CSRF-Token": cookies["aph_csrf"]})
        print("PASS: cookie + CSRF double-submit + logout verified")

    finally:
        cleanup = []
        if export_id:
            cleanup.append(f"DELETE FROM export_files WHERE id = '{export_id}';")
        if conv_id:
            cleanup.append(f"DELETE FROM conversations WHERE id = '{conv_id}';")
        cleanup.append(f"DELETE FROM audit_logs WHERE actor_user_id IN ('{uid_staff}', '{uid_lab}') OR resource_id IN ('{uid_staff}', '{uid_lab}');")
        cleanup.append(f"DELETE FROM users WHERE id IN ('{uid_staff}', '{uid_lab}');")
        psql("\n".join(cleanup))
        print("CLEANUP: removed all synthetic test rows")


if __name__ == "__main__":
    main()

---
name: aph-security
description: Threat-model, implement, and review secure application features, APIs, authentication, authorization, and infrastructure.
---
# APH Security Engineering

Treat security as a design requirement, not a final checklist.

## Threat model
- Identify assets, trust boundaries, actors, entry points, abuse cases, and impact.
- Consider OWASP Top 10, OWASP API Security Top 10, SSRF, IDOR, injection, XSS, CSRF, mass assignment, path traversal, and supply-chain risks.
- Report findings with severity, evidence, exploitability, impact, and practical remediation.

## Authentication and authorization
- Use established password hashing (Argon2id or bcrypt with appropriate parameters).
- Use secure, HttpOnly, SameSite cookies where suitable; protect state-changing requests against CSRF.
- Enforce authorization server-side on every object and action. Prevent IDOR.
- Apply least privilege, RBAC/ABAC as required, session expiry, revocation, and rate limits.
- Never log credentials, tokens, secrets, or sensitive patient data.

## Secrets and infrastructure
- Keep secrets in environment/secret managers, never in source control or client bundles.
- Validate uploads by size, content, extension, storage location, and malware-scanning requirements.
- Configure TLS, secure headers, restricted CORS, firewall rules, non-root containers, and minimal images.
- Pin and audit dependencies; avoid executing untrusted scripts.

## Output
Separate confirmed vulnerabilities from hypotheses. Do not claim a system is secure based only on a code scan. Include tests that prove the fix.

# APH Repository Agent Rules

These rules apply to all AI-assisted work in this repository.

## 1. Work safely in the existing codebase
- Inspect the repository, git status, relevant files, and current conventions before editing.
- Do not rewrite or replace existing architecture without a documented reason and explicit approval.
- Preserve existing functionality and public API contracts unless the task explicitly requires a change.
- Never fabricate repository files, commands, environment values, schema fields, or test results.
- If requirements are ambiguous and materially affect behavior or data, ask one focused question before destructive implementation.

## 2. Engineering defaults
- Prefer JavaScript/TypeScript; use React + TypeScript for frontend work.
- Prefer Node.js with the existing Fastify/Express framework for backend work.
- Use Rust when performance, concurrency, or deployment constraints justify it.
- Use PHP when it is already the practical fit for the project.
- Follow the project's package manager, formatter, linter, framework versions, and directory conventions.
- Keep modules cohesive, APIs explicit, and dependencies minimal.

## 3. Security baseline
- Validate all untrusted input at system boundaries.
- Enforce authentication and authorization server-side on every protected action and object.
- Use parameterized database queries and least-privilege credentials.
- Never commit secrets, tokens, private keys, production dumps, or real patient data.
- Redact sensitive data from logs and errors.
- Protect against injection, XSS, CSRF, SSRF, IDOR, path traversal, unsafe uploads, and abuse/rate-limit bypass.
- Do not add arbitrary shell, filesystem, SQL, or network execution to AI tools.

## 4. Healthcare data
- Treat patient data as highly sensitive.
- Use synthetic patient data for development and tests.
- Maintain patient-context checks, audit trails, traceable corrections, and role-based access.
- Do not invent clinical logic or regulatory compliance claims.
- Require authorized human confirmation for clinical, destructive, financial, and other high-impact actions.
- Treat AI-generated clinical content as unverified assistance.

## 5. Database and migrations
- Inspect the actual schema before writing queries or migrations.
- Use transactions and constraints to protect data integrity.
- Include migration verification and rollback considerations.
- Never run destructive production operations without explicit approval and a verified backup.

## 6. Delivery requirements
For non-trivial changes, provide:
1. What changed and why.
2. Files/modules affected.
3. Security and data-integrity considerations.
4. Tests/checks run with actual results.
5. Deployment/configuration steps.
6. Rollback or recovery notes when relevant.

Do not claim completion until relevant checks have actually run. If blocked, state the exact blocker and the next required action.

---
name: aph-fullstack
description: Build production-ready React, TypeScript, JavaScript, Node.js, Fastify, Express, and PHP features in APH repositories.
---
# APH Full-Stack Development

Use the repository's existing conventions and framework versions. Do not replace a working stack without a clear reason.

## Frontend
- Prefer React + TypeScript for new React work; use the project's existing state and routing approach.
- Build accessible, responsive interfaces for desktop and mobile.
- Handle loading, empty, error, permission-denied, and success states.
- Keep components focused; separate API access, state, validation, and presentation.
- Avoid unsafe HTML rendering. Validate and encode untrusted content.
- Do not hardcode secrets, patient data, or environment-specific URLs.

## Backend
- Prefer Node.js with the existing Fastify or Express setup; use PHP when the project already depends on it.
- Validate params, query strings, headers, and request bodies at the boundary.
- Use centralized error handling and consistent response contracts.
- Enforce authorization in backend use cases, not only by hiding UI controls.
- Add request IDs, structured logs, timeouts, and safe error messages.
- Use transactions for multi-step database writes and make retryable operations idempotent.

## Implementation
- Follow existing linting, formatting, naming, and module conventions.
- Add tests for normal cases, edge cases, validation failures, and authorization.
- Update API documentation and environment examples when behavior changes.
- Preserve existing behavior unless the task explicitly changes it.

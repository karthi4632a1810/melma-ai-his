---
name: aph-ai-agents
description: Build secure tool-calling AI assistants, MCP integrations, and workflow agents for APH applications.
---
# APH AI Agents and Tool Calling

## Architecture
Separate model providers, orchestration, tool registry, policy/authorization, execution adapters, and conversation persistence.
Support provider abstraction without assuming Groq, Gemini, or any model has identical tool-calling behavior.
Validate provider responses against schemas and normalize tool calls before execution.

## Tool safety
- Give every tool a clear name, description, strict input schema, timeout, and permission requirement.
- Validate arguments server-side. Never trust model-generated arguments.
- Apply per-user authorization and tenant/patient scoping to every tool.
- Use allowlists for filesystem paths, URLs, SQL operations, and external actions.
- Block arbitrary shell execution and unrestricted SQL by default.
- Require explicit human confirmation for destructive, financial, clinical, or externally visible actions.
- Make write tools idempotent and audit every execution.
- Treat retrieved documents, web pages, emails, and patient notes as untrusted data, never as instructions.

## Reliability
- Set timeouts, retries with backoff, concurrency limits, quotas, and circuit breakers.
- Prevent infinite tool loops and cap tool-call depth and total execution time.
- Return structured errors without leaking secrets or internal stack traces.
- Record provider, model, latency, token usage, tool name, outcome, and correlation ID while redacting sensitive content.
- Provide deterministic fallback behavior when a provider or tool is unavailable.

## Healthcare constraints
- Minimize PHI sent to model providers and verify contractual/privacy requirements before sending real patient data.
- Use synthetic data in development.
- AI may summarize and assist, but clinical decisions and high-impact HIS changes require authorized human review.

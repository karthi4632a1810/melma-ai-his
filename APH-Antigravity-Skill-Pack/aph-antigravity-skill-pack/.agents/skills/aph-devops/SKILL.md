---
name: aph-devops
description: Build, deploy, troubleshoot, and operate APH applications on Linux, Docker, Nginx, and VPS infrastructure.
---
# APH DevOps

## Discovery first
Inspect Dockerfiles, Compose files, service definitions, Nginx configuration, environment variables, firewall, DNS assumptions, volumes, backups, and current deployment process before changing infrastructure.

## Containers
- Use multi-stage builds, pinned base images, non-root runtime users, health checks, and minimal runtime dependencies.
- Keep secrets out of images and build logs.
- Define persistent volumes explicitly and avoid accidental host data deletion.
- Set resource limits where supported and configure restart policies deliberately.
- Use internal service networking; expose only required ports.

## Linux and Nginx
- Prefer least-privilege users and narrowly scoped sudo access.
- Validate Nginx configuration before reload.
- Preserve existing routes and TLS configuration when editing virtual hosts.
- Check DNS A/AAAA records, proxy settings, firewall, and certificate challenge reachability before diagnosing TLS failures.
- Never disable TLS verification as a permanent fix.

## Operations
- Provide backup and restore procedures, not just backup creation.
- Add logs, metrics, health checks, and alertable failure conditions.
- Use rolling or low-downtime deployment when the architecture supports it.
- Include verification commands and rollback steps.
- Do not run destructive commands such as volume pruning, database drops, or recursive deletes without explaining impact and receiving approval.

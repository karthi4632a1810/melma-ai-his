# Stage 1: Build Rust backend
ARG RUST_IMAGE=rust:1.90-bookworm
FROM ${RUST_IMAGE} AS builder

WORKDIR /app

# Cache dependencies layer cleanly
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src

COPY migrations ./migrations
COPY prompts ./prompts
COPY knowledge ./knowledge
COPY src ./src

# Rebuild application binary (touch ensures freshness over dummy main.rs)
RUN touch src/main.rs && cargo build --release

# Stage 2: Minimal non-root runtime
FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    poppler-utils \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system aph \
    && useradd --system --gid aph --home-dir /app --shell /usr/sbin/nologin aph

WORKDIR /app
COPY --from=builder /app/target/release/aph-his-ai-backend /usr/local/bin/aph-his-ai-backend
COPY --from=builder /app/prompts /app/prompts
COPY --from=builder /app/migrations /app/migrations

RUN chown -R aph:aph /app
USER aph

ENV APP_HOST=0.0.0.0
ENV APP_PORT=8080
ENV SYSTEM_PROMPT_PATH=/app/prompts/hospital_assistant.md
EXPOSE 8080

HEALTHCHECK --interval=20s --timeout=5s --start-period=15s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8080/health || exit 1

CMD ["aph-his-ai-backend"]

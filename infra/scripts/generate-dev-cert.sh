#!/usr/bin/env bash
set -euo pipefail

# Generates a self-signed SAN TLS certificate for local/LAN development testing.
# In production, replace with an IT/hospital-CA or ACME-issued certificate owned by uid 101 (nginx), mode 600.

CERT_DIR="${TLS_CERT_DIR:-infra/nginx/certs}"
mkdir -p "$CERT_DIR"
# 711 allows bind-mounted unprivileged nginx (uid 101) to open certs without exposing directory listing.
chmod 711 "$CERT_DIR"

if [[ -f "$CERT_DIR/tls.crt" && -f "$CERT_DIR/tls.key" && "${FORCE:-0}" != "1" ]]; then
  echo "Certificate already exists in $CERT_DIR (set FORCE=1 to regenerate)."
  exit 0
fi

TMP_CFG="$(mktemp)"
trap 'rm -f "$TMP_CFG"' EXIT
cat > "$TMP_CFG" <<'EOF'
[req]
default_bits = 2048
prompt = no
default_md = sha256
x509_extensions = v3_req
distinguished_name = dn

[dn]
CN = localhost

[v3_req]
subjectAltName = @alt_names
basicConstraints = CA:FALSE
keyUsage = digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth

[alt_names]
DNS.1 = localhost
DNS.2 = aph-his.local
IP.1 = 127.0.0.1
EOF

openssl req -x509 -nodes -days 365 -newkey rsa:2048 \
  -keyout "$CERT_DIR/tls.key" \
  -out "$CERT_DIR/tls.crt" \
  -config "$TMP_CFG" 2>/dev/null

# Parent directory is chmod 700; key is readable by bind-mounted unprivileged nginx container (uid 101).
chmod 644 "$CERT_DIR/tls.crt" "$CERT_DIR/tls.key"
echo "Generated dev SAN TLS cert in $CERT_DIR/tls.crt (valid 365 days)."

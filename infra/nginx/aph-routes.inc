# Auth endpoints (tighter rate limit)
location /api/v1/auth/ {
    limit_req zone=auth_limit burst=10 nodelay;
    proxy_pass http://backend_api;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}

# Same-origin preview endpoint for authenticated lab/discharge report iframes.
# Overrides server-level X-Frame-Options: DENY / frame-ancestors 'none' ONLY for this route.
# Note: backend sets the strict per-format CSP (with frame-ancestors 'self').
location ~ ^/api/v1/reports/[^/]+/preview$ {
    limit_req zone=api_limit burst=40 nodelay;
    proxy_pass http://backend_api;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_hide_header X-Frame-Options;
    add_header Strict-Transport-Security $hsts_header always;
    add_header X-Content-Type-Options "nosniff" always;
    add_header X-Frame-Options "SAMEORIGIN" always;
    add_header Referrer-Policy "strict-origin-when-cross-origin" always;
    add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;
    add_header Cache-Control "no-store" always;
}

# Same-origin preview/download endpoint for authenticated AI & staff chat attachments.
# Overrides server-level X-Frame-Options: DENY so inline PDF/image previews render in the
# full-screen modal; backend enforces strict CSP (frame-ancestors 'self' for safe inline types,
# Content-Disposition: attachment + sandbox for all non-inline/executable/HTML/SVG files).
location ~ ^/api/v1/(ai/)?attachments/[^/]+/download$ {
    limit_req zone=api_limit burst=40 nodelay;
    proxy_pass http://backend_api;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_hide_header X-Frame-Options;
    add_header Strict-Transport-Security $hsts_header always;
    add_header X-Content-Type-Options "nosniff" always;
    add_header X-Frame-Options "SAMEORIGIN" always;
    add_header Referrer-Policy "strict-origin-when-cross-origin" always;
    add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;
    add_header Cache-Control "private, no-store" always;
}

# Independent Image Generation Connector & Experimental Google Flow Browser API
# Uses Docker DNS variable so nginx still starts cleanly if image-connector is paused.
location ~ ^/api/(images|providers|browser/flow)(/|$) {
    limit_req zone=api_limit burst=40 nodelay;
    resolver 127.0.0.11 valid=30s ipv6=off;
    set $img_connector http://image-connector:8095;
    proxy_pass $img_connector;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_buffering off;
    proxy_cache off;
    proxy_read_timeout 180s;
    client_max_body_size 18m;
}

# REST & SSE API
location /api/ {
    limit_req zone=api_limit burst=40 nodelay;
    proxy_pass http://backend_api;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_buffering off;
    proxy_cache off;
    proxy_read_timeout 180s;
}

# Health & Readiness (keep /metrics internal-only on backend:8080)
location = /health {
    proxy_pass http://backend_api/health;
}
location = /ready {
    proxy_pass http://backend_api/ready;
}
location = /metrics {
    return 404;
}

# Real-time WebSocket upgrade (single-use ticket via ?ticket=)
location /ws {
    proxy_pass http://backend_api/ws;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_read_timeout 3600s;
    proxy_send_timeout 3600s;
}

# Frontend SPA
location / {
    proxy_pass http://frontend_ui;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_intercept_errors on;
    error_page 404 = @spa_fallback;
}

location @spa_fallback {
    rewrite ^ /index.html break;
    proxy_pass http://frontend_ui;
}

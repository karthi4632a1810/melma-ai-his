#!/usr/bin/env bash
set -euo pipefail

# When running headless=false inside Docker without host X11 forwarding,
# spin up an isolated virtual display + optional loopback-only noVNC viewer
# so the admin can manually complete Google sign-in without exposing CDP ports.
if [ "${FLOW_HEADLESS:-false}" = "false" ] && [ -z "${DISPLAY:-}" ]; then
  export DISPLAY=:99
  Xvfb :99 -screen 0 1280x820x24 -ac +extension GLX +render -noreset >/tmp/xvfb.log 2>&1 &
  sleep 1
  if command -v fluxbox >/dev/null 2>&1; then
    fluxbox >/tmp/fluxbox.log 2>&1 &
  fi
  if [ "${FLOW_NOVNC_ENABLED:-true}" = "true" ] && command -v x11vnc >/dev/null 2>&1; then
    # Passwordless VNC binds strictly to 127.0.0.1 inside the isolated worker container.
    x11vnc -display :99 -localhost -forever -shared -nopw -rfbport 5900 >/tmp/x11vnc.log 2>&1 &
    if command -v websockify >/dev/null 2>&1; then
      websockify --web=/usr/share/novnc 0.0.0.0:6080 127.0.0.1:5900 >/tmp/novnc.log 2>&1 &
    fi
  fi
fi

exec node src/browser-worker.js

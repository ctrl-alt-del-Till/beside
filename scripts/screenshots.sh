#!/usr/bin/env bash
# README screenshots: builds demo.html (the real UI with an invented library, no backend) and
# photographs it with headless Chrome. Needs Node and google-chrome (or set CHROME=...).
# Writes docs/screenshots/{albums,album,search,stats,dj,quality,spectrogram,signal,eq,doctor,radio,cover}.png.
set -euo pipefail
cd "$(dirname "$0")/.."
CHROME="${CHROME:-google-chrome}"
PORT="${PORT:-8765}"

npx vite build -c vite.demo.config.ts >/dev/null
mkdir -p docs/screenshots
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory dist-demo >/dev/null 2>&1 &
SERVER=$!
trap 'kill $SERVER' EXIT
sleep 1
for shot in albums album search stats dj quality spectrogram signal eq doctor radio cover; do
  "$CHROME" --headless=new --no-sandbox --disable-gpu --hide-scrollbars --force-device-scale-factor=2 \
    --window-size=1440,900 --virtual-time-budget=4000 \
    --screenshot="$PWD/docs/screenshots/$shot.png" "http://127.0.0.1:$PORT/demo.html?shot=$shot" 2>/dev/null
done
echo "docs/screenshots: $(ls docs/screenshots | tr '\n' ' ')"

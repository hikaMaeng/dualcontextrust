#!/usr/bin/env bash
set -uo pipefail

cd /app || exit 1
child=''
stop() {
    if [[ -n "$child" ]]; then
        kill -TERM "$child" 2>/dev/null || true
        wait "$child" 2>/dev/null || true
    fi
    exit 0
}
trap stop TERM INT

echo 800 > /proc/self/oom_score_adj 2>/dev/null || true
delay=1
while true; do
    started=$SECONDS
    gosu appuser env -i HOME=/var/lib/crawl4ai PATH=/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 \
        PLAYWRIGHT_BROWSERS_PATH=/opt/crawl4ai-browser CRAWL4AI_API_TOKEN="$DC_CRAWLER_TOKEN" \
        GUNICORN_BIND=127.0.0.1:11235 REDIS_HOST=127.0.0.1 REDIS_PORT=6379 PYTHON_ENV=production \
        CRAWL4AI_NO_CLOUD_NOTICE=1 PYTHONDONTWRITEBYTECODE=1 \
        bash -c 'exec bash entrypoint.sh > >(exec cat) 2> >(exec cat >&2)' &
    child="$!"
    wait "$child" || echo "Browser crawler exited, retrying in ${delay}s" >&2
    child=''
    if (( SECONDS - started > 60 )); then delay=1; fi
    sleep "$delay" &
    child="$!"
    wait "$child"
    child=''
    delay=$(( delay * 2 > 30 ? 30 : delay * 2 ))
done

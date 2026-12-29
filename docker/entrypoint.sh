#!/usr/bin/env bash
set -euo pipefail

if (( $# > 0 )); then
    exec gosu 65532:65532 dualcontextrust "$@"
fi

worker_count=${DC_WORKERS:-2}
if [[ ! "$worker_count" =~ ^([1-9]|[12][0-9]|3[0-2])$ ]]; then
    echo "DC_WORKERS must be between 1 and 32" >&2
    exit 1
fi

pg_pid=()
provision_pid=()
control_pid=()
ledger_pid=()
worker_pids=()
http_pid=()
crawler_pid=()

stop_and_wait() {
    local signal=$1 pid
    shift
    for pid in "$@"; do kill "-$signal" "$pid" 2>/dev/null || true; done
    for pid in "$@"; do wait "$pid" 2>/dev/null || true; done
}

shutdown() {
    stop_and_wait TERM "${http_pid[@]}" "${provision_pid[@]}" "${control_pid[@]}"
    stop_and_wait TERM "${worker_pids[@]}"
    stop_and_wait TERM "${crawler_pid[@]}"
    stop_and_wait TERM "${ledger_pid[@]}"
    stop_and_wait INT "${pg_pid[@]}"
}

trap shutdown EXIT
trap 'exit 0' TERM INT

check_running() {
    local name=$1 pid=$2 status=0
    if ! kill -0 "$pid" 2>/dev/null; then
        wait "$pid" || status=$?
        echo "$name exited with status $status" >&2
        exit 1
    fi
}

wait_ready() {
    local name=$1 pid=$2
    shift 2
    for ((attempt = 0; attempt < 120; attempt++)); do
        check_running "$name" "$pid"
        if "$@"; then return; fi
        sleep 1
    done
    echo "$name did not become ready" >&2
    exit 1
}

ledger_ready() {
    (exec 3<>/dev/tcp/127.0.0.1/7400) 2>/dev/null
}

POSTGRES_PASSWORD="$DC_PG_ADMIN_PASSWORD" docker-entrypoint.sh postgres -c listen_addresses=127.0.0.1 &
pg_pid=("$!")
wait_ready PostgreSQL "${pg_pid[0]}" pg_isready -q -h 127.0.0.1 -U postgres

gosu 65532:65532 dualcontextrust provision &
provision_pid=("$!")
wait "${provision_pid[0]}"
provision_pid=()
gosu postgres dualcontextrust project-control &
control_pid=("$!")
unset DC_PG_ADMIN_PASSWORD

export DC_CRAWLER_TOKEN
DC_CRAWLER_TOKEN="$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')"
dualcontextrust-crawler &
crawler_pid=("$!")

http_mode=serve
if [[ "${DC_INLINE_EVALUATION:-false}" == true ]]; then
    http_mode=serve-inline-evaluation
else
    gosu 65532:65532 dualcontextrust ledger &
    ledger_pid=("$!")
    wait_ready Ruvent "${ledger_pid[0]}" ledger_ready
    for ((worker = 0; worker < worker_count; worker++)); do
        gosu 65532:65532 dualcontextrust worker &
        worker_pids+=("$!")
    done
fi
gosu 65532:65532 dualcontextrust "$http_mode" &
http_pid=("$!")

check_running PostgreSQL "${pg_pid[0]}"
if (( ${#ledger_pid[@]} > 0 )); then check_running Ruvent "${ledger_pid[0]}"; fi
check_running Project-control "${control_pid[0]}"
check_running Browser-crawler "${crawler_pid[0]}"
for pid in "${worker_pids[@]}"; do check_running worker "$pid"; done
check_running HTTP "${http_pid[0]}"

# All remaining children are long-lived services. Any exit requires a restart.
status=0
wait -n -p exited_pid || status=$?
echo "Service process ${exited_pid:-unknown} exited with status $status" >&2
exit 1

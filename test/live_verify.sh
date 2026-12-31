#!/bin/bash
# live_verify.sh — boot DF headless, load region1, enable df-ai and watch
# until the plan is installed and construction/dig jobs exist.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
DF_DIR="${DF_DIR:-$HERE/../df_53_18_linux}"
REPO="${REPO:-$HERE/..}"
LOG=/tmp/df-ai-verify.log
RUN=/tmp/df-ai-verify-stdout.log
MAX="${1:-600}"

dfrun() { ( cd "$DF_DIR" && timeout 20 ./dfhack-run "$@" 2>&1 ); }

GAME_PID=''
cleanup() {
    if [ -n "$GAME_PID" ] && kill -0 "$GAME_PID" 2>/dev/null; then
        kill "$GAME_PID" 2>/dev/null
        sleep 1
        kill -9 "$GAME_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# deploy the working tree into the DF install
cp "$REPO/hack/scripts/df-ai.lua" "$DF_DIR/hack/scripts/df-ai.lua"
cp "$REPO"/hack/scripts/df-ai/*.lua "$DF_DIR/hack/scripts/df-ai/"

cd "$DF_DIR" || exit 1
: > "$LOG"
echo "== booting headless ==" | tee -a "$LOG"
SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy DFHACK_DISABLE_CONSOLE=1 \
    LD_LIBRARY_PATH=. ./dwarfort > "$RUN" 2>&1 &
GAME_PID=$!

for i in $(seq 1 60); do
    sleep 1
    dfrun lua "print('UP')" | grep -q UP && { echo "dfhack up ${i}s" | tee -a "$LOG"; break; }
done

echo "== enabling df-ai ==" | tee -a "$LOG"
dfrun enable df-ai | tee -a "$LOG"

for i in $(seq 1 120); do
    sleep 1
    dfrun lua "print('MAP', dfhack.isMapLoaded())" | grep -q 'MAP.*true' \
        && { echo "map loaded ${i}s" | tee -a "$LOG"; break; }
done

PROBE='
local n_jobs = 0
pcall(function()
  local node = df.global.world.jobs.list.next
  while node do n_jobs = n_jobs + 1; node = node.next end
end)
local n_units = 0
local n_idle = 0
pcall(function()
  for _, u in ipairs(df.global.world.units.active) do
    n_units = n_units + 1
    local j = u.job and u.job.current_job
    if not j then n_idle = n_idle + 1 end
  end
end)
local jobs = {}
pcall(function()
  for i, j in ipairs(df.global.world.jobs.list) do
    if i > 12 then break end
    local a = df.job_type.attrs and df.job_type.attrs[j.job_type]
    jobs[#jobs+1] = tostring(a and a.caption or j.job_type)
  end
end)
print(string.format("PROBE units=%d idle=%d jobs=%d types=%s",
  n_units, n_idle, n_jobs, table.concat(jobs, ",")))
'

START=$(date +%s)
while :; do
    sleep 20
    NOW=$(date +%s); EL=$((NOW - START))
    echo "--- t=${EL}s ---" | tee -a "$LOG"
    dfrun lua "dfhack.run_command('df-ai status')" | grep -E \
        'Tasks:|Priority rules:|Placement:|Past initial|Setup done:|Citizens:' | tee -a "$LOG"
    dfrun lua "$PROBE" | grep PROBE | tee -a "$LOG"
    if [ "$EL" -ge "$MAX" ]; then break; fi
done

echo "== final report ==" | tee -a "$LOG"
dfrun lua "dfhack.run_command('df-ai report')" | tee -a "$LOG"
echo "== AI log lines ==" | tee -a "$LOG"
grep -E '\[df-ai\]|construct|placed|digging|room DUG|failed|error' "$LOG" | tail -60 | tee -a "$LOG"

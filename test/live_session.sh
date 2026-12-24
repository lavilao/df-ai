#!/bin/bash
# live_session.sh — boot Dwarf Fortress headless, load a fortress, enable
# df-ai and collect everything the AI prints. Logical (not syntactic) bugs
# only show up against a live map, so this drives the real game.
#
# Usage: test/live_session.sh [save_name] [seconds]
#   save_name  defaults to region1
#   seconds    defaults to 90 (run time after the fort loads)
#
# Everything for one session must run inside a single command: the sandbox
# kills child processes when the tool call ends, so this script boots,
# measures and kills the game itself.

set -u
HERE=$(cd "$(dirname "$0")" && pwd)
DF_DIR="${DF_DIR:-$(cd "$HERE/../.." && pwd)/df_53_16_linux}"
SAVE="${1:-region1}"
DURATION="${2:-90}"
LOG=/tmp/df-ai-live.log
RUN=/tmp/df-ai-live-stdout.log
CRASH_BEFORE=$(ls "$DF_DIR"/crashlog 2>/dev/null | wc -l)

dfrun() { ( cd "$DF_DIR" && timeout 10 ./dfhack-run "$@" 2>&1 ); }

cleanup() {
    pkill -f "$DF_DIR/dwarfort" 2>/dev/null
    pkill -f './dwarfort' 2>/dev/null
    sleep 1
}
trap cleanup EXIT

cd "$DF_DIR" || exit 1
: > "$LOG"

echo "== booting $DF_DIR (headless) ==" | tee -a "$LOG"
SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy DFHACK_DISABLE_CONSOLE=1 \
    LD_LIBRARY_PATH=. ./dwarfort > "$RUN" 2>&1 &

for i in $(seq 1 40); do
    sleep 1
    if dfrun lua "print('UP')" | grep -q 'UP'; then
        echo "dfhack up after ${i}s" | tee -a "$LOG"
        break
    fi
done

if ! dfrun lua "print('UP')" | grep -q 'UP'; then
    echo "FAIL: DFHack never came up" | tee -a "$LOG"
    tail -20 "$RUN" | tee -a "$LOG"
    exit 1
fi

# NOTE: the DFHack console buffer is echoed back to each dfhack-run caller,
# so every line the AI prints shows up in this log. Never filter it away.
echo "== enabling df-ai at the title screen (auto-embark / continue) ==" | tee -a "$LOG"
dfrun enable df-ai | tee -a "$LOG"

for i in $(seq 1 120); do
    sleep 1
    if dfrun lua "print('MAP', dfhack.isMapLoaded())" | grep -q 'MAP.*true'; then
        echo "map loaded after ${i}s" | tee -a "$LOG"
        break
    fi
done

if ! dfrun lua "print('MAP', dfhack.isMapLoaded())" | grep -q 'MAP.*true'; then
    echo "FAIL: no map loaded; the title-screen flow did not reach the fort" \
        | tee -a "$LOG"
    echo "stuck at: $(dfrun lua "print(dfhack.gui.getCurViewscreen()._type)" | tail -1)" \
        | tee -a "$LOG"
    tail -40 "$RUN" | tee -a "$LOG"
    exit 1
fi

sleep 3
dfrun lua "dfhack.run_command('df-ai status')" | tee -a "$LOG"

echo "== running ${DURATION}s ==" | tee -a "$LOG"
for t in $(seq 1 $((DURATION / 15))); do
    sleep 15
    # pipe, never redirect: dfhack-run reopens /dev/stdout with "w" and
    # would truncate the log file (WORKLOG: known dfhack-run pitfall)
    dfrun lua "print('TICK', df.global.cur_year_tick, 'PAUSE', df.global.pause_state)" \
        2>&1 | tee -a "$LOG" >/dev/null
    dfrun lua "dfhack.run_command('df-ai status')" 2>&1 | tee -a "$LOG" >/dev/null
done

echo "== final report ==" | tee -a "$LOG"
dfrun lua "dfhack.run_command('df-ai report')" | tee -a "$LOG"
dfrun lua "dfhack.run_command('df-ai status')" | tee -a "$LOG"

echo "== df-ai console lines ==" | tee -a "$LOG"
grep -E 'error|failed|attempt to|nil value|could not|unknown|skipped|warning' "$LOG" | tail -40

if [ "$(ls "$DF_DIR"/crashlog 2>/dev/null | wc -l)" -gt "$CRASH_BEFORE" ]; then
    echo "== NEW CRASH ==" | tee -a "$LOG"
    tail -30 "$(ls -t "$DF_DIR"/crashlog/* | head -1)" | tee -a "$LOG"
    exit 2
fi

echo "== session finished, no crash ==" | tee -a "$LOG"

#!/usr/bin/env bash
# Rebuild the text-only original codec harness and verify the committed fixture.
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/.." && pwd)"
actual="$(mktemp)"
trap 'rm -f -- "$actual"' EXIT
java "$root/tests/Npc530Reference.java" > "$actual"
cmp "$actual" "$root/crates/rs2009-protocol/tests/fixtures/npc530-reference.hex"
echo '16 revision-530 NPC reference fixtures matched'

#!/usr/bin/env bash
# Times a few core_set items on the machine it runs on, to plan the long evaluation runs. Not gate evidence.
# Usage: scripts/eval_speed_probe.sh OFFSET ITEMS MAX_SECONDS OUT.json   (models in models/, binaries in rust/target/release)
set -euo pipefail
cd "$(dirname "$0")/.."
OFFSET=$1 ITEMS=$2 MAX=$3 OUT=$4
python3 -I scripts/build_item_set.py --no-fetch >/dev/null
sed 's/^enabled = true  *# when on: quick-model drafts/enabled = false # when on: quick-model drafts/' config/nafs-aql.toml > /tmp/probe.toml
THREADS=${THREADS:-4} scripts/serve_smiley.sh start
NAFS_CONFIG=/tmp/probe.toml scripts/gateway.sh start
ID=$(curl -sf -X POST localhost:8080/v1/eval/runs -H 'Content-Type: application/json' \
  -d "{\"benchmark\":\"core_set\",\"systems\":[\"fast_only\",\"slow_only\",\"nafs_aql\"],\"max_items\":$ITEMS,\"offset\":$OFFSET,\"shuffle\":false,\"seed\":2026}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["run_id"])')
END=$((SECONDS + MAX))
while [ $SECONDS -lt $END ]; do
  sleep 10
  curl -sf "localhost:8080/v1/eval/runs/$ID" > "$OUT" || continue
  [ "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["status"])' "$OUT")" = running ] || break
done
python3 - "$OUT" <<'P'
import json, sys
v = json.load(open(sys.argv[1]))
cpu = next((l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "?")
print("PROBE", v["status"], "|", cpu)
for i in v.get("items", []):
    print("PROBE", i["task_id"], i["domain"], i["system"], i["wall_ms"], i["completion_tokens"], i["correct"], i["error"])
P

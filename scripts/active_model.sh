#!/usr/bin/env bash
# The model file a role is served with: scripts/active_model.sh system1|system2. The start scripts of Smiley Core and
# Peregrine and the Smiley Core service files ask it, so a promotion or a rollback (OR-005) reaches each of them at its
# next start. The first of these that is there:
#   1. S1_MODEL / S2_MODEL;
#   2. the file chosen in Settings (models/selection.json). `tazkiya.py promote` and `rollback` set this choice aside,
#      so whichever was done last decides;
#   3. the active artefact of config/models.registry.json, written by `tazkiya.py promote` and `rollback`;
#   4. the default.
# A registry that cannot be read is an error, not a reason to serve another model silently.
set -euo pipefail
cd "$(dirname "$0")/.."
role=${1:-}
case "$role" in
  system1) named=${S1_MODEL:-}; default=models/Qwen3-1.7B-Q4_K_M.gguf ;;
  system2) named=${S2_MODEL:-}; default=models/Qwen3-4B-Thinking-2507-Q4_K_M.gguf ;;
  *) echo "usage: $0 system1|system2" >&2; exit 2 ;;
esac
if [ -n "$named" ]; then echo "$named"; exit 0; fi
dir=${NAFS_MODELS_DIR:-models}
if [ -f "$dir/selection.json" ]; then
  file=$(sed -n "s/.*\"$role\": *\"\([A-Za-z0-9._-]*\.gguf\)\".*/\1/p" "$dir/selection.json" | head -1)
  if [ -n "$file" ] && [ -f "$dir/$file" ]; then echo "$dir/$file"; exit 0; fi
fi
reg=config/models.registry.json
if [ -f "$reg" ]; then
  if python3 -I -c "import json,sys; print(json.load(open(sys.argv[1]))['active'][sys.argv[2]]['gguf'])" "$reg" "$role" 2>/dev/null; then exit 0; fi
  echo "$reg names no model for $role, or python3 cannot read it: see python3 training/tazkiya.py status" >&2
  exit 1
fi
echo "$default"

#!/usr/bin/env bash
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

# Default ceiling for all source & test files; legacy files above 1000 lines
# are ratcheted at their current ceiling so they can only shrink.
max_lines_for() {
  case "$1" in
    src/web/studio/model/validate.rs) echo 1451 ;;
    web/src/views/RuleSetsEditor.svelte) echo 1403 ;;
    web/src/views/TemplateEditor.svelte) echo 1400 ;;
    web/src/data/store.svelte.js) echo 1296 ;;
    tests/studio_templates_test.rs) echo 1229 ;;
    tests/studio_sources_test.rs) echo 1220 ;;
    src/web/studio/store.rs) echo 1215 ;;
    web/src/views/InboundEditor.svelte) echo 1163 ;;
    tests/studio_profiles_test.rs) echo 1152 ;;
    web/src/views/DnsEditor.svelte) echo 1130 ;;
    web/src/views/SourceDetailWorkbench.svelte) echo 1040 ;;
    *) echo 1000 ;;
  esac
}

failures=0
warn_margin=50
while IFS= read -r -d '' file; do
  rel="${file#./}"
  lines="$(wc -l < "$rel")"
  limit="$(max_lines_for "$rel")"
  if [ "$lines" -gt "$limit" ]; then
    echo "ERROR: $rel has $lines lines (limit $limit). Split new logic into focused modules." >&2
    failures=1
  elif [ $((limit - lines)) -le "$warn_margin" ]; then
    remaining=$((limit - lines))
    echo "WARN: $rel has $lines/$limit lines ($remaining lines remaining); consider splitting before growing." >&2
  fi
done < <(find src tests web/src -type f \( -name '*.rs' -o -name '*.js' -o -name '*.svelte' \) -print0 | sort -z)

exit "$failures"

#!/usr/bin/env bash
# Sends a phone notification (ntfy.sh) when Claude finishes a request that took
# at least NOTIFY_MIN_SECONDS (default 30). Does nothing unless NTFY_TOPIC is set.
# Adapted from https://gist.github.com/iboss-ptk/3c036277237f4e483447a9f450244e58
[ -z "$NTFY_TOPIC" ] && exit 0
input=$(cat)
session=$(printf '%s' "$input" | jq -r '.session_id // ""' 2>/dev/null)
start_file="${TMPDIR:-/tmp}/claude_turn_${session}"
[ -f "$start_file" ] || exit 0
elapsed=$(( $(date +%s) - $(cat "$start_file") ))
rm -f "$start_file"
[ "$elapsed" -lt "${NOTIFY_MIN_SECONDS:-30}" ] && exit 0

project=$(basename "${CLAUDE_PROJECT_DIR:-$PWD}")
branch=$(git -C "${CLAUDE_PROJECT_DIR:-$PWD}" branch --show-current 2>/dev/null)
minutes=$(( elapsed / 60 ))
took=$([ "$minutes" -gt 0 ] && echo "${minutes}분" || echo "${elapsed}초")
msg="Claude 작업 완료: ${project}${branch:+ (${branch})} · ${took} 걸림"

curl -s --max-time 10 -H "Title: Claude Code" -H "Tags: white_check_mark" \
  -d "$msg" "https://${NTFY_SERVER:-ntfy.sh}/${NTFY_TOPIC}" >/dev/null 2>&1
exit 0

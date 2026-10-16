#!/usr/bin/env bash
# Remembers when the current request started, so the Stop hook can skip quick answers.
# Adapted from https://gist.github.com/iboss-ptk/3c036277237f4e483447a9f450244e58
session=$(jq -r '.session_id // ""' 2>/dev/null)
[ -n "$session" ] && date +%s > "${TMPDIR:-/tmp}/claude_turn_${session}"
exit 0

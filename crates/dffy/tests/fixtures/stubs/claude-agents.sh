#!/bin/sh
# Claude Code's list of its running sessions, from agents.json in $STUB.
[ "$*" = "agents --json" ] && exec cat "$STUB/agents.json"
exit 1

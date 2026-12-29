#!/bin/sh
# Claude Code's lists of its running sessions and of its plugins, from
# agents.json and plugins.json in $STUB.
[ "$*" = "agents --json" ] && exec cat "$STUB/agents.json"
[ "$*" = "plugin list --json" ] && exec cat "$STUB/plugins.json"
exit 1

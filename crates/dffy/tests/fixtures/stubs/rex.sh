#!/bin/sh
# The `rex` dffy finds through REX_BIN_DIR. Each call appends its arguments
# to `$STUB/calls`, one call a line. `config check` fails when the test put
# a `check-fails` file in $STUB, printing that file as its report. With
# `old-rex` there it's a Rex without blocks of others. Its first answer about
# the Review block after a reload is the one Rex gives of a block that failed
# before and starts again, and the next that it runs, or what `block-fails`
# holds.
d="$STUB"
echo "$*" >> "$d/calls"
case "$1 $2" in
  "config check")
    if [ -f "$d/check-fails" ]; then
      cat "$d/check-fails"
      echo 'Error: the configuration has errors' >&2
      exit 1
    fi
    block='{"name":"dffy_block","kind":"lua"},'
    [ -f "$d/old-rex" ] && block=
    echo '{"exists":true,"bindings":0,"actions":['"$block"'{"name":"dffy_toggle","kind":"lua"}],"diagnostics":[]}'
    exit 0 ;;
  "config reload")
    rm -f "$d/started"
    echo 'generation: 2'
    exit 0 ;;
  "api call")
    if [ "$3" = server.status ]; then
      if [ ! -f "$d/started" ]; then
        : > "$d/started"
        plugin='"availability":{"state":"unavailable","reason":"plugin_failed"},"pid":7'
      elif [ -f "$d/block-fails" ]; then
        plugin=$(cat "$d/block-fails")
      else
        plugin='"pid":7'
      fi
      echo '{"pid":1,"plugins":[{"name":"notes","pid":6},{"name":"dffy",'"$plugin"'}]}'
      exit 0
    fi ;;
esac
echo "rex stub: unexpected call: $*" >&2
exit 2

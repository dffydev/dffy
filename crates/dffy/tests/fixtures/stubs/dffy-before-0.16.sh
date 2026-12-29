#!/bin/sh
# dffy as it was before 0.16, without `dffy agents claude`. $DFFY, today's,
# does the rest.
if [ "$1 $2" = "agents claude" ]; then
  echo "error: unrecognized subcommand 'claude'" >&2
  exit 128
fi
exec "$DFFY" "$@"

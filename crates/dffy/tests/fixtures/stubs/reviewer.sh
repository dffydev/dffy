#!/bin/sh
# A coding agent that `dffy agents review` starts: it writes its arguments to
# $STUB/args, one a line, with what $DFFY_REVIEWER is and the directory it
# runs in after them, then gives what's in $STUB/found with the command its
# first argument ends with, as the user would see an agent do.
printf '%s\n' "$@" "reviewer=$DFFY_REVIEWER" "$(pwd -P)" > "$STUB/args"
command=${1##*on stdin: }
before=${command%%"<your name>"*}
after=${command#*"<your name>"}
eval "${before}stub${after}" < "$STUB/found"

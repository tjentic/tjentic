#!/bin/sh
# A stand-in for Kitty's `kitten @`. It records every call in $FAKE_KITTEN_DIR/calls, one argument
# to a line after a CALL line, and answers `ls` and `launch` as Kitty does. With FAKE_KITTEN_BIND
# set, `launch` also records the new tab's launch, as the launcher running in the tab would, once
# FAKE_KITTEN_DELAY seconds have passed. With FAKE_KITTEN_START set it then marks the client
# started, and it ends the launch as FAKE_KITTEN_END says, if set. It never runs the tab's
# command.
dir=$FAKE_KITTEN_DIR
{
    echo CALL
    for argument in "$@"; do
        printf '%s\n' "$argument"
    done
} >> "$dir/calls"
# kitten @ --to SOCKET COMMAND ...
case "$4" in
ls)
    printf '[{"id":1,"tabs":[{"id":1,"windows":[%s]}]}]\n' "$FAKE_KITTEN_WINDOWS"
    ;;
launch)
    window=$(($(cat "$dir/window" 2>/dev/null || echo 99) + 1))
    echo "$window" > "$dir/window"
    if [ -n "$FAKE_KITTEN_BIND" ]; then
        shift 4
        variable=
        while [ $# -gt 0 ] && [ "$1" != -- ]; do
            [ "$1" = --var ] && variable=$2
            shift
        done
        shift
        # What follows `--` is the launcher, `recover`, `--resume`, the native ID and an option.
        session=$4
        host=${variable#tj_session=}
        host=${host%%:*}
        launch=$(printf '019a0000-0000-7000-8000-%012d' "$window")
        (
            sleep "${FAKE_KITTEN_DELAY:-0}"
            # This shell is the launch's wrapper: it runs while the launch is recorded.
            sh -c '
                "$FAKE_TJ_LISTENER" --state "$FAKE_TJ_STATE" sessions open --launch-id "$0" \
                    --host "$1" --wrapper-pid $$ --session "$2" --claude-profile "$FAKE_CLAUDE_PROFILE" \
                    || exit
                # A client that exits at once: after FAKE_KITTEN_HOLD seconds, the launcher ends
                # the launch with the time its client started, in one write.
                if [ -n "$FAKE_KITTEN_EXIT_AT_ONCE" ]; then
                    sleep "${FAKE_KITTEN_HOLD:-0}"
                    "$FAKE_TJ_LISTENER" --state "$FAKE_TJ_STATE" sessions end --launch-id "$0" \
                        --reason quit --client-started-at "${FAKE_KITTEN_STARTED_AT:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}" \
                        ${FAKE_KITTEN_ENDED_AT:+--ended-at "$FAKE_KITTEN_ENDED_AT"}
                    exit
                fi
                [ -z "$FAKE_KITTEN_START" ] ||
                    "$FAKE_TJ_LISTENER" --state "$FAKE_TJ_STATE" sessions started --launch-id "$0" ||
                    exit
                [ -z "$FAKE_KITTEN_END" ] ||
                    "$FAKE_TJ_LISTENER" --state "$FAKE_TJ_STATE" sessions end --launch-id "$0" \
                        --reason "$FAKE_KITTEN_END"
            ' "$launch" "$host" "$session"
        ) >> "$dir/binds" 2>&1 &
    fi
    echo "$window"
    ;;
esac

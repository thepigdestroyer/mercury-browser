#!/bin/sh
# SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
# SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
#
# Runs the headless-Servo accessibility tests of crates/talaria-servo/tests/a11y_*.rs
# (`make test-a11y-pages`), each in a process of its own. Servo keeps its options in a process-wide
# `OnceLock`, so only one `Servo` can be built per process. Every test is named `headless_servo_*`
# and is `#[ignore]`d; this script lists them, then runs each with `--exact`. If the engine cannot
# start (no GL context, for example on a machine whose GPU cannot be used), the first test fails
# with that cause and the script prints `SKIPPED: engine cannot start` and exits 0.
# Needs MERCURY_GSTREAMER_PREFIX (scripts/macos/gstreamer.sh env on macOS; empty elsewhere).
# CARGO_FLAGS (for example --release) is passed to cargo as it is.
set -eu

cargo="${CARGO:-cargo}"
prefix="${MERCURY_GSTREAMER_PREFIX:-}"
failed=0
passed=0

run() {
    # DYLD_* variables do not survive a SIP-protected shell, so they are set on the command line.
    # shellcheck disable=SC2086
    DYLD_FALLBACK_LIBRARY_PATH="${prefix:+$prefix/lib}" "$cargo" test --locked ${CARGO_FLAGS:-} \
        -p talaria-servo "$@"
}

for target in a11y_pages a11y_actions a11y_frames a11y_text a11y_live a11y_tables a11y_geometry; do
    if [ ! -f "crates/talaria-servo/tests/$target.rs" ]; then
        continue
    fi
    tests="$(run --test "$target" -- --list --format terse --ignored 2>/dev/null | sed -n 's/: test$//p')"
    if [ -z "$tests" ]; then
        echo "FAILED: no tests listed for $target" >&2
        exit 1
    fi
    for name in $tests; do
        if log="$(run --test "$target" -- --ignored --exact "$name" --test-threads=1 2>&1)"; then
            echo "ok     $target::$name"
            passed=$((passed + 1))
        elif printf '%s\n' "$log" | grep -q "accessibility is off in this Servo\|cannot start\|No GL\|GL context"; then
            echo "SKIPPED: engine cannot start ($target::$name)"
            exit 0
        else
            echo "FAILED $target::$name"
            printf '%s\n' "$log" | tail -40
            failed=$((failed + 1))
        fi
    done
done

echo "a11y pages: $passed passed, $failed failed"
[ "$failed" -eq 0 ]

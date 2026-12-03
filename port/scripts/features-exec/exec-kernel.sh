#!/usr/bin/env bash
# Command of the process kernel for -Dgaius.features.kernel=exec:/both: (the option string is split on spaces, so the
# options travel in the environment). Env: GAIUS_FEATURES_EXEC_BIN (gaius-features-exec), GAIUS_FEATURES_GFIR,
# GAIUS_FEATURES_EXEC_MODE (strict|partial, default partial), GAIUS_FEATURES_EXEC_TRACE, GAIUS_FEATURES_EXEC_FULL.
set -euo pipefail
args=(--profile "${GAIUS_FEATURES_PROFILE:-26.3}" --gfir "${GAIUS_FEATURES_GFIR:?GAIUS_FEATURES_GFIR is required}" --mode "${GAIUS_FEATURES_EXEC_MODE:-partial}")
[[ -n "${GAIUS_FEATURES_EXEC_TRACE:-}" ]] && args+=(--trace "$GAIUS_FEATURES_EXEC_TRACE")
[[ -n "${GAIUS_FEATURES_EXEC_FULL:-}" ]] && args+=(--full "$GAIUS_FEATURES_EXEC_FULL")
exec "${GAIUS_FEATURES_EXEC_BIN:?GAIUS_FEATURES_EXEC_BIN is required}" "${args[@]}"

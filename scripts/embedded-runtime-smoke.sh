#!/usr/bin/env bash
set -euo pipefail
binary=${1:?Supply embedded fixture executable}
pin=$({ printf 'TSNV2F32'; head -c 540656 /dev/zero; } | sha256sum | cut -d' ' -f1)
"$binary" embedded-model-identity | grep -F '"enabled":true'
printf '%s\n' 'fatal: not a git repository' |
    "$binary" neural-expanded git --status 128 --embedded --sha256 "$pin" |
    grep -F '"production_approved":false'

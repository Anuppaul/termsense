#!/usr/bin/env bash
set -euo pipefail
binary=${1:?Supply a TermSense binary}
"$binary" --version
"$binary" system-context | grep -F '"network_used":false'
printf '%s\n' 'fatal: not a git repository' |
  "$binary" analyze git --status 128 |
  grep -F '"selected_issue":"git.repository_missing"'
printf '%s\n' 'E: Unable to locate package fixture' |
  "$binary" diagnose apt --status 100 |
  grep -F '"kind":"apt_package_unavailable"'
result=$("$binary" run -- /bin/sh -c 'printf native-output')
[[ "$result" == native-output ]]
status=0
TERMSENSE_OUTPUT=quiet "$binary" run -- /bin/sh -c 'exit 37' || status=$?
[[ "$status" == 37 ]]

#!/usr/bin/env bash
# Run only inside a disposable container as root.
set -euo pipefail
package=${1:?Embedded Debian package required}
[[ -f /.dockerenv ]]
[[ $(id -u) == 0 ]]
[[ $(dpkg-deb -f "$package" Package) == termsense-embedded ]]
dpkg -i "$package"
test "$(dpkg-query -W -f='${Status}' termsense-embedded)" = 'install ok installed'
test -f /usr/share/termsense/model-identity.json
/usr/bin/termsense embedded-model-identity | cmp - /usr/share/termsense/model-identity.json
bash /embedded-runtime-smoke.sh /usr/bin/termsense
dpkg -P termsense-embedded
test ! -e /usr/bin/termsense
test ! -e /usr/share/termsense/model-identity.json
printf 'Offline installation, execution and purge: PASS\n'

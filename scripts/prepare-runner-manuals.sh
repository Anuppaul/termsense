#!/usr/bin/env bash
set -euo pipefail

# Only prepare disposable GitHub-hosted Ubuntu runners, never user installations.
if [[ ${GITHUB_ACTIONS:-} != true || ${RUNNER_ENVIRONMENT:-} != github-hosted ]]; then
  echo "Manual fixture setup requires a GitHub-hosted runner" >&2
  exit 1
fi

# Some runner images make these ancestors world-writable. Keep the production
# trust check intact and restore package content after securing the directories.
for dir in /usr/share /usr/share/man /usr/share/man/man1; do
  [[ -d "$dir" && ! -L "$dir" && $(stat -c %u "$dir") == 0 ]]
  sudo chmod go-w -- "$dir"
done
printf '%s\n' 'path-include=/usr/share/man/man1/*' | sudo tee /etc/dpkg/dpkg.cfg.d/zz-termsense-test-docs
sudo apt-get install -y --no-install-recommends --reinstall sed tar xz-utils gzip
dpkg-query -W sed tar xz-utils gzip
for tool in sed tar xz; do
  manual="/usr/share/man/man1/$tool.1.gz"
  test -s "$manual"
  namei -l "$manual"
  dpkg-query -S "$manual"
  gzip -dc "$manual" | grep -E . >/dev/null
  sha256sum "$manual"
done

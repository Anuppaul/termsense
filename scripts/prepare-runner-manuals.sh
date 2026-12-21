#!/usr/bin/env bash
set -euo pipefail
# For disposable Ubuntu CI runners after apt-get update only.
# Hosted images can retain package records while omitting manual content.
# Match the installed-shell matrix and fail before testing an empty manual.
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

# Field observation candidates

These upstream reports contain observed terminal failures. Labels below are suggestions for a human reviewer. Record the exact command, platform, exit status, sanitized diagnostic, and reuse basis before importing an observation. Leave any field that the report does not establish for the reviewer or reporter to verify. Group observations from the same report or incident together. Keep this candidate list out of model training and evaluation until review and partitioning are complete.

| Source group | Program | Proposed label | Evidence to inspect |
| --- | --- | --- | --- |
| cpython-156341 | python3 | `python.circular_import` | Import traceback involving two standard-library modules on Linux. [Upstream report](https://github.com/python/cpython/issues/156341) |
| cpython-136425 | python3 | `python.module_missing` | Linux virtual environment fails to import the optional gdbm module. [Upstream report](https://github.com/python/cpython/issues/136425) |
| curl-16237 | curl | `network.dns_resolution` | Linux x32 name resolution failure. [Upstream report](https://github.com/curl/curl/issues/16237) |
| node-32103 | node | `node.module_missing` | Linux ESM loader reports a module-resolution failure. [Upstream report](https://github.com/nodejs/node/issues/32103) |
| util-linux-4307 | mount | `filesystem.mount_failure` | Debian report of an unavailable NTFS filesystem type. [Upstream report](https://github.com/util-linux/util-linux/issues/4307) |
| curl-13289 | curl | `__unknown__` | Incomplete HTTP/3 response body. Check that the diagnostic contains neither a connection-reset nor generic HTTP-status failure. [Upstream report](https://github.com/curl/curl/issues/13289) |
| juliaup-855 | curl | `__unknown__` | Write callback fails during an Ubuntu installation. Verify the exact observation has no evidence of a supported filesystem error. [Upstream report](https://github.com/JuliaLang/juliaup/issues/855) |
| boilerplates-1753 | curl | `__unknown__` | URL rejected by the client before transfer on Ubuntu. [Upstream report](https://github.com/ChristianLempa/boilerplates/issues/1753) |

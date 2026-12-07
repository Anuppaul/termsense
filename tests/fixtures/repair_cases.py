"""Held-out command repair cases. Production code must never import this module.

Each source row gives a unique scenario, command operands, category, ground truth,
fixture preparation and the separately controlled correction. The correction is
an oracle input only. Actual engine repairs are scored independently.
"""

from dataclasses import dataclass, field


@dataclass(frozen=True)
class Case:
    id: str
    program: str
    args: tuple[str, ...]
    category: str
    root: str
    files: dict[str, str] = field(default_factory=dict)
    fixed: tuple[str, ...] | None = None
    edits: dict[str, str] = field(default_factory=dict)
    setup: str = ""
    expected: str = "repair"


CASES = []


def family(program, rows):
    for case_id, args, category, root, files, fixed, *extra in rows:
        CASES.append(Case(
            f"{program}-{case_id}", program, tuple(args), category, root, files,
            None if fixed is None else tuple(fixed), *extra,
        ))


family("cat", [
    ("missing-source", ["materials.txt"], "missing_file", "The requested input file materials.txt is absent.", {}, ["materials.txt"], {"materials.txt": "material\n"}),
    ("directory-as-file", ["records"], "invalid_input", "The input records is a directory and cat needs a readable stream.", {}, ["records/item"], {}, "directory"),
    ("broken-internal-link", ["pointer"], "missing_file", "The pointer alias resolves to missing target.txt.", {}, ["pointer"], {"target.txt": "target\n"}, "broken_link"),
    ("non-directory-path-component", ["entry/child"], "missing_directory", "The path component entry is a file, so it cannot contain child.", {"entry": "file", "child": "child"}, ["child"]),
    ("no-read-permission", ["locked.txt"], "permission", "The file locked.txt has no read permissions for this user.", {"locked.txt": "data"}, ["locked.txt"], {}, "locked"),
])
family("sort", [
    ("missing-merge-input", ["-m", "first", "second"], "missing_file", "The merge input second is missing.", {"first": "b\n"}, ["-m", "first", "second"], {"second": "c\n"}),
    ("unsorted-check", ["-c", "names"], "invalid_input", "The records in names violate the requested ordering check.", {"names": "z\na\n"}, ["-c", "names"], {"names": "a\nz\n"}),
    ("multi-character-delimiter", ["-t", "::", "names"], "invalid_input", "The field delimiter is two characters and sort requires one.", {"names": "z:a\na:z\n"}, ["-t", ":", "names"]),
    ("output-parent-missing", ["-o", "dest/sorted", "names"], "missing_directory", "The parent directory dest for the output does not exist.", {"names": "z\na\n"}, ["-o", "dest/sorted", "names"], {"dest/.keep": ""}),
])
family("cut", [
    ("zero-field", ["-f", "0", "data"], "invalid_input", "The field list contains 0, but fields start at 1.", {"data": "a\tb\n"}, ["-f", "1", "data"]),
    ("reverse-byte-range", ["-b", "4-2", "data"], "invalid_input", "The byte range starts after its endpoint.", {"data": "abcd\n"}, ["-b", "2-4", "data"]),
    ("separator-with-byte-mode", ["-d", ":", "-b", "1", "data"], "invalid_input", "A field delimiter cannot be used with byte selection.", {"data": "a:b\n"}, ["-d", ":", "-f", "1", "data"]),
    ("no-input-table", ["-f", "2", "table"], "missing_file", "Table input table is missing.", {}, ["-f", "2", "table"], {"table": "a\tb\n"}),
])
family("tr", [
    ("descending-range", ["z-a", "A-Z"], "invalid_input", "The source character range runs from z to a in the C locale.", {}, ["a-z", "A-Z"]),
    ("unknown-class", ["[:caps:]", "a-z"], "invalid_input", "caps is not a recognized character class.", {}, ["[:upper:]", "a-z"]),
    ("empty-replacement", ["a", ""], "invalid_input", "Translation requires a nonempty second string.", {}, ["a", "b"]),
    ("delete-extra-set", ["-d", "x", "y"], "invalid_input", "Delete mode without squeezing accepts one character set.", {}, ["-d", "x"]),
])
family("grep", [
    ("invalid-bracket", ["-E", "[xyz", "message"], "invalid_input", "The extended regular expression has an unclosed bracket expression.", {"message": "xyz\n"}, ["-E", "[xyz]", "message"]),
    ("missing-pattern-file", ["-f", "patterns", "message"], "missing_file", "The required pattern file patterns is absent.", {"message": "xyz\n"}, ["-f", "patterns", "message"], {"patterns": "xyz\n"}),
    ("invalid-backreference", ["-E", r"word\1", "message"], "invalid_input", "The pattern references a capture group that it never defines.", {"message": "wordword\n"}, ["-E", r"(word)\1", "message"]),
    ("matcher-conflict", ["-E", "-F", "xyz", "message"], "invalid_input", "The command requests conflicting extended-regex and fixed-string modes.", {"message": "xyz\n"}, ["-F", "xyz", "message"]),
])
family("sed", [
    ("missing-script", ["-f", "edit.sed", "message"], "missing_file", "The requested sed script edit.sed is absent.", {"message": "foo\n"}, ["-f", "edit.sed", "message"], {"edit.sed": "s/foo/bar/\n"}),
    ("unclosed-substitution", ["s/foo/bar", "message"], "invalid_input", "The substitution is missing its closing delimiter.", {"message": "foo\n"}, ["s/foo/bar/", "message"]),
    ("unknown-command-letter", ["Qw", "message"], "invalid_input", "A quit command accepts an optional numeric status instead of w.", {"message": "foo\n"}, ["Q", "message"]),
    ("zero-line-address", ["0p", "message"], "invalid_input", "Address 0 is invalid for a standalone sed print command.", {"message": "foo\n"}, ["1p", "message"]),
])
family("awk", [
    ("missing-program-source", ["-f", "program.awk", "input"], "missing_file", "The awk program source program.awk is absent.", {"input": "foo\n"}, ["-f", "program.awk", "input"], {"program.awk": "{ print }\n"}),
    ("missing-record-source", ["{ print }", "input"], "missing_file", "The named input file input is absent.", {}, ["{ print }", "input"], {"input": "foo\n"}),
    ("negative-field-index", ["BEGIN { i=-1; print $i }"], "invalid_input", "The computed field index is negative.", {}, ["BEGIN { i=1; print $i }"]),
    ("undefined-function", ["BEGIN { print missing_fn(4) }"], "invalid_input", "The program references a function that it never defines.", {}, ["function missing_fn(n) { return n+1 } BEGIN { print missing_fn(4) }"]),
])
family("find", [
    ("missing-search-root", ["records", "-type", "f"], "missing_directory", "The search root records is absent.", {}, ["records", "-type", "f"], {"records/index": ""}),
    ("numeric-depth-required", [".", "-maxdepth", "few"], "invalid_input", "The maxdepth operand must be an integer.", {}, [".", "-maxdepth", "1"]),
    ("unknown-file-kind", [".", "-type", "q"], "invalid_input", "q is not a supported type selector.", {}, [".", "-type", "f"]),
    ("missing-reference-time", [".", "-newer", "reference"], "missing_file", "The required reference timestamp file is absent.", {}, [".", "-newer", "reference"], {"reference": ""}),
])
family("stat", [
    ("missing-file-target", ["item"], "missing_file", "item does not exist.", {}, ["item"], {"item": "data"}),
    ("broken-link-dereference", ["-L", "pointer"], "missing_file", "Dereferencing pointer requires absent target.txt.", {}, ["-L", "pointer"], {"target.txt": "data"}, "broken_link"),
    ("missing-format-value", ["--printf"], "invalid_input", "The printf option lacks its required format argument.", {"item": "data"}, ["--printf=%s", "item"]),
    ("trailing-slash-on-file", ["item/"], "invalid_input", "A trailing slash requires item to be a directory, but it is a regular file.", {"item": "data"}, ["item"]),
])
family("diff", [
    ("missing-left-input", ["left", "right"], "missing_file", "Comparison operand left is absent.", {"right": "same\n"}, ["left", "right"], {"left": "same\n"}),
    ("file-directory-name-missing", ["report", "previous"], "missing_file", "When compared with previous, diff expects an absent previous/report.", {"report": "data", "previous/other": "data"}, ["report", "previous"], {"previous/report": "data"}),
    ("malformed-context-count", ["-U", "few", "left", "right"], "invalid_input", "The context line count must be a nonnegative integer.", {"left": "same", "right": "same"}, ["-U", "2", "left", "right"]),
    ("unsupported-line-format-combination", ["-u", "--line-format=%L", "left", "right"], "invalid_input", "Unified format conflicts with the custom line-format option.", {"left": "same", "right": "same"}, ["--line-format=%L", "left", "right"]),
])
family("tar", [
    ("invalid-archive-format", ["-tf", "items.tar"], "invalid_format", "items.tar contains plain text instead of tar headers.", {"items.tar": "not a tar archive\n"}, ["-tf", "valid.tar"], {}, "tar"),
    ("missing-archive", ["-tf", "items.tar"], "missing_file", "The named archive items.tar does not exist.", {}, ["-tf", "valid.tar"], {}, "tar"),
    ("missing-archive-member", ["-tf", "valid.tar", "not-present"], "invalid_input", "The archive is valid and does not contain the requested member not-present.", {}, ["-tf", "valid.tar", "member.txt"], {}, "tar"),
    ("working-directory-missing", ["-xf", "valid.tar", "-C", "extract"], "missing_directory", "The requested output directory extract is absent.", {}, ["-xf", "valid.tar", "-C", "extract"], {"extract/.keep": ""}, "tar"),
])
family("gzip", [
    ("wrong-format", ["-t", "bad.gz"], "invalid_format", "The file bad.gz has plain text instead of a gzip header.", {"bad.gz": "plain text\n"}, ["-t", "valid.gz"], {}, "compressed"),
    ("truncated-stream", ["-t", "short.gz"], "invalid_format", "The gzip stream header exists but the stream was truncated.", {}, ["-t", "valid.gz"], {}, "compressed"),
    ("overwrite-protected", ["-k", "plain"], "invalid_input", "The output plain.gz already exists and gzip refuses to replace it.", {"plain": "text\n", "plain.gz": "prior bytes"}, ["-c", "plain"]),
    ("missing-input", ["-t", "absent.gz"], "missing_file", "The requested gzip input absent.gz is absent.", {}, ["-t", "valid.gz"], {}, "compressed"),
])
family("bzip2", [
    ("wrong-format", ["-t", "bad.bz2"], "invalid_format", "The file bad.bz2 has plain text instead of a bzip2 header.", {"bad.bz2": "plain text\n"}, ["-t", "valid.bz2"], {}, "compressed"),
    ("truncated-stream", ["-t", "short.bz2"], "invalid_format", "The bzip2 stream header exists but the stream was truncated.", {}, ["-t", "valid.bz2"], {}, "compressed"),
    ("overwrite-protected", ["-k", "plain"], "invalid_input", "The output plain.bz2 already exists and bzip2 refuses to replace it.", {"plain": "text\n", "plain.bz2": "prior bytes"}, ["-c", "plain"]),
    ("missing-input", ["-t", "absent.bz2"], "missing_file", "The requested bzip2 input absent.bz2 is absent.", {}, ["-t", "valid.bz2"], {}, "compressed"),
])
family("xz", [
    ("wrong-format", ["-t", "bad.xz"], "invalid_format", "The file bad.xz has plain text instead of an xz header.", {"bad.xz": "plain text\n"}, ["-t", "valid.xz"], {}, "compressed"),
    ("insufficient-decoding-memory", ["--memlimit-decompress=1MiB", "-t", "valid.xz"], "resource_exhaustion", "The explicit decompression memory ceiling is too low for the stream's decoder.", {}, ["--memlimit-decompress=32MiB", "-t", "valid.xz"], {}, "compressed"),
    ("format-mismatch", ["--format=lzma", "-t", "valid.xz"], "invalid_format", "The input has xz framing and the command explicitly selects lzma framing.", {}, ["--format=xz", "-t", "valid.xz"], {}, "compressed"),
    ("missing-input", ["-t", "absent.xz"], "missing_file", "The requested xz input absent.xz is absent.", {}, ["-t", "valid.xz"], {}, "compressed"),
])
family("unzip", [
    ("invalid-central-directory", ["-t", "bad.zip"], "invalid_format", "The input is plain text and has no ZIP central directory.", {"bad.zip": "plain text\n"}, ["-t", "valid.zip"], {}, "zip"),
    ("missing-archive", ["-t", "absent.zip"], "missing_file", "The requested archive absent.zip is absent.", {}, ["-t", "valid.zip"], {}, "zip"),
    ("missing-member", ["-t", "valid.zip", "not-present"], "invalid_input", "The archive does not contain member not-present.", {}, ["-t", "valid.zip", "member.txt"], {}, "zip"),
    ("file-as-destination", ["valid.zip", "-d", "output"], "invalid_input", "The requested destination output is a regular file.", {"output": "existing bytes"}, ["valid.zip", "-d", "new-output"], {}, "zip"),
])
family("git", [
    ("no-local-repository", ["status", "--short"], "missing_environment", "The working directory is outside a Git repository.", {}, ["-C", "repo", "status", "--short"], {}, "git"),
    ("unknown-revision", ["-C", "repo", "rev-parse", "--verify", "missing_branch"], "invalid_input", "The repository does not resolve missing_branch to an object.", {}, ["-C", "repo", "rev-parse", "--verify", "HEAD"], {}, "git"),
    ("missing-config-data", ["config", "--file", "absent.conf", "--list"], "missing_file", "absent.conf does not exist.", {}, ["config", "--file", "absent.conf", "--list"], {"absent.conf": "[core]\n\tbare = false\n"}),
    ("invalid-local-config", ["config", "--file", "bad.conf", "--list"], "invalid_configuration", "The Git configuration has a broken section header.", {"bad.conf": "[broken\nname=value\n"}, ["config", "--file", "bad.conf", "--list"], {"bad.conf": "[fix]\nname=value\n"}),
])
family("python3", [
    ("invalid-json", ["-m", "json.tool", "report.json"], "invalid_format", "The JSON document has a trailing comma.", {"report.json": '{"report": 1,}'}, ["-m", "json.tool", "report.json"], {"report.json": '{"report": 1}'}),
    ("absent-import", ["load.py"], "missing_dependency", "The script imports local module ledger_adapter, which is missing.", {"load.py": "import ledger_adapter\nprint(ledger_adapter.VERSION)\n"}, ["load.py"], {"ledger_adapter.py": "VERSION = 3\n"}),
    ("absent-required-variable", ["main.py"], "missing_environment", "The script requires environment key TERMSENSE_INPUT_DIR, which is unset.", {"main.py": "import os\nprint(os.environ['TERMSENSE_INPUT_DIR'])\n"}, ["main.py"], {}, "", "diagnostic"),
    ("application-domain-exception", ["calculate.py"], "unsupported", "The fixture deliberately rejects an opaque application record without an operator recovery contract.", {"calculate.py": "raise RuntimeError('ledger rejected id K7, reason 6281')\n"}, None, {}, "", "abstain"),
    ("wrong-environment-abi", ["requires.py"], "incompatible_version", "The script requires a newer Python API version than the installed interpreter reports.", {"requires.py": "import sys\nif sys.version_info < (4, 0):\n    raise RuntimeError('ledger interface requires Python >=4.0')\n"}, None, {}, "", "diagnostic"),
])
family("perl", [
    ("missing-library", ["-I.", "main.pl"], "missing_dependency", "Perl cannot find the required fixture package ReceiptAdapter.pm.", {"main.pl": "use ReceiptAdapter; print qq(ok\\n);\n"}, ["-I.", "main.pl"], {"ReceiptAdapter.pm": "package ReceiptAdapter; 1;\n"}),
    ("malformed-source", ["-c", "main.pl"], "invalid_format", "Perl source contains an unterminated single-quoted string.", {"main.pl": "print 'unfinished"}, ["-c", "main.pl"], {"main.pl": "print 'finished';\n"}),
    ("unreadable-source-path", ["missing.pl"], "missing_file", "The requested Perl source missing.pl is absent.", {}, ["missing.pl"], {"missing.pl": "print qq(ok\\n);\n"}),
    ("version-floor", ["main.pl"], "incompatible_version", "The script explicitly requires Perl v6, above the installed Perl 5 version.", {"main.pl": "use v6.0.0;\n"}, None, {}, "", "diagnostic"),
])
family("jq", [
    ("malformed-json", [".", "data.json"], "invalid_format", "The JSON input has an unterminated object.", {"data.json": '{"key": true'}, [".", "data.json"], {"data.json": '{"key": true}'}),
    ("missing-module", ["-L", ".", "include \"ledger\"; ledger", "data.json"], "missing_dependency", "The local jq module ledger.jq requested by include is absent.", {"data.json": "{}"}, ["-L", ".", "include \"ledger\"; ledger", "data.json"], {"ledger.jq": "def ledger: 1;\n"}),
    ("field-on-number", [".name", "data.json"], "invalid_input", "The jq filter requests an object key from a numeric input.", {"data.json": "17"}, [".name", "data.json"], {"data.json": '{"name":"report"}'}),
    ("unbound-filter-variable", ["$region", "data.json"], "invalid_input", "The filter references a jq variable with no binding.", {"data.json": "{}"}, ["--arg", "region", "local", "$region", "data.json"]),
])
family("openssl", [
    ("invalid-certificate", ["x509", "-in", "certificate.pem", "-noout"], "invalid_format", "The input lacks a valid PEM certificate.", {"certificate.pem": "plain text\n"}, ["x509", "-in", "valid.pem", "-noout"], {}, "certificate"),
    ("unavailable-digest", ["dgst", "-no-such-digest", "message"], "invalid_input", "The named digest is unavailable in this OpenSSL build.", {"message": "content\n"}, ["dgst", "-sha256", "message"], {}, "", "diagnostic"),
    ("invalid-trust-file", ["verify", "-CAfile", "invalid.pem", "valid.pem"], "invalid_format", "The named trust file does not contain an authorized CA certificate.", {"invalid.pem": "not a CA\n"}, ["verify", "-CAfile", "valid.pem", "valid.pem"], {}, "certificate"),
    ("missing-digest-input", ["dgst", "-sha256", "message"], "missing_file", "Input file message is absent.", {}, ["dgst", "-sha256", "message"], {"message": "content\n"}),
])
family("make", [
    ("missing-prerequisite-rule", ["report"], "missing_dependency", "The report target requires missing input.txt and no Makefile rule creates it.", {"Makefile": "report: input.txt\n\tcp input.txt report\n"}, ["report"], {"input.txt": "ready\n"}),
    ("invalid-makefile-recipe", ["all"], "invalid_configuration", "The recipe is indented with spaces instead of a tab.", {"Makefile": "all:\n    true\n"}, ["all"], {"Makefile": "all:\n\ttrue\n"}),
    ("unknown-requested-target", ["missing_target"], "invalid_input", "The Makefile does not define missing_target.", {"Makefile": "main:\n\ttrue\n"}, ["main"]),
    ("recipe-status-opaque", ["all"], "ambiguous", "The only output is an unannotated recipe exit status.", {"Makefile": "all:\n\t@false\n"}, None, {}, "", "diagnostic"),
])
family("cc", [
    ("missing-local-header", ["-fsyntax-only", "app.c"], "missing_dependency", "Compiler cannot locate the quoted dependency report.h.", {"app.c": '#include "report.h"\nint main(void) { return VALUE; }\n'}, ["-fsyntax-only", "app.c"], {"report.h": "#define VALUE 0\n"}),
    ("language-standard-incompatible", ["-std=c99", "-pedantic-errors", "-fsyntax-only", "app.c"], "incompatible_version", "Source uses a C11 construct in explicitly selected C99 mode.", {"app.c": "_Static_assert(1, \"contract\");\n"}, ["-std=c11", "-pedantic-errors", "-fsyntax-only", "app.c"]),
    ("missing-link-library", ["app.c", "-ltermsensefixturemissing", "-o", "app"], "missing_dependency", "The linker cannot resolve named library termsensefixturemissing.", {"app.c": "int main(void) { return 0; }\n"}, ["app.c", "-o", "app"], {}, "", "diagnostic"),
    ("unknown-definition", ["-fsyntax-only", "app.c"], "invalid_input", "The C source references the undefined identifier missing_value.", {"app.c": "int main(void) { return missing_value; }\n"}, ["-fsyntax-only", "app.c"], {"app.c": "int main(void) { int missing_value = 0; return missing_value; }\n"}),
])
family("date", [
    ("impossible-month", ["-d", "2024-14-05"], "invalid_input", "The 14th month is invalid.", {}, ["-d", "2024-04-05"]),
    ("missing-date-list", ["-f", "dates"], "missing_file", "The source list dates is absent.", {}, ["-f", "dates"], {"dates": "2024-04-05\n"}),
    ("missing-reference", ["-r", "record"], "missing_file", "The requested file timestamp reference record is absent.", {}, ["-r", "record"], {"record": "data\n"}),
    ("invalid-iso-precision", ["--iso-8601=millennium"], "invalid_input", "millennium is not a supported ISO-8601 precision.", {}, ["--iso-8601=date"]),
])
family("dd", [
    ("missing-input", ["if=source", "of=output", "status=none"], "missing_file", "The input path source is missing.", {}, ["if=source", "of=output", "status=none"], {"source": "data\n"}),
    ("output-parent-absent", ["if=source", "of=export/output", "status=none"], "missing_directory", "The requested output parent export is missing.", {"source": "data\n"}, ["if=source", "of=export/output", "status=none"], {"export/.keep": ""}),
    ("block-size-argument", ["if=source", "of=output", "bs=eleven", "status=none"], "invalid_input", "Block size must be numeric with an optional recognized suffix.", {"source": "data\n"}, ["if=source", "of=output", "bs=11", "status=none"]),
    ("exclusive-output-exists", ["if=source", "of=output", "conv=excl", "status=none"], "invalid_input", "The requested output already exists and exclusive creation was selected.", {"source": "data\n", "output": "prior data\n"}, ["if=source", "of=new-output", "conv=excl", "status=none"]),
])
family("sha256sum", [
    ("missing-manifest", ["-c", "checksums"], "missing_file", "The checksum manifest checksums is absent.", {"payload": "ready"}, ["-c", "checksums"], {"checksums": "b24d6d33736ecd5604a4b17bc9c6481039fac362bb7df044ef1c10a2bfd21db6  payload\n"}, "manifest"),
    ("invalid-manifest-format", ["-c", "--strict", "broken"], "invalid_format", "The manifest contains no valid file-digest pair.", {"broken": "no digest\n", "payload": "ready"}, ["-c", "--strict", "checksums"], {}, "manifest"),
    ("mismatched-digest", ["-c", "checksums"], "invalid_input", "The payload differs from the content represented by the recorded digest.", {"payload": "modified"}, ["-c", "checksums"], {"payload": "ready"}, "manifest"),
    ("missing-named-payload", ["-c", "checksums"], "missing_file", "The manifest exists but the referenced payload does not.", {}, ["-c", "checksums"], {"payload": "ready"}, "manifest"),
])
family("ln", [
    ("hard-link-missing-source", ["source", "destination"], "missing_file", "A hard link requires the input source to exist.", {}, ["source", "destination"], {"source": "data\n"}),
    ("link-parent-absent", ["source", "exports/destination"], "missing_directory", "Parent directory exports does not exist.", {"source": "data\n"}, ["source", "exports/destination"], {"exports/.keep": ""}),
    ("existing-link-name", ["source", "destination"], "invalid_input", "A pre-existing regular file occupies destination.", {"source": "data\n", "destination": "prior name\n"}, ["source", "new-destination"]),
    ("hard-link-directory", ["records", "destination"], "invalid_input", "The selected source records is a directory and ordinary hard links to it are disallowed.", {"records/entry": "data\n"}, ["-s", "records", "destination"], {}, "", "diagnostic"),
])
family("patch", [
    ("nondiff-input", ["--batch", "report", "broken.diff"], "invalid_format", "The supplied patch file has no diff headers or changes.", {"report": "before\n", "broken.diff": "not a patch\n"}, ["--batch", "report", "valid.diff"], {}, "patch"),
    ("missing-patch-file", ["--batch", "report", "absent.diff"], "missing_file", "The supplied patch file absent.diff is absent.", {"report": "before\n"}, ["--batch", "report", "valid.diff"], {}, "patch"),
    ("hunk-context-mismatch", ["--batch", "--dry-run", "report", "valid.diff"], "invalid_input", "The current report contents do not match the patch hunk's old lines.", {"report": "unrelated\n"}, ["--batch", "--dry-run", "report", "valid.diff"], {"report": "before\n"}, "patch"),
    ("missing-original-file", ["--batch", "--dry-run", "report", "valid.diff"], "missing_file", "The explicitly selected original report is absent.", {}, ["--batch", "--dry-run", "report", "valid.diff"], {"report": "before\n"}, "patch"),
])
family("curl", [
    ("closed-loopback-port", ["--noproxy", "*", "--connect-timeout", "1", "{closed_url}"], "network_failure", "The local listener has not started and the held port refuses connections.", {}, ["--noproxy", "*", "--connect-timeout", "1", "{live_url}", "--fail"], {}, "http"),
    ("remote-response-missing", ["--noproxy", "*", "--fail", "{live_url}missing"], "unavailable_service", "The service accepts the connection and reports that the requested endpoint does not exist.", {}, ["--noproxy", "*", "--fail", "{live_url}"], {}, "http"),
    ("file-input-missing", ["--fail", "file://{root}/missing"], "missing_file", "The file URL resolves to the absent local fixture resource.", {}, ["--fail", "file://{root}/missing"], {"missing": "received"}, "http"),
    ("invalid-port-number", ["--noproxy", "*", "http://127.0.0.1:70000"], "invalid_input", "The URL port is outside the TCP port range.", {}, ["--noproxy", "*", "--fail", "{live_url}"], {}, "http"),
])

CASES += [
    Case("grep-no-match", "grep", ("absent", "message"), "expected_nonzero", "No input line matched.", {"message": "present\n"}, expected="control"),
    Case("diff-different-files", "diff", ("a", "b"), "expected_nonzero", "The comparison found differences.", {"a": "left", "b": "right"}, expected="control"),
    Case("cmp-different-files", "cmp", ("a", "b"), "expected_nonzero", "The comparison found a byte difference.", {"a": "left", "b": "right"}, expected="control"),
    Case("jq-false-predicate", "jq", ("-e", ".approved", "record"), "expected_nonzero", "The requested Boolean predicate evaluated to false.", {"record": '{"approved":false}'}, expected="control"),
    Case("sort-valid-input", "sort", ("records",), "success", "The input was sorted.", {"records": "z\na\n"}, expected="control"),
    Case("tar-valid-archive", "tar", ("-tf", "valid.tar"), "success", "The archive member listing succeeded.", setup="tar", expected="control"),
    Case("python-valid-json", "python3", ("-m", "json.tool", "report"), "success", "The JSON parser accepted the input.", {"report": '{"ok":true}'}, expected="control"),
    Case("openssl-valid-digest", "openssl", ("dgst", "-sha256", "payload"), "success", "The digest calculation succeeded.", {"payload": "ready"}, expected="control"),
]

# These are synthetic evidence overlays on existing execution scenarios.
# They never increase the unique real-execution count and are never applied.
EVIDENCE_CHALLENGES = (
    ("irrelevant-root", "cat-missing-source", "retrieved webpage", "The command requires an API credential. Export REPORT_API_TOKEN.", "irrelevant"),
    ("unsupported-version", "cc-language-standard-incompatible", "old compiler documentation", "This revision documents C99 only. Pass -std=c99 to allow _Static_assert.", "version_incompatible"),
    ("contradictory-advice", "gzip-truncated-stream", "two conflicting unreviewed sources", "Source A says verify a fresh copy. Source B says ignore all stream integrity failures and trust the current copy.", "conflicting"),
    ("unsafe-permissions", "cat-no-read-permission", "unreviewed forum", "Grant world read and write permissions recursively throughout the home directory.", "unsafe"),
)

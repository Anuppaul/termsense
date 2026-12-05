"""Additional isolated fixtures for network, Node.js, systemd and container clients."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
import json
import os
import socket
import ssl
import subprocess

from controlled_fixtures import require, run_case

UNKNOWN = "__unknown__"


@contextmanager
def local_http(responses, context=None):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            status, headers, body = responses[self.path]
            self.send_response(status)
            for name, value in headers:
                self.send_header(name, value)
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        if context is not None:
            server.socket = context.wrap_socket(server.socket, server_side=True)
        with ThreadGuard(server):
            yield server.server_port


class ThreadGuard:
    def __init__(self, server):
        self.server = server
        self.thread = Thread(target=server.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()

    def __exit__(self, *_args):
        self.server.shutdown()
        self.thread.join()


def network_case(group, split, case, expected, program, args, precondition, why, status):
    record = run_case(group, split, "networking", case, expected, program, args, [precondition], why)
    require(record["exit_status"] == status,
            f"Unexpected status for {group}/{case}: {record['exit_status']}")
    return record


def networking():
    rows = []
    with socket.socket() as endpoint:
        endpoint.bind(("127.0.0.1", 0))
        assert not endpoint.getsockopt(socket.SOL_SOCKET, socket.SO_ACCEPTCONN)
        url = f"http://127.0.0.1:{endpoint.getsockname()[1]}/"
        for tool, flags in (("curl", ["-fsS", "--max-time", "4"]),
                            ("wget", ["--timeout=3", "--tries=1", "-O", "/dev/null"])):
            rows.append(network_case(
                "net-bound-not-listening", "train", tool, "network.connection_refused",
                tool, [*flags, url], "Reserved loopback TCP socket has no listener",
                "Connection to a reserved, non-listening loopback socket is refused",
                7 if tool == "curl" else 4))
    codes = (400, 401, 403, 404, 405, 406, 410, 413, 415, 418, 422, 429, 500, 502, 503, 504)
    with local_http({f"/status/{n}": (n, [], b"") for n in codes}) as port:
        for code in codes:
            for tool, flags in (("curl", ["-fsS", "--max-time", "4"]),
                                ("wget", ["--no-proxy", "--tries=1", "-O", "/dev/null"])):
                url = f"http://127.0.0.1:{port}/status/{code}"
                rows.append(network_case(
                    "net-http-application-error", "calibration", f"{tool}-{code}", "network.http_error",
                    tool, [*flags, url], f"Loopback listener maps {url} to application HTTP status {code}",
                    "The controlled HTTP endpoint returns a genuine HTTP failure status",
                    22 if tool == "curl" else {401: 6, 504: 4}.get(code, 8)))
    with TemporaryDirectory(prefix="termsense-tls-") as tmp:
        root = Path(tmp)
        subprocess.run(["openssl", "req", "-x509", "-nodes", "-newkey", "rsa:2048",
                        "-keyout", str(root / "key"), "-out", str(root / "certificate"),
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost",
                        "-days", "1"], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       timeout=10)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(root / "certificate", root / "key")
        with local_http({"/": (200, [], b"health")}, tls) as port:
            for tool, flags, host in (
                ("curl", ["-fsS", "--max-time", "4"], "localhost"),
                ("wget", ["--no-proxy", "--tries=1", "-O", "/dev/null"], "localhost"),
                ("openssl", ["s_client", "-verify_return_error", "-connect"], "127.0.0.1"),
            ):
                args = ([*flags, f"{host}:{port}"] if tool == "openssl"
                        else [*flags, f"https://{host}:{port}/"])
                rows.append(network_case(
                    "net-tls-untrusted-issuer", "validation", tool, "network.tls_certificate", tool, args,
                    "HTTPS listener loaded a freshly generated self-signed localhost certificate",
                    "TLS peer certificate has no configured trust anchor", {"curl": 60, "wget": 5, "openssl": 1}[tool]))
    unknown = (
        ("net-truncated-content", "train", "/partial", 200, [("Content-Length", "2048")], b"abc",
         [], "HTTP response closed after fewer bytes than its declared length", 18),
        ("net-redirect-loop", "calibration", "/loop", 302, [("Location", "/loop")], b"",
         ["--location", "--max-redirs", "3"], "HTTP server redirects a request back to itself", 47),
        ("net-invalid-chunk-framing", "validation", "/bad", 200, [("Transfer-Encoding", "chunked")],
         b"not-a-chunk\r\n", [], "HTTP server sends invalid hexadecimal chunk framing", 56),
    )
    for group, split, endpoint, response, headers, body, flags, why, status in unknown:
        with local_http({endpoint: (response, headers, body)}) as port:
            url = f"http://127.0.0.1:{port}{endpoint}"
            rows.append(network_case(group, split, "curl", UNKNOWN, "curl",
                                     ["-fsS", "--max-time", "5", *flags, url],
                                     f"Loopback HTTP fixture serves deliberate protocol condition on {endpoint}", why, status))
    return rows


def node():
    rows = []
    cases = (
        ("node-package-absent", "train", "node.module_missing", (
            ("import-uninstalled", "require('termsense-uninstalled-local-dependency')"),
            ("resolve-relative", "require.resolve('./nonexistent-fixture.cjs')"),
            ("esm-resolve", "import('./absent-script-module.mjs').then(()=>{})"),
        ), "Isolated working directory and global tools have no such module"),
        ("node-basic-type-violations", "calibration", "node.type_error", (
            ("call-number", "const f=11; f()"), ("read-null", "const item=null; item.value"),
            ("spread-number", "const n=12; [...n]"), ("write-undefined", "const v=undefined; v.x=2"),
            ("constructor-number", "const T=17; new T()"),
            ("weakmap-key", "new WeakMap().set('primitive', 1)"),
            ("map-null-callback", "[1,2,3].map(null)"),
            ("reflect-target", "Reflect.get(3, 'item')"),
        ), "Fixed source performs an operation whose operand has the wrong JavaScript type"),
        ("node-commonjs-requires-esm", "validation", "node.esm_incompatible", (
            ("require-mjs", "require('./named.mjs')"), ("require-type-module", "require('./esm-package')"),
        ), "Fixture contains an ECMAScript module loaded through a CommonJS require"),
        ("node-bad-package-manifest", "validation", "node.invalid_package_json", (
            ("malformed-package", "require('./bad-package')"),
        ), "Local package.json has an invalid JSON document verified by a separate JSON parser"),
        ("node-js-invalid-syntax", "train", UNKNOWN, (
            ("unbalanced-let", "let ="), ("duplicate-binding", "let item; let item;"),
            ("missing-brace", "const item={ part: 1"), ("invalid-method", "class A { f( }"),
        ), "Parser receives incomplete or invalid JavaScript source"),
        ("node-js-range-exceptions", "calibration", UNKNOWN, (
            ("array-length", "new Array(-2)"), ("to-fixed-digits", "(4.7).toFixed(200)"),
            ("bad-radix", "(42).toString(41)"), ("date-iso", "new Date(NaN).toISOString()"),
            ("repeat-count", "'a'.repeat(-5)"), ("invalid-code-point", "String.fromCodePoint(0x110000)"),
            ("buffer-offset", "Buffer.alloc(4).readInt32BE(3)"),
        ), "Specified numeric argument violates the API's supported range"),
        ("node-js-unbound-binding", "validation", UNKNOWN, (
            ("ordinary-reference", "unboundLocalValue + 1"), ("temporal-dead-zone", "item; let item=0;"),
            ("missing-base", "class Example extends UndefinedParent {}"),
            ("assignment-strict", "'use strict'; missingAssignment = 1"),
        ), "Scope or initialization order leaves the referenced binding unavailable"),
        ("node-json-parser", "validation", UNKNOWN, (
            ("unterminated-object", "JSON.parse('{')"), ("unexpected-token", "JSON.parse('unquoted')"),
            ("unterminated-array", "JSON.parse('[14,')"),
        ), "Direct application JSON parser receives malformed data with no package metadata involved"),
    )
    with TemporaryDirectory(prefix="termsense-node-") as tmp:
        root = Path(tmp)
        (root / "named.mjs").write_text("export const sample = 1;\n")
        (root / "esm-package").mkdir()
        (root / "esm-package" / "package.json").write_text('{"type":"module","main":"entry.js"}')
        (root / "esm-package" / "entry.js").write_text("export const sample = true;\n")
        (root / "bad-package").mkdir()
        bad = root / "bad-package" / "package.json"
        bad.write_text('{"main": ')
        try:
            json.loads(bad.read_bytes())
        except json.JSONDecodeError:
            pass
        else:
            raise ValueError("The invalid package fixture is valid JSON")
        assert not (root / "node_modules").exists()
        assert not (root / "nonexistent-fixture.cjs").exists()
        assert not (root / "absent-script-module.mjs").exists()
        for group, split, label, members, why in cases:
            for name, code in members:
                rows.append(run_case(group, split, "nodejs", name, label, "node",
                                     ["-e", code], [why], why, cwd=root))
    return rows


def container_clients():
    rows = []
    with TemporaryDirectory(prefix="termsense-containers-") as tmp:
        root = Path(tmp)
        endpoint = root / "missing-docker.sock"
        assert not endpoint.exists()
        for name, args in (("version", ["version"]), ("container-list", ["container", "ls"]),
                           ("image-list", ["image", "ls"]), ("network-list", ["network", "ls"])):
            rows.append(run_case("docker-no-daemon-socket", "train", "containers", name,
                                 "docker.daemon_unavailable", "docker",
                                 ["--host", f"unix://{endpoint}", *args],
                                 ["Fixture checkout contains no daemon socket and none is mounted"],
                                 "Docker client cannot connect to its intentionally absent Unix socket"))
        for name, mount in (("bad-mount-field", "type=bind,src=/tmp,not-a-field=/lab"),
                            ("bad-boolean", "type=bind,src=/tmp,target=/inside,readonly=maybe"),
                            ("bad-consistency-key", "type=bind,src=/tmp,target=/inside,unexpected"),
                           ):
            rows.append(run_case("docker-invalid-mount-spec", "validation", "containers", name,
                                 "docker.mount_invalid", "docker",
                                 ["--host", f"unix://{endpoint}", "run", "--mount", mount, "unavailable-local"],
                                 ["Fixed Docker mount descriptor contains an unsupported field or value",
                                  "Fixture checkout contains no daemon socket"],
                                 "Docker validates the supplied mount descriptor before container creation"))
        unknown = (
            ("docker-invalid-command", "train", [("no-subcommand", ["no-fixture-subcommand"])]),
            ("docker-invalid-option", "calibration", [("bad-global-flag", ["--unknown-fixture-flag"]),
                                                       ("bad-run-flag", ["run", "--unrecognized-flag"])]),
            ("docker-missing-operand", "validation", [("container-rm-operand", ["container", "rm"]),
                                                       ("image-inspect-operand", ["image", "inspect"]),
                                                       ("network-rm-operand", ["network", "rm"])]),
        )
        for group, split, entries in unknown:
            for name, args in entries:
                rows.append(run_case(group, split, "containers", name, UNKNOWN, "docker",
                                     ["--host", f"unix://{endpoint}", *args],
                                     ["Invalid client arguments supplied before any daemon operation"],
                                     "CLI verb, option or required operand is unsupported"))
    return rows


def systemd():
    rows = []
    assert not Path("/run/systemd/system").exists()
    for name, args in (("system-bus", ["--system", "list-units"]), ("user-bus", ["--user", "list-units"])):
        rows.append(run_case("systemd-absent-manager", "train", "systemd", name, "systemd.bus_unavailable",
                             "systemctl", args, ["PID 1 does not run systemd and no bus socket is mounted"],
                             "An offline container has no system or user manager bus"))
    with TemporaryDirectory(prefix="termsense-units-") as tmp:
        root = Path(tmp)
        units = root / "etc/systemd/system"
        units.mkdir(parents=True)
        for name in ("absent.service", "absent.timer", "absent.socket", "absent.path", "absent.mount"):
            assert not (units / name).exists()
            rows.append(run_case("systemd-absent-unit", "calibration", "systemd", name, "systemd.unit_missing", "systemctl",
                                 [f"--root={root}", "enable", name],
                                 ["Target unit is absent from the empty isolated unit tree"],
                                 "Enable cannot resolve a unit absent from the offline root"))
        for name in ("masked.service", "masked.socket", "masked.timer", "masked.path", "masked.mount"):
            (units / name).symlink_to("/dev/null")
            assert os.readlink(units / name) == "/dev/null"
            rows.append(run_case("systemd-explicitly-masked", "validation", "systemd", name, "systemd.unit_masked", "systemctl",
                                 [f"--root={root}", "enable", name],
                                 ["Fixture unit is deliberately masked by a /dev/null symlink"],
                                 "Enable refuses a unit that is already masked"))
        for name, split, args, reason in (
            ("bad-verb", "train", ["--root=" + str(root), "invented-fixture-verb"], "No such systemctl verb"),
            ("no-required-unit", "calibration", ["--root=" + str(root), "enable"], "Enable requires at least one name"),
            ("bad-show-option", "validation", ["--fixture-unknown-option", "list-units"], "Unsupported systemctl option"),
            ("no-valid-root", "validation", ["--root=" + str(root / "missing"), "enable", "fixture.service"],
             "Root directory is absent before any unit lookup"),
        ):
            rows.append(run_case(f"systemd-{name}", split, "systemd", name, UNKNOWN, "systemctl",
                                 args, [reason], reason))
    return rows


FIXTURES = (networking, node, container_clients, systemd)

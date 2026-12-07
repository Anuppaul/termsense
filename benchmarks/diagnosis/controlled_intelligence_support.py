"""Development-only families that bridge labels across laboratory partitions."""

from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

from controlled_fixtures import UNKNOWN, require, write
from controlled_intelligence_fixtures import group, script_rows


def python():
    yield from script_rows("support-python-number-input-contracts", "python", "python.value_error", "python3", (
        'int("forty-two")',
        'int("101", 1)',
        'float("three percent")',
        'int(float("nan"))',
        'int("912", 8)',
    ), split="train")
    for family, examples in (
        ("python-text-codec-and-buffer", (
            'bytes.fromhex("gx")',
            'memoryview(b"").cast("not-a-format")',
            'open("temporary", "rr")',
            'bytearray().remove(1)',
            'b"invoice".index(b"archive")',
        )),
        ("python-calendar-and-formatting", (
            'import datetime; datetime.time(25, 0)',
            'import datetime; datetime.datetime.fromisoformat("year-05-02")',
            'import time; time.strptime("not-a-date", "%Y/%m/%d")',
            'format(73, "q")',
            '"{:n}".format("words")',
        )),
        ("python-library-invariants", (
            'int.from_bytes(b"x", byteorder="invalid")',
            'import uuid; uuid.UUID("malformed-identifier")',
            'import re; re.compile("ascii", re.LOCALE)',
            'import itertools; list(itertools.islice([1, 2], 0, 10, 0))',
            'import array; array.array("h").frombytes(b"odd")',
        )),
        ("python-collection-mutator-constraints", (
            'values = [1, 2, 3]; values.remove(7)',
            'values = bytearray(b"name"); values.append(-3)',
            'digits = [0, 1]; digits[::2] = [1, 2]',
            'a, b, c = [1, 2]',
            'left, right = ["a", "b", "c"]',
        )),
    ):
        yield from script_rows("support-" + family, "python", "python.value_error", "python3", examples,
                               split="calibration")
    yield from script_rows("support-python-caught-conversion-with-real-terminal-error", "python", UNKNOWN,
                           "python3", (
        'try:\n int("decimal")\nexcept ValueError:\n import traceback; traceback.print_exc()\nraise RuntimeError("record writer not installed")',
        'try:\n datetime = __import__("datetime"); datetime.date(2024, 30, 1)\nexcept ValueError:\n import traceback; traceback.print_exc()\nraise OSError("sandbox refused transaction")',
        'try:\n bytes.fromhex("gg")\nexcept ValueError:\n import traceback; traceback.print_exc()\nraise AssertionError("record revision differs")',
    ), split="calibration")


def node():
    yield from script_rows("support-node-user-callbacks", "nodejs", "node.type_error", "node", (
        'queueMicrotask({})',
        'setTimeout("run-later", 1)',
        'const bus=new (require("node:events").EventEmitter); bus.once("ready", true)',
        'new Promise("wrong-executor")',
        'const order=[1, 2]; order.sort(55)',
    ), split="train")
    for family, examples in (
        ("node-binary-attachment-errors", (
            'Buffer.from(false)',
            'Buffer.concat([12])',
            'Buffer.isEncoding({}) ? Buffer.alloc(1) : Buffer.alloc("wrong")',
            'Buffer.alloc(1).equals("x")',
            'Buffer.alloc(4).copy("not-a-buffer")',
        )),
        ("node-process-option-contracts", (
            'require("node:child_process").spawnSync(17)',
            'require("node:stream").Readable.from(42)',
            'require("node:crypto").createHash(19)',
            'require("node:crypto").randomBytes("wrong-size")',
            'require("node:path").join(42, "segment")',
        )),
        ("node-object-property-constraints", (
            'Object.defineProperty(2, "item", {})',
            'new Proxy(null, {})',
            'Object.getOwnPropertyNames(undefined)',
            'Reflect.defineProperty({}, "name", 9)',
            '"use strict"; Object.freeze({ready: true}).ready = false',
        )),
    ):
        yield from script_rows("support-" + family, "nodejs", "node.type_error", "node", examples,
                               split="calibration")
    yield from script_rows("support-node-recovered-type-exception-before-failure", "nodejs", UNKNOWN,
                           "node", (
        'try { Object.keys(null); } catch (err) { console.error(err.stack); } new Array(-13);',
        'try { Buffer.from(true); } catch (err) { console.error(err.stack); } require("node:assert").ok(false, "unfulfilled owner");',
    ), split="calibration")


def rust():
    families = (
        ("function-result-contract", (
            'fn main(){ fn produce() -> Result<i32, ()> { 10 } }',
            'fn main(){ fn answer() -> u64 { 1_i32 } }',
            'fn main(){ fn flag() -> bool { vec![1_i32] } }',
            'fn main(){ fn describe() -> String { b"octets" } }',
            'fn main(){ fn optional() -> Option<u8> { Ok::<u8, ()>(2) } }',
        )),
        ("iterator-and-function-argument-contract", (
            'fn main(){ let _ = vec![1u8].iter().any(|_| 1i32); }',
            'fn main(){ fn inspect(_: [i32; 2]) {} inspect([1, 2, 3]); }',
            'fn main(){ fn display(_: &mut i32) {} display(&1); }',
            'fn main(){ fn close(_: Box<u64>) {} close(1_u64); }',
            'fn main(){ fn flag(_: char) {} flag("word"); }',
        )),
        ("typed-collection-writes", (
            'fn main(){ let mut items: Vec<String> = vec![]; items.push("borrowed"); }',
            'fn main(){ let mut set: std::collections::BTreeSet<u8> = Default::default(); set.insert("entry"); }',
            'fn main(){ let mut items: Vec<i8> = vec![]; items.insert(0, 5u8); }',
            'fn main(){ let mut map: std::collections::HashMap<u8, bool> = Default::default(); map.insert(2, "value"); }',
            'fn main(){ let mut q: std::collections::VecDeque<u8> = Default::default(); q.push_back(false); }',
        )),
        ("branch-and-deref-contract", (
            'fn main(){ if Some(true) {} }',
            'fn main(){ let condition = false; let _ = if condition { "choice" } else { 42 as usize }; }',
            'fn main(){ let n = Box::new(3_i32); let _: bool = *n; }',
            'fn main(){ let x = Some(10); let _: u8 = match x { Some(_) => 1, None => "missing" }; }',
            'fn main(){ let mut selection = None::<String>; selection = Some(false); }',
        )),
    )
    for family, examples in families:
        yield from script_rows("support-rust-" + family, "rust_build", "rust.type_mismatch", "rustc",
                               examples, split="calibration")
    yield from script_rows("support-rust-unknown-overloads-and-generics", "rust_build", UNKNOWN, "rustc", (
        'fn main(){ let _ = vec![0i32]; let _ = print_value::<u8, u16>(); fn print_value<T>() {} }',
        'fn main(){ fn generic<T: Copy>(_: T) {} generic(String::new()); }',
        'fn main(){ fn extra(_: u8, _: u8) {} extra(1); }',
    ), split="calibration")


def networking():
    folder, run = group("support-network-missing-static-assets", "networking", "train")

    class QuietFiles(SimpleHTTPRequestHandler):
        def log_message(self, *_args):
            pass

    assets = ("index-v2.html", "api.schema.json", "guide.pdf", "styles.css", "favicon.png",
              "archives.tar.gz")
    write(folder / "existing.txt", "directory is served with a real HTTP handler")
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(QuietFiles, directory=folder)) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for name in assets:
                require(not (folder / name).exists(), f"Checked that the served directory has no {name}")
                yield run(name, "network.http_error", "wget",
                          ["--no-proxy", "--tries=1", "-O", "/dev/null",
                           f"http://127.0.0.1:{server.server_port}/{name}"],
                          [f"Ordinary static file server is active, and {name} is absent from the served directory"],
                          "A real file-server request fails because the requested static asset does not exist.")
        finally:
            server.shutdown()
            thread.join()


FIXTURES = (python, node, rust, networking)

#!/usr/bin/env python3
"""Fetch public documentation references for manual evidence review.

This is an opt-in development tool. Accessibility is not factual verification.
No credentials, arbitrary URLs, automatic approval, or production integration.
"""
import argparse
from collections import Counter
from datetime import datetime, timezone
import hashlib
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import ssl
import time
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request, build_opener, HTTPRedirectHandler, HTTPSHandler, ProxyHandler

from audit_knowledge import ROOT, audit, fingerprint

MAX_BYTES = 2 * 1024 * 1024
MAX_TEXT = 120000
HOSTS = frozenset("""
man7.org www.gnu.org git-scm.com docs.python.org nodejs.org
manpages.debian.org gcc.gnu.org curl.se rpm.org man.archlinux.org
wiki.alpinelinux.org packaging.python.org pip.pypa.io docs.npmjs.com
docs.docker.com docs.podman.io www.freedesktop.org doc.rust-lang.org
cmake.org docs.kernel.org
""".split())


def validate_url(url):
    parts = urlsplit(url)
    if (parts.scheme != "https" or parts.hostname not in HOSTS or
            parts.username or parts.password or parts.port not in (None, 443) or
            parts.fragment or parts.query):
        raise ValueError("URL outside documentation allowlist")
    return url


class Redirects(HTTPRedirectHandler):
    max_redirections = 4
    max_repeats = 2

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        validate_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


class PageText(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.parts = []
        self.hidden = 0

    def handle_starttag(self, tag, attrs):
        if tag in ("script", "style", "template"):
            self.hidden += 1

    def handle_endtag(self, tag):
        if tag in ("script", "style", "template") and self.hidden:
            self.hidden -= 1

    def handle_data(self, data):
        if not self.hidden:
            self.parts.append(data)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def now():
    return datetime.now(timezone.utc).isoformat()


def atomic_json(path, value):
    temporary = path.with_suffix(path.suffix + ".tmp")
    fd = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as out:
            json.dump(value, out, indent=2, ensure_ascii=True)
            out.write("\n")
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


def fetch(url, opener, timeout):
    validate_url(url)
    result = {"url": url, "checked_at": now(), "status": "unavailable",
              "source_verified": False}
    req = Request(url, headers={"User-Agent": "TermSense-Documentation-Audit/1.0",
                                "Accept": "text/html,text/plain",
                                "Accept-Encoding": "identity"})
    try:
        with opener.open(req, timeout=timeout) as response:
            final = validate_url(response.geturl())
            result.update(http_status=response.status, final_url=final)
            mime = response.headers.get_content_type()
            if response.status != 200 or mime not in ("text/html", "text/plain", "application/xhtml+xml"):
                result["status"] = "unsupported_response"
                return result
            if response.headers.get("Content-Encoding", "identity").lower() != "identity":
                result["status"] = "unsupported_encoding"
                return result
            chunks = bytearray()
            deadline = time.monotonic() + timeout
            while len(chunks) <= MAX_BYTES:
                if time.monotonic() >= deadline:
                    result["status"] = "read_deadline_exceeded"
                    return result
                block = response.read(min(65536, MAX_BYTES + 1 - len(chunks)))
                if not block:
                    break
                chunks.extend(block)
            if len(chunks) > MAX_BYTES:
                result["status"] = "size_limit"
                return result
            raw = bytes(chunks)
            decoded = raw.decode(response.headers.get_content_charset() or "utf-8", errors="replace")
            if mime != "text/plain":
                parser = PageText()
                parser.feed(decoded)
                parser.close()
                decoded = " ".join(parser.parts)
            plain = " ".join(decoded.split())
            if not plain:
                result["status"] = "empty_content"
                return result
            result.update(status="accessible", body_sha256=digest(raw), body_bytes=len(raw),
                          text=plain[:MAX_TEXT], text_truncated=len(plain)>MAX_TEXT)
            return result
    except HTTPError as exc:
        result.update(status="http_error", http_status=exc.code)
        if exc.code in (429, 503):
            result["retry_after"] = exc.headers.get("Retry-After")
    except (URLError, OSError, ValueError, LookupError, ssl.SSLError) as exc:
        result.update(status="fetch_error", error_type=type(exc).__name__)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path)
    parser.add_argument("--max-sources", type=int, default=63)
    parser.add_argument("--timeout", type=int, default=15)
    args = parser.parse_args()
    if not 1 <= args.max_sources <= 500 or not 3 <= args.timeout <= 60:
        parser.error("invalid source or timeout budget")
    taxonomy = json.loads((ROOT / "taxonomy-v2.json").read_text())
    corpus = json.loads((ROOT / "knowledge-draft-v2.json").read_text())
    result = audit(taxonomy, corpus)
    if result["missing_ids"]:
        raise ValueError("Incomplete corpus")
    urls = sorted({e["source"] for e in corpus["entries"]})
    for url in urls:
        validate_url(url)
    args.cache.mkdir(parents=True, exist_ok=True, mode=0o700)
    args.report.parent.mkdir(parents=True, exist_ok=True)
    if args.report.exists():
        raise FileExistsError(args.report)
    opener = build_opener(ProxyHandler({}), HTTPSHandler(context=ssl.create_default_context()), Redirects())
    observations = {}
    fetched = cached = 0
    paused_hosts = set()
    for url in urls:
        path = args.cache / (digest(url.encode()) + ".json")
        host = urlsplit(url).hostname
        if path.exists():
            row = json.loads(path.read_text())
            if row.get("url") != url or row.get("source_verified") is not False:
                raise ValueError("Invalid cache record")
            if row.get("status") == "accessible":
                observations[url] = row
                cached += 1
                continue
        if fetched >= args.max_sources or host in paused_hosts:
            observations[url] = {"url": url, "status": "deferred", "source_verified": False}
            continue
        row = fetch(url, opener, args.timeout)
        atomic_json(path, row)
        observations[url] = row
        fetched += 1
        if row.get("http_status") in (429, 503):
            paused_hosts.add(host)
        time.sleep(1.0)
    entries = []
    for e in corpus["entries"]:
        row = observations[e["source"]]
        entries.append({"id": e["id"], "fingerprint": fingerprint(e),
                        "source": e["source"], "access_status": row["status"],
                        "body_sha256": row.get("body_sha256"), "decision": "pending",
                        "source_checked": False, "review_note": ""})
    report = {"source_count": len(urls), "network_attempts": fetched,
              "cache_hits": cached, "source_status": dict(Counter(r["status"] for r in observations.values())),
              "entries_accessible": sum(e["access_status"] == "accessible" for e in entries),
              "verified_sources": 0, "approved_training_entries": 0,
              "entries": entries, "sources": [{k:v for k,v in row.items() if k!="text"}
                                               for row in observations.values()]}
    atomic_json(args.report, report)
    print(json.dumps({k:v for k,v in report.items() if k not in ("entries","sources")}, indent=2))


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Import explicitly sanitized observations and audit reviewed dataset readiness.
No command execution, automatic labels, network, or claim of independence.
"""
import argparse
import json
import re
from collections import Counter
from pathlib import Path
from review_dataset import write_new, fingerprint

ROOT = Path(__file__).resolve().parent
UNKNOWN = "__unknown__"
SPLITS = ("train", "calibration", "validation")
MAX_INPUT = 16 * 1024 * 1024
MAX_ROWS = 10000
PUBLIC_PROVENANCE = "public_report_sanitized_observation"
OBSERVATION_FIELDS = {"program", "text", "exit_status", "proposed_label", "source_group"}
DOMAIN_TARGET = 100
REVIEW_DOMAINS = {
    "networking": ("network",),
    "python": ("python",),
    "git": ("git",),
    "nodejs": ("node",),
    "package_managers": ("apt", "dpkg", "rpm", "pacman", "apk"),
    "containers": ("docker", "podman"),
    "filesystem": ("filesystem",),
    "rust_build": ("rust", "build"),
    "systemd": ("systemd",),
    "shell": ("shell",),
    "storage": ("storage",),
    "hardware_security": ("hardware", "system"),
}
TAXONOMY_DOMAINS = {prefix: domain for domain, prefixes in REVIEW_DOMAINS.items() for prefix in prefixes}


def review_domain(label, supplied=None):
    if supplied is not None and (not isinstance(supplied, str) or supplied not in REVIEW_DOMAINS):
        raise ValueError("Invalid reviewed domain")
    if label == UNKNOWN:
        return supplied
    expected = TAXONOMY_DOMAINS[label.split(".", 1)[0]]
    if supplied is not None and supplied != expected:
        raise ValueError("Reviewed domain conflicts with taxonomy label")
    return expected


def incident_count(sources):
    parents = {group: group for group, _ in sources}
    owner = {}

    def root(group):
        while parents[group] != group:
            parents[group] = parents[parents[group]]
            group = parents[group]
        return group

    for group, url in sources:
        if url is not None:
            parents[root(group)] = root(owner.setdefault(url, group))
    return len({root(group) for group in parents})


def domain_coverage(rows):
    stats = {domain: {part: Counter() for part in SPLITS} for domain in (*REVIEW_DOMAINS, "unassigned")}
    sources = {domain: {part: set() for part in SPLITS} for domain in stats}
    for row in rows:
        domain = review_domain(row["expected"], row.get("domain")) or "unassigned"
        part = row["split"]
        kind = "unknown" if row["expected"] == UNKNOWN else "known"
        stats[domain][part][kind] += 1
        source = row.get("source_evidence", {}).get("url")
        sources[domain][part].add((row["group"], source.lower() if source else None))
    domains = {}
    missing = []
    for domain in stats:
        details = {
            part: dict(known=stats[domain][part]["known"], unknown=stats[domain][part]["unknown"],
                       source_groups=len({group for group, _ in sources[domain][part]}),
                       public_reports=len({url for _, url in sources[domain][part] if url is not None}),
                       source_incidents=incident_count(sources[domain][part]))
            for part in SPLITS
        }
        if domain in REVIEW_DOMAINS:
            observed = sum(sum(count.values()) for count in stats[domain].values())
            details["collection_shortfall"] = max(0, DOMAIN_TARGET - observed)
            held_out = details["validation"]
            if not (held_out["known"] and held_out["unknown"] and held_out["source_incidents"] > 1):
                missing.append(domain)
        domains[domain] = details
    return dict(target_observations_per_domain=DOMAIN_TARGET, per_domain=domains,
                insufficient_validation_domains=missing,
                engine_scope_gate_met=not missing and not stats["unassigned"]["validation"])

def load(path):
    with path.open("rb") as f:
        raw = f.read(MAX_INPUT + 1)
    if len(raw) > MAX_INPUT:
        raise ValueError("Input too large")
    rows = json.loads(raw)
    if not isinstance(rows, list) or len(rows) > MAX_ROWS:
        raise ValueError("Expected bounded JSON array")
    return rows

def scopes():
    return {e["id"]:set(e["programs"]) for e in json.loads(
        (ROOT/"data/knowledge-draft-v2.json").read_text())["entries"]}

def normalize(text):
    return " ".join(re.findall(r"[a-z0-9]+", text.lower()))

def validate_text(p,t):
    if (not isinstance(p,str) or not re.fullmatch(r"[a-zA-Z0-9._+-]{1,255}",p)
            or not isinstance(t,str) or not t.isascii() or not t.strip()
            or len(t)>65536 or any(ord(c)<32 and c not in "\r\n\t" for c in t)):
        raise ValueError("Invalid program or sanitized text")
    # Heuristic only; user must sanitize before import.
    if re.search(r"(?i)(?:bearer\s+\S+|(?:password|token|api[_-]?key|secret)\s*[:=]\s*\S+|/home/[^/\s]+/|-----BEGIN .*PRIVATE KEY)",t):
        raise ValueError("Potential private content; sanitize first")

def validate_source_evidence(evidence, program, text, status):
    if (not isinstance(evidence, dict)
            or set(evidence) != {"url", "platform", "exit_status_basis", "reuse_basis"}
            or not all(isinstance(value, str) for value in evidence.values())):
        raise ValueError("Invalid source evidence fields")
    url = evidence["url"]
    platform = evidence["platform"]
    if (not re.fullmatch(
            r"https://github\.com/(?:[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/(?:issues|discussions)|orgs/[A-Za-z0-9_.-]+/discussions)/[1-9][0-9]*",
            url)
            or len(url) > 512
            or not re.fullmatch(r"[A-Za-z0-9 ._+()/,-]{1,96}", platform)
            or not platform.strip()
            or evidence["reuse_basis"] not in {"program_generated_excerpt", "explicit_reuse_permission"}):
        raise ValueError("Invalid public source metadata")
    basis = evidence["exit_status_basis"]
    if basis == "curl_documented_code":
        match = re.match(r"curl: \(([1-9][0-9]*)\) ", text)
        if program != "curl" or match is None or match[1] != str(status):
            raise ValueError("Reported curl code differs from exit status")
    elif basis != "reported_exit_status":
        raise ValueError("Unknown exit-status basis")
    return url

def record_source_group(sources, record, partition):
    evidence = record.get("source_evidence")
    if evidence is None:
        if record.get("provenance") == PUBLIC_PROVENANCE:
            raise ValueError("Missing public source evidence")
        return
    if record.get("provenance") != PUBLIC_PROVENANCE:
        raise ValueError("Public source evidence requires matching provenance")
    url = validate_source_evidence(evidence, record["program"], record["text"], record["exit_status"])
    if sources.setdefault(url.lower(), partition) != partition:
        raise ValueError("Source report leakage across partitions")

def prepare(rows):
    catalog = scopes()
    result = []
    seen = set()
    for r in rows:
        if set(r) not in (OBSERVATION_FIELDS, OBSERVATION_FIELDS | {"source_evidence"}):
            raise ValueError("Unexpected observation fields")
        p,t = r["program"],r["text"]
        validate_text(p,t)
        label = r["proposed_label"]
        if label is not None and (label not in catalog or p not in catalog[label]):
            raise ValueError("Label outside program scope")
        if type(r["exit_status"]) is not int or not 1<=r["exit_status"]<=128:
            raise ValueError("Ineligible failure status")
        if not re.fullmatch(r"[a-zA-Z0-9._-]{1,128}",r["source_group"]):
            raise ValueError("Expected opaque source group")
        key = (p,normalize(t))
        if key in seen:
            raise ValueError("Duplicate observation")
        seen.add(key)
        provenance = "user_supplied_sanitized_observation"
        if "source_evidence" in r:
            validate_source_evidence(r["source_evidence"], p, t, r["exit_status"])
            provenance = PUBLIC_PROVENANCE
        record = dict(r, schema_version=1, provenance=provenance,
                      review_state="unreviewed",split="unassigned",confirmed_cause=False,
                      assertion="observed_failure")
        if "source_evidence" in r:
            record["source_evidence"] = dict(r["source_evidence"])
        result.append(dict(record=record,fingerprint=fingerprint(record),decision="pending",
                           reviewed_label=None,reviewed_domain=None,partition=None))
    return result

def split(items):
    catalog=scopes()
    rows=[]
    groups={}
    sources={}
    seen=set()
    for item in items:
        r=item["record"]
        if fingerprint(r)!=item["fingerprint"]:
            raise ValueError("Observation changed after preparation")
        if item["decision"] not in ("pending","reject","approve"):
            raise ValueError("Invalid decision")
        if item["decision"]!="approve":
            continue
        p,t=r["program"],r["text"]
        validate_text(p,t)
        label=item["reviewed_label"]
        part=item["partition"]
        if label!=UNKNOWN and (label not in catalog or p not in catalog[label]):
            raise ValueError("Explicit reviewed label required")
        domain = review_domain(label, item.get("reviewed_domain"))
        if part not in SPLITS:
            raise ValueError("Explicit partition required")
        group=r["source_group"]
        if groups.setdefault(group,part)!=part:
            raise ValueError("Source group leakage")
        k=(p,normalize(t))
        if k in seen:
            raise ValueError("Duplicate normalized input")
        seen.add(k)
        record_source_group(sources, r, part)
        row = dict(id=item["fingerprint"],program=p,text=t,expected=label,
                         split=part,group=group,provenance=r["provenance"],
                         review_state="reviewed",confirmed_cause=False,exit_status=r["exit_status"])
        if "source_evidence" in r:
            row["source_evidence"] = r["source_evidence"]
        if domain is not None:
            row["domain"] = domain
        rows.append(row)
    return rows

def audit(rows):
    groups={}
    sources={}
    texts={}
    observations=set()
    identifiers=set()
    stats={s:Counter() for s in SPLITS}
    coverage={s:set() for s in SPLITS}
    catalog=scopes()
    for r in rows:
        p,t,label,part=(r[k] for k in ("program","text","expected","split"))
        validate_text(p,t)
        if (part not in SPLITS or r["review_state"]!="reviewed"
                or r["confirmed_cause"] is not False or type(r["exit_status"]) is not int
                or not 1<=r["exit_status"]<=128 or not r["group"]
                or (label!=UNKNOWN and (label not in catalog or p not in catalog[label]))):
            raise ValueError("Invalid reviewed row")
        if groups.setdefault(r["group"],part)!=part:
            raise ValueError("Group leakage")
        record_source_group(sources, r, part)
        review_domain(label, r.get("domain"))
        # Cross-program exact normalized duplicates are also disallowed across partitions.
        k=normalize(t)
        if (p, k) in observations:
            raise ValueError("Duplicate reviewed observation")
        observations.add((p, k))
        identifier = r.get("id")
        if identifier is not None:
            if not isinstance(identifier, str) or not identifier or identifier in identifiers:
                raise ValueError("Invalid or duplicate reviewed identifier")
            identifiers.add(identifier)
        if texts.setdefault(k,part)!=part:
            raise ValueError("Cross-partition text leakage")
        stats[part]["unknown" if label==UNKNOWN else "known"]+=1
        if label!=UNKNOWN: coverage[part].add(label)
    blockers=[]
    for part in ("calibration","validation"):
        for kind in ("known","unknown"):
            if stats[part][kind]<60: blockers.append(f"{part}_{kind}_below_60")
    return dict(splits={p:dict(known=stats[p]["known"],unknown=stats[p]["unknown"],
                               labels=len(coverage[p])) for p in SPLITS},
                missing_validation_labels=sorted(set(catalog)-coverage["validation"]),
                blockers=blockers,minimum_sample_gate_met=not blockers,
                coverage=domain_coverage(rows),
                independent_validation_claimed=False,production_approved=False)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode",choices=("prepare","split","audit"))
    p.add_argument("--input",type=Path,required=True)
    p.add_argument("--output",type=Path)
    args=p.parse_args()
    rows=load(args.input)
    if args.mode=="audit":
        print(json.dumps(audit(rows),indent=2))
        return
    if args.output is None: p.error("--output required")
    result=prepare(rows) if args.mode=="prepare" else split(rows)
    if args.mode=="split": print(json.dumps(audit(result),indent=2))
    write_new(args.output,result)
    print(json.dumps(dict(rows=len(result),production_approved=False)))

if __name__=="__main__":
    main()

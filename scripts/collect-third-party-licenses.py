#!/usr/bin/env python3
"""Collect original notices from Cargo's locked dependency sources for distribution."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys

NOTICE = re.compile(r"^(?:licen[cs]es?|copying|copyrights?|notices?|unlicense|authors?|contributors?|patents?|third[-_ ]party[-_ ](?:notices?|licen[cs]es?))(?:[. _-]|$)", re.I)
ROOT = Path(__file__).resolve().parent.parent
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
SUPPLEMENTAL_LICENSES = {
    ("mac-0.1.1", "MIT/Apache-2.0"): "Apache-2.0.txt",
    ("selectors-0.33.0", "MPL-2.0"): "MPL-2.0.txt",
}
ORIGINAL_READMES = {"mac-0.1.1", "webpki-roots-1.0.12"}


def collect(metadata, output):
    output = Path(output)
    output.mkdir(parents=True, exist_ok=False)
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    packages = sorted(
        (p for p in metadata["packages"] if p["id"] in resolved and p["source"]),
        key=lambda p: (p["name"], p["version"], p["source"]),
    )
    if not packages:
        raise ValueError("No resolved third-party packages")
    inventory = []
    review = []
    for package in packages:
        name, version = package["name"], package["version"]
        label = f"{name}-{version}"
        if not re.fullmatch(r"[A-Za-z0-9_.+\-]+", label) or label in {".", ".."}:
            raise ValueError(f"Unsupported package identity: {label!r}")
        root = Path(package["manifest_path"]).resolve().parent
        destination = output / label
        destination.mkdir()
        selected = set()
        original_readme = package["source"] == REGISTRY and label in ORIGINAL_READMES
        declared = package.get("license_file")
        if declared:
            path = (root / declared).resolve()
            if not path.is_relative_to(root) or not path.is_file():
                raise ValueError(f"Invalid declared license file for {label}")
            selected.add(path.relative_to(root))
        for path in root.rglob("*"):
            if not path.is_file() or path.is_symlink():
                continue
            relative = path.relative_to(root)
            if (original_readme and relative == Path("README.md")) or any(
                NOTICE.match(part) for part in relative.parts
            ):
                if not path.resolve().is_relative_to(root):
                    raise ValueError(f"Notice escapes package root: {label}/{relative}")
                selected.add(relative)
        if original_readme and Path("README.md") not in selected:
            raise ValueError(f"Missing upstream README for {label}")
        files = []
        for relative in sorted(selected):
            target = destination / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes((root / relative).read_bytes())
            files.append(relative.as_posix())
        license_expression = package.get("license")
        supplement = SUPPLEMENTAL_LICENSES.get((label, license_expression))
        if supplement and package["source"] == REGISTRY:
            name_in_bundle = f"LICENSE-{supplement}"
            (destination / name_in_bundle).write_bytes(
                (ROOT / "third-party-notices" / supplement).read_bytes()
            )
            files.append(name_in_bundle)
        if not license_expression and not declared:
            review.append(f"{label}: no declared license expression or license-file")
        if not files:
            review.append(f"{label}: no recognizable notice file; inspect upstream source")
        inventory.append({
            "name": name, "version": version, "source": package["source"],
            "license": license_expression, "license_file": declared and Path(declared).name,
            "authors": package.get("authors", []), "repository": package.get("repository"),
            "notice_files": files,
        })
    (output / "inventory.json").write_text(json.dumps(inventory, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (output / "REVIEW_REQUIRED.txt").write_text("\n".join(review) + ("\n" if review else ""), encoding="utf-8")
    print(f"Collected notice files for {len(packages)} locked dependencies; {len(review)} review flags", file=sys.stderr)
    if review:
        raise ValueError(f"Unresolved dependency notices listed in {output / 'REVIEW_REQUIRED.txt'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new output directory")
    args = parser.parse_args()
    rust_notice = os.environ.get("TERMSENSE_RUST_LIBRARY_NOTICE")
    if rust_notice:
        rust_notice = Path(rust_notice)
    else:
        sysroot = subprocess.check_output(
            [os.environ.get("RUSTC", "rustc"), "--print", "sysroot"], cwd=ROOT, text=True
        ).strip()
        rust_notice = Path(sysroot) / "share/doc/rust/COPYRIGHT-library.html"
    standard_library_notice = rust_notice.read_bytes()
    metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1"], cwd=ROOT))
    collect(metadata, args.output)
    (args.output / "RUST-COPYRIGHT-library.html").write_bytes(standard_library_notice)


if __name__ == "__main__":
    main()

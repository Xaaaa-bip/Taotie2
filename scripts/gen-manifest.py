#!/usr/bin/env python3
"""Generate and validate assets/manifest.json for ws-next.

Traverses assets/payloads, assets/templates, and (unless --no-runtime is given)
assets/runtime/java/classes, computing size/SHA-256 and inferring schema-aligned
`type` and `runtime` metadata per assets/schemas/assetpack-manifest.schema.json.
Uses Python 3.12 standard library only.
"""

from __future__ import annotations

import argparse
import collections
import datetime
import hashlib
import json
import os
import re
import sys
from pathlib import Path
from typing import Any

VALID_RUNTIMES = frozenset({"java", "generic"})
VALID_TYPES = frozenset(
    {
        "runtime_loader",
        "runtime_module",
        "template",
        "lib",
        "font",
        "data",
        "other",
    }
)
RUNTIME_MODULE_ACTIONS: dict[str, list[str]] = {
    "cmdexec": ["exec"],
    "fileman": ["list", "read", "write", "mkdir", "delete"],
}
IGNORED_FILENAMES = frozenset({".gitkeep", ".DS_Store", "Thumbs.db"})
SHA256_RE = re.compile(r"^[0-9a-fA-F]{64}$")


def sha256_file(path: Path) -> tuple[int, str]:
    h = hashlib.sha256()
    size = 0
    with path.open("rb") as fh:
        while True:
            chunk = fh.read(65536)
            if not chunk:
                break
            size += len(chunk)
            h.update(chunk)
    return size, h.hexdigest()


def classify_by_ext(ext: str) -> str:
    ext = ext.lower()
    if ext == ".jar":
        return "lib"
    if ext in {".csv", ".json", ".yaml", ".yml", ".txt", ".xml"}:
        return "data"
    if ext in {
        ".template",
        ".jsp",
        ".jspx",
        ".cshtml",
        ".ashx",
        ".asmx",
        ".aspx",
        ".soap",
        ".html",
        ".cs",
    }:
        return "template"
    if ext in {".woff", ".woff2", ".ttf", ".otf"}:
        return "font"
    return "other"


def classify_payload(rel_parts: tuple[str, ...]) -> tuple[str, str, str | None]:
    """Return (asset_type, runtime, optional_module) for a file under assets/payloads."""
    filename = rel_parts[-1]
    ext = Path(filename).suffix.lower()
    stem = Path(filename).stem

    if len(rel_parts) == 1:
        return classify_by_ext(ext), "generic", None

    top = rel_parts[0]

    # Shared runtime libraries under assets/payloads/lib/<runtime>/...
    if top == "lib":
        rt = rel_parts[1] if len(rel_parts) >= 3 and rel_parts[1] in VALID_RUNTIMES else "generic"
        return "lib", rt, None

    runtime = top if top in VALID_RUNTIMES else "generic"

    # Direct module file under assets/payloads/<runtime>/<module>.<ext>
    if len(rel_parts) == 2:
        return "payload_module", runtime, stem

    category = rel_parts[1]
    if category == "loader":
        return "payload_loader", runtime, None
    if category == "modules":
        return "payload_module", runtime, stem

    return classify_by_ext(ext), runtime, None


def classify_template(rel_parts: tuple[str, ...]) -> tuple[str, str]:
    """Return (asset_type, runtime) for a file under assets/templates."""
    runtime = rel_parts[0] if len(rel_parts) >= 2 and rel_parts[0] in VALID_RUNTIMES else "generic"
    return "template", runtime


def iter_files(root: Path) -> list[Path]:
    if not root.exists():
        return []
    found: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames.sort()
        for fname in sorted(filenames):
            if fname in IGNORED_FILENAMES:
                continue
            found.append(Path(dirpath) / fname)
    return found


def build_entries(repo_root: Path, include_runtime: bool) -> list[dict[str, Any]]:
    assets_dir = repo_root / "assets"
    entries: list[dict[str, Any]] = []

    if include_runtime:
        classes_dir = assets_dir / "runtime" / "java" / "classes"
        for fpath in iter_files(classes_dir):
            if fpath.suffix.lower() != ".class":
                continue
            rel_classes = fpath.relative_to(classes_dir).as_posix()
            rel_repo = fpath.relative_to(repo_root).as_posix()
            size, digest = sha256_file(fpath)
            class_name = rel_classes[:-6].replace("/", ".")

            entry: dict[str, Any] = {
                "name": rel_classes,
                "path": rel_repo,
                "size": size,
                "sha256": digest,
                "type": "runtime_loader",
                "runtime": "java",
                "class": class_name,
            }
            if rel_classes.startswith("wsnext/modules/"):
                entry["type"] = "runtime_module"
                mod_name = fpath.stem.lower()
                entry["module"] = mod_name
                if mod_name in RUNTIME_MODULE_ACTIONS:
                    entry["actions"] = list(RUNTIME_MODULE_ACTIONS[mod_name])
            entries.append(entry)

    payloads_dir = assets_dir / "payloads"
    for fpath in iter_files(payloads_dir):
        rel_payloads = fpath.relative_to(payloads_dir)
        rel_assets = fpath.relative_to(assets_dir).as_posix()
        rel_repo = fpath.relative_to(repo_root).as_posix()
        size, digest = sha256_file(fpath)
        asset_type, runtime, mod_name = classify_payload(rel_payloads.parts)

        entry = {
            "name": rel_assets,
            "path": rel_repo,
            "size": size,
            "sha256": digest,
            "type": asset_type,
            "runtime": runtime,
        }
        if mod_name:
            entry["module"] = mod_name
        entries.append(entry)

    templates_dir = assets_dir / "templates"
    for fpath in iter_files(templates_dir):
        rel_templates = fpath.relative_to(templates_dir)
        rel_assets = fpath.relative_to(assets_dir).as_posix()
        rel_repo = fpath.relative_to(repo_root).as_posix()
        size, digest = sha256_file(fpath)
        asset_type, runtime = classify_template(rel_templates.parts)

        entries.append(
            {
                "name": rel_assets,
                "path": rel_repo,
                "size": size,
                "sha256": digest,
                "type": asset_type,
                "runtime": runtime,
            }
        )

    entries.sort(key=lambda e: e["path"])
    return entries


def validate_against_schema(manifest: dict[str, Any], schema_path: Path) -> list[str]:
    """Validate manifest structure strictly against assetpack-manifest.schema.json."""
    errors: list[str] = []
    schema = json.loads(schema_path.read_text(encoding="utf-8"))

    allowed_top = set(schema["properties"].keys())
    for req in schema.get("required", []):
        if req not in manifest:
            errors.append(f"missing required top-level key: {req}")
    if schema.get("additionalProperties") is False:
        extra = set(manifest.keys()) - allowed_top
        if extra:
            errors.append(f"unexpected top-level keys: {sorted(extra)}")

    entries = manifest.get("entries")
    if not isinstance(entries, list):
        errors.append("entries must be a list")
        return errors

    if manifest.get("entry_count") != len(entries):
        errors.append(
            f"entry_count mismatch: {manifest.get('entry_count')} != {len(entries)}"
        )

    item_schema = schema["properties"]["entries"]["items"]
    allowed_item = set(item_schema["properties"].keys())
    required_item = item_schema.get("required", [])
    allowed_types = set(item_schema["properties"]["type"]["enum"])
    allowed_runtimes = set(item_schema["properties"]["runtime"]["enum"])

    seen_names: set[str] = set()
    seen_paths: set[str] = set()
    for idx, item in enumerate(entries):
        if not isinstance(item, dict):
            errors.append(f"entries[{idx}] must be an object")
            continue
        for req in required_item:
            if req not in item:
                errors.append(f"entries[{idx}] missing required key: {req}")
        if item_schema.get("additionalProperties") is False:
            extra = set(item.keys()) - allowed_item
            if extra:
                errors.append(f"entries[{idx}] unexpected keys: {sorted(extra)}")
        name = item.get("name", "")
        if not isinstance(name, str) or not name:
            errors.append(f"entries[{idx}].name must be non-empty string")
        elif name in seen_names:
            errors.append(f"duplicate entry name: {name}")
        else:
            seen_names.add(name)

        path = item.get("path")
        if path is not None:
            if not isinstance(path, str) or not path:
                errors.append(f"entries[{idx}].path must be non-empty string")
            elif path in seen_paths:
                errors.append(f"duplicate entry path: {path}")
            else:
                seen_paths.add(path)

        size = item.get("size")
        if not isinstance(size, int) or isinstance(size, bool) or size < 0:
            errors.append(f"entries[{idx}].size must be non-negative int")

        digest = item.get("sha256", "")
        if not isinstance(digest, str) or not SHA256_RE.match(digest):
            errors.append(f"entries[{idx}].sha256 invalid: {digest!r}")

        if "type" in item and item["type"] not in allowed_types:
            errors.append(f"entries[{idx}].type invalid: {item['type']!r}")
        if "runtime" in item and item["runtime"] not in allowed_runtimes:
            errors.append(f"entries[{idx}].runtime invalid: {item['runtime']!r}")
        if "actions" in item:
            actions = item["actions"]
            if (
                not isinstance(actions, list)
                or any(not isinstance(a, str) or not a for a in actions)
                or len(actions) != len(set(actions))
            ):
                errors.append(f"entries[{idx}].actions invalid: {actions!r}")

    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate assets/manifest.json")
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Repository root directory (default: parent of scripts/)",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help="Output manifest path (default: <repo-root>/assets/manifest.json)",
    )
    parser.add_argument(
        "--no-runtime",
        action="store_true",
        help="Exclude assets/runtime/java/classes and index only payloads + templates",
    )
    parser.add_argument(
        "--summary",
        action="store_true",
        help="Print breakdown statistics by type and runtime",
    )
    args = parser.parse_args()

    repo_root = args.repo_root.resolve()
    out_path = (args.out or (repo_root / "assets" / "manifest.json")).resolve()
    schema_path = repo_root / "assets" / "schemas" / "assetpack-manifest.schema.json"

    include_runtime = not args.no_runtime
    entries = build_entries(repo_root, include_runtime=include_runtime)
    generated_at = (
        datetime.datetime.now(datetime.timezone.utc)
        .replace(microsecond=0)
        .isoformat()
        .replace("+00:00", "Z")
    )
    source = (
        "assets/{runtime/java/classes,payloads,templates}"
        if include_runtime
        else "assets/{payloads,templates}"
    )

    manifest: dict[str, Any] = {
        "$schema": "./schemas/assetpack-manifest.schema.json",
        "schema_version": 1,
        "generated_at": generated_at,
        "source": source,
        "entry_count": len(entries),
        "entries": entries,
    }

    if schema_path.exists():
        errors = validate_against_schema(manifest, schema_path)
        if errors:
            for err in errors[:20]:
                print(f"SCHEMA ERROR: {err}", file=sys.stderr)
            print(f"Total schema errors: {len(errors)}", file=sys.stderr)
            return 1

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )

    total_bytes = sum(e["size"] for e in entries)
    print(
        f"Wrote {out_path.relative_to(repo_root).as_posix()}: "
        f"{len(entries)} entries, {total_bytes:,} bytes (schema OK)"
    )

    if args.summary:
        by_type = collections.Counter(e["type"] for e in entries)
        by_runtime = collections.Counter(e["runtime"] for e in entries)
        by_root = collections.Counter(e["path"].split("/")[1] for e in entries)
        print("By top dir:", dict(sorted(by_root.items())))
        print("By runtime:", dict(sorted(by_runtime.items())))
        print("By type:   ", dict(sorted(by_type.items())))

    return 0


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Measure how much of TDLib's client API Quill uses, from the code.

Reads the pins (src/pins.rs), the vendored schema (schema/td_api.tl), the
schema names of the TDLib before it (schema/td_api.previous-names.txt), the
agent policy's TON wallet words (src/agent/tools/td_policy.rs), the domain
map (scripts/tdlib-compat-domains.json) and every non-test Rust file under
src/. Writes tdlib-compat.json and two SVG cards, one for GitHub's dark theme
and one for its light theme.

What counts:
  * A method is used when some non-test, non-demo source builds a request
    with it: `"@type": "<method>"`.
  * An update is handled when its name appears as a string in such a file
    (the envelope parsers match on it).
  * Methods and updates in an excluded bucket (the TON wallet, bot-only API,
    TDLib's self-tests) are counted on their own and never in the totals.

Nothing here is typed in by hand: change the code or the schema and the
numbers follow. Standard library only.

Usage:
  scripts/tdlib_compat.py generate [--root DIR] [--out-dir DIR] [--generated-at ISO]
  scripts/tdlib_compat.py snapshot-names --schema PATH --version V --commit SHA
"""
import argparse
import datetime
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from xml.sax.saxutils import escape

SCHEMA_VERSION = 1
MANIFEST = "scripts/tdlib-compat-domains.json"
SCHEMA = "schema/td_api.tl"
PREVIOUS_NAMES = "schema/td_api.previous-names.txt"
PINS = "src/pins.rs"
POLICY = "src/agent/tools/td_policy.rs"
SCAN_ROOT = "src"
# Files that list TDLib names as data (pins, policy tables): naming a method
# there is not calling it.
NAME_LISTS = {PINS, POLICY}
PAGE = "https://shinycake.github.io/quill/#compatibility"
RECENT_LIMIT = 40


# ---------------------------------------------------------------- parsing


def parse_pins(text):
    """The TDLib version, commit and MTProto layer pinned in src/pins.rs."""

    def const(name, kind):
        pattern = rf'pub const {name}: &str =\s*"([^"]+)";' if kind == "str" else rf"pub const {name}: u32 = ([0-9_]+);"
        m = re.search(pattern, text)
        if not m:
            raise ValueError(f"{name} not found in {PINS}")
        return m.group(1) if kind == "str" else int(m.group(1).replace("_", ""))

    return {
        "version": const("TDLIB_CMAKE_VERSION", "str"),
        "commit": const("TDLIB_GIT_COMMIT", "str"),
        "mtproto_layer": const("TDLIB_MTPROTO_LAYER", "u32"),
        "schema_sha256": const("TD_API_TL_SHA256", "str"),
    }


_ENTRY = re.compile(r"^([a-z][A-Za-z0-9]*)(?:\s[^=]*)?=\s*([A-Za-z][A-Za-z0-9<>.]*)\s*;\s*$")


def _description(doc_lines):
    doc = " ".join(line.lstrip("/").lstrip("-") for line in doc_lines)
    m = re.search(r"@description\s(.*?)(?=\s@[a-z_]+\s|$)", doc)
    return m.group(1).strip() if m else ""


def parse_schema(text):
    """Constructors and functions of a td_api.tl, each with its description.

    Returns {"constructors": [...], "functions": [...]}, each entry a dict with
    name, result and description, in schema order. `//@class` lines and the
    built-in vector/double/string lines above the first description are kept
    out by the pattern (they have no lowercase-name = Type; shape or no doc).
    """
    if "---functions---" not in text:
        raise ValueError("td_api.tl has no ---functions--- line")
    out = {"constructors": [], "functions": []}
    section = "constructors"
    doc = []
    for line in text.splitlines():
        if line.startswith("---functions---"):
            section = "functions"
            doc = []
            continue
        if line.startswith("//"):
            if line.startswith("//@class"):
                continue
            doc.append(line)
            continue
        if not line.strip():
            continue
        m = _ENTRY.match(line)
        if m and doc:
            out[section].append({"name": m.group(1), "result": m.group(2), "description": _description(doc)})
        doc = []
    return out


def is_update(entry):
    return re.match(r"update[A-Z]", entry["name"]) is not None and entry["result"] == "Update"


def parse_previous_names(text):
    """schema/td_api.previous-names.txt: a header and `f name` / `c name` lines."""
    meta = {}
    names = {"functions": set(), "constructors": set()}
    for line in text.splitlines():
        if line.startswith("# "):
            key, _, value = line[2:].partition(": ")
            meta[key.strip()] = value.strip()
        elif line.startswith("f "):
            names["functions"].add(line[2:].strip())
        elif line.startswith("c "):
            names["constructors"].add(line[2:].strip())
    return meta, names


def snapshot_names(schema, version, commit):
    lines = [f"# version: {version}", f"# commit: {commit}"]
    lines += [f"c {e['name']}" for e in schema["constructors"]]
    lines += [f"f {e['name']}" for e in schema["functions"]]
    return "\n".join(lines) + "\n"


def parse_policy_words(text):
    """The TON_WALLET word list in src/agent/tools/td_policy.rs."""
    m = re.search(r"const TON_WALLET: &\[&str\] = &\[(.*?)\];", text, re.S)
    if not m:
        raise ValueError(f"TON_WALLET not found in {POLICY}")
    body = "\n".join(line.split("//", 1)[0] for line in m.group(1).splitlines())
    words = re.findall(r'"([^"]+)"', body)
    if not words:
        raise ValueError("TON_WALLET is empty")
    return words


# ---------------------------------------------------------------- scanning


def is_scanned(rel):
    """Non-test, non-demo Rust under src/, minus the files that list names as data."""
    if not rel.endswith(".rs") or rel in NAME_LISTS:
        return False
    parts = rel.split("/")
    name = parts[-1]
    if "tests" in parts[:-1] or name == "tests.rs" or name.startswith("tests_"):
        return False
    if name.endswith("_tests.rs") or "_tests_" in name:
        return False
    return not any("demo" in part for part in parts)


_CFG_TEST = re.compile(r"^#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod\s", re.M)
_REQUEST = re.compile(r'"@type"\s*:\s*"([a-z][A-Za-z0-9]*)"')
_REQUEST_IF = re.compile(r'"@type"\s*:\s*if\b[^{]*\{\s*"([a-z][A-Za-z0-9]*)"\s*\}\s*else\s*\{\s*"([a-z][A-Za-z0-9]*)"\s*\}')
_STRING = re.compile(r'"([a-z][A-Za-z0-9]*)"')


def strip_source(text):
    """Drop the #[cfg(test)] module at the end and whole-line comments."""
    m = _CFG_TEST.search(text)
    if m:
        text = text[: m.start()]
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))


def scan_source(text):
    """(request names, string literals) in one file's code."""
    code = strip_source(text)
    requests = set(_REQUEST.findall(code))
    for a, b in _REQUEST_IF.findall(code):
        requests.update((a, b))
    return requests, set(_STRING.findall(code))


def scan_tree(root):
    requests, strings, files = set(), set(), 0
    base = Path(root)
    for path in sorted((base / SCAN_ROOT).rglob("*.rs")):
        rel = path.relative_to(base).as_posix()
        if not is_scanned(rel):
            continue
        files += 1
        r, s = scan_source(path.read_text(encoding="utf-8", errors="replace"))
        requests |= r
        strings |= s
    return {"requests": requests, "strings": strings, "files": files}


# ---------------------------------------------------------------- classifying


def load_manifest(text):
    manifest = json.loads(text)
    ids = [d["id"] for d in manifest["domains"]]
    if len(ids) != len(set(ids)):
        raise ValueError("duplicate domain id in manifest")
    if manifest["fallback"] not in ids:
        raise ValueError("fallback domain is not in the manifest")
    if sorted(manifest["display"]) != sorted(ids):
        raise ValueError("display must list every domain once")
    for b in manifest["excluded"]:
        if b["rule"] != "policy-words" and not b["rule"].startswith("description:"):
            raise ValueError(f"excluded bucket {b['id']}: unknown rule {b['rule']!r}")
    for d in manifest["domains"]:
        d["_patterns"] = [re.compile(p) for p in d["match"]]
    return manifest


def excluded_bucket(entry, manifest, ton_words):
    for bucket in manifest["excluded"]:
        rule = bucket["rule"]
        if rule == "policy-words" and any(w in entry["name"] for w in ton_words):
            return bucket["id"]
        if rule.startswith("description:") and rule[len("description:"):] in entry["description"]:
            return bucket["id"]
    return None


def domain_of(name, manifest):
    for d in manifest["domains"]:
        if any(p.search(name) for p in d["_patterns"]):
            return d["id"]
    return manifest["fallback"]


def classify(entry, manifest, ton_words):
    """("excluded", bucket id) or ("domain", domain id) for a method or update."""
    bucket = excluded_bucket(entry, manifest, ton_words)
    if bucket:
        return "excluded", bucket
    return "domain", domain_of(entry["name"], manifest)


def evidence_holds(highlight, root, requests):
    for method in highlight.get("methods", []):
        if method not in requests:
            return False
    if "file" in highlight:
        path = Path(root) / highlight["file"]
        if not path.is_file():
            return False
        if not re.search(highlight["pattern"], path.read_text(encoding="utf-8", errors="replace")):
            return False
    return True


def pct(part, whole):
    return round(100.0 * part / whole, 1) if whole else 0.0


def build_report(*, pins, schema, schema_bytes, previous, manifest, ton_words, scan, root, generated_at, source_commit):
    prev_meta, prev_names = previous
    methods = schema["functions"]
    updates = [c for c in schema["constructors"] if is_update(c)]
    prev_known = bool(prev_names["functions"])
    added_functions = {e["name"] for e in methods if prev_known and e["name"] not in prev_names["functions"]}
    added_constructors = {
        e["name"] for e in schema["constructors"] if prev_known and e["name"] not in prev_names["constructors"]
    }
    removed = sorted(
        (prev_names["functions"] - {e["name"] for e in methods})
        | (prev_names["constructors"] - {e["name"] for e in schema["constructors"]})
    )

    domains = {
        d["id"]: {
            "id": d["id"],
            "label": d["label"],
            "blurb": d["blurb"],
            "methods": {"total": 0, "used": 0, "percent": 0.0},
            "updates": {"total": 0, "handled": 0},
            "highlights": [],
            "recent": [],
            "gaps": {"unused_methods": [], "unhandled_updates": []},
            "provenance": {"patterns": d["match"] or ["(everything no other domain matches)"]},
        }
        for d in manifest["domains"]
    }
    excluded = {
        b["id"]: {"id": b["id"], "label": b["label"], "reason": b["reason"], "rule": b["rule"], "methods": 0, "updates": 0, "examples": []}
        for b in manifest["excluded"]
    }

    for kind, entries in (("method", methods), ("update", updates)):
        for e in entries:
            where, bucket = classify(e, manifest, ton_words)
            if where == "excluded":
                ex = excluded[bucket]
                ex["methods" if kind == "method" else "updates"] += 1
                ex["examples"].append(e["name"])
                continue
            d = domains[bucket]
            if kind == "method":
                used = e["name"] in scan["requests"]
                d["methods"]["total"] += 1
                d["methods"]["used"] += used
                if not used:
                    d["gaps"]["unused_methods"].append(e["name"])
                if e["name"] in added_functions:
                    d["recent"].append({"name": e["name"], "kind": "method", "used": used})
            else:
                handled = e["name"] in scan["strings"]
                d["updates"]["total"] += 1
                d["updates"]["handled"] += handled
                if not handled:
                    d["gaps"]["unhandled_updates"].append(e["name"])
                if e["name"] in added_constructors:
                    d["recent"].append({"name": e["name"], "kind": "update", "used": handled})

    unmatched = []
    for spec in manifest["domains"]:
        d = domains[spec["id"]]
        d["methods"]["percent"] = pct(d["methods"]["used"], d["methods"]["total"])
        d["recent"] = sorted(d["recent"], key=lambda r: (not r["used"], r["name"]))[:RECENT_LIMIT]
        d["gaps"]["unused_methods"].sort()
        d["gaps"]["unhandled_updates"].sort()
        for h in spec.get("highlights", []):
            if evidence_holds(h, root, scan["requests"]):
                d["highlights"].append(h["text"])
            else:
                unmatched.append({"domain": spec["id"], "text": h["text"]})
    for ex in excluded.values():
        ex["count"] = ex["methods"] + ex["updates"]
        ex["examples"] = sorted(ex["examples"])[:12]
        del ex["rule"]

    order = manifest["display"]
    dlist = [domains[i] for i in order]
    client_methods = sum(d["methods"]["total"] for d in dlist)
    used_methods = sum(d["methods"]["used"] for d in dlist)
    client_updates = sum(d["updates"]["total"] for d in dlist)
    handled_updates = sum(d["updates"]["handled"] for d in dlist)
    recent_used = sum(1 for d in dlist for r in d["recent"] if r["used"])

    return {
        "schema_version": SCHEMA_VERSION,
        "generated_at": generated_at,
        "source": {"repository": "shinycake/quill", "commit": source_commit},
        "tdlib": {
            "version": pins["version"],
            "commit": pins["commit"],
            "mtproto_layer": pins["mtproto_layer"],
            "schema_sha256": pins["schema_sha256"],
            "schema_bytes": schema_bytes,
        },
        "schema": {
            "constructors": len(schema["constructors"]),
            "functions": len(methods),
            "updates": len(updates),
        },
        "since_previous": {
            "version": prev_meta.get("version"),
            "commit": prev_meta.get("commit"),
            "added_methods": len(added_functions),
            "added_constructors": len(added_constructors),
            "removed": len(removed),
            "recent_used": recent_used,
        },
        "summary": {
            "client_methods": client_methods,
            "methods_used": used_methods,
            "methods_percent": pct(used_methods, client_methods),
            "client_updates": client_updates,
            "updates_handled": handled_updates,
            "updates_percent": pct(handled_updates, client_updates),
            "excluded_methods": sum(e["methods"] for e in excluded.values()),
            "excluded_updates": sum(e["updates"] for e in excluded.values()),
        },
        "domains": dlist,
        "excluded": [excluded[b["id"]] for b in manifest["excluded"]],
        "provenance": {
            "pins": PINS,
            "schema": SCHEMA,
            "previous_names": PREVIOUS_NAMES,
            "policy": POLICY,
            "manifest": MANIFEST,
            "scanned": SCAN_ROOT + "/",
            "files_scanned": scan["files"],
            "method_rule": 'a non-test, non-demo file under src/ builds a request with "@type": "<method>"',
            "update_rule": "a non-test, non-demo file under src/ names the update as a string",
            "skipped": "tests (tests/, tests.rs, tests_*.rs, *_tests.rs, *_tests_*.rs, #[cfg(test)] modules), demos, comments, "
            + " and ".join(sorted(NAME_LISTS)),
            "unmatched_highlights": unmatched,
        },
    }


# ---------------------------------------------------------------- SVG

THEMES = {
    "dark": {
        "page": "#0d1117", "card": "#161b22", "border": "#30363d", "text": "#e6edf3",
        "muted": "#9198a1", "track": "#21262d", "bar": "#4493f8", "dot": "#3fb950",
    },
    "light": {
        "page": "#ffffff", "card": "#f6f8fa", "border": "#d1d9e0", "text": "#1f2328",
        "muted": "#59636e", "track": "#e1e6eb", "bar": "#0969da", "dot": "#1a7f37",
    },
}
FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', 'Noto Sans', Helvetica, Arial, sans-serif"
WIDTH = 820


def _t(x, y, text, *, size=12, fill, weight=None, anchor=None, extra=""):
    attrs = f'x="{x}" y="{y}" font-size="{size}" fill="{fill}"'
    if weight:
        attrs += f' font-weight="{weight}"'
    if anchor:
        attrs += f' text-anchor="{anchor}"'
    return f"<text {attrs}{extra}>{escape(str(text))}</text>"


def render_svg(report, theme):
    c = THEMES[theme]
    t = report["tdlib"]
    s = report["summary"]
    domains = report["domains"]
    rows = (len(domains) + 1) // 2
    top, row_h, pad = 70, 24, 20
    foot = top + rows * row_h + 8
    height = foot + 40
    col_w = (WIDTH - 2 * pad - 24) // 2
    label_w, count_w = 208, 60
    bar_w = col_w - label_w - count_w - 8

    title = f"TDLib {t['version']} · MTProto Layer {t['mtproto_layer']}"
    summary = f"{s['methods_used']:,} of {s['client_methods']:,} client methods used · {s['updates_handled']:,} of {s['client_updates']:,} updates handled"
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}" role="img" aria-labelledby="t d">',
        f"<title id=\"t\">Quill TDLib compatibility: {escape(title)}</title>",
        f"<desc id=\"d\">{escape(summary)}. Measured from Quill's source code against the pinned TDLib schema.</desc>",
        f'<rect width="{WIDTH}" height="{height}" fill="{c["page"]}"/>',
        f'<rect x="0.5" y="0.5" width="{WIDTH - 1}" height="{height - 1}" rx="10" fill="{c["card"]}" stroke="{c["border"]}"/>',
        f'<g font-family="{escape(FONT, {chr(39): "&apos;"})}">',
        f'<circle cx="{pad + 5}" cy="27" r="5" fill="{c["dot"]}"/>',
        _t(pad + 18, 32, title, size=15, fill=c["text"], weight="600"),
        _t(WIDTH - pad, 32, "Quill · TDLib compatibility", size=12, fill=c["muted"], anchor="end"),
        _t(pad, 54, summary, size=12, fill=c["muted"]),
    ]
    for i, d in enumerate(domains):
        col, row = divmod(i, rows)
        x = pad + col * (col_w + 24)
        y = top + row * row_h
        m = d["methods"]
        frac = m["used"] / m["total"] if m["total"] else 0.0
        bx = x + label_w
        out += [
            _t(x, y + 12, d["label"], size=12, fill=c["text"]),
            f'<rect x="{bx}" y="{y + 5}" width="{bar_w}" height="6" rx="3" fill="{c["track"]}"/>',
            f'<rect x="{bx}" y="{y + 5}" width="{round(bar_w * frac, 1)}" height="6" rx="3" fill="{c["bar"]}"/>',
            _t(x + col_w, y + 12, f"{m['used']}/{m['total']}", size=11.5, fill=c["muted"], anchor="end",
               extra=' font-variant-numeric="tabular-nums"'),
        ]
    ex = [e for e in report["excluded"]]
    ex_text = "Excluded by design: " + ", ".join(
        f"{e['label']} ({e['count']})" for e in ex
    )
    commit = (report["source"]["commit"] or "")[:7]
    out += [
        f'<line x1="{pad}" y1="{foot}" x2="{WIDTH - pad}" y2="{foot}" stroke="{c["border"]}"/>',
        _t(pad, foot + 22, ex_text, size=11, fill=c["muted"]),
        _t(WIDTH - pad, foot + 22, f"from src/ at {commit}" if commit else "from src/", size=11, fill=c["muted"], anchor="end"),
        "</g>",
        "</svg>",
    ]
    return "\n".join(out) + "\n"


# ---------------------------------------------------------------- CLI


def git(root, *args):
    try:
        res = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=False)
    except OSError:
        return None
    return res.stdout.strip() or None if res.returncode == 0 else None


def generate(root, out_dir, generated_at=None):
    root = Path(root)
    schema_raw = (root / SCHEMA).read_bytes()
    schema = parse_schema(schema_raw.decode("utf-8"))
    pins = parse_pins((root / PINS).read_text(encoding="utf-8"))
    prev_path = root / PREVIOUS_NAMES
    previous = parse_previous_names(prev_path.read_text(encoding="utf-8")) if prev_path.is_file() else ({}, {"functions": set(), "constructors": set()})
    manifest = load_manifest((root / MANIFEST).read_text(encoding="utf-8"))
    ton_words = parse_policy_words((root / POLICY).read_text(encoding="utf-8"))
    if hashlib.sha256(schema_raw).hexdigest() != pins["schema_sha256"]:
        raise ValueError(f"{SCHEMA} does not match TD_API_TL_SHA256 in {PINS}")
    source_commit = os.environ.get("GITHUB_SHA") or git(root, "rev-parse", "HEAD")
    if generated_at is None:
        epoch = os.environ.get("SOURCE_DATE_EPOCH")
        if epoch:
            generated_at = datetime.datetime.fromtimestamp(int(epoch), datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        else:
            generated_at = git(root, "log", "-1", "--format=%cd", "--date=format-local:%Y-%m-%dT%H:%M:%SZ")
    report = build_report(
        pins=pins,
        schema=schema,
        schema_bytes=len(schema_raw),
        previous=previous,
        manifest=manifest,
        ton_words=ton_words,
        scan=scan_tree(root),
        root=root,
        generated_at=generated_at,
        source_commit=source_commit,
    )
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    (out / "tdlib-compat.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for theme in THEMES:
        (out / f"tdlib-compat-{theme}.svg").write_text(render_svg(report, theme), encoding="utf-8")
    return report


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("generate", help="write tdlib-compat.json and the SVG cards")
    g.add_argument("--root", default=str(Path(__file__).resolve().parent.parent))
    g.add_argument("--out-dir", default="site/data")
    g.add_argument("--generated-at", help="ISO time to stamp (default: SOURCE_DATE_EPOCH, else the HEAD commit time)")
    s = sub.add_parser("snapshot-names", help="print the names in a td_api.tl, for schema/td_api.previous-names.txt")
    s.add_argument("--schema", required=True)
    s.add_argument("--version", required=True)
    s.add_argument("--commit", required=True)
    args = ap.parse_args(argv)
    if args.cmd == "snapshot-names":
        schema = parse_schema(Path(args.schema).read_text(encoding="utf-8"))
        sys.stdout.write(snapshot_names(schema, args.version, args.commit))
        return 0
    report = generate(args.root, args.out_dir, args.generated_at)
    s = report["summary"]
    print(
        f"tdlib-compat: TDLib {report['tdlib']['version']} layer {report['tdlib']['mtproto_layer']}: "
        f"{s['methods_used']}/{s['client_methods']} client methods used ({s['methods_percent']}%), "
        f"{s['updates_handled']}/{s['client_updates']} updates handled, "
        f"{s['excluded_methods']} methods and {s['excluded_updates']} updates excluded by design"
    )
    for h in report["provenance"]["unmatched_highlights"]:
        print(f"tdlib-compat: highlight not shown, evidence missing: [{h['domain']}] {h['text']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

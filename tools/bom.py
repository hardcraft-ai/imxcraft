#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""bom.py – what the programs are made of, and what is known to be wrong with it.

bom.py make OUT NAME=DIR@TARGET[:PACKAGE,...] ...
    OUT/NAME.cdx.json: a bill of materials (CycloneDX) of what is in the program, from `cargo tree` for that target. Without packages: all of DIR
bom.py check [--accepted FILE] FILE ...
    Asks OSV.dev about every part. FILE is a Cargo.lock, a .cdx.json, or the `packages` list of a lean image. Only names and versions of public parts
    are sent. Exit 1 when something is known to be wrong and a version without it exists. FILE of accepted ones: an ID and the reason, one a line.
"""
import concurrent.futures, json, os, re, subprocess, sys, tomllib, urllib.parse, urllib.request
API = "https://api.osv.dev/v1/"
CRATES = "registry+https://github.com/rust-lang/crates.io-index"


def crates(folder, target, packages):
    a = ["cargo", "tree", "--locked", "-e", "normal", "--target", target, "--prefix", "none", "-f", "{p}\t{l}"]
    for p in packages: a += ["-p", p]
    found = {}
    for l in subprocess.run(a if packages else a + ["--workspace"], cwd=folder, capture_output=True, text=True, check=True).stdout.splitlines():
        m = re.match(r"(\S+) v(\S+)([^\t]*)\t(.*)", l)
        if m: found[m[1], m[2]] = ("(/" in m[3], m[4].replace(" (*)", ""))  # a path: a part of our own
    return found


def make(out, wanted):
    os.makedirs(out, exist_ok=True)
    for w in wanted:
        name, rest = w.split("=", 1); folder, target = rest.split("@", 1); target, _, packages = target.partition(":")
        parts = []
        for (n, v), (own, licence) in sorted(crates(folder, target, [p for p in packages.split(",") if p]).items()):
            c = {"type": "application" if own else "library", "name": n, "version": v}
            if licence: c["licenses"] = [{"expression": licence.replace("/", " OR ")}]
            if not own: c["purl"] = f"pkg:cargo/{n}@{urllib.parse.quote(v)}"
            parts.append(c)
        version = subprocess.run(["git", "-C", folder, "describe", "--always", "--dirty"], capture_output=True, text=True).stdout.strip()
        bom = {"bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1, "metadata": {"component": {"type": "application", "name": name, "version": version}, "properties": [{"name": "target", "value": target}]}, "components": parts}
        with open(f"{out}/{name}.cdx.json", "w") as f: json.dump(bom, f, indent=1); f.write("\n")
        print(f"{name}: {len(parts)} parts, {sum('purl' in p for p in parts)} of others")


def parts_of(path):
    """(ecosystem, name, version) of every part that somebody else made."""
    if path.endswith(".lock"):
        with open(path, "rb") as f: return {("crates.io", p["name"], p["version"]) for p in tomllib.load(f)["package"] if p.get("source") == CRATES}
    with open(path) as f: text = f.read()
    if path.endswith(".json"):
        return {("crates.io", c["name"], c["version"]) for c in json.loads(text)["components"] if c.get("purl", "").startswith("pkg:cargo/")}
    # package, version, source package, its version
    return {("Debian:13", l.split()[2], l.split()[3]) for l in text.splitlines() if l.strip()}


def ask(path, body=None):
    r = urllib.request.Request(API + path, json.dumps(body).encode() if body else None, {"Content-Type": "application/json", "User-Agent": "bom-check"})
    with urllib.request.urlopen(r, timeout=30) as a: return json.load(a)


def known(parts):
    """The numbers of what is known of each part."""
    found, queue = {}, [(p, None) for p in sorted(parts)]
    while queue:
        now, queue = queue[:500], queue[500:]
        q = [{"package": {"ecosystem": e, "name": n}, "version": v, **({"page_token": t} if t else {})} for (e, n, v), t in now]
        for (p, _), r in zip(now, ask("querybatch", {"queries": q})["results"], strict=True):
            found.setdefault(p, []).extend(v["id"] for v in r.get("vulns", []))
            if r.get("next_page_token"): queue.append((p, r["next_page_token"]))
    return {p: ids for p, ids in found.items() if ids}


def judge(part, v):
    """In which version it is put right (None: in none), how bad, and what it is."""
    fixed = [e["fixed"] for a in v.get("affected", []) if (a["package"]["ecosystem"], a["package"]["name"]) == part[:2] for r in a.get("ranges", []) for e in r["events"] if "fixed" in e]
    kind = next((a["database_specific"]["informational"] for a in v.get("affected", []) if a.get("database_specific", {}).get("informational")), "")
    how = v.get("database_specific", {}).get("severity") or kind or v.get("ecosystem_specific", {}).get("urgency") or ""
    return fixed[-1] if fixed else None, how.lower(), (v.get("summary") or v.get("details", "")).split("\n")[0][:110]


def check(paths, accepted):
    where, base = {}, os.path.commonpath([os.path.dirname(os.path.abspath(p)) for p in paths])
    for p in paths:
        for part in parts_of(p): where.setdefault(part, []).append(os.path.relpath(os.path.abspath(p), base))
    found = known(where)
    ids = sorted({i for l in found.values() for i in l})
    with concurrent.futures.ThreadPoolExecutor(8) as pool: about = dict(zip(ids, pool.map(lambda i: ask("vulns/" + i), ids)))
    act, open_, used = [], {}, set()
    for part, l in sorted(found.items()):
        seen = set()
        for i in l:
            v = about[i]; names = {i, *v.get("aliases", []), *v.get("upstream", [])}
            if v.get("withdrawn") or names & seen: continue  # the same thing under another number
            seen |= names
            fixed, how, what = judge(part, v)
            reason = next((accepted[n] for n in names if n in accepted), None)
            used |= names
            if reason: print(f"accepted  {part[1]} {part[2]}  {i}: {reason}")
            elif fixed or part[0] == "crates.io": act.append((part, i, fixed, how, what))
            else: open_.setdefault(part, []).append(i)
    for (e, n, v), i, fixed, how, what in act:
        print(f"{'TO FIX' if fixed else 'NOTE  '}  {n} {v}  {i} {how}: {what}\n          " + (f"put right in {fixed}; " if fixed else "no version without it; ") + "in " + ", ".join(where[e, n, v]))
    for (e, n, v), l in open_.items(): print(f"open      {n} {v}: {len(l)} known, none put right in {e} yet")
    for i in accepted.keys() - used: print(f"no longer needed among the accepted: {i}")
    n = sum(f is not None for _, _, f, _, _ in act)
    print(f"{len(where)} parts, {n} to fix, {len(act) - n} notes, {sum(map(len, open_.values()))} open")
    return 1 if n else 0


if __name__ == "__main__":
    a = sys.argv[1:]
    if len(a) >= 3 and a[0] == "make": make(a[1], a[2:])
    elif len(a) >= 2 and a[0] == "check":
        ok = {}
        if a[1] == "--accepted":
            with open(a[2]) as f: ok = dict(l.split(None, 1) for l in f.read().splitlines() if l.strip() and not l.startswith("#"))
            a = a[:1] + a[3:]
        sys.exit(check(a[1:], ok))
    else: sys.exit(__doc__)

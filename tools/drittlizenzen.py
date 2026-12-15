"""Lizenzen der Rust-Abhängigkeiten an dist/THIRD-PARTY-NOTICES.txt anhängen (läuft in der Release-Pipeline).

Erfasst werden nur Crates, die in den Exen landen: normale Abhängigkeiten von afv-win und afv-cad für Windows (nicht dev/build).
Je Crate Name, Version, Lizenz und Quelle, danach die Lizenztexte (gleiche Texte nur einmal, mit Liste der Crates).
Ohne Zusatzwerkzeuge: nutzt cargo metadata und die Dateien in ~/.cargo/registry (nach dem Build vorhanden).
Aufruf: python tools/drittlizenzen.py [Zieldatei]
"""
import json, os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "dist", "THIRD-PARTY-NOTICES.txt")
LIC = re.compile(r"^(licen[cs]e|copying|notice|copyright|third[-_]party[-_]notices)([-_.].*)?$", re.I)
# Lizenzen, bei denen der Lauf scheitert (Copyleft über die Datei hinaus oder nur nichtkommerziell)
RISKY = re.compile(r"\b(A?GPL|LGPL)|\bNC\b|non-?commercial|CC-BY-NC", re.I)

# Urheberangaben laut Recht (die authors-Felder der Crates sind dafür zu ungenau).
GIT_AUTHORS = {"truck": "RICOS Co. Ltd. and truck contributors"}
GIT_LICENSES = {"truck": "Apache-2.0"}
MPL_AUTHORS = {"ifc-lite-core": "LTplus AG and ifc-lite contributors", "ifc-lite-geometry": "LTplus AG and ifc-lite contributors"}


def license_files(folder):
    try:
        names = sorted(n for n in os.listdir(folder) if LIC.match(n) and os.path.isfile(os.path.join(folder, n)))
    except OSError:
        return []
    out = []
    for n in names:
        with open(os.path.join(folder, n), encoding="utf-8", errors="replace") as f:
            out.append(f.read().strip().replace("\r\n", "\n"))
    return out


def main():
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
        cwd=ROOT, encoding="utf-8"))
    pk = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, todo = set(), [i for i, p in pk.items() if p["name"] in ("afv-win", "afv-cad")]
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    rows = []
    for i in seen:
        p = pk[i]
        if p["source"] is None:  # eigene Crates
            continue
        lic = p.get("license") or "unbekannt"
        folder = os.path.dirname(p["manifest_path"])
        files = license_files(folder)
        src = p["source"]
        if src.startswith("git+"):
            # Aus git (Commit gepinnt): Lizenz liegt meist nur im Wurzelordner des Repos.
            up = folder
            while not files and os.path.dirname(up) != up and os.path.basename(os.path.dirname(up)) != "checkouts":
                up = os.path.dirname(up)
                files = license_files(up)
            url, _, commit = src[4:].partition("#")
            url = url.split("?")[0]
            # Ohne eigenes license-Feld gilt die Lizenz des Repos (bei truck: LICENSE im Wurzelordner, Apache-2.0).
            lic = p.get("license") or GIT_LICENSES.get(p["name"].split("-")[0], lic)
            p["repository"] = p.get("repository") or url
            who = GIT_AUTHORS.get(p["name"].split("-")[0], ", ".join(p.get("authors") or []) or "siehe Quelltext")
            files.insert(0, f"{p['name']} {p['version']} ({lic}), Urheber: {who}\n"
                            f"Quelltext: {url}, Commit {commit}\nUnverändert verwendet.")
        if "MPL" in lic:
            # MPL-2.0: Urheber und Quelltext genau dieser Version nennen (Auflage Recht).
            who = MPL_AUTHORS.get(p["name"]) or ", ".join(p.get("authors") or []) or "siehe Quelltext"
            files.insert(0, f"{p['name']} {p['version']} (MPL-2.0), Urheber: {who}\n"
                            f"Quelltext dieser Version: https://crates.io/api/v1/crates/{p['name']}/{p['version']}/download\n"
                            f"Unverändert verwendet.")
        rows.append((p["name"], p["version"], lic, p.get("repository") or "", files))
    rows.sort(key=lambda r: (r[0].lower(), r[1]))
    texts = {}
    for name, ver, _, _, files in rows:
        for t in files:
            texts.setdefault(t, []).append(f"{name} {ver}")
    lines = ["", "", "=" * 100, f"Rust-Bibliotheken ({len(rows)} Crates)", "=" * 100, ""]
    lines += [f"{n} {v}  –  {l}" + (f"  –  {r}" if r else "") for n, v, l, r, _ in rows]
    for t, users in sorted(texts.items(), key=lambda x: x[1][0].lower()):
        lines += ["", "", "-" * 100, "Gilt für: " + ", ".join(users), "-" * 100, "", t]
    missing = [f"{r[0]} {r[1]}" for r in rows if not r[4]]
    if missing:
        lines += ["", "Ohne eigene Lizenzdatei im Paket (Lizenz laut Angabe oben, Standardtext gilt): " + ", ".join(missing)]
    with open(OUT, "a", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    bad = [f"{r[0]} {r[1]} ({r[2]})" for r in rows if RISKY.search(r[2]) and " OR " not in r[2]]
    print(f"{OUT}: {len(rows)} Crates, {len(texts)} Lizenztexte, ohne Datei: {len(missing)}")
    if bad:
        sys.exit("Lizenz prüfen: " + ", ".join(bad))


if __name__ == "__main__":
    main()

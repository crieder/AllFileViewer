"""Release-Paket bauen: ZIP aus dist/, SHA-256, ECDSA-Signatur, latest.json (läuft in der Release-Pipeline).

Aufruf: python tools/release.py <schlüssel.pem> <ausgabeordner>
        python tools/release.py --ohne-signatur <ausgabeordner>   (nur ZIP und Setup, zum Testen)
  - Produktname und Dateiname aus crates/afv-core/src/lib.rs (product_name!/product_file!), Version aus Cargo.toml
  - Paket: <ausgabe>/<version>/<Produkt>-<version>-win-x64.zip (Exe, afv-cad.exe, pdfium.dll, LICENSE.txt, NOTICE.txt, THIRD-PARTY-NOTICES.txt)
  - Setup: <ausgabe>/<version>/<Produkt>-<version>-setup.exe = afv-setup.exe + ZIP + Länge (u64 LE) + b"AFVSETUP"
    (kleiner Setup-Starter, siehe crates/afv-setup)
  - Signatur: ECDSA P-256 über SHA-256 von „<version>\n<sha256 der ZIP>“, als r‖s Base64
    (prüft die App mit Windows CNG, siehe Release::signed_message)
  - Der öffentliche Teil des Schlüssels muss PUBLIC_KEY in crates/afv-win/src/update.rs entsprechen
  - Versionshinweise: Abschnitt „## <version>“ aus CHANGELOG.md, Unterabschnitte „### Deutsch“/„### English“
Benötigt openssl (in Git für Windows enthalten).
"""
import base64, datetime, hashlib, json, os, re, subprocess, sys, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def read(p):
    with open(os.path.join(ROOT, p), encoding="utf-8") as f:
        return f.read()


def product():
    lib = read("crates/afv-core/src/lib.rs")
    name = re.search(r'macro_rules! product_name \{\s*\(\) => \{\s*"([^"]+)"', lib).group(1)
    file = re.search(r'macro_rules! product_file \{\s*\(\) => \{\s*"([^"]+)"', lib).group(1)
    base = re.search(r'UPDATE_BASE: &str = concat!\("([^"]+)"', read("crates/afv-core/src/update.rs")).group(1) + file
    bin_name = re.search(r'\[\[bin\]\]\s*name = "([^"]+)"', read("crates/afv-win/Cargo.toml")).group(1)
    if bin_name != file:
        sys.exit(f"product_file! ({file}) passt nicht zu [[bin]] name ({bin_name})")
    version = re.search(r'^\[workspace\.package\][^\[]*?^version = "([^"]+)"', read("Cargo.toml"), re.M | re.S).group(1)
    return name, file, base, version


def der_to_raw(der):
    """ECDSA-Signatur DER (SEQUENCE { INTEGER r, INTEGER s }) → 64 Bytes r‖s."""
    def integer(b, i):
        assert b[i] == 0x02
        n = b[i + 1]
        v = b[i + 2:i + 2 + n].lstrip(b"\0")
        assert len(v) <= 32
        return v.rjust(32, b"\0"), i + 2 + n
    assert der[0] == 0x30
    i = 2 if der[1] < 0x80 else 2 + (der[1] & 0x7F)
    r, i = integer(der, i)
    s, _ = integer(der, i)
    return r + s


def public_key_hex(pem):
    der = subprocess.check_output(["openssl", "ec", "-in", pem, "-pubout", "-outform", "DER"], stderr=subprocess.DEVNULL)
    # SubjectPublicKeyInfo für P-256 endet mit 04‖X‖Y
    assert der[-65] == 0x04
    return der[-64:].hex()


def notes(version):
    text = read("CHANGELOG.md").replace("\r\n", "\n")
    m = re.search(rf"^## \[?{re.escape(version)}\]?[^\n]*\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not m:
        return ""
    out = []
    for lang, head in (("de", "Deutsch"), ("en", "English")):
        sub = re.search(rf"^### {head}\n(.*?)(?=^### |\Z)", m.group(1), re.M | re.S)
        if sub and sub.group(1).strip():
            out.append(f"[{lang}]\n" + sub.group(1).strip().replace("**", ""))
    return "\n".join(out) or m.group(1).strip()


def changes(version):
    """Gegliederte Hinweise der letzten 3 Versionen aus docs/AENDERUNGEN.json (neueste zuerst)."""
    path = os.path.join(ROOT, "docs", "AENDERUNGEN.json")
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    if not data or data[0].get("version") != version:
        print(f"::warning::docs/AENDERUNGEN.json beginnt nicht mit {version}")
    for c in data:
        for group in ("new", "improved", "fixed"):
            items = c.get(group, [])
            for p in items:
                for lang in ("de", "en"):
                    pair = p.get(lang) or p.get("de") or ["", ""]
                    head, rest = (list(pair) + ["", ""])[:2]
                    if len(head) > 24 or len(rest) > 72 or rest.endswith("."):
                        print(f"::warning::AENDERUNGEN.json {c['version']}: „{head}“ zu lang oder mit Punkt")
        if sum(len(c.get(g, [])) for g in ("new", "improved", "fixed")) > 6:
            print(f"::warning::AENDERUNGEN.json {c['version']}: mehr als 6 Punkte")
    return data[:3]


def changes_from(listed_changes):
    """Version vor dem ältesten Eintrag in changes (aus den Überschriften im CHANGELOG)."""
    listed = [c["version"] for c in listed_changes]
    if not listed:
        return ""
    all_versions = re.findall(r"^## \[?([0-9][^\]\s]*)\]?", read("CHANGELOG.md").replace("\r\n", "\n"), re.M)
    if listed[-1] not in all_versions:
        return ""
    i = all_versions.index(listed[-1]) + 1
    return all_versions[i] if i < len(all_versions) else ""


# Inhalt des Pakets; None = das Programm selbst.
FILES = (None, "afv-cad.exe", "pdfium.dll", "LICENSE.txt", "NOTICE.txt", "THIRD-PARTY-NOTICES.txt")


def packages(out):
    """ZIP und Setup-Exe in <out>/<version>/; gibt (Pfad der ZIP, Name der ZIP, Name des Setups) zurück."""
    name, file, _, version = product()
    vdir = os.path.join(out, version)
    os.makedirs(vdir, exist_ok=True)
    pkg = f"{name}-{version}-win-x64.zip"
    zpath = os.path.join(vdir, pkg)
    dist = os.path.join(ROOT, "dist")
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in FILES:
            f = f or f"{file}.exe"
            z.write(os.path.join(dist, f), f)
    data = open(zpath, "rb").read()
    setup = f"{name}-{version}-setup.exe"
    with open(os.path.join(vdir, setup), "wb") as f:
        f.write(open(os.path.join(dist, "afv-setup.exe"), "rb").read())
        f.write(data)
        f.write(len(data).to_bytes(8, "little") + b"AFVSETUP")
    for p in (pkg, setup):
        b = open(os.path.join(vdir, p), "rb").read()
        print(f"{p}: {len(b):,} Bytes, SHA-256 {hashlib.sha256(b).hexdigest()}")
    return zpath, pkg, setup


# Bis 1.9.4 hieß das Programm AllFileViewer. Dessen Updater nimmt nur Pakete unter /allfileviewer/ und
# sucht darin allfileviewer.exe. Für genau diese Version entsteht deshalb ein zweites, sonst gleiches Paket;
# die alte Adresse zeigt danach für immer darauf und wird nie wieder geändert.
BRIDGE_VERSION = "1.9.5"
OLD_NAME, OLD_FILE = "AllFileViewer", "allfileviewer"


def bridge(out):
    """Umstiegspaket <out>/umstieg/<version>/…zip; gibt den Pfad zurück."""
    _, file, _, version = product()
    vdir = os.path.join(out, "umstieg", version)
    os.makedirs(vdir, exist_ok=True)
    path = os.path.join(vdir, f"{OLD_NAME}-{version}-win-x64.zip")
    dist = os.path.join(ROOT, "dist")
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in FILES:
            z.write(os.path.join(dist, f"{file}.exe" if f is None else f), f"{OLD_FILE}.exe" if f is None else f)
    return path


def sign(pem, version, digest):
    der = subprocess.run(["openssl", "dgst", "-sha256", "-sign", pem], input=f"{version}\n{digest}".encode(), capture_output=True, check=True).stdout
    return base64.b64encode(der_to_raw(der)).decode()


def main():
    if sys.argv[1] == "--ohne-signatur":
        packages(sys.argv[2])
        if product()[3] == BRIDGE_VERSION:
            bridge(sys.argv[2])
        return
    # Testfassung (Statistik an einen Testserver, siehe crates/afv-win/src/usage.rs) nie veröffentlichen.
    if os.environ.get("AFV_STATISTIK_TESTPORT") is not None:
        sys.exit("AFV_STATISTIK_TESTPORT ist gesetzt: Testfassungen werden nicht signiert")
    pem, out = sys.argv[1], sys.argv[2]
    name, file, base, version = product()
    key = re.search(r'const PUBLIC_KEY: &str = "([0-9a-fA-F]*)";', read("crates/afv-win/src/update.rs")).group(1).lower()
    if public_key_hex(pem) != key:
        sys.exit("Der Signierschlüssel passt nicht zu PUBLIC_KEY in crates/afv-win/src/update.rs")
    zpath, pkg, setup = packages(out)
    data = open(zpath, "rb").read()
    digest = hashlib.sha256(data).hexdigest()
    listed = changes(version)
    latest = {
        "version": version,
        "notes": notes(version),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "url": f"{base}/{version}/{pkg}",
        # Für die Website (Download-Knopf); die App lädt beim Update die ZIP.
        "setup_url": f"{base}/{version}/{setup}",
        "sha256": digest,
        "signature": sign(pem, version, digest),
        "changes": listed,
        "changes_from": changes_from(listed),
    }
    if not latest["notes"]:
        print(f"::warning::Keine Versionshinweise für {version} im CHANGELOG")
    with open(os.path.join(out, "latest.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(latest, f, ensure_ascii=False, indent=2)
    has_bridge = version == BRIDGE_VERSION
    if has_bridge:
        path = bridge(out)
        digest = hashlib.sha256(open(path, "rb").read()).hexdigest()
        old_base = base[: -len(file)] + OLD_FILE
        old = latest | {"url": f"{old_base}/{version}/{os.path.basename(path)}", "sha256": digest, "signature": sign(pem, version, digest)}
        with open(os.path.join(out, "umstieg", "latest.json"), "w", encoding="utf-8", newline="\n") as f:
            json.dump(old, f, ensure_ascii=False, indent=2)
        print(f"Umstiegspaket: {os.path.basename(path)}, SHA-256 {digest}")
    gh = os.environ.get("GITHUB_OUTPUT")
    if gh:
        with open(gh, "a", encoding="utf-8") as f:
            f.write(f"version={version}\nbase={base}\nproduct={name}\nfile={file}\npackage={pkg}\nsetup={setup}\nbridge={int(has_bridge)}\n")


if __name__ == "__main__":
    main()

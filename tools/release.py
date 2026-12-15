"""Release-Paket bauen: ZIP aus dist/, SHA-256, ECDSA-Signatur, latest.json (läuft in der Release-Pipeline).

Aufruf: python tools/release.py <schlüssel.pem> <ausgabeordner>
  - Produktname und Dateiname aus crates/afv-core/src/lib.rs (product_name!/product_file!), Version aus Cargo.toml
  - Paket: <ausgabe>/<version>/<Produkt>-<version>-win-x64.zip (Exe, afv-cad.exe, pdfium.dll, LICENSE.txt, THIRD-PARTY-NOTICES.txt)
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


def main():
    pem, out = sys.argv[1], sys.argv[2]
    name, file, base, version = product()
    key = re.search(r'const PUBLIC_KEY: &str = "([0-9a-fA-F]*)";', read("crates/afv-win/src/update.rs")).group(1).lower()
    if public_key_hex(pem) != key:
        sys.exit("Der Signierschlüssel passt nicht zu PUBLIC_KEY in crates/afv-win/src/update.rs")
    vdir = os.path.join(out, version)
    os.makedirs(vdir, exist_ok=True)
    pkg = f"{name}-{version}-win-x64.zip"
    zpath = os.path.join(vdir, pkg)
    dist = os.path.join(ROOT, "dist")
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in (f"{file}.exe", "afv-cad.exe", "pdfium.dll", "LICENSE.txt", "THIRD-PARTY-NOTICES.txt"):
            z.write(os.path.join(dist, f), f)
    data = open(zpath, "rb").read()
    digest = hashlib.sha256(data).hexdigest()
    signed = f"{version}\n{digest}".encode()
    der = subprocess.run(["openssl", "dgst", "-sha256", "-sign", pem], input=signed, capture_output=True, check=True).stdout
    latest = {
        "version": version,
        "notes": notes(version),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "url": f"{base}/{version}/{pkg}",
        "sha256": digest,
        "signature": base64.b64encode(der_to_raw(der)).decode(),
    }
    if not latest["notes"]:
        print(f"::warning::Keine Versionshinweise für {version} im CHANGELOG")
    with open(os.path.join(out, "latest.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(latest, f, ensure_ascii=False, indent=2)
    print(f"{pkg}: {len(data):,} Bytes, SHA-256 {latest['sha256']}")
    gh = os.environ.get("GITHUB_OUTPUT")
    if gh:
        with open(gh, "a", encoding="utf-8") as f:
            f.write(f"version={version}\nbase={base}\nproduct={name}\nfile={file}\npackage={pkg}\n")


if __name__ == "__main__":
    main()

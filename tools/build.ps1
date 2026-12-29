# Build von AllroundFileViewer: Tests, Release-Build, PDFium (geprüfte SHA-256), Lizenzhinweise.
# Ergebnis: dist\ mit allroundfileviewer.exe, afv-cad.exe (STEP/IFC), afv-setup.exe (Setup-Starter), pdfium.dll, LICENSE.txt, NOTICE.txt und THIRD-PARTY-NOTICES.txt
param([switch]$SkipTests)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
# Mit dieser Variable entsteht eine Testfassung (Statistik an einen Testserver), nie ein Release.
if (Test-Path Env:AFV_STATISTIK_TESTPORT) { throw 'AFV_STATISTIK_TESTPORT ist gesetzt: damit entsteht eine Testfassung, kein Release' }

# PDFium-Binärpaket holen (nur einmal je Version), Version und SHA256 stehen in vendor-pdfium.sha256
$PdfiumTag, $PdfiumFile, $PdfiumSha = (Get-Content (Join-Path $root 'vendor-pdfium.sha256') -First 1) -split ' '
$vendor = Join-Path $root 'vendor\pdfium'
$stamp = Join-Path $vendor 'TAG'
if (-not (Test-Path $stamp) -or (Get-Content $stamp) -ne $PdfiumTag) {
    if (Test-Path $vendor) { Remove-Item -Recurse -Force $vendor }
    New-Item -ItemType Directory -Force $vendor | Out-Null
    $tgz = Join-Path $vendor 'pdfium.tgz'
    Invoke-WebRequest -UseBasicParsing "https://github.com/bblanchon/pdfium-binaries/releases/download/$PdfiumTag/$PdfiumFile" -OutFile $tgz
    $sha = (Get-FileHash $tgz -Algorithm SHA256).Hash
    if ($sha -ne $PdfiumSha) { throw "PDFium-SHA256 stimmt nicht: $sha" }
    tar -xzf $tgz -C $vendor
    Remove-Item $tgz
    Set-Content $stamp $PdfiumTag
}

# Warnungen sind Fehler (VM- und Release-Build): eine Warnung kann ein echter Fehler sein, etwa ein
# nicht importierter Name, der in einem match zur Bindung wird und alle folgenden Zweige schluckt.
# Fremde Crates betrifft das nicht, cargo deckelt ihre Lints.
# crt-static: Laufzeit von Visual C++ einbauen. Ohne sie startet kein Programm auf einem Windows, dem
# VCRUNTIME140.dll fehlt, etwa frisch installiert.
$env:RUSTFLAGS = '-D warnings -C target-feature=+crt-static'
# cargo schreibt Fortschritt nach stderr; über cmd aufrufen, sonst bricht PowerShell 5 bei 'Stop' ab.
if (-not $SkipTests) {
    cmd /c "cargo test -p afv-core --release 2>&1"; if ($LASTEXITCODE) { exit $LASTEXITCODE }
    cmd /c "cargo test -p afv-win --release 2>&1"; if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
cmd /c "cargo build -p afv-win --release 2>&1"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# Eigener Aufruf: sonst schaltet cargo die Features step/ifc von afv-core auch für den Viewer ein.
cmd /c "cargo build -p afv-cad --release 2>&1"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# Setup-Starter (nicht in der ZIP; tools/release.py hängt die ZIP an ihn an).
cmd /c "cargo build -p afv-setup --release 2>&1"
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$dist = Join-Path $root 'dist'
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory $dist | Out-Null
Copy-Item 'target\release\allroundfileviewer.exe' $dist
Copy-Item 'target\release\afv-cad.exe' $dist
Copy-Item 'target\release\afv-setup.exe' $dist
Copy-Item (Join-Path $vendor 'bin\pdfium.dll') $dist
# Kein Programm und keine DLL im Paket darf die Laufzeit von Visual C++ brauchen (auch nicht VCRUNTIME140_1.dll).
foreach ($f in Get-ChildItem $dist -File | Where-Object Extension -in '.exe', '.dll') {
    if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($f.FullName)) -match 'VCRUNTIME\d|MSVCP\d') { throw "$($f.Name) braucht die Laufzeit von Visual C++" }
}
Copy-Item 'LICENSE' (Join-Path $dist 'LICENSE.txt')
Copy-Item 'NOTICE' (Join-Path $dist 'NOTICE.txt')

# Lizenzhinweise: eigene Liste plus alle Lizenztexte aus dem PDFium-Paket
$notice = Join-Path $dist 'THIRD-PARTY-NOTICES.txt'
Get-Content 'docs\THIRD-PARTY.md' -Encoding UTF8 | Set-Content $notice -Encoding UTF8
foreach ($f in @((Join-Path $vendor 'LICENSE')) + (Get-ChildItem (Join-Path $vendor 'licenses') -File | ForEach-Object FullName)) {
    Add-Content $notice "`r`n`r`n==== $(Split-Path -Leaf $f) ====`r`n" -Encoding UTF8
    Get-Content $f -Encoding UTF8 | Add-Content $notice -Encoding UTF8
}
# Lizenzen der Rust-Crates (volle Texte, auch NOTICE-Dateien): gehört in jeden Build, auch RC
# Python: AFV_PYTHON (Pfad zu python.exe), sonst aus PATH
$py = if ($env:AFV_PYTHON) { $env:AFV_PYTHON } else { (Get-Command python -ErrorAction SilentlyContinue).Source }
if ($py) { cmd /c "call `"$py`" tools\drittlizenzen.py `"$notice`" 2>&1"; if ($LASTEXITCODE) { exit $LASTEXITCODE } }
else { Write-Warning 'python fehlt: Rust-Lizenzen nicht in THIRD-PARTY-NOTICES.txt' }
Get-ChildItem $dist | Select-Object Name, Length
(Get-FileHash (Join-Path $dist 'allroundfileviewer.exe')).Hash

# Nur mit einer Testfassung messen (AFV_STATISTIK_TESTPORT beim Bauen, siehe crates/afv-win/src/usage.rs):
# Eine fertige Fassung meldet sich auch in Messläufen bei der Nutzungsstatistik.
# Startzeit-Messung (in einer interaktiven Sitzung starten, das Fenster muss sichtbar sein).
# Legt Testbilder an (falls fehlend), startet den Viewer je Datei 6-mal und schreibt
# „erstes“ und „scharf“ in ms nach timing.txt, Median nach median.txt. Mit -Vorgaenger gilt die
# Regressionsschranke: Vorgänger und neue Exe laufen im selben Lauf abwechselnd, verglichen werden die Mediane.
param(
    # Ordner für Testdateien und Ergebnisse, sonst AFV_MESS_DIR oder %TEMP%\afv-messung
    [string]$Dir = $(if ($env:AFV_MESS_DIR) { $env:AFV_MESS_DIR } else { Join-Path $env:TEMP 'afv-messung' }),
    # zu messende Exe, sonst AFV_EXE oder dist\ im Repository
    [string]$Exe = $(if ($env:AFV_EXE) { $env:AFV_EXE } else { Join-Path $PSScriptRoot '..\dist\allroundfileviewer.exe' }),
    [int]$Runs = 6,
    # Exe des Vorgängers (letzter Archiv-Build); ist sie da, gilt die Regressionsschranke.
    [string]$Vorgaenger = '',
    # Höchstens so lange warten, bis der Rechner ruhig ist (Defender, Updates nach dem Start).
    [int]$RuheMaxSek = 900
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force $Dir | Out-Null
Add-Type -AssemblyName System.Drawing
function New-Img($name, $w, $h, $fmt) {
    $p = Join-Path $Dir $name
    if (Test-Path $p) { return }
    $b = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($b)
    $rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
    $br = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, ([System.Drawing.Color]::DarkBlue), ([System.Drawing.Color]::Orange), 45.0
    $g.FillRectangle($br, $rect)
    $rnd = New-Object System.Random 7
    for ($i = 0; $i -lt 3000; $i++) {
        $c = [System.Drawing.Color]::FromArgb(160, $rnd.Next(256), $rnd.Next(256), $rnd.Next(256))
        $g.FillEllipse((New-Object System.Drawing.SolidBrush $c), $rnd.Next($w), $rnd.Next($h), $rnd.Next(20, 300), $rnd.Next(20, 300))
    }
    $g.DrawString("AFV $name", (New-Object System.Drawing.Font 'Segoe UI', 80), [System.Drawing.Brushes]::White, 50, 50)
    $b.Save($p, $fmt); $g.Dispose(); $b.Dispose()
}
New-Img 'foto-24mp.jpg' 6000 4000 ([System.Drawing.Imaging.ImageFormat]::Jpeg)
New-Img 'foto-12mp.jpg' 4000 3000 ([System.Drawing.Imaging.ImageFormat]::Jpeg)
New-Img 'grafik.png' 2560 1440 ([System.Drawing.Imaging.ImageFormat]::Png)
New-Img 'scan.tif' 4000 3000 ([System.Drawing.Imaging.ImageFormat]::Tiff)
New-Img 'bild.bmp' 1920 1080 ([System.Drawing.Imaging.ImageFormat]::Bmp)
New-Img 'anim.gif' 800 600 ([System.Drawing.Imaging.ImageFormat]::Gif)
New-Img 'riesig-100mp.jpg' 12000 8400 ([System.Drawing.Imaging.ImageFormat]::Jpeg)
# Zweites TIFF über den WIC-Encoder (viele Streifen, LZW), wie es Scanner meist schreiben
$streifen = Join-Path $Dir 'scan-streifen.tif'
if (-not (Test-Path $streifen)) {
    Add-Type -AssemblyName PresentationCore
    $in = [System.IO.File]::OpenRead((Join-Path $Dir 'scan.tif'))
    $dec = [System.Windows.Media.Imaging.BitmapDecoder]::Create($in, 'None', 'OnLoad')
    $enc = New-Object System.Windows.Media.Imaging.TiffBitmapEncoder
    $enc.Compression = 'Lzw'
    $enc.Frames.Add($dec.Frames[0])
    $out = [System.IO.File]::Create($streifen); $enc.Save($out); $out.Close(); $in.Close()
}
# M3-Formate: Quellcode, Markdown, gepresstes JSON, SVG, Comic (CBZ), ZIP ohne Bilder
$utf8 = New-Object System.Text.UTF8Encoding $false
$code = Join-Path $Dir 'quelltext.rs'
if (-not (Test-Path $code)) {
    $zeilen = for ($i = 0; $i -lt 3000; $i++) { "fn f$i(x: u32) -> u32 { if x > $i { x - $i } else { /* klein */ x + 1 } } // Zeile $i" }
    [System.IO.File]::WriteAllLines($code, [string[]]$zeilen, $utf8)
}
$md = Join-Path $Dir 'liesmich.md'
if (-not (Test-Path $md)) {
    $teile = for ($i = 1; $i -le 40; $i++) {
        "## Abschnitt $i`n`nText mit **fett**, *kursiv* und ``code``. Ein langer Absatz, der umbrechen muss, damit der Satz getestet wird.`n`n- Punkt eins`n- Punkt zwei`n`n``````rust`nfn main() { println!(`"hallo`"); }`n```````n"
    }
    [System.IO.File]::WriteAllText($md, "# Messdokument`n`n" + ($teile -join "`n"), $utf8)
}
$json = Join-Path $Dir 'daten.json'
if (-not (Test-Path $json)) {
    $obj = for ($i = 0; $i -lt 20000; $i++) { "{`"id`":$i,`"name`":`"Eintrag $i`",`"tags`":[`"a`",`"b`"],`"wert`":$($i * 3)}" }
    [System.IO.File]::WriteAllText($json, '[' + ($obj -join ',') + ']', $utf8)
}
$svg = Join-Path $Dir 'grafik.svg'
if (-not (Test-Path $svg)) {
    $rnd = New-Object System.Random 3
    $kreise = for ($i = 0; $i -lt 2000; $i++) { "<circle cx='$($rnd.Next(1600))' cy='$($rnd.Next(1000))' r='$($rnd.Next(5, 80))' fill='#$('{0:x6}' -f $rnd.Next(16777216))' fill-opacity='0.6'/>" }
    [System.IO.File]::WriteAllText($svg, "<svg xmlns='http://www.w3.org/2000/svg' width='1600' height='1000'><rect width='1600' height='1000' fill='#102040'/>$($kreise -join '')<text x='60' y='120' font-size='90' font-family='Segoe UI' fill='white'>SVG</text></svg>", $utf8)
}
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$cbz = Join-Path $Dir 'comic.cbz'
if (-not (Test-Path $cbz)) {
    $z = [System.IO.Compression.ZipFile]::Open($cbz, 'Create')
    foreach ($n in 1..12) { [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, (Join-Path $Dir 'foto-12mp.jpg'), "seite $n.jpg") }
    $z.Dispose()
}
$zip = Join-Path $Dir 'liste.zip'
if (-not (Test-Path $zip)) {
    $z = [System.IO.Compression.ZipFile]::Open($zip, 'Create')
    foreach ($f in $code, $md, $json) { [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z, $f, "ordner/$(Split-Path $f -Leaf)") }
    $z.Dispose()
}

# Aufwärmen: warten, bis Defender und der ganze Rechner 3 Proben lang ruhig sind.
function Wait-Ruhe {
    $ende = (Get-Date).AddSeconds($RuheMaxSek); $ruhig = 0
    while ((Get-Date) -lt $ende -and $ruhig -lt 3) {
        $mp = (Get-Process MsMpEng -ErrorAction SilentlyContinue).CPU
        $cpu = (Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average
        Start-Sleep 10
        $mpd = (Get-Process MsMpEng -ErrorAction SilentlyContinue).CPU - $mp
        if ($mpd -lt 0.5 -and $cpu -lt 15) { $ruhig++ } else { $ruhig = 0 }
    }
    'Ruhe: {0}' -f $(if ($ruhig -ge 3) { 'erreicht' } else { "nach $RuheMaxSek s nicht erreicht" })
}

$exes = [ordered]@{ neu = $Exe }
if ($Vorgaenger) { $exes = [ordered]@{ alt = $Vorgaenger; neu = $Exe } }
$env:AFV_EXIT_AFTER_FIRST = '1'
# Ein noch offener Viewer würde die Starts übernehmen (zweiter Start nutzt dasselbe Fenster).
Get-Process allroundfileviewer -ErrorAction SilentlyContinue | Stop-Process -Force
function Log-Of($k) { Join-Path $Dir $(if ($k -eq 'neu') { 'timing.txt' } else { "timing-$k.txt" }) }
foreach ($k in $exes.Keys) { Remove-Item (Log-Of $k) -ErrorAction SilentlyContinue }
function Measure-Files($list, [string]$Raster = '') {
    # Mehrfachansicht: AFV_RASTER=4 startet im Raster 2 x 2, die Ereignisse heißen dann erstes4/scharf4.
    if ($Raster) { $env:AFV_RASTER = $Raster } else { Remove-Item Env:AFV_RASTER -ErrorAction SilentlyContinue }
    foreach ($f in $list) {
        for ($r = 0; $r -lt $Runs; $r++) {
            # Vorgänger und neue Exe abwechselnd, damit Lastschwankungen beide gleich treffen
            foreach ($k in $exes.Keys) {
                $env:AFV_TIMING = Log-Of $k
                $p = Start-Process $exes[$k] -ArgumentList "`"$($f.FullName)`"" -PassThru
                if (-not $p.WaitForExit(15000)) { $p.Kill(); Add-Content $env:AFV_TIMING "TIMEOUT`t0`t$($f.FullName)" }
            }
        }
    }
    Remove-Item Env:AFV_RASTER -ErrorAction SilentlyContinue
}
# Median je Datei und Ereignis, dazu die Programmgröße als zweiter Wert der Schranke (KB statt ms)
function Get-Median($k) {
    $rows = Get-Content (Log-Of $k) | ForEach-Object { $a = $_ -split "`t"; [pscustomobject]@{ Was = $a[0]; Ms = [double]$a[1]; Datei = Split-Path -Leaf $a[2] } }
    $m = [ordered]@{}
    $rows | Group-Object Datei, Was | Sort-Object Name | ForEach-Object {
        $v = $_.Group.Ms | Sort-Object
        $m["$($_.Group[0].Datei) $($_.Group[0].Was)"] = $v[[int][math]::Floor($v.Count / 2)]
    }
    $m['allroundfileviewer.exe groesse'] = (Get-Item $exes[$k]).Length / 1KB
    # Hilfsprogramm für STEP/IFC (ab 1.2.0) getrennt; fehlt es beim Vorgänger, erscheint es als NEU.
    $cad = Join-Path (Split-Path $exes[$k]) 'afv-cad.exe'
    if (Test-Path $cad) { $m['afv-cad.exe groesse'] = (Get-Item $cad).Length / 1KB }
    $m
}
function Write-Median {
    $script:med = @{}; foreach ($k in $exes.Keys) { $script:med[$k] = Get-Median $k }
    $script:med['neu'].GetEnumerator() | ForEach-Object {
        $n = $_.Key.Split(' '); '{0,-24} {1,-7} {2,7:F1} {3}' -f $n[0], $n[1], $_.Value, $(if ($n[1] -eq 'groesse') { 'KB' } else { 'ms' })
    } | Set-Content (Join-Path $Dir 'median.txt')
}
# Regressionsschranke: rot, wenn ein Format mehr als 20 % UND mehr als 20 ms langsamer ist als der
# Vorgänger im selben Lauf, oder das Programm mehr als 10 % größer.
# Liefert die Urteilszeilen; die Schlüssel der roten Formate landen in $script:rotDateien.
function Get-Urteil {
    $alt = $script:med['alt']; $neu = $script:med['neu']; $script:rotDateien = @(); $script:rot = $false
    foreach ($k in $neu.Keys) {
        $einheit = if ($k -like '* groesse') { 'KB' } else { 'ms' }
        if (-not $alt.Contains($k)) { "NEU   $k {0:N1} $einheit" -f $neu[$k]; continue }
        $a = $alt[$k]; $n = $neu[$k]
        $rot = if ($einheit -eq 'KB') { $n -gt $a * 1.1 } else { $n -gt $a * 1.2 -and $n - $a -gt 20 }
        if ($rot -and $einheit -eq 'ms') { $script:rotDateien += $k }
        $script:rot = $script:rot -or $rot
        '{0}  {1,-32} {2,8:N1} -> {3,8:N1} {4} ({5:+0;-0} %)' -f $(if ($rot) { 'ROT ' } else { 'ok  ' }), $k, $a, $n, $einheit, (($n / $a - 1) * 100)
    }
}
$files = Get-ChildItem $Dir -File | Where-Object { $_.Extension -in '.jpg', '.png', '.tif', '.bmp', '.gif', '.pdf', '.rs', '.md', '.json', '.svg', '.cbz', '.zip' }
# Rasterbetrieb: Fotos (die nächsten Dateien vom gleichen Typ) und lange Dokumente (Seiten nebeneinander)
$raster = $files | Where-Object { $_.Name -in 'foto-12mp.jpg', 'doc-300-seiten.pdf', 'comic.cbz' }
$ruhe = Wait-Ruhe
Measure-Files $files
Measure-Files $raster '4'
Write-Median
$urteil = Join-Path $Dir 'regression.txt'
if ($Vorgaenger) {
    $zeilen = Get-Urteil
    if ($script:rotDateien) {
        # Virtuelle Messmaschinen streuen stark: rote Formate noch einmal messen, der Median gilt dann über alle Läufe.
        $rotEinzel = $script:rotDateien | Where-Object { $_ -notmatch '\d$' } | ForEach-Object { $_.Split(' ')[0] }
        $rotRaster = $script:rotDateien | Where-Object { $_ -match '\d$' } | ForEach-Object { $_.Split(' ')[0] }
        if ($rotEinzel) { Measure-Files ($files | Where-Object { $rotEinzel -contains $_.Name }) }
        if ($rotRaster) { Measure-Files ($files | Where-Object { $rotRaster -contains $_.Name }) '4' }
        Write-Median
        $liste = ($script:rotDateien | Sort-Object -Unique) -join ', '
        $zeilen = @("(rote Formate nachgemessen: $liste)") + @(Get-Urteil)
    }
    $kopf = if ($script:rot) { 'ERGEBNIS ROT' } else { 'ERGEBNIS GRUEN' }
    @($kopf, $ruhe, "Vorgaenger: $Vorgaenger") + @($zeilen) | Set-Content $urteil
} else {
    @('ERGEBNIS OHNE VORGAENGER', $ruhe) | Set-Content $urteil
}
Set-Content (Join-Path $Dir 'fertig.txt') (Get-Date -Format s)

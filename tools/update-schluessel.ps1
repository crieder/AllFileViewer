# Release-Schlüssel für das Auto-Update erzeugen (einmalig).
# - Erzeugt einen ECDSA-P-256-Schlüssel (openssl aus Git für Windows), nur im Arbeitsspeicher, ohne Datei.
# - Legt den privaten Teil als GitHub-Secret AFV_SIGN_KEY im Repository ab (gh CLI, angemeldet). Er wird
#   weder ausgegeben noch gespeichert; ein neuer Schlüssel braucht ein App-Update mit neuem PUBLIC_KEY.
# - Gibt nur den öffentlichen Teil aus: als PUBLIC_KEY in crates/afv-win/src/update.rs eintragen.
param([string]$Repo = 'crieder/AllroundFileViewer')
$ErrorActionPreference = 'Stop'
$openssl = (Get-Command openssl -ErrorAction SilentlyContinue).Source
if (-not $openssl) { $openssl = Join-Path $env:ProgramFiles 'Git\usr\bin\openssl.exe' }
if (-not (Test-Path $openssl)) { throw 'openssl nicht gefunden (Git für Windows installieren)' }
$pem = (& $openssl ecparam -name prime256v1 -genkey -noout) -join "`n"
if ($LASTEXITCODE -or $pem -notmatch 'BEGIN EC PRIVATE KEY') { throw 'openssl ecparam fehlgeschlagen' }
try {
    $pub = (($pem | & $openssl ec -pubout 2>$null) | Where-Object { $_ -notmatch '^-----' }) -join ''
    $der = [Convert]::FromBase64String($pub)
    if ($der.Length -ne 91 -or $der[26] -ne 4) { throw 'Unerwartetes Format des öffentlichen Schlüssels' }
    $hex = -join ($der[27..90] | ForEach-Object { $_.ToString('x2') })
    $pem | gh secret set AFV_SIGN_KEY --repo $Repo
    if ($LASTEXITCODE) { throw 'gh secret set fehlgeschlagen' }
    Write-Host "Secret AFV_SIGN_KEY in $Repo gesetzt."
    Write-Host 'Öffentlicher Schlüssel für crates/afv-win/src/update.rs (PUBLIC_KEY):'
    Write-Host $hex
} finally {
    $pem = $null
    [GC]::Collect()
}

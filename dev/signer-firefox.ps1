# Signe l'extension chez Mozilla (non listée) et met le .xpi dans site\
# Clés : https://addons.mozilla.org/developers/addon/api/key/
$issuer = Read-Host "Émetteur JWT (user:...)"
$secret = Read-Host "Secret JWT" -AsSecureString
$plain = [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($secret))
$root = Split-Path $PSScriptRoot -Parent
$out = Join-Path $env:TEMP "axd-xpi"
Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue
npx --yes web-ext sign -s (Join-Path $root "extension") -a $out --channel unlisted --api-key $issuer --api-secret $plain
$xpi = Get-ChildItem $out -Filter *.xpi | Select-Object -First 1
if ($xpi) {
  Copy-Item $xpi.FullName (Join-Path $root "site\AxelouDownloader-firefox.xpi") -Force
  Write-Host "OK : site\AxelouDownloader-firefox.xpi"
} else { Write-Host "Pas de .xpi produit, regarde le message au-dessus." }

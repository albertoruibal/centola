# Build Windows release artifacts: portable zip, NSIS installer, and WiX MSI
# when the corresponding toolchain is installed.
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = if ($env:VERSION) {
    $env:VERSION
} else {
    (Select-String -Path "Cargo.toml" -Pattern '^version = "(.+)"' |
        Select-Object -First 1).Matches.Groups[1].Value
}

$icon = Join-Path $root "packaging/windows/centola.ico"
$license = Join-Path $root "LICENSE"
if (-not (Test-Path $icon)) { throw "missing Windows icon: $icon" }
if (-not (Test-Path $license)) { throw "missing LICENSE: $license" }

cargo build --workspace --release --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$out = Join-Path $root "dist/windows"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$exe = Join-Path $root "target/release/centola.exe"
if (-not (Test-Path $exe)) { throw "missing built executable: $exe" }
Copy-Item $exe (Join-Path $out "centola.exe") -Force

$portable = Join-Path $out "centola-$version-windows-portable.zip"
if (Test-Path $portable) { Remove-Item $portable -Force }
Compress-Archive -Path $exe, $license -DestinationPath $portable

$makensis = Get-Command makensis -ErrorAction SilentlyContinue
if ($makensis) {
    & $makensis.Source "/DVERSION=$version" "/DSOURCE=$exe" "/DICON=$icon" `
        "/DLICENSE=$license" `
        "/DOUTPUT=$(Join-Path $out "centola-$version-setup.exe")" `
        "packaging/windows/centola.nsi"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Warning "makensis not found; skipping NSIS installer"
}

$candle = Get-Command candle.exe -ErrorAction SilentlyContinue
$light = Get-Command light.exe -ErrorAction SilentlyContinue
if ($candle -and $light) {
    $wixobj = Join-Path $out "centola.wixobj"
    $msi = Join-Path $out "centola-$version.msi"
    & $candle.Source -nologo -arch x64 "-dVersion=$version" "-dSource=$exe" "-dIcon=$icon" `
        "-out" $wixobj "packaging/windows/centola.wxs"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & $light.Source -nologo "-out" $msi $wixobj
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Remove-Item $wixobj -Force -ErrorAction SilentlyContinue
} else {
    Write-Warning "WiX candle/light not found; skipping MSI"
}

$versionInfo = (Get-Item $exe).VersionInfo
if ($versionInfo.ProductName -ne "Centola") {
    throw "centola.exe is missing embedded product metadata"
}

Write-Host "Windows artifacts in $out"
Get-ChildItem $out | Format-Table Name, Length

# Build Tern for Windows (release): target\windows\Tern.exe, Tern-windows-x64.zip and its .sha256, which the updater
# and Chocolatey download. Arguments go to cargo; CI gives --locked.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
# With the C runtime inside, it also starts on a PC that never got one with another program.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release @args
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$out = "$PWD\target\windows"
New-Item $out -ItemType Directory -Force | Out-Null
Copy-Item target\release\tern.exe "$out\Tern.exe" -Force
$zip = "$out\Tern-windows-x64.zip"
Compress-Archive "$out\Tern.exe" $zip -Force
$sum = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$zip.sha256", "$sum  Tern-windows-x64.zip`n")
Write-Output "Built $zip"

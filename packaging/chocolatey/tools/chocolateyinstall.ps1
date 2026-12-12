$ErrorActionPreference = 'Stop'
$toolsDir = Split-Path -Parent $MyInvocation.MyCommand.Definition
$version = $env:ChocolateyPackageVersion

# The release's Windows zip, checked against the checksum written here when the package is made (README.md).
Install-ChocolateyZipPackage -PackageName $env:ChocolateyPackageName -UnzipLocation $toolsDir `
  -Url64bit "https://github.com/Nirmitee-tech/tern/releases/download/v$version/Tern-windows-x64.zip" `
  -Checksum64 '__CHECKSUM64__' -ChecksumType64 'sha256'

# Tern is a windowed app: its `tern` shim should return at once rather than wait for the window to close.
New-Item "$toolsDir\Tern.exe.gui" -ItemType File -Force | Out-Null

$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Tern.lnk'
Install-ChocolateyShortcut -ShortcutFilePath $shortcut -TargetPath "$toolsDir\Tern.exe"

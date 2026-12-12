$ErrorActionPreference = 'Stop'
# Chocolatey removes the unpacked app with the package; the Start menu shortcut is ours to remove.
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Tern.lnk'
Remove-Item $shortcut -Force -ErrorAction SilentlyContinue

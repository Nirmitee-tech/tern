# Tern on Chocolatey

Windows users will install Tern with:

```powershell
choco install tern
```

**Not published yet.** It can be from the first release with a Windows build
([issue #5](https://github.com/Nirmitee-tech/tern/issues/5)). The package id `tern` was free on the Chocolatey
community repository when these files were written (December 2026).

## What the package expects from a release

`.github/workflows/release.yml` publishes, next to the macOS files:

- `Tern-windows-x64.zip`, with `Tern.exe` at its top level
- `Tern-windows-x64.zip.sha256`, its SHA-256 checksum, as `shasum -a 256` writes it

The package unpacks the zip into Chocolatey's folder for it, adds a `tern` command (a shim that starts the app
without waiting for it to close) and a Start menu shortcut. Uninstalling removes all three. A Tern installed this way
leaves updates to `choco upgrade tern`: its own updater stays out of Chocolatey's folder.

## Publishing a version

On Windows, with Chocolatey installed and an API key from your community.chocolatey.org account:

```powershell
cd packaging\chocolatey
$v = '0.4.0'   # the release's version
$sum = (Invoke-WebRequest "https://github.com/Nirmitee-tech/tern/releases/download/v$v/Tern-windows-x64.zip.sha256").Content.Split(' ')[0]
(Get-Content tools\chocolateyinstall.ps1) -replace '__CHECKSUM64__', $sum | Set-Content tools\chocolateyinstall.ps1
choco pack --version $v
choco install tern --source . -y   # try it on this machine first
choco push "tern.$v.nupkg" --source https://push.chocolatey.org/ --api-key <your key>
git checkout tools\chocolateyinstall.ps1
```

A new package waits for Chocolatey's moderators, which can take a few days; later versions usually go through
faster. Once the package is accepted, these steps can move into the release workflow.

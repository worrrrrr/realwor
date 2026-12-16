# Packaging

`package.ps1` builds the native `realwor-desktop` binary and creates a
portable zip bundle with `package-info.json` (version, target, size and SHA-256)
for the updater.

```powershell
pwsh -File apps/desktop/packaging/package.ps1 -Version 0.1.0
```

To also emit an `update-manifest-<version>.json` for `realwor-updater`, pass
the public base URL where the raw `.exe` will be hosted:

```powershell
pwsh -File apps/desktop/packaging/package.ps1 -Version 0.1.0 `
  -AssetBaseUrl https://releases.example.invalid/realwor -Notes "Fixes"
```

The script copies `realwor-desktop-<version>-<target>.exe` next to the zip and
writes a manifest whose asset URL is
`<AssetBaseUrl>/realwor-desktop-<version>-<target>.exe` with the binary's
SHA-256/size. `realwor-updater` can then check and install that asset.

With `-IncludeInstaller`, the zip also contains `realwor-installer.exe`. After
extracting the zip, run it to install per-user:

```powershell
realwor-installer.exe --no-shortcuts --install-dir "$env:LOCALAPPDATA\Realwor Desktop"
realwor-installer.exe --uninstall --install-dir "$env:LOCALAPPDATA\Realwor Desktop"
```

The installer copies the sibling `realwor-desktop.exe`, writes a launcher and
optionally copies that launcher to the user's Desktop/Start Menu; it does not
write the registry or request elevation.

The bundle also includes `realwor-update-apply.exe` when available. After the
UI has staged an update under `<data-dir>/updates/`, close the app and run:

```powershell
realwor-update-apply.exe --data-dir "$env:APPDATA\Realwor" --target "$env:LOCALAPPDATA\Realwor Desktop\realwor-desktop.exe"
```

It verifies the staged SHA-256/size, retries while the target is locked, then
replaces the executable with a `.old` backup and removes the staged record.
The UI integration that automatically runs this helper is still pending.

This is a portable Windows bundle, not a signed MSI/NSIS installer. A signed
installer and an OS-level updater integration are still pending. The release
manifest expected by `realwor-updater` is a separate JSON document with a
`version` and an `assets` entry whose `sha256` matches `package-info.json`.

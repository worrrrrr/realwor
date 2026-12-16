param(
    [string]$Version = "0.1.0",
    [ValidateSet("debug", "release")]
    [string]$Configuration = "release",
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$AssetBaseUrl = "",
    [string]$Notes = "",
    [switch]$IncludeInstaller,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$desktop = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$manifest = Join-Path $desktop "Cargo.toml"

if (-not $SkipBuild) {
    $arguments = @("build", "--manifest-path", $manifest, "-p", "realwor-desktop")
    if ($Configuration -eq "release") {
        $arguments += "--release"
    }
    & cargo @arguments
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
    if ($IncludeInstaller) {
        $installerArgs = @("build", "--manifest-path", $manifest, "-p", "realwor-installer")
        if ($Configuration -eq "release") {
            $installerArgs += "--release"
        }
        & cargo @installerArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build realwor-installer failed with exit code $LASTEXITCODE"
        }
    }
}

$targetDir = Join-Path $desktop "target\$Configuration"
$sourceExe = Join-Path $targetDir "realwor-desktop.exe"
if (-not (Test-Path $sourceExe)) {
    throw "missing built binary: $sourceExe"
}

$distRoot = [System.IO.Path]::GetFullPath((Join-Path $desktop "dist"))
$staging = [System.IO.Path]::GetFullPath(
    (Join-Path $distRoot "realwor-desktop-$Version-$Target")
)
if (-not $staging.StartsWith($distRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "refusing to package outside the dist directory"
}
if (Test-Path $staging) {
    Remove-Item -Recurse -Force $staging
}
New-Item -ItemType Directory -Path $staging | Out-Null

Copy-Item $sourceExe (Join-Path $staging "realwor-desktop.exe")
foreach ($name in @("README.md", "FEATURES.md")) {
    $source = Join-Path $desktop $name
    if (Test-Path $source) {
        Copy-Item $source (Join-Path $staging $name)
    }
}
if ($IncludeInstaller) {
    $installerSource = Join-Path $targetDir "realwor-installer.exe"
    if (-not (Test-Path $installerSource)) {
        throw "missing built installer: $installerSource"
    }
    Copy-Item $installerSource (Join-Path $staging "realwor-installer.exe")
    $applySource = Join-Path $targetDir "realwor-update-apply.exe"
    if (Test-Path $applySource) {
        Copy-Item $applySource (Join-Path $staging "realwor-update-apply.exe")
    }
}

$binary = Join-Path $staging "realwor-desktop.exe"
$hash = (Get-FileHash -Path $binary -Algorithm SHA256).Hash.ToLowerInvariant()
$size = (Get-Item $binary).Length
$info = [ordered]@{
    name = "realwor-desktop"
    version = $Version
    target = $Target
    file = "realwor-desktop.exe"
    sha256 = $hash
    size = $size
}
$info | ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $staging "package-info.json")

$zip = [System.IO.Path]::Combine($distRoot, "realwor-desktop-$Version-$Target.zip")
if (Test-Path $zip) {
    Remove-Item -Force $zip
}
Compress-Archive -Path (Join-Path $staging "*") -DestinationPath $zip -Force
Write-Output ("packaged {0} ({1} bytes, sha256 {2})" -f $zip, $size, $hash)

if ($AssetBaseUrl -ne "") {
    $rawName = "realwor-desktop-$Version-$Target.exe"
    $rawPath = Join-Path $distRoot $rawName
    Copy-Item $binary $rawPath -Force
    $manifest = [ordered]@{
        version = $Version
        channel = "stable"
        notes = $Notes
        assets = @(
            [ordered]@{
                target = $Target
                url = "{0}/{1}" -f $AssetBaseUrl.TrimEnd("/"), $rawName
                sha256 = $hash
                size = $size
            }
        )
    }
    $manifestPath = Join-Path $distRoot "update-manifest-$Version.json"
    $manifest | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 $manifestPath
    Write-Output ("update manifest: {0}" -f $manifestPath)
}

param(
    [switch]$SkipCargoBuild
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot

$cargoText = Get-Content -Raw -Encoding UTF8 (Join-Path $RepoRoot "Cargo.toml")
if ($cargoText -match '(?m)^display_version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} elseif ($cargoText -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse version from Cargo.toml"
}

if (-not $SkipCargoBuild) {
    cargo build --release --offline --lib --bins
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release --offline --lib --bins failed with exit $LASTEXITCODE"
    }
}

$ReleaseDir = Join-Path $RepoRoot "target\release"
$BrowserExe = Join-Path $ReleaseDir "aether-browser.exe"
$CoreDll = Join-Path $ReleaseDir "aether_browser_core.dll"
$SetupStubExe = Join-Path $ReleaseDir "aether-setup.exe"
$UninstallExe = Join-Path $ReleaseDir "aether-uninstall.exe"
$PackagerExe = Join-Path $ReleaseDir "aether-packager.exe"
$GeckoBinSrc = Join-Path $RepoRoot "engine\obj-gecko\dist\bin"
$GeckoAppSrc = Join-Path $RepoRoot "engine\gecko\app"
$IcoSrc = Join-Path $RepoRoot "liquid-glass\aether.ico"

foreach ($req in @($BrowserExe, $CoreDll, $SetupStubExe, $UninstallExe, $PackagerExe, $GeckoBinSrc, $GeckoAppSrc)) {
    if (-not (Test-Path $req)) {
        throw "Missing required build artifact: $req"
    }
}

$StageDir = Join-Path $RepoRoot "dist\stage\v$Version"
$OutSetupExe = Join-Path $RepoRoot "dist\AetherBrowserSetup-$Version-win64.exe"
if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

# 1. Core stripped browser, host DLL, & uninstaller executables (no PDB/debug/dev binaries)
Copy-Item -Force $BrowserExe (Join-Path $StageDir "aether-browser.exe")
Copy-Item -Force $CoreDll (Join-Path $StageDir "aether_browser_core.dll")
Copy-Item -Force $UninstallExe (Join-Path $StageDir "uninstall.exe")
if (Test-Path $IcoSrc) {
    Copy-Item -Force $IcoSrc (Join-Path $StageDir "aether.ico")
}

# 2. Bundled Gecko XRE application descriptors
$StageAppDir = Join-Path $StageDir "gecko-app"
robocopy $GeckoAppSrc $StageAppDir /E /NFL /NDL /NJH /NJS /NC /NS /NP /XD tests screenshots | Out-Null
if ($LASTEXITCODE -ge 8) {
    throw "robocopy gecko-app failed with code $LASTEXITCODE"
}

# 3. Bundled Mozilla Gecko runtime — exclude all developer/test/telemetry binaries
$StageGeckoDir = Join-Path $StageDir "gecko"
$ExcludedFiles = @(
    "xpcshell.exe",
    "certutil.exe",
    "pk12util.exe",
    "pingsender.exe",
    "default-browser-agent.exe",
    ".lldbinit",
    ".mkdir.done",
    "dependentlibs.list.gtest",
    "ScalarArtifactDefinitions.json",
    "EventArtifactDefinitions.json",
    "*.pdb",
    "*.ilk",
    "*.exp",
    "*.lib"
)
$ExcludedDirs = @("gmp-fake", "gmp-fakeopenh264", "uninstall", "tests")
robocopy $GeckoBinSrc $StageGeckoDir /E /NFL /NDL /NJH /NJS /NC /NS /NP /XF $ExcludedFiles /XD $ExcludedDirs | Out-Null
if ($LASTEXITCODE -ge 8) {
    throw "robocopy gecko runtime failed with code $LASTEXITCODE"
}

# 4. Pack clean staged bundle into single-file Windows Setup executable (DO NOT execute)
& $PackagerExe $SetupStubExe $StageDir $OutSetupExe
if ($LASTEXITCODE -ne 0) {
    throw "aether-packager failed with exit $LASTEXITCODE"
}

Write-Host "Clean stable stage: $StageDir"
Write-Host "Windows Setup installer (NOT executed): $OutSetupExe"

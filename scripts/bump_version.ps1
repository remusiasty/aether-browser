param(
    [string]$Title = "Maintenance & Fixes",
    [string[]]$Notes = @("Bug fixes and stability improvements")
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$CargoToml = Join-Path $RepoRoot "Cargo.toml"
$AppIni = Join-Path $RepoRoot "engine\gecko\app\application.ini"
$VersionRs = Join-Path $RepoRoot "src\version.rs"

$cargoText = Get-Content -Raw -Encoding UTF8 $CargoToml
if ($cargoText -notmatch '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)(?:-[A-Za-z0-9.]+)?"') {
    throw "Could not find package version in Cargo.toml"
}
$maj = [int]$Matches[1]
$min = [int]$Matches[2]
$pat = [int]$Matches[3]
$oldVer = "$maj.$min.$pat"
$newVer = "$maj.$min.$($pat + 1)"
$today = (Get-Date).ToString("yyyy-MM-dd")

$cargoText = [regex]::Replace($cargoText, '(?m)^(version\s*=\s*")\d+\.\d+\.\d+(?:-[A-Za-z0-9.]+)?(")', "`${1}$newVer`${2}", 1)
Set-Content -Path $CargoToml -Value $cargoText -Encoding UTF8 -NoNewline

$iniText = Get-Content -Raw -Encoding UTF8 $AppIni
$iniText = [regex]::Replace($iniText, '(?m)^(Version=)\d+\.\d+\.\d+(?:-[A-Za-z0-9.]+)?', "`${1}$newVer", 1)
Set-Content -Path $AppIni -Value $iniText -Encoding UTF8 -NoNewline

$verText = Get-Content -Raw -Encoding UTF8 $VersionRs
$notesLiteral = ($Notes | ForEach-Object { '"' + ($_ -replace '"', '\"') + '"' }) -join ", "
$newEntry = @"
    ChangelogEntry {
        version: "$newVer",
        date: "$today",
        title: "$($Title -replace '"', '\"')",
        notes: &[$notesLiteral],
    },
"@
$marker = "pub const CHANGELOG: &[ChangelogEntry] = &["
if (-not $verText.Contains($marker)) {
    throw "Could not find CHANGELOG slice in src/version.rs"
}
$verText = $verText.Replace($marker, "$marker`r`n$newEntry")
Set-Content -Path $VersionRs -Value $verText -Encoding UTF8 -NoNewline

Write-Host "Bumped Aether Browser version: $oldVer -> $newVer ($today)"

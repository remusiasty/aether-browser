param(
    [string]$Title = "Maintenance & Fixes",
    [string[]]$Notes = @("Bug fixes and stability improvements"),
    [switch]$Dev
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$CargoToml = Join-Path $RepoRoot "Cargo.toml"
$AppIni = Join-Path $RepoRoot "engine\gecko\app\application.ini"
$VersionRs = Join-Path $RepoRoot "src\version.rs"

$cargoText = Get-Content -Raw -Encoding UTF8 $CargoToml
if ($cargoText -match '(?m)^display_version\s*=\s*"(\d+)\.(\d+)\.(\d+)([a-z]?)(?:-[A-Za-z0-9.]+)?"') {
    $maj = [int]$Matches[1]
    $min = [int]$Matches[2]
    $pat = [int]$Matches[3]
    $letter = $Matches[4]
    $oldVer = $Matches[0] -replace '^display_version\s*=\s*"|"$', ''
} elseif ($cargoText -match '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)([a-z]?)(?:-[A-Za-z0-9.]+)?"') {
    $maj = [int]$Matches[1]
    $min = [int]$Matches[2]
    $pat = [int]$Matches[3]
    $letter = $Matches[4]
    $oldVer = "$maj.$min.$pat$letter"
} else {
    throw "Could not find package version in Cargo.toml"
}

$today = (Get-Date).ToString("yyyy-MM-dd")
if ($Dev) {
    if ([string]::IsNullOrEmpty($letter)) {
        $nextLetter = "a"
        $nextSemverIdx = 1
    } else {
        $idx = ([int][char]$letter[0]) - ([int][char]'a') + 1
        if ($idx -lt 26) {
            $nextLetter = [string][char]([int][char]'a' + $idx)
            $nextSemverIdx = $idx + 1
        } else {
            $pat += 1
            $nextLetter = "a"
            $nextSemverIdx = 1
        }
    }
    $newVer = "$maj.$min.$pat$nextLetter-dev"
    $newCargoVer = "$maj.$min.$pat-dev.$nextSemverIdx"
} else {
    $newVer = "$maj.$min.$($pat + 1)"
    $newCargoVer = $newVer
}

$cargoText = [regex]::Replace($cargoText, '(?m)^(version\s*=\s*")\d+\.\d+\.\d+(?:-[A-Za-z0-9.]+)?(")', "`${1}$newCargoVer`${2}", 1)
if ($cargoText -match '(?m)^display_version\s*=') {
    $cargoText = [regex]::Replace($cargoText, '(?m)^(display_version\s*=\s*")[^"]+(")', "`${1}$newVer`${2}", 1)
}
Set-Content -Path $CargoToml -Value $cargoText -Encoding UTF8 -NoNewline

$iniText = Get-Content -Raw -Encoding UTF8 $AppIni
$iniText = [regex]::Replace($iniText, '(?m)^(Version=)[^\r\n]+', "`${1}$newVer", 1)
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

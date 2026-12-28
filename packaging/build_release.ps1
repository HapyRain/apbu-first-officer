# Builds the release binary and produces:
#   dist\APBU-First-Officer-v<ver>-win64-portable.zip   (apbu-first-officer.exe + assets + licenses + portable.flag + README)
#   dist\APBU-First-Officer-v<ver>-win64-setup.exe      (only if Inno Setup 6.5+ ISCC.exe is installed)
#   dist\SHA256SUMS.txt                         (hashes of the artifacts above + the bundled apbu-first-officer.exe)
# Fails early if any synthesized voice clip/token declared in the manifests is missing on disk.
# Run from any directory:  powershell -ExecutionPolicy Bypass -File packaging\build_release.ps1
param(
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location $root

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue)
if (-not $cargo) { $cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe" } else { $cargo = $cargo.Source }

$verLine = Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
$version = $verLine.Matches[0].Groups[1].Value

if (-not $SkipBuild) {
    if (-not (Get-Command rc.exe -ErrorAction SilentlyContinue)) {
        throw "rc.exe not found on PATH; run from a Visual Studio Developer PowerShell or install the Windows SDK so icon/manifest resources are embedded."
    }
    Write-Host "==> cargo build --release -p tj-app (v$version)"
    $prevRustFlags = $env:RUSTFLAGS
    $prevEncodedRustFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $remapUser = "--remap-path-prefix=$($env:USERPROFILE)=/u"
        $remapRepo = "--remap-path-prefix=$root=/src"
        # Always use CARGO_ENCODED_RUSTFLAGS so pre-existing encoded flags can never shadow
        # `--remap-path-prefix`, and paths with spaces remain intact.
        $sep = [char]0x1F
        $parts = @()
        if ($prevEncodedRustFlags) {
            $parts += $prevEncodedRustFlags.Split($sep)
        } elseif ($prevRustFlags) {
            $parts += $prevRustFlags.Split(' ', [System.StringSplitOptions]::RemoveEmptyEntries)
        }
        $parts += @($remapUser, $remapRepo)
        $env:CARGO_ENCODED_RUSTFLAGS = ($parts -join $sep)
        Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
        & $cargo build --release -p tj-app
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally {
        if ($null -eq $prevRustFlags) {
            Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
        } else {
            $env:RUSTFLAGS = $prevRustFlags
        }
        if ($null -eq $prevEncodedRustFlags) {
            Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
        } else {
            $env:CARGO_ENCODED_RUSTFLAGS = $prevEncodedRustFlags
        }
    }
}

$exe = Join-Path $root 'target\release\apbu-first-officer.exe'
if (-not (Test-Path $exe)) { throw "Missing $exe" }

# Gate: verify every synthesized voice clip / token declared in the manifests exists on disk.
# Builds tj-voicegen from current source (never rely on a stale prebuilt binary) and fails the
# release if the package would ship without its audio.
Write-Host "==> verifying voicepack audio files"
& $cargo build --release -p tj-voicegen
if ($LASTEXITCODE -ne 0) { throw "cargo build -p tj-voicegen failed" }
$voicegen = Join-Path $root 'target\release\tj-voicegen.exe'
& $voicegen check --pack all --strict --require-clips
if ($LASTEXITCODE -ne 0) {
    throw "voicepack audio check failed: run 'cargo run -p tj-voicegen -- build --pack all' before packaging"
}

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$stageName = "APBU-First-Officer-v$version-win64"
$stage = Join-Path $dist $stageName
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item $exe $stage
Copy-Item (Join-Path $root 'assets') (Join-Path $stage 'assets') -Recurse
Get-ChildItem (Join-Path $stage 'assets') -Recurse -File -Filter 'build_lock.json' | Remove-Item -Force
Copy-Item (Join-Path $root 'README.md') (Join-Path $stage 'README.txt')
$readmeEn = Join-Path $root 'README_EN.md'
if (Test-Path $readmeEn) { Copy-Item $readmeEn (Join-Path $stage 'README_EN.txt') }
Get-ChildItem $root -Filter 'LICENSE*' | ForEach-Object { Copy-Item $_.FullName $stage }
$thirdParty = Join-Path $root 'THIRD_PARTY_LICENSES.md'
if (Test-Path $thirdParty) { Copy-Item $thirdParty $stage }
New-Item -ItemType File -Force -Path (Join-Path $stage 'portable.flag') | Out-Null

$zip = Join-Path $dist "APBU-First-Officer-v$version-win64-portable.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $stage -DestinationPath $zip
Write-Host "==> wrote $zip"

$builtArtifacts = [System.Collections.Generic.List[string]]::new()
$builtArtifacts.Add($zip)

$setupExe = Join-Path $dist "APBU-First-Officer-v$version-win64-setup.exe"
$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $iscc)) { $iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" }
if (Test-Path $iscc) {
    if (Test-Path $setupExe) { Remove-Item $setupExe -Force }
    Write-Host "==> ISCC installer.iss"
    & $iscc "/DMyAppVersion=$version" (Join-Path $root 'packaging\installer.iss')
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }
    if (Test-Path $setupExe) {
        $builtArtifacts.Add($setupExe)
    }
} else {
    Write-Warning "Inno Setup 6.5+ not found; skipping installer (install via: winget install JRSoftware.InnoSetup)"
}

function Get-Sha256Lower([string]$FilePath) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $fs = [System.IO.File]::OpenRead($FilePath)
    try {
        $bytes = $sha.ComputeHash($fs)
        return ([System.BitConverter]::ToString($bytes).Replace('-', '')).ToLower()
    } finally {
        $fs.Dispose()
        $sha.Dispose()
    }
}

$sums = Join-Path $dist 'SHA256SUMS.txt'
$sumLines = [System.Collections.Generic.List[string]]::new()
foreach ($artifact in $builtArtifacts) {
    $item = Get-Item $artifact
    $h = Get-Sha256Lower $item.FullName
    $sumLines.Add("$h  $($item.Name)")
}
# Also publish the SHA-256 of the exact `apbu-first-officer.exe` shipped inside the zip/setup, so
# users can compare it against the fingerprint shown on Settings -> About.
$exeHash = Get-Sha256Lower $exe
$sumLines.Add("$exeHash  apbu-first-officer.exe")
$sumLines | Set-Content $sums -Encoding ascii
Write-Host "==> wrote $sums"
Get-Content $sums

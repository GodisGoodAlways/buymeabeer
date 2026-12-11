[CmdletBinding()]
param(
    [string]$Tag = "",
    [string]$AppsFile = "",
    [string]$WorkDir = "",
    [string]$VolumeSize = "2040m",
    [switch]$NoUpload,
    [switch]$Replace
)

$ErrorActionPreference = "Stop"
[System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12

function Step([string]$text) {
    Write-Host ""
    Write-Host "== $text" -ForegroundColor Cyan
}

function Fail([string]$text) {
    Write-Host "ERROR: $text" -ForegroundColor Red
    exit 1
}

if (-not $Tag) { Fail "Give a release tag, for example: -Tag v0.1.0" }
if ($Tag -notmatch '^[A-Za-z0-9._-]+$') { Fail "The tag has characters that do not fit a file name." }
if ($VolumeSize -notmatch '^\d+[mMgG]$') { Fail "VolumeSize must look like 1900m." }

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path

# Walk up from the repo until the drive root that holds Scoop or _PortableApps.
$driveRoot = $repoRoot
while ($driveRoot) {
    if ((Test-Path -LiteralPath (Join-Path $driveRoot "Scoop")) -or
        (Test-Path -LiteralPath (Join-Path $driveRoot "_PortableApps"))) { break }
    $parent = [System.IO.Path]::GetDirectoryName($driveRoot)
    if (-not $parent -or $parent -eq $driveRoot) { break }
    $driveRoot = $parent
}
if (-not (Test-Path -LiteralPath (Join-Path $driveRoot "Scoop"))) {
    Fail "No Scoop folder found above $repoRoot."
}

if (-not $AppsFile) { $AppsFile = Join-Path $repoRoot "release-apps.txt" }
if (-not (Test-Path -LiteralPath $AppsFile)) { Fail "Apps list not found: $AppsFile" }
if (-not $WorkDir) { $WorkDir = Join-Path $driveRoot "release-build" }

$git = (Get-Command git.exe -ErrorAction SilentlyContinue).Source
$sevenZip = (Get-Command 7z.exe -ErrorAction SilentlyContinue).Source
if (-not $sevenZip) {
    $candidate = Join-Path $env:ProgramFiles "7-Zip\7z.exe"
    if (Test-Path -LiteralPath $candidate) { $sevenZip = $candidate }
}
if (-not $sevenZip) { Fail "7-Zip not found. Install it or add 7z.exe to PATH." }

$mingw = Join-Path $driveRoot "Scoop\apps\mingw\current\bin"
if (Test-Path -LiteralPath $mingw) { $env:PATH = "$mingw;$env:PATH" }
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path -LiteralPath $cargoBin) { $env:PATH = "$cargoBin;$env:PATH" }
if (-not (Get-Command cargo.exe -ErrorAction SilentlyContinue)) { Fail "cargo not found." }

function Copy-Tree {
    param([string]$Source, [string]$Destination)
    $parent = [System.IO.Path]::GetDirectoryName($Destination)
    if (-not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    & robocopy $Source $Destination /E /XJ /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) {
        throw "robocopy failed: $Source (exit $LASTEXITCODE)"
    }
    $global:LASTEXITCODE = 0
}

function Copy-ScoopApp {
    param([string]$Name)
    $current = Join-Path $driveRoot "Scoop\apps\$Name\current"
    if (-not (Test-Path -LiteralPath $current)) { throw "Missing Scoop app: $Name" }
    Copy-Tree $current (Join-Path $stage "Scoop\apps\$Name\current")
}

Step "Building PortableStart.exe"
Push-Location $repoRoot
try {
    & cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}
$builtExe = Join-Path $repoRoot "target\release\portable_launcher.exe"
if (-not (Test-Path -LiteralPath $builtExe)) { Fail "Build output not found: $builtExe" }

Step "Preparing the package"
New-Item -ItemType Directory -Path $WorkDir -Force | Out-Null
$stage = Join-Path $WorkDir "package"
if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item -LiteralPath $builtExe -Destination (Join-Path $stage "PortableStart.exe")

foreach ($name in @("apps.json", "launcher.json", "README.md")) {
    $source = Join-Path $driveRoot $name
    if (Test-Path -LiteralPath $source) {
        Copy-Item -LiteralPath $source -Destination (Join-Path $stage $name)
    }
}
$fonts = Join-Path $driveRoot "ui-fonts"
if (Test-Path -LiteralPath $fonts) { Copy-Tree $fonts (Join-Path $stage "ui-fonts") }

Step "Copying the favorite apps"
$selected = @()
foreach ($line in Get-Content -LiteralPath $AppsFile) {
    $rel = $line.Trim()
    if ($rel.Length -eq 0 -or $rel.StartsWith("#")) { continue }
    $selected += $rel.TrimEnd([char]'\')
}
if ($selected.Count -eq 0) { Fail "No apps listed in $AppsFile" }

foreach ($rel in $selected) {
    $source = Join-Path $driveRoot $rel
    if (-not (Test-Path -LiteralPath $source)) { Fail "Missing app folder: $rel" }
    if ($rel -like "Scoop\apps\*") {
        Copy-ScoopApp (Split-Path -Leaf $rel)
    } else {
        Copy-Tree $source (Join-Path $stage $rel)
    }
    Write-Host "  $rel"
}

Step "Adding the package manager"
Copy-ScoopApp "scoop"
Copy-ScoopApp "7zip"
# Scoop needs git to refresh its buckets. The v0.1.0 package shipped without it,
# so on a clean machine the buckets could never update and search went stale.
# Ship the dev drive's git app when there is one; Scoop finds it at
# apps\git\current\mingw64\bin\git.exe with no shim or PATH changes.
$shippedGit = $false
if (Test-Path -LiteralPath (Join-Path $driveRoot "Scoop\apps\git\current")) {
    Copy-ScoopApp "git"
    $shippedGit = $true
    Write-Host "  git (so Scoop can update its buckets on the target machine)"
} else {
    Write-Warning "No Scoop git app on the dev drive: bucket updates (and Check for updates) will not work in this package."
}
Copy-Tree (Join-Path $driveRoot "Scoop\buckets") (Join-Path $stage "Scoop\buckets")
# Search reads these manifests directly, so a package with no bucket manifests
# must fail here instead of shipping a search that can never find anything.
$manifestCount = @(Get-ChildItem -LiteralPath (Join-Path $stage "Scoop\buckets") -Recurse -Filter "*.json" -File).Count
if ($manifestCount -lt 100) {
    Fail "Only $manifestCount bucket manifests were copied (expected thousands). Refusing to ship a package whose search cannot work."
}
Write-Host "  $manifestCount bucket manifests"
$persist = Join-Path $driveRoot "Scoop\persist"
if (Test-Path -LiteralPath $persist) { Copy-Tree $persist (Join-Path $stage "Scoop\persist") }

# The normal scoop.cmd shim has an absolute drive path in it. Write one that
# finds its own Scoop folder, so the package works on D:, E: or F:.
$shimDir = Join-Path $stage "Scoop\shims"
New-Item -ItemType Directory -Path $shimDir -Force | Out-Null
$shim = @'
@echo off
setlocal
for %%I in ("%~dp0..") do set "SCOOP=%%~fI"
where /q pwsh.exe
if %errorlevel% equ 0 (
    pwsh -noprofile -ex unrestricted -file "%SCOOP%\apps\scoop\current\bin\scoop.ps1" %*
) else (
    powershell -noprofile -ex unrestricted -file "%SCOOP%\apps\scoop\current\bin\scoop.ps1" %*
)
'@
Set-Content -LiteralPath (Join-Path $shimDir "scoop.cmd") -Value $shim -Encoding ASCII

Step "Writing the optional apps list"
$selectedScoop = @()
$selectedPortable = @()
foreach ($rel in $selected) {
    if ($rel -like "Scoop\apps\*") { $selectedScoop += (Split-Path -Leaf $rel) }
    if ($rel -like "_PortableApps\*") { $selectedPortable += (Split-Path -Leaf $rel) }
}
$skipScoop = $selectedScoop + @("scoop", "7zip")
if ($shippedGit) { $skipScoop += "git" }
$scoopOptional = @(Get-ChildItem -LiteralPath (Join-Path $driveRoot "Scoop\apps") -Directory |
    Where-Object { $skipScoop -notcontains $_.Name } | Sort-Object Name)
$portableOptional = @(Get-ChildItem -LiteralPath (Join-Path $driveRoot "_PortableApps") -Directory |
    Where-Object { $selectedPortable -notcontains $_.Name -and $_.Name -ne "_Downloads" } |
    Sort-Object Name)

$lines = New-Object System.Collections.Generic.List[string]
$lines.Add("# Optional apps")
$lines.Add("")
$lines.Add("This package holds the launcher and the favorite apps. The apps below are not included.")
$lines.Add("")
$lines.Add("## Scoop apps")
$lines.Add("")
$lines.Add("Open the launcher's Packages window, search the name, and click Install.")
$lines.Add("You can also run this from a terminal in the package folder:")
$lines.Add("")
$lines.Add("    Scoop\shims\scoop.cmd install <name>")
$lines.Add("")
$lines.Add("| App | Install |")
$lines.Add("| --- | --- |")
foreach ($app in $scoopOptional) {
    $lines.Add('| ' + $app.Name + ' | `scoop install ' + $app.Name + '` |')
}
$lines.Add("")
$lines.Add("## Portable apps")
$lines.Add("")
$lines.Add("These folders are not in Scoop and are not included. Ask the author for a copy if you want one.")
$lines.Add("")
$lines.Add("| App |")
$lines.Add("| --- |")
foreach ($app in $portableOptional) {
    $lines.Add("| " + $app.Name + " |")
}
Set-Content -LiteralPath (Join-Path $stage "OPTIONAL-APPS.md") -Value $lines -Encoding ASCII

$packageReadme = @'
PortableStart package

Extract the ZIP with 7-Zip. If there are several parts (.zip.001, .zip.002, ...),
open the .001 file and 7-Zip will join them.

Copy the extracted files and folders to the root of a USB drive or a local disk.
The root must hold PortableStart.exe, the Scoop folder, and the _PortableApps folder.

Run PortableStart.exe. Nothing is installed. Settings and favorites stay in
launcher.json next to the exe.

To add more apps, open the Packages window in the launcher. The optional apps are
listed in OPTIONAL-APPS.md.
'@
Set-Content -LiteralPath (Join-Path $stage "PACKAGE-README.txt") -Value $packageReadme -Encoding ASCII

Step "Making the ZIP"
Get-ChildItem -LiteralPath $WorkDir -Filter "PortableStart-$Tag.zip*" -ErrorAction SilentlyContinue |
    Remove-Item -Force
$archive = Join-Path $WorkDir "PortableStart-$Tag.zip"
Push-Location $stage
try {
    & $sevenZip a -tzip -mx=5 "-v$VolumeSize" $archive "*" | Out-Host
    $zipExit = $LASTEXITCODE
} finally {
    Pop-Location
}
if ($zipExit -gt 1) { Fail "7-Zip failed (exit $zipExit)" }

$parts = @(Get-ChildItem -LiteralPath $WorkDir -Filter "PortableStart-$Tag.zip*" | Sort-Object Name)
if ($parts.Count -eq 0) { Fail "No ZIP file was made." }
if ($parts.Count -eq 1 -and $parts[0].Name.EndsWith(".zip.001")) {
    $single = Join-Path $WorkDir "PortableStart-$Tag.zip"
    Move-Item -LiteralPath $parts[0].FullName -Destination $single -Force
    $parts = @(Get-Item -LiteralPath $single)
}
foreach ($part in $parts) {
    Write-Host ("  {0}  {1:N0} MB" -f $part.Name, ($part.Length / 1MB))
    if ($part.Length -gt 2GB) { Fail "A part is over 2 GB: $($part.Name)" }
}

if ($NoUpload) {
    Write-Host ""
    Write-Host "Package ready in $WorkDir"
    Write-Host "Upload skipped (-NoUpload)."
    return
}

Step "Uploading to GitHub"
if (-not $git) { $git = "git" }
$cred = ("protocol=https`nhost=github.com`n`n" | & $git credential fill) -join "`n"
$tokenLine = ($cred -split "`n" | Where-Object { $_ -like "password=*" } | Select-Object -First 1)
if (-not $tokenLine) { Fail "No GitHub sign-in found. Push once with Git Credential Manager." }
$token = $tokenLine.Substring("password=".Length)

$repoSlug = "GodisGoodAlways/buymeabeer"
try {
    $remote = (& $git -C $repoRoot remote get-url origin).Trim()
    $slug = $remote -replace '^https://github\.com/', '' -replace '^git@github\.com:', '' -replace '\.git$', ''
    if ($slug -match '^[^/]+/[^/]+$') { $repoSlug = $slug }
} catch { }

$headers = @{
    Authorization = "Bearer $token"
    Accept = "application/vnd.github+json"
    "User-Agent" = "PortableStart-packager"
}

$release = $null
try {
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repoSlug/releases/tags/$Tag" `
        -Headers $headers -Method Get
} catch { }
if (-not $release) {
    $body = @{
        tag_name = $Tag
        name = "PortableStart $Tag"
        body = "PortableStart package with the launcher, the favorite apps, and a portable Scoop copy for the Packages window."
        draft = $false
        prerelease = $false
        target_commitish = "main"
    } | ConvertTo-Json
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repoSlug/releases" `
        -Headers $headers -Method Post -Body $body -ContentType "application/json"
    Write-Host "Created release $Tag"
} else {
    Write-Host "Using existing release $Tag"
}

$assetList = @(Invoke-RestMethod -Uri "https://api.github.com/repos/$repoSlug/releases/$($release.id)/assets?per_page=100" -Headers $headers)
$files = @()
foreach ($part in $parts) { $files += $part }
$files += Get-Item -LiteralPath (Join-Path $stage "OPTIONAL-APPS.md")

foreach ($file in $files) {
    $existing = $assetList | Where-Object { $_.name -eq $file.Name } | Select-Object -First 1
    if ($existing) {
        if ($Replace) {
            Invoke-RestMethod -Uri "https://api.github.com/repos/$repoSlug/releases/assets/$($existing.id)" `
                -Headers $headers -Method Delete | Out-Null
            Write-Host "Replaced asset: $($file.Name)"
        } else {
            Write-Host "Skip existing asset: $($file.Name) (use -Replace to upload again)"
            continue
        }
    }

    $url = "https://uploads.github.com/repos/$repoSlug/releases/$($release.id)/assets?name=$([uri]::EscapeDataString($file.Name))"
    Write-Host "Uploading $($file.Name)..."
    $curlArgs = @(
        "-sS", "--retry", "3", "--retry-delay", "5",
        "-o", "NUL", "-w", "%{http_code}",
        "-X", "POST",
        "-H", "Authorization: Bearer $token",
        "-H", "Accept: application/vnd.github+json",
        "-H", "Content-Type: application/octet-stream",
        "--data-binary", "@$($file.FullName)",
        $url
    )
    $code = (& curl.exe @curlArgs).ToString()
    if ($LASTEXITCODE -ne 0 -or $code -ne "201") {
        Fail "Upload failed for $($file.Name): HTTP $code"
    }
}

Write-Host ""
Write-Host "Release: https://github.com/$repoSlug/releases/tag/$Tag"
Write-Host "Package: $WorkDir"

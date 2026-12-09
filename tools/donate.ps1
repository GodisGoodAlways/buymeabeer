# Renders tools/donate.svg to donate_434x100.rgba with a transparent background.
# Uses the Edge headless screenshot, then converts to raw RGBA.
Add-Type -AssemblyName System.Drawing

$here = $PSScriptRoot
$crate = Split-Path -Parent $here
$edge = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
$png = Join-Path $env:TEMP 'donate4x.png'
$profileDir = Join-Path $env:TEMP 'edge_donate'

if (-not (Test-Path $edge)) {
    "Edge not found: the donation picture was not rebuilt"
    exit 1
}

$args = @(
    '--headless=new',
    '--disable-gpu',
    '--hide-scrollbars',
    '--default-background-color=00000000',
    '--window-size=868,200',
    "--user-data-dir=$profileDir",
    "--screenshot=$png",
    ("file:///" + (Join-Path $here 'donate.html').Replace('\', '/'))
)
$args = $args -replace '\\', '\'
$process = Start-Process -FilePath $edge -ArgumentList $args -Wait -PassThru -NoNewWindow
if (-not (Test-Path $png)) {
    "No screenshot was written"
    exit 1
}

$src = [System.Drawing.Image]::FromFile($png)
$w = 434
$h = 100
$bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
$g.DrawImage($src, (New-Object System.Drawing.Rectangle 0, 0, $w, $h))
$g.Dispose()
$src.Dispose()

$rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
$data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$bgra = New-Object byte[] ($w * $h * 4)
[System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bgra, 0, $bgra.Length)
$bmp.UnlockBits($data)
$bmp.Dispose()

$rgba = New-Object byte[] ($w * $h * 4)
for ($i = 0; $i -lt $bgra.Length; $i += 4) {
    $rgba[$i] = $bgra[$i + 2]
    $rgba[$i + 1] = $bgra[$i + 1]
    $rgba[$i + 2] = $bgra[$i]
    $rgba[$i + 3] = $bgra[$i + 3]
}
$out = Join-Path $crate 'donate_434x100.rgba'
[System.IO.File]::WriteAllBytes($out, $rgba)
Remove-Item $png -ErrorAction SilentlyContinue
"$out bytes=$((Get-Item $out).Length)"

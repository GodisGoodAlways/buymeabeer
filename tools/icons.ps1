# Draws the launcher icon: a white brain with orbits on a blue rounded tile.
# Every size is drawn at 4x and then halved, so 16 px stays sharp.
# Writes app.ico (16..256 px) and app_icon_64.rgba (64x64 RGBA) next to the crate.
Add-Type -AssemblyName System.Drawing

$crate = Split-Path -Parent $PSScriptRoot
$design = 1024.0 # all art coordinates are written in this 1024 unit space

function New-RoundedPath([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $path.AddArc($x, $y, $d, $d, 180, 90)
    $path.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $path.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function New-IconBitmap([int]$size) {
    $over = $size * 4
    $scale = $over / $design
    $big = New-Object System.Drawing.Bitmap($over, $over, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($big)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.ScaleTransform($scale, $scale)

    # Blue tile.
    $tile = New-RoundedPath 0 0 $design $design 230
    $bounds = New-Object System.Drawing.Rectangle 0, 0, $design, $design
    $fill = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $bounds,
        [System.Drawing.Color]::FromArgb(255, 59, 130, 246),
        [System.Drawing.Color]::FromArgb(255, 29, 78, 216),
        90)
    $g.FillPath($fill, $tile)

    # Light sheen on the top half, so the tile has depth.
    $sheenRect = New-Object System.Drawing.Rectangle 0, 0, $design, ([int]($design * 0.52))
    $sheen = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $sheenRect,
        [System.Drawing.Color]::FromArgb(32, 255, 255, 255),
        [System.Drawing.Color]::FromArgb(0, 255, 255, 255),
        90)
    $g.SetClip($tile)
    $g.FillRectangle($sheen, $sheenRect)
    $g.ResetClip()

    # Atomic mind: two orbits behind a brain.
    $white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 255, 255, 255))
    # Thin lines vanish at 16 px, so the small sizes get a thicker orbit.
    $orbitWidth = if ($size -le 32) { 46 } else { 28 }
    $orbit = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 255, 255, 255), $orbitWidth)
    $orbit.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round
    foreach ($angle in @(0, 60, 120)) {
        $state = $g.Save()
        $g.TranslateTransform(512, 512)
        $g.RotateTransform([single]$angle)
        $g.DrawEllipse($orbit, -440, -122, 880, 244)
        # One electron at the tip of each orbit.
        $g.FillEllipse($white, 440 - 24, -24, 48, 48)
        $g.Restore($state)
    }

    # Brain: a ring of round bumps that reads as folded grey matter.
    $brain = New-Object System.Drawing.Bitmap(1024, 1024, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $b = [System.Drawing.Graphics]::FromImage($brain)
    $b.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $b.FillEllipse($white, (512 - 136), (512 - 144), 272, 288)
    for ($i = 0; $i -lt 12; $i++) {
        $a = ($i * 30) * [math]::PI / 180
        $x = 512 + [math]::Cos($a) * 180
        $y = 512 + [math]::Sin($a) * 150
        $r = if ($i % 2 -eq 0) { 66 } else { 55 }
        $b.FillEllipse($white, ($x - $r), ($y - $r), (2 * $r), (2 * $r))
    }
    # Clear the fissure with a source copy, so the gap is real transparency.
    $b.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceCopy
    $clear = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::Transparent)
    $b.FillRectangle($clear, 501, 336, 22, 352)
    $b.FillEllipse($clear, 501, 300, 22, 80)
    $b.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceOver
    # Two grooves per side, so the shape reads as a brain and not a cloud.
    $groove = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(95, 43, 100, 214), 13)
    $groove.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $groove.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $b.DrawArc($groove, 350, 400, 160, 120, 210, 120)
    $b.DrawArc($groove, 356, 500, 160, 120, 210, 120)
    $b.DrawArc($groove, 514, 400, 160, 120, 210, 120)
    $b.DrawArc($groove, 508, 500, 160, 120, 210, 120)
    $b.Dispose()
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.DrawImage($brain, 0, 0, 1024, 1024)
    $brain.Dispose()

    # Soft dark edge, so the tile reads on a light or a dark background.
    $edge = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(70, 15, 23, 42), 10)
    $g.DrawPath($edge, (New-RoundedPath 5 5 ($design - 10) ($design - 10) 226))
    $g.Dispose()

    $final = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $small = [System.Drawing.Graphics]::FromImage($final)
    $small.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $small.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $small.DrawImage($big, (New-Object System.Drawing.Rectangle 0, 0, $size, $size))
    $small.Dispose()
    $big.Dispose()
    return $final
}

# Multi-size .ico for the exe file icon.
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$pngs = @()
$cache = @{}
foreach ($size in $sizes) {
    $bitmap = New-IconBitmap $size
    $cache[$size] = $bitmap
    $stream = New-Object System.IO.MemoryStream
    $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngs += , $stream.ToArray()
}

$icoPath = Join-Path $crate 'app.ico'
$file = New-Object System.IO.FileStream($icoPath, [System.IO.FileMode]::Create)
$writer = New-Object System.IO.BinaryWriter($file)
$writer.Write([UInt16]0)
$writer.Write([UInt16]1)
$writer.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $size = $sizes[$i]
    $dim = if ($size -ge 256) { 0 } else { $size }
    $writer.Write([Byte]$dim)
    $writer.Write([Byte]$dim)
    $writer.Write([Byte]0)
    $writer.Write([Byte]0)
    $writer.Write([UInt16]1)
    $writer.Write([UInt16]32)
    $writer.Write([UInt32]$pngs[$i].Length)
    $writer.Write([UInt32]$offset)
    $offset += $pngs[$i].Length
}
foreach ($png in $pngs) { $writer.Write($png) }
$writer.Flush()
$file.Close()

# Raw RGBA for the window icon that eframe shows.
$b64 = $cache[64]
$rgba = New-Object byte[] (64 * 64 * 4)
$index = 0
for ($y = 0; $y -lt 64; $y++) {
    for ($x = 0; $x -lt 64; $x++) {
        $c = $b64.GetPixel($x, $y)
        $rgba[$index] = $c.R
        $rgba[$index + 1] = $c.G
        $rgba[$index + 2] = $c.B
        $rgba[$index + 3] = $c.A
        $index += 4
    }
}
[System.IO.File]::WriteAllBytes((Join-Path $crate 'app_icon_64.rgba'), $rgba)

# Previews for checking the design: 256 px, and 16 px blown up to 256 px.
$cache[256].Save((Join-Path $env:TEMP 'icon_preview_256.png'), [System.Drawing.Imaging.ImageFormat]::Png)
$blown = New-Object System.Drawing.Bitmap(256, 256)
$bg = [System.Drawing.Graphics]::FromImage($blown)
$bg.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
$bg.DrawImage($cache[16], (New-Object System.Drawing.Rectangle 0, 0, 256, 256))
$bg.Dispose()
$blown.Save((Join-Path $env:TEMP 'icon_preview_16.png'), [System.Drawing.Imaging.ImageFormat]::Png)
foreach ($bitmap in $cache.Values) { $bitmap.Dispose() }

"ico=$icoPath bytes=$((Get-Item $icoPath).Length)"

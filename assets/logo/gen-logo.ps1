# AetherRS logo generator: renders the logo with GDI+ at every icon size and writes
#   aetherrs.ico (16..256, PNG frames) and aetherrs-<size>.png previews next to this script.
# Design (256-unit grid): an "A" of two rounded strokes (violet left, cyan right) with an orbit ring
# that passes behind the left leg and in front of the right leg, plus a four-point star.
# Small sizes (<= 24 px) drop the star and use thicker strokes so the shape stays readable.
param([string]$OutDir = $PSScriptRoot, [switch]$PreviewOnly)
Add-Type -AssemblyName System.Drawing

function New-Color([string]$hex, [int]$a = 255) {
    $v = [Convert]::ToInt32($hex.TrimStart('#'), 16)
    [System.Drawing.Color]::FromArgb($a, ($v -shr 16) -band 255, ($v -shr 8) -band 255, $v -band 255)
}

function Draw-Logo([int]$s) {
    $bmp = New-Object System.Drawing.Bitmap $s, $s, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'; $g.CompositingQuality = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $k = $s / 256.0
    $g.ScaleTransform([float]$k, [float]$k)
    $small = $s -le 24
    $legW = if ($small) { 50 } else { 40 }
    $orbW = if ($small) { 20 } else { 15 }

    $apex = New-Object System.Drawing.PointF 128, 34
    $lf = New-Object System.Drawing.PointF 46, 220
    $rf = New-Object System.Drawing.PointF 210, 220

    function Leg($from, $to, $c1, $c2) {
        # Extend the gradient past both round caps so the caps keep the end colors (no wrap-around).
        $dx = $to.X - $from.X; $dy = $to.Y - $from.Y; $len = [Math]::Sqrt($dx * $dx + $dy * $dy)
        $ex = $dx / $len * ($legW / 2 + 1); $ey = $dy / $len * ($legW / 2 + 1)
        $g0 = New-Object System.Drawing.PointF ([float]($from.X - $ex)), ([float]($from.Y - $ey))
        $g1 = New-Object System.Drawing.PointF ([float]($to.X + $ex)), ([float]($to.Y + $ey))
        $br = New-Object System.Drawing.Drawing2D.LinearGradientBrush $g0, $g1, (New-Color $c1), (New-Color $c2)
        $br.WrapMode = 'TileFlipXY'
        $pen = New-Object System.Drawing.Pen $br, $legW
        $pen.StartCap = 'Round'; $pen.EndCap = 'Round'
        $g.DrawLine($pen, $from, $to)
        $pen.Dispose(); $br.Dispose()
    }

    # Orbit ring: an ellipse tilted -16 degrees around the crossbar height.
    $orbit = New-Object System.Drawing.Drawing2D.GraphicsPath
    $orbit.AddEllipse([float]10, [float]124, [float]236, [float]64)
    $m = New-Object System.Drawing.Drawing2D.Matrix
    $m.RotateAt([float]-16, (New-Object System.Drawing.PointF 128, 156))
    $orbit.Transform($m)
    $obr = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.PointF 0, 0), (New-Object System.Drawing.PointF 256, 0), (New-Color '8B5CF6'), (New-Color '67E8F9')
    $open = New-Object System.Drawing.Pen $obr, $orbW

    # 1) right leg (the ring passes in front of it), 2) ring, 3) left leg on top (ring passes behind it).
    Leg $apex $rf '22D3EE' '2563EB'
    $g.DrawPath($open, $orbit)
    Leg $apex $lf 'A78BFA' '5B21B6'
    # Re-draw the ring's front arc over the right leg's lower half so the ring visibly loops through the A.
    $clip = New-Object System.Drawing.RectangleF 150, 100, 106, 120
    $g.SetClip($clip)
    $g.DrawPath($open, $orbit)
    $g.ResetClip()

    if (-not $small) {
        # Four-point star at the top right.
        $cx = 212; $cy = 60; $ro = 30; $ri = 7
        $pts = for ($i = 0; $i -lt 8; $i++) {
            $ang = [Math]::PI / 4 * $i - [Math]::PI / 2
            $rad = if ($i % 2 -eq 0) { $ro } else { $ri }
            New-Object System.Drawing.PointF ([float]($cx + $rad * [Math]::Cos($ang))), ([float]($cy + $rad * [Math]::Sin($ang)))
        }
        $sb = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.PointF ($cx - $ro), ($cy - $ro)), (New-Object System.Drawing.PointF ($cx + $ro), ($cy + $ro)), (New-Color '67E8F9'), (New-Color 'A78BFA')
        $g.FillPolygon($sb, [System.Drawing.PointF[]]$pts)
        $sb.Dispose()
    }
    $open.Dispose(); $obr.Dispose(); $orbit.Dispose(); $g.Dispose()
    $bmp
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 96, 128, 256
$frames = @()
foreach ($s in $sizes) {
    $bmp = Draw-Logo $s
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $frames += , @($s, $ms.ToArray())
    if ($s -in 16, 32, 48, 256) { $bmp.Save((Join-Path $OutDir "aetherrs-$s.png"), [System.Drawing.Imaging.ImageFormat]::Png) }
    $bmp.Dispose()
}
if ($PreviewOnly) { return }

# ICO container: ICONDIR + ICONDIRENTRY per frame, PNG-compressed frames.
$fs = [System.IO.File]::Create((Join-Path $OutDir 'aetherrs.ico'))
$bw = New-Object System.IO.BinaryWriter $fs
$bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$frames.Count)
$offset = 6 + 16 * $frames.Count
foreach ($f in $frames) {
    $sz = $f[0]; $data = $f[1]
    $dim = if ($sz -ge 256) { 0 } else { $sz }
    $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([UInt16]1); $bw.Write([UInt16]32)
    $bw.Write([UInt32]$data.Length); $bw.Write([UInt32]$offset)
    $offset += $data.Length
}
foreach ($f in $frames) { $bw.Write([byte[]]$f[1]) }
$bw.Close()
'aetherrs.ico written'

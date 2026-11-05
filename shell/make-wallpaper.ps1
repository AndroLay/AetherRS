param(
    [ValidateSet('Blue', 'Purple', 'Gold', 'Green', 'Night', 'All')][string]$Theme = 'All',
    [int]$Width = 0, [int]$Height = 0,
    [string]$OutDir = (Join-Path $PSScriptRoot 'wallpapers')
)
# make-wallpaper.ps1 - wallpaper orisinal gaya "Windows 12 concept": pita sutra lembut + busur cakram.
# Dirender dengan System.Drawing pada resolusi fisik layar agar tajam (tanpa skala dari Windows).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

if ($Width -le 0 -or $Height -le 0) {
    $vc = Get-CimInstance Win32_VideoController | Where-Object { $_.CurrentHorizontalResolution -gt 0 } | Select-Object -First 1
    if ($vc) { $Width = [int]$vc.CurrentHorizontalResolution; $Height = [int]$vc.CurrentVerticalResolution }
    else { $Width = 1920; $Height = 1200 }
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function C([string]$hex, [int]$a = 255) {
    $v = [Convert]::ToInt32($hex.TrimStart('#'), 16)
    [System.Drawing.Color]::FromArgb($a, ($v -shr 16) -band 255, ($v -shr 8) -band 255, $v -band 255)
}
function Lerp([double]$a, [double]$b, [double]$t) { $a + ($b - $a) * $t }
function LerpC($c1, $c2, [double]$t, [int]$alpha) {
    [System.Drawing.Color]::FromArgb([math]::Max(0, [math]::Min(255, $alpha)),
        [int](Lerp $c1.R $c2.R $t), [int](Lerp $c1.G $c2.G $t), [int](Lerp $c1.B $c2.B $t))
}
function Smooth([double]$e0, [double]$e1, [double]$x) { $t = [math]::Max(0, [math]::Min(1, ($x - $e0) / ($e1 - $e0))); $t * $t * (3 - 2 * $t) }

# Pita sutra: ratusan helai bezier tipis beralpha rendah di antara dua tepi (A dan B).
function Draw-Silk($g, $rib, [int]$W, [int]$H, $rng, [double]$aA, [double]$aB, [int]$n, [double]$thick, [double]$jit, [double]$sheen) {
    $A = $rib.A; $B = $rib.B
    $ca = C $rib.ColorA; $cb = C $rib.ColorB
    $dx = (($B[0][0] - $A[0][0]) + ($B[3][0] - $A[3][0])) / 2 * $W
    $dy = (($B[0][1] - $A[0][1]) + ($B[3][1] - $A[3][1])) / 2 * $H
    $span = [math]::Sqrt($dx * $dx + $dy * $dy)
    $penW = [math]::Max(1.0, $span / $n * $thick)
    for ($k = 0; $k -lt $n; $k++) {
        $s = $k / ($n - 1)
        $j = $jit
        $pts = New-Object 'System.Drawing.PointF[]' 4
        for ($i = 0; $i -lt 4; $i++) {
            $x = (Lerp $A[$i][0] $B[$i][0] $s) + ($rng.NextDouble() - 0.5) * $j
            $y = (Lerp $A[$i][1] $B[$i][1] $s) + ($rng.NextDouble() - 0.5) * $j
            $pts[$i] = New-Object System.Drawing.PointF -ArgumentList ([float]($x * $W)), ([float]($y * $H))
        }
        $fade = (Smooth 0 $rib.FeatherA $s) * (1 - (Smooth (1 - $rib.FeatherB) 1 $s))
        $alpha = (Lerp $aA $aB $s) * $fade * (0.75 + 0.5 * $rng.NextDouble())
        $t = [math]::Pow($s, $rib.Gamma)
        $col = LerpC $ca $cb $t ([int]($alpha * 255))
        if ($rng.NextDouble() -lt $sheen) { $col = [System.Drawing.Color]::FromArgb([int]($alpha * 255 * 0.8), 255, 255, 255) }
        $pen = New-Object System.Drawing.Pen -ArgumentList $col, ([float]($penW * (0.7 + 0.6 * $rng.NextDouble())))
        $g.DrawBezier($pen, $pts[0], $pts[1], $pts[2], $pts[3])
        $pen.Dispose()
    }
}

function Draw-Disc($g, $d, [int]$W, [int]$H) {
    $cx = $d.CX * $W; $cy = $d.CY * $H; $r = $d.R * $W
    $rect = New-Object System.Drawing.RectangleF -ArgumentList ([float]($cx - $r)), ([float]($cy - $r)), ([float](2 * $r)), ([float](2 * $r))
    # bayangan lembut di luar tepi
    for ($i = 1; $i -le 28; $i++) {
        $a = [int](26 * (1 - $i / 28.0))
        $pen = New-Object System.Drawing.Pen -ArgumentList (C $d.Shadow $a), ([float]3)
        $rr = $r + $i * 2
        $g.DrawEllipse($pen, [float]($cx - $rr), [float]($cy - $rr), [float](2 * $rr), [float](2 * $rr)); $pen.Dispose()
    }
    $lb = New-Object System.Drawing.Drawing2D.LinearGradientBrush -ArgumentList $rect, (C $d.FillA $d.FillAlpha), (C $d.FillB $d.FillAlpha), ([float]$d.Angle)
    $g.FillEllipse($lb, $rect); $lb.Dispose()
    # bayangan dalam dekat tepi
    for ($i = 1; $i -le 40; $i++) {
        $a = [int](34 * (1 - $i / 40.0))
        $pen = New-Object System.Drawing.Pen -ArgumentList (C $d.Inner $a), ([float]3)
        $rr = $r - $i * 2.5
        $g.DrawEllipse($pen, [float]($cx - $rr), [float]($cy - $rr), [float](2 * $rr), [float](2 * $rr)); $pen.Dispose()
    }
    $pen = New-Object System.Drawing.Pen -ArgumentList (C $d.Line 210), ([float]([math]::Max(2, $W / 900)))
    $g.DrawEllipse($pen, [float]($cx - $r - 3), [float]($cy - $r - 3), [float](2 * $r + 6), [float](2 * $r + 6)); $pen.Dispose()
    $pen = New-Object System.Drawing.Pen -ArgumentList (C $d.Rim 255), ([float]([math]::Max(3, $W / 450)))
    $g.DrawEllipse($pen, $rect); $pen.Dispose()
}

$themes = @{
    Blue = @{
        Bg = @('#F7F8FD', '#E8EBF9', '#D8DDF4'); Glow = @(0.18, 0.12, '#FFFFFF')
        Ribbons = @(
            @{ A = @(@(-0.06, 0.24), @(0.16, 0.27), @(0.33, 0.58), @(0.42, 1.06)); B = @(@(-0.06, 0.86), @(0.06, 0.88), @(0.17, 0.98), @(0.24, 1.06));
               ColorA = '#7F92EC'; ColorB = '#1729BD'; BodyA = 0.03; BodyB = 0.68; AlphaA = 0.05; AlphaB = 0.30; FeatherA = 0.45; FeatherB = 0.05; Gamma = 0.7; Strands = 520; Thick = 1.6; Jitter = 0.008; Sheen = 0.05 },
            @{ A = @(@(0.30, -0.06), @(0.38, 0.32), @(0.62, 0.36), @(1.06, 0.10)); B = @(@(0.50, -0.06), @(0.50, 0.08), @(0.66, 0.06), @(1.06, -0.15));
               ColorA = '#1C30C4'; ColorB = '#8FA0EE'; BodyA = 0.66; BodyB = 0.03; AlphaA = 0.30; AlphaB = 0.04; FeatherA = 0.04; FeatherB = 0.50; Gamma = 1.0; Strands = 440; Thick = 1.6; Jitter = 0.007; Sheen = 0.05 },
            @{ A = @(@(0.40, 0.22), @(0.44, 0.52), @(0.46, 0.80), @(0.50, 1.06)); B = @(@(0.52, 0.16), @(0.57, 0.44), @(0.57, 0.80), @(0.60, 1.06));
               ColorA = '#192DC2'; ColorB = '#3D53D8'; BodyA = 0.72; BodyB = 0.40; AlphaA = 0.28; AlphaB = 0.16; FeatherA = 0.03; FeatherB = 0.35; Gamma = 1.0; Strands = 380; Thick = 1.6; Jitter = 0.005; Sheen = 0.04 },
            @{ A = @(@(0.355, -0.06), @(0.385, 0.30), @(0.405, 0.64), @(0.455, 1.06)); B = @(@(0.385, -0.06), @(0.415, 0.30), @(0.437, 0.64), @(0.49, 1.06));
               ColorA = '#FFFFFF'; ColorB = '#EEF1FF'; BodyA = 0.60; BodyB = 0.20; AlphaA = 0.45; AlphaB = 0.18; FeatherA = 0.20; FeatherB = 0.50; Gamma = 1.0; Strands = 140; Thick = 1.6; Jitter = 0.002; Sheen = 0.0 }
        )
        Disc = @{ CX = 1.20; CY = 1.25; R = 0.755; FillA = '#E0E4F8'; FillB = '#F7F8FE'; FillAlpha = 252; Angle = 35; Inner = '#6E7FDB'; Shadow = '#1A2790'; Line = '#3549D9'; Rim = '#FFFFFF' }
    }
    Night = @{
        Bg = @('#080B16', '#0F1430', '#1A1342'); Glow = @(0.20, 0.15, '#2B3A8C')
        Ribbons = @(
            @{ A = @(@(-0.06, 0.24), @(0.16, 0.27), @(0.33, 0.58), @(0.42, 1.06)); B = @(@(-0.06, 0.86), @(0.06, 0.88), @(0.17, 0.98), @(0.24, 1.06));
               ColorA = '#4E66F0'; ColorB = '#1A27A8'; BodyA = 0.04; BodyB = 0.72; AlphaA = 0.06; AlphaB = 0.34; FeatherA = 0.45; FeatherB = 0.05; Gamma = 0.7; Strands = 520; Thick = 1.6; Jitter = 0.008; Sheen = 0.06 },
            @{ A = @(@(0.30, -0.06), @(0.38, 0.32), @(0.62, 0.36), @(1.06, 0.10)); B = @(@(0.50, -0.06), @(0.50, 0.08), @(0.66, 0.06), @(1.06, -0.15));
               ColorA = '#2A35B8'; ColorB = '#6D5BE8'; BodyA = 0.68; BodyB = 0.04; AlphaA = 0.32; AlphaB = 0.05; FeatherA = 0.04; FeatherB = 0.50; Gamma = 1.0; Strands = 440; Thick = 1.6; Jitter = 0.007; Sheen = 0.06 },
            @{ A = @(@(0.40, 0.22), @(0.44, 0.52), @(0.46, 0.80), @(0.50, 1.06)); B = @(@(0.52, 0.16), @(0.57, 0.44), @(0.57, 0.80), @(0.60, 1.06));
               ColorA = '#2333C4'; ColorB = '#4B3FC9'; BodyA = 0.74; BodyB = 0.40; AlphaA = 0.30; AlphaB = 0.16; FeatherA = 0.03; FeatherB = 0.35; Gamma = 1.0; Strands = 380; Thick = 1.6; Jitter = 0.005; Sheen = 0.05 },
            @{ A = @(@(0.355, -0.06), @(0.385, 0.30), @(0.405, 0.64), @(0.455, 1.06)); B = @(@(0.385, -0.06), @(0.415, 0.30), @(0.437, 0.64), @(0.49, 1.06));
               ColorA = '#A9B6FF'; ColorB = '#7A84F0'; BodyA = 0.20; BodyB = 0.05; AlphaA = 0.22; AlphaB = 0.08; FeatherA = 0.20; FeatherB = 0.50; Gamma = 1.0; Strands = 140; Thick = 1.6; Jitter = 0.002; Sheen = 0.0 }
        )
        Disc = @{ CX = 1.20; CY = 1.25; R = 0.755; FillA = '#161B3A'; FillB = '#0B0F24'; FillAlpha = 250; Angle = 35; Inner = '#5867F2'; Shadow = '#000000'; Line = '#5B6EF5'; Rim = '#B8C2FF' }
    }
    Purple = @{
        Bg = @('#FCF8FD', '#F4EAF8', '#EADCF2'); Glow = @(0.75, 0.80, '#FFFFFF')
        Ribbons = @(
            @{ A = @(@(-0.06, 0.60), @(0.30, 0.70), @(0.55, 0.18), @(1.06, -0.06)); B = @(@(-0.06, 1.06), @(0.42, 1.00), @(0.70, 0.40), @(1.06, 0.26));
               ColorA = '#E9B8F2'; ColorB = '#7410A6'; BodyA = 0.03; BodyB = 0.52; AlphaA = 0.04; AlphaB = 0.26; FeatherA = 0.40; FeatherB = 0.06; Gamma = 0.7; Strands = 560; Thick = 1.6; Jitter = 0.008; Sheen = 0.05 },
            @{ A = @(@(-0.06, 0.08), @(0.20, 0.06), @(0.42, 0.24), @(0.64, 0.08)); B = @(@(-0.06, 0.40), @(0.18, 0.34), @(0.40, 0.46), @(0.68, 0.30));
               ColorA = '#F6DCF9'; ColorB = '#B03FCF'; BodyA = 0.02; BodyB = 0.40; AlphaA = 0.04; AlphaB = 0.20; FeatherA = 0.40; FeatherB = 0.15; Gamma = 1.0; Strands = 380; Thick = 1.6; Jitter = 0.008; Sheen = 0.05 },
            @{ A = @(@(-0.06, 0.585), @(0.29, 0.685), @(0.545, 0.165), @(1.06, -0.075)); B = @(@(-0.06, 0.62), @(0.31, 0.72), @(0.56, 0.20), @(1.06, -0.04));
               ColorA = '#FFFFFF'; ColorB = '#FBEFFF'; BodyA = 0.30; BodyB = 0.10; AlphaA = 0.22; AlphaB = 0.15; FeatherA = 0.10; FeatherB = 0.50; Gamma = 1.0; Strands = 120; Thick = 1.6; Jitter = 0.003; Sheen = 0.0 }
        )
        Disc = $null
    }
    Gold = @{
        Bg = @('#F0F0EE', '#E8E8E5', '#DDDDD9'); Glow = @(0.55, 0.30, '#FFFFFF')
        Ribbons = @(
            @{ A = @(@(0.06, -0.06), @(0.20, 0.26), @(0.36, 0.60), @(0.53, 1.06)); B = @(@(-0.10, 0.04), @(0.02, 0.40), @(0.15, 0.80), @(0.28, 1.06));
               ColorA = '#A9821F'; ColorB = '#F2E6BB'; BodyA = 0.50; BodyB = 0.02; AlphaA = 0.28; AlphaB = 0.04; FeatherA = 0.04; FeatherB = 0.50; Gamma = 1.0; Strands = 480; Thick = 1.6; Jitter = 0.008; Sheen = 0.05 },
            @{ A = @(@(0.62, -0.06), @(0.75, 0.14), @(0.90, 0.20), @(1.06, 0.12)); B = @(@(0.80, -0.06), @(0.86, 0.04), @(0.96, 0.06), @(1.06, 0.00));
               ColorA = '#DCC27A'; ColorB = '#F7EFD2'; BodyA = 0.35; BodyB = 0.02; AlphaA = 0.18; AlphaB = 0.04; FeatherA = 0.10; FeatherB = 0.45; Gamma = 1.0; Strands = 200; Thick = 1.6; Jitter = 0.008; Sheen = 0.04 }
        )
        Disc = @{ CX = 1.12; CY = 0.80; R = 0.40; FillA = '#EAE3CE'; FillB = '#F7F4EC'; FillAlpha = 232; Angle = 200; Inner = '#C9A44A'; Shadow = '#6B5A2A'; Line = '#C49A35'; Rim = '#FFFDF5' }
    }
    Green = @{
        Bg = @('#EEF6EA', '#DDEFD3', '#C8E3B8'); Glow = @(0.30, 0.25, '#FFFFFF')
        Ribbons = @(
            @{ A = @(@(-0.06, 0.70), @(0.30, 0.55), @(0.62, 0.70), @(1.06, 0.30)); B = @(@(-0.06, 1.06), @(0.35, 0.95), @(0.70, 1.06), @(1.06, 0.85));
               ColorA = '#B9DDA2'; ColorB = '#2C7A14'; BodyA = 0.03; BodyB = 0.50; AlphaA = 0.03; AlphaB = 0.16; FeatherA = 0.45; FeatherB = 0.10; Gamma = 0.8; Strands = 360; Thick = 2.0; Jitter = 0.012; Sheen = 0.04 },
            @{ A = @(@(0.20, -0.06), @(0.45, 0.10), @(0.70, 0.02), @(1.06, 0.20)); B = @(@(0.10, 0.20), @(0.40, 0.34), @(0.72, 0.28), @(1.06, 0.48));
               ColorA = '#DCEFD0'; ColorB = '#64A63A'; BodyA = 0.03; BodyB = 0.38; AlphaA = 0.03; AlphaB = 0.14; FeatherA = 0.40; FeatherB = 0.30; Gamma = 1.0; Strands = 260; Thick = 2.0; Jitter = 0.012; Sheen = 0.04 }
        )
        Disc = $null
    }
}

$list = if ($Theme -eq 'All') { 'Blue', 'Purple', 'Gold', 'Green', 'Night' } else { @($Theme) }
foreach ($name in $list) {
    $t = $themes[$name]
    $bmp = New-Object System.Drawing.Bitmap -ArgumentList $Width, $Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.CompositingQuality = 'HighQuality'; $g.InterpolationMode = 'HighQualityBicubic'
    $rect = New-Object System.Drawing.Rectangle -ArgumentList 0, 0, $Width, $Height
    $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush -ArgumentList $rect, (C $t.Bg[0]), (C $t.Bg[2]), ([float]32)
    $blend = New-Object System.Drawing.Drawing2D.ColorBlend -ArgumentList 3
    $blend.Colors = [System.Drawing.Color[]]@((C $t.Bg[0]), (C $t.Bg[1]), (C $t.Bg[2])); $blend.Positions = [float[]]@(0, 0.5, 1)
    $bg.InterpolationColors = $blend
    $g.FillRectangle($bg, $rect); $bg.Dispose()
    $gp = New-Object System.Drawing.Drawing2D.GraphicsPath
    $gr = [float]($Width * 0.45)
    $gp.AddEllipse([float]($t.Glow[0] * $Width - $gr), [float]($t.Glow[1] * $Height - $gr), [float](2 * $gr), [float](2 * $gr))
    $pg = New-Object System.Drawing.Drawing2D.PathGradientBrush -ArgumentList $gp
    $pg.CenterColor = C $t.Glow[2] 170; $pg.SurroundColors = [System.Drawing.Color[]]@((C $t.Glow[2] 0))
    $g.FillPath($pg, $gp); $pg.Dispose(); $gp.Dispose()
    $rng = New-Object System.Random -ArgumentList 12
    $lw = [int]($Width / 6); $lh = [int]($Height / 6)
    $low = New-Object System.Drawing.Bitmap -ArgumentList $lw, $lh
    $gl = [System.Drawing.Graphics]::FromImage($low); $gl.SmoothingMode = 'AntiAlias'
    foreach ($rib in $t.Ribbons) { Draw-Silk $gl $rib $lw $lh $rng $rib.BodyA $rib.BodyB 90 3.2 0 0 }
    $gl.Dispose()
    $g.DrawImage($low, (New-Object System.Drawing.Rectangle -ArgumentList -3, -3, ($Width + 6), ($Height + 6))); $low.Dispose()
    foreach ($rib in $t.Ribbons) { Draw-Silk $g $rib $Width $Height $rng $rib.AlphaA $rib.AlphaB $rib.Strands $rib.Thick $rib.Jitter $rib.Sheen }
    if ($t.Disc) { Draw-Disc $g $t.Disc $Width $Height }
    $g.Dispose()
    $out = Join-Path $OutDir ("win12-{0}.png" -f $name.ToLower())
    $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
    "{0} -> {1} ({2}x{3})" -f $name, $out, $Width, $Height
}

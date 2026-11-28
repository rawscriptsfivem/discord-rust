Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

function New-RoundRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return $p
}

function Draw-Master {
    $S = 1024
    $bmp = New-Object System.Drawing.Bitmap $S, $S, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.TextRenderingHint = 'AntiAliasGridFit'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.Clear([System.Drawing.Color]::Transparent)

    $bg = New-RoundRect 16 16 992 992 230
    $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.Point 0, 0), (New-Object System.Drawing.Point $S, $S), ([System.Drawing.Color]::FromArgb(255, 255, 72, 72)), ([System.Drawing.Color]::FromArgb(255, 168, 0, 24))
    $g.FillPath($grad, $bg)

    $g.SetClip($bg)
    $shine = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.Point 0, 0), (New-Object System.Drawing.Point 0, 520), ([System.Drawing.Color]::FromArgb(60, 255, 255, 255)), ([System.Drawing.Color]::FromArgb(0, 255, 255, 255))
    $g.FillEllipse($shine, -200, -560, 1424, 1040)

    $bx = 180; $by = 200; $bw = 580; $bh = 420
    $shadow = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(70, 80, 0, 10))
    $sp = New-RoundRect ($bx + 14) ($by + 26) $bw $bh 150
    $g.FillPath($shadow, $sp)

    $white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::White)
    $bubble = New-RoundRect $bx $by $bw $bh 150
    $tail = New-Object System.Drawing.Drawing2D.GraphicsPath
    $tail.AddBezier(250, 560, 250, 660, 210, 720, 160, 760)
    $tail.AddBezier(160, 760, 290, 750, 370, 700, 410, 600)
    $tail.CloseFigure()
    $g.FillPath($white, $bubble)
    $g.FillPath($white, $tail)

    $eye = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 190, 10, 30))
    $g.FillPath($eye, (New-RoundRect 340 330 92 150 46))
    $g.FillPath($eye, (New-RoundRect 508 330 92 150 46))

    $state = $g.Save()
    $g.TranslateTransform(770, 770)
    $g.RotateTransform(-45)
    $bandShadow = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(90, 40, 0, 0))
    $g.FillRectangle($bandShadow, -700, -88, 1400, 196)
    $band = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 22, 10, 14))
    $g.FillRectangle($band, -700, -96, 1400, 184)
    $edge = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(255, 255, 90, 90)), 10
    $g.DrawLine($edge, -700, -96, 700, -96)
    $g.DrawLine($edge, -700, 88, 700, 88)

    $font = New-Object System.Drawing.Font 'Segoe UI Black', 118, ([System.Drawing.FontStyle]::Bold), ([System.Drawing.GraphicsUnit]::Pixel)
    $fmt = New-Object System.Drawing.StringFormat
    $fmt.Alignment = 'Center'; $fmt.LineAlignment = 'Center'
    $text = 'R U S T'
    $g.DrawString($text, $font, $white, (New-Object System.Drawing.RectangleF -400, -100, 800, 200), $fmt)
    $g.Restore($state)

    $g.ResetClip()
    $rim = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(70, 255, 255, 255)), 6
    $g.DrawPath($rim, $bg)
    $g.Dispose()
    return $bmp
}

function Resize([System.Drawing.Bitmap]$src, [int]$size) {
    $b = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($b)
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $g.SmoothingMode = 'AntiAlias'
    $g.DrawImage($src, 0, 0, $size, $size)
    $g.Dispose()
    return $b
}

$master = Draw-Master
$sizes = 16, 24, 32, 48, 64, 128, 256
$pngs = @()
foreach ($s in $sizes) {
    $ms = New-Object System.IO.MemoryStream
    (Resize $master $s).Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngs += , $ms.ToArray()
}
(Resize $master 256).Save((Join-Path $here 'app.png'), [System.Drawing.Imaging.ImageFormat]::Png)
(Resize $master 1024).Save((Join-Path $here 'app-1024.png'), [System.Drawing.Imaging.ImageFormat]::Png)

$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $out
$w.Write([UInt16]0); $w.Write([UInt16]1); $w.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]; $len = $pngs[$i].Length
    $dim = if ($s -ge 256) { 0 } else { $s }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([UInt16]1); $w.Write([UInt16]32)
    $w.Write([UInt32]$len); $w.Write([UInt32]$offset)
    $offset += $len
}
foreach ($p in $pngs) { $w.Write($p) }
$w.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $here 'app.ico'), $out.ToArray())
Write-Output "Icon geschrieben: $(Join-Path $here 'app.ico')"

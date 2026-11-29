# Renders the installer's wizard images from assets/icon-256.png.
# Output: installer/art/wizard-*.png (side panel) and installer/art/small-*.png (header icon),
# each at 100% and 200% scale so Setup stays sharp on high-DPI screens.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'installer\art'
New-Item -ItemType Directory -Force $out | Out-Null
$icon = [System.Drawing.Image]::FromFile((Join-Path $root 'assets\icon-256.png'))

function New-Canvas($w, $h) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $g.TextRenderingHint = 'AntiAliasGridFit'
    return $bmp, $g
}

# Side panel shown on the Welcome and Finish pages (164x314 at 100%).
foreach ($s in 1, 2) {
    $w = 164 * $s; $h = 314 * $s
    $bmp, $g = New-Canvas $w $h
    $rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
    $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, ([System.Drawing.Color]::FromArgb(16, 18, 23)), ([System.Drawing.Color]::FromArgb(27, 30, 58)), 90
    $g.FillRectangle($bg, $rect)
    # Soft accent glow behind the logo (accent #6270FF).
    $glow = New-Object System.Drawing.Drawing2D.GraphicsPath
    $gs = 150 * $s
    $glow.AddEllipse(($w - $gs) / 2, 52 * $s, $gs, $gs)
    $pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush $glow
    $pgb.CenterColor = [System.Drawing.Color]::FromArgb(90, 98, 112, 255)
    $pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 98, 112, 255))
    $g.FillPath($pgb, $glow)
    $is = 84 * $s
    $g.DrawImage($icon, [int](($w - $is) / 2), [int](85 * $s), $is, $is)
    $fmt = New-Object System.Drawing.StringFormat
    $fmt.Alignment = 'Center'
    $title = New-Object System.Drawing.Font 'Segoe UI Semibold', (17 * $s), ([System.Drawing.GraphicsUnit]::Pixel)
    $sub = New-Object System.Drawing.Font 'Segoe UI', (10.5 * $s), ([System.Drawing.GraphicsUnit]::Pixel)
    $g.DrawString('ByteRush', $title, (New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(231, 234, 241))), (New-Object System.Drawing.RectangleF 0, (186 * $s), $w, (30 * $s)), $fmt)
    $g.DrawString('Download manager', $sub, (New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(152, 158, 174))), (New-Object System.Drawing.RectangleF 0, (212 * $s), $w, (20 * $s)), $fmt)
    $bmp.Save((Join-Path $out "wizard-$($s * 100).png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}

# Header icon on the inner pages (55x55 at 100%), transparent so it suits light and dark mode.
foreach ($s in 1, 2) {
    $n = 55 * $s
    $bmp, $g = New-Canvas $n $n
    $pad = 3 * $s
    $g.DrawImage($icon, $pad, $pad, $n - 2 * $pad, $n - 2 * $pad)
    $bmp.Save((Join-Path $out "small-$($s * 100).png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
$icon.Dispose()
Get-ChildItem $out | Select-Object Name, Length

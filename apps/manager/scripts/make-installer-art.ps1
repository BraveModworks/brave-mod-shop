# Regenerates the NSIS installer bitmaps from the brand assets in src/assets.
# Run from apps/manager: powershell -File scripts/make-installer-art.ps1
# NSIS needs 24-bit BMPs: header 150x57 (shown on a white strip), sidebar 164x314
# (welcome and finish pages).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$assets = Join-Path $root 'src/assets'
$out = Join-Path $root 'src-tauri/icons'

function Save-Bmp([System.Drawing.Bitmap]$bmp, [string]$name) {
  $flat = New-Object System.Drawing.Bitmap($bmp.Width, $bmp.Height, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $g = [System.Drawing.Graphics]::FromImage($flat)
  $g.DrawImage($bmp, 0, 0, $bmp.Width, $bmp.Height)
  $g.Dispose()
  $flat.Save((Join-Path $out $name), [System.Drawing.Imaging.ImageFormat]::Bmp)
  $flat.Dispose()
}
function New-Canvas([int]$w, [int]$h, [string]$hex) {
  $bmp = New-Object System.Drawing.Bitmap($w, $h)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = 'AntiAlias'; $g.InterpolationMode = 'HighQualityBicubic'; $g.TextRenderingHint = 'AntiAliasGridFit'
  $g.Clear([System.Drawing.ColorTranslator]::FromHtml($hex))
  return @($bmp, $g)
}

$symbol = [System.Drawing.Image]::FromFile((Join-Path $assets 'symbol-256.png'))
$wordDark = [System.Drawing.Image]::FromFile((Join-Path $assets 'wordmark-on-dark.png'))
$wordLight = [System.Drawing.Image]::FromFile((Join-Path $assets 'wordmark-on-light.png'))
try {
  # Sidebar: Graphite ground, faint symbol, wordmark, one line of copy, Brave Orange rule.
  $bmp, $g = New-Canvas 164 314 '#16191D'
  $attr = New-Object System.Drawing.Imaging.ImageAttributes
  $cm = New-Object System.Drawing.Imaging.ColorMatrix; $cm.Matrix33 = 0.08; $attr.SetColorMatrix($cm)
  $g.DrawImage($symbol, (New-Object System.Drawing.Rectangle(-40, 150, 220, 220)), 0, 0, 256, 256, 'Pixel', $attr)
  $ww = 140; $wh = [int]($wordDark.Height * $ww / $wordDark.Width)
  $g.DrawImage($wordDark, 12, 92, $ww, $wh)
  $font = New-Object System.Drawing.Font('Segoe UI', 8.25)
  $brush = New-Object System.Drawing.SolidBrush([System.Drawing.ColorTranslator]::FromHtml('#B3B8C1'))
  $fmt = New-Object System.Drawing.StringFormat; $fmt.Alignment = 'Center'
  $g.DrawString("Mod your browser.`nKeep Brave untouched.", $font, $brush, (New-Object System.Drawing.RectangleF(8, 146, 148, 40)), $fmt)
  $g.FillRectangle((New-Object System.Drawing.SolidBrush([System.Drawing.ColorTranslator]::FromHtml('#FF5A00'))), 0, 310, 164, 4)
  $g.Dispose(); Save-Bmp $bmp 'nsis-sidebar.bmp'; $bmp.Dispose()

  # Header: white strip, wordmark for light grounds, centred.
  $bmp, $g = New-Canvas 150 57 '#FFFFFF'
  $hh = 30; $hw = [int]($wordLight.Width * $hh / $wordLight.Height)
  $g.DrawImage($wordLight, [int]((150 - $hw) / 2), [int]((57 - $hh) / 2), $hw, $hh)
  $g.Dispose(); Save-Bmp $bmp 'nsis-header.bmp'; $bmp.Dispose()
} finally {
  $symbol.Dispose(); $wordDark.Dispose(); $wordLight.Dispose()
}

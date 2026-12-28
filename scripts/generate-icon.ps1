<#
.SYNOPSIS
  Gera os PNG e ICO do aplicativo a partir de assets/icon.svg.
.DESCRIPTION
  Cada tamanho é desenhado direto do vetor, sem reduzir uma imagem maior. Entende só o que o
  ícone usa: rect com fill, stroke e stroke-width.
.EXAMPLE
  pwsh scripts/generate-icon.ps1
#>
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore, WindowsBase
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$shapes = ([xml](Get-Content (Join-Path $root 'assets\icon.svg') -Raw)).svg.ChildNodes |
    Where-Object NodeType -eq 'Element'

function Get-Brush($color) {
    if (-not $color -or $color -eq 'none') { return $null }
    [Windows.Media.SolidColorBrush]::new([Windows.Media.ColorConverter]::ConvertFromString($color))
}

function New-Frame([int]$size) {
    $visual = [Windows.Media.DrawingVisual]::new()
    $dc = $visual.RenderOpen()
    $dc.PushTransform([Windows.Media.ScaleTransform]::new($size / 256, $size / 256))
    foreach ($shape in $shapes) {
        $pen = $null
        if ($stroke = Get-Brush $shape.GetAttribute('stroke')) {
            $pen = [Windows.Media.Pen]::new($stroke, [double]$shape.GetAttribute('stroke-width'))
        }
        $fill = Get-Brush $shape.GetAttribute('fill')
        $x, $y, $w, $h, $r = 'x', 'y', 'width', 'height', 'rx' | ForEach-Object { [double]$shape.GetAttribute($_) }
        $dc.DrawRoundedRectangle($fill, $pen, [Windows.Rect]::new($x, $y, $w, $h), $r, $r)
    }
    $dc.Close()
    $bitmap = [Windows.Media.Imaging.RenderTargetBitmap]::new($size, $size, 96, 96, [Windows.Media.PixelFormats]::Pbgra32)
    $bitmap.Render($visual)
    $bitmap
}

function Get-Png($bitmap) {
    $encoder = [Windows.Media.Imaging.PngBitmapEncoder]::new()
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
    $stream = [IO.MemoryStream]::new()
    $encoder.Save($stream)
    , $stream.ToArray()
}

# Dentro do ICO só o tamanho 256 pode ser PNG para todos os programas lerem.
function Get-Dib($bitmap) {
    $size = $bitmap.PixelWidth
    $bgra = [Windows.Media.Imaging.FormatConvertedBitmap]::new($bitmap, [Windows.Media.PixelFormats]::Bgra32, $null, 0)
    $pixels = [byte[]]::new($size * $size * 4)
    $bgra.CopyPixels($pixels, $size * 4, 0)
    $stream = [IO.MemoryStream]::new()
    $writer = [IO.BinaryWriter]::new($stream)
    $writer.Write([int]40); $writer.Write([int]$size); $writer.Write([int]($size * 2))
    $writer.Write([int16]1); $writer.Write([int16]32)
    1..6 | ForEach-Object { $writer.Write([int]0) }
    for ($row = $size - 1; $row -ge 0; $row--) { $writer.Write($pixels, $row * $size * 4, $size * 4) }
    $writer.Write([byte[]]::new([Math]::Ceiling($size / 32) * 4 * $size)) # máscara: usa o canal alfa
    , $stream.ToArray()
}

$png = Get-Png (New-Frame 256)
[IO.File]::WriteAllBytes((Join-Path $root 'assets\icon.png'), $png)

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$images = foreach ($size in $sizes) {
    , ($size -eq 256 ? $png : (Get-Dib (New-Frame $size)))
}
$stream = [IO.MemoryStream]::new()
$writer = [IO.BinaryWriter]::new($stream)
$writer.Write([int16]0); $writer.Write([int16]1); $writer.Write([int16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256) # 0 significa 256
    $writer.Write($side); $writer.Write($side); $writer.Write([int16]0)
    $writer.Write([int16]1); $writer.Write([int16]32)
    $writer.Write([int]$images[$i].Length); $writer.Write([int]$offset)
    $offset += $images[$i].Length
}
$images | ForEach-Object { $writer.Write([byte[]]$_) }
[IO.File]::WriteAllBytes((Join-Path $root 'assets\app.ico'), $stream.ToArray())
"Ícones gerados: $($sizes -join ', ') px"

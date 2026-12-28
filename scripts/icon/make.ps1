# pwsh -File scripts/icon/make.ps1 <chrome.exe>
# 两张 SVG → crates/jupen/assets 里的 jupen.ico 和 jupen.png（Linux 用），还有这里的 mac.png。128 像素以内存成位图：启动时 Windows 直接用，不必为解 PNG 再加载别的库。
param([Parameter(Mandatory)][string]$Chrome)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$tmp = Join-Path ([IO.Path]::GetTempPath()) "jupen-icon-$PID"
[void](New-Item -ItemType Directory $tmp)
function Read-Svg($name, $size = 512, $view = '0 0 512 512', $png = "$tmp/$name.png") {
    $page = "$tmp/$name.html"
    Set-Content $page ('<!doctype html><style>*{margin:0}svg{display:block}</style>' + (Get-Content -Raw "$PSScriptRoot/$name.svg").Replace('width="512" height="512" viewBox="0 0 512 512"', "width=""$size"" height=""$size"" viewBox=""$view"""))
    $flags = '--headless=new', '--disable-gpu', "--user-data-dir=$tmp/profile", '--default-background-color=00000000', "--window-size=$size,$size", "--screenshot=$png", ([Uri]$page).AbsoluteUri
    Start-Process $Chrome -ArgumentList ($flags | ForEach-Object { "`"$_`"" }) -Wait -WindowStyle Hidden
    if ($size -eq 512) { [Drawing.Image]::FromFile($png) }
}
$here = (Resolve-Path $PSScriptRoot).Path
# 苹果的图标四周要留白：1024 里只画中间的 824。
Read-Svg 'jupen' 1024 '-32.3 -32.3 576.6 576.6' "$here/mac.png"
$full = Read-Svg 'jupen'
$small = Read-Svg 'jupen-small'
$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$parts = foreach ($n in $sizes) {
    $b = [Drawing.Bitmap]::new($n, $n, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($b)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'; $g.CompositingQuality = 'HighQuality'
    $g.DrawImage($(if ($n -lt 32) { $small } else { $full }), [Drawing.Rectangle]::new(0, 0, $n, $n)); $g.Dispose()
    $m = [IO.MemoryStream]::new()
    if ($n -gt 128) { $b.Save($m, [Drawing.Imaging.ImageFormat]::Png) } else {
        $w = [IO.BinaryWriter]::new($m)
        $mask = [int]([Math]::Ceiling($n / 32) * 4 * $n)
        $w.Write([uint32]40); $w.Write([int]$n); $w.Write([int]($n * 2)); $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]0); $w.Write([uint32]($n * $n * 4 + $mask)); 1..4 | ForEach-Object { $w.Write([uint32]0) }
        for ($y = $n - 1; $y -ge 0; $y--) { for ($x = 0; $x -lt $n; $x++) { $w.Write([int]$b.GetPixel($x, $y).ToArgb()) } }
        $w.Write([byte[]]::new($mask))
    }
    $b.Dispose()
    , $m.ToArray()
}
$o = [IO.MemoryStream]::new(); $w = [IO.BinaryWriter]::new($o)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$at = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $w.Write([byte]($sizes[$i] % 256)); $w.Write([byte]($sizes[$i] % 256)); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$parts[$i].Length); $w.Write([uint32]$at); $at += $parts[$i].Length
}
foreach ($p in $parts) { $w.Write([byte[]]$p) }
$full.Dispose(); $small.Dispose()
[IO.File]::WriteAllBytes("$here/../../crates/jupen/assets/jupen.ico", $o.ToArray())
[IO.File]::WriteAllBytes("$here/../../crates/jupen/assets/jupen.png", $parts[-1])
Remove-Item -Recurse -Force $tmp -ErrorAction Ignore
"$($o.Length) 字节"

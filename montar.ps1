# Compila o hub e põe o ícone no exe. Uso: pwsh montar.ps1
# -Ferramentas: pasta com um Rust separado (rustup, cargo e target dentro dela). Sem isso, usa o Rust instalado.
param([string]$Ferramentas)
$ErrorActionPreference = 'Stop'
if ($Ferramentas) {
    $env:RUSTUP_HOME = "$Ferramentas\rustup"; $env:CARGO_HOME = "$Ferramentas\cargo"; $env:CARGO_TARGET_DIR = "$Ferramentas\target"
    $env:PATH = "$Ferramentas\cargo\bin;$env:PATH"
}
cargo build --release --manifest-path "$PSScriptRoot\Cargo.toml" --color never
if ($LASTEXITCODE) { throw 'não compilou' }
$alvo = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PSScriptRoot\target" }
$exe = "$alvo\release\hub-recomps.exe"

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Hub -Name Rec -MemberDefinition @'
[DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr BeginUpdateResourceW(string f, bool apaga);
[DllImport("kernel32", SetLastError=true)] public static extern bool UpdateResourceW(IntPtr h, IntPtr tipo, IntPtr nome, ushort lingua, byte[] d, int n);
[DllImport("kernel32", SetLastError=true)] public static extern bool EndUpdateResourceW(IntPtr h, bool descarta);
'@
function New-Roda([int]$t) {
    $b = [Drawing.Bitmap]::new($t, $t); $g = [Drawing.Graphics]::FromImage($b); $g.SmoothingMode = 'AntiAlias'
    $cheio = [Drawing.RectangleF]::new(0.02 * $t, 0.02 * $t, 0.96 * $t, 0.96 * $t)
    $g.FillEllipse([Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(22, 17, 32)), $cheio)
    $cor = [Drawing.Drawing2D.LinearGradientBrush]::new($cheio, [Drawing.Color]::FromArgb(255, 74, 150), [Drawing.Color]::FromArgb(255, 160, 84), 45.0)
    $apagada = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(92, 78, 116))
    $e = 0.2 * $t; $m = 0.17 * $t; $r = [Drawing.RectangleF]::new($m, $m, $t - 2 * $m, $t - 2 * $m)
    0..4 | ForEach-Object { $g.DrawArc([Drawing.Pen]::new($(if ($_ -eq 0) { $cor } else { $apagada }), $e), $r, -126 + 72 * $_ + 5, 62) }
    $s = [IO.MemoryStream]::new(); $b.Save($s, [Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $b.Dispose()
    , $s.ToArray()
}
$h = [Hub.Rec]::BeginUpdateResourceW($exe, $false)
if ($h -eq [IntPtr]::Zero) { throw 'não abri o exe para pôr o ícone' }
$grupo = [IO.MemoryStream]::new(); $w = [IO.BinaryWriter]::new($grupo); $lados = 16, 24, 32, 48, 256
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$lados.Count); $id = 1
foreach ($t in $lados) {
    $png = New-Roda $t
    if (-not [Hub.Rec]::UpdateResourceW($h, 3, $id, 0, $png, $png.Length)) { throw 'ícone recusado' }
    $w.Write([byte]($t % 256)); $w.Write([byte]($t % 256)); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$png.Length); $w.Write([uint16]$id); $id++
}
$d = $grupo.ToArray()
if (-not [Hub.Rec]::UpdateResourceW($h, 14, 1, 0, $d, $d.Length)) { throw 'grupo de ícones recusado' }
if (-not [Hub.Rec]::EndUpdateResourceW($h, $false)) { throw 'ícone não gravado' }
"pronto: $exe ($([int]((Get-Item $exe).Length / 1KB)) KB)"

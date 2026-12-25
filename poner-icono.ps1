# Pone assets\icono.ico dentro de un .exe ya compilado.
param([Parameter(Mandatory)][string]$Exe, [string]$Ico = "$PSScriptRoot\assets\icono.ico")
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Res -Name Api -MemberDefinition @"
[DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr BeginUpdateResourceW(string f, bool del);
[DllImport("kernel32.dll", SetLastError=true)] public static extern bool UpdateResourceW(IntPtr h, IntPtr type, IntPtr name, ushort lang, byte[] data, uint size);
[DllImport("kernel32.dll", SetLastError=true)] public static extern bool EndUpdateResourceW(IntPtr h, bool discard);
"@
$b = [IO.File]::ReadAllBytes($Ico); $n = [BitConverter]::ToUInt16($b, 4)
$h = [Res.Api]::BeginUpdateResourceW($Exe, $false)
if ($h -eq [IntPtr]::Zero) { throw 'No se pudo abrir el .exe' }
$grp = [IO.MemoryStream]::new(); $grp.Write($b, 0, 6)
for ($i = 0; $i -lt $n; $i++) {
  $e = 6 + 16 * $i; $size = [BitConverter]::ToInt32($b, $e + 8); $off = [BitConverter]::ToInt32($b, $e + 12)
  $d = [byte[]]::new($size); [Array]::Copy($b, $off, $d, 0, $size)
  if (-not [Res.Api]::UpdateResourceW($h, [IntPtr]3, [IntPtr]($i + 1), 0, $d, $size)) { throw "Icono $i" }
  $grp.Write($b, $e, 12); $grp.Write([BitConverter]::GetBytes([uint16]($i + 1)), 0, 2)
}
$g = $grp.ToArray()
if (-not [Res.Api]::UpdateResourceW($h, [IntPtr]14, [IntPtr]1, 0, $g, $g.Length)) { throw 'Grupo de iconos' }
if (-not [Res.Api]::EndUpdateResourceW($h, $false)) { throw 'No se pudo escribir el .exe' }

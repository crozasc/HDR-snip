# Compila y deja en target\publicar el instalador y el zip portátil.
# Necesita Inno Setup 6.6 o posterior: winget install JRSoftware.InnoSetup
param([string]$Iscc)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
if (-not $Iscc) {
  $Iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
  if (-not $Iscc) { throw 'Falta Inno Setup: winget install JRSoftware.InnoSetup' }
}
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
& .\compilar.ps1

$out = Join-Path $PSScriptRoot 'target\publicar'
$dir = Join-Path $out 'HDR-Snip'
# Si se abrió el programa desde aquí, sus ajustes y su registro no deben acabar en el zip.
if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\hdr-snip.exe $dir
Copy-Item README.md (Join-Path $dir 'LEEME.md')
Copy-Item LICENSE (Join-Path $dir 'LICENSE.txt')
Compress-Archive $dir (Join-Path $out 'HDR-Snip.zip') -Force

& $Iscc /Qp "/DAppVersion=$version" instalador.iss
if ($LASTEXITCODE -ne 0) { throw 'Falló el instalador' }
Get-ChildItem $out -File | Select-Object Name, Length

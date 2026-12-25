# Compila HDR Snip y deja el programa con su icono en target\release\hdr-snip.exe
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
# Evita que las rutas de este equipo queden dentro del .exe
# (separadas por 0x1F: con RUSTFLAGS fallaría si alguna ruta lleva espacios).
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$PSScriptRoot=hdr-snip" -join [char]0x1F
cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw 'Falló la compilación' }
$exe = Join-Path $PSScriptRoot 'target\release\hdr-snip.exe'
& (Join-Path $PSScriptRoot 'poner-icono.ps1') -Exe $exe
"Listo: $exe"

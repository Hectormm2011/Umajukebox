# Compila Umajukebox y deja Umajukebox.exe en esta carpeta, listo para abrir.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path $cargo)) { throw 'Falta Rust: https://rustup.rs' }
# Que en el programa no quede escrito el nombre de tu carpeta de usuario.
$env:CARGO_ENCODED_RUSTFLAGS = @('-Clink-self-contained=yes', "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$PSScriptRoot=umajukebox") -join [char]0x1f
& $cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'No se ha podido compilar' }
$salida = 'target\x86_64-pc-windows-gnullvm\release'
# WebView2 (la ventana de YouTube Music) necesita esta pieza de Microsoft al lado del programa.
$dll = Get-ChildItem "$salida\build" -Recurse -Filter WebView2Loader.dll | Where-Object { $_.Directory.Name -eq 'x64' } | Select-Object -First 1
if (-not $dll) { throw 'No encuentro WebView2Loader.dll' }
Copy-Item $dll.FullName . -Force
Copy-Item "$salida\umajukebox.exe" .\Umajukebox.exe -Force
Write-Host 'Listo: Umajukebox.exe'

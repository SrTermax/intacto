# Gera dist\Intacto.exe, pronto para um Windows recem-formatado.
# Uso: powershell -ExecutionPolicy Bypass -File tools\entrega.ps1 [-Pendrive H]
param([string]$Pendrive)
$ErrorActionPreference = 'Stop'
$raiz = Split-Path $PSScriptRoot
$antes = $env:RUSTFLAGS
$t = Get-Date
& (Join-Path $PSScriptRoot 'wimlib.ps1')
Push-Location $raiz
try {
    # crt-static embute o runtime do C++: sem isso o app pede VCRUNTIME140.dll e nao abre no Windows limpo.
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --release -p intacto-app
    if ($LASTEXITCODE) { throw 'a compilacao falhou' }
} finally { $env:RUSTFLAGS = $antes; Pop-Location }

$exe = Join-Path $raiz 'target\release\Intacto.exe'
$texto = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if ($texto -match '(?i)vcruntime\d+\.dll|msvcp\d+\.dll') { throw "o exe ainda depende de $($Matches[0])" }
$dist = New-Item -ItemType Directory -Force (Join-Path $raiz 'dist')
Copy-Item $exe $dist -Force
Copy-Item (Join-Path $raiz 'ferramentas') $dist -Recurse -Force   # wimlib: monta o boot e instala o Windows
# Licenca do Intacto e os textos das licencas de tudo que vai compilado no exe (exigidos ao distribuir).
Copy-Item (Join-Path $raiz 'LICENSE') (Join-Path $dist 'LICENSE.txt') -Force
Push-Location $raiz
try {
    cargo about generate -c tools/licencas/about.toml -m app/Cargo.toml tools/licencas/about.hbs -o (Join-Path $dist 'THIRD-PARTY-LICENSES.html')
    if ($LASTEXITCODE) { throw 'cargo about falhou (instale com: cargo install cargo-about --features cli)' }
} finally { Pop-Location }
'{0:N0}s, {1:N1} MB: {2}\Intacto.exe' -f ((Get-Date) - $t).TotalSeconds, ((Get-Item $exe).Length / 1MB), $dist

if ($Pendrive) {
    $letra = $Pendrive.Trim(':', '\')
    $v = Get-Volume -DriveLetter $letra
    if ($v.DriveType -ne 'Removable') { throw "$letra`: nao e um pendrive" }
    # So cria ou atualiza a pasta Intacto. Nao formata nem toca nas ISOs.
    $dest = New-Item -ItemType Directory -Force "$letra`:\Intacto"
    Copy-Item $exe $dest -Force
    Copy-Item (Join-Path $raiz 'ferramentas') $dest -Recurse -Force
    $a = (Get-FileHash $exe).Hash; $b = (Get-FileHash "$dest\Intacto.exe").Hash
    if ($a -ne $b) { throw 'a copia no pendrive nao confere' }
    "copiado e conferido em $dest"
}

# Baixa o wimlib oficial para ferramentas\wimlib (monta o boot e instala o Windows).
# Fica fora do git: e GPLv3 e o Intacto so chama o programa, sem misturar codigo.
# Uso: powershell -ExecutionPolicy Bypass -File tools\wimlib.ps1
$ErrorActionPreference = 'Stop'
$versao = '1.14.5'
$sha256 = '2F446D6FA3866582175F1A22A7BE198EEEE0AEC7ABA5B4E04AD25C99EAE2D265'
$raiz = Split-Path $PSScriptRoot
$dest = Join-Path $raiz 'ferramentas\wimlib'
$arquivos = 'wimlib-imagex.exe', 'libwim-15.dll', 'COPYING.txt', 'COPYING.GPLv3.txt', 'COPYING.LGPL.txt', 'COPYING.libdivsufsort-lite.txt'

if (-not ($arquivos | Where-Object { -not (Test-Path (Join-Path $dest $_)) })) { "wimlib ja esta em $dest"; return }

$tmp = Join-Path ([IO.Path]::GetTempPath()) "intacto-wimlib-$([guid]::NewGuid())"
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    $zip = Join-Path $tmp 'wimlib.zip'
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest "https://wimlib.net/downloads/wimlib-$versao-windows-x86_64-bin.zip" -OutFile $zip -UseBasicParsing
    $h = (Get-FileHash $zip -Algorithm SHA256).Hash
    if ($h -ne $sha256) { throw "o wimlib baixado nao confere (sha256 $h)" }
    Expand-Archive $zip (Join-Path $tmp 'x')
    New-Item -ItemType Directory -Force $dest | Out-Null
    foreach ($f in $arquivos) {
        $achado = Get-ChildItem (Join-Path $tmp 'x') -Recurse -File -Filter $f | Select-Object -First 1
        if (-not $achado) { throw "falta $f no pacote do wimlib" }
        Copy-Item $achado.FullName $dest -Force
    }
    "wimlib $versao conferido em $dest"
} finally { Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue }

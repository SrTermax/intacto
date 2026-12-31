# Monta os arquivos de boot e uma ISO que liga em UEFI (maquina virtual ou Ventoy). So grava em boot\.
# Uso: powershell -ExecutionPolicy Bypass -File tools\boot.ps1 -Iso H:\Windows.iso
param([Parameter(Mandatory)][string]$Iso, [string]$App)
$ErrorActionPreference = 'Stop'
$raiz = Split-Path $PSScriptRoot
if (-not $App) { $App = Join-Path $raiz 'dist\Intacto.exe' }
$nome = Get-Date -Format 'yyyyMMdd-HHmmss'
$pasta = Join-Path $raiz "boot\$nome"
$saida = Join-Path $raiz "boot\Intacto-$nome.iso"
[void](New-Item -ItemType Directory -Force (Join-Path $raiz 'boot'))
Push-Location $raiz
try { cargo run -q -p intacto --example boot -- $Iso $App $pasta; if ($LASTEXITCODE) { throw 'nao montou o boot' } } finally { Pop-Location }

Add-Type -TypeDefinition @'
using System; using System.IO; using System.Runtime.InteropServices; using System.Runtime.InteropServices.ComTypes;
public static class Gravador {
  [DllImport("shlwapi.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
  public static extern void SHCreateStreamOnFileEx(string f, uint m, uint a, bool c, IStream t, out IStream s);
  public static IStream Abrir(string f) { IStream s; SHCreateStreamOnFileEx(f, 0x20, 0, false, null, out s); return s; }
  public static long Salvar(object o, string f) {
    var s = (IStream)o; var b = new byte[1 << 20]; long t = 0; var p = Marshal.AllocHGlobal(4);
    try { using (var w = File.Create(f)) for (;;) { s.Read(b, b.Length, p); int n = Marshal.ReadInt32(p); if (n <= 0) break; w.Write(b, 0, n); t += n; } }
    finally { Marshal.FreeHGlobal(p); }
    return t;
  }
}
'@
$fs = New-Object -ComObject IMAPI2FS.MsftFileSystemImage
$fs.FileSystemsToCreate = 4            # UDF
$fs.UDFRevision = 0x102
$fs.FreeMediaBlocks = 2000000
$fs.VolumeName = 'INTACTO'
$boot = New-Object -ComObject IMAPI2FS.BootOptions
$boot.AssignBootImage([Gravador]::Abrir((Join-Path $pasta 'efi\microsoft\boot\efisys_noprompt.bin')))
$boot.PlatformId = 0xEF                # UEFI
$boot.Emulation = 0
$fs.BootImageOptions = $boot
$fs.Root.AddTree($pasta, $false)
$n = [Gravador]::Salvar($fs.CreateResultImage().ImageStream, $saida)
'{0:N0} MB: {1}' -f ($n / 1MB), $saida

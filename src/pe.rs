//! O PC visto do boot do pendrive (WinPE): discos com Windows desligado, imagem e boot.
//! Tudo que grava aqui recusa rodar fora do WinPE.
use crate::boot::{hidden, output, wimlib};
use crate::iso::{Edition, Install, Iso};
use crate::swap::{self, Journal, Machine, Phase};
use crate::win::{self, wide};
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use winreg::{enums::*, RegKey};

pub fn active() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SYSTEM\\CurrentControlSet\\Control\\MiniNT").is_ok()
}

fn only_pe() -> Result<()> {
    if !active() {
        bail!("isto só funciona ligando o PC pelo pendrive");
    }
    Ok(())
}

/// Antes de abrir a tela: fontes que colocamos na imagem e permissao para mover pastas do sistema.
pub fn prepare() {
    if !active() {
        return;
    }
    let dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("X:\\Windows".into())).join("Fonts");
    if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts", KEY_ALL_ACCESS) {
        for (name, f) in [("Segoe UI", "segoeui.ttf"), ("Segoe UI Bold", "segoeuib.ttf"), ("Segoe UI Semibold", "seguisb.ttf"), ("Bahnschrift", "bahnschrift.ttf"), ("Consolas", "consola.ttf")] {
            if dir.join(f).is_file() {
                let _ = k.set_value(format!("{name} (TrueType)"), &f);
                unsafe { windows_sys::Win32::Graphics::Gdi::AddFontResourceW(wide(&dir.join(f).to_string_lossy()).as_ptr()) };
            }
        }
    }
    privileges();
}

/// SeBackup/SeRestore: mover e apagar pastas que sao do TrustedInstaller.
fn privileges() {
    use windows_sys::Win32::Security::*;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut t = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t) == 0 {
            return;
        }
        for n in ["SeBackupPrivilege", "SeRestorePrivilege", "SeTakeOwnershipPrivilege"] {
            let mut p: TOKEN_PRIVILEGES = std::mem::zeroed();
            p.PrivilegeCount = 1;
            p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            if LookupPrivilegeValueW(null(), wide(n).as_ptr(), &mut p.Privileges[0].Luid) != 0 {
                AdjustTokenPrivileges(t, 0, &p, 0, null_mut(), null_mut());
            }
        }
        CloseHandle(t);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub root: PathBuf,
    pub label: String,
    pub total: u64,
    pub free: u64,
    /// "Windows 10"
    pub windows: String,
    pub users: Vec<String>,
    /// Motivo de nao dar para trocar.
    pub blocked: Option<String>,
    /// Troca anterior neste disco: (o Windows que entrou, fase).
    pub journal: Option<(String, Phase)>,
}

fn build_of(windows: &Path) -> Option<u32> {
    let p = wide(&windows.join("System32\\ntoskrnl.exe").to_string_lossy());
    unsafe {
        let n = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
        if n == 0 {
            return None;
        }
        let mut b = vec![0u32; n as usize / 4 + 1];
        let (mut v, mut len) = (null_mut(), 0);
        let ok = GetFileVersionInfoW(p.as_ptr(), 0, n, b.as_mut_ptr() as _) != 0 && VerQueryValueW(b.as_ptr() as _, wide("\\").as_ptr(), &mut v, &mut len) != 0;
        (ok && !v.is_null()).then(|| (*(v as *const VS_FIXEDFILEINFO)).dwFileVersionLS >> 16)
    }
}

fn users(root: &Path) -> Vec<String> {
    let skip = ["public", "default", "all users", "default user", "defaultapppool"];
    let mut v: Vec<String> = fs::read_dir(root.join("Users")).into_iter().flatten().flatten().filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !skip.contains(&n.to_lowercase().as_str())).collect();
    v.sort();
    v
}

/// Discos com um Windows desligado, e os trancados com BitLocker (que nao da para ler).
pub fn targets() -> Vec<Target> {
    let mut out = vec![];
    let here = std::env::var("SystemDrive").unwrap_or_default().to_uppercase();
    for d in win::drives() {
        let root = PathBuf::from(&d.root);
        if d.root.to_uppercase().starts_with(&here) || !(swap::has_windows(&root) || root.join(swap::WORK).exists()) {
            continue;
        }
        let journal = swap::read_journal(&root).ok().flatten().map(|j: Journal| (j.windows, j.phase));
        let blocked = if d.usb || d.removable {
            Some("Windows em disco externo não pode ser trocado por aqui".to_string())
        } else if protected(&d.root) {
            Some("BitLocker ligado: suspenda a proteção no Windows antes".into())
        } else {
            esp(&root).err().map(|e| format!("{e:#}"))
        };
        let windows = match build_of(&root.join("Windows")) { Some(b) if b >= 22000 => "Windows 11", Some(b) if b >= 10240 => "Windows 10", _ => "Windows" };
        out.push(Target { users: users(&root), root, label: d.label, total: d.total, free: d.free, windows: windows.into(), blocked, journal });
    }
    for l in locked() {
        out.push(Target { root: l.into(), label: String::new(), total: 0, free: 0, windows: "Disco trancado".into(), users: vec![], blocked: Some("BitLocker ligado: suspenda a proteção no Windows antes".into()), journal: None });
    }
    out
}

/// Protecao do BitLocker ligada mesmo com o disco aberto: o Windows novo nao teria a chave.
fn protected(root: &str) -> bool {
    hidden("manage-bde.exe").args(["-status", "-protectionaserrorlevel", root.trim_end_matches('\\')]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.code() == Some(0))
}

fn locked() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z').filter(|l| mask >> (l - b'A') & 1 == 1).map(char::from).filter(|l| {
        let mut b = [0u8; 512];
        fs::File::open(format!("\\\\.\\{l}:")).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b[3..11] == b"-FVE-FS-"
    }).map(|l| format!("{l}:\\")).collect()
}

struct Part {
    disk: u32,
    gpt: bool,
    esp: bool,
}

fn part(device: &str) -> Option<Part> {
    // C12A7328-F81F-11D2-BA4B-00A0C93EC93B, como fica na memoria.
    const ESP: [u8; 16] = [0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b];
    unsafe {
        let h = CreateFileW(wide(device).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let (mut n, mut num, mut info) = (0u32, [0u32; 3], [0u64; 18]);
        let a = DeviceIoControl(h, 0x2D1080, null(), 0, num.as_mut_ptr() as _, 12, &mut n, null_mut());
        let b = DeviceIoControl(h, 0x70048, null(), 0, info.as_mut_ptr() as _, 144, &mut n, null_mut());
        CloseHandle(h);
        let raw = std::slice::from_raw_parts(info.as_ptr() as *const u8, 144);
        (a != 0 && b != 0).then(|| Part { disk: num[1], gpt: raw[0] == 1, esp: raw[0] == 1 && raw[32..48] == ESP })
    }
}

/// Volumes `\\?\Volume{...}\`, inclusive os sem letra.
fn volumes() -> Vec<String> {
    let mut out = vec![];
    unsafe {
        let mut b = [0u16; 128];
        let h = FindFirstVolumeW(b.as_mut_ptr(), 128);
        if h == INVALID_HANDLE_VALUE {
            return out;
        }
        loop {
            out.push(String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]));
            if FindNextVolumeW(h, b.as_mut_ptr(), 128) == 0 {
                break;
            }
        }
        FindVolumeClose(h);
    }
    out
}

fn uefi() -> bool {
    use windows_sys::Win32::System::SystemInformation::{FirmwareTypeUefi, GetFirmwareType};
    let mut t = 0;
    unsafe { GetFirmwareType(&mut t) != 0 && t == FirmwareTypeUefi }
}

/// Particao de boot (EFI) que serve a este Windows: a do mesmo disco, ou a unica do PC.
fn esp(volume: &Path) -> Result<String> {
    if !uefi() {
        bail!("o PC ligou o pendrive no modo antigo (Legacy). Escolha a opção UEFI no menu de boot");
    }
    let letter = volume.to_string_lossy();
    let me = part(&format!("\\\\.\\{}", letter.trim_end_matches('\\'))).context("não consegui ler este disco")?;
    if !me.gpt {
        bail!("disco no formato antigo (MBR): ainda não dá para trocar neste");
    }
    let all: Vec<(String, u32)> = volumes().into_iter().filter_map(|v| part(v.trim_end_matches('\\')).filter(|p| p.esp).map(|p| (v, p.disk))).collect();
    if let Some(x) = all.iter().find(|x| x.1 == me.disk) {
        return Ok(x.0.clone());
    }
    match &all[..] {
        [x] => Ok(x.0.clone()),
        [] => bail!("não achei a partição de boot (EFI) deste PC"),
        _ => bail!("há mais de uma partição de boot e nenhuma no disco deste Windows"),
    }
}

/// O boot em uso neste PC, lido direto da particao EFI (precisa de administrador).
pub fn running_boot_manager() -> Option<Vec<u8>> {
    let sys = std::env::var("SystemDrive").ok()? + "\\";
    let b = fs::read(format!("{}EFI\\Microsoft\\Boot\\bootmgfw.efi", esp(Path::new(&sys)).ok()?)).ok()?;
    b.starts_with(b"MZ").then_some(b)
}

/// Letra temporaria para a particao de boot; some ao sair.
struct Letter(String);
impl Letter {
    fn new(volume: &str) -> Result<Self> {
        let mask = unsafe { GetLogicalDrives() };
        let l = (b'S'..=b'W').chain(b'D'..=b'R').find(|l| mask >> (l - b'A') & 1 == 0).context("sem letra de unidade livre")? as char;
        let root = format!("{l}:\\");
        if unsafe { SetVolumeMountPointW(wide(&root).as_ptr(), wide(volume).as_ptr()) } == 0 {
            return Err(std::io::Error::last_os_error()).context("abrir a partição de boot");
        }
        Ok(Letter(root))
    }
}
impl Drop for Letter {
    fn drop(&mut self) {
        unsafe { DeleteVolumeMountPointW(wide(&self.0).as_ptr()) };
    }
}

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub install: Install,
    /// A ISO traz configuracao propria (usuario, ajustes).
    pub custom: bool,
}

/// ISOs do Windows na raiz e no primeiro nivel de pastas de cada disco. As que nao servem vem com o motivo.
pub fn isos() -> Vec<(PathBuf, Result<Source>)> {
    let mut found = vec![];
    for d in win::drives() {
        let root = PathBuf::from(&d.root);
        let mut dirs = vec![root.clone()];
        dirs.extend(fs::read_dir(&root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !["windows", "program files", "$recycle.bin"].contains(&e.file_name().to_string_lossy().to_lowercase().as_str())).map(|e| e.path()));
        for x in dirs {
            found.extend(fs::read_dir(x).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"))));
        }
    }
    found.into_iter().map(|p| { let r = source(&p); (p, r) }).collect()
}

pub fn source(p: &Path) -> Result<Source> {
    let mut i = Iso::open(p)?;
    let mut install = i.windows()?;
    install.editions.retain(|e| e.x64 && e.build >= 10240);
    if install.editions.is_empty() {
        bail!("precisa ser Windows 10 ou 11 de 64 bits");
    }
    Ok(Source { path: p.into(), install, custom: i.find("autounattend.xml")?.is_some() })
}

/// O PC de verdade.
pub struct Pc<'a> {
    pub source: Option<(&'a Source, &'a Edition)>,
    pub cancel: &'a AtomicBool,
    /// (fase, parte de 0 a 1)
    pub progress: &'a dyn Fn(Phase, f32),
}

fn staged(volume: &Path) -> PathBuf {
    volume.join(swap::WORK).join("instalar.img")
}

impl<'a> Pc<'a> {
    pub fn new(source: Option<(&'a Source, &'a Edition)>, cancel: &'a AtomicBool, progress: &'a dyn Fn(Phase, f32)) -> Result<Self> {
        only_pe()?;
        Ok(Pc { source, cancel, progress })
    }

    fn alive(&self) -> Result<()> {
        if self.cancel.load(Relaxed) { bail!("cancelado") }
        Ok(())
    }

    /// Copia a imagem para o disco antes de mexer em qualquer coisa: ISO ruim ou pendrive solto aparece aqui.
    pub fn stage(&mut self, volume: &Path) -> Result<()> {
        let (s, _) = self.source.context("sem ISO")?;
        fs::create_dir_all(volume.join(swap::WORK))?;
        let mut iso = Iso::open(&s.path)?;
        let e = iso.find(&s.install.image)?.context("a ISO mudou")?;
        let (mut done, total) = (0u64, e.size.max(1));
        let (cancel, progress) = (self.cancel, self.progress);
        let r = iso.extract(&e, &staged(volume), &mut |n| {
            done += n;
            progress(Phase::Moving, done as f32 / total as f32);
            if cancel.load(Relaxed) { bail!("cancelado") }
            Ok(())
        });
        if r.is_err() {
            let _ = fs::remove_file(staged(volume));
            let _ = fs::remove_dir(volume.join(swap::WORK)); // so se ficou vazia
        }
        r
    }

    /// O que o instalador faria com a configuracao propria da ISO.
    fn customize(&self, volume: &Path) -> Result<()> {
        let (s, _) = self.source.context("sem ISO")?;
        let mut iso = Iso::open(&s.path)?;
        if let Some(b) = iso.read("autounattend.xml")? {
            fs::create_dir_all(volume.join("Windows\\Panther"))?;
            fs::write(volume.join("Windows\\Panther\\unattend.xml"), b)?;
        }
        for (from, to) in [("sources\\$OEM$\\$$", "Windows"), ("sources\\$OEM$\\$1", "")] {
            if let Some(e) = iso.find(from)? {
                iso.extract(&e, &volume.join(to), &mut |_| Ok(()))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avanco_so_sobe() {
        let l = ["Creating files: 1 of 2 (50%", "Creating files: 2 of 2 (100%", "Extracting file data: 0 MiB of 9 MiB (0%", "Extracting file data: 9 MiB of 9 MiB (100%", "Applying metadata to files: 0 of 9 (0%", "Applying metadata to files: 9 of 9 (100%"];
        let v: Vec<f32> = l.iter().map(|x| overall(x).unwrap()).collect();
        assert!(v.windows(2).all(|w| w[0] <= w[1]) && v[5] == 1.0, "{v:?}");
        assert_eq!(overall("Applying image 1"), None);
    }

    /// So leitura, no PC de verdade: acha a particao EFI do disco do Windows e recusa agir fora do WinPE.
    #[test]
    fn acha_a_particao_de_boot() {
        assert!(!active() && Pc::new(None, &AtomicBool::new(false), &|_, _| {}).is_err());
        if uefi() {
            let e = esp(Path::new(&(std::env::var("SystemDrive").unwrap() + "\\"))).unwrap();
            assert!(e.starts_with("\\\\?\\Volume{"), "{e}");
            println!("{e}");
        }
    }
}

/// Uma linha do wimlib ("Extracting file data: 3 MiB of 9 MiB (33%) done") vira o avanco geral.
/// Ele conta de 0 a 100 em cada fase; aqui cada fase ocupa so a sua parte.
fn overall(line: &str) -> Option<f32> {
    let p: f32 = line[..line.rfind('%')?].rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    let (start, size) = if line.contains("Creating") { (0.0, 5.0) } else if line.contains("Extracting") { (5.0, 85.0) } else if line.contains("metadata") { (90.0, 10.0) } else { return None };
    Some((start + size * p.min(100.0) / 100.0) / 100.0)
}

/// Roda o wimlib repassando o avanco que ele escreve na tela.
fn with_percent(c: &mut std::process::Command, cancel: &AtomicBool, on: &dyn Fn(f32)) -> Result<()> {
    let log = std::env::temp_dir().join("intacto-wimlib.txt");
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(fs::File::create(&log)?).spawn()?;
    let mut out = child.stdout.take().unwrap();
    let (mut b, mut line) = ([0u8; 512], vec![]);
    loop {
        let n = out.read(&mut b)?;
        if n == 0 {
            break;
        }
        for c in &b[..n] {
            match c {
                b'\r' | b'\n' => line.clear(),
                _ => line.push(*c),
            }
            if *c == b'%' {
                if let Some(p) = overall(&String::from_utf8_lossy(&line)) { on(p) }
            }
        }
        if cancel.load(Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("cancelado");
        }
    }
    if !child.wait()?.success() {
        let t = fs::read_to_string(&log).unwrap_or_default();
        let l: Vec<&str> = t.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        bail!("{}", l[l.len().saturating_sub(4)..].join(" "));
    }
    Ok(())
}

impl Machine for Pc<'_> {
    fn apply(&mut self, volume: &Path) -> Result<()> {
        only_pe()?;
        self.alive()?;
        let (_, ed) = self.source.context("sem ISO")?;
        let (progress, img) = (self.progress, staged(volume));
        with_percent(hidden(wimlib()?).arg("apply").arg(&img).arg(ed.index.to_string()).arg(volume), self.cancel, &|p| progress(Phase::Applying, p)).context("instalar o Windows novo")?;
        fs::remove_file(&img)?;
        self.customize(volume).context("aplicar a configuração da ISO")
    }

    fn make_bootable(&mut self, volume: &Path) -> Result<()> {
        only_pe()?;
        let s = Letter::new(&esp(volume)?)?;
        let win = volume.join("Windows");
        let run = |exe: PathBuf| output(hidden(exe).arg(&win).args(["/s", s.0.trim_end_matches('\\'), "/f", "UEFI"]));
        // O bcdboot do proprio Windows conhece os arquivos dele; o do WinPE e a reserva.
        run(win.join("System32\\bcdboot.exe")).or_else(|_| run("bcdboot.exe".into())).context("preparar o boot do Windows")?;
        Ok(())
    }

    fn free(&self, volume: &Path) -> Option<u64> {
        win::free_space(volume)
    }

    fn step(&mut self, phase: Phase) {
        (self.progress)(phase, 0.0);
    }
}

/// A troca inteira, com a copia da imagem antes.
pub fn swap_windows(target: &Path, source: &Source, edition: &Edition, keep: Vec<String>, cancel: &AtomicBool, progress: &dyn Fn(Phase, f32)) -> Result<swap::Outcome> {
    let mut pc = Pc::new(Some((source, edition)), cancel, progress)?;
    let mut plan = swap::Plan { volume: target.into(), windows: edition.name.clone(), keep, need: edition.bytes + source.install.image_bytes };
    esp(target)?;
    swap::check(&plan, &pc)?;
    pc.stage(target)?;
    plan.need = edition.bytes;
    let r = swap::run(&plan, &mut pc);
    let _ = fs::remove_file(staged(target));
    r
}

/// Apaga para sempre o Windows guardado pela troca.
pub fn release_windows(target: &Path) -> Result<()> {
    only_pe()?;
    swap::release(target)
}

/// Usuarios do Windows guardado, para mostrar de quem sao os arquivos que somem.
pub fn kept_users(target: &Path) -> Vec<String> {
    users(&target.join(swap::WORK).join("antigo"))
}

pub fn undo_windows(target: &Path, progress: &dyn Fn(Phase, f32)) -> Result<()> {
    let never = AtomicBool::new(false);
    let r = swap::undo(target, &mut Pc::new(None, &never, progress)?);
    let _ = fs::remove_file(staged(target));
    r
}

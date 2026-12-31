//! Cria o pendrive: boot em FAT32 (o que o UEFI le) e o resto em exFAT, para ISOs e backups.
//! APAGA o pendrive escolhido. Por isso tudo que pode falhar acontece antes de apagar.
use crate::boot::{self, hidden, output};
use crate::iso::Iso;
use crate::win::{self, wide};
use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const BOOT_MB: u64 = 1536;

#[derive(Debug, Clone, PartialEq)]
pub struct Stick {
    pub disk: u32,
    /// Soma das particoes com letra: serve para reconhecer o mesmo pendrive na hora de apagar.
    pub bytes: u64,
    pub used: u64,
    pub roots: Vec<String>,
    pub labels: Vec<String>,
}

/// So pendrives e discos USB, e nunca o disco que tem este Windows.
pub fn list() -> Vec<Stick> {
    let drives = win::drives();
    let system = std::env::var("SystemDrive").unwrap_or_default().to_uppercase();
    let sys = drives.iter().find(|d| !system.is_empty() && d.root.to_uppercase().starts_with(&system)).and_then(|d| d.disk);
    let mut m: BTreeMap<u32, Stick> = BTreeMap::new();
    for d in &drives {
        let Some(n) = d.disk else { continue };
        if !d.usb || Some(n) == sys {
            continue;
        }
        let s = m.entry(n).or_insert(Stick { disk: n, bytes: 0, used: 0, roots: vec![], labels: vec![] });
        s.bytes += d.total;
        s.used += d.total - d.free;
        s.roots.push(d.root.clone());
        if !d.label.is_empty() { s.labels.push(d.label.clone()) }
    }
    m.into_values().collect()
}

/// O que a pessoa perde: nomes na raiz.
pub fn contents(s: &Stick) -> Vec<String> {
    let mut v: Vec<String> = s.roots.iter().flat_map(|r| fs::read_dir(r).into_iter().flatten().flatten()).map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !["System Volume Information", "$RECYCLE.BIN"].contains(&n.as_str())).collect();
    v.sort();
    v
}

pub fn holds(s: &Stick, p: &Path) -> bool {
    s.roots.iter().any(|r| p.to_string_lossy().to_uppercase().starts_with(&r.to_uppercase()))
}

pub fn need(iso_bytes: u64) -> u64 {
    BOOT_MB * 1_048_576 + iso_bytes + 300_000_000
}

pub fn is_admin() -> bool {
    use windows_sys::Win32::Security::*;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut t = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 { return false }
        let (mut e, mut n) = (TOKEN_ELEVATION { TokenIsElevated: 0 }, 0);
        let ok = GetTokenInformation(t, TokenElevation, &mut e as *mut _ as _, 4, &mut n);
        windows_sys::Win32::Foundation::CloseHandle(t);
        ok != 0 && e.TokenIsElevated != 0
    }
}

fn secure_boot() -> bool {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State").and_then(|k| k.get_value::<u32, _>("UEFISecureBootEnabled")).is_ok_and(|v| v == 1)
}

fn free_letters() -> Result<(char, char)> {
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    let mut l = (b'D'..=b'Z').rev().filter(|l| mask >> (l - b'A') & 1 == 0).map(char::from);
    Ok((l.next().context("sem letra de unidade livre")?, l.next().context("sem letra de unidade livre")?))
}

fn script(disk: u32, a: char, b: char) -> String {
    format!(
        "select disk {disk}\r\nattributes disk clear readonly noerr\r\nclean\r\nconvert mbr noerr\r\n\
         create partition primary size={BOOT_MB}\r\nformat fs=fat32 quick label=INTACTOBOOT\r\nactive\r\nassign letter={a}\r\n\
         create partition primary\r\nformat fs=exfat quick label=INTACTO\r\nassign letter={b}\r\nexit\r\n"
    )
}

pub enum Step {
    Preparing,
    Erasing,
    Copying,
    Checking,
}

/// `on` recebe a fase e a parte de 0 a 1; devolver erro cancela (menos durante o apagar).
pub fn create(stick: &Stick, iso_path: &Path, app: &Path, on: &dyn Fn(Step, f32) -> Result<()>) -> Result<()> {
    if !is_admin() {
        bail!("é preciso abrir como administrador");
    }
    if holds(stick, iso_path) || holds(stick, app) {
        bail!("a ISO está no pendrive que vai ser apagado. Copie para outro disco antes");
    }
    let iso_bytes = fs::metadata(iso_path)?.len();
    if stick.bytes < need(iso_bytes) {
        bail!("o pendrive é pequeno demais para esta ISO");
    }

    // 1. Tudo pronto e testado numa pasta temporaria, com o pendrive ainda inteiro.
    on(Step::Preparing, 0.0)?;
    let tmp = std::env::temp_dir().join(format!("intacto-boot-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let r = (|| {
        boot::build(&mut Iso::open(iso_path)?, app, &tmp, &mut |_| on(Step::Preparing, 0.5))?;
        if secure_boot() {
            // O gerenciador que esta na particao de boot ja liga este PC com Secure Boot.
            // O da ISO (e o de C:\\Windows\\Boot) pode ter certificado novo demais para a placa.
            if let Some(b) = crate::pe::running_boot_manager() {
                fs::write(tmp.join("efi\\boot\\bootx64.efi"), b)?;
            }
        }
        on(Step::Preparing, 1.0)?;

        // 2. Confere de novo, na hora, que e o mesmo pendrive.
        if !list().contains(stick) {
            bail!("o pendrive mudou ou foi trocado. Nada foi apagado: escolha de novo");
        }
        on(Step::Erasing, 0.0)?;
        let (a, b) = free_letters()?;
        let sc = tmp.with_extension("diskpart.txt");
        fs::write(&sc, script(stick.disk, a, b))?;
        let r = output(hidden("diskpart.exe").arg("/s").arg(&sc));
        let _ = fs::remove_file(&sc);
        r.context("preparar o pendrive")?;
        let (first, second) = (PathBuf::from(format!("{a}:\\")), PathBuf::from(format!("{b}:\\")));

        // 3. Copia e confere lendo de volta.
        let mut jobs = vec![];
        walk(&tmp, &first, &mut jobs)?;
        let near = second.join("Intacto");
        jobs.push((app.to_path_buf(), near.join("Intacto.exe")));
        for f in ["wimlib-imagex.exe", "libwim-15.dll"] {
            jobs.push((boot::wimlib()?.with_file_name(f), near.join("ferramentas\\wimlib").join(f)));
        }
        jobs.push((iso_path.to_path_buf(), second.join("ISOs").join(iso_path.file_name().context("ISO sem nome")?)));
        let total: u64 = jobs.iter().map(|j| fs::metadata(&j.0).map_or(0, |m| m.len())).sum::<u64>().max(1);
        let mut done = 0u64;
        let mut sums = vec![];
        for (from, to) in &jobs {
            fs::create_dir_all(to.parent().unwrap())?;
            let mut out = fs::File::create(to).with_context(|| format!("gravar {}", to.display()))?;
            sums.push(pump(from, Some(&mut out), &mut |n| { done += n; on(Step::Copying, done as f32 / total as f32) })?);
            out.sync_all()?;
        }
        done = 0;
        for ((_, to), sum) in jobs.iter().zip(sums) {
            if pump(to, None, &mut |n| { done += n; on(Step::Checking, done as f32 / total as f32) })? != sum {
                bail!("{} não ficou igual no pendrive. Ele pode estar com defeito", to.display());
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    r
}

fn walk(from: &Path, to: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    for e in fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() { walk(&e.path(), &dest, out)? } else { out.push((e.path(), dest)) }
    }
    Ok(())
}

fn pump(from: &Path, mut to: Option<&mut fs::File>, tick: &mut dyn FnMut(u64) -> Result<()>) -> Result<blake3::Hash> {
    let mut f = fs::File::open(from).with_context(|| format!("ler {}", from.display()))?;
    let (mut h, mut b) = (blake3::Hasher::new(), vec![0u8; 1 << 20]);
    loop {
        let n = f.read(&mut b)?;
        if n == 0 { return Ok(h.finalize()) }
        h.update(&b[..n]);
        if let Some(t) = &mut to { t.write_all(&b[..n])? }
        tick(n as u64)?;
    }
}

/// Abre o app de novo pedindo permissao de administrador. `false` se a pessoa recusar.
pub fn elevate(arg: &str) -> Result<bool> {
    let exe = std::env::current_exe()?;
    let r = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), wide("runas").as_ptr(), wide(&exe.to_string_lossy()).as_ptr(), wide(arg).as_ptr(), std::ptr::null(), 1)
    };
    Ok(r as usize > 32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nunca_lista_o_disco_do_windows() {
        let sys = std::env::var("SystemDrive").unwrap() + "\\";
        let disk = win::drives().into_iter().find(|d| d.root == sys).unwrap().disk.unwrap();
        for s in list() {
            assert!(s.disk != disk && !s.roots.contains(&sys), "{s:?}");
            println!("{s:?}");
        }
    }

    #[test]
    fn recusa_antes_de_apagar() {
        let s = Stick { disk: 99, bytes: 32_000_000_000, used: 0, roots: vec!["Q:\\".into()], labels: vec![] };
        assert!(holds(&s, Path::new("q:\\ISOs\\w.iso")) && !holds(&s, Path::new("E:\\w.iso")));
        let e = create(&s, Path::new("q:\\w.iso"), Path::new("E:\\a.exe"), &|_, _| Ok(())).unwrap_err().to_string();
        assert!(e.contains("administrador") || e.contains("vai ser apagado"), "{e}");
        // FAT32 e exFAT aceitam ate 11 letras; com mais, o diskpart falha depois de ja ter apagado.
        let labels: Vec<String> = script(7, 'Y', 'Z').lines().filter_map(|l| l.split_once("label=").map(|x| x.1.trim_matches('"').to_string())).collect();
        assert!(labels.len() == 2 && labels.iter().all(|l| l.len() <= 11), "{labels:?}");
        assert!(!script(7, 'Y', 'Z').replace("select disk 7", "").contains("select"), "um disco so");
    }
}

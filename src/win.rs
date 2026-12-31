//! Chamadas ao Windows: DPAPI, Gerenciador de Credenciais, processos e espaco em disco.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Credentials::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

unsafe fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            bail!("DPAPI: {}", std::io::Error::last_os_error());
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
        LocalFree(out.pbData as _);
        Ok(v)
    }
}

pub fn dpapi_protect(data: &[u8]) -> Result<Vec<u8>> {
    dpapi(data, true)
}

pub fn dpapi_unprotect(data: &[u8]) -> Result<Vec<u8>> {
    dpapi(data, false)
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Credential {
    pub target: String,
    pub user: String,
    pub comment: String,
    pub persist: u32,
    pub blob_b64: String,
}

/// So credenciais genericas (as dos apps) cujo nome comeca com um dos prefixos.
/// Nunca as do proprio Windows.
pub fn read_credentials(prefixes: &[String]) -> Vec<Credential> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut res = vec![];
    if prefixes.is_empty() {
        return res;
    }
    unsafe {
        let mut n = 0u32;
        let mut list: *mut *mut CREDENTIALW = null_mut();
        if CredEnumerateW(null(), 0, &mut n, &mut list) == 0 {
            return res;
        }
        for i in 0..n as usize {
            let c = &**list.add(i);
            let target = from_wide(c.TargetName);
            if c.Type != CRED_TYPE_GENERIC || !prefixes.iter().any(|p| target.starts_with(p.as_str())) {
                continue;
            }
            let blob = if c.CredentialBlobSize == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
            };
            res.push(Credential {
                target,
                user: from_wide(c.UserName),
                comment: from_wide(c.Comment),
                persist: c.Persist,
                blob_b64: STANDARD.encode(blob),
            });
        }
        CredFree(list as _);
    }
    res
}

pub fn write_credential(c: &Credential) -> Result<()> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut blob = STANDARD.decode(&c.blob_b64)?;
    let (mut t, mut u, mut m) = (wide(&c.target), wide(&c.user), wide(&c.comment));
    unsafe {
        let mut w: CREDENTIALW = std::mem::zeroed();
        w.Type = CRED_TYPE_GENERIC;
        w.TargetName = t.as_mut_ptr();
        w.UserName = u.as_mut_ptr();
        w.Comment = m.as_mut_ptr();
        w.Persist = if c.persist == 0 { CRED_PERSIST_LOCAL_MACHINE } else { c.persist };
        w.CredentialBlobSize = blob.len() as u32;
        w.CredentialBlob = blob.as_mut_ptr();
        if CredWriteW(&w, 0) == 0 {
            bail!("credencial {}: {}", c.target, std::io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn credential_exists(target: &str) -> bool {
    let t = wide(target);
    unsafe {
        let mut p: *mut CREDENTIALW = null_mut();
        if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
            return false;
        }
        CredFree(p as _);
        true
    }
}

/// Nomes dos processos abertos, em minusculas e sem ".exe".
pub fn running_processes() -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return set;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let name = from_wide(e.szExeFile.as_ptr()).to_lowercase();
            set.insert(name.trim_end_matches(".exe").to_string());
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    set
}

pub fn free_space(dir: &Path) -> Option<u64> {
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, null_mut(), null_mut()) };
    (ok != 0).then_some(free)
}

/// "2026-12-28 21h05" no horario do PC.
pub fn local_stamp() -> String {
    unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        format!("{:04}-{:02}-{:02} {:02}h{:02}m{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// "H:\\"
    pub root: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub usb: bool,
    pub removable: bool,
    /// Numero do disco fisico: duas letras com o mesmo numero sao particoes do mesmo disco.
    pub disk: Option<u32>,
}

/// Le dados do dispositivo sem abrir o conteudo (acesso 0): nao precisa de administrador.
fn device_info(letter: char) -> (Option<u32>, bool) {
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    const GET_DEVICE_NUMBER: u32 = 0x2D1080;
    const QUERY_PROPERTY: u32 = 0x2D1400;
    const BUS_USB: u32 = 7;
    let path = wide(&format!("\\\\.\\{letter}:"));
    unsafe {
        let h = CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
        if h == INVALID_HANDLE_VALUE {
            return (None, false);
        }
        let mut n = 0u32;
        let mut num = [0u32; 3]; // tipo, disco, particao
        let ok = DeviceIoControl(h, GET_DEVICE_NUMBER, null(), 0, num.as_mut_ptr() as _, 12, &mut n, null_mut());
        let disk = (ok != 0).then_some(num[1]);
        let query = [0u32; 3];
        let mut desc = [0u32; 256];
        let ok = DeviceIoControl(h, QUERY_PROPERTY, query.as_ptr() as _, 12, desc.as_mut_ptr() as _, 1024, &mut n, null_mut());
        CloseHandle(h);
        // STORAGE_DEVICE_DESCRIPTOR.BusType fica no byte 28.
        (disk, ok != 0 && n >= 32 && desc[7] == BUS_USB)
    }
}

/// Discos onde da para guardar o backup. Ignora CD, rede, leitor vazio e particoes minusculas.
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    use windows_sys::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    let mut out = vec![];
    unsafe {
        // Sem isto, leitor de cartao vazio abriria uma janela de erro do Windows.
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, null_mut());
        let mask = GetLogicalDrives();
        for letter in (b'A'..=b'Z').map(char::from).filter(|l| mask >> (*l as u8 - b'A') & 1 == 1) {
            let root = format!("{letter}:\\");
            let w = wide(&root);
            let kind = GetDriveTypeW(w.as_ptr());
            if kind != REMOVABLE && kind != FIXED {
                continue;
            }
            let (mut free, mut total) = (0u64, 0u64);
            if GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, null_mut()) == 0 || total < 1_000_000_000 {
                continue;
            }
            let mut label = [0u16; 64];
            GetVolumeInformationW(w.as_ptr(), label.as_mut_ptr(), 63, null_mut(), null_mut(), null_mut(), null_mut(), 0);
            let (disk, usb) = device_info(letter);
            out.push(Drive { root, label: from_wide(label.as_ptr()), total, free, usb, removable: kind == REMOVABLE, disk });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn acha_o_disco_do_windows() {
        let d = super::drives();
        let sys = std::env::var("SystemDrive").unwrap() + "\\";
        let c = d.iter().find(|x| x.root == sys).expect("disco do Windows na lista");
        assert!(c.disk.is_some() && c.total > c.free && !c.removable);
        println!("{d:#?}");
    }
}

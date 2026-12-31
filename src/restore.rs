//! Restauracao. Regra unica: nada que ja existe no Windows novo e apagado ou sobrescrito.
//! - pasta de app: monta ao lado, e so quando esta completa troca; a antiga vira "...antes-do-intacto"
//! - pasta pessoal: junta; se o arquivo existe e e diferente, o do backup entra com outro nome
use crate::backup::{open_pack, Progress, Saved};
use crate::catalog::Source;
use crate::pack::{self, Record};
use crate::roots::Roots;
use crate::secrets::{self, Secrets};
use crate::vault::Vault;
use crate::win;
use anyhow::{bail, Context, Result};
use std::fs::{self, File, FileTimes};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use zeroize::Zeroizing;

#[derive(Default, Debug)]
pub struct Restored {
    pub files: u64,
    pub same: u64,
    pub kept_aside: Vec<PathBuf>,
    pub problems: Vec<String>,
}

fn with_suffix(p: &Path, s: &str) -> PathBuf {
    let mut o = p.as_os_str().to_owned();
    o.push(s);
    o.into()
}

fn free_name(make: impl Fn(u32) -> PathBuf) -> PathBuf {
    (1..).map(make).find(|p| fs::symlink_metadata(p).is_err()).unwrap()
}

fn aside_name(p: &Path) -> PathBuf {
    free_name(|n| with_suffix(p, &if n == 1 { ".antes-do-intacto".into() } else { format!(".antes-do-intacto-{n}") }))
}

fn conflict_name(p: &Path) -> PathBuf {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    free_name(|n| p.with_file_name(if n == 1 { format!("{stem} (do backup){ext}") } else { format!("{stem} (do backup {n}){ext}") }))
}

fn hash_file(p: &Path) -> Result<blake3::Hash> {
    let mut h = blake3::Hasher::new();
    h.update_reader(File::open(p)?)?;
    Ok(h.finalize())
}

/// Destino final de uma origem e onde ela e montada.
struct Target {
    dest: PathBuf,
    build: PathBuf,
    staged: bool,
}

fn remove_any(p: &Path) {
    let _ = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
}

/// So conta como sobra nossa o que tem exatamente este sufixo.
const STAGE: &str = ".intacto-tmp";

pub fn restore_item(vault: &Vault, s: &Saved, roots: &Roots, pr: &Progress) -> Result<Restored> {
    let mut targets = vec![];
    for src in &s.item.sources {
        let dest = roots.resolve(&src.root, &src.path)?;
        let staged = !s.item.merge && src.only.is_empty();
        let build = if staged { with_suffix(&dest, STAGE) } else { dest.clone() };
        targets.push(Target { dest, build, staged });
    }
    for t in targets.iter().filter(|t| t.staged) {
        remove_any(&t.build);
    }
    let r = extract(vault, s, &targets, pr).and_then(|(mut rep, sec)| {
        // As chaves sao presas ao Windows novo ainda na area de montagem.
        for k in &sec.keys {
            let t = targets.get(k.source).context("chave sem origem")?;
            if let Err(e) = secrets::rewrite_state_key(&join(&t.build, &k.rel)?, &k.key_b64) {
                rep.problems.push(format!("logins podem não voltar: {e}"));
            }
        }
        swap_in(&targets, &mut rep)?;
        if roots.credentials {
            restore_creds(s, &sec, &mut rep);
        }
        Ok(rep)
    });
    if r.is_err() {
        for t in targets.iter().filter(|t| t.staged) {
            remove_any(&t.build);
        }
    }
    r.with_context(|| format!("restaurando {}", s.item.name))
}

fn join(base: &Path, rel: &str) -> Result<PathBuf> {
    if rel.is_empty() {
        return Ok(base.into());
    }
    let one = Roots { map: [("B".to_string(), base.to_path_buf())].into(), credentials: false };
    one.resolve("B", rel)
}

fn extract(vault: &Vault, s: &Saved, targets: &[Target], pr: &Progress) -> Result<(Restored, Secrets)> {
    let mut rep = Restored::default();
    let mut sec = Secrets::default();
    let mut r = open_pack(vault, &s.pack)?;
    let mut cur: Option<(&Target, &Source)> = None;
    loop {
        pr.check()?;
        match pack::read_record(&mut r)? {
            Record::Source { idx } => cur = Some((targets.get(idx).context("origem inválida")?, &s.item.sources[idx])),
            Record::Dir { rel } => {
                let (t, _) = cur.context("pacote danificado")?;
                fs::create_dir_all(join(&t.build, &rel)?)?;
            }
            Record::File { rel, mtime, attrs, .. } => {
                let (t, _) = cur.context("pacote danificado")?;
                let path = join(&t.build, &rel)?;
                fs::create_dir_all(path.parent().context("caminho inválido")?)?;
                let tmp = free_name(|n| with_suffix(&path, &format!("{STAGE}{n}")));
                let whole = write_file(&mut r, &tmp, mtime, &s.item.name, pr).inspect_err(|_| remove_any(&tmp))?;
                if !whole {
                    rep.problems.push(format!("já estava pela metade no backup: {}", path.display()));
                }
                place(&tmp, &path, t, s.item.merge, attrs, &mut rep).inspect_err(|_| remove_any(&tmp))?;
            }
            Record::Secrets { size } => {
                if size > 64 << 20 {
                    bail!("pacote danificado");
                }
                let mut b = Zeroizing::new(Vec::with_capacity(size as usize));
                pack::read_body(&mut r, &mut *b, |_| Ok(()))?;
                sec = serde_json::from_slice(&b)?;
            }
            Record::End => return Ok((rep, sec)),
        }
    }
}

fn write_file(r: &mut impl Read, tmp: &Path, mtime: u64, name: &str, pr: &Progress) -> Result<bool> {
    let mut f = File::create_new(tmp).with_context(|| format!("gravar {}", tmp.display()))?;
    let whole = pack::read_body(r, &mut f, |n| pr.step(name, n))?;
    if mtime > 0 {
        let _ = f.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(mtime)));
    }
    Ok(whole)
}

fn place(tmp: &Path, path: &Path, t: &Target, merge: bool, attrs: u32, rep: &mut Restored) -> Result<()> {
    let mut dest = path.to_path_buf();
    if !t.staged && fs::symlink_metadata(path).is_ok() {
        let same = path.is_file() && fs::metadata(path)?.len() == fs::metadata(tmp)?.len() && hash_file(path)? == hash_file(tmp)?;
        if same {
            fs::remove_file(tmp)?;
            rep.same += 1;
            return Ok(());
        }
        if merge {
            dest = conflict_name(path);
            rep.kept_aside.push(dest.clone());
        } else {
            let a = aside_name(path);
            fs::rename(path, &a).with_context(|| format!("{} está em uso? feche o app", path.display()))?;
            rep.kept_aside.push(a);
        }
    }
    fs::rename(tmp, &dest)?;
    // So "somente leitura" (1) e "oculto" (2).
    if attrs & 3 != 0 {
        set_attrs(&dest, attrs & 3);
    }
    rep.files += 1;
    Ok(())
}

fn set_attrs(p: &Path, a: u32) {
    use std::os::windows::ffi::OsStrExt;
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(w.as_ptr(), a) };
}

/// Troca todas as pastas do app; se uma falhar, desfaz as que ja tinham sido trocadas.
fn swap_in(targets: &[Target], rep: &mut Restored) -> Result<()> {
    let mut done: Vec<(&Target, Option<PathBuf>)> = vec![];
    for t in targets.iter().filter(|t| t.staged && fs::symlink_metadata(&t.build).is_ok()) {
        let one = || -> Result<Option<PathBuf>> {
            let mut aside = None;
            if fs::symlink_metadata(&t.dest).is_ok() {
                let a = aside_name(&t.dest);
                fs::rename(&t.dest, &a).with_context(|| format!("{} está em uso? feche o app e tente de novo", t.dest.display()))?;
                aside = Some(a);
            }
            if let Err(e) = fs::rename(&t.build, &t.dest) {
                if let Some(a) = &aside {
                    let _ = fs::rename(a, &t.dest);
                }
                return Err(e.into());
            }
            Ok(aside)
        };
        match one() {
            Ok(a) => done.push((t, a)),
            Err(e) => {
                for (t, a) in done.into_iter().rev() {
                    let _ = fs::rename(&t.dest, &t.build);
                    if let Some(a) = a {
                        let _ = fs::rename(a, &t.dest);
                    }
                }
                return Err(e);
            }
        }
    }
    rep.kept_aside.extend(done.into_iter().filter_map(|d| d.1));
    Ok(())
}

fn restore_creds(s: &Saved, sec: &Secrets, rep: &mut Restored) {
    let generic = s.item.creds.iter().any(|c| c == "*");
    for c in &sec.creds {
        if win::credential_exists(&c.target) {
            if generic {
                continue; // login mais novo no Windows novo tem preferencia
            }
            // O perfil restaurado so abre com a credencial dele; a atual fica guardada.
            for mut old in win::read_credentials(std::slice::from_ref(&c.target)) {
                if old.target == c.target {
                    old.target = format!("Intacto-antes/{}", old.target);
                    if let Err(e) = win::write_credential(&old) {
                        rep.problems.push(e.to_string());
                    }
                }
            }
        }
        if let Err(e) = win::write_credential(c) {
            rep.problems.push(e.to_string());
        }
    }
}

//! Backup e conferencia.
use crate::catalog::{Catalog, Item};
use crate::games::Game;
use crate::pack::{self, Record};
use crate::programs::{self, Program};
use crate::roots::Roots;
use crate::scan::{walk, Entry};
use crate::secrets::{self, Secrets, StateKey};
use crate::vault::{write_synced, Vault};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;
use zeroize::Zeroizing;

const MANIFEST: &str = "manifesto";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Saved {
    pub item: Item,
    pub pack: String,
    pub files: u64,
    pub bytes: u64,
    pub keys: usize,
    pub creds: usize,
    /// O que nao foi salvo inteiro e por que. Mostrado para a pessoa, nunca escondido.
    pub problems: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Manifest {
    pub format: u32,
    pub app_version: String,
    pub created_unix: u64,
    pub saved: Vec<Saved>,
    pub programs: Vec<Program>,
    pub games: Vec<Game>,
}

pub struct Progress<'a> {
    pub tick: &'a (dyn Fn(&str, u64) + Sync),
    pub cancel: &'a AtomicBool,
}

impl Progress<'_> {
    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) { bail!("cancelado") } else { Ok(()) }
    }

    /// Conta um pedaco pronto e para ali mesmo se a pessoa cancelou, ate no meio de um arquivo enorme.
    pub fn step(&self, name: &str, n: u64) -> Result<()> {
        (self.tick)(name, n);
        self.check()
    }
}

pub fn backup(vault: &Vault, items: &[Item], roots: &Roots, cat: &Catalog, programs: Vec<Program>, games: Vec<Game>, pr: &Progress) -> Result<Manifest> {
    let mut saved = vec![];
    for (n, item) in items.iter().enumerate() {
        let name = format!("{:03}", n + 1);
        saved.push(save_item(vault, &name, item, roots, cat, pr).with_context(|| format!("salvando {}", item.name))?);
    }
    let m = Manifest {
        format: 1,
        app_version: env!("CARGO_PKG_VERSION").into(),
        created_unix: std::time::SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        saved, programs, games,
    };
    // O manifesto e o ultimo: sem ele, o backup e tratado como incompleto.
    let mut w = vault.writer(MANIFEST)?;
    w.write_all(&serde_json::to_vec(&m)?)?;
    w.finish()?;
    let its: Vec<Item> = m.saved.iter().map(|s| s.item.clone()).collect();
    write_synced(&vault.dir.join("reinstalar.html"), programs::html(&its, &m.programs).as_bytes())?;
    write_synced(&vault.dir.join(if crate::i18n::english() { "README.txt" } else { "LEIA-ME.txt" }), format!("\u{feff}{}", crate::i18n::t(README)).as_bytes())?;
    Ok(m)
}

const README: &str = "BACKUP DO INTACTO\r\n\r\nNão apague nem renomeie os arquivos desta pasta.\r\nPara restaurar: abra o Intacto no Windows novo, escolha Trazer tudo de volta e aponte para esta pasta.\r\nVocê vai precisar da senha OU do código de recuperação. Sem um dos dois ninguém consegue abrir.\r\nreinstalar.html tem os links dos programas que você usava (esse arquivo não é criptografado).\r\n";

fn save_item(vault: &Vault, name: &str, item: &Item, roots: &Roots, cat: &Catalog, pr: &Progress) -> Result<Saved> {
    let mut s = Saved { item: item.clone(), pack: name.into(), files: 0, bytes: 0, keys: 0, creds: 0, problems: vec![] };
    let mut z = zstd::Encoder::new(vault.writer(name)?, 3)?;
    let mut sec = Secrets::default();
    let recipe = cat.apps.iter().any(|a| a.id == item.id);
    for (idx, src) in item.sources.iter().enumerate() {
        let base = roots.resolve(&src.root, &src.path)?;
        pack::write_record(&mut z, &Record::Source { idx })?;
        walk(&base, src, Some(&vault.dir), &mut |e| {
            pr.check()?;
            match e {
                Entry::Dir(rel) => pack::write_record(&mut z, &Record::Dir { rel: rel.into() })?,
                Entry::Excluded(p) => {
                    // Em pasta pessoal a pessoa precisa saber; numa receita sao caches escolhidos a dedo.
                    if item.merge && !recipe {
                        s.problems.push(format!("deixado de fora (dá para baixar de novo): {}", p.display()));
                    }
                }
                Entry::CloudOnly(p) => s.problems.push(format!("só existe na nuvem, não foi copiado: {}", p.display())),
                Entry::Error(p, why) => s.problems.push(format!("não consegui ler {}: {why}", p.display())),
                Entry::File(rel, path, md) => {
                    let mut f = match File::open(path) {
                        Ok(f) => f,
                        Err(e) => {
                            s.problems.push(format!("não consegui ler {}: {e}", path.display()));
                            return Ok(());
                        }
                    };
                    let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                    pack::write_record(&mut z, &Record::File { rel: rel.into(), size: md.len(), mtime, attrs: md.file_attributes() })?;
                    let (n, err) = pack::write_body(&mut z, &mut f, |n| pr.step(&item.name, n))?;
                    s.files += 1;
                    s.bytes += n;
                    if let Some(e) = err {
                        s.problems.push(format!("salvo pela metade {}: {e}", path.display()));
                    }
                    if path.file_name().is_some_and(|n| n == "Local State") {
                        match secrets::read_state_key(path) {
                            Ok(Some(key_b64)) => sec.keys.push(StateKey { source: idx, rel: rel.into(), key_b64 }),
                            Ok(None) => {}
                            Err(e) => s.problems.push(format!("logins podem não voltar, chave ilegível em {}: {e}", path.display())),
                        }
                    }
                }
            }
            Ok(())
        })?;
    }
    if roots.credentials {
        sec.creds = secrets::read_creds(&item.creds, cat);
    }
    s.keys = sec.keys.len();
    s.creds = sec.creds.len();
    if s.keys + s.creds > 0 {
        let j = Zeroizing::new(serde_json::to_vec(&sec)?);
        pack::write_record(&mut z, &Record::Secrets { size: j.len() as u64 })?;
        pack::write_body(&mut z, &mut &j[..], |_| Ok(()))?;
    }
    pack::write_record(&mut z, &Record::End)?;
    z.finish()?.finish()?;
    Ok(s)
}

pub fn open_manifest(vault: &Vault) -> Result<Manifest> {
    let mut b = vec![];
    vault.reader(MANIFEST).context("este backup não foi terminado")?.read_to_end(&mut b)?;
    let m: Manifest = serde_json::from_slice(&b)?;
    if m.format != 1 {
        bail!("backup feito por uma versão mais nova do Intacto");
    }
    Ok(m)
}

pub fn open_pack(vault: &Vault, name: &str) -> Result<impl Read> {
    Ok(BufReader::with_capacity(1 << 18, zstd::Decoder::new(vault.reader(name)?)?))
}

/// Le o cofre inteiro de volta do disco e confere cada arquivo contra o hash do original.
pub fn verify(vault: &Vault, pr: &Progress) -> Result<Manifest> {
    let m = open_manifest(vault)?;
    for s in &m.saved {
        let run = || -> Result<()> {
            let mut r = open_pack(vault, &s.pack)?;
            let (mut files, mut bytes) = (0, 0);
            loop {
                pr.check()?;
                match pack::read_record(&mut r)? {
                    Record::File { .. } => {
                        pack::read_body(&mut r, &mut io::sink(), |n| {
                            bytes += n;
                            pr.step(&s.item.name, n)
                        })?;
                        files += 1;
                    }
                    Record::Secrets { .. } => {
                        pack::read_body(&mut r, &mut io::sink(), |_| Ok(()))?;
                    }
                    Record::End => break,
                    _ => {}
                }
            }
            if r.read(&mut [0u8; 1])? != 0 || files != s.files || bytes != s.bytes {
                bail!("quantidade de dados não confere");
            }
            Ok(())
        };
        run().with_context(|| format!("conferindo {}", s.item.name))?;
    }
    Ok(m)
}

/// Apps marcados que ainda estao abertos.
pub fn open_apps(items: &[Item]) -> Vec<String> {
    let run = crate::win::running_processes();
    items.iter().filter(|i| i.process.iter().any(|p| run.contains(p))).map(|i| i.name.clone()).collect()
}

/// Bytes livres na pasta (ou no primeiro pai que existir).
pub fn free_at(dir: &std::path::Path) -> Option<u64> {
    dir.ancestors().find(|p| fs::metadata(p).is_ok()).and_then(crate::win::free_space)
}

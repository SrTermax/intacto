//! Troca do Windows sem formatar. Roda no boot do pendrive, com o Windows alvo desligado.
//!
//! Nada do sistema antigo e apagado: as pastas dele sao RENOMEADAS para `Intacto.troca\antigo`
//! no mesmo disco (instantaneo, nao ocupa espaco), o Windows novo e aplicado no lugar e as
//! pastas de jogos voltam para onde estavam. Cada passo e anotado no diario ANTES de acontecer,
//! entao `undo` funciona ate depois de queda de energia.
use crate::vault::write_synced;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub const WORK: &str = "Intacto.troca";
const JOURNAL: &str = "diario.json";
/// O que pertence ao Windows na raiz do disco. Todo o resto nao e tocado.
const SYSTEM: &[&str] = &[
    "Windows", "Program Files", "Program Files (x86)", "ProgramData", "Users", "Recovery", "PerfLogs", "Documents and Settings",
    "Arquivos de Programas", "$WinREAgent", "$Windows.~BT", "$Windows.~WS", "$SysReset", "Config.Msi", "MSOCache", "bootmgr", "BOOTNXT", "Boot",
];
/// Refeitos pelo Windows. O hiberfil TEM de sumir: se o Windows antigo voltasse e retomasse
/// a hibernacao, gravaria por cima do disco com informacao velha e corromperia tudo.
const DISPOSABLE: &[&str] = &["hiberfil.sys", "pagefile.sys", "swapfile.sys"];

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Moving,
    Applying,
    Returning,
    Booting,
    Done,
    Undoing,
    Undone,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Journal {
    pub format: u32,
    pub phase: Phase,
    pub windows: String,
    /// Nomes na raiz levados para `antigo`.
    pub moved: Vec<String>,
    /// Caminhos (jogos) devolvidos de `antigo` para o lugar original.
    pub returned: Vec<String>,
}

pub struct Plan {
    pub volume: PathBuf,
    /// Nome mostrado: "Windows 11 Pro".
    pub windows: String,
    /// Pastas de jogos, relativas a raiz do disco, dentro de pastas do sistema.
    pub keep: Vec<String>,
    /// Bytes que o Windows novo ocupa depois de aplicado.
    pub need: u64,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub warnings: Vec<String>,
}

/// O que muda entre o PC de verdade e os testes.
pub trait Machine {
    /// Aplica a imagem na raiz do disco.
    fn apply(&mut self, volume: &Path) -> Result<()>;
    /// Faz o PC ligar pelo Windows que esta em `volume\Windows`.
    fn make_bootable(&mut self, volume: &Path) -> Result<()>;
    fn free(&self, volume: &Path) -> Option<u64>;
    fn step(&mut self, phase: Phase);
}

fn work(v: &Path) -> PathBuf {
    v.join(WORK)
}

fn old(v: &Path) -> PathBuf {
    work(v).join("antigo")
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

pub fn read_journal(volume: &Path) -> Result<Option<Journal>> {
    match fs::read(work(volume).join(JOURNAL)) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b).context("o diário da troca está danificado")?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn save(volume: &Path, j: &Journal) -> Result<()> {
    write_synced(&work(volume).join(JOURNAL), &serde_json::to_vec_pretty(j)?)
}

/// Existe um Windows aqui?
pub fn has_windows(volume: &Path) -> bool {
    volume.join("Windows\\System32\\config\\SYSTEM").is_file()
}

/// Caminho relativo simples, dentro de uma pasta do sistema, e nunca a pasta inteira.
fn check_keep(rel: &str) -> Result<()> {
    let parts: Vec<_> = Path::new(rel).components().collect();
    let plain = parts.iter().all(|c| matches!(c, Component::Normal(_)));
    let first = parts.first().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    let inside = SYSTEM.iter().any(|s| s.eq_ignore_ascii_case(&first));
    if !plain || parts.len() < 2 || !inside || first.eq_ignore_ascii_case("Windows") {
        bail!("pasta de jogo inválida: {rel}");
    }
    Ok(())
}

/// Tudo que pode dar errado e da para saber antes, antes de mexer em qualquer coisa.
pub fn check(plan: &Plan, m: &dyn Machine) -> Result<()> {
    if !has_windows(&plan.volume) {
        bail!("não há Windows em {}", plan.volume.display());
    }
    if let Some(j) = read_journal(&plan.volume)? {
        if j.phase == Phase::Done {
            bail!("este disco ainda guarda o Windows anterior de outra troca. Libere esse espaço antes");
        }
        if j.phase != Phase::Undone {
            bail!("há uma troca interrompida neste disco. Desfaça antes de tentar de novo");
        }
    }
    if exists(&old(&plan.volume)) && fs::read_dir(old(&plan.volume))?.next().is_some() {
        bail!("a pasta {WORK} tem coisas de uma troca anterior");
    }
    plan.keep.iter().try_for_each(|k| check_keep(k))?;
    // Folga de 4 GB para o primeiro inicio do Windows (pagefile, atualizacao de drivers).
    let need = plan.need + 4_000_000_000;
    let free = m.free(&plan.volume).context("não consegui ver o espaço livre")?;
    if free < need {
        bail!("faltam {:.1} GB livres neste disco", (need - free) as f64 / 1e9);
    }
    Ok(())
}

/// Faz a troca. Se qualquer passo falhar, desfaz sozinho e o Windows antigo continua ligando.
pub fn run(plan: &Plan, m: &mut dyn Machine) -> Result<Outcome> {
    check(plan, m)?;
    let v = &plan.volume;
    fs::create_dir_all(old(v))?;
    let mut j = Journal { format: 1, phase: Phase::Moving, windows: plan.windows.clone(), moved: vec![], returned: vec![] };
    save(v, &j)?;
    let mut out = Outcome::default();
    if let Err(e) = go(plan, m, &mut j, &mut out) {
        return match undo(v, m) {
            Ok(()) => Err(e.context("a troca falhou e foi desfeita: o Windows antigo está de volta")),
            Err(u) => Err(e.context(format!("a troca falhou e não consegui desfazer sozinho ({u:#}). Nada foi apagado: está tudo em {WORK}"))),
        };
    }
    Ok(out)
}

fn go(plan: &Plan, m: &mut dyn Machine, j: &mut Journal, out: &mut Outcome) -> Result<()> {
    let v = &plan.volume;
    m.step(Phase::Moving);
    for name in DISPOSABLE {
        let p = v.join(name);
        if exists(&p) {
            fs::remove_file(&p).with_context(|| format!("remover {name}"))?;
        }
    }
    for name in SYSTEM {
        if exists(&v.join(name)) {
            j.moved.push(name.to_string());
            save(v, j)?;
            fs::rename(v.join(name), old(v).join(name)).with_context(|| format!("guardar {name}"))?;
        }
    }

    j.phase = Phase::Applying;
    save(v, j)?;
    m.step(Phase::Applying);
    m.apply(v)?;
    if !has_windows(v) {
        bail!("a imagem aplicada não tem um Windows completo");
    }

    j.phase = Phase::Returning;
    save(v, j)?;
    m.step(Phase::Returning);
    for rel in &outermost(&plan.keep) {
        let (from, to) = (old(v).join(rel), v.join(rel));
        if !exists(&from) {
            out.warnings.push(format!("não achei {rel}"));
            continue;
        }
        if exists(&to) {
            out.warnings.push(format!("o Windows novo já tem {rel}. O seu ficou em {WORK}\\antigo\\{rel}"));
            continue;
        }
        j.returned.push(rel.clone());
        save(v, j)?;
        fs::create_dir_all(to.parent().unwrap())?;
        fs::rename(&from, &to).with_context(|| format!("devolver {rel}"))?;
    }

    j.phase = Phase::Booting;
    save(v, j)?;
    m.step(Phase::Booting);
    m.make_bootable(v)?;

    j.phase = Phase::Done;
    save(v, j)?;
    m.step(Phase::Done);
    Ok(())
}

/// Volta o Windows antigo. Pode ser chamado de novo se for interrompido no meio.
pub fn undo(volume: &Path, m: &mut dyn Machine) -> Result<()> {
    let v = volume;
    let mut j = read_journal(v)?.context("não há troca para desfazer neste disco")?;
    if j.phase == Phase::Undone {
        return Ok(());
    }
    j.phase = Phase::Undoing;
    save(v, &j)?;
    m.step(Phase::Undoing);

    // 1. Jogos voltam para dentro das pastas antigas.
    for rel in j.returned.iter().rev() {
        let (here, back) = (v.join(rel), old(v).join(rel));
        // So se a pasta antiga ainda esta guardada; senao ja foi desfeito numa tentativa anterior.
        let top = old(v).join(Path::new(rel).components().next().unwrap());
        if exists(&top) && !exists(&back) && exists(&here) {
            fs::rename(&here, &back).with_context(|| format!("devolver {rel}"))?;
        }
    }
    // 2. O que o Windows novo criou sai do caminho (guardado, nao apagado) e o antigo volta.
    let discard = (1..).map(|n| work(v).join(format!("novo-{n}"))).find(|p| !exists(p)).unwrap();
    for name in &j.moved {
        let (kept, here) = (old(v).join(name), v.join(name));
        if !exists(&kept) {
            continue; // nunca chegou a sair, ou ja voltou
        }
        if exists(&here) {
            fs::create_dir_all(&discard)?;
            fs::rename(&here, discard.join(name)).with_context(|| format!("tirar o {name} novo"))?;
        }
        fs::rename(&kept, &here).with_context(|| format!("trazer de volta {name}"))?;
    }
    if !has_windows(v) {
        bail!("o Windows antigo não voltou inteiro");
    }
    // 3. O PC volta a ligar pelo antigo.
    m.make_bootable(v)?;
    j.phase = Phase::Undone;
    save(v, &j)?;
    m.step(Phase::Undone);
    Ok(())
}

/// Apaga de vez o Windows guardado. So quando a troca terminou ou ja foi desfeita.
pub fn release(volume: &Path) -> Result<()> {
    let j = read_journal(volume)?.context("não há Windows anterior guardado neste disco")?;
    if !matches!(j.phase, Phase::Done | Phase::Undone) || !has_windows(volume) {
        bail!("há uma troca interrompida neste disco. Desfaça antes de liberar espaço");
    }
    // Atalhos de pasta (junctions) sao removidos sem entrar neles.
    for e in fs::read_dir(work(volume))?.flatten() {
        if e.file_name() != JOURNAL {
            let p = e.path();
            if e.file_type()?.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) }.with_context(|| format!("apagar {}", p.display()))?;
        }
    }
    fs::remove_dir_all(work(volume))?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub name: String,
    pub rel: String,
    pub bytes: u64,
    /// Jogo reconhecido: vem marcado. Pasta grande qualquer: aparece desmarcada.
    pub game: bool,
}

/// Procura jogos dentro das pastas do sistema de um Windows desligado.
/// Nao usa o registro nem as letras de unidade, que mudam no boot do pendrive.
pub fn find_games(volume: &Path) -> Vec<Kept> {
    use rayon::prelude::*;
    let mut found: Vec<Kept> = vec![];
    let mut add = |name: String, path: &Path, game: bool| {
        let Ok(rel) = path.strip_prefix(volume) else { return };
        let rel = rel.to_string_lossy().into_owned();
        if check_keep(&rel).is_err() || found.iter().any(|k| within(&rel, &k.rel)) {
            return;
        }
        // Pasta de loja conhecida leva os jogos de dentro com ela; pasta qualquer nao engole jogo.
        if game {
            found.retain(|k| !within(&k.rel, &rel));
        }
        if !found.iter().any(|k| within(&k.rel, &rel)) {
            found.push(Kept { name, rel, bytes: 0, game });
        }
    };
    let dirs = |p: &Path| -> Vec<PathBuf> {
        fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
    };
    let programs: Vec<PathBuf> = ["Program Files", "Program Files (x86)"].iter().flat_map(|p| dirs(&volume.join(p))).collect();

    for p in &programs {
        for lib in std::iter::once(p.clone()).chain(dirs(p)) {
            if lib.join("steamapps").is_dir() {
                add("Biblioteca da Steam".into(), &lib, true);
            }
        }
    }
    let epic = volume.join("ProgramData\\Epic\\EpicGamesLauncher\\Data\\Manifests");
    for e in fs::read_dir(&epic).into_iter().flatten().flatten() {
        let v: serde_json::Value = fs::read(e.path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let Some(loc) = v["InstallLocation"].as_str() else { continue };
        // "C:\Program Files\Epic Games\X" -> relativo: a letra de la nao vale aqui.
        let rel = loc.replace('/', "\\");
        let Some((_, rel)) = rel.split_once(":\\") else { continue };
        let path = volume.join(rel);
        if check_keep(rel).is_ok() && path.is_dir() {
            add(v["DisplayName"].as_str().unwrap_or("Jogo da Epic").into(), &path, true);
        }
    }
    if found_epic(&epic) {
        add("Lista de jogos da Epic".into(), &epic, true);
    }
    for p in &programs {
        let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let known = ["Riot Games", "Ubisoft", "EA Games", "Rockstar Games", "GOG Galaxy", "Battle.net", "Origin Games", "Epic Games"].iter().any(|k| k.eq_ignore_ascii_case(&n));
        if !["WindowsApps", "Common Files", "Windows Defender"].contains(&n.as_str()) {
            add(n, p, known);
        }
    }
    found.par_iter_mut().for_each(|k| k.bytes = dir_size(&volume.join(&k.rel)));
    found.retain(|k| k.game || k.bytes > 2_000_000_000);
    found.sort_by(|a, b| (!a.game, b.bytes).cmp(&(!b.game, a.bytes)));
    found
}

/// `a` e `b` ou esta dentro de `b`.
fn within(a: &str, b: &str) -> bool {
    (a.to_lowercase() + "\\").starts_with(&(b.to_lowercase() + "\\"))
}

/// Tira repetidos e o que ja vai junto com uma pasta-mae.
fn outermost(keep: &[String]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for k in keep {
        if !v.iter().any(|x| within(k, x)) {
            v.retain(|x| !within(x, k));
            v.push(k.clone());
        }
    }
    v
}

fn found_epic(p: &Path) -> bool {
    fs::read_dir(p).is_ok_and(|mut d| d.next().is_some())
}

fn dir_size(p: &Path) -> u64 {
    fs::read_dir(p).into_iter().flatten().flatten().map(|e| match e.metadata() {
        Ok(m) if m.is_dir() && !m.is_symlink() => dir_size(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    }).sum()
}

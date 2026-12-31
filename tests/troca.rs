//! A troca em pastas de mentira: cada falha possivel tem de terminar com o Windows antigo inteiro.
use anyhow::{bail, Result};
use intacto::swap::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn put(p: PathBuf, d: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, d).unwrap();
}

fn files(b: &Path) -> BTreeMap<String, String> {
    fn go(b: &Path, p: &Path, m: &mut BTreeMap<String, String>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            if e.path().is_dir() { go(b, &e.path(), m) } else {
                m.insert(e.path().strip_prefix(b).unwrap().display().to_string(), fs::read_to_string(e.path()).unwrap());
            }
        }
    }
    let mut m = BTreeMap::new();
    go(b, b, &mut m);
    m
}

const RDR: &str = "Program Files (x86)\\Steam\\steamapps\\common\\RDR2\\jogo.bin";

fn disk() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let v = t.path();
    put(v.join("Windows\\System32\\config\\SYSTEM"), "antigo");
    put(v.join("Program Files\\App\\a.exe"), "app antigo");
    put(v.join(RDR), "120 GB");
    put(v.join("Program Files (x86)\\Steam\\steamapps\\appmanifest_1.acf"), "x");
    put(v.join("Program Files\\Epic Games\\Fort\\f.bin"), "epic");
    put(v.join("ProgramData\\Epic\\EpicGamesLauncher\\Data\\Manifests\\1.item"), "{\"InstallLocation\":\"C:\\\\Program Files\\\\Epic Games\\\\Fort\",\"DisplayName\":\"Fort\"}");
    put(v.join("Users\\Ana\\Desktop\\foto.jpg"), "foto");
    put(v.join("Projetos\\site\\index.html"), "meu");
    put(v.join("Jogos\\solto.bin"), "solto");
    put(v.join("bootmgr"), "b");
    t
}

#[derive(Default)]
struct Fake {
    fail_apply: bool,
    fail_boot: u32,
    half: bool,
    /// Simula queda de energia nesta fase (panico no meio).
    die_at: Option<Phase>,
    boots: Vec<String>,
    low_space: bool,
}

impl Machine for Fake {
    fn apply(&mut self, v: &Path) -> Result<()> {
        assert!(!v.join("Windows").exists(), "so aplica com o lugar vazio");
        put(v.join("Windows\\explorer.exe"), "novo");
        put(v.join("Program Files (x86)\\Common Files\\n.dll"), "novo");
        put(v.join("Users\\Public\\p.txt"), "novo");
        if self.fail_apply { bail!("disco com erro") }
        if !self.half { put(v.join("Windows\\System32\\config\\SYSTEM"), "novo") }
        Ok(())
    }
    fn make_bootable(&mut self, v: &Path) -> Result<()> {
        if self.fail_boot > 0 { self.fail_boot -= 1; bail!("bcdboot falhou") }
        self.boots.push(fs::read_to_string(v.join("Windows\\System32\\config\\SYSTEM"))?);
        Ok(())
    }
    fn free(&self, _: &Path) -> Option<u64> {
        Some(if self.low_space { 1_000_000_000 } else { 100_000_000_000 })
    }
    fn step(&mut self, p: Phase) {
        if self.die_at == Some(p) { panic!("acabou a luz") }
    }
}

fn plan(v: &Path) -> Plan {
    let keep = find_games(v).into_iter().filter(|k| k.game).map(|k| k.rel).collect();
    Plan { volume: v.into(), windows: "Windows 11 Pro".into(), keep, need: 20_000_000_000 }
}

/// Os arquivos fora da pasta de trabalho.
fn outside(v: &Path) -> BTreeMap<String, String> {
    files(v).into_iter().filter(|(k, _)| !k.starts_with(WORK)).collect()
}

#[test]
fn acha_os_jogos_sem_letra_de_unidade() {
    let t = disk();
    let g: Vec<String> = find_games(t.path()).into_iter().filter(|k| k.game).map(|k| k.rel).collect();
    for r in ["Program Files (x86)\\Steam", "Program Files\\Epic Games", "ProgramData\\Epic\\EpicGamesLauncher\\Data\\Manifests"] {
        assert!(g.contains(&r.to_string()), "{r} em {g:?}");
    }
    assert!(!g.iter().any(|x| x.contains("App")));
}

#[test]
fn troca_mantem_jogos_e_guarda_o_antigo() {
    let t = disk();
    let v = t.path();
    put(v.join("hiberfil.sys"), "sessao");
    let mut m = Fake::default();
    let mut p = plan(v);
    // Filho antes do pai e repetido: nao pode colidir.
    p.keep.insert(0, "Program Files\\Epic Games\\Fort".into());
    p.keep.push("program files (x86)\\steam".into());
    let r = run(&p, &mut m).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    let f = files(v);
    assert_eq!(f["Windows\\System32\\config\\SYSTEM"], "novo");
    assert_eq!(f[RDR], "120 GB");
    assert_eq!(f["Program Files\\Epic Games\\Fort\\f.bin"], "epic");
    assert_eq!(f["Projetos\\site\\index.html"], "meu");
    assert_eq!(f["Jogos\\solto.bin"], "solto");
    assert_eq!(f["Intacto.troca\\antigo\\Users\\Ana\\Desktop\\foto.jpg"], "foto");
    assert_eq!(f["Intacto.troca\\antigo\\Program Files\\App\\a.exe"], "app antigo");
    assert!(!f.contains_key("hiberfil.sys") && !v.join("Program Files\\App").exists());
    assert_eq!(m.boots, ["novo"]);
    assert!(run(&plan(v), &mut m).is_err(), "nao pode trocar de novo por cima do antigo guardado");
}

#[test]
fn desfazer_depois_de_pronto_volta_tudo() {
    let t = disk();
    let antes = files(t.path());
    let mut m = Fake::default();
    run(&plan(t.path()), &mut m).unwrap();
    undo(t.path(), &mut m).unwrap();
    assert_eq!(outside(t.path()), antes);
    assert_eq!(m.boots, ["novo", "antigo"]);
    undo(t.path(), &mut m).unwrap();
    assert_eq!(outside(t.path()), antes, "desfazer duas vezes nao estraga");
    run(&plan(t.path()), &mut m).expect("da para tentar de novo depois de desfazer");
}

#[test]
fn qualquer_falha_devolve_o_windows_antigo() {
    for (nome, mut m) in [
        ("aplicar", Fake { fail_apply: true, ..Default::default() }),
        ("imagem incompleta", Fake { half: true, ..Default::default() }),
        ("boot", Fake { fail_boot: 1, ..Default::default() }),
    ] {
        let t = disk();
        let antes = files(t.path());
        let e = run(&plan(t.path()), &mut m).unwrap_err();
        assert!(format!("{e:#}").contains("foi desfeita"), "{nome}: {e:#}");
        assert_eq!(outside(t.path()), antes, "{nome}");
        assert_eq!(m.boots, ["antigo"], "{nome}");
    }
}

#[test]
fn queda_de_energia_em_cada_fase() {
    for fase in [Phase::Moving, Phase::Applying, Phase::Returning, Phase::Booting, Phase::Done] {
        let t = disk();
        let antes = files(t.path());
        let p = plan(t.path());
        let r = std::panic::catch_unwind(|| run(&p, &mut Fake { die_at: Some(fase), ..Default::default() }).map(|_| ()));
        assert!(r.is_err());
        let j = read_journal(t.path()).unwrap().unwrap();
        assert_ne!(j.phase, Phase::Undone);
        undo(t.path(), &mut Fake::default()).unwrap_or_else(|e| panic!("{fase:?}: {e:#}"));
        assert_eq!(outside(t.path()), antes, "{fase:?}");
    }
}

/// Corta em cada rename possivel do desfazer, inclusive entre anotar e renomear.
#[test]
fn queda_no_meio_dos_renames() {
    let t0 = disk();
    let antes = files(t0.path());
    let nomes = ["Windows", "Program Files", "Program Files (x86)", "ProgramData", "Users", "bootmgr"];
    for n in 0..=nomes.len() {
        for so_anotou in [false, true] {
            let t = disk();
            let v = t.path();
            let old = v.join(WORK).join("antigo");
            fs::create_dir_all(&old).unwrap();
            for x in &nomes[..n] { fs::rename(v.join(x), old.join(x)).unwrap() }
            let ate = (n + so_anotou as usize).min(nomes.len());
            let j = Journal { format: 1, phase: Phase::Moving, windows: "x".into(), moved: nomes[..ate].iter().map(|s| s.to_string()).collect(), returned: vec![] };
            fs::write(v.join(WORK).join("diario.json"), serde_json::to_vec(&j).unwrap()).unwrap();
            undo(v, &mut Fake::default()).unwrap();
            assert_eq!(outside(v), antes, "{n} {so_anotou}");
        }
    }
}

#[test]
fn recusa_antes_de_mexer() {
    let t = disk();
    let antes = files(t.path());
    assert!(run(&plan(t.path()), &mut Fake { low_space: true, ..Default::default() }).is_err());
    for ruim in ["Windows\\System32", "Program Files", "..\\x", "C:\\Program Files\\x", "Projetos\\site", "Program Files\\..\\..\\x"] {
        let mut p = plan(t.path());
        p.keep = vec![ruim.into()];
        assert!(run(&p, &mut Fake::default()).is_err(), "{ruim}");
    }
    assert_eq!(files(t.path()), antes);
    fs::remove_file(t.path().join("Windows\\System32\\config\\SYSTEM")).unwrap();
    assert!(run(&plan(t.path()), &mut Fake::default()).is_err(), "disco sem Windows");
}

#[test]
fn liberar_espaco_so_depois_de_pronto() {
    let t = disk();
    assert!(release(t.path()).is_err(), "sem troca");
    let p = plan(t.path());
    let _ = std::panic::catch_unwind(|| run(&p, &mut Fake { die_at: Some(Phase::Returning), ..Default::default() }).map(|_| ()));
    assert!(release(t.path()).is_err(), "troca interrompida");
    undo(t.path(), &mut Fake::default()).unwrap();
    run(&p, &mut Fake::default()).unwrap();
    release(t.path()).unwrap();
    let f = files(t.path());
    assert!(!t.path().join(WORK).exists() && f[RDR] == "120 GB" && f["Windows\\System32\\config\\SYSTEM"] == "novo");
}

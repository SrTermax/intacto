use base64::{engine::general_purpose::STANDARD as B64, Engine};
use intacto::{backup::*, catalog::*, restore::restore_item, roots::Roots, scan, secrets, vault::Vault, win};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

const PW: &str = "senha de teste 123";

fn put(p: impl AsRef<Path>, data: impl AsRef<[u8]>) {
    let p = p.as_ref();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn state(key: &[u8], bound: bool) -> String {
    let mut b = b"DPAPI".to_vec();
    b.extend(win::dpapi_protect(key).unwrap());
    let extra = if bound { ",\"app_bound_encrypted_key\":\"QVBQQg==\"" } else { "" };
    format!("{{\"antes\":1,\"os_crypt\":{{\"encrypted_key\":\"{}\"{extra}}},\"depois\":[1.5,true]}}", B64.encode(b))
}

struct Env {
    _t: tempfile::TempDir,
    old: Roots,
    new: Roots,
    vault: std::path::PathBuf,
}

fn env() -> Env {
    let t = tempfile::tempdir().unwrap();
    Env { old: Roots::sandbox(&t.path().join("velho")), new: Roots::sandbox(&t.path().join("novo")), vault: t.path().join("cofre"), _t: t }
}

fn with<R>(f: impl FnOnce(&Progress) -> R) -> R {
    let c = AtomicBool::new(false);
    f(&Progress { tick: &|_, _| (), cancel: &c })
}

fn save(e: &Env, ids: &[&str]) -> (Vault, String, Manifest) {
    let cat = load();
    let items: Vec<Item> = scan::scan(&cat, &e.old).into_iter().filter(|i| ids.contains(&i.id.as_str())).collect();
    assert_eq!(items.len(), ids.len(), "scan nao achou tudo");
    let (v, code) = Vault::create(&e.vault, PW).unwrap();
    let m = with(|p| backup(&v, &items, &e.old, &cat, vec![], vec![], p)).unwrap();
    (v, code, m)
}

#[test]
fn navegador_volta_com_historico_e_chave() {
    let e = env();
    let ud = e.old.resolve("LOCALAPPDATA", "imput/Helium/User Data").unwrap();
    put(ud.join("Local State"), state(&[7; 32], false));
    put(ud.join("Default/History"), vec![9; 3_000_000]);
    put(ud.join("Default/Cache/lixo"), "x");
    put(ud.join("Default/vazio.txt"), "");
    let (v, code, m) = save(&e, &["helium"]);
    assert_eq!((m.saved[0].files, m.saved[0].keys), (3, 1));
    assert!(m.saved[0].problems.is_empty(), "{:?}", m.saved[0].problems);
    with(|p| verify(&v, p)).unwrap();

    // Windows novo ja tem um perfil do Helium: tem de ser guardado, nao apagado.
    let nd = e.new.resolve("LOCALAPPDATA", "imput/Helium/User Data").unwrap();
    put(nd.join("Default/History"), "historico novo");
    // Abre pelo codigo de recuperacao, digitado em minusculas e sem hifen.
    let v = Vault::open(&e.vault, &code.to_lowercase().replace('-', " ")).unwrap();
    let m = open_manifest(&v).unwrap();
    let r = with(|p| restore_item(&v, &m.saved[0], &e.new, p)).unwrap();
    assert_eq!(r.files, 3);
    assert_eq!(fs::read(nd.join("Default/History")).unwrap(), vec![9; 3_000_000]);
    assert!(!nd.join("Default/Cache").exists());
    assert_eq!(fs::read(r.kept_aside[0].join("Default/History")).unwrap(), b"historico novo");
    assert_eq!(secrets::read_state_key(&nd.join("Local State")).unwrap().unwrap(), B64.encode([7; 32]));
    let j: serde_json::Value = serde_json::from_slice(&fs::read(nd.join("Local State")).unwrap()).unwrap();
    assert_eq!((j["antes"].as_i64(), j["depois"][0].as_f64()), (Some(1), Some(1.5)));
}

#[test]
fn chrome_app_bound_leva_so_historico_e_favoritos() {
    let e = env();
    let ud = e.old.resolve("LOCALAPPDATA", "Google/Chrome/User Data").unwrap();
    put(ud.join("Local State"), state(&[7; 32], true));
    for f in ["History", "Bookmarks", "Login Data", "Web Data", "Network/Cookies"] {
        put(ud.join("Default").join(f), f);
    }
    let (v, _, m) = save(&e, &["chrome"]);
    assert_eq!((m.saved[0].files, m.saved[0].keys), (2, 0));
    let nd = e.new.resolve("LOCALAPPDATA", "Google/Chrome/User Data/Default").unwrap();
    put(nd.join("Login Data"), "senhas novas");
    put(nd.join("History"), "novo");
    let r = with(|p| restore_item(&v, &m.saved[0], &e.new, p)).unwrap();
    assert_eq!(fs::read(nd.join("Login Data")).unwrap(), b"senhas novas");
    assert_eq!(fs::read(nd.join("History")).unwrap(), b"History");
    assert_eq!(fs::read(&r.kept_aside[0]).unwrap(), b"novo");
}

#[test]
fn pasta_pessoal_junta_sem_sobrescrever() {
    let e = env();
    let d = e.old.get("DESKTOP").unwrap();
    put(d.join("nota.txt"), "velha");
    put(d.join("igual.txt"), "igual");
    put(d.join("Pasta ção/São João.txt"), "acento");
    put(d.join("proj/node_modules/x.js"), "x");
    fs::create_dir_all(d.join("vazia")).unwrap();
    let (v, _, m) = save(&e, &["desktop"]);
    assert_eq!(m.saved[0].problems.len(), 1, "node_modules tem de ser avisado");
    let n = e.new.get("DESKTOP").unwrap();
    put(n.join("nota.txt"), "nova");
    put(n.join("igual.txt"), "igual");
    let r = with(|p| restore_item(&v, &m.saved[0], &e.new, p)).unwrap();
    assert_eq!((r.files, r.same), (2, 1));
    assert_eq!(fs::read(n.join("nota.txt")).unwrap(), b"nova");
    assert_eq!(fs::read(n.join("nota (do backup).txt")).unwrap(), b"velha");
    assert_eq!(fs::read(n.join("Pasta ção/São João.txt")).unwrap(), b"acento");
    assert!(n.join("vazia").is_dir());
    let sobras = walk_names(n).into_iter().filter(|s| s.contains("intacto-tmp")).count();
    assert_eq!(sobras, 0);
}

fn walk_names(p: &Path) -> Vec<String> {
    fs::read_dir(p).unwrap().flatten().flat_map(|e| {
        let mut v = vec![e.file_name().to_string_lossy().into_owned()];
        if e.path().is_dir() { v.extend(walk_names(&e.path())) }
        v
    }).collect()
}

#[test]
fn app_aberto_desfaz_tudo() {
    let e = env();
    for (r, p) in [("APPDATA", "Code/User/a.json"), ("HOME", ".vscode/b.json")] {
        put(e.old.resolve(r, p).unwrap(), "velho");
        put(e.new.resolve(r, p).unwrap(), "novo");
    }
    let (v, _, m) = save(&e, &["vscode"]);
    let preso = e.new.resolve("HOME", ".vscode/b.json").unwrap();
    use std::os::windows::fs::OpenOptionsExt;
    let trava = fs::OpenOptions::new().read(true).share_mode(0).open(&preso).unwrap();
    assert!(with(|p| restore_item(&v, &m.saved[0], &e.new, p)).is_err());
    drop(trava);
    for (r, p) in [("APPDATA", "Code/User/a.json"), ("HOME", ".vscode/b.json")] {
        assert_eq!(fs::read(e.new.resolve(r, p).unwrap()).unwrap(), b"novo");
    }
    assert!(!walk_names(e.new.get("APPDATA").unwrap()).iter().any(|n| n.contains("intacto")));
}

#[test]
fn arquivo_travado_e_avisado() {
    let e = env();
    let d = e.old.get("DESKTOP").unwrap();
    put(d.join("ok.txt"), "ok");
    put(d.join("preso.txt"), "preso");
    use std::os::windows::fs::OpenOptionsExt;
    let _t = fs::OpenOptions::new().read(true).share_mode(0).open(d.join("preso.txt")).unwrap();
    let (_, _, m) = save(&e, &["desktop"]);
    assert_eq!(m.saved[0].files, 1);
    assert!(m.saved[0].problems[0].contains("preso.txt"));
}

#[test]
fn senha_errada_e_backup_repetido_sao_recusados() {
    let e = env();
    assert!(Vault::create(&e.vault, "curta").is_err());
    Vault::create(&e.vault, PW).unwrap();
    assert!(Vault::open(&e.vault, "senha errada").is_err());
    assert!(Vault::create(&e.vault, PW).is_err(), "nao pode passar por cima de um backup");
    let v = Vault::open(&e.vault, PW).unwrap();
    assert!(open_manifest(&v).is_err(), "sem manifesto = backup interrompido");
}

#[test]
fn adulterado_ou_cortado_e_detectado_e_nao_estraga_o_destino() {
    let e = env();
    let p = e.old.resolve("APPDATA", "obsidian/dados.bin").unwrap();
    // Dados que nao comprimem, em varios blocos.
    let mut big = vec![0; 5_000_000];
    blake3::Hasher::new().update(b"semente").finalize_xof().fill(&mut big);
    put(&p, &big);
    let (v, _, m) = save(&e, &["obsidian"]);
    let f = e.vault.join("001.001");
    let bom = fs::read(&f).unwrap();
    let novo = e.new.resolve("APPDATA", "obsidian/dados.bin").unwrap();
    put(&novo, "meu");
    let bloco = (1 << 20) + 16;
    let mut casos = vec![];
    let mut x = bom.clone(); x[2_500_000] ^= 1; casos.push(("bit trocado", x));
    casos.push(("cortado no meio", bom[..3_000_000].to_vec()));
    casos.push(("cortado na borda do bloco", bom[..16 + 2 * bloco].to_vec()));
    let mut x = bom.clone(); x.extend(b"lixo"); casos.push(("lixo no fim", x));
    let mut x = bom.clone(); let (a, b) = x[16..].split_at_mut(bloco); a.swap_with_slice(&mut b[..bloco]); casos.push(("blocos fora de ordem", x));
    for (nome, dados) in casos {
        fs::write(&f, dados).unwrap();
        assert!(with(|p| verify(&v, p)).is_err(), "verify aceitou: {nome}");
        assert!(with(|p| restore_item(&v, &m.saved[0], &e.new, p)).is_err(), "restore aceitou: {nome}");
        assert_eq!(fs::read(&novo).unwrap(), b"meu", "{nome} mexeu no destino");
    }
    fs::write(&f, bom).unwrap();
    with(|p| verify(&v, p)).unwrap();
}

#[test]
fn partes_divididas_e_blocos_exatos() {
    let e = env();
    let (v, _) = Vault::create(&e.vault, PW).unwrap();
    for (i, n) in [0usize, 1, (1 << 20) - 1, 1 << 20, (1 << 20) + 1, 3 << 20].into_iter().enumerate() {
        let data: Vec<u8> = (0..n).map(|x| (x * 31 >> 3) as u8).collect();
        let name = format!("p{i}");
        let mut w = v.writer_with_part(&name, 700_000).unwrap();
        w.write_all(&data).unwrap();
        w.finish().unwrap();
        let mut back = vec![];
        v.reader(&name).unwrap().read_to_end(&mut back).unwrap();
        assert!(back == data, "tamanho {n}");
    }
    assert!(e.vault.join("p5.005").exists());
    fs::remove_file(e.vault.join("p5.003")).unwrap();
    assert!(v.reader("p5").unwrap().read_to_end(&mut vec![]).is_err(), "parte faltando");
}

#[test]
fn caminho_malicioso_nao_escapa() {
    let e = env();
    for ruim in ["../fora", "a/../../b", "C:\\Windows\\x", "\\\\srv\\x", "arq:fluxo", "/abs"] {
        assert!(e.new.resolve("HOME", ruim).is_err(), "{ruim}");
    }
    assert!(e.new.resolve("NADA", "x").is_err());
}

#[test]
fn cancelar_para_na_hora() {
    let e = env();
    put(e.old.get("DESKTOP").unwrap().join("a"), "a");
    let cat = load();
    let items: Vec<Item> = scan::scan(&cat, &e.old).into_iter().filter(|i| i.id == "desktop").collect();
    let (v, _) = Vault::create(&e.vault, PW).unwrap();
    let c = AtomicBool::new(true);
    let r = backup(&v, &items, &e.old, &cat, vec![], vec![], &Progress { tick: &|_, _| (), cancel: &c });
    assert!(r.is_err() && open_manifest(&v).is_err());
}

#[test]
fn cancelar_para_no_meio_de_um_arquivo_grande() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    const BIG: u64 = 40 << 20;
    let e = env();
    let ud = e.old.resolve("LOCALAPPDATA", "imput/Helium/User Data").unwrap();
    put(ud.join("Default/History"), vec![5; BIG as usize]);
    let (v, _, m) = save(&e, &["helium"]);
    // Cancela depois do primeiro pedaco e devolve quanto ainda foi processado.
    let stop = |f: &dyn Fn(&Progress) -> String| {
        let (c, done) = (AtomicBool::new(false), AtomicU64::new(0));
        let msg = f(&Progress { tick: &|_, n| { done.fetch_add(n, Relaxed); c.store(true, Relaxed) }, cancel: &c });
        assert!(msg.ends_with("cancelado"), "{msg}");
        assert!(done.load(Relaxed) < 1 << 20, "leu {} depois de cancelar", done.load(Relaxed));
    };
    stop(&|p| format!("{:#}", verify(&v, p).unwrap_err()));
    stop(&|p| format!("{:#}", restore_item(&v, &m.saved[0], &e.new, p).err().unwrap()));
    let nd = e.new.resolve("LOCALAPPDATA", "imput/Helium/User Data").unwrap();
    assert!(!nd.exists() && walk_names(nd.parent().unwrap()).is_empty(), "sobrou resto da restauracao");

    let cat = load();
    let items: Vec<Item> = scan::scan(&cat, &e.old).into_iter().filter(|i| i.id == "helium").collect();
    let dir = e.vault.with_file_name("cofre2");
    let (v2, _) = Vault::create(&dir, PW).unwrap();
    stop(&|p| format!("{:#}", backup(&v2, &items, &e.old, &cat, vec![], vec![], p).unwrap_err()));
    drop(v2);
    fs::remove_dir_all(&dir).unwrap(); // nenhum arquivo pode ter ficado aberto
}

#[test]
fn saves_de_jogos_sem_nuvem_vao_marcados() {
    let e = env();
    let local = |p: &str| e.old.resolve("LOCALAPPDATA", p).unwrap();
    put(local("Jogo Unreal/Saved/SaveGames/slot1.sav"), "save da unreal");
    put(local("Jogo Unreal/Saved/Logs/jogo.log"), "log");
    put(local("Jogo Unreal/Saved/Config/Windows/GameUserSettings.ini"), "placa de video");
    put(local("Rockstar Games/GTA IV/savegames/user_1/SGTA40001"), "save do gta");
    put(e.old.resolve("HOME", "AppData/LocalLow/Estudio/Jogo Unity/save.dat").unwrap(), "save da unity");
    put(e.old.resolve("HOME", "AppData/LocalLow/Microsoft/CryptnetUrlCache/x").unwrap(), "cache do windows");
    put(e.old.resolve("APPDATA", ".minecraft/saves/Mundo/level.dat").unwrap(), "mundo");
    put(e.old.resolve("APPDATA", ".minecraft/versions/1.21/1.21.jar").unwrap(), "o jogo em si");

    let item = scan::scan(&load(), &e.old).into_iter().find(|i| i.id == "savedgames").expect("saves nao apareceram");
    assert!(item.recommended, "saves tem de vir marcados");
    assert_eq!(item.files, 4);

    let (v, _, m) = save(&e, &["savedgames"]);
    assert!(m.saved[0].problems.is_empty(), "{:?}", m.saved[0].problems);
    with(|p| verify(&v, p)).unwrap();
    let r = with(|p| restore_item(&v, &m.saved[0], &e.new, p)).unwrap();
    assert_eq!(r.files, 4);
    let novo = |root: &str, p: &str| e.new.resolve(root, p).unwrap();
    assert_eq!(fs::read(novo("LOCALAPPDATA", "Jogo Unreal/Saved/SaveGames/slot1.sav")).unwrap(), b"save da unreal");
    assert_eq!(fs::read(novo("LOCALAPPDATA", "Rockstar Games/GTA IV/savegames/user_1/SGTA40001")).unwrap(), b"save do gta");
    assert_eq!(fs::read(novo("HOME", "AppData/LocalLow/Estudio/Jogo Unity/save.dat")).unwrap(), b"save da unity");
    assert_eq!(fs::read(novo("APPDATA", ".minecraft/saves/Mundo/level.dat")).unwrap(), b"mundo");
    for fica in ["Jogo Unreal/Saved/Logs", "Jogo Unreal/Saved/Config"] {
        assert!(!novo("LOCALAPPDATA", fica).exists(), "{fica} nao devia ir");
    }
    assert!(!novo("HOME", "AppData/LocalLow/Microsoft").exists());
    assert!(!novo("APPDATA", ".minecraft/versions").exists());
}
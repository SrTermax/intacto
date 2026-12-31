#![windows_subsystem = "windows"]
//! Tela do Intacto. O trabalho pesado fica no motor (crate `intacto`), sempre em outra thread.
use anyhow::{anyhow, Result};
use intacto::{
    backup::{self, Manifest, Progress},
    catalog::{self, Catalog, Item},
    games::{self, Game},
    programs::{self, Program},
    restore,
    roots::Roots,
    scan,
    vault::Vault,
    i18n, win,
};
mod pendrive;
mod troca;

use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

slint::include_modules!();

const PREFIX: &str = "Intacto backup ";

#[derive(Default)]
struct Shared {
    done: AtomicU64,
    total: AtomicU64,
    verifying: AtomicBool,
    cancel: AtomicBool,
    current: Mutex<String>,
    /// Bytes ja feitos do item atual, neste passo.
    in_item: AtomicU64,
    started: Mutex<Option<Instant>>,
}

impl Shared {
    fn tick(&self, name: &str, bytes: u64) {
        self.done.fetch_add(bytes, Relaxed);
        let mut c = self.current.lock().unwrap();
        if *c != name {
            *c = name.into();
            self.in_item.store(0, Relaxed);
        }
        self.in_item.fetch_add(bytes, Relaxed);
    }
}

struct State {
    roots: Roots,
    cat: Arc<Catalog>,
    items: Vec<Item>,
    on: Vec<bool>,
    /// Linha da lista -> item, ou o nome do grupo quando e titulo.
    rows: Vec<Result<usize, String>>,
    programs: Vec<Program>,
    games: Vec<Game>,
    dest: Option<PathBuf>,
    /// Lugares mostrados na tela; o caminho fica aqui, a tela so sabe o numero.
    places: Vec<(PathBuf, Place)>,
    /// Pasta escolhida na mao, alem dos discos encontrados.
    manual: Option<PathBuf>,
    folded: BTreeSet<String>,
    vault: Option<(Arc<Vault>, Manifest)>,
    shared: Arc<Shared>,
    timer: Timer,
    boot: troca::St,
    make: pendrive::St,
}

type St = Rc<RefCell<State>>;

fn size(b: u64) -> String {
    let (v, u) = if b >= 1_000_000_000 { (b as f64 / 1e9, "GB") } else if b >= 1_000_000 { (b as f64 / 1e6, "MB") } else { (b as f64 / 1e3, "KB") };
    if b < 1000 { return String::new() }
    if v < 10.0 { i18n::decimal(format!("{v:.1} {u}")) } else { format!("{v:.0} {u}") }
}

/// Texto no idioma da tela (ver intacto::i18n).
fn tr(s: impl AsRef<str>) -> SharedString {
    i18n::t(s.as_ref()).into()
}

fn roots() -> Roots {
    // So na versao de desenvolvimento: usa pastas de mentira para testar a tela.
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("INTACTO_TESTE") {
        return Roots::sandbox(Path::new(&d));
    }
    Roots::system()
}

fn pick(title: &str) -> Option<PathBuf> {
    // Tambem so em desenvolvimento: responde a janela "escolher pasta" no teste automatico.
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("INTACTO_TESTE_PASTA") {
        return Some(d.into());
    }
    rfd::FileDialog::new().set_title(tr(title).as_str()).pick_folder()
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn notice(title: impl Into<SharedString>, body: impl Into<SharedString>, kind: i32) -> Notice {
    Notice { title: tr(title.into()), body: tr(body.into()), kind }
}

fn order(cat: &str) -> usize {
    ["Suas pastas", "Arquivos pessoais", "Navegadores", "Aplicativos", "Jogos", "Programação", "Outras pastas", "Outros apps"].iter().position(|c| *c == cat).unwrap_or(9)
}

/// Pasta escolhida em "Adicionar pasta": entra marcada no topo, ou diz por que nao precisa.
/// Devolve a frase para a tela e se a pasta vai no backup.
fn add_folder(st: &mut State, dir: &Path) -> (String, bool) {
    let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
    let key = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let want = key(dir);
    // Ja esta na lista: a mesma pasta, ou dentro de uma pasta marcada.
    for n in 0..st.items.len() {
        for src in st.items[n].sources.iter().filter(|x| x.only.is_empty()) {
            let Ok(p) = st.roots.resolve(&src.root, &src.path) else { continue };
            let p = key(&p);
            if want == p {
                st.on[n] = true;
                return (format!("{} já está na lista e está marcada", st.items[n].name), true);
            }
            if st.on[n] && want.starts_with(&format!("{p}\\")) {
                return (format!("{name} já vai junto com {}", st.items[n].name), true);
            }
        }
    }
    let Some(mut item) = scan::custom(dir, &st.roots) else {
        let inside = ["HOME", "SYSTEMDRIVE"].iter().any(|r| st.roots.get(r).is_some_and(|b| want.starts_with(&key(b))));
        return if inside {
            ("Escolha uma pasta mais específica: a pasta do usuário ou o disco inteiro não dá para levar de uma vez".into(), false)
        } else {
            let drive = dir.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
            (format!("{name} está em outro disco ({drive}): formatar o Windows não apaga essa pasta, então ela não precisa ir no backup"), false)
        };
    };
    scan::measure(&mut item, &st.roots);
    st.items.insert(0, item);
    st.on.insert(0, true);
    (format!("{name} vai no backup: está marcada aqui no topo"), true)
}

fn set_items(st: &mut State, mut items: Vec<Item>) {
    items.sort_by(|a, b| (order(&a.category), !a.recommended, b.bytes).cmp(&(order(&b.category), !b.recommended, a.bytes)));
    st.on = items.iter().map(|i| i.recommended).collect();
    st.items = items;
}

fn refresh_list(app: &App, st: &mut State) {
    let run = win::running_processes();
    let mut rows = vec![];
    st.rows.clear();
    let mut last = String::new();
    for (n, i) in st.items.iter().enumerate() {
        if i.category != last {
            last = i.category.clone();
            let group: Vec<usize> = (0..st.items.len()).filter(|k| st.items[*k].category == last).collect();
            rows.push(Row {
                name: tr(&last), header: true, folds: last == "Outros apps", folded: st.folded.contains(&last),
                note: if st.folded.contains(&last) { tr(format!("{} apps sem receita testada, escondidos", group.len())) } else { "".into() }, checked: group.iter().all(|k| st.on[*k]), partial: group.iter().any(|k| st.on[*k]),
                size: size(group.iter().map(|k| st.items[*k].bytes).sum()).into(), ..Default::default()
            });
            st.rows.push(Err(last.clone()));
        }
        if st.folded.contains(&last) {
            continue;
        }
        rows.push(Row {
            id: i.id.as_str().into(), name: tr(&i.name), note: tr(&i.note), size: size(i.bytes).into(),
            checked: st.on[n], partial: false, header: false, open: i.process.iter().any(|p| run.contains(p)), ..Default::default()
        });
        st.rows.push(Ok(n));
    }
    // Atualiza linha a linha para a lista nao pular de volta ao topo.
    let cur = app.get_rows();
    use slint::Model;
    if cur.row_count() == rows.len() {
        for (k, r) in rows.into_iter().enumerate() {
            if cur.row_data(k).as_ref() != Some(&r) {
                cur.set_row_data(k, r);
            }
        }
    } else {
        app.set_rows(model(rows));
    }
    refresh_bar(app, st);
}

fn selected(st: &State) -> Vec<Item> {
    st.items.iter().zip(&st.on).filter(|x| *x.1).map(|x| x.0.clone()).collect()
}

fn refresh_bar(app: &App, st: &State) {
    let total: u64 = st.items.iter().map(|i| i.bytes).sum::<u64>().max(1);
    let w: Vec<f64> = st.items.iter().map(|i| (i.bytes as f64 / total as f64).max(0.003)).collect();
    let sum: f64 = w.iter().sum();
    let sh = &st.shared;
    let working = app.get_page() == "trabalho";
    let cur = sh.current.lock().unwrap().clone();
    let at = st.items.iter().position(|i| i.name == cur);
    let finished = app.get_page() == "pronto";
    let blocks = st.items.iter().enumerate().map(|(n, item)| {
        let passed = working && at.is_some_and(|a| n < a);
        let part = if working && at == Some(n) && st.on[n] { sh.in_item.load(Relaxed) as f32 / item.bytes.max(1) as f32 } else { 0.0 };
        let state = match (st.on[n], sh.verifying.load(Relaxed)) {
            (false, _) => 0,
            _ if finished => 3,
            (_, true) => if passed { 3 } else { 2 },
            _ => if passed { if app.get_restoring() { 3 } else { 2 } } else { 1 },
        };
        Block { w: (w[n] / sum) as f32, state, part: part.min(1.0) }
    });
    app.set_blocks(model(blocks.collect()));
    let go: u64 = selected(st).iter().map(|i| i.bytes).sum();
    let n = st.on.iter().filter(|x| **x).count();
    app.set_can_go(n > 0);
    let verb = if app.get_restoring() { "voltam" } else { "vão com você" };
    app.set_bar_left(tr(format!("{} {verb}", if go >= 1000 { size(go) } else { "0 MB".into() })));
    let rest = total.saturating_sub(go);
    app.set_bar_right(if rest >= 1_000_000 { tr(format!("{} {}", size(rest), if app.get_restoring() { "continuam só no backup" } else { "ficam para trás" })) } else { "".into() });
}

fn go(app: &App, page: &str) {
    app.set_page(page.into());
}

fn is_system(st: &State, dir: &Path) -> bool {
    let sys = st.roots.get("SYSTEMDRIVE").map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    !sys.is_empty() && dir.to_string_lossy().to_lowercase().starts_with(&sys)
}

/// Discos onde guardar: pendrive primeiro, os que nao servem no fim, com o motivo.
fn destinations(st: &State) -> Vec<(PathBuf, Place)> {
    let need: u64 = selected(st).iter().map(|i| i.bytes).sum::<u64>() + 100_000_000;
    let drives = win::drives();
    let sys_disk = drives.iter().find(|d| is_system(st, Path::new(&d.root))).and_then(|d| d.disk);
    let mut out: Vec<(PathBuf, Place)> = vec![];
    for d in drives {
        let system = is_system(st, Path::new(&d.root));
        let same = d.disk.is_some() && d.disk == sys_disk;
        let fits = d.free >= need;
        let detail = if system {
            "É o disco do Windows: vai ser formatado".to_string()
        } else if !fits {
            format!("Faltam {}: libere espaço ou desmarque alguma coisa", size(need - d.free))
        } else if same {
            "Mesmo disco físico do Windows: não apague esta partição ao formatar".to_string()
        } else {
            format!("{} livres de {}, o backup usa até {}", size(d.free), size(d.total), size(need))
        };
        let name = if d.label.is_empty() { "Disco".into() } else { d.label.clone() };
        out.push((d.root.clone().into(), Place {
            title: format!("{} ({})", if d.label.is_empty() { tr(&name) } else { name.into() }, d.root.trim_end_matches('\\')).into(),
            tag: tr(if d.removable { "Pendrive" } else if d.usb { "HD externo" } else { "Disco do PC" }),
            detail: tr(detail),
            used: ((d.total - d.free) as f64 / d.total as f64) as f32, need: (need as f64 / d.total as f64) as f32,
            enabled: !system && fits, warn: system || !fits || same,
        }));
    }
    let pc = tr("Disco do PC");
    out.sort_by_key(|(_, p)| (!p.enabled, p.tag == pc, p.warn));
    if let Some(m) = &st.manual {
        let (system, free) = (is_system(st, m), backup::free_at(m).unwrap_or(0));
        out.insert(0, (m.clone(), Place {
            title: m.display().to_string().into(), tag: tr("Pasta escolhida"), used: -1.0, need: 0.0,
            detail: tr(if system { "Fica no disco do Windows, que vai ser formatado".into() } else if free < need { format!("Faltam {}", size(need - free)) } else { format!("{} livres, o backup usa até {}", size(free), size(need)) }),
            enabled: !system && free >= need, warn: system || free < need,
        }));
    }
    out
}

/// Backups encontrados em todos os discos, o mais novo primeiro.
fn found_backups(st: &State) -> Vec<(PathBuf, Place)> {
    let mut dirs: Vec<(PathBuf, String)> = vec![];
    for d in win::drives() {
        let place = if d.label.is_empty() { d.root.clone() } else { format!("{} ({})", d.label, d.root.trim_end_matches('\\')) };
        dirs.extend(backups_in(Path::new(&d.root)).into_iter().map(|p| (p, place.clone())));
    }
    dirs.sort_by(|a, b| b.0.file_name().cmp(&a.0.file_name()));
    if let Some(m) = &st.manual {
        dirs.retain(|d| d.0 != *m);
        dirs.insert(0, (m.clone(), tr("Pasta escolhida").into()));
    }
    dirs.into_iter().map(|(p, place)| {
        let ok = Vault::exists(&p);
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let title = name.strip_prefix(PREFIX).and_then(nice_date).map(|d| tr(format!("Backup de {d}")).into()).unwrap_or(name);
        let detail = if ok { p.display().to_string() } else { tr("Não há backup do Intacto nesta pasta").into() };
        (p, Place { title: title.into(), tag: place.into(), detail: detail.into(), used: -1.0, need: 0.0, enabled: ok, warn: !ok })
    }).collect()
}

/// "2026-12-28 21h05m09" -> "28/12/2026 às 21h05"
fn nice_date(s: &str) -> Option<String> {
    let (d, h) = s.split_once(' ')?;
    let p: Vec<&str> = d.split('-').collect();
    (p.len() == 3 && h.len() >= 5 && h.is_ascii()).then(|| if i18n::english() { format!("{}-{}-{} {}", p[0], p[1], p[2], h[..5].replace('h', ":")) } else { format!("{}/{}/{} às {}", p[2], p[1], p[0], &h[..5]) })
}

/// Atualiza a lista de lugares sem perder a escolha da pessoa.
fn refresh_places(app: &App, st: &mut State) {
    let list = if app.get_restoring() { found_backups(st) } else { destinations(st) };
    let ok = |d: &PathBuf| list.iter().any(|(p, x)| p == d && x.enabled);
    if !st.dest.as_ref().is_some_and(ok) {
        // Sugere sozinho so pendrive, HD externo ou backup encontrado; disco do PC a pessoa escolhe.
        let pc = tr("Disco do PC");
        st.dest = list.iter().find(|(_, p)| p.enabled && p.tag != pc).map(|x| x.0.clone());
    }
    let at = list.iter().position(|x| Some(&x.0) == st.dest.as_ref()).map_or(-1, |n| n as i32);
    if list != st.places || app.get_place() != at {
        app.set_places(model(list.iter().map(|x| x.1.clone()).collect()));
        app.set_place(at);
        st.places = list;
    }
}

fn names(v: &[String], max: usize) -> String {
    let mut s = v[..v.len().min(max)].join(", ");
    if v.len() > max {
        s += &format!(" e mais {}", v.len() - max);
    }
    s
}

fn review(app: &App, st: &State) {
    let items = selected(st);
    let mut out = vec![];
    let open = backup::open_apps(&items);
    if !open.is_empty() {
        out.push(notice(format!("Feche estes apps: {}", names(&open, 12)), "Feche também os que ficam perto do relógio. Com o app aberto, o histórico e o login podem ir incompletos.", 1));
    }
    for i in items.iter().filter(|i| i.sources.iter().any(|s| !s.only.is_empty())) {
        out.push(notice(format!("As senhas do {} não vão no backup", i.name), "O próprio navegador impede a cópia. Ative a sincronização da conta ou exporte as senhas nas configurações dele. Histórico e favoritos vão normalmente.", 1));
    }
    let risk: Vec<&Game> = st.games.iter().filter(|g| g.on_system_drive && g.bytes > 500_000_000).collect();
    if !risk.is_empty() {
        let list: Vec<String> = risk.iter().map(|g| format!("{} ({})", g.name, size(g.bytes))).collect();
        out.push(notice(format!("Jogos no disco do Windows: {}", names(&list, 6)), "Eles não entram neste backup e somem se você formatar esse disco. Os jogos em outros discos ficam onde estão.", 1));
    }
    let left: Vec<String> = st.items.iter().zip(&st.on).filter(|x| !x.1 && x.0.category != "Outros apps").map(|x| x.0.name.clone()).collect();
    if !left.is_empty() {
        out.push(notice(if left.len() == 1 { "1 pasta sua fica para trás".into() } else { format!("{} pastas suas ficam para trás", left.len()) }, names(&left, 14), 0));
    }
    if out.is_empty() {
        out.push(notice("Tudo certo para continuar", "", 2));
    }
    // So troca se mudou, para nao mexer na rolagem a cada verificacao.
    use slint::Model;
    if app.get_notices().iter().collect::<Vec<_>>() != out {
        app.set_notices(model(out));
    }
}

fn time_left(sh: &Shared, part: f32) -> String {
    let Some(t) = sh.started.lock().unwrap().map(|t| t.elapsed().as_secs_f32()) else { return String::new() };
    if t < 4.0 || part < 0.02 || part > 0.985 {
        return String::new();
    }
    let left = t / part * (1.0 - part);
    if left < 60.0 { ", falta menos de 1 minuto".into() } else { format!(", faltam uns {} min", (left / 60.0).ceil()) }
}

fn start_timer(app: &App, st: &St) {
    let (weak, s2) = (app.as_weak(), st.clone());
    st.borrow().timer.start(TimerMode::Repeated, Duration::from_millis(150), move || {
        let app = weak.unwrap();
        let st = s2.borrow();
        let sh = &st.shared;
        let part = sh.done.load(Relaxed) as f32 / sh.total.load(Relaxed).max(1) as f32;
        app.set_work_part(part.min(0.99));
        app.set_work_left(tr(if sh.cancel.load(Relaxed) { String::new() } else { time_left(sh, part) }));
        app.set_work_item(tr(sh.current.lock().unwrap().as_str()));
        app.set_can_cancel(!sh.cancel.load(Relaxed));
        if sh.cancel.load(Relaxed) {
            app.set_work_title(tr("Parando"));
        } else if !app.get_restoring() {
            app.set_work_title(tr(if sh.verifying.load(Relaxed) { "Conferindo cada arquivo" } else { "Salvando" }));
        }
        refresh_bar(&app, &st);
    });
}

fn begin(app: &App, st: &St, total: u64) -> Arc<Shared> {
    let sh = Arc::new(Shared { total: AtomicU64::new(total), started: Mutex::new(Some(Instant::now())), ..Default::default() });
    st.borrow_mut().shared = sh.clone();
    app.set_work_part(0.0);
    app.set_code("".into());
    app.set_noted(false);
    go(app, "trabalho");
    start_timer(app, st);
    sh
}

/// Roda `work` em outra thread e entrega o resultado de volta na thread da tela.
fn spawn<T: Send + 'static>(app: &App, work: impl FnOnce() -> Result<T> + Send + 'static, done: impl FnOnce(&App, Result<T>) + 'static) {
    let weak = app.as_weak();
    // O callback guarda Rc, que nao pode trocar de thread: fica na tela e so o resultado viaja.
    let slot: Arc<Mutex<Option<Result<T>>>> = Default::default();
    let s2 = slot.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!("erro inesperado no Intacto")));
        *s2.lock().unwrap() = Some(r);
    });
    let t = Rc::new(Timer::default());
    let (t2, mut done) = (t.clone(), Some(done));
    t.start(TimerMode::Repeated, Duration::from_millis(60), move || {
        let Some(r) = slot.lock().unwrap().take() else { return };
        t2.stop();
        if let (Some(app), Some(done)) = (weak.upgrade(), done.take()) {
            done(&app, r);
        }
    });
}

fn run_backup(app: &App, st: &St) {
    let (items, roots, cat, programs, games, dest) = {
        let s = st.borrow();
        (selected(&s), s.roots.clone(), s.cat.clone(), s.programs.clone(), s.games.clone(), s.dest.clone().unwrap())
    };
    let pw = zeroize::Zeroizing::new(app.get_pw().to_string());
    app.set_pw("".into());
    app.set_pw2("".into());
    let sh = begin(app, st, items.iter().map(|i| i.bytes).sum::<u64>() * 2);
    let dir = dest.join(format!("{PREFIX}{}", win::local_stamp()));
    let st = st.clone();
    spawn(app, move || {
        fs::create_dir(&dir)?; // pasta sempre nova: se der errado, e so ela que apagamos
        let run = || -> Result<(Manifest, String)> {
            let (v, code) = Vault::create(&dir, &pw)?;
            let tick = |n: &str, b: u64| {
                sh.tick(n, b);
            };
            let pr = Progress { tick: &tick, cancel: &sh.cancel };
            backup::backup(&v, &items, &roots, &cat, programs, games, &pr)?;
            sh.current.lock().unwrap().clear();
            sh.verifying.store(true, Relaxed);
            Ok((backup::verify(&v, &pr)?, code))
        };
        let r = run();
        if r.is_err() {
            let _ = fs::remove_dir_all(&dir);
        }
        r.map(|(m, c)| (m, c, dir))
    }, move |app, r| {
        st.borrow().timer.stop();
        match r {
            Ok((m, code, dir)) => {
                let files: u64 = m.saved.iter().map(|s| s.files).sum();
                let bytes: u64 = m.saved.iter().map(|s| s.bytes).sum();
                app.set_done_title(tr("Está tudo salvo e conferido"));
                app.set_done_body(tr(format!("{files} arquivos, {}. Se for pendrive ou HD externo, desconecte antes de formatar.", size(bytes))));
                let half: Vec<&str> = code.split('-').collect();
                app.set_code_two_lines(half.chunks(3).map(|c| c.join("-")).collect::<Vec<_>>().join("\n").into());
                app.set_code(code.into());
                let probs = m.saved.iter().filter(|s| !s.problems.is_empty()).map(|s| notice(format!("{}: {}", s.item.name, if s.problems.len() == 1 { "1 aviso".into() } else { format!("{} avisos", s.problems.len()) }), names_lines(&s.problems), 1));
                app.set_notices(model(probs.collect()));
                st.borrow_mut().dest = Some(dir);
                go(app, "pronto");
            }
            Err(e) => fail(app, e, "Nada foi alterado no seu PC, e o backup pela metade foi apagado."),
        }
        refresh_bar(app, &st.borrow());
    });
}

fn names_lines(v: &[String]) -> String {
    let mut s = v[..v.len().min(6)].join("\n");
    if v.len() > 6 {
        s += &format!("\ne mais {}", v.len() - 6);
    }
    s
}

fn fail(app: &App, e: anyhow::Error, after: &str) {
    let msg = format!("{e:#}");
    app.set_done_title(tr(if msg.ends_with("cancelado") { "Cancelado" } else { "Não deu para terminar" }));
    app.set_done_body(tr(after));
    app.set_notices(model(if msg.ends_with("cancelado") { vec![] } else { vec![notice("O que aconteceu", troca::sentence(&i18n::t(&msg)), 1)] }));
    go(app, "erro");
}

fn run_restore(app: &App, st: &St) {
    let (vault, saved, roots) = {
        let s = st.borrow();
        let (v, m) = s.vault.as_ref().unwrap();
        let ids: Vec<String> = selected(&s).into_iter().map(|i| i.id).collect();
        // Mesma ordem da barra na tela.
        let saved: Vec<_> = ids.iter().filter_map(|id| m.saved.iter().find(|x| x.item.id == *id).cloned()).collect();
        (v.clone(), saved, s.roots.clone())
    };
    app.set_work_title(tr("Colocando de volta"));
    let sh = begin(app, st, saved.iter().map(|s| s.bytes).sum());
    let st = st.clone();
    spawn(app, move || {
        let tick = |n: &str, b: u64| {
            sh.tick(n, b);
        };
        let pr = Progress { tick: &tick, cancel: &sh.cancel };
        let mut out = vec![];
        for s in &saved {
            if sh.cancel.load(Relaxed) { break }
            out.push((s.item.name.clone(), restore::restore_item(&vault, s, &roots, &pr)));
        }
        Ok((out, sh.cancel.load(Relaxed)))
    }, move |app, r| {
        st.borrow().timer.stop();
        match r {
            Ok((out, cancelled)) => {
                let bad = out.iter().filter(|x| x.1.is_err()).count();
                let files: u64 = out.iter().filter_map(|x| x.1.as_ref().ok()).map(|r| r.files + r.same).sum();
                app.set_done_title(tr(if cancelled { "Parou no meio" } else if bad > 0 { "Voltou, mas faltou coisa" } else { "Tudo de volta no lugar" }));
                app.set_done_body(tr(format!("{files} arquivos no lugar. Abra os apps e confira os logins. Guarde o backup até ter certeza.")));
                let mut n = vec![];
                for (name, r) in &out {
                    match r {
                        Err(e) => n.push(notice(format!("{name} não voltou"), format!("{e:#}"), 1)),
                        Ok(r) if !r.problems.is_empty() => n.push(notice(format!("{name}: confira"), names_lines(&r.problems), 1)),
                        _ => {}
                    }
                }
                let aside: Vec<String> = out.iter().filter_map(|x| x.1.as_ref().ok()).flat_map(|r| &r.kept_aside).map(|p| p.display().to_string()).collect();
                if !aside.is_empty() {
                    n.push(notice(if aside.len() == 1 { "1 item já existia: as duas versões foram mantidas".into() } else { format!("{} itens já existiam: as duas versões foram mantidas", aside.len()) }, names_lines(&aside), 0));
                }
                app.set_notices(model(n));
                go(app, "pronto");
            }
            Err(e) => fail(app, e, "O que já existia neste Windows não foi apagado."),
        }
        refresh_bar(app, &st.borrow());
    });
}

fn backups_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX)).map(|e| e.path()).filter(|p| Vault::exists(p)).collect();
    v.sort();
    v
}

/// Aceita a propria pasta do backup ou o lugar onde ela esta (usa a mais recente).
fn find_backup(dir: &Path) -> PathBuf {
    if Vault::exists(dir) { dir.into() } else { backups_in(dir).pop().unwrap_or(dir.into()) }
}

fn main() -> Result<()> {
    intacto::pe::prepare();
    i18n::load();
    let app = App::new()?;
    let _ = slint::select_bundled_translation(if i18n::english() { "en" } else { "" });
    app.set_english(i18n::english());
    let st: St = Rc::new(RefCell::new(State {
        roots: roots(), cat: Arc::new(catalog::load()), items: vec![], on: vec![], rows: vec![], programs: vec![], games: vec![],
        dest: None, places: vec![], manual: None, folded: ["Outros apps".to_string()].into(), vault: None, shared: Default::default(), timer: Timer::default(), boot: Default::default(), make: Default::default(),
    }));
    let (boot, make) = (st.borrow().boot.clone(), st.borrow().make.clone());

    macro_rules! on {
        ($cb:ident, |$app:ident, $st:ident $(, $a:ident)*| $body:block) => {{
            let (w, s) = (app.as_weak(), st.clone());
            app.$cb(move |$($a),*| { let $app = w.unwrap(); let $st = &s; $body });
        }};
    }

    on!(on_start_backup, |app, st| {
        app.set_restoring(false);
        app.set_list_note("".into());
        app.set_scanning(true);
        app.set_blocks(model(vec![]));
        go(&app, "escolher");
        let (roots, cat, st) = (st.borrow().roots.clone(), st.borrow().cat.clone(), st.clone());
        spawn(&app, move || Ok((scan::scan(&cat, &roots), programs::list(), games::list(&roots))), move |app, r| {
            app.set_scanning(false);
            match r {
                Ok((items, p, g)) => {
                    let mut s = st.borrow_mut();
                    (s.programs, s.games, s.dest, s.manual) = (p, g, None, None);
                    set_items(&mut s, items);
                    refresh_list(app, &mut s);
                }
                Err(e) => fail(app, e, "Nada foi alterado no seu PC."),
            }
        });
    });

    on!(on_start_restore, |app, st| {
        app.set_restoring(true);
        app.set_blocks(model(vec![]));
        app.set_error("".into());
        let mut s = st.borrow_mut();
        (s.dest, s.manual, s.vault) = (None, None, None);
        refresh_places(&app, &mut s);
        go(&app, "abrir");
    });

    macro_rules! swap {
        ($cb:ident, $f:path) => {{ let (w, b) = (app.as_weak(), boot.clone()); app.$cb(move || $f(&w.unwrap(), &b)); }};
    }
    swap!(on_start_swap, troca::start_swap);
    swap!(on_start_undo, troca::start_undo);
    swap!(on_start_release, troca::start_release);
    {
        let (w, m) = (app.as_weak(), make.clone());
        app.on_start_make(move || pendrive::open(&w.unwrap(), &m));
    }

    on!(on_toggle, |app, st, i| {
        if app.get_boot() { let b = st.borrow().boot.clone(); return troca::toggle(&app, &b, i) }
        let mut s = st.borrow_mut();
        match s.rows.get(i as usize).cloned() {
            Some(Ok(n)) => s.on[n] = !s.on[n],
            Some(Err(cat)) => {
                let group: Vec<usize> = (0..s.items.len()).filter(|k| s.items[*k].category == cat).collect();
                let v = !group.iter().all(|k| s.on[*k]);
                for k in group {
                    s.on[k] = v;
                }
            }
            None => {}
        }
        refresh_list(&app, &mut s);
    });

    on!(on_fold, |app, st, i| {
        let mut s = st.borrow_mut();
        if let Some(Err(cat)) = s.rows.get(i as usize).cloned() {
            if !s.folded.remove(&cat) {
                s.folded.insert(cat);
            }
            refresh_list(&app, &mut s);
        }
    });

    on!(on_add_folder, |app, st| {
        let Some(dir) = pick("Pasta para levar") else { return };
        let mut s = st.borrow_mut();
        // Toda escolha tem resposta no topo da lista: ninguem pode achar que salvou o que nao vai.
        let (note, ok) = add_folder(&mut s, &dir);
        app.set_list_note(tr(note));
        app.set_list_note_ok(ok);
        app.set_list_top(app.get_list_top() + 1);
        refresh_list(&app, &mut s);
    });

    on!(on_pick_folder, |app, st| {
        if app.get_making() { let m = st.borrow().make.clone(); return pendrive::pick(&app, &m) }
        let title = if app.get_restoring() { "Pasta do backup" } else { "Onde guardar o backup" };
        let Some(dir) = pick(title) else { return };
        let mut s = st.borrow_mut();
        let dir = if app.get_restoring() { find_backup(&dir) } else { dir };
        (s.dest, s.manual) = (Some(dir.clone()), Some(dir));
        app.set_error("".into());
        refresh_places(&app, &mut s);
    });

    on!(on_choose_place, |app, st, i| {
        if app.get_boot() { let b = st.borrow().boot.clone(); return troca::choose(&app, &b, i) }
        if app.get_making() { let m = st.borrow().make.clone(); return pendrive::choose(&app, &m, i) }
        let mut s = st.borrow_mut();
        s.dest = s.places.get(i as usize).filter(|p| p.1.enabled).map(|p| p.0.clone());
        app.set_error("".into());
        refresh_places(&app, &mut s);
    });

    on!(on_refresh, |app, st| {
        if app.get_boot() { let b = st.borrow().boot.clone(); return troca::refresh_isos(&app, &b) }
        if app.get_making() { let m = st.borrow().make.clone(); return pendrive::refresh(&app, &m) }
        if app.get_page() == "conferir" { review(&app, &st.borrow()) } else { refresh_places(&app, &mut st.borrow_mut()) }
    });

    on!(on_next, |app, st| {
        if app.get_boot() { let b = st.borrow().boot.clone(); return troca::next(&app, &b) }
        if app.get_making() { let m = st.borrow().make.clone(); return pendrive::next(&app, &m) }
        match app.get_page().as_str() {
            "escolher" => { review(&app, &st.borrow()); go(&app, "conferir"); }
            "conferir" => {
                app.set_error("".into());
                refresh_places(&app, &mut st.borrow_mut());
                go(&app, "destino");
            }
            "destino" => {
                refresh_places(&app, &mut st.borrow_mut());
                if app.get_place() >= 0 { run_backup(&app, st); }
            }
            "abrir" => {
                let Some(dir) = st.borrow().dest.clone() else { return };
                let v = Vault::open(&dir, &app.get_pw()).and_then(|v| backup::open_manifest(&v).map(|m| (Arc::new(v), m)));
                match v {
                    Ok((v, m)) => {
                        app.set_pw("".into());
                        let mut s = st.borrow_mut();
                        let items = m.saved.iter().map(|x| Item { recommended: true, bytes: x.bytes, ..x.item.clone() }).collect();
                        set_items(&mut s, items);
                        s.vault = Some((v, m));
                        go(&app, "voltar");
                        refresh_list(&app, &mut s);
                    }
                    Err(e) => {
                        let m = tr(format!("{e:#}. Confira e tente de novo."));
                        let mut c = m.chars();
                        app.set_error(c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default().into());
                    }
                }
            }
            "voltar" => {
                let open = backup::open_apps(&selected(&st.borrow()));
                if open.is_empty() {
                    run_restore(&app, st);
                } else {
                    app.set_notices(model(vec![notice(format!("Feche estes apps: {}", names(&open, 12)), "Feche também os que ficam perto do relógio. Depois volte e tente de novo.", 1)]));
                    app.set_done_title(tr("Feche os apps primeiro"));
                    app.set_done_body(tr("Um app aberto impede que o perfil dele seja trocado. Nada foi alterado ainda."));
                    go(&app, "erro");
                }
            }
            _ => {}
        }
    });

    on!(on_back, |app, st| {
        if app.get_boot() { let b = st.borrow().boot.clone(); return troca::back(&app, &b) }
        if app.get_making() { let m = st.borrow().make.clone(); return pendrive::back(&app, &m) }
        let to = match app.get_page().as_str() {
            "conferir" => "escolher",
            "destino" => "conferir",
            "voltar" => "abrir",
            "erro" if app.get_restoring() && st.borrow().vault.is_some() => "voltar",
            "erro" if !st.borrow().items.is_empty() => "escolher",
            _ => "inicio",
        };
        app.set_pw("".into());
        app.set_pw2("".into());
        go(&app, to);
        match to {
            "conferir" => review(&app, &st.borrow()),
            "escolher" | "voltar" => refresh_list(&app, &mut st.borrow_mut()),
            "abrir" => { app.set_blocks(model(vec![])); refresh_places(&app, &mut st.borrow_mut()) }
            _ => app.set_blocks(model(vec![])),
        }
    });

    on!(on_cancel, |app, st| {
        if app.get_boot() { return troca::cancel(&st.borrow().boot) }
        if app.get_making() { return pendrive::cancel(&st.borrow().make) }
        st.borrow().shared.cancel.store(true, Relaxed);
    });
    on!(on_open_folder, |_app, st| {
        if let Some(d) = &st.borrow().dest {
            let _ = std::process::Command::new("explorer").arg(d).spawn();
        }
    });
    on!(on_open_links, |_app, st| {
        if let Some(d) = &st.borrow().dest {
            let _ = std::process::Command::new("explorer").arg(d.join("reinstalar.html")).spawn();
        }
    });
    on!(on_quit, |_app, _st| { let _ = slint::quit_event_loop(); });
    on!(on_set_language, |app, _st, en| {
        i18n::remember(en);
        let _ = slint::select_bundled_translation(if i18n::english() { "en" } else { "" });
        app.set_english(i18n::english());
    });

    // Fechar a janela no meio do trabalho so cancela; a thread limpa o que comecou.
    {
        let (w, s) = (app.as_weak(), st.clone());
        app.window().on_close_requested(move || {
            if w.unwrap().get_page() == "trabalho" {
                troca::cancel(&s.borrow().boot);
                pendrive::cancel(&s.borrow().make);
                s.borrow().shared.cancel.store(true, Relaxed);
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            slint::CloseRequestResponse::HideWindow
        });
    }
    if troca::on() {
        troca::start(&app, &boot);
    } else if std::env::args().any(|a| a == pendrive::ARG) {
        pendrive::start(&app, &make);
    }
    app.run()?;
    Ok(())
}

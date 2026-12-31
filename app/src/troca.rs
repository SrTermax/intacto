//! Tela do app quando o PC liga pelo pendrive: trocar o Windows ou voltar ao anterior.
use crate::{fail, go, model, names, names_lines, notice, size, spawn, time_left, tr, App, Place, Row, Shared};
use anyhow::Result;
use intacto::{pe, swap::{self, Kept, Phase}, win};
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Boot {
    /// Cada edicao de cada ISO, ou a ISO que nao serve.
    sources: Vec<(PathBuf, Option<(pe::Source, usize)>)>,
    source: Option<(PathBuf, usize)>,
    targets: Vec<pe::Target>,
    target: Option<usize>,
    games: Vec<(Kept, bool)>,
    undoing: bool,
    releasing: bool,
    shared: Arc<Shared>,
    timer: Timer,
}
pub type St = Rc<RefCell<Boot>>;

pub fn on() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("INTACTO_TESTE_BOOT").is_some() {
        return true;
    }
    pe::active()
}

fn targets() -> Vec<pe::Target> {
    // So em desenvolvimento: mostra a tela com um disco de mentira. A troca em si recusa fora do WinPE.
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("INTACTO_TESTE_BOOT") {
        let root = PathBuf::from(d);
        let journal = swap::read_journal(&root).ok().flatten().map(|j| (j.windows, j.phase));
        let t = pe::Target { root, label: "Sistema".into(), total: 480_000_000_000, free: 206_000_000_000, windows: "Windows 10".into(), users: vec!["Ana".into()], blocked: None, journal };
        return vec![t.clone(), pe::Target { root: "D:\\".into(), label: "Dados".into(), windows: "Disco trancado".into(), users: vec![], blocked: Some("BitLocker ligado: suspenda a proteção no Windows antes".into()), journal: None, ..t }];
    }
    pe::targets()
}

/// Na abertura: liga o modo boot e ve se ha uma troca para desfazer.
pub fn start(app: &App, b: &St) {
    app.set_boot(true);
    if pe::active() {
        app.window().set_fullscreen(true);
    }
    home(app, b);
}

pub fn home(app: &App, b: &St) {
    go(app, "inicio");
    app.set_noted(false);
    let b = b.clone();
    spawn(app, || Ok(targets()), move |app, r| {
        let Ok(t) = r else { return };
        let old = t.iter().find_map(|t| t.journal.as_ref().filter(|j| j.1 != Phase::Undone).map(|j| j.1 != Phase::Done));
        app.set_can_undo(old.is_some());
        app.set_can_release(old == Some(false));
        app.set_broken(old == Some(true));
        b.borrow_mut().targets = t;
    });
}

pub fn start_swap(app: &App, b: &St) {
    { let mut s = b.borrow_mut(); (s.undoing, s.releasing) = (false, false); }
    app.set_restoring(false);
    app.set_releasing(false);
    refresh_isos(app, b);
    go(app, "t-iso");
}

pub fn start_undo(app: &App, b: &St) {
    let mut s = b.borrow_mut();
    let Some(i) = s.targets.iter().position(|t| t.journal.as_ref().is_some_and(|j| j.1 != Phase::Undone)) else { return };
    (s.undoing, s.releasing, s.target) = (true, false, Some(i));
    app.set_restoring(true);
    app.set_releasing(false);
    let (t, broken) = (&s.targets[i], app.get_broken());
    let mut n = vec![notice(format!("Volta o Windows que estava em {}", place(t)), "Com os programas, os logins e os arquivos como estavam antes da troca. Os jogos continuam no lugar.", 0)];
    if !broken {
        n.push(notice(format!("{} sai de uso", t.journal.as_ref().unwrap().0), format!("Ele não é apagado: fica guardado em {}\\{}. O que você salvou nele depois da troca fica lá dentro.", t.root.display().to_string().trim_end_matches('\\'), swap::WORK), 1));
    }
    app.set_notices(model(n));
    app.set_noted(false);
    go(app, "t-revisar");
}

pub fn start_release(app: &App, b: &St) {
    let mut s = b.borrow_mut();
    let Some(i) = s.targets.iter().position(|t| t.journal.as_ref().is_some_and(|j| j.1 == Phase::Done)) else { return };
    (s.undoing, s.releasing, s.target) = (false, true, Some(i));
    app.set_restoring(true);
    app.set_releasing(true);
    let t = &s.targets[i];
    let who = pe::kept_users(&t.root);
    app.set_notices(model(vec![
        notice("Não dá para voltar atrás", if who.is_empty() { "Somem o Windows anterior e tudo que estava nas pastas dele.".to_string() } else { format!("Somem o Windows anterior, os programas e os arquivos de {}: área de trabalho, documentos, downloads.", names(&who, 6)) }, 1),
        notice(format!("Só apague depois de usar o {} e conferir tudo", t.journal.as_ref().unwrap().0), "Confira se os jogos abrem e se seus arquivos e logins voltaram do backup.", 1),
        notice(format!("Libera espaço em {}", place(t)), "O Windows novo e os jogos que ficaram no lugar não mudam.", 0),
    ]));
    app.set_noted(false);
    go(app, "t-revisar");
}

fn place(t: &pe::Target) -> String {
    let l = t.root.display().to_string();
    let l = l.trim_end_matches('\\');
    if t.label.is_empty() { format!("{} ({l})", tr("Disco")) } else { format!("{} ({l})", t.label) }
}

/// Chamado a cada 2 s na tela das ISOs: pendrive conectado depois aparece sozinho.
pub fn refresh_isos(app: &App, b: &St) {
    let mut s = b.borrow_mut();
    let drives = win::drives();
    let (mut rows, mut list) = (vec![], vec![]);
    for (p, r) in pe::isos() {
        let d = drives.iter().find(|d| p.starts_with(&d.root));
        let tag = d.map_or(String::new(), |d| if d.removable { "Pendrive".into() } else if d.usb { "HD externo".into() } else { "Disco do PC".into() });
        let file = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let row = |title: &str, detail: String, ok: bool| Place { title: title.into(), detail: tr(detail), tag: tr(&tag), used: -1.0, need: 0.0, enabled: ok, warn: !ok };
        match r {
            Ok(src) => for (i, e) in src.install.editions.iter().enumerate() {
                rows.push(row(&e.name, format!("{file}, versão {}", e.build), true));
                list.push((p.clone(), Some((src.clone(), i))));
            },
            Err(e) => {
                rows.push(row(&file, sentence(&format!("{e:#}")), false));
                list.push((p, None));
            }
        }
    }
    let mut both: Vec<_> = rows.into_iter().zip(list).collect();
    both.sort_by_key(|x| !x.0.enabled);
    let (rows, list): (Vec<Place>, Vec<_>) = both.into_iter().unzip();
    let find = |s: &Boot| s.sources.iter().position(|(p, x)| x.as_ref().is_some_and(|x| Some((p.clone(), x.1)) == s.source)).map_or(-1, |n| n as i32);
    s.sources = list;
    if find(&s) < 0 {
        // So escolhe sozinho quando nao ha duvida.
        let mut ok = s.sources.iter().filter_map(|(p, x)| x.as_ref().map(|x| (p.clone(), x.1)));
        s.source = match (ok.next(), ok.next()) { (Some(x), None) => Some(x), _ => None };
    }
    use slint::Model;
    if app.get_places().iter().collect::<Vec<_>>() != rows {
        app.set_places(model(rows));
    }
    app.set_place(find(&s));
}

pub fn sentence(m: &str) -> String {
    let mut c = m.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub fn choose(app: &App, b: &St, i: i32) {
    let mut s = b.borrow_mut();
    if app.get_page() == "t-iso" {
        s.source = s.sources.get(i as usize).and_then(|(p, x)| x.as_ref().map(|x| (p.clone(), x.1)));
        app.set_place(if s.source.is_some() { i } else { -1 });
    } else {
        s.target = s.targets.get(i as usize).filter(|t| t.blocked.is_none()).map(|_| i as usize);
        app.set_place(s.target.map_or(-1, |n| n as i32));
    }
}

fn chosen(s: &Boot) -> Option<(pe::Source, usize)> {
    s.sources.iter().find(|(p, x)| x.as_ref().is_some_and(|x| Some((p.clone(), x.1)) == s.source)).and_then(|x| x.1.clone())
}

fn show_targets(app: &App, b: &St) {
    app.set_places(model(vec![]));
    app.set_place(-1);
    app.set_scanning(true);
    go(app, "t-disco");
    let b = b.clone();
    spawn(app, || Ok(targets()), move |app, r| {
        app.set_scanning(false);
        let mut s = b.borrow_mut();
        s.targets = r.unwrap_or_default();
        let need = chosen(&s).map_or(0, |(x, i)| x.install.image_bytes + x.install.editions[i].bytes + 4_000_000_000);
        for t in &mut s.targets {
            if t.blocked.is_none() {
                t.blocked = match &t.journal {
                    Some((_, Phase::Undone)) | None if t.free < need => Some(format!("Faltam {} livres neste disco", size(need - t.free))),
                    Some((_, Phase::Undone)) | None => None,
                    Some((_, Phase::Done)) => Some("Ainda guarda o Windows anterior de outra troca".into()),
                    Some(_) => Some("Tem uma troca interrompida: volte ao início e desfaça".into()),
                };
            }
        }
        let rows: Vec<Place> = s.targets.iter().map(|t| Place {
            title: tr(if t.users.is_empty() { t.windows.clone() } else { format!("{} de {}", t.windows, names(&t.users, 3)) }),
            tag: place(t).into(),
            detail: tr(t.blocked.clone().unwrap_or_else(|| format!("{} livres de {}. O Windows novo ocupa até {}", size(t.free), size(t.total), size(need)))),
            used: if t.total == 0 { -1.0 } else { ((t.total - t.free) as f64 / t.total as f64) as f32 },
            need: (need as f64 / t.total.max(1) as f64) as f32, enabled: t.blocked.is_none(), warn: t.blocked.is_some(),
        }).collect();
        let ok: Vec<usize> = (0..s.targets.len()).filter(|i| s.targets[*i].blocked.is_none()).collect();
        s.target = if ok.len() == 1 { Some(ok[0]) } else { None };
        app.set_places(model(rows));
        app.set_place(s.target.map_or(-1, |n| n as i32));
    });
}

fn show_games(app: &App, b: &St) {
    let Some(root) = b.borrow().target.map(|i| b.borrow().targets[i].root.clone()) else { return };
    app.set_rows(model(vec![]));
    app.set_scanning(true);
    go(app, "t-jogos");
    let b = b.clone();
    spawn(app, move || Ok(swap::find_games(&root)), move |app, r| {
        app.set_scanning(false);
        b.borrow_mut().games = r.unwrap_or_default().into_iter().map(|k| { let on = k.game; (k, on) }).collect();
        rows(app, &b.borrow());
    });
}

fn rows(app: &App, s: &Boot) {
    app.set_rows(model(s.games.iter().map(|(k, on)| Row {
        id: k.rel.as_str().into(), name: tr(&k.name), size: size(k.bytes).into(), checked: *on,
        note: if k.game { k.rel.as_str().into() } else { tr(format!("{}: programa grande, pode precisar reinstalar mesmo assim", k.rel)) }, ..Default::default()
    }).collect()));
}

pub fn toggle(app: &App, b: &St, i: i32) {
    let mut s = b.borrow_mut();
    if let Some(x) = s.games.get_mut(i as usize) {
        x.1 = !x.1;
        use slint::Model;
        let m = app.get_rows();
        if let Some(mut r) = m.row_data(i as usize) {
            r.checked = x.1;
            m.set_row_data(i as usize, r);
        }
    }
}

fn show_review(app: &App, b: &St) {
    let s = b.borrow();
    let (Some((src, ed)), Some(t)) = (chosen(&s), s.target.map(|i| &s.targets[i])) else { return };
    let mut n = vec![];
    let backups: Vec<PathBuf> = win::drives().iter().flat_map(|d| crate::backups_in(std::path::Path::new(&d.root))).collect();
    if backups.is_empty() {
        n.push(notice("Nenhum backup do Intacto encontrado", "Seus logins e históricos só podem ser copiados com o Windows ligado. Para levá-los: reinicie sem o pendrive, abra o Intacto, salve este PC e volte aqui.", 1));
    }
    if src.custom {
        n.push(notice("Esta ISO foi configurada por quem a fez", "Ela pode criar o usuário e mudar ajustes sozinha no primeiro início.", 1));
    }
    n.push(notice(format!("Entra {} em {}", src.install.editions[ed].name, place(t)), if backups.is_empty() { "Os programas precisam ser instalados de novo." } else { "Os programas precisam ser instalados de novo. A lista com os links está no seu backup." }, 0));
    let keep: Vec<String> = s.games.iter().filter(|x| x.1).map(|x| x.0.name.clone()).collect();
    let bytes: u64 = s.games.iter().filter(|x| x.1).map(|x| x.0.bytes).sum();
    if !keep.is_empty() {
        n.push(notice(format!("Ficam no lugar: {} ({})", names(&keep, 8), size(bytes)), "Pastas suas fora do Windows, na raiz do disco, também ficam onde estão.", 2));
    }
    n.push(notice(format!("O {} atual fica guardado, não é apagado", t.windows), "Se um passo falhar, o Intacto desfaz sozinho. Se faltar luz ou você se arrepender, ligue de novo por este pendrive e escolha voltar.", 2));
    app.set_notices(model(n));
    app.set_noted(false);
    drop(s);
    go(app, "t-revisar");
}

pub fn next(app: &App, b: &St) {
    match app.get_page().as_str() {
        "t-iso" if b.borrow().source.is_some() => show_targets(app, b),
        "t-disco" if b.borrow().target.is_some() => show_games(app, b),
        "t-jogos" => show_review(app, b),
        "t-revisar" if app.get_noted() => run(app, b),
        _ => {}
    }
}

pub fn back(app: &App, b: &St) {
    match app.get_page().as_str() {
        "t-disco" => { app.set_scanning(false); app.set_places(model(vec![])); refresh_isos(app, b); go(app, "t-iso") }
        "t-jogos" => show_targets(app, b),
        "t-revisar" if !b.borrow().undoing && !b.borrow().releasing => { rows(app, &b.borrow()); go(app, "t-jogos") }
        _ => home(app, b),
    }
}

pub fn cancel(b: &St) {
    b.borrow().shared.cancel.store(true, Relaxed);
}

/// Quanto do total cada fase ocupa: (inicio, tamanho), em milesimos.
fn span(p: Phase, copying: bool) -> (f32, f32) {
    match p {
        Phase::Moving if copying => (0.0, 250.0),
        Phase::Moving => (250.0, 0.0),
        Phase::Applying => (250.0, 700.0),
        Phase::Returning | Phase::Undoing => (950.0, 0.0),
        _ => (980.0, 0.0),
    }
}

fn title(p: Phase, started: bool) -> &'static str {
    match p {
        Phase::Moving if !started => "Copiando o Windows novo",
        Phase::Moving => "Guardando o Windows atual",
        Phase::Applying => "Instalando o Windows novo",
        Phase::Returning => "Colocando os jogos no lugar",
        Phase::Undoing | Phase::Undone => "Trazendo o Windows anterior de volta",
        _ => "Preparando para ligar",
    }
}

fn run(app: &App, b: &St) {
    let (undoing, releasing, target, src, keep) = {
        let s = b.borrow();
        let Some(t) = s.target.map(|i| s.targets[i].root.clone()) else { return };
        (s.undoing, s.releasing, t, chosen(&s), s.games.iter().filter(|x| x.1).map(|x| x.0.rel.clone()).collect::<Vec<_>>())
    };
    let sh = Arc::new(Shared { total: AtomicU64::new(1000), started: Mutex::new(Some(Instant::now())), ..Default::default() });
    b.borrow_mut().shared = sh.clone();
    app.set_work_part(0.0);
    app.set_work_item("".into());
    app.set_can_cancel(!undoing && !releasing);
    app.set_code("".into());
    go(app, "trabalho");
    {
        let (weak, sh) = (app.as_weak(), sh.clone());
        b.borrow().timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
            let app = weak.unwrap();
            let part = sh.done.load(Relaxed) as f32 / 1000.0;
            let t = sh.current.lock().unwrap().clone();
            let stop = sh.cancel.load(Relaxed);
            app.set_can_cancel(!stop && !undoing && !releasing && part < 0.95);
            app.set_work_title(tr(if stop && !t.starts_with("Trazendo") { "Parando" } else { t.as_str() }));
            app.set_work_part(part.min(0.99));
            app.set_work_left(tr(if stop || undoing || releasing { String::new() } else { time_left(&sh, part) }));
        });
    }
    let b = b.clone();
    let edition = src.as_ref().map(|(s, i)| s.install.editions[*i].name.clone()).unwrap_or_default();
    spawn(app, move || -> Result<swap::Outcome> {
        let begun = std::sync::atomic::AtomicBool::new(false);
        let on = |p: Phase, f: f32| {
            if p == Phase::Moving && f == 0.0 { begun.store(true, Relaxed) }
            let started = begun.load(Relaxed);
            let (a, n) = span(p, !started);
            sh.done.store((a + n * f) as u64, Relaxed);
            *sh.current.lock().unwrap() = title(p, started).into();
        };
        *sh.current.lock().unwrap() = title(if undoing { Phase::Undoing } else { Phase::Moving }, false).into();
        if releasing {
            *sh.current.lock().unwrap() = "Apagando o Windows anterior".into();
            return pe::release_windows(&target).map(|_| Default::default());
        }
        if undoing {
            return pe::undo_windows(&target, &on).map(|_| Default::default());
        }
        let (s, i) = src.unwrap();
        pe::swap_windows(&target, &s, &s.install.editions[i], keep, &sh.cancel, &on)
    }, move |app, r| {
        b.borrow().timer.stop();
        match r {
            Ok(o) => {
                app.set_done_title(tr(if releasing { "O Windows anterior foi apagado".into() } else if undoing { "O Windows anterior está de volta".into() } else { format!("{edition} instalado", edition = edition.as_str()) }));
                app.set_done_body(tr(if releasing || undoing { "Tire o pendrive e reinicie." } else { "Tire o pendrive e reinicie. No Windows novo, conecte o pendrive de volta, abra o Intacto e traga suas coisas." }));
                app.set_notices(model(if o.warnings.is_empty() { vec![] } else { vec![notice("Confira", names_lines(&o.warnings.iter().map(|w| sentence(w)).collect::<Vec<_>>()), 1)] }));
                go(app, "pronto");
            }
            Err(e) => {
                fail(app, e, if releasing { "O Windows novo e os jogos não mudaram. O que faltou apagar continua guardado." } else if undoing { "Nada foi apagado. Ligue de novo pelo pendrive e tente outra vez." } else { "Seu Windows e seus arquivos continuam no disco." });
            }
        }
    });
}

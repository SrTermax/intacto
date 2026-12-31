//! Telas do "Criar pendrive de boot". Roda numa janela separada, aberta como administrador.
use crate::{fail, go, model, names, notice, size, spawn, time_left, tr, troca::sentence, App, Place, Shared};
use anyhow::{bail, Result};
use intacto::{pe, stick::{self, Step, Stick}};
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const ARG: &str = "--criar-pendrive";

#[derive(Default)]
pub struct Make {
    isos: Vec<(PathBuf, u64, Place)>,
    iso: Option<PathBuf>,
    manual: Option<PathBuf>,
    sticks: Vec<Stick>,
    stick: Option<Stick>,
    shared: Arc<Shared>,
    timer: Timer,
}
pub type St = Rc<RefCell<Make>>;

pub fn open(app: &App, _: &St) {
    if stick::elevate(ARG).unwrap_or(false) {
        let _ = slint::quit_event_loop();
    } else {
        fail(app, anyhow::anyhow!("o Windows não deu permissão de administrador"), "Só com ela dá para preparar um pendrive. Nada foi alterado.");
    }
}

pub fn start(app: &App, m: &St) {
    app.set_making(true);
    show_isos(app, m);
}

fn show_isos(app: &App, m: &St) {
    app.set_list_title(tr("Qual Windows vai no pendrive"));
    app.set_list_body(tr("A ISO precisa estar em um disco do PC, porque o pendrive vai ser apagado."));
    app.set_list_none(tr("Nenhuma ISO do Windows encontrada"));
    app.set_list_none_body(tr("Baixe a ISO no site da Microsoft ou escolha o arquivo."));
    app.set_places(model(vec![]));
    go(app, "p-iso");
    refresh(app, m);
}

fn show_sticks(app: &App, m: &St) {
    app.set_list_title(tr("Qual pendrive usar"));
    app.set_list_body(tr("Tudo que está nele vai ser apagado."));
    app.set_list_none(tr("Nenhum pendrive conectado"));
    app.set_list_none_body(tr("Conecte um de 8 GB ou mais. Ele aparece aqui sozinho."));
    app.set_places(model(vec![]));
    go(app, "p-disco");
    refresh(app, m);
}

pub fn refresh(app: &App, m: &St) {
    let mut s = m.borrow_mut();
    let (rows, at): (Vec<Place>, _) = if app.get_page() == "p-iso" {
        let mut found = pe::isos();
        if let Some(p) = &s.manual {
            found.retain(|x| x.0 != *p);
            found.insert(0, (p.clone(), pe::source(p)));
        }
        let sticks = stick::list();
        s.isos = found.into_iter().map(|(p, r)| {
            let bytes = std::fs::metadata(&p).map_or(0, |m| m.len());
            let file: String = p.file_name().unwrap_or_default().to_string_lossy().into();
            let on_stick = sticks.iter().any(|k| stick::holds(k, &p));
            let (title, detail, ok) = match r {
                Err(e) => (file, sentence(&format!("{e:#}")), false),
                Ok(_) if on_stick => (file, "Está em um pendrive: copie para um disco do PC antes".into(), false),
                Ok(x) => (names(&x.install.editions.iter().map(|e| e.name.clone()).collect::<Vec<_>>(), 2), format!("{}, {}", p.display(), size(bytes)), true),
            };
            (p, bytes, Place { title: tr(title), tag: "".into(), detail: tr(detail), used: -1.0, need: 0.0, enabled: ok, warn: !ok })
        }).collect();
        s.isos.sort_by_key(|x| !x.2.enabled);
        if !s.isos.iter().any(|x| x.2.enabled && Some(&x.0) == s.iso.as_ref()) {
            let mut ok = s.isos.iter().filter(|x| x.2.enabled);
            s.iso = match (ok.next(), ok.next()) { (Some(x), None) => Some(x.0.clone()), _ => None };
        }
        (s.isos.iter().map(|x| x.2.clone()).collect(), s.iso.as_ref().and_then(|i| s.isos.iter().position(|x| x.0 == *i)))
    } else {
        let need = stick::need(s.isos.iter().find(|x| Some(&x.0) == s.iso.as_ref()).map_or(0, |x| x.1));
        s.sticks = stick::list();
        if !s.sticks.iter().any(|x| Some(x) == s.stick.as_ref()) { s.stick = None } // nunca escolhe sozinho o que vai apagar
        (s.sticks.iter().map(|k| {
            let small = k.bytes < need;
            Place {
                title: format!("{} ({})", if k.labels.is_empty() { tr("Pendrive").into() } else { k.labels.join(" + ") }, k.roots.iter().map(|r| r.trim_end_matches('\\')).collect::<Vec<_>>().join(" ")).into(),
                tag: size(k.bytes).into(),
                detail: tr(if small { format!("Pequeno demais: precisa de {}", size(need)) } else if k.used > 50_000_000 { format!("{} em uso, vão ser apagados", size(k.used)) } else { "Vazio".into() }),
                used: (k.used as f64 / k.bytes.max(1) as f64) as f32, need: 0.0, enabled: !small, warn: true,
            }
        }).collect(), s.stick.as_ref().and_then(|k| s.sticks.iter().position(|x| x == k)))
    };
    use slint::Model;
    if app.get_places().iter().collect::<Vec<_>>() != rows {
        app.set_places(model(rows));
    }
    app.set_place(at.map_or(-1, |n| n as i32));
}

pub fn choose(app: &App, m: &St, i: i32) {
    {
        let mut s = m.borrow_mut();
        if app.get_page() == "p-iso" { s.iso = s.isos.get(i as usize).filter(|x| x.2.enabled).map(|x| x.0.clone()) } else { s.stick = s.sticks.get(i as usize).cloned() }
    }
    refresh(app, m);
}

pub fn pick(app: &App, m: &St) {
    let Some(p) = rfd::FileDialog::new().set_title("ISO do Windows").add_filter("ISO", &["iso"]).pick_file() else { return };
    { let mut s = m.borrow_mut(); (s.iso, s.manual) = (Some(p.clone()), Some(p)); }
    refresh(app, m);
}

pub fn next(app: &App, m: &St) {
    match app.get_page().as_str() {
        "p-iso" if m.borrow().iso.is_some() => show_sticks(app, m),
        "p-disco" => {
            let s = m.borrow();
            let (Some(k), Some(iso)) = (&s.stick, &s.iso) else { return };
            let inside = stick::contents(k);
            let mut n = vec![];
            if !inside.is_empty() {
                n.push(notice(format!("Vai ser apagado: {}", names(&inside, 12)), format!("São {} no pendrive de {}. Não dá para recuperar depois.", size(k.used), size(k.bytes)), 1));
            }
            n.push(notice("O que o pendrive vai ter", format!("O boot do Intacto, o app e {}. O espaço que sobrar serve para o seu backup e outras ISOs do Windows.", iso.file_name().unwrap_or_default().to_string_lossy()), 0));
            app.set_notices(model(n));
            app.set_noted(false);
            go(app, "p-revisar");
        }
        "p-revisar" if app.get_noted() => run(app, m),
        _ => {}
    }
}

pub fn back(app: &App, m: &St) {
    match app.get_page().as_str() {
        "p-iso" => { app.set_making(false); go(app, "inicio") }
        "p-disco" => show_isos(app, m),
        _ => show_sticks(app, m),
    }
}

pub fn cancel(m: &St) {
    m.borrow().shared.cancel.store(true, Relaxed);
}

fn run(app: &App, m: &St) {
    let (Some(k), Some(iso)) = (m.borrow().stick.clone(), m.borrow().iso.clone()) else { return };
    let sh = Arc::new(Shared { total: AtomicU64::new(1000), started: Mutex::new(Some(Instant::now())), ..Default::default() });
    m.borrow_mut().shared = sh.clone();
    app.set_work_part(0.0);
    app.set_work_item("".into());
    app.set_code("".into());
    app.set_can_cancel(true);
    go(app, "trabalho");
    {
        let (weak, sh) = (app.as_weak(), sh.clone());
        m.borrow().timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
            let app = weak.unwrap();
            let part = sh.done.load(Relaxed) as f32 / 1000.0;
            let stop = sh.cancel.load(Relaxed);
            app.set_can_cancel(!stop);
            app.set_work_title(tr(if stop { "Parando".to_string() } else { sh.current.lock().unwrap().clone() }));
            app.set_work_part(part.min(0.99));
            app.set_work_left(tr(if stop { String::new() } else { time_left(&sh, part) }));
        });
    }
    let (m, erased) = (m.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let e2 = erased.clone();
    spawn(app, move || -> Result<()> {
        let on = |s: Step, f: f32| -> Result<()> {
            let (t, a, n) = match s {
                Step::Preparing => ("Preparando o boot", 0.0, 50.0),
                Step::Erasing => { e2.store(true, Relaxed); ("Apagando o pendrive", 50.0, 0.0) }
                Step::Copying => ("Copiando para o pendrive", 60.0, 640.0),
                Step::Checking => ("Conferindo o pendrive", 700.0, 290.0),
            };
            *sh.current.lock().unwrap() = t.into();
            sh.done.store((a + n * f) as u64, Relaxed);
            if sh.cancel.load(Relaxed) { bail!("cancelado") }
            Ok(())
        };
        stick::create(&k, &iso, &std::env::current_exe()?, &on)
    }, move |app, r| {
        m.borrow().timer.stop();
        match r {
            Ok(()) => {
                app.set_done_title(tr("Seu pendrive está pronto"));
                app.set_done_body(tr("1. Neste Windows, abra o Intacto e salve este PC.\n2. Reinicie e escolha o pendrive no menu de boot (F8, F11 ou F12 ao ligar, depende da placa).\n3. Siga as telas para trocar o Windows."));
                app.set_notices(model(vec![]));
                go(app, "pronto");
            }
            Err(e) => fail(app, e, if erased.load(Relaxed) { "O pendrive foi apagado e ficou incompleto. Crie de novo antes de usar." } else { "O pendrive não foi apagado." }),
        }
    });
}

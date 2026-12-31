//! Descobre o que existe neste PC e quanto pesa. So leitura.
use crate::catalog::{Catalog, Item, Source};
use crate::roots::Roots;
use crate::secrets;
use anyhow::Result;
use rayon::prelude::*;
use std::fs::{self, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Historico e favoritos: o que da para levar de navegador com protecao App-Bound.
const CHROMIUM_OPEN: &[&str] = &["History", "Bookmarks", "Favicons", "Top Sites", "Shortcuts"];
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x4_0000;
const RECALL_ON_DATA: u32 = 0x40_0000;

pub enum Entry<'a> {
    Dir(&'a str),
    File(&'a str, &'a Path, &'a Metadata),
    /// Arquivo que so existe na nuvem (OneDrive "liberar espaco").
    CloudOnly(&'a Path),
    /// Pasta deixada de fora por regra.
    Excluded(&'a Path),
    Error(&'a Path, String),
}

fn has(list: &[String], name: &str) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(name))
}

/// Percorre uma origem. `rel` usa '/' e e "" quando a origem e um arquivo so.
/// Atalhos de pasta (junction/symlink) nao sao seguidos.
pub fn walk(base: &Path, src: &Source, skip: Option<&Path>, f: &mut dyn FnMut(Entry) -> Result<()>) -> Result<()> {
    let md = match fs::symlink_metadata(base) {
        Ok(m) => m,
        Err(_) => return Ok(()),
    };
    if md.is_file() {
        return f(Entry::File("", base, &md));
    }
    if md.is_dir() { walk_dir(base, "", src, skip, 0, f) } else { Ok(()) }
}

fn walk_dir(dir: &Path, rel: &str, src: &Source, skip: Option<&Path>, depth: usize, f: &mut dyn FnMut(Entry) -> Result<()>) -> Result<()> {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return f(Entry::Error(dir, e.to_string())),
    };
    for e in rd {
        let e = match e {
            Ok(e) => e,
            Err(e) => {
                f(Entry::Error(dir, e.to_string()))?;
                continue;
            }
        };
        let path = e.path();
        let os = e.file_name();
        let Some(name) = os.to_str() else {
            f(Entry::Error(&path, "nome de arquivo inválido".into()))?;
            continue;
        };
        let md = match e.metadata() {
            Ok(m) => m,
            Err(e) => {
                f(Entry::Error(&path, e.to_string()))?;
                continue;
            }
        };
        if md.is_symlink() {
            continue;
        }
        let r = if rel.is_empty() { name.to_string() } else { format!("{rel}/{name}") };
        if md.is_dir() {
            if skip.is_some_and(|s| s == path) {
                continue;
            }
            if has(&src.exclude, name) {
                f(Entry::Excluded(&path))?;
                continue;
            }
            // Com filtro "only", os arquivos ficam em <perfil>/<nome>: nao precisa descer mais.
            if !src.only.is_empty() && depth >= 1 {
                continue;
            }
            f(Entry::Dir(&r))?;
            walk_dir(&path, &r, src, skip, depth + 1, f)?;
        } else if src.only.is_empty() || has(&src.only, name) {
            if md.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA) != 0 {
                f(Entry::CloudOnly(&path))?;
            } else {
                f(Entry::File(&r, &path, &md))?;
            }
        }
    }
    Ok(())
}

pub fn measure(item: &mut Item, roots: &Roots) {
    let (mut bytes, mut files) = (0, 0);
    for s in &item.sources {
        if let Ok(p) = roots.resolve(&s.root, &s.path) {
            let _ = walk(&p, s, None, &mut |e| {
                if let Entry::File(_, _, m) = e {
                    bytes += m.len();
                    files += 1;
                }
                Ok(())
            });
        }
    }
    item.bytes = bytes;
    item.files = files;
}

fn src(root: &str, path: &str, exclude: &[String]) -> Source {
    Source { root: root.into(), path: path.into(), exclude: exclude.to_vec(), only: vec![] }
}

pub fn scan(cat: &Catalog, roots: &Roots) -> Vec<Item> {
    let mut items = vec![];
    let no_modules = vec!["node_modules".to_string()];

    for (id, name, root) in &cat.personal {
        items.push(Item {
            id: id.clone(), name: name.clone(), category: "Arquivos pessoais".into(),
            merge: true, recommended: true, sources: vec![src(root, "", &no_modules)], ..Default::default()
        });
    }

    for a in &cat.apps {
        let mut exclude = cat.junk.clone();
        exclude.extend(a.exclude.iter().cloned());
        let mut note = a.note.clone();
        let mut sources: Vec<Source> = a.sources.iter().map(|(r, p)| src(r, p, &exclude)).collect();
        if a.unreal_saves {
            sources.extend(unreal_saves(roots, &exclude));
        }
        if a.chromium {
            for s in &mut sources {
                let bound = roots.resolve(&s.root, &s.path).is_ok_and(|p| secrets::is_app_bound(&p.join("Local State")));
                if bound {
                    s.only = CHROMIUM_OPEN.iter().map(|x| x.to_string()).collect();
                    note = "Leva histórico e favoritos. As senhas são travadas pelo próprio navegador: ative a sincronização ou exporte antes de formatar.".into();
                }
            }
        }
        items.push(Item {
            id: a.id.clone(), name: a.name.clone(), category: a.cat.clone(), note,
            winget: a.winget.clone(), url: a.url.clone(), process: a.process.clone(),
            creds: a.creds.clone(), merge: a.merge, sources, recommended: true, ..Default::default()
        });
    }

    items.extend(discover(cat, roots, &no_modules));
    items.par_iter_mut().for_each(|i| measure(i, roots));
    items.retain(|i| i.files > 0);

    let extra = if roots.credentials { secrets::read_creds(&["*".into()], cat).len() } else { 0 };
    if extra > 0 {
        items.push(Item {
            id: "credenciais".into(), name: "Outros logins guardados no Windows".into(), category: "Aplicativos".into(),
            note: format!("{extra} logins de apps no Gerenciador de Credenciais."),
            creds: vec!["*".into()], recommended: true, ..Default::default()
        });
    }
    items
}

/// Jogos da Unreal Engine guardam o save em `<LOCALAPPDATA>\<jogo>\Saved\SaveGames`, sem nuvem
/// na maioria. So a pasta do save vai: o resto de `Saved` sao logs e configuracao da placa de video.
fn unreal_saves(roots: &Roots, exclude: &[String]) -> Vec<Source> {
    let Some(base) = roots.get("LOCALAPPDATA") else { return vec![] };
    let mut out = vec![];
    for e in fs::read_dir(base).into_iter().flatten().flatten() {
        let Ok(t) = e.file_type() else { continue };
        let Some(name) = e.file_name().to_str().map(String::from) else { continue };
        if !t.is_dir() || t.is_symlink() {
            continue;
        }
        let rel = format!("{name}/Saved/SaveGames");
        if fs::symlink_metadata(base.join(&rel)).is_ok_and(|m| m.is_dir()) {
            out.push(src("LOCALAPPDATA", &rel, exclude));
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// O que nenhuma receita cobre aparece na lista mesmo assim, desmarcado,
/// para a pessoa ver o que ficaria para tras.
fn discover(cat: &Catalog, roots: &Roots, no_modules: &[String]) -> Vec<Item> {
    let mut covered: Vec<PathBuf> = cat.personal.iter().filter_map(|p| roots.get(&p.2).cloned()).collect();
    covered.extend(cat.apps.iter().flat_map(|a| &a.sources).filter_map(|(r, p)| roots.resolve(r, p).ok()));
    let mut out = vec![];
    for (root, category) in [("HOME", "Outras pastas"), ("SYSTEMDRIVE", "Outras pastas"), ("APPDATA", "Outros apps"), ("LOCALAPPDATA", "Outros apps")] {
        let Some(base) = roots.get(root) else { continue };
        let empty = vec![];
        let ignore = cat.ignore.get(root).unwrap_or(&empty);
        for e in fs::read_dir(base).into_iter().flatten().flatten() {
            let Ok(md) = e.metadata() else { continue };
            let Some(name) = e.file_name().to_str().map(String::from) else { continue };
            let path = e.path();
            if !md.is_dir() || md.is_symlink() || has(ignore, &name) || covered.contains(&path) {
                continue;
            }
            let app = category == "Outros apps";
            let place = match root { "APPDATA" => " (Roaming)", "LOCALAPPDATA" => " (Local)", _ => "" };
            out.push(Item {
                id: format!("extra-{}-{}", root.to_lowercase(), blake3::hash(name.as_bytes()).to_hex()[..10].to_owned()),
                name: format!("{name}{place}"), category: category.into(),
                note: if app { "Sem receita testada: os dados vão, o login pode não voltar.".into() } else { path.display().to_string() },
                merge: !app,
                sources: vec![src(root, &name, if app { &cat.junk } else { no_modules })],
                ..Default::default()
            });
        }
    }
    out
}

/// Pasta escolhida pela pessoa. Guardada relativa a pasta do usuario quando possivel,
/// senao ao disco do Windows. Em outros discos nao precisa de backup: a formatacao nao mexe neles.
pub fn custom(dir: &Path, roots: &Roots) -> Option<Item> {
    let (root, rel) = ["HOME", "SYSTEMDRIVE"].iter().find_map(|r| Some((*r, dir.strip_prefix(roots.get(r)?).ok()?)))?;
    let rel = rel.to_str()?.replace('\\', "/");
    if rel.is_empty() {
        return None;
    }
    Some(Item {
        id: format!("pasta-{}", &blake3::hash(format!("{root}/{rel}").as_bytes()).to_hex()[..10]),
        name: dir.file_name()?.to_string_lossy().into_owned(), category: "Suas pastas".into(), note: dir.display().to_string(),
        merge: true, recommended: true, sources: vec![src(root, &rel, &["node_modules".to_string()])], ..Default::default()
    })
}

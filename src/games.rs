//! Jogos instalados e em que disco estao: a troca do Windows usa isso para nao apaga-los.
use crate::roots::Roots;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Game {
    pub name: String,
    pub store: String,
    pub path: String,
    pub bytes: u64,
    /// Esta no mesmo disco do Windows: some se a pessoa formatar do jeito comum.
    pub on_system_drive: bool,
}

/// Valores de "chave" "valor" num arquivo VDF/ACF da Steam.
fn vdf_values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut q = l.trim().split('"');
            (q.next() == Some("") && q.next()?.eq_ignore_ascii_case(key)).then_some(())?;
            q.next()?;
            let v: Vec<&str> = q.collect();
            Some(v[..v.len().checked_sub(1)?].join("\"").replace("\\\\", "\\"))
        })
        .collect()
}

pub fn list(roots: &Roots) -> Vec<Game> {
    let sys = roots.get("SYSTEMDRIVE").map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    let on_sys = |p: &Path| !sys.is_empty() && p.to_string_lossy().to_lowercase().starts_with(&sys);
    let mut out = vec![];

    let steam = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"))
        .map(|p| PathBuf::from(p.replace('/', "\\")));
    if let Ok(steam) = steam {
        let vdf = fs::read_to_string(steam.join("steamapps\\libraryfolders.vdf")).unwrap_or_default();
        let mut libs: Vec<PathBuf> = vdf_values(&vdf, "path").into_iter().map(PathBuf::from).collect();
        if libs.is_empty() {
            libs.push(steam);
        }
        for lib in libs {
            for e in fs::read_dir(lib.join("steamapps")).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                    continue;
                }
                let t = fs::read_to_string(e.path()).unwrap_or_default();
                let one = |k: &str| vdf_values(&t, k).into_iter().next().unwrap_or_default();
                let path = lib.join("steamapps\\common").join(one("installdir"));
                if path.is_dir() {
                    out.push(Game {
                        name: one("name"), store: "Steam".into(), bytes: one("SizeOnDisk").parse().unwrap_or(0),
                        on_system_drive: on_sys(&path), path: path.display().to_string(),
                    });
                }
            }
        }
    }

    if let Ok(dir) = roots.resolve("PROGRAMDATA", "Epic/EpicGamesLauncher/Data/Manifests") {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(raw) = fs::read(e.path()) else { continue };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) else { continue };
            let Some(path) = v["InstallLocation"].as_str().map(PathBuf::from) else { continue };
            if path.is_dir() {
                out.push(Game {
                    name: v["DisplayName"].as_str().unwrap_or("?").into(), store: "Epic".into(),
                    bytes: v["InstallSize"].as_u64().unwrap_or(0),
                    on_system_drive: on_sys(&path), path: path.display().to_string(),
                });
            }
        }
    }
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

#[cfg(test)]
mod tests {
    use super::vdf_values;
    #[test]
    fn le_vdf() {
        let t = "\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t\t\"name\"\t\"ROB RUN\"\n";
        assert_eq!(vdf_values(t, "path"), ["D:\\SteamLibrary"]);
        assert_eq!(vdf_values(t, "name"), ["ROB RUN"]);
        assert!(vdf_values(t, "nada").is_empty());
    }
}

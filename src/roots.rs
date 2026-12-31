//! Caminhos guardados por apelido ({APPDATA}, {DESKTOP}...) e nao por letra/usuario,
//! para o backup voltar certo mesmo se o nome do usuario mudar no Windows novo.
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Roots {
    pub map: BTreeMap<String, PathBuf>,
    /// false em testes: nunca mexe no Gerenciador de Credenciais de verdade.
    pub credentials: bool,
}

impl Roots {
    pub fn system() -> Self {
        let mut m = BTreeMap::new();
        let mut put = |k: &str, v: Option<PathBuf>| {
            if let Some(v) = v {
                m.insert(k.to_string(), v);
            }
        };
        put("HOME", dirs::home_dir());
        put("APPDATA", dirs::config_dir());
        put("LOCALAPPDATA", dirs::data_local_dir());
        put("DESKTOP", dirs::desktop_dir());
        put("DOCUMENTS", dirs::document_dir());
        put("PICTURES", dirs::picture_dir());
        put("VIDEOS", dirs::video_dir());
        put("MUSIC", dirs::audio_dir());
        put("DOWNLOADS", dirs::download_dir());
        put("PROGRAMDATA", std::env::var_os("ProgramData").map(PathBuf::from));
        put("PROGRAMFILES86", std::env::var_os("ProgramFiles(x86)").map(PathBuf::from));
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        put("SYSTEMDRIVE", Some(PathBuf::from(format!("{drive}\\"))));
        Roots { map: m, credentials: true }
    }

    /// Todas as raizes dentro de uma pasta de teste.
    pub fn sandbox(base: &Path) -> Self {
        let map = Self::system().map.into_keys().map(|k| { let p = base.join(&k); (k, p) }).collect();
        Roots { map, credentials: false }
    }

    pub fn get(&self, root: &str) -> Option<&PathBuf> {
        self.map.get(root)
    }

    /// Junta raiz + relativo recusando "..", caminho absoluto e nomes com ':'.
    /// O cofre pode ter sido adulterado: nada pode escapar da raiz.
    pub fn resolve(&self, root: &str, rel: &str) -> Result<PathBuf> {
        let Some(base) = self.get(root) else { bail!("raiz desconhecida: {root}") };
        let mut out = base.clone();
        for c in Path::new(rel).components() {
            match c {
                Component::Normal(p) if !p.to_string_lossy().contains(':') => out.push(p),
                Component::CurDir => {}
                _ => bail!("caminho inválido no backup: {rel}"),
            }
        }
        Ok(out)
    }
}

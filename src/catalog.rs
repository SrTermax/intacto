//! Receitas dos apps (catalogo.json): app novo = uma linha no JSON, sem mexer no codigo.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Catalog {
    pub junk: Vec<String>,
    pub apps: Vec<App>,
    pub personal: Vec<(String, String, String)>,
    pub ignore: BTreeMap<String, Vec<String>>,
    pub credential_ignore: Vec<String>,
}

#[derive(Deserialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub cat: String,
    #[serde(default)]
    pub winget: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub process: Vec<String>,
    #[serde(default)]
    pub creds: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub chromium: bool,
    #[serde(default)]
    pub merge: bool,
    #[serde(default)]
    pub note: String,
    /// Tambem leva `<LOCALAPPDATA>\<jogo>\Saved\SaveGames` de cada jogo da Unreal Engine.
    #[serde(default)]
    pub unreal_saves: bool,
    pub sources: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Source {
    pub root: String,
    pub path: String,
    /// Nomes de pasta (em qualquer nivel) que nao vao.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Se preenchido, so arquivos com estes nomes vao.
    #[serde(default)]
    pub only: Vec<String>,
}

/// Uma linha com checkbox na tela.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub winget: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub process: Vec<String>,
    /// Prefixos no Gerenciador de Credenciais; "*" = todas as de apps.
    #[serde(default)]
    pub creds: Vec<String>,
    /// true: junta com a pasta que ja existe. false: troca a pasta inteira (perfil de app).
    #[serde(default)]
    pub merge: bool,
    pub sources: Vec<Source>,
    pub bytes: u64,
    pub files: u64,
    pub recommended: bool,
}

pub fn load() -> Catalog {
    serde_json::from_str(include_str!("catalogo.json")).expect("catalogo.json invalido")
}

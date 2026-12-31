//! Idioma da tela: português (o texto do código) ou inglês (tabela em i18n/en.json).
//!
//! A tabela tem frases inteiras e modelos com `{}` no lugar das partes que mudam
//! ("{} livres de {}"). `t` traduz o texto pronto, na hora de mostrar: assim o motor e as
//! comparações internas continuam em português. No inglês, `{0}`, `{1}`... trocam a ordem.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::OnceLock;

static EN: AtomicBool = AtomicBool::new(false);

struct Table {
    exact: HashMap<String, String>,
    /// Modelos: (partes fixas do português, inglês), os mais específicos primeiro.
    patterns: Vec<(Vec<String>, String)>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(include_str!("../i18n/en.json")).expect("i18n/en.json");
        let mut exact = HashMap::new();
        let mut patterns = vec![];
        for (k, v) in map {
            let Some(v) = v.as_str() else { continue };
            if k.contains("{}") {
                patterns.push((k.split("{}").map(String::from).collect::<Vec<_>>(), v.to_string()));
            } else {
                exact.insert(k, v.to_string());
            }
        }
        // Menos lacunas primeiro ("{} sai de uso" antes de "Windows {} de {}"), depois o texto fixo mais longo.
        patterns.sort_by_key(|(p, _)| (p.len(), std::cmp::Reverse(p.iter().map(|s| s.len()).sum::<usize>())));
        Table { exact, patterns }
    })
}

pub fn english() -> bool {
    EN.load(Relaxed)
}

pub fn set_english(on: bool) {
    EN.store(on, Relaxed);
}

/// O texto no idioma da tela. O que não está na tabela (nomes, caminhos) fica como veio.
pub fn t(pt: &str) -> String {
    if !english() || pt.is_empty() {
        return pt.to_string();
    }
    translate(pt).unwrap_or_else(|| {
        // Linhas, erros encadeados ("contexto: causa") e listas ("a, b"): cada parte por si.
        for sep in ["\n", ": ", ", "] {
            if pt.contains(sep) {
                return pt.split(sep).map(t).collect::<Vec<_>>().join(sep);
            }
        }
        pt.to_string()
    })
}

fn translate(pt: &str) -> Option<String> {
    let tb = table();
    if let Some(e) = tb.exact.get(pt) {
        return Some(e.clone());
    }
    for (parts, en) in &tb.patterns {
        if let Some(caps) = capture(pt, parts) {
            let caps: Vec<String> = caps.iter().map(|c| t(c)).collect();
            return Some(fill(en, &caps));
        }
    }
    None
}

/// As partes que mudam, se `s` segue o modelo. Cada parte tem ao menos um caractere.
fn capture<'a>(s: &'a str, parts: &[String]) -> Option<Vec<&'a str>> {
    let (first, last) = (&parts[0], &parts[parts.len() - 1]);
    if s.len() < first.len() + last.len() || !s.starts_with(first.as_str()) || !s.ends_with(last.as_str()) {
        return None;
    }
    let body = &s[first.len()..s.len() - last.len()];
    let mut caps = vec![];
    let mut rest = body;
    for mid in &parts[1..parts.len() - 1] {
        // Procura depois do primeiro caractere: a parte que muda nunca é vazia.
        let skip = rest.chars().next()?.len_utf8();
        let at = rest[skip..].find(mid.as_str())? + skip;
        caps.push(&rest[..at]);
        rest = &rest[at + mid.len()..];
    }
    if rest.is_empty() {
        return None;
    }
    caps.push(rest);
    Some(caps)
}

fn fill(en: &str, caps: &[String]) -> String {
    let mut out = String::new();
    let mut next = 0;
    let mut rest = en;
    while let Some(i) = rest.find('{') {
        out += &rest[..i];
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else { break };
        let key = &after[..j];
        let n = if key.is_empty() { next += 1; next - 1 } else if let Ok(n) = key.parse::<usize>() { n } else { out.push('{'); rest = after; continue };
        out += caps.get(n).map_or("", |c| c.as_str());
        rest = &after[j + 1..];
    }
    out + rest
}

/// Número com vírgula no português e ponto no inglês.
pub fn decimal(s: String) -> String {
    if english() { s } else { s.replace('.', ",") }
}

fn saved() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("Intacto").join("idioma.txt"))
}

/// Idioma ao abrir: o gravado ao lado do app (o pendrive leva o de quem o criou),
/// depois a escolha da pessoa neste PC, depois o idioma do Windows.
pub fn load() {
    let near = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("idioma.txt")));
    for f in [near, saved()].into_iter().flatten() {
        if let Ok(s) = std::fs::read_to_string(&f) {
            return set_english(s.trim() == "en");
        }
    }
    set_english(!windows_is_portuguese());
}

/// Guarda a escolha feita na tela.
pub fn remember(english: bool) {
    set_english(english);
    if let Some(f) = saved() {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(f, code());
    }
}

/// "en" ou "pt".
pub fn code() -> &'static str {
    if english() { "en" } else { "pt" }
}

fn windows_is_portuguese() -> bool {
    // LANG_PORTUGUESE = 0x16, nos 10 bits baixos do idioma da interface.
    unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == 0x16 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modelos_e_ordem() {
        let parts: Vec<String> = "{} livres de {}, o backup usa até {}".split("{}").map(String::from).collect();
        let c = capture("9,3 GB livres de 120 GB, o backup usa até 9,4 GB", &parts).unwrap();
        assert_eq!(c, ["9,3 GB", "120 GB", "9,4 GB"]);
        assert_eq!(fill("{1} then {0}", &["a".into(), "b".into()]), "b then a");
        assert_eq!(fill("{} and {}", &["a".into(), "b".into()]), "a and b");
        assert!(capture("abc", &["x".into(), "".into()]).is_none());
    }
}

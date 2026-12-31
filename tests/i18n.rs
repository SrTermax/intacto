//! Todo texto que pode ir para a tela tem tradução em i18n/en.json (ou está em i18n/ignorar.json).
use std::collections::HashSet;
use std::path::Path;

fn read(p: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(p)).unwrap()
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut c = s.chars();
    while let Some(ch) = c.next() {
        if ch != '\\' { out.push(ch); continue }
        match c.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out += "\\0",
            Some('u') => { for d in c.by_ref() { if d == '}' { break } } }
            Some('\n' | '\r') => { while c.clone().next().is_some_and(|x| x.is_whitespace()) { c.next(); } }
            Some(x) => out.push(x),
            None => {}
        }
    }
    out
}

/// `{nome}`, `{:.1}`, `{e:#}` viram `{}`, como na tabela.
fn normalize(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('{') {
        out += &rest[..i];
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if after[..j].chars().all(|c| c.is_alphanumeric() || "_:.#?".contains(c)) => { out += "{}"; rest = &after[j + 1..]; }
            _ => { out.push('{'); rest = after; }
        }
    }
    out + rest
}

/// Literais de string do código Rust, fora de comentários e dos testes.
fn rust_literals(src: &str) -> Vec<String> {
    let src = src.split("#[cfg(test)]").next().unwrap();
    let b: Vec<char> = src.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < b.len() {
        let next = b.get(i + 1).copied();
        if b[i] == '/' && next == Some('/') { while i < b.len() && b[i] != '\n' { i += 1 } continue }
        if b[i] == '/' && next == Some('*') { while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') { i += 1 } i += 2; continue }
        if b[i] == '\'' {
            if next == Some('\\') { i += 2; while i < b.len() && b[i] != '\'' { i += 1 } i += 1; continue }
            if b.get(i + 2) == Some(&'\'') { i += 3; continue }
            i += 1; continue
        }
        if b[i] == '"' {
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' { s.push(b[i]); i += 1 }
                s.push(b[i]);
                i += 1;
            }
            i += 1;
            out.push(normalize(&unescape(&s)));
            continue;
        }
        i += 1;
    }
    out
}

fn shown(s: &str) -> bool {
    let letters = s.chars().collect::<Vec<_>>().windows(3).any(|w| w.iter().all(|c| c.is_alphabetic()));
    let words = s.chars().any(|c| c == ' ' || (c.is_alphabetic() && !c.is_ascii()));
    let code = s.chars().all(|c| c.is_ascii_alphanumeric() || "_\\:./-".contains(c));
    // Comandos do wimlib e do diskpart, HTML e CSS: nunca vão para a tela.
    let command = s.starts_with('<') || ["add ", "delete ", "select disk"].iter().any(|p| s.starts_with(p));
    letters && words && !code && !command
}

fn slint_texts(src: &str) -> Vec<String> {
    src.split("@tr(\"").skip(1).map(|p| {
        let mut s = String::new();
        let mut c = p.chars();
        while let Some(ch) = c.next() {
            if ch == '"' { break }
            if ch == '\\' { s.push(ch); s.push(c.next().unwrap()); continue }
            s.push(ch);
        }
        unescape(&s)
    }).collect()
}

fn placeholders(s: &str) -> usize {
    let plain = s.matches("{}").count();
    let indexed: HashSet<&str> = (0..10).map(|n| ["{0}", "{1}", "{2}", "{3}", "{4}", "{5}", "{6}", "{7}", "{8}", "{9}"][n]).filter(|k| s.contains(k)).collect();
    plain + indexed.len()
}

#[test]
fn tudo_que_aparece_na_tela_tem_traducao() {
    let en: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&read("i18n/en.json")).unwrap();
    let ign: serde_json::Value = serde_json::from_str(&read("i18n/ignorar.json")).unwrap();
    let ign: HashSet<String> = ign["textos"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    let mut missing = vec![];

    for f in ["app/ui/app.slint", "app/ui/pecas.slint"] {
        for s in slint_texts(&read(f)) {
            if !en.contains_key(&s) && !ign.contains(&s) { missing.push(format!("{f}: {s:?}")) }
        }
    }
    let mut rs = vec!["app/src/main.rs".to_string(), "app/src/troca.rs".into(), "app/src/pendrive.rs".into()];
    for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.ends_with(".rs") && n != "i18n.rs" { rs.push(format!("src/{n}")) }
    }
    for f in &rs {
        for s in rust_literals(&read(f)).into_iter().filter(|s| shown(s)) {
            if !en.contains_key(&s) && !ign.contains(&s) { missing.push(format!("{f}: {s:?}")) }
        }
    }
    let cat: serde_json::Value = serde_json::from_str(&read("src/catalogo.json")).unwrap();
    let mut names = vec![];
    for a in cat["apps"].as_array().unwrap() {
        for k in ["name", "note", "cat"] { if let Some(s) = a[k].as_str() { names.push(s.to_string()) } }
    }
    for p in cat["personal"].as_array().unwrap() { names.push(p[1].as_str().unwrap().to_string()) }
    for s in names {
        if !en.contains_key(&s) && !ign.contains(&s) { missing.push(format!("catalogo.json: {s:?}")) }
    }
    assert!(missing.is_empty(), "sem tradução em i18n/en.json:\n{}", missing.join("\n"));

    let bad: Vec<_> = en.iter().filter(|(k, v)| placeholders(k) != placeholders(v.as_str().unwrap())).map(|(k, _)| k.clone()).collect();
    assert!(bad.is_empty(), "{{}} diferentes no inglês: {bad:?}");
}

#[test]
fn traduz_frases_modelos_e_erros_encadeados() {
    use intacto::i18n::{set_english, t};
    set_english(true);
    assert_eq!(t("Salvar este PC"), "Save this PC");
    assert_eq!(t("9,3 GB livres de 120 GB, o backup usa até 9,4 GB"), "9,3 GB free of 120 GB, the backup uses up to 9,4 GB");
    assert_eq!(t("Windows 10 de Ana"), "Ana's Windows 10");
    assert_eq!(t("salvando Brave: senha ou código de recuperação incorreto"), "saving Brave: wrong password or recovery code");
    assert_eq!(t("Feche estes apps: Discord, Brave e mais 2"), "Close these apps: Discord, Brave and 2 more");
    assert_eq!(t("Windows 11 Pro sai de uso"), "Windows 11 Pro goes out of use");
    assert_eq!(t("Ficam no lugar: Biblioteca da Steam, Lista de jogos da Epic (221 GB)"), "Staying in place: Steam library, Epic game list (221 GB)");
    assert_eq!(t("C:\\Users\\Ana\\Pasta de Projetos"), "C:\\Users\\Ana\\Pasta de Projetos");
    set_english(false);
    assert_eq!(t("Salvar este PC"), "Salvar este PC");
}

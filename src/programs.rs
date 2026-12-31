//! Lista de programas instalados e a pagina de links para reinstalar.
use crate::catalog::Item;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use winreg::{enums::*, RegKey};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Program {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub url: String,
}

pub fn list() -> Vec<Program> {
    const KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    let mut map = BTreeMap::new();
    for (hive, view) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)] {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(KEY, KEY_READ | view) else { continue };
        for k in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(&k) else { continue };
            let s = |n: &str| k.get_value::<String, _>(n).unwrap_or_default().trim().to_string();
            let name = s("DisplayName");
            // Pecas internas e atualizacoes do Windows nao interessam.
            if name.is_empty() || k.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 || !s("ParentKeyName").is_empty() {
                continue;
            }
            let url = [s("URLInfoAbout"), s("HelpLink"), s("URLUpdateInfo")].into_iter().find(|u| is_web(u)).unwrap_or_default();
            map.entry(name.to_lowercase()).or_insert(Program { name, version: s("DisplayVersion"), publisher: s("Publisher"), url });
        }
    }
    map.into_values().collect()
}

fn is_web(u: &str) -> bool {
    u.starts_with("https://") || u.starts_with("http://")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn html(items: &[Item], programs: &[Program]) -> String {
    use crate::i18n::t;
    let link = |u: &str| if is_web(u) { format!("<a href=\"{}\">{}</a>", esc(u), t("Abrir site")) } else { String::new() };
    let title = t("Reinstalar programas");
    let mut h = format!("<!doctype html><html lang={}><meta charset=utf-8><title>{title}</title>", if crate::i18n::english() { "en" } else { "pt-BR" });
    h += "<style>\
         body{font:16px/1.5 'Segoe UI',sans-serif;max-width:900px;margin:40px auto;padding:0 20px;color:#1b1f24}\
         table{border-collapse:collapse;width:100%;margin-bottom:32px}td,th{text-align:left;padding:8px;border-bottom:1px solid #d8dee4}\
         code{background:#eef1f4;padding:2px 6px;border-radius:4px}</style>";
    h += &format!("<h1>{title}</h1><h2>{}</h2><p>{}</p><table>", t("Apps que estão no backup"), t("Instale estes antes de restaurar. O comando pode ser colado no Terminal."));
    for i in items.iter().filter(|i| !i.url.is_empty()) {
        let cmd = if i.winget.is_empty() { String::new() } else { format!("<code>winget install --id {} -e</code>", esc(&i.winget)) };
        h += &format!("<tr><td>{}<td>{}<td>{}", esc(&t(&i.name)), link(&i.url), cmd);
    }
    h += &format!("</table><h2>{}</h2><p>{}</p><table>", t("Tudo que estava instalado"), t("Links informados pelo próprio programa."));
    for p in programs {
        h += &format!("<tr><td>{}<td>{}<td>{}", esc(&p.name), esc(&p.publisher), link(&p.url));
    }
    h + "</table></html>"
}

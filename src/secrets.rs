//! Chaves presas ao Windows atual. Sao abertas aqui, guardadas so dentro do cofre
//! e presas de novo ao Windows novo na restauracao.
//! A protecao App-Bound (Chrome e afins) nao e contornada: esses vao sem senhas.
use crate::catalog::Catalog;
use crate::win::{self, Credential};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize, Default)]
pub struct Secrets {
    pub keys: Vec<StateKey>,
    pub creds: Vec<Credential>,
}

#[derive(Serialize, Deserialize)]
pub struct StateKey {
    pub source: usize,
    pub rel: String,
    pub key_b64: String,
}

fn load_state(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub fn is_app_bound(local_state: &Path) -> bool {
    load_state(local_state).is_ok_and(|v| v["os_crypt"]["app_bound_encrypted_key"].is_string())
}

/// Ok(None) quando o arquivo nao tem chave.
pub fn read_state_key(path: &Path) -> Result<Option<String>> {
    let v = load_state(path)?;
    let Some(k) = v["os_crypt"]["encrypted_key"].as_str() else { return Ok(None) };
    let raw = B64.decode(k)?;
    let Some(blob) = raw.strip_prefix(b"DPAPI") else { bail!("formato de chave desconhecido") };
    Ok(Some(B64.encode(win::dpapi_unprotect(blob)?)))
}

pub fn rewrite_state_key(path: &Path, key_b64: &str) -> Result<()> {
    let mut v = load_state(path).context("Local State")?;
    let mut blob = b"DPAPI".to_vec();
    blob.extend(win::dpapi_protect(&B64.decode(key_b64)?)?);
    v["os_crypt"]["encrypted_key"] = B64.encode(blob).into();
    fs::write(path, serde_json::to_vec(&v)?)?;
    Ok(())
}

pub fn read_creds(prefixes: &[String], cat: &Catalog) -> Vec<Credential> {
    if prefixes.iter().any(|p| p == "*") {
        let taken: Vec<&String> = cat.apps.iter().flat_map(|a| &a.creds).chain(&cat.credential_ignore).collect();
        let mut all = win::read_credentials(&[String::new()]);
        all.retain(|c| !taken.iter().any(|p| c.target.starts_with(p.as_str())));
        all
    } else {
        win::read_credentials(prefixes)
    }
}

//! Formato dentro do pacote (antes de comprimir e criptografar): sequencia de registros.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

const BLOCK: usize = 256 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t")]
pub enum Record {
    /// Inicio de uma origem (pasta ou arquivo) do item.
    Source { idx: usize },
    Dir { rel: String },
    File { rel: String, size: u64, mtime: u64, attrs: u32 },
    /// Chaves e credenciais do app (o conteudo vem logo depois, como em File).
    Secrets { size: u64 },
    End,
}

pub fn write_record(w: &mut impl Write, r: &Record) -> Result<()> {
    let j = serde_json::to_vec(r)?;
    w.write_all(&(j.len() as u32).to_le_bytes())?;
    w.write_all(&j)?;
    Ok(())
}

pub fn read_record(r: &mut impl Read) -> Result<Record> {
    let n = read_u32(r)? as usize;
    if n > 1 << 20 {
        bail!("pacote danificado");
    }
    let mut b = vec![0; n];
    r.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b)?)
}

fn read_u32(r: &mut impl Read) -> Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

/// Grava o conteudo em blocos. `tick` pode cancelar no meio devolvendo erro. O arquivo pode mudar de tamanho durante a leitura,
/// por isso nao se confia no tamanho anunciado. Devolve (bytes, erro de leitura).
pub fn write_body(w: &mut impl Write, src: &mut impl Read, mut tick: impl FnMut(u64) -> Result<()>) -> Result<(u64, Option<String>)> {
    let mut buf = vec![0; BLOCK];
    let mut h = blake3::Hasher::new();
    let (mut total, mut err) = (0, None);
    loop {
        match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                w.write_all(&(n as u32).to_le_bytes())?;
                w.write_all(&buf[..n])?;
                h.update(&buf[..n]);
                total += n as u64;
                tick(n as u64)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                err = Some(e.to_string());
                break;
            }
        }
    }
    w.write_all(&0u32.to_le_bytes())?;
    w.write_all(&[err.is_none() as u8])?;
    w.write_all(h.finalize().as_bytes())?;
    Ok((total, err))
}

/// Le o conteudo conferindo o hash. Devolve false se o arquivo ja tinha sido salvo pela metade.
pub fn read_body(r: &mut impl Read, dst: &mut impl Write, mut tick: impl FnMut(u64) -> Result<()>) -> Result<bool> {
    let mut buf = vec![0; BLOCK];
    let mut h = blake3::Hasher::new();
    loop {
        let n = read_u32(r)? as usize;
        if n == 0 {
            break;
        }
        if n > BLOCK {
            bail!("pacote danificado");
        }
        r.read_exact(&mut buf[..n])?;
        h.update(&buf[..n]);
        dst.write_all(&buf[..n])?;
        tick(n as u64)?;
    }
    let mut tail = [0u8; 33];
    r.read_exact(&mut tail)?;
    if h.finalize().as_bytes()[..] != tail[1..] {
        bail!("conteúdo não confere com o original");
    }
    Ok(tail[0] == 1)
}

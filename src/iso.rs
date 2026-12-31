//! Le ISO do Windows sem montar (UDF 1.02, o formato das ISOs da Microsoft e das modificadas).
//! Montar exige driver que falta em Windows modificados e no boot do pendrive.
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const SEC: u64 = 2048;

fn u16_(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |x| u16::from_le_bytes(x.try_into().unwrap()))
}
fn u32_(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |x| u32::from_le_bytes(x.try_into().unwrap()))
}
fn u64_(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |x| u64::from_le_bytes(x.try_into().unwrap()))
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    /// (posicao na ISO, bytes). Posicao `None`: trecho so de zeros.
    extents: Vec<(Option<u64>, u64)>,
    inline: Option<Vec<u8>>,
}

pub struct Iso {
    f: File,
    part: u64,
    root: u32,
}

impl Iso {
    pub fn open(path: &Path) -> Result<Self> {
        let mut iso = Iso { f: File::open(path).with_context(|| format!("abrir {}", path.display()))?, part: 0, root: 0 };
        let a = iso.sector(256)?;
        if u16_(&a, 0) != 2 {
            bail!("este arquivo não e uma ISO do Windows (sem UDF)");
        }
        let (len, loc) = (u32_(&a, 16) as u64, u32_(&a, 20) as u64);
        let mut fsd = None;
        for n in 0..(len / SEC).min(64) {
            let d = iso.sector(loc + n)?;
            match u16_(&d, 0) {
                5 => iso.part = u32_(&d, 188) as u64,
                6 => {
                    if u32_(&d, 212) as u64 != SEC || d[440] != 1 {
                        bail!("tipo de ISO que o Intacto ainda não lê");
                    }
                    fsd = Some(u32_(&d, 252) as u64);
                }
                8 => break,
                _ => {}
            }
        }
        let fsd = iso.sector(iso.part + fsd.context("ISO danificada")?)?;
        if iso.part == 0 || u16_(&fsd, 0) != 256 {
            bail!("ISO danificada");
        }
        iso.root = u32_(&fsd, 404);
        Ok(iso)
    }

    fn at(&mut self, pos: u64, len: usize) -> Result<Vec<u8>> {
        let mut b = vec![0; len];
        self.f.seek(SeekFrom::Start(pos))?;
        self.f.read_exact(&mut b).context("a ISO está incompleta")?;
        Ok(b)
    }

    fn sector(&mut self, n: u64) -> Result<Vec<u8>> {
        self.at(n * SEC, SEC as usize)
    }

    fn entry(&mut self, name: String, block: u32) -> Result<Entry> {
        let b = self.sector(self.part + block as u64)?;
        let head = match u16_(&b, 0) {
            261 => 176,
            266 => 216,
            _ => bail!("ISO danificada em {name}"),
        };
        let size = u64_(&b, 56);
        let start = head + u32_(&b, head - 8) as usize;
        let mut ads = b.get(start..start + u32_(&b, head - 4) as usize).context("ISO danificada")?.to_vec();
        let mut e = Entry { name, dir: b[27] == 4, size, extents: vec![], inline: None };
        let step = match u16_(&b, 34) & 7 {
            0 => 8,
            1 => 16,
            3 => {
                e.inline = Some(ads);
                return Ok(e);
            }
            _ => bail!("tipo de ISO que o Intacto ainda não lê"),
        };
        let (mut left, mut o, mut hops) = (size, 0, 0);
        while left > 0 {
            let raw = u32_(&ads, o);
            let (kind, len, pos) = (raw >> 30, (raw & 0x3fff_ffff) as u64, (self.part + u32_(&ads, o + 4) as u64) * SEC);
            if len == 0 || hops > 1000 {
                bail!("ISO danificada em {}", e.name);
            }
            if kind == 3 {
                // Continua noutro bloco de descritores (tag de 24 bytes, tamanho em 20).
                let c = self.at(pos, len.min(1 << 20) as usize)?;
                ads = c.get(24..24 + u32_(&c, 20) as usize).context("ISO danificada")?.to_vec();
                (o, hops) = (0, hops + 1);
                continue;
            }
            let take = len.min(left);
            e.extents.push(((kind == 0).then_some(pos), take));
            left -= take;
            o += step;
        }
        Ok(e)
    }

    pub fn list(&mut self, dir: &Entry) -> Result<Vec<Entry>> {
        if !dir.dir || dir.size > 64 << 20 {
            bail!("{} não e uma pasta", dir.name);
        }
        let mut b = vec![];
        self.copy(dir, &mut b, &mut |_| Ok(()))?;
        let (mut o, mut out) = (0, vec![]);
        while o + 38 <= b.len() && u16_(&b, o) == 257 {
            let (flags, n, iu) = (b[o + 18], b[o + 19] as usize, u16_(&b, o + 36) as usize);
            let raw = b.get(o + 38 + iu..o + 38 + iu + n).context("ISO danificada")?;
            if flags & 0x0c == 0 && n > 1 {
                let name = if raw[0] == 16 {
                    String::from_utf16_lossy(&raw[1..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())
                } else {
                    raw[1..].iter().map(|c| *c as char).collect()
                };
                // Nome vindo de fora: nunca pode sair da pasta de destino.
                if name.contains(['\\', '/', ':', '\0']) || name == ".." || name == "." {
                    bail!("nome inválido dentro da ISO");
                }
                let block = u32_(&b, o + 24);
                out.push(self.entry(name, block)?);
            }
            o += (38 + iu + n + 3) & !3;
        }
        Ok(out)
    }

    /// Caminho com `\`, sem diferenciar maiusculas. `Ok(None)` se nao existe.
    pub fn find(&mut self, path: &str) -> Result<Option<Entry>> {
        let mut e = self.entry(String::new(), self.root)?;
        for p in path.split('\\').filter(|p| !p.is_empty()) {
            if !e.dir {
                return Ok(None);
            }
            match self.list(&e)?.into_iter().find(|x| x.name.eq_ignore_ascii_case(p)) {
                Some(x) => e = x,
                None => return Ok(None),
            }
        }
        Ok(Some(e))
    }

    /// `tick` recebe os bytes de cada pedaco e pode cancelar devolvendo erro.
    pub fn copy(&mut self, e: &Entry, out: &mut dyn Write, tick: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        if let Some(b) = &e.inline {
            out.write_all(b.get(..e.size as usize).context("ISO danificada")?)?;
            return tick(e.size);
        }
        let mut buf = vec![0u8; 1 << 20];
        for (pos, len) in &e.extents {
            if let Some(p) = pos {
                self.f.seek(SeekFrom::Start(*p))?;
            }
            let mut left = *len;
            while left > 0 {
                let n = left.min(buf.len() as u64) as usize;
                match pos {
                    Some(_) => self.f.read_exact(&mut buf[..n]).context("a ISO está incompleta")?,
                    None => buf[..n].fill(0),
                }
                out.write_all(&buf[..n])?;
                tick(n as u64)?;
                left -= n as u64;
            }
        }
        Ok(())
    }

    pub fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        let Some(e) = self.find(path)? else { return Ok(None) };
        let mut b = vec![];
        self.copy(&e, &mut b, &mut |_| Ok(()))?;
        Ok(Some(b))
    }

    /// Extrai arquivo ou pasta inteira para `to` (o proprio nome final).
    pub fn extract(&mut self, e: &Entry, to: &Path, tick: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        if e.dir {
            std::fs::create_dir_all(to)?;
            for x in self.list(e)? {
                self.extract(&x, &to.join(&x.name), tick)?;
            }
            return Ok(());
        }
        let mut f = File::create(to).with_context(|| format!("gravar {}", to.display()))?;
        self.copy(e, &mut f, tick)?;
        f.sync_all()?;
        Ok(())
    }

    fn piece(&mut self, e: &Entry, mut at: u64, len: usize) -> Result<Vec<u8>> {
        // So o que esta num trecho unico: basta para cabecalho e descricao do WIM.
        for (pos, n) in &e.extents {
            if at + len as u64 <= *n {
                return self.at(pos.context("ISO danificada")? + at, len);
            }
            if at < *n {
                let first = (*n - at) as usize;
                let mut b = self.at(pos.context("ISO danificada")? + at, first)?;
                let done: u64 = e.extents.iter().take_while(|x| x.0 != *pos).map(|x| x.1).sum::<u64>() + n;
                b.extend(self.piece(e, done, len - first)?);
                return Ok(b);
            }
            at -= n;
        }
        bail!("ISO incompleta")
    }

    /// O Windows que ha dentro: imagem de instalacao e edicoes.
    pub fn windows(&mut self) -> Result<Install> {
        for name in ["sources\\install.wim", "sources\\install.esd"] {
            let Some(e) = self.find(name)? else { continue };
            let h = self.piece(&e, 0, 208)?;
            if &h[..8] != b"MSWIM\0\0\0" {
                bail!("a imagem de instalação desta ISO está danificada");
            }
            let (size, off) = (u64_(&h, 72) & 0x00ff_ffff_ffff_ffff, u64_(&h, 80));
            if size > 8 << 20 {
                bail!("a imagem de instalação desta ISO está danificada");
            }
            let raw = self.piece(&e, off, size as usize)?;
            let xml = String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
            let editions = editions(&xml);
            if editions.is_empty() {
                bail!("não achei nenhuma edição do Windows nesta ISO");
            }
            return Ok(Install { image: name.into(), image_bytes: e.size, editions });
        }
        if self.find("sources\\install.swm")?.is_some() {
            bail!("ISO com imagem dividida (install.swm): ainda não dá para usar");
        }
        bail!("esta ISO não tem o Windows (falta sources\\install.wim)")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edition {
    pub index: u32,
    pub name: String,
    pub build: u32,
    pub bytes: u64,
    pub x64: bool,
}

#[derive(Debug, Clone)]
pub struct Install {
    /// Caminho dentro da ISO.
    pub image: String,
    pub image_bytes: u64,
    pub editions: Vec<Edition>,
}

fn tag<'a>(s: &'a str, t: &str) -> Option<&'a str> {
    let a = s.find(&format!("<{t}>"))? + t.len() + 2;
    Some(s[a..a + s[a..].find(&format!("</{t}>"))?].trim())
}

fn editions(xml: &str) -> Vec<Edition> {
    xml.split("<IMAGE INDEX=\"").skip(1).filter_map(|s| {
        let index = s.split('"').next()?.parse().ok()?;
        let s = s.split("</IMAGE>").next()?;
        let win = tag(s, "WINDOWS")?;
        let build = tag(win, "BUILD")?.parse().ok()?;
        let name = ["DISPLAYNAME", "NAME"].iter().find_map(|t| tag(s, t).filter(|n| !n.is_empty()));
        let name = name.map(|n| n.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")).unwrap_or_else(|| format!("Windows {}", if build >= 22000 { 11 } else { 10 }));
        Some(Edition { index, name, build, bytes: tag(s, "TOTALBYTES")?.parse().ok()?, x64: tag(win, "ARCH") == Some("9") })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_edicoes() {
        let x = "<WIM><TOTALBYTES>9</TOTALBYTES><IMAGE INDEX=\"1\"><TOTALBYTES>15000000000</TOTALBYTES><WINDOWS><ARCH>9</ARCH><VERSION><MAJOR>10</MAJOR><BUILD>26100</BUILD></VERSION></WINDOWS><NAME>Windows 11 Home</NAME></IMAGE><IMAGE INDEX=\"6\"><TOTALBYTES>1</TOTALBYTES><WINDOWS><ARCH>12</ARCH><VERSION><BUILD>19045</BUILD></VERSION></WINDOWS></IMAGE></WIM>";
        let e = editions(x);
        assert_eq!((e[0].index, e[0].name.as_str(), e[0].build, e[0].x64), (1, "Windows 11 Home", 26100, true));
        assert_eq!((e[1].index, e[1].name.as_str(), e[1].x64), (6, "Windows 10", false));
    }
}

//! Cofre: senha -> Argon2id -> chave que embrulha a chave mestra.
//! Cada pacote usa uma subchave propria e blocos ChaCha20-Poly1305 numerados,
//! entao bloco trocado, adulterado ou arquivo cortado e sempre detectado.
use anyhow::{anyhow, bail, Context, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, KeyInit};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

const CHUNK: usize = 1 << 20;
const TAG: usize = 16;
/// Partes de 2 GB: cabem em FAT32, que nao aceita arquivo acima de 4 GB.
pub const PART_SIZE: u64 = 2 << 30;
const HEADER: &str = "cofre.json";
const KDF_MEM_KIB: u32 = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct Slot {
    kind: String,
    salt: String,
    wrapped: String,
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    mem_kib: u32,
    passes: u32,
    slots: Vec<Slot>,
}

pub struct Vault {
    pub dir: PathBuf,
    master: Zeroizing<[u8; 32]>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("gerador aleatorio do Windows falhou");
    b
}

fn kek(secret: &str, salt: &[u8], mem: u32, passes: u32) -> Result<Zeroizing<[u8; 32]>> {
    let mut k = Zeroizing::new([0u8; 32]);
    let params = Params::new(mem, passes, 1, Some(32)).map_err(|e| anyhow!("{e}"))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret.as_bytes(), salt, k.as_mut())
        .map_err(|e| anyhow!("{e}"))?;
    Ok(k)
}

/// Tira espacos e hifens e aceita minusculas no codigo de recuperacao.
fn normalize_code(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase()
}

fn new_recovery_code() -> String {
    // 32 simbolos sem 0/O/1/I: 5 bits cada, 30 simbolos = 150 bits.
    const ABC: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let r = random::<30>();
    let s: Vec<char> = r.iter().map(|b| ABC[(b & 31) as usize] as char).collect();
    s.chunks(5).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

impl Vault {
    pub fn exists(dir: &Path) -> bool {
        dir.join(HEADER).is_file()
    }

    /// Cria o cofre e devolve tambem o codigo de recuperacao (mostrado uma unica vez).
    pub fn create(dir: &Path, password: &str) -> Result<(Vault, String)> {
        if password.chars().count() < 8 {
            bail!("a senha precisa ter pelo menos 8 caracteres");
        }
        if Self::exists(dir) {
            bail!("já existe um backup em {}", dir.display());
        }
        fs::create_dir_all(dir)?;
        let master = Zeroizing::new(random::<32>());
        let code = new_recovery_code();
        let mut slots = vec![];
        for (kind, secret) in [("senha", password.to_string()), ("recuperacao", normalize_code(&code))] {
            let secret = Zeroizing::new(secret);
            let salt = random::<16>();
            let k = kek(&secret, &salt, KDF_MEM_KIB, 3)?;
            // Nonce zero e seguro aqui: o sal aleatorio torna cada chave de uso unico.
            let wrapped = ChaCha20Poly1305::new(k.as_ref().into())
                .encrypt(&[0u8; 12].into(), master.as_ref())
                .map_err(|_| anyhow!("falha ao criar o cofre"))?;
            slots.push(Slot { kind: kind.into(), salt: B64.encode(salt), wrapped: B64.encode(wrapped) });
        }
        let h = Header { format: 1, mem_kib: KDF_MEM_KIB, passes: 3, slots };
        write_synced(&dir.join(HEADER), &serde_json::to_vec_pretty(&h)?)?;
        Ok((Vault { dir: dir.into(), master }, code))
    }

    /// Abre com a senha ou com o codigo de recuperacao.
    pub fn open(dir: &Path, secret: &str) -> Result<Vault> {
        let raw = fs::read(dir.join(HEADER)).context("não achei um backup do Intacto nessa pasta")?;
        let h: Header = serde_json::from_slice(&raw).context("cabeçalho do cofre danificado")?;
        if h.format != 1 {
            bail!("backup feito por uma versão mais nova do Intacto");
        }
        if h.mem_kib > 1 << 20 || h.passes > 20 {
            bail!("cabeçalho do cofre inválido");
        }
        for s in &h.slots {
            let secret = Zeroizing::new(if s.kind == "recuperacao" { normalize_code(secret) } else { secret.to_string() });
            let k = kek(&secret, &B64.decode(&s.salt)?, h.mem_kib, h.passes)?;
            let opened = ChaCha20Poly1305::new(k.as_ref().into())
                .decrypt(&[0u8; 12].into(), B64.decode(&s.wrapped)?.as_ref());
            if let Ok(mut m) = opened {
                if m.len() != 32 {
                    bail!("cofre danificado");
                }
                let mut master = Zeroizing::new([0u8; 32]);
                master.copy_from_slice(&m);
                m.zeroize();
                return Ok(Vault { dir: dir.into(), master });
            }
        }
        bail!("senha ou código de recuperação incorreto")
    }

    fn cipher(&self, name: &str, id: &[u8; 16]) -> ChaCha20Poly1305 {
        let mut h = blake3::Hasher::new_keyed(&self.master);
        h.update(b"intacto pacote v1\0");
        h.update(id);
        h.update(name.as_bytes());
        ChaCha20Poly1305::new(h.finalize().as_bytes().into())
    }

    pub fn writer(&self, name: &str) -> Result<EncWriter> {
        self.writer_with_part(name, PART_SIZE)
    }

    pub fn writer_with_part(&self, name: &str, part: u64) -> Result<EncWriter> {
        let id = random::<16>();
        let mut out = SplitWriter::new(self.dir.join(name), part)?;
        out.write_all(&id)?;
        Ok(EncWriter { cipher: self.cipher(name, &id), out, buf: Vec::with_capacity(CHUNK), n: 0 })
    }

    pub fn reader(&self, name: &str) -> Result<DecReader> {
        let mut inp = SplitReader::new(self.dir.join(name))?;
        let mut id = [0u8; 16];
        inp.read_exact(&mut id).context("pacote cortado")?;
        Ok(DecReader { cipher: self.cipher(name, &id), inp, buf: vec![], pos: 0, n: 0, done: false })
    }
}

/// Grava em arquivo temporario, forca ir para o disco e so entao troca o nome.
pub fn write_synced(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    Ok(())
}

fn nonce(n: u64, last: bool) -> [u8; 12] {
    let mut x = [0u8; 12];
    x[..8].copy_from_slice(&n.to_le_bytes());
    x[11] = last as u8;
    x
}

fn part_path(base: &Path, i: u32) -> PathBuf {
    let mut s = base.as_os_str().to_owned();
    s.push(format!(".{i:03}"));
    s.into()
}

struct SplitWriter {
    base: PathBuf,
    limit: u64,
    part: u32,
    used: u64,
    f: BufWriter<File>,
}

impl SplitWriter {
    fn new(base: PathBuf, limit: u64) -> Result<Self> {
        let f = File::create_new(part_path(&base, 1)).with_context(|| format!("criar {}", base.display()))?;
        Ok(Self { base, limit, part: 1, used: 0, f: BufWriter::new(f) })
    }
    fn finish(&mut self) -> io::Result<()> {
        self.f.flush()?;
        self.f.get_ref().sync_all()
    }
}

impl Write for SplitWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.used == self.limit {
            self.finish()?;
            self.part += 1;
            self.used = 0;
            self.f = BufWriter::new(File::create_new(part_path(&self.base, self.part))?);
        }
        let n = b.len().min((self.limit - self.used) as usize);
        let n = self.f.write(&b[..n])?;
        self.used += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.f.flush()
    }
}

struct SplitReader {
    base: PathBuf,
    part: u32,
    f: BufReader<File>,
}

impl SplitReader {
    fn new(base: PathBuf) -> Result<Self> {
        let f = File::open(part_path(&base, 1)).with_context(|| format!("abrir {}", base.display()))?;
        Ok(Self { base, part: 1, f: BufReader::new(f) })
    }
}

impl Read for SplitReader {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.f.read(b)?;
            if n > 0 || b.is_empty() {
                return Ok(n);
            }
            let next = part_path(&self.base, self.part + 1);
            if !next.exists() {
                return Ok(0);
            }
            self.part += 1;
            self.f = BufReader::new(File::open(next)?);
        }
    }
}

pub struct EncWriter {
    cipher: ChaCha20Poly1305,
    out: SplitWriter,
    buf: Vec<u8>,
    n: u64,
}

impl EncWriter {
    fn seal(&mut self, last: bool) -> io::Result<()> {
        let c = self
            .cipher
            .encrypt(&nonce(self.n, last).into(), self.buf.as_ref())
            .map_err(|_| io::Error::other("falha ao criptografar"))?;
        self.n += 1;
        self.buf.clear();
        self.out.write_all(&c)
    }
    /// Sem chamar isto o pacote fica invalido de proposito (backup interrompido).
    pub fn finish(mut self) -> io::Result<()> {
        self.seal(true)?;
        self.out.finish()
    }
}

impl Write for EncWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        // So fecha o bloco cheio quando chega mais dado: o ultimo precisa da marca de fim.
        if self.buf.len() == CHUNK {
            self.seal(false)?;
        }
        let n = b.len().min(CHUNK - self.buf.len());
        self.buf.extend_from_slice(&b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct DecReader {
    cipher: ChaCha20Poly1305,
    inp: SplitReader,
    buf: Vec<u8>,
    pos: usize,
    n: u64,
    done: bool,
}

impl Read for DecReader {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        while self.pos == self.buf.len() {
            if self.done {
                return Ok(0);
            }
            let mut enc = Vec::with_capacity(CHUNK + TAG);
            (&mut self.inp).take((CHUNK + TAG) as u64).read_to_end(&mut enc)?;
            let bad = || io::Error::new(io::ErrorKind::InvalidData, "pacote danificado, adulterado ou incompleto");
            self.buf = match self.cipher.decrypt(&nonce(self.n, false).into(), enc.as_ref()) {
                Ok(p) => p,
                Err(_) => {
                    let p = self.cipher.decrypt(&nonce(self.n, true).into(), enc.as_ref()).map_err(|_| bad())?;
                    self.done = true;
                    if self.inp.read(&mut [0u8; 1])? != 0 {
                        return Err(bad());
                    }
                    p
                }
            };
            self.n += 1;
            self.pos = 0;
        }
        let n = b.len().min(self.buf.len() - self.pos);
        b[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

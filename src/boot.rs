//! Monta os arquivos de boot do pendrive a partir da ISO da pessoa. Nada da Microsoft vem com o app.
use crate::iso::Iso;
use crate::vault::write_synced;
use anyhow::{bail, Context, Result};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;
/// Menor build cujo WinPE sabemos que tem o que o app usa.
const MIN_BUILD: u32 = 17763;

pub fn hidden(exe: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(exe);
    c.creation_flags(NO_WINDOW);
    c
}

/// Pasta com `wimlib-imagex.exe`: ao lado do app, ou a do projeto em desenvolvimento.
pub fn wimlib() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let near = exe.parent().unwrap().join("ferramentas\\wimlib\\wimlib-imagex.exe");
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("ferramentas\\wimlib\\wimlib-imagex.exe");
    let missing = if cfg!(debug_assertions) {
        "falta o wimlib: rode tools\\wimlib.ps1"
    } else {
        "falta a pasta `ferramentas` ao lado do Intacto.exe"
    };
    [near, dev].into_iter().find(|p| p.is_file()).context(missing)
}

/// Roda e devolve a saida; em erro, a mensagem do proprio programa.
pub fn output(c: &mut Command) -> Result<String> {
    let name = Path::new(c.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let o = c.output().with_context(|| format!("abrir {name}"))?;
    if !o.status.success() {
        let e = [o.stderr, o.stdout].concat();
        let e = String::from_utf8_lossy(&e);
        let tail: Vec<&str> = e.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        bail!("{name}: {}", tail[tail.len().saturating_sub(4)..].join(" "));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Cria em `out` (pasta nova) a parte de boot. `app` e o Intacto.exe que vai abrir no boot.
pub fn build(iso: &mut Iso, app: &Path, out: &Path, tick: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
    let ed = &iso.windows()?.editions[0];
    if !ed.x64 || ed.build < MIN_BUILD {
        bail!("para o boot, use uma ISO do Windows 10 (1809 ou mais novo) ou 11, de 64 bits");
    }
    fs::create_dir(out).with_context(|| format!("criar {}", out.display()))?;
    for (from, needed) in [("efi", true), ("boot\\boot.sdi", true), ("boot\\bcd", false), ("bootmgr", false), ("bootmgr.efi", false), ("sources\\boot.wim", true)] {
        match iso.find(from)? {
            Some(e) => {
                let to = out.join(from);
                fs::create_dir_all(to.parent().unwrap())?;
                iso.extract(&e, &to, tick)?;
            }
            None if needed => bail!("esta ISO não dá boot (falta {from})"),
            None => {}
        }
    }
    if !out.join("efi\\boot\\bootx64.efi").is_file() {
        bail!("esta ISO não dá boot em UEFI");
    }
    inject(&out.join("sources\\boot.wim"), app)
}

/// Coloca o app dentro do WinPE e faz ele abrir no lugar do instalador.
fn inject(wim: &Path, app: &Path) -> Result<()> {
    let wl = wimlib()?;
    // O arquivo de comandos do wimlib usa aspas; caminho do Windows nunca tem aspas.
    let q = |p: &Path| format!("\"{}\"", p.display());
    let ini = wim.with_extension("ini");
    write_synced(&ini, b"[LaunchApps]\r\n%SYSTEMROOT%\\System32\\wpeinit.exe\r\n%SYSTEMDRIVE%\\Intacto\\Intacto.exe\r\n")?;
    let mut cmd = format!("add {} \"\\Windows\\System32\\winpeshl.ini\"\nadd {} \"\\Intacto\\Intacto.exe\"\n", q(&ini), q(app));
    for f in ["wimlib-imagex.exe", "libwim-15.dll"] {
        cmd += &format!("add {} \"\\Intacto\\ferramentas\\wimlib\\{f}\"\n", q(&wl.with_file_name(f)));
    }
    // O pendrive abre no idioma de quem o criou.
    let lang = wim.with_extension("idioma.txt");
    write_synced(&lang, crate::i18n::code().as_bytes())?;
    cmd += &format!("add {} \"\\Intacto\\idioma.txt\"\n", q(&lang));
    // Fontes da tela: copiadas deste Windows, que a pessoa ja tem. Sem elas o app usa Tahoma.
    let fonts = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?).join("Fonts");
    for f in ["segoeui.ttf", "segoeuib.ttf", "seguisb.ttf", "bahnschrift.ttf", "consola.ttf"] {
        if fonts.join(f).is_file() {
            cmd += &format!("add {} \"\\Windows\\Fonts\\{f}\"\n", q(&fonts.join(f)));
        }
    }
    // Resposta automatica do instalador: nao pode rodar sozinha no nosso boot.
    cmd += "delete --force \"\\autounattend.xml\"\ndelete --force \"\\unattend.xml\"\n";
    let list = wim.with_extension("txt");
    write_synced(&list, cmd.as_bytes())?;
    // A imagem que da boot: a marcada no WIM (nas ISOs oficiais e a 2, o instalador).
    let head = {
        use std::io::Read;
        let mut b = [0u8; 124];
        fs::File::open(wim)?.read_exact(&mut b)?;
        u32::from_le_bytes(b[120..124].try_into().unwrap()).max(1)
    };
    let r = output(hidden(&wl).arg("update").arg(wim).arg(head.to_string()).stdin(fs::File::open(&list)?));
    let _ = (fs::remove_file(&ini), fs::remove_file(&list), fs::remove_file(&lang));
    r.context("preparar o boot")?;
    Ok(())
}

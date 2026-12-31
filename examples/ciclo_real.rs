//! Backup + conferencia + restauracao de um item real numa pasta isolada (arg 1 = pasta vazia, arg 2 = id).
//! Nunca escreve no perfil verdadeiro nem no Gerenciador de Credenciais.
use intacto::{backup::*, catalog, restore, roots::Roots, scan, secrets, vault::Vault};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::atomic::AtomicBool, time::Instant};

fn hashes(base: &std::path::Path, s: &catalog::Source) -> BTreeMap<String, blake3::Hash> {
    let mut m = BTreeMap::new();
    scan::walk(base, s, None, &mut |e| {
        if let scan::Entry::File(r, p, _) = e {
            if let Ok(d) = fs::read(p) { m.insert(r.to_string(), blake3::hash(&d)); }
        }
        Ok(())
    }).unwrap();
    m
}

fn main() -> anyhow::Result<()> {
    let base = PathBuf::from(std::env::args().nth(1).expect("pasta"));
    let id = std::env::args().nth(2).expect("id");
    anyhow::ensure!(fs::read_dir(&base)?.next().is_none(), "a pasta tem de estar vazia");
    let cat = catalog::load();
    let mut real = Roots::system();
    real.credentials = false;
    let items: Vec<_> = scan::scan(&cat, &real).into_iter().filter(|i| i.id == id).collect();
    anyhow::ensure!(items.len() == 1, "item nao encontrado");
    println!("{} | abertos: {:?}", items[0].name, open_apps(&items));
    let c = AtomicBool::new(false);
    let pr = Progress { tick: &|_, _| (), cancel: &c };
    let mut r = [0u8; 24];
    getrandom::fill(&mut r).unwrap();
    let pw: String = r.iter().map(|b| format!("{b:02x}")).collect();
    let (v, _) = Vault::create(&base.join("cofre"), &pw)?;
    let t = Instant::now();
    let m = backup(&v, &items, &real, &cat, vec![], vec![], &pr)?;
    let s = &m.saved[0];
    println!("backup {:.1}s: {} arquivos, {:.0} MB, {} chaves, {} avisos", t.elapsed().as_secs_f32(), s.files, s.bytes as f64 / 1e6, s.keys, s.problems.len());
    for p in s.problems.iter().take(5) { println!("  aviso: {p}"); }
    let size: u64 = fs::read_dir(&v.dir)?.flatten().map(|e| e.metadata().unwrap().len()).sum();
    println!("cofre: {:.0} MB", size as f64 / 1e6);
    let t = Instant::now();
    verify(&v, &pr)?;
    println!("conferencia {:.1}s ok", t.elapsed().as_secs_f32());
    let novo = Roots::sandbox(&base.join("novo"));
    let t = Instant::now();
    let r = restore::restore_item(&v, s, &novo, &pr)?;
    println!("restauracao {:.1}s: {} arquivos, avisos {:?}", t.elapsed().as_secs_f32(), r.files, r.problems);
    for src in &s.item.sources {
        let (a, b) = (real.resolve(&src.root, &src.path)?, novo.resolve(&src.root, &src.path)?);
        let (ha, hb) = (hashes(&a, src), hashes(&b, src));
        let dif: Vec<_> = ha.iter().filter(|(k, h)| hb.get(*k) != Some(h)).map(|x| x.0).collect();
        println!("{}: {} originais, {} restaurados, diferentes: {:?}", src.path, ha.len(), hb.len(), &dif[..dif.len().min(8)]);
        for k in ha.keys().filter(|k| k.ends_with("Local State")) {
            let same = secrets::read_state_key(&a.join(k))? == secrets::read_state_key(&b.join(k))?;
            println!("  chave de login de '{k}' igual a original: {same}");
        }
    }
    Ok(())
}

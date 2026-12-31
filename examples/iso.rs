//! So leitura: mostra o que ha numa ISO. Com um segundo argumento, extrai `sources\boot.wim`, `efi` e `boot` para la.
use intacto::iso::Iso;
use std::path::Path;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    let mut iso = Iso::open(Path::new(&a[1]))?;
    println!("{:#?}\n{:?}", iso.windows()?, t.elapsed());
    if let Some(to) = a.get(2) {
        for p in ["efi", "boot", "bootmgr", "bootmgr.efi", "autounattend.xml", "sources\\boot.wim", "sources\\$OEM$"] {
            let Some(e) = iso.find(p)? else { println!("sem {p}"); continue };
            let d = Path::new(to).join(p);
            std::fs::create_dir_all(d.parent().unwrap())?;
            iso.extract(&e, &d, &mut |_| Ok(()))?;
        }
        println!("extraido {:?}", t.elapsed());
    }
    Ok(())
}

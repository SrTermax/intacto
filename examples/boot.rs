//! Monta os arquivos de boot numa pasta nova. Uso: boot <iso> <Intacto.exe> <pasta>
use std::path::Path;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    intacto::boot::build(&mut intacto::iso::Iso::open(Path::new(&a[1]))?, Path::new(&a[2]), Path::new(&a[3]), &mut |_| Ok(()))?;
    println!("pronto em {:?}", t.elapsed());
    Ok(())
}

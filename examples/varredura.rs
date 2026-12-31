//! Mostra o que o Intacto encontra neste PC. So leitura.
use intacto::{backup, catalog, games, programs, roots::Roots, scan};
fn main() {
    let t = std::time::Instant::now();
    let roots = Roots::system();
    let mut items = scan::scan(&catalog::load(), &roots);
    println!("varredura em {:.1}s", t.elapsed().as_secs_f32());
    items.sort_by(|a, b| (!a.recommended, &a.category, b.bytes).cmp(&(!b.recommended, &b.category, a.bytes)));
    for i in &items {
        println!("[{}] {:<18} {:<36} {:>9.1} MB {:>7} arq  {}", if i.recommended { 'x' } else { ' ' }, i.category, i.name, i.bytes as f64 / 1e6, i.files, i.note);
    }
    let m: u64 = items.iter().filter(|i| i.recommended).map(|i| i.bytes).sum();
    println!("marcados: {:.1} GB | abertos agora: {:?}", m as f64 / 1e9, backup::open_apps(&items));
    for g in games::list(&roots) {
        println!("jogo {:<44} {:>6.1} GB {} {}", g.name, g.bytes as f64 / 1e9, g.store, if g.on_system_drive { "<- NO DISCO DO WINDOWS" } else { "" });
    }
    println!("programas instalados: {}", programs::list().len());
}

//! So leitura: o que a troca faria num disco. Nada e alterado.
use intacto::{swap, win};
use std::path::Path;
fn main() {
    let v = std::env::args().nth(1).unwrap_or("C:\\".into());
    let p = Path::new(&v);
    println!("windows={} diario={:?} livre={:.0} GB", swap::has_windows(p), swap::read_journal(p).map(|j| j.map(|j| j.phase)), win::free_space(p).unwrap_or(0) as f64 / 1e9);
    for k in swap::find_games(p) {
        println!("{} {:>7.1} GB  {}  [{}]", if k.game { "FICA " } else { "opcao" }, k.bytes as f64 / 1e9, k.rel, k.name);
    }
}

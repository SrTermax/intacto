use std::fmt::Write;

fn main() {
    // As telas usam @tr("texto em português"); a tradução vem de ../i18n/en.json, a mesma tabela do motor.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("traducoes");
    let po_dir = out.join("en").join("LC_MESSAGES");
    std::fs::create_dir_all(&po_dir).unwrap();
    let table: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&std::fs::read_to_string("../i18n/en.json").unwrap()).unwrap();
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    let mut po = String::from("msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n");
    for (k, v) in &table {
        if let Some(v) = v.as_str() {
            writeln!(po, "msgid \"{}\"\nmsgstr \"{}\"\n", q(k), q(v)).unwrap();
        }
    }
    std::fs::write(po_dir.join(format!("{}.po", std::env::var("CARGO_PKG_NAME").unwrap())), po).unwrap();
    println!("cargo:rerun-if-changed=../i18n/en.json");

    let cfg = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations(out)
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", cfg).unwrap();
    println!("cargo:rerun-if-changed=assets/intacto.ico");
    println!("cargo:rerun-if-changed=intacto.manifest");
    winresource::WindowsResource::new()
        .set_icon("assets/intacto.ico")
        .set_manifest_file("intacto.manifest")
        .set("ProductName", "Intacto")
        .set("FileDescription", "Intacto")
        .compile()
        .unwrap();
}

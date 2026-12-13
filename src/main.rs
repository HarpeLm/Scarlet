use std::env;
use std::fs;

use navigateur::{parse_html, parse_html_bytes};

fn main() {
    let args: Vec<String> = env::args().collect();
    let (doc, errors) = if let Some(path) = args.get(1) {
        let bytes = fs::read(path).unwrap_or_else(|err| {
            eprintln!("Impossible de lire {path}: {err}");
            std::process::exit(1);
        });
        let (doc, enc, errors) = parse_html_bytes(&bytes);
        println!("=== Encodage détecté : {enc:?} ===");
        (doc, errors)
    } else {
        let demo = r#"<!DOCTYPE html>
<html lang="fr">
  <head>
    <meta charset="utf-8">
    <title>Scarlet &amp; Rust</title>
  </head>
  <body>
    <h1>Bienvenue sur Scarlet</h1>
    <p>Premier paragraphe <b>gras <i>et italique</b> corrigé</i>.
    <div>Bloc suivant avec <br> saut de ligne.</div>
  </body>
</html>"#;
        parse_html(demo)
    };

    println!(
        "=== Arbre DOM (quirks: {:?}, {} nœuds) ===",
        doc.quirks_mode,
        doc.len()
    );
    print!("{}", doc.pretty_print());

    if !errors.is_empty() {
        println!("\n=== Erreurs de parsing ({}) ===", errors.len());
        for err in errors {
            println!("  [{}:{}] {}", err.line, err.col, err.message);
        }
    }
}

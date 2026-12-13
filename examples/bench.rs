use std::time::Instant;

use navigateur::{StreamingHtmlParser, parse_html, parse_html_bytes};

fn main() {
    let sample_block = r#"<section class="card" data-id="42">
        <h2>Article &amp; Analyse</h2>
        <p>Un paragraphe avec <b>du gras <i>et de l'italique</b> corrigé</i> &eacute;crit en Rust.</p>
        <table><tr><td>Cellule 1</td><td>Cellule 2</td></tr></table>
        <svg viewbox="0 0 100 100"><circle cx="50" cy="50" r="40"/></svg>
    </section>"#;

    let mut big_html = String::from(
        "<!DOCTYPE html><html lang=\"fr\"><head><meta charset=\"utf-8\"><title>Bench</title></head><body>",
    );
    for _ in 0..200 {
        big_html.push_str(sample_block);
    }
    big_html.push_str("</body></html>");

    let bytes = big_html.as_bytes();
    let iterations = 100;
    let total_mb = (bytes.len() * iterations) as f64 / (1024.0 * 1024.0);

    // 1. parse_html (&str)
    let start = Instant::now();
    let mut node_count = 0usize;
    for _ in 0..iterations {
        let (doc, _) = parse_html(&big_html);
        node_count = doc.len();
    }
    let elapsed = start.elapsed();
    println!(
        "parse_html (&str):         {:.2} ms pour {:.2} MiB ({:.1} MiB/s, {} nœuds/doc)",
        elapsed.as_secs_f64() * 1000.0,
        total_mb,
        total_mb / elapsed.as_secs_f64(),
        node_count
    );

    // 2. parse_html_bytes (BOM + meta charset + décodage)
    let start = Instant::now();
    for _ in 0..iterations {
        let (doc, _, _) = parse_html_bytes(bytes);
        node_count = doc.len();
    }
    let elapsed = start.elapsed();
    println!(
        "parse_html_bytes (&[u8]):  {:.2} ms pour {:.2} MiB ({:.1} MiB/s, {} nœuds/doc)",
        elapsed.as_secs_f64() * 1000.0,
        total_mb,
        total_mb / elapsed.as_secs_f64(),
        node_count
    );

    // 3. StreamingHtmlParser (chunks de 4 KiB)
    let start = Instant::now();
    for _ in 0..iterations {
        let mut parser = StreamingHtmlParser::new();
        for chunk in bytes.chunks(4096) {
            parser.feed(chunk);
        }
        let (doc, _, _) = parser.finish();
        node_count = doc.len();
    }
    let elapsed = start.elapsed();
    println!(
        "StreamingHtmlParser (4K):  {:.2} ms pour {:.2} MiB ({:.1} MiB/s, {} nœuds/doc)",
        elapsed.as_secs_f64() * 1000.0,
        total_mb,
        total_mb / elapsed.as_secs_f64(),
        node_count
    );
}

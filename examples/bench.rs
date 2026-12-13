use std::time::Instant;

use navigateur::css::{Color, Viewport, compute_styles};
use navigateur::layout::{build_layout_tree, layout_tree};
use navigateur::paint::{Framebuffer, build_display_list};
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

    // 4. Pipeline complet CSS Cascade + Layout + Paint (1280x720) sur page ~1000 nœuds
    let mut styled_page = String::from(
        r#"<!DOCTYPE html><html><head><style>
        :root { --bg: #f5f5f5; --accent: #2563eb; }
        body { margin: 0; background-color: var(--bg); font-size: 16px; }
        .grid { display: flex; flex-wrap: wrap; gap: 12px; padding: 16px; }
        .card { width: calc(25% - 12px); padding: 12px; border: 1px solid #d4d4d8; background-color: white; border-radius: 6px; }
        .card > h3 { color: var(--accent); margin: 0 0 8px 0; }
        .card p:nth-child(even) { color: #52525b; }
        </style></head><body><div class="grid">"#,
    );
    for i in 0..160 {
        styled_page.push_str(&format!(
            "<article class=\"card\"><h3>Carte {i}</h3><p>Texte de rendu Scarlet.</p></article>"
        ));
    }
    styled_page.push_str("</div></body></html>");

    let vp = Viewport {
        width: 1280.0,
        height: 720.0,
    };
    let (styled_doc, _) = parse_html(&styled_page);
    let page_nodes = styled_doc.len();
    let pipe_iters = 50;

    let t_css = Instant::now();
    let mut last_styled = None;
    for _ in 0..pipe_iters {
        last_styled = Some(compute_styles(&styled_doc, vp));
    }
    let css_ms = t_css.elapsed().as_secs_f64() * 1000.0 / pipe_iters as f64;
    let styled_tree = last_styled.unwrap();

    let t_layout = Instant::now();
    let mut last_layout = None;
    for _ in 0..pipe_iters {
        if let Some(mut lb) = build_layout_tree(&styled_doc, &styled_tree) {
            layout_tree(&mut lb, vp);
            last_layout = Some(lb);
        }
    }
    let layout_ms = t_layout.elapsed().as_secs_f64() * 1000.0 / pipe_iters as f64;
    let layout_root = last_layout.unwrap();

    let t_paint = Instant::now();
    for _ in 0..pipe_iters {
        let dl = build_display_list(&layout_root);
        let mut fb = Framebuffer::new(1280, 720, Color::rgb(255, 255, 255));
        fb.paint(&dl);
    }
    let paint_ms = t_paint.elapsed().as_secs_f64() * 1000.0 / pipe_iters as f64;

    println!(
        "\n--- Pipeline CSS + Layout + Paint ({page_nodes} nœuds, 1280x720) ---\n\
         CSS Cascade:  {css_ms:.2} ms/page\n\
         Layout:       {layout_ms:.2} ms/page\n\
         Paint (CPU):  {paint_ms:.2} ms/page\n\
         Total:        {:.2} ms/page",
        css_ms + layout_ms + paint_ms
    );
}

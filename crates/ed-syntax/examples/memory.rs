//! 大きな文書の構文木のメモリの目安（`/usr/bin/time -l` と一緒に使う）。引数: rust|json と MB。
fn main() {
    let mut args = std::env::args().skip(1);
    let kind = args.next().unwrap_or_else(|| "json".into());
    let mb: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(50);
    let unit = if kind == "rust" {
        "fn area(p: &Point) -> f64 {\n    let s = \"吾輩は猫である\";\n    p.x * p.y + s.len() as f64\n}\n\n"
    } else {
        "\t{\"id\": 12345, \"name\": \"吾輩は猫である\", \"tags\": [\"a\", \"b\"], \"ok\": true, \"n\": null},\n"
    };
    let mut src = String::from(if kind == "rust" { "" } else { "[\n" });
    while src.len() < mb * 1024 * 1024 {
        src.push_str(unit);
    }
    if kind != "rust" {
        src.push_str("\t{}\n]\n");
    }
    let language = if kind == "rust" { ed_syntax::Language::Rust } else { ed_syntax::Language::Json };
    let mut add = ed_core::AddBuffer::new();
    let text = ed_core::Text::from_str(&src, &mut add);
    drop(src);
    let mut doc = ed_syntax::SyntaxDocument::new(language).unwrap();
    let start = std::time::Instant::now();
    doc.update(&text, &mut || false);
    println!("{kind} {mb} MB: parsed in {:?}", start.elapsed());
}

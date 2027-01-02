//! Read a saved page and print its Markdown and how long it took: `read_page <file.html> <url> [--time | --links]`.
//! With `--hostile`, time the worst pages known instead.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let u = |s: &str| url::Url::parse(s).expect("an address");
    if a.first().is_some_and(|x| x == "--hostile") {
        for (name, html) in [
            ("nested div", "<div>".repeat(50_000)),
            ("nested table", "<table><tr><td>".repeat(5_000)),
            (
                "huge spans",
                "<table><tr>".to_string()
                    + &"<td colspan=99999999 rowspan=99999999>x".repeat(2_000),
            ),
            (
                "span rows",
                format!(
                    "<table>{}</table>",
                    "<tr><td rowspan=60 colspan=60>x</td><td>y</td></tr>".repeat(3_000)
                ),
            ),
            ("links", "<p>a<a href=/x>b</a>. ".repeat(20_000)),
            (
                "one paragraph",
                format!("<p>{}", "a<a href=/x>b</a>. ".repeat(20_000)),
            ),
            ("open b", "<b>".repeat(20_000)),
            ("open p b", "<p><b>".repeat(5_000)),
        ] {
            let t = std::time::Instant::now();
            let p = nafs_crawl::extract(&html, &u("https://a.org/x"));
            println!(
                "{name:14} {:>7} kB {:>8.1} ms {} words",
                html.len() / 1000,
                t.elapsed().as_secs_f64() * 1e3,
                p.words
            );
        }
        return;
    }
    let html = std::fs::read_to_string(&a[0]).expect("a readable file");
    let t = std::time::Instant::now();
    let p = nafs_crawl::extract(&html, &u(&a[1]));
    let ms = t.elapsed().as_secs_f64() * 1e3;
    if a.iter().any(|x| x == "--links") {
        println!("{}", serde_json::to_string(&p).expect("a page"));
    } else if !a.iter().any(|x| x == "--time") {
        println!("{}", p.markdown);
    }
    eprintln!(
        "{} | {:?} | {} words | {} links | {} facts | {} headings | {} kB in {ms:.1} ms",
        p.title,
        p.kind,
        p.words,
        p.links.len(),
        p.facts.len(),
        p.outline.len(),
        html.len() / 1000
    );
}

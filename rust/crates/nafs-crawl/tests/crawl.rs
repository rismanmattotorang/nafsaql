//! Whole crawls against sites held in memory, and the real fetcher against a server on this machine that misbehaves.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use nafs_crawl::fetch::BoxFuture;
use nafs_crawl::*;
use url::Url;

#[derive(Default)]
struct Site {
    pages: HashMap<String, (String, String)>,
    robots: Option<Result<String, FetchError>>,
    /// Path asked for, path the server redirects to.
    moved: HashMap<String, String>,
    asked: Mutex<Vec<String>>,
}

impl Site {
    fn page(mut self, path: &str, html: impl Into<String>) -> Site {
        self.pages
            .insert(path.into(), ("text/html".into(), html.into()));
        self
    }
}

impl Fetch for Site {
    fn get<'a>(
        &'a self,
        url: &'a Url,
        v: &'a Validators,
        _: usize,
    ) -> BoxFuture<'a, Result<Fetched, FetchError>> {
        Box::pin(async move {
            let moved = self.moved.get(url.path()).map(|p| url.join(p).unwrap());
            let url = moved.as_ref().unwrap_or(url);
            let ok = |t: &str, b: &str, tag: Option<String>| Fetched {
                url: url.clone(),
                status: 200,
                content_type: t.into(),
                body: b.as_bytes().to_vec(),
                validators: Validators {
                    etag: tag,
                    last_modified: None,
                },
            };
            if url.path() == "/robots.txt" {
                return match &self.robots {
                    None => Err(FetchError::Gone),
                    Some(Ok(t)) => Ok(ok("text/plain", t, None)),
                    Some(Err(e)) => Err(e.clone()),
                };
            }
            self.asked.lock().unwrap().push(url.path().into());
            let (t, b) = self.pages.get(url.path()).ok_or(FetchError::Gone)?;
            let tag = format!("{}", b.len());
            if v.etag.as_deref() == Some(&tag) {
                return Ok(Fetched {
                    status: 304,
                    body: vec![],
                    ..ok(t, "", Some(tag))
                });
            }
            Ok(ok(t, b, Some(tag)))
        })
    }
}

#[derive(Default)]
struct Kept {
    pages: Mutex<Vec<(String, Validators, Vec<Link>)>>,
    words: Mutex<Vec<String>>,
    stop_after: Option<usize>,
}

impl Sink for Kept {
    fn keep<'a>(&'a self, i: Item) -> BoxFuture<'a, Result<Word, (Skip, String)>> {
        Box::pin(async move {
            let links = match i.content {
                Content::Page(p) => p.links,
                Content::File { ext: "ppt", .. } => {
                    return Err((Skip::Unreadable, "the file is damaged".into()))
                }
                _ => vec![],
            };
            self.pages
                .lock()
                .unwrap()
                .push((i.url.path().into(), i.validators, links));
            Ok(Word::New)
        })
    }
    fn unchanged<'a>(&'a self, u: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.words.lock().unwrap().push(format!("same {u}")) })
    }
    fn gone<'a>(&'a self, u: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move { self.words.lock().unwrap().push(format!("gone {u}")) })
    }
    fn progress<'a>(&'a self, _: &'a Progress) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    fn stopped(&self) -> bool {
        self.stop_after
            .is_some_and(|n| self.pages.lock().unwrap().len() >= n)
    }
}

impl Kept {
    fn paths(&self) -> Vec<String> {
        self.pages
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.0.clone())
            .collect()
    }
}

fn spec(path: &str, scope: Scope, max_pages: usize, max_depth: usize) -> Spec {
    Spec {
        start: Url::parse(&format!("https://site.test{path}")).unwrap(),
        scope,
        limits: Limits {
            max_pages,
            max_depth,
            delay_ms: 0,
            ..Default::default()
        },
        criteria: Criteria::default(),
        focus: String::new(),
        picks: vec![],
        only_picks: false,
        agent: "KnowledgePackReader".into(),
        known: vec![],
        taken: HashMap::from([(
            "site.test/taken".to_string(),
            (Skip::Removed, "you removed it".to_string()),
        )]),
    }
}

fn article(title: &str, text: &str, links: &[(&str, &str)]) -> String {
    let l: String = links
        .iter()
        .map(|(h, t)| {
            format!(
                "<p>Here the reader learns more of the <a href=\"{h}\">{t}</a> in some detail.</p>"
            )
        })
        .collect();
    format!(
        "<html lang=en><body><main><h1>{title}</h1><p>{text} {}</p>{l}</main></body></html>",
        "It goes on for a good number of words so that the page counts as text. ".repeat(3)
    )
}

#[tokio::test]
async fn best_first_with_every_reason() {
    let site = Site {
        robots: Some(Ok("User-agent: *\nDisallow: /closed".into())),
        ..Default::default()
    }
    .page(
        "/a",
        article(
            "Barn owls",
            "Owls hunt voles at night.",
            &[
                ("/tax", "income taxes"),
                ("/taken", "owls"),
                ("/voles", "voles that owls hunt at night"),
                ("/closed/x", "owls"),
                ("/gone", "owls hunt"),
                ("/same", "owls night"),
                ("/list", "owls night voles list"),
                ("/thin", "owls"),
                ("/deck.ppt", "owls"),
                ("https://other.test/x", "owls hunt voles"),
            ],
        ),
    )
    .page(
        "/voles",
        article("Voles", "Small animals.", &[("/deep", "deeper")]),
    )
    .page(
        "/same",
        article("Voles", "Small animals.", &[("/deep", "deeper")]),
    )
    .page("/list", article("List of owls", "Names.", &[]))
    .page("/tax", article("Taxes", "Money.", &[]))
    .page("/thin", "<main><h1>x</h1></main>");
    let mut site = site;
    site.pages.insert(
        "/deck.ppt".into(),
        ("application/vnd.ms-powerpoint".into(), "x".into()),
    );
    let mut s = spec("/a", Scope::Linked, 20, 1);
    s.criteria = Criteria {
        exclude: vec!["list of".into()],
        ..Default::default()
    };
    let sink = Kept::default();
    let out = crawl(&s, &site, &SharedWords, &sink).await;
    assert_eq!(sink.paths(), ["/a", "/voles", "/tax"], "{out:?}");
    let why = |p: &str| {
        out.skipped
            .iter()
            .find(|s| s.url.ends_with(p))
            .map(|s| s.reason)
    };
    assert_eq!(why("/closed/x"), Some(Skip::Robots));
    assert_eq!(why("/taken"), Some(Skip::Removed));
    assert_eq!(why("/gone"), Some(Skip::Gone));
    assert_eq!(why("/same"), Some(Skip::Duplicate));
    assert_eq!(why("/list"), Some(Skip::Criteria));
    assert_eq!(why("/thin"), Some(Skip::NoText));
    assert_eq!(why("/deck.ppt"), Some(Skip::Unreadable));
    assert!(out.error.is_none() && out.skipped_total == out.skipped.len());
}

#[tokio::test]
async fn a_book_is_read_in_order_past_the_depth_limit() {
    let mut site = Site::default();
    for i in 1..=8 {
        let next = if i < 8 {
            format!("<link rel=next href=\"c{}.html\">", i + 1)
        } else {
            String::new()
        };
        let html = article(
            &format!("Chapter {i}"),
            &format!("Text of chapter {i}."),
            &[("/elsewhere", "the shop")],
        )
        .replace(
            "<html lang=en>",
            &format!("<html lang=en><head>{next}<meta name=generator content=mkdocs></head>"),
        );
        site = site.page(&format!("/book/c{i}.html"), html);
    }
    let sink = Kept::default();
    let out = crawl(
        &spec("/book/c1.html", Scope::Section, 20, 2),
        &site,
        &SharedWords,
        &sink,
    )
    .await;
    assert_eq!(
        sink.paths(),
        (1..=8)
            .map(|i| format!("/book/c{i}.html"))
            .collect::<Vec<_>>(),
        "{out:?}"
    );
}

/// From the middle of a book: the next pages come before what a chapter mentions in passing, and the table of contents
/// leads to the rest without being stored itself.
#[tokio::test]
async fn a_chapter_is_followed_by_the_next_ones() {
    let mut site = Site::default();
    for i in 1..=14 {
        let next = if i < 14 {
            format!("<link rel=next href=\"c{}.html\">", i + 1)
        } else {
            String::new()
        };
        let head = format!("<html lang=en><head>{next}</head>");
        let html = article(
            &format!("Chapter {i}"),
            &format!("Text of chapter {i}."),
            &[(&format!("/book/c{}.html", 15 - i), "another chapter")],
        )
        .replace("<html lang=en>", &head)
        .replace(
            "</main>",
            "</main><!-- Book generated using mdBook --><iframe src=\"toc.html\"></iframe>",
        );
        site = site.page(&format!("/book/c{i}.html"), html);
    }
    let list: String = (1..=14)
        .map(|i| format!("<li><a href=c{i}.html>Chapter number {i}</a></li>"))
        .collect();
    let site = site.page(
        "/book/toc.html",
        format!("<html><body><!-- Book generated using mdBook --><ol>{list}</ol></body></html>"),
    );
    let sink = Kept::default();
    let out = crawl(
        &spec("/book/c4.html", Scope::Section, 5, 3),
        &site,
        &SharedWords,
        &sink,
    )
    .await;
    assert_eq!(
        sink.paths(),
        (4..=8)
            .map(|i| format!("/book/c{i}.html"))
            .collect::<Vec<_>>(),
        "{out:?}"
    );

    // Checked again with room for more: the unchanged start page is still known to be part of a book.
    let mut more = spec("/book/c4.html", Scope::Section, 7, 3);
    more.known = sink
        .pages
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, (p, v, l))| Known {
            url: format!("https://site.test{p}"),
            validators: v.clone(),
            links: l.clone(),
            depth: i.min(1),
            fresh: false,
        })
        .collect();
    let again = Kept::default();
    crawl(&more, &site, &SharedWords, &again).await;
    assert_eq!(again.paths(), ["/book/c9.html", "/book/c10.html"]);

    let sink = Kept::default();
    crawl(
        &spec("/book/c4.html", Scope::Section, 20, 3),
        &site,
        &SharedWords,
        &sink,
    )
    .await;
    let want: Vec<String> = (4..=14)
        .chain(1..=3)
        .map(|i| format!("/book/c{i}.html"))
        .collect();
    assert_eq!(sink.paths(), want);
}

#[tokio::test]
async fn a_second_crawl_checks_what_is_known_then_looks_for_more() {
    let site = Site::default()
        .page(
            "/a",
            article(
                "A",
                "One.",
                &[("/b", "bees"), ("/c", "cats"), ("/d", "dogs")],
            ),
        )
        .page("/b", article("B", "Two.", &[]))
        .page("/c", article("C", "Three.", &[]));
    let first = Kept::default();
    crawl(
        &spec("/a", Scope::Linked, 2, 1),
        &site,
        &SharedWords,
        &first,
    )
    .await;
    assert_eq!(first.paths(), ["/a", "/b"]);
    let mut s = spec("/a", Scope::Linked, 4, 1);
    s.known = first
        .pages
        .lock()
        .unwrap()
        .iter()
        .map(|(p, v, l)| Known {
            url: format!("https://site.test{p}"),
            validators: v.clone(),
            links: l.clone(),
            depth: 0,
            fresh: false,
        })
        .collect();
    let mut site = site.page("/b", article("B", "Two and a half.", &[]));
    let again = Kept::default();
    let out = crawl(&s, &site, &SharedWords, &again).await;
    assert_eq!(
        (out.unchanged, again.paths()),
        (1, vec!["/b".to_string(), "/c".into()]),
        "{out:?}"
    );
    assert_eq!(*again.words.lock().unwrap(), ["same https://site.test/a"]);

    site.pages.remove("/b");
    let third = Kept::default();
    let out = crawl(&s, &site, &SharedWords, &third).await;
    assert_eq!(
        (
            out.gone,
            third
                .words
                .lock()
                .unwrap()
                .contains(&"gone https://site.test/b".to_string())
        ),
        (1, true)
    );

    // A crawl that was cut off goes on without asking again for what it has.
    for k in &mut s.known {
        k.fresh = true;
    }
    site.asked.lock().unwrap().clear();
    let out = crawl(&s, &site, &SharedWords, &Kept::default()).await;
    assert_eq!((out.unchanged, out.new), (2, 1));
    assert!(!site
        .asked
        .lock()
        .unwrap()
        .iter()
        .any(|p| p == "/a" || p == "/b"));
}

#[tokio::test]
async fn a_preview_that_is_redirected_obeys_robots_there_too() {
    let text = "<p>Owls hunt at night and sleep through most of the day in a hollow tree.</p>";
    let site = Site {
        robots: Some(Ok("User-agent: *\nDisallow: /closed".into())),
        moved: HashMap::from([
            ("/short".into(), "/closed/page".into()),
            ("/old".into(), "/open".into()),
        ]),
        ..Default::default()
    }
    .page("/closed/page", text)
    .page("/open", text);
    let read = |path: &str| {
        let u = Url::parse("https://site.example")
            .unwrap()
            .join(path)
            .unwrap();
        let site = &site;
        async move { read_one(site, &u, "Reader", &Limits::default()).await }
    };
    let why = read("/short")
        .await
        .err()
        .expect("a closed page is not previewed");
    assert!(why.contains("robots.txt"), "{why}");
    assert_eq!(read("/old").await.ok().unwrap().url.path(), "/open");
}

#[tokio::test]
async fn picks_stops_limits_and_closed_hosts() {
    let links: Vec<(String, String)> = (0..40)
        .map(|i| (format!("/p{i}"), format!("page word{i}")))
        .collect();
    let refs: Vec<(&str, &str)> = links
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut site = Site::default().page("/a", article("A", "Start.", &refs));
    for i in 0..40 {
        // An endless calendar: every page links to pages nobody saw before.
        site = site.page(
            &format!("/p{i}"),
            article(
                &format!("P{i}"),
                &format!("Body {i}."),
                &[(&format!("/q{i}"), "next day")],
            ),
        );
    }
    let sink = Kept::default();
    crawl(&spec("/a", Scope::Site, 7, 5), &site, &SharedWords, &sink).await;
    assert_eq!(sink.paths().len(), 7);

    let mut s = spec("/a", Scope::Linked, 9, 1);
    (s.picks, s.only_picks) = (
        vec![
            "https://site.test/p31".into(),
            "https://site.test/p5".into(),
        ],
        true,
    );
    let sink = Kept::default();
    crawl(&s, &site, &SharedWords, &sink).await;
    assert_eq!(sink.paths(), ["/a", "/p31", "/p5"]);

    let sink = Kept {
        stop_after: Some(3),
        ..Default::default()
    };
    let out = crawl(
        &spec("/a", Scope::Linked, 30, 1),
        &site,
        &SharedWords,
        &sink,
    )
    .await;
    assert!(out.stopped && out.new == 3);

    site.robots = Some(Err(FetchError::Refused(503)));
    let out = crawl(
        &spec("/a", Scope::Page, 1, 0),
        &site,
        &SharedWords,
        &Kept::default(),
    )
    .await;
    assert!(out.error.unwrap().contains("robots.txt"));
}

/// A server that does what `f` says for each path; returns its address.
fn serve(f: impl Fn(&str, &mut std::net::TcpStream) + Send + Sync + 'static) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://localhost:{}", l.local_addr().unwrap().port());
    let f = std::sync::Arc::new(f);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let (mut s, f) = (s.unwrap(), f.clone());
            std::thread::spawn(move || {
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let head = String::from_utf8_lossy(&b[..n]).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                f(&path, &mut s);
            });
        }
    });
    at
}

fn local() -> CurlFetcher {
    CurlFetcher::new(FetcherConfig {
        timeout_s: 3,
        allow_private: vec!["localhost".into()],
        ..Default::default()
    })
}

#[tokio::test]
async fn a_hostile_server() {
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    let at = serve(|path, s| {
        let reply = |s: &mut std::net::TcpStream, head: &str, body: &str| {
            let _ = write!(
                s,
                "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        };
        match path {
            "/ok" => reply(
                s,
                "200 OK\r\nContent-Type: text/html\r\nETag: \"1\"",
                "<p>hi</p>",
            ),
            "/loop" => reply(s, "302 Found\r\nLocation: /loop", ""),
            "/inside" => reply(s, "302 Found\r\nLocation: http://127.0.0.1:1/secret", ""),
            "/meta" => reply(
                s,
                "302 Found\r\nLocation: http://169.254.169.254/latest",
                "",
            ),
            "/file" => reply(s, "302 Found\r\nLocation: file:///etc/passwd", ""),
            "/hop" => reply(s, "301 Moved\r\nLocation: /ok", ""),
            "/busy" => {
                if TRIES.fetch_add(1, Ordering::SeqCst) == 0 {
                    reply(s, "429 Too Many\r\nRetry-After: 1", "")
                } else {
                    reply(s, "200 OK\r\nContent-Type: text/plain", "done")
                }
            }
            "/later" => reply(s, "503 Busy\r\nRetry-After: 9999", ""),
            "/endless" => {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n");
                while s.write_all(&[b'x'; 65536]).is_ok() {}
            }
            "/slow" => {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n");
                for _ in 0..30 {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    if s.write_all(b"x").is_err() {
                        break;
                    }
                }
            }
            "/junk" => {
                let _ = s.write_all(b"SSH-2.0-OpenSSH\r\n");
            }
            _ => reply(s, "404 Not Found", ""),
        }
    });
    let f = local();
    let get = |p: &'static str| {
        let (f, at) = (&f, &at);
        async move {
            f.get(
                &Url::parse(&format!("{at}{p}")).unwrap(),
                &Validators::default(),
                200_000,
            )
            .await
        }
    };
    let (ok, hop, lop, inside, meta, file, later, gone) = tokio::join!(
        get("/ok"),
        get("/hop"),
        get("/loop"),
        get("/inside"),
        get("/meta"),
        get("/file"),
        get("/later"),
        get("/nothing")
    );
    let ok = ok.unwrap();
    assert_eq!(
        (ok.body.as_slice(), ok.validators.etag.as_deref()),
        (&b"<p>hi</p>"[..], Some("\"1\""))
    );
    assert_eq!(hop.unwrap().url.path(), "/ok");
    assert_eq!(lop.unwrap_err(), FetchError::Redirects);
    assert!(matches!(inside.unwrap_err(), FetchError::Private(_)));
    assert!(matches!(meta.unwrap_err(), FetchError::Private(_)));
    assert!(matches!(file.unwrap_err(), FetchError::BadAddress(_)));
    assert_eq!(later.unwrap_err(), FetchError::Refused(503));
    assert_eq!(gone.unwrap_err(), FetchError::Gone);
    let (busy, endless, slow, junk) =
        tokio::join!(get("/busy"), get("/endless"), get("/slow"), get("/junk"));
    assert_eq!(busy.unwrap().body, b"done");
    assert_eq!(endless.unwrap_err(), FetchError::TooLarge);
    assert!(matches!(slow.unwrap_err(), FetchError::Network(_)));
    assert!(junk.is_err());
}

//! Knowledge units against a running SurrealDB and a small web site on this machine: crawl, check for changes, page
//! facts, the search limited to units, removal. Skips without SurrealDB.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nafs_kb::units::{NewUnit, UnitPatch, UnitPlan};
use nafs_kb::{ChunkOpts, CrawlConfig, Kb, KbConfig, KbError, Refresh, StoreConfig, Unit};
use serde_json::json;

type Pages = Arc<Mutex<HashMap<String, String>>>;

/// Serves `pages` with an ETag per content; returns the address and the paths asked for.
fn site(pages: Pages) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://localhost:{}", l.local_addr().unwrap().port());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut b = [0u8; 4096];
            let n = s.read(&mut b).unwrap_or(0);
            let head = String::from_utf8_lossy(&b[..n]).into_owned();
            let path = head.split(' ').nth(1).unwrap_or("/").to_string();
            log.lock().unwrap().push(path.clone());
            let page = pages.lock().unwrap().get(&path).cloned();
            let reply = match page {
                Some(p) => {
                    let tag = format!("\"{}-{}\"", p.len(), p.bytes().map(u64::from).sum::<u64>());
                    if head.contains(&format!("If-None-Match: {tag}")) {
                        format!(
                            "HTTP/1.1 304 Not Modified\r\nETag: {tag}\r\nConnection: close\r\n\r\n"
                        )
                    } else {
                        format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nETag: {tag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{p}", p.len())
                    }
                }
                None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .into(),
            };
            let _ = s.write_all(reply.as_bytes());
        }
    });
    (at, asked)
}

fn sections(topic: &str) -> String {
    (1..=6)
        .map(|i| format!("<h2>{topic} part {i}</h2><p>{}</p>", format!("Part {i} explains how the {topic} behaves in season {i}, with sentence after sentence of detail. ").repeat(4)))
        .collect()
}

fn owl(extra: &str) -> String {
    format!(
        "<html lang=en><head><meta name=generator content=MediaWiki></head><body><h1 id=firstHeading>Barn owl</h1><div id=mw-content-text>\
         <table class=infobox><tr><th>Family</th><td><a href=/wiki/Tytonidae>Tytonidae</a></td></tr><tr><th>Length</th><td>33 cm</td></tr></table>\
         <p>The barn owl is a bird of prey that lives near farms and hunts at night over open fields.</p>\
         <p>It feeds mostly on the <a href=/wiki/Vole>vole</a>, which it finds by sound. {extra}</p>{}</div></body></html>",
        sections("owl")
    )
}

fn page(title: &str, text: &str) -> String {
    format!("<html lang=en><body><main><h1>{title}</h1><p>{text} This is more than enough text for a page that says something useful about it.</p>{}</main></body></html>", sections(title))
}

async fn until(kb: &Kb, base: &str, id: &str) -> Unit {
    let t = Instant::now();
    loop {
        let u = kb.get_unit(base, id).await.unwrap();
        if !matches!(u.status.as_str(), "queued" | "crawling")
            && u.reading == 0
            && kb.queue().pending == 0
            && kb.queue().running == 0
        {
            return u;
        }
        assert!(t.elapsed() < Duration::from_secs(90), "{u:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pack_from_a_web_site() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let Ok(password) = std::fs::read_to_string(format!("{root}/data/runtime/surreal/root.secret"))
    else {
        eprintln!("skipped: no SurrealDB password file");
        return;
    };
    let tag = uuid::Uuid::new_v4().simple().to_string();
    let dir = std::env::temp_dir().join(format!("nafs-kb-units-{tag}"));
    let db = format!("kb_units_{}", &tag[..8]);
    let kb = Kb::start(KbConfig {
        store: StoreConfig {
            url: std::env::var("NAFS_KB_TEST_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8300".into()),
            namespace: "nafs".into(),
            database: db.clone(),
            user: "root".into(),
            password: password.trim().into(),
        },
        files_dir: dir.clone(),
        max_upload_bytes: 1 << 20,
        max_files_per_request: 5,
        chunk: ChunkOpts {
            chars: 500,
            overlap: 0,
        },
        search_k: 5,
        embed: None,
        exact_search_below: 5000,
        graph: None,
        graph_weight: 1.0,
        vector_weight: 1.0,
        vector_cache_mb: 64,
        graph_beam: 8,
        graph_decay: 0.6,
        index: Default::default(),
        limits: Default::default(),
        crawl: Some(CrawlConfig {
            delay_ms: 0,
            allow_private_hosts: vec!["localhost".into()],
            ..Default::default()
        }),
    });
    if let Err(KbError::Unavailable(e)) = kb.ready().await {
        eprintln!("skipped: {e}");
        return;
    }
    let pages: Pages = Arc::new(Mutex::new(HashMap::from([
        ("/wiki/Barn_owl".to_string(), owl("")),
        (
            "/wiki/Vole".into(),
            page("Vole", "The vole is a small rodent."),
        ),
        (
            "/wiki/Tytonidae".into(),
            page("Tytonidae", "Tytonidae is a family of owls."),
        ),
    ])));
    let (at, asked) = site(pages.clone());
    let base = kb.store().create_kb("Birds", "").await.unwrap().id;

    // Nothing private is read unless the person allowed the host, and the preview stores nothing.
    assert!(
        matches!(kb.preview(&base, "http://127.0.0.1:8300/", false).await, Err(KbError::BadInput(m)) if m.contains("private network"))
    );
    let p = kb
        .preview(&base, &format!("{at}/wiki/Barn_owl"), true)
        .await
        .unwrap();
    assert_eq!(
        (p.title.as_str(), p.plan.by.as_str(), p.facts.len()),
        ("Barn owl", "rules", 2)
    );
    assert!(p.existing.is_none() && kb.list_units(&base).await.unwrap().is_empty());

    let new = |path: &str| NewUnit {
        url: format!("{at}{path}"),
        plan: UnitPlan {
            scope: nafs_crawl::Scope::Linked,
            max_pages: 5,
            max_depth: 1,
            ..Default::default()
        },
        refresh: Refresh::Weekly,
        ..Default::default()
    };
    let u = kb.add_unit(&base, new("/wiki/Barn_owl")).await.unwrap();
    assert!(matches!(
        kb.add_unit(&base, new("/wiki/Barn_owl#top")).await,
        Err(KbError::Conflict(_))
    ));
    let u = until(&kb, &base, &u.id).await;
    assert_eq!(
        (u.status.as_str(), u.pages, u.title.as_str()),
        ("ready", 2, "Barn owl"),
        "{u:?}"
    );
    let o = u.outcome.clone().unwrap();
    assert_eq!((o.new, o.changed, o.skipped_total), (2, 0, 0));

    // Page facts: the infobox row that is a link, the plain row as a property, the link to another page of the pack.
    let (ents, rels) = kb.store().graph_dump(&base, 100).await.unwrap();
    let name = |id: &str| {
        ents.iter()
            .find(|e| e.id == id)
            .map(|e| e.name.clone())
            .unwrap()
    };
    let mut facts: Vec<(String, String, String)> = rels
        .iter()
        .map(|r| (name(&r.source), r.predicate.clone(), name(&r.target)))
        .collect();
    facts.sort();
    let f = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    assert_eq!(
        facts,
        [
            f("Barn owl", "family", "Tytonidae"),
            f("Barn owl", "refers_to", "Vole")
        ]
    );
    assert!(rels
        .iter()
        .any(|r| r.quote.contains("It feeds mostly on the vole")));
    assert_eq!(
        ents.iter().find(|e| e.name == "Barn owl").unwrap().props["length"],
        "33 cm"
    );

    // A search limited to another unit does not see these pages.
    let file = kb
        .upload(
            &base,
            "notes.md",
            b"# Notes\n\nThe barn owl was seen behind the mill on Tuesday evening by two people.",
        )
        .await
        .unwrap();
    until(&kb, &base, &file.id).await;
    let only = kb
        .documents_of(&base, std::slice::from_ref(&file.id))
        .await
        .unwrap();
    let hits = kb
        .find_scoped(&base, "barn owl", 5, Some(only))
        .await
        .unwrap()
        .results;
    assert!(!hits.is_empty() && hits.iter().all(|h| h.doc_id == file.id));
    let web = kb
        .documents_of(&base, std::slice::from_ref(&u.id))
        .await
        .unwrap();
    assert_eq!(web.len(), 2);
    assert!(kb
        .find_scoped(&base, "barn owl", 5, Some(web))
        .await
        .unwrap()
        .results
        .iter()
        .all(|h| h.doc_id != file.id));
    let none = kb.documents_of(&base, &["nothing".into()]).await.unwrap();
    assert!(kb
        .find_scoped(&base, "barn owl", 5, Some(none))
        .await
        .unwrap()
        .results
        .is_empty());
    assert_eq!(kb.list_units(&base).await.unwrap().len(), 2);

    // Nothing changed: every page answers 304 and nothing is read again.
    let ids = |v: &[nafs_kb::StoredChunk]| {
        v.iter()
            .map(|c| c.id.clone())
            .collect::<std::collections::HashSet<_>>()
    };
    let owl_doc = kb
        .unit_documents(&base, &u.id)
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.title == "Barn owl")
        .unwrap();
    let before = kb
        .store()
        .list_chunks(&base, &owl_doc.id, 0, 100)
        .await
        .unwrap()
        .0;
    assert!(before.len() >= 6, "{}", before.len());
    kb.refresh_unit(&base, &u.id).await.unwrap();
    let r = until(&kb, &base, &u.id).await;
    let o = r.outcome.unwrap();
    assert_eq!((o.new, o.changed, o.unchanged), (0, 0, 2), "{o:?}");
    assert!(r.changed_at < r.checked_at);

    // One page changed and one is gone: the other passages keep their rows, and the lost page stays, marked.
    pages
        .lock()
        .unwrap()
        .insert("/wiki/Barn_owl".into(), owl("A new study appeared."));
    pages.lock().unwrap().remove("/wiki/Vole");
    kb.refresh_unit(&base, &u.id).await.unwrap();
    let r = until(&kb, &base, &u.id).await;
    let o = r.outcome.clone().unwrap();
    assert_eq!((o.changed, o.gone, r.gone, r.pages), (1, 1, 1, 2), "{o:?}");
    let after = kb
        .store()
        .list_chunks(&base, &owl_doc.id, 0, 100)
        .await
        .unwrap()
        .0;
    let kept = ids(&before).intersection(&ids(&after)).count();
    assert!(
        kept >= before.len() - 2 && kept < before.len(),
        "{kept} of {}",
        before.len()
    );
    assert!(after
        .iter()
        .any(|c| c.text.contains("A new study appeared")));
    assert!(after.iter().enumerate().all(|(i, c)| c.ord == i as u64));
    let (_, rels) = kb.store().graph_dump(&base, 100).await.unwrap();
    assert_eq!(rels.len(), 2, "facts follow the new passage: {rels:?}");

    // A page the person removed stays away; the schedule and the name can be changed.
    let vole = kb
        .unit_documents(&base, &u.id)
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.title == "Vole")
        .unwrap();
    pages
        .lock()
        .unwrap()
        .insert("/wiki/Vole".into(), page("Vole", "The vole is back."));
    kb.delete_document(&base, &vole.id).await.unwrap();
    kb.refresh_unit(&base, &u.id).await.unwrap();
    let r = until(&kb, &base, &u.id).await;
    assert_eq!(r.pages, 1, "{r:?}");
    assert_eq!(
        r.outcome.unwrap().skipped[0].reason,
        nafs_crawl::Skip::Removed
    );
    let p = kb
        .update_unit(
            &base,
            &u.id,
            UnitPatch {
                title: Some(" Owls ".into()),
                refresh: Some(Refresh::Daily),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!((p.title.as_str(), p.refresh), ("Owls", Refresh::Daily));
    kb.update_unit(
        &base,
        &file.id,
        UnitPatch {
            title: Some("Field notes".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    kb.reingest(&base, &file.id).await.unwrap();
    assert_eq!(until(&kb, &base, &file.id).await.title, "Field notes");

    // A check is due when its time has passed, and only then.
    assert_eq!(kb.queue_due_units().await.unwrap(), 0);
    kb.store()
        .query("UPDATE unit SET checked_at = time::now() - 2d;", json!({}))
        .await
        .unwrap();
    assert_eq!(kb.queue_due_units().await.unwrap(), 1);
    until(&kb, &base, &u.id).await;

    // A crawl that a restart cut off goes on with the pages it does not have.
    asked.lock().unwrap().clear();
    kb.store()
        .query(
            "UPDATE unit SET status = 'crawling', started_at = time::now() - 1h;",
            json!({}),
        )
        .await
        .unwrap();
    let again = Kb::start(kb.config().clone());
    again.ready().await.unwrap();
    until(&again, &base, &u.id).await;
    assert!(
        !asked.lock().unwrap().iter().any(|p| p == "/wiki/Barn_owl"),
        "{:?}",
        asked.lock().unwrap()
    );

    // An address that gives nothing says so.
    let bad = kb.add_unit(&base, new("/wiki/Nothing")).await.unwrap();
    let bad = until(&kb, &base, &bad.id).await;
    assert_eq!(bad.status, "failed");
    assert!(bad.error.unwrap().contains("does not exist"));

    let (n, _) = kb.delete_unit(&base, &u.id).await.unwrap();
    assert_eq!(n, 1);
    assert!(kb.store().graph_dump(&base, 10).await.unwrap().1.is_empty());
    assert!(matches!(
        kb.get_unit(&base, &u.id).await,
        Err(KbError::NotFound(_))
    ));
    assert_eq!(
        std::fs::read_dir(dir.join(&base)).unwrap().count(),
        1,
        "only the uploaded file is left"
    );

    let _ = kb
        .store()
        .query(&format!("REMOVE DATABASE {db};"), json!({}))
        .await;
    let _ = std::fs::remove_dir_all(&dir);
}

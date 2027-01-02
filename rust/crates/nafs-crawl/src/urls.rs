//! Addresses (FR-P04, FR-P06): one spelling per page, and what belongs to a section of a site.

use url::Url;

/// Query parameters that say where a click came from, never which page it is.
const TRACKING: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "igshid", "mc_cid", "mc_eid", "ref_src", "_ga", "_gl",
    "yclid", "wprov",
];

/// Parse what a person typed: a missing scheme means https.
pub fn parse_input(s: &str) -> Result<Url, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("Enter a web address.".into());
    }
    if s.len() > 2_000 {
        return Err("That address is too long.".into());
    }
    // "localhost:8080/x" parses as a URL with the scheme "localhost", so the test is for "://".
    let with = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    let u = Url::parse(&with).map_err(|_| "That is not a web address.".to_string())?;
    check(&u)?;
    let host = u.host_str().unwrap_or("");
    if !host.contains('.') && !host.contains(':') && host != "localhost" {
        return Err("That is not a web address.".into());
    }
    Ok(normalise(&u))
}

/// Only http and https, with a host and without a user name or password (SR-P02).
pub fn check(u: &Url) -> Result<(), String> {
    if !matches!(u.scheme(), "http" | "https") {
        return Err("Only http and https addresses can be read.".into());
    }
    if u.host_str().is_none_or(str::is_empty) {
        return Err("The address has no host name.".into());
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("An address with a user name or password in it is not accepted.".into());
    }
    Ok(())
}

/// One spelling per page. The `url` crate already lower-cases the host and drops a default port.
pub fn normalise(u: &Url) -> Url {
    let mut u = u.clone();
    u.set_fragment(None);
    if u.query().is_some() {
        let kept: Vec<(String, String)> = u
            .query_pairs()
            .filter(|(k, _)| {
                let k = k.to_ascii_lowercase();
                !k.starts_with("utm_") && !TRACKING.contains(&k.as_str())
            })
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let before = u.query_pairs().count();
        if kept.is_empty() {
            u.set_query(None);
        } else if kept.len() != before {
            u.query_pairs_mut().clear().extend_pairs(kept);
        }
    }
    let path = u.path().to_string();
    for index in ["/index.html", "/index.htm"] {
        if let Some(p) = path.strip_suffix(index) {
            u.set_path(&format!("{p}/"));
        }
    }
    u
}

/// The key two addresses of one page share: http and https, `www.` and a trailing slash are not differences.
pub fn key(u: &Url) -> String {
    let u = normalise(u);
    let host = u.host_str().unwrap_or("");
    let host = host.strip_prefix("www.").unwrap_or(host);
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    let path = u.path().trim_end_matches('/');
    let q = u.query().map(|q| format!("?{q}")).unwrap_or_default();
    format!("{host}{port}{path}{q}")
}

pub fn same_host(a: &Url, b: &Url) -> bool {
    let h = |u: &Url| {
        let h = u.host_str().unwrap_or("").to_string();
        h.strip_prefix("www.").map(str::to_string).unwrap_or(h)
    };
    // `port()` is None for a scheme's default port, so http and https of one host are the same host.
    h(a) == h(b) && a.port() == b.port()
}

/// The folder an address sits in: `/book/ch01.html` and `/book/` are both in `/book/`.
pub fn section(u: &Url) -> String {
    let p = u.path();
    match p.rfind('/') {
        Some(i) => p[..=i].to_string(),
        None => "/".into(),
    }
}

pub fn under_section(start: &Url, u: &Url) -> bool {
    same_host(start, u) && u.path().starts_with(&section(start))
}

/// Files that hold no text a pack can use, so they are not fetched.
pub fn is_media(u: &Url) -> bool {
    let p = u.path().to_ascii_lowercase();
    let Some((_, ext)) = p.rsplit('/').next().and_then(|f| f.rsplit_once('.')) else {
        return false;
    };
    matches!(
        ext,
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "svg"
            | "webp"
            | "ico"
            | "bmp"
            | "tif"
            | "tiff"
            | "avif"
            | "mp3"
            | "mp4"
            | "m4a"
            | "webm"
            | "ogg"
            | "oga"
            | "ogv"
            | "wav"
            | "avi"
            | "mov"
            | "mkv"
            | "zip"
            | "gz"
            | "tgz"
            | "bz2"
            | "xz"
            | "7z"
            | "rar"
            | "tar"
            | "dmg"
            | "exe"
            | "msi"
            | "deb"
            | "rpm"
            | "iso"
            | "css"
            | "js"
            | "mjs"
            | "json"
            | "xml"
            | "rss"
            | "atom"
            | "woff"
            | "woff2"
            | "ttf"
            | "mobi"
            | "azw3"
    )
}

/// Wiki pages that are about the wiki, not about a subject (talk, editing, lists of files, categories).
pub fn is_wiki_service(u: &Url) -> bool {
    let p = u.path();
    let Some(name) = p.strip_prefix("/wiki/") else {
        return p.starts_with("/w/");
    };
    let Some((ns, _)) = name.split_once(':') else {
        return false;
    };
    let ns = ns.replace("%20", "_").to_ascii_lowercase();
    matches!(
        ns.as_str(),
        "special"
            | "talk"
            | "user"
            | "user_talk"
            | "wikipedia"
            | "wikipedia_talk"
            | "file"
            | "file_talk"
            | "mediawiki"
            | "template"
            | "template_talk"
            | "help"
            | "help_talk"
            | "category"
            | "category_talk"
            | "portal"
            | "draft"
            | "module"
            | "timedtext"
            | "book"
            | "wt"
            | "wp"
            | "istimewa"
            | "pembicaraan"
            | "pengguna"
            | "berkas"
            | "templat"
            | "kategori"
            | "bantuan"
            | "spezial"
            | "diskussion"
            | "datei"
            | "vorlage"
            | "kategorie"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn what_a_person_types() {
        assert_eq!(
            parse_input(" en.wikipedia.org/wiki/Owl#Diet ")
                .unwrap()
                .as_str(),
            "https://en.wikipedia.org/wiki/Owl"
        );
        for bad in [
            "",
            "owls",
            "file:///etc/passwd",
            "ftp://a.b/c",
            "https://me:pw@a.b/",
            "javascript:alert(1)",
            "https://",
        ] {
            assert!(parse_input(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn one_spelling_per_page() {
        assert_eq!(
            normalise(&u("HTTPS://A.org:443/x/index.html?utm_source=a&b=1#t")).as_str(),
            "https://a.org/x/?b=1"
        );
        assert_eq!(
            normalise(&u("https://a.org/x?fbclid=3")).as_str(),
            "https://a.org/x"
        );
        // A query that is not touched keeps its exact spelling.
        assert_eq!(
            normalise(&u("https://a.org/x?q=a%20b")).as_str(),
            "https://a.org/x?q=a%20b"
        );
        assert_eq!(key(&u("http://www.a.org/x/")), key(&u("https://a.org/x")));
        assert_ne!(
            key(&u("https://a.org/x?p=1")),
            key(&u("https://a.org/x?p=2"))
        );
    }

    #[test]
    fn sections_and_hosts() {
        let s = u("https://doc.rust-lang.org/book/");
        assert!(under_section(
            &s,
            &u("https://doc.rust-lang.org/book/ch01-00.html")
        ));
        assert!(!under_section(&s, &u("https://doc.rust-lang.org/std/")));
        assert!(!under_section(&s, &u("https://evil.org/book/")));
        assert!(under_section(
            &u("https://a.b/book/ch1.html"),
            &u("https://a.b/book/ch2.html")
        ));
        assert!(!same_host(
            &u("https://a.org/"),
            &u("https://a.org.evil.com/")
        ));
        assert!(!same_host(&u("http://a.org:81/"), &u("http://a.org/")));
    }

    #[test]
    fn media_and_service_pages() {
        assert!(is_media(&u("https://a.b/c.PNG")));
        assert!(!is_media(&u("https://a.b/v1.2/guide")));
        assert!(!is_media(&u("https://a.b/c.pdf")));
        assert!(is_wiki_service(&u(
            "https://en.wikipedia.org/wiki/Talk:Owl"
        )));
        assert!(is_wiki_service(&u(
            "https://en.wikipedia.org/w/index.php?title=Owl"
        )));
        assert!(!is_wiki_service(&u(
            "https://en.wikipedia.org/wiki/Dune:_Part_Two"
        )));
    }
}

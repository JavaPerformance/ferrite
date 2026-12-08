//! The HTTP path against a local stand-in for the ZXInfo API (no Internet).

mod common;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use zx_library::*;

#[derive(Clone, Debug)]
struct Seen {
    target: String,
    user_agent: String,
}

type Reply = (u16, Vec<(&'static str, String)>, Vec<u8>);

/// Serve `handler(target, times this target was asked before)` on a local
/// port; returns the API base URL and the request log.
fn serve(handler: impl Fn(&str, usize) -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v3", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::<Seen>::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let target = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut user_agent = String::new();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':')
                    && k.eq_ignore_ascii_case("user-agent")
                {
                    user_agent = v.trim().to_string();
                }
            }
            let n = {
                let mut l = log2.lock().unwrap();
                let n = l.iter().filter(|s| s.target == target).count();
                l.push(Seen { target: target.clone(), user_agent });
                n
            };
            let (status, headers, body) = handler(&target, n);
            let mut head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
            for (k, v) in headers {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    (base, log)
}

fn ok(body: String) -> Reply {
    (200, vec![("Content-Type", "application/json".into())], body.into_bytes())
}

#[test]
fn search_over_http_and_from_the_cache() {
    let (base, log) = serve(|target, _| {
        if target.starts_with("/v3/search?") { ok(fixture("search_horace.json")) } else { (404, vec![], vec![]) }
    });
    let dir = temp_dir("http-search");
    let lib = Library::with_api_base(dir.clone(), &base);
    let q = Query { page_size: 5, ..Query::text("horace") };
    let page = lib.search(&q).unwrap();
    assert_eq!(page.hits.len(), 5);
    assert_eq!(page.hits[0].title, "Horace & the Spiders");
    {
        let l = log.lock().unwrap();
        assert_eq!(l.len(), 1);
        let expected = q.url(&base, false);
        assert_eq!(l[0].target, format!("/v3{}", expected.split_once("/v3").unwrap().1));
        assert_eq!(l[0].user_agent, "Ferrite/0.1 (ZX Spectrum emulator)");
        assert_eq!(l[0].user_agent, USER_AGENT);
    }
    // Same query again: from disk.
    assert_eq!(lib.search(&q).unwrap(), page);
    assert_eq!(log.lock().unwrap().len(), 1);
    // Cache layout: one file under api/search.
    assert_eq!(std::fs::read_dir(dir.join("api/search")).unwrap().count(), 1);
    // A different page is another request.
    lib.search(&Query { page: 1, ..q.clone() }).unwrap();
    assert_eq!(log.lock().unwrap().len(), 2);
    // Score order (per page).
    let by_score = lib.search(&Query { sort: Sort::Score, ..q }).unwrap();
    let scores: Vec<f32> = by_score.hits.iter().map(|h| h.score.unwrap_or(-1.0)).collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");
}

#[test]
fn details_over_http_errors_and_cache() {
    let (base, log) = serve(|target, _| match target {
        "/v3/games/0026600?mode=full" => ok(fixture("game_0026600_horace_goes_to_the_tower.json")),
        "/v3/games/0000002?mode=full" => (500, vec![], b"oops".to_vec()),
        "/v3/games/0000003?mode=full" => ok("{\"not\": \"a record\"}".into()),
        _ => (404, vec![], vec![]),
    });
    let dir = temp_dir("http-details");
    let lib = Library::with_api_base(dir.clone(), &base);
    let e = lib.details("26600").unwrap();
    assert_eq!(e.title, "Horace Goes to the Tower");
    assert!(dir.join("api/games/0026600.json").is_file());
    assert_eq!(lib.details("0026600").unwrap(), e);
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(matches!(lib.details("1"), Err(LibError::NotFound(m)) if m.contains("0000001")));
    assert!(matches!(lib.details("2"), Err(LibError::Http { status: 500, .. })));
    assert!(matches!(lib.details("3"), Err(LibError::Parse(_))));
    assert!(!dir.join("api/games/0000003.json").exists());
}

#[test]
fn waits_for_a_short_retry_after_and_reports_a_long_one() {
    let (base, log) = serve(|target, n| match target {
        "/v3/games/0005671?mode=full" if n == 0 => (429, vec![("Retry-After", "1".into())], vec![]),
        "/v3/games/0005671?mode=full" => ok(fixture("game_0005671_where_time_stood_still.json")),
        _ => (429, vec![("Retry-After", "120".into())], vec![]),
    });
    let lib = Library::with_api_base(temp_dir("http-429"), &base);
    let t = Instant::now();
    assert_eq!(lib.details("5671").unwrap().title, "Where Time Stood Still");
    assert!(t.elapsed() >= Duration::from_secs(1));
    assert_eq!(log.lock().unwrap().len(), 2);
    let t = Instant::now();
    match lib.details("26600") {
        Err(LibError::Http { status: 429, retry_after: Some(120), .. }) => {}
        r => panic!("{r:?}"),
    }
    assert!(t.elapsed() < Duration::from_secs(5));
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[test]
fn redirects_stay_on_allowed_hosts() {
    let (base, log) = serve(|target, _| match target {
        "/v3/games/0026600?mode=full" => {
            (301, vec![("Location", "/v3/games/0026600?mode=full&moved=1".into())], vec![])
        }
        "/v3/games/0026600?mode=full&moved=1" => ok(fixture("game_0026600_horace_goes_to_the_tower.json")),
        _ => (302, vec![("Location", "https://example.com/elsewhere".into())], vec![]),
    });
    let lib = Library::with_api_base(temp_dir("http-redirect"), &base);
    assert_eq!(lib.details("26600").unwrap().id, "0026600");
    assert_eq!(log.lock().unwrap().len(), 2);
    match lib.details("9366") {
        Err(LibError::Network(m)) => assert!(m.contains("outside the allowed sites"), "{m}"),
        r => panic!("{r:?}"),
    }
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[test]
fn requests_to_one_host_are_spaced_out() {
    let (base, log) = serve(|_, _| ok(fixture("search_horace.json")));
    let lib = Arc::new(Library::with_api_base(temp_dir("http-polite"), &base));
    let t = Instant::now();
    let threads: Vec<_> = (0..4)
        .map(|i| {
            let lib = lib.clone();
            std::thread::spawn(move || lib.search(&Query { page: i, page_size: 5, ..Query::text("horace") }).unwrap())
        })
        .collect();
    for th in threads {
        th.join().unwrap();
    }
    assert_eq!(log.lock().unwrap().len(), 4);
    // Four sequential requests, at least 250 ms apart.
    assert!(t.elapsed() >= Duration::from_millis(750), "{:?}", t.elapsed());
}

#[test]
fn a_global_minimum_interval_spaces_out_every_request() {
    let (base, log) = serve(|_, _| ok(fixture("search_horace.json")));
    let lib = Library::with_api_base(temp_dir("http-global-interval"), &base);
    lib.set_min_interval(Duration::from_millis(600));
    let t = Instant::now();
    for i in 0..3 {
        lib.search(&Query { page: i, page_size: 5, ..Query::text("horace") }).unwrap();
    }
    assert_eq!(log.lock().unwrap().len(), 3);
    assert!(t.elapsed() >= Duration::from_millis(1200), "{:?}", t.elapsed());
    // Cached answers do not wait.
    let t = Instant::now();
    lib.search(&Query { page: 0, page_size: 5, ..Query::text("horace") }).unwrap();
    assert!(t.elapsed() < Duration::from_millis(300), "{:?}", t.elapsed());
    lib.set_min_interval(Duration::ZERO);
    let t = Instant::now();
    lib.search(&Query { page: 7, page_size: 5, ..Query::text("horace") }).unwrap();
    assert!(t.elapsed() < Duration::from_millis(550), "{:?}", t.elapsed());
}

#[test]
fn random_falls_back_to_a_random_page_when_the_server_fails() {
    let (base, log) = serve(|target, _| {
        if target.contains("offset=random") {
            (502, vec![], b"Bad Gateway".to_vec())
        } else {
            ok(fixture("search_horace.json"))
        }
    });
    let lib = Library::with_api_base(temp_dir("http-random"), &base);
    let q = Query::text("horace");
    let hits = lib.random(&q, 5).unwrap();
    assert_eq!(hits.len(), 5);
    let targets: Vec<String> = log.lock().unwrap().iter().map(|s| s.target.clone()).collect();
    // Tried twice (a 502 gets one retry), then the ordinary search.
    assert!(targets[0].contains("offset=random&") && targets[1].contains("offset=random&"), "{targets:?}");
    assert!(targets[2].contains("size=5&offset=0&"), "{targets:?}");
    let n = targets.len();
    assert!(n <= 4, "{targets:?}");
    // The random mode is not tried again.
    lib.random(&q, 5).unwrap();
    let l = log.lock().unwrap();
    assert!(l[n..].iter().all(|s| !s.target.contains("offset=random")));
}

#[test]
fn a_stale_page_is_served_when_the_server_fails_and_stays_stale() {
    let (base, log) = serve(|_, n| if n == 0 { ok(fixture("search_horace.json")) } else { (500, vec![], vec![]) });
    let dir = temp_dir("http-stale");
    let lib = Library::with_api_base(dir.clone(), &base);
    let q = Query::text("horace");
    let page = lib.search(&q).unwrap();
    let file = std::fs::read_dir(dir.join("api/search")).unwrap().next().unwrap().unwrap().path();
    let old = std::time::SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    assert_eq!(lib.search(&q).unwrap(), page);
    assert_eq!(log.lock().unwrap().len(), 2);
    let age = std::fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(age, old, "a stale copy is not made fresh");
}

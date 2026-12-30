use ck_runtimes::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ckr-loop-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let d = h.finalize();
    let mut s = String::new();
    for b in d {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn make_zip_bytes(entries: &[(&str, &[u8])], stored: bool) -> Vec<u8> {
    let cursor = Cursor::new(Vec::new());
    let mut zw = ZipWriter::new(cursor);
    let mut opts = SimpleFileOptions::default();
    if stored {
        opts = opts.compression_method(CompressionMethod::Stored);
    }
    for (name, data) in entries {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    let cur = zw.finish().unwrap();
    cur.into_inner()
}

struct LoopbackServer {
    addr: SocketAddr,
    handle: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl LoopbackServer {
    fn start(body: Vec<u8>, slow_chunk: Option<(usize, Duration)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let handle = thread::spawn(move || {
            let (mut stream, _) = match listener.accept() {
                Ok(v) => v,
                Err(_) => return,
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            read_request_headers(&mut stream);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/zip\r\nConnection: close\r\n\r\n",
                body.len()
            );
            if stream.write_all(header.as_bytes()).is_err() {
                return;
            }
            let _ = stream.flush();
            match slow_chunk {
                None => {
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                }
                Some((chunk, delay)) => {
                    for part in body.chunks(chunk.max(1)) {
                        if stop_thread.load(Ordering::Relaxed) {
                            break;
                        }
                        if stream.write_all(part).is_err() {
                            break;
                        }
                        let _ = stream.flush();
                        thread::sleep(delay);
                    }
                }
            }
        });
        LoopbackServer {
            addr,
            handle: Some(handle),
            stop,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_request_headers(stream: &mut TcpStream) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16384 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

fn member(name: &str, in_archive: &str, sha: &str) -> Member {
    Member {
        name: name.to_string(),
        in_archive: in_archive.to_string(),
        sha256: sha.to_string(),
        optional: false,
    }
}

fn find_bad_artifacts(dir: &Path) -> Vec<PathBuf> {
    let mut bad = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let rd = match fs::read_dir(&d) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                if n.ends_with(".part") || n.contains("ckpart") {
                    bad.push(p);
                }
            }
        }
    }
    bad
}

#[test]
fn test_loopback_archive_download_progress_and_install() {
    let tmp = TempDir::new("dl");
    let root = tmp.path.join("root");
    let cache = tmp.path.join("cache");
    fs::create_dir_all(&root).unwrap();

    let payload = b"loopback-payload-v1";
    let zip_bytes = make_zip_bytes(&[("nested/dir/payload.dll", payload)], false);
    let zip_len = zip_bytes.len() as u64;
    let mut server = LoopbackServer::start(zip_bytes, None);
    let url = server.url("/pkg.zip");

    let pkg = Package {
        id: "loop-demo".into(),
        title: "Loop Demo".into(),
        detail: String::new(),
        folder: "pkgdir".into(),
        group: "recommended".into(),
        experimental: false,
        source: Source::Archive {
            url,
            sha256: None,
        },
        members: vec![member("payload.dll", "payload.dll", &sha256_hex(payload))],
    };
    let events: Arc<Mutex<Vec<DownloadProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = events.clone();
    let cancel = AtomicBool::new(false);
    let res = download_and_install_with_progress(
        &root,
        &pkg,
        "https://mirror.example/",
        &["https://fb.example/".to_string()],
        &cache,
        &cancel,
        None,
        &move |ev| {
            events_cb.lock().unwrap().push(ev);
        },
    );
    server.shutdown();

    let written = res.expect("loopback install should succeed");
    let dest = root.join("pkgdir").join("payload.dll");
    assert_eq!(written, vec![dest.clone()]);
    assert_eq!(fs::read(&dest).unwrap(), payload);

    let evs = events.lock().unwrap();
    assert!(!evs.is_empty());
    // Non-GitHub URL must never be prefixed; only "直连" is used.
    assert!(evs.iter().all(|e| e.mirror_label == "直连"));
    let download_evs: Vec<&DownloadProgress> =
        evs.iter().filter(|e| e.stage == "download").collect();
    assert!(!download_evs.is_empty());
    assert!(download_evs.iter().any(|e| e.total_bytes == zip_len));
    assert!(download_evs.iter().any(|e| e.downloaded_bytes == zip_len));
    assert!(evs.iter().any(|e| e.stage == "verify"));
    assert!(evs.iter().any(|e| e.stage == "extract"));
    drop(evs);

    assert!(find_bad_artifacts(&cache).is_empty());
    assert!(find_bad_artifacts(&root).is_empty());
}

#[test]
fn test_loopback_archive_pin_mismatch_leaves_no_target() {
    let tmp = TempDir::new("pin");
    let root = tmp.path.join("root");
    let cache = tmp.path.join("cache");
    fs::create_dir_all(&root).unwrap();

    let payload = b"pin-payload";
    let zip_bytes = make_zip_bytes(&[("p.dll", payload)], false);
    let mut server = LoopbackServer::start(zip_bytes, None);
    let url = server.url("/badpin.zip");

    let pkg = Package {
        id: "pin-demo".into(),
        title: "Pin Demo".into(),
        detail: String::new(),
        folder: "f".into(),
        group: "recommended".into(),
        experimental: false,
        source: Source::Archive {
            url,
            sha256: Some("0".repeat(64)),
        },
        members: vec![member("p.dll", "p.dll", &sha256_hex(payload))],
    };
    let events: Arc<Mutex<Vec<DownloadProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = events.clone();
    let cancel = AtomicBool::new(false);
    let res = download_and_install_with_progress(
        &root,
        &pkg,
        "",
        &[],
        &cache,
        &cancel,
        None,
        &move |ev| {
            events_cb.lock().unwrap().push(ev);
        },
    );
    server.shutdown();

    let err = res.expect_err("wrong pin must fail");
    assert!(err.contains("SHA-256") || err.contains("失败"), "err = {}", err);
    assert!(!root.join("f").join("p.dll").exists());
    assert!(find_bad_artifacts(&cache).is_empty());
    assert!(find_bad_artifacts(&root).is_empty());
    // It did download from loopback before pin rejection.
    let evs = events.lock().unwrap();
    assert!(evs.iter().any(|e| e.stage == "download"));
}

#[test]
fn test_local_reuse_precedes_unreachable_network() {
    let tmp = TempDir::new("reuse");
    let root = tmp.path.join("root");
    let cache = tmp.path.join("cache");
    let donor = tmp.path.join("donor");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(donor.join("reuse")).unwrap();

    let payload = b"identical-local-donor-content";
    let sha = sha256_hex(payload);
    // 本地复用按目标相对路径匹配（例如运行库目录下的 dlss/xxx.dll），避免不同目录同名文件串用
    fs::write(donor.join("reuse").join("LOCAL.DLL"), payload).unwrap();

    let pkg = Package {
        id: "local-demo".into(),
        title: "Local Demo".into(),
        detail: String::new(),
        folder: "reuse".into(),
        group: "recommended".into(),
        experimental: false,
        source: Source::Archive {
            url: "http://127.0.0.1:1/nope.zip".into(),
            sha256: Some("f".repeat(64)),
        },
        members: vec![member("local.dll", "local.dll", &sha)],
    };
    let events: Arc<Mutex<Vec<DownloadProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = events.clone();
    let cancel = AtomicBool::new(false);
    let donors = vec![donor];
    let res = download_and_install_with_progress(
        &root,
        &pkg,
        "",
        &[],
        &cache,
        &cancel,
        Some(&donors),
        &move |ev| {
            events_cb.lock().unwrap().push(ev);
        },
    );

    let written = res.expect("local donor reuse should succeed without network");
    let dest = root.join("reuse").join("local.dll");
    assert_eq!(written, vec![dest.clone()]);
    assert_eq!(fs::read(&dest).unwrap(), payload);

    let evs = events.lock().unwrap();
    let local: Vec<&DownloadProgress> = evs
        .iter()
        .filter(|e| e.stage == "local-copy")
        .collect();
    assert!(!local.is_empty());
    assert_eq!(local[0].downloaded_bytes, payload.len() as u64);
    assert_eq!(local[0].total_bytes, payload.len() as u64);
    assert!(
        !evs.iter().any(|e| e.stage == "download"),
        "local reuse must skip network"
    );
    drop(evs);
    assert!(find_bad_artifacts(&cache).is_empty());
    assert!(find_bad_artifacts(&root).is_empty());
}

#[test]
fn test_loopback_cancel_mid_download_cleans_up() {
    let tmp = TempDir::new("cancel");
    let root = tmp.path.join("root");
    let cache = tmp.path.join("cache");
    fs::create_dir_all(&root).unwrap();

    let big: Vec<u8> = (0..4 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(37).wrapping_add(11)) as u8)
        .collect();
    let zip_bytes = make_zip_bytes(&[("big.dll", &big)], true);
    assert!(zip_bytes.len() >= 4 * 1024 * 1024);
    let mut server = LoopbackServer::start(
        zip_bytes,
        Some((64 * 1024, Duration::from_millis(3))),
    );
    let url = server.url("/big.zip");

    let pkg = Package {
        id: "cancel-demo".into(),
        title: "Cancel Demo".into(),
        detail: String::new(),
        folder: "c".into(),
        group: "recommended".into(),
        experimental: false,
        source: Source::Archive {
            url,
            sha256: None,
        },
        members: vec![member("big.dll", "big.dll", &sha256_hex(&big))],
    };
    let cancel = AtomicBool::new(false);
    let saw_first = AtomicBool::new(false);
    let start = Instant::now();
    let res = download_and_install_with_progress(
        &root,
        &pkg,
        "",
        &[],
        &cache,
        &cancel,
        None,
        &|ev| {
            if ev.stage == "download" && !saw_first.swap(true, Ordering::SeqCst) {
                cancel.store(true, Ordering::SeqCst);
            }
        },
    );
    let elapsed = start.elapsed();
    server.shutdown();

    let err = res.expect_err("must be cancelled");
    assert_eq!(err, "已取消");
    assert!(elapsed < Duration::from_secs(10), "took {:?}", elapsed);
    assert!(!root.join("c").join("big.dll").exists());
    assert!(find_bad_artifacts(&cache).is_empty());
    assert!(find_bad_artifacts(&root).is_empty());
    // None of the temporary zip payload should remain in cache.
    let leftovers: Vec<_> = fs::read_dir(&cache)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "cache leftovers: {:?}", leftovers);
}

#[test]
fn test_download_and_install_old_api_delegates() {
    // Old API still works against loopback (Noop progress) and leaves no partials.
    let tmp = TempDir::new("oldapi");
    let root = tmp.path.join("root");
    let cache = tmp.path.join("cache");
    fs::create_dir_all(&root).unwrap();
    let payload = b"old-api-payload";
    let zip_bytes = make_zip_bytes(&[("x.dll", payload)], false);
    let mut server = LoopbackServer::start(zip_bytes, None);
    let url = server.url("/x.zip");
    let pkg = Package {
        id: "old-demo".into(),
        title: "Old Demo".into(),
        detail: String::new(),
        folder: "".into(),
        group: "recommended".into(),
        experimental: false,
        source: Source::Archive {
            url,
            sha256: None,
        },
        members: vec![member("x.dll", "x.dll", &sha256_hex(payload))],
    };
    let cancel = AtomicBool::new(false);
    let res = download_and_install(&root, &pkg, "", &[], &cache, &cancel);
    server.shutdown();
    assert!(res.is_ok(), "old api failed: {:?}", res.err());
    assert_eq!(fs::read(root.join("x.dll")).unwrap(), payload);
    assert!(find_bad_artifacts(&cache).is_empty());
    assert!(find_bad_artifacts(&root).is_empty());
}

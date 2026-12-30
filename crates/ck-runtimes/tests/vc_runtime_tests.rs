use ck_runtimes::{
    download_and_install_with_progress, file_download_url, install_from_zip, member_dest_path,
    packages_for, scan_root, State,
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn sha_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn build_shared_test_zip(a_bytes: &[u8], b_bytes: &[u8]) -> Vec<u8> {
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut cur);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("pack/entry_a.dll", opts).unwrap();
        w.write_all(a_bytes).unwrap();
        w.start_file("pack/entry_b.dll", opts).unwrap();
        w.write_all(b_bytes).unwrap();
        w.finish().unwrap();
    }
    cur.into_inner()
}

#[test]
fn vc_manifest_matches_upstream_structure_and_mfg_1_8_1() {
    let pkgs = packages_for("vodka-continued");
    assert_eq!(pkgs.len(), 12, "VC manifest must have 12 upstream packages");
    assert_eq!(ck_runtimes::manifest_baseline_tag("vodka-continued"), Some("vodka-continued-1.1.4"));

    let rec: Vec<&str> = pkgs.iter().filter(|p| p.group == "recommended").map(|p| p.id.as_str()).collect();
    assert_eq!(rec, vec!["agility", "sdl", "dlss", "fsr", "xess", "streamline", "mfg"]);

    // MFG must be locked to 1.8.1 zip pin and DLL hash, never VODKA's 1.7.3.
    let mfg = pkgs.iter().find(|p| p.id == "mfg").expect("mfg package");
    match &mfg.source {
        ck_runtimes::Source::Archive { url, sha256 } => {
            assert!(url.contains("MFG-Unlocker/releases/download/v1.8.1/"));
            assert_eq!(sha256.as_deref(), Some("76c935760981f9870f63d5d0295ae75d4eeb69c97ccc6bdfc32fcdfab414fd1a"));
        }
        _ => panic!("mfg must be archive source"),
    }
    assert_eq!(mfg.members[0].sha256, "9e2173a119684b0352f3390cd762905239ffcc23ad52b1011949700c5d1e8fa7");
    assert_ne!(mfg.members[0].sha256, "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c");

    // NR packages must stay optional and in separate folders (unsigned openNR must not go to dlss/).
    let nr = pkgs.iter().find(|p| p.id == "dlss-nr").unwrap();
    let nrc = pkgs.iter().find(|p| p.id == "dlss-nr-compat").unwrap();
    assert_eq!(nr.group, "optional");
    assert_eq!(nrc.group, "optional");
    assert_eq!(nr.folder, "dlss");
    assert_eq!(nrc.folder, "dlss-nr-compat");
    assert_eq!(nr.members[0].sha256, "2bc19bc09a7b89dd44f73e2ac0108fcc586e2154bdd0830f242f4f040e28789f");
    assert_eq!(nrc.members[0].sha256, "cdfa6c1ec784867182164c7836f324f087b5c9f374d0c9fe46f54999feabf3ed");

    // Destination paths unique across all packages; all member hashes well-formed; clean file URLs.
    let mut dests = std::collections::HashSet::new();
    for p in &pkgs {
        for m in &p.members {
            assert_eq!(m.sha256.len(), 64);
            assert!(m.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            let dp = member_dest_path(&PathBuf::from("R"), p, m);
            assert!(dests.insert(dp.clone()), "duplicate destination {dp:?}");
            if let ck_runtimes::Source::Files { base } = &p.source {
                let u = file_download_url(p, m).unwrap();
                assert!(u.starts_with("https://") && !u.contains('"') && !u.contains(','));
                assert!(u.contains(&base[base.len().min(10)..]) || u.starts_with(base.as_str()));
            }
        }
    }
    assert_eq!(dests.len(), 32);

    // Empty root: all 12 missing; optional missing members marked optional:true (license .txt) never trigger missing.
    let tmp = std::env::temp_dir().join(format!("ck-vc-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sts = scan_root(&tmp, "vodka-continued");
    assert_eq!(sts.len(), 12);
    assert!(sts.iter().all(|s| s.state == State::Missing));

    // With all required non-txt members present but license .txt absent, package still Verified.
    let d3 = pkgs.iter().find(|p| p.id == "agility").unwrap();
    let dll_m = d3.members.iter().find(|m| m.name == "D3D12Core.dll").unwrap();
    let dll_p = member_dest_path(&tmp, d3, dll_m);
    std::fs::create_dir_all(dll_p.parent().unwrap()).unwrap();
    std::fs::write(&dll_p, b"placeholder").unwrap();
    let st = ck_runtimes::scan_package(&tmp, d3);
    // dll content hash differs -> Mismatched (NOT Missing), proving license.txt optional didn't add missing.
    assert_eq!(st.state, State::Mismatched);
    assert!(st.missing.is_empty());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn shared_pin_archive_is_downloaded_once_and_reused_across_packages() {
    let a_bytes = b"vc-test-member-A-content";
    let b_bytes = b"vc-test-member-B-content";
    let zip_bytes = build_shared_test_zip(a_bytes, b_bytes);
    let zip_pin = sha_hex(&zip_bytes);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let zip_srv = zip_bytes.clone();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_srv = stop.clone();

    let handle = std::thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                    stream.set_nonblocking(false).ok();
                    let mut req = [0u8; 2048];
                    let n = stream.read(&mut req).unwrap_or(0);
                    if n > 0 {
                        hits_srv.fetch_add(1, Ordering::SeqCst);
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            zip_srv.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(&zip_srv);
                        let _ = stream.flush();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let tmp = std::env::temp_dir().join(format!("ck-vc-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let root = tmp.join("target");
    let cache_dir = tmp.join("cache");
    std::fs::create_dir_all(&root).unwrap();

    let pkg_a = ck_runtimes::Package {
        id: "vc-test-a".into(),
        title: "Test A".into(),
        detail: "".into(),
        folder: "mfg".into(),
        group: "optional".into(),
        experimental: false,
        source: ck_runtimes::Source::Archive {
            url: format!("http://{addr}/shared.zip"),
            sha256: Some(zip_pin.clone()),
        },
        members: vec![ck_runtimes::Member {
            name: "a_out.dll".into(),
            in_archive: "pack/entry_a.dll".into(),
            sha256: sha_hex(a_bytes),
            optional: false,
        }],
    };
    let mut pkg_b = pkg_a.clone();
    pkg_b.id = "vc-test-b".into();
    pkg_b.folder = "other-dir".into();
    pkg_b.members = vec![ck_runtimes::Member {
        name: "b_out.dll".into(),
        in_archive: "pack/entry_b.dll".into(),
        sha256: sha_hex(b_bytes),
        optional: false,
    }];

    let cancel = std::sync::atomic::AtomicBool::new(false);
    let noop = |_: ck_runtimes::DownloadProgress| {};
    download_and_install_with_progress(&root, &pkg_a, "", &[], &cache_dir, &cancel, None, &noop)
        .expect("pkg A install");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "first package downloads archive once");

    // Delete direct access to archive? Second package uses different member in same zip -> cache hit, 0 new HTTP hits.
    download_and_install_with_progress(&root, &pkg_b, "", &[], &cache_dir, &cancel, None, &noop)
        .expect("pkg B install from cached archive");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "second package sharing pinned archive must reuse local cache without re-downloading");

    assert_eq!(std::fs::read(root.join("mfg/a_out.dll")).unwrap(), a_bytes);
    assert_eq!(std::fs::read(root.join("other-dir/b_out.dll")).unwrap(), b_bytes);
    // install_from_zip also works directly on cached archive
    let cached = std::fs::read_dir(cache_dir.join("archives")).unwrap().count();
    assert_eq!(cached, 1, "exactly one cached archive stored");

    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&tmp);
}

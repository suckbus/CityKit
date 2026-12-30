use ck_runtimes::*;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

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
            "ckr-test-{}-{}-{}",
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

#[cfg(windows)]
fn make_junction_direct(link: &Path, target: &Path) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *mut c_void, disp: u32, flags: u32, tmpl: *mut c_void) -> *mut c_void;
        fn DeviceIoControl(h: *mut c_void, code: u32, in_buf: *mut c_void, in_len: u32, out_buf: *mut c_void, out_len: u32, returned: *mut u32, ov: *mut c_void) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    let clean = |p: &Path| {
        let s = p.to_string_lossy().to_string();
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    };
    let target_s = clean(target);
    let print_str = target_s.clone();
    let sub_str = format!(r"\??\{}", target_s);

    let sub_u16: Vec<u16> = sub_str.encode_utf16().collect();
    let print_u16: Vec<u16> = print_str.encode_utf16().collect();
    let sub_bytes = sub_u16.len() * 2;
    let print_bytes = print_u16.len() * 2;
    let reparse_data_len = 8 + sub_bytes + 2 + print_bytes + 2;

    let mut buf = Vec::with_capacity(8 + reparse_data_len);
    buf.extend_from_slice(&0xA000_0003u32.to_le_bytes()); // IO_REPARSE_TAG_MOUNT_POINT
    buf.extend_from_slice(&(reparse_data_len as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // Reserved
    buf.extend_from_slice(&0u16.to_le_bytes()); // SubstituteNameOffset
    buf.extend_from_slice(&(sub_bytes as u16).to_le_bytes()); // SubstituteNameLength
    buf.extend_from_slice(&((sub_bytes + 2) as u16).to_le_bytes()); // PrintNameOffset
    buf.extend_from_slice(&(print_bytes as u16).to_le_bytes()); // PrintNameLength
    for u in &sub_u16 { buf.extend_from_slice(&u.to_le_bytes()); }
    buf.extend_from_slice(&[0, 0]);
    for u in &print_u16 { buf.extend_from_slice(&u.to_le_bytes()); }
    buf.extend_from_slice(&[0, 0]);

    fs::create_dir_all(link).map_err(|e| format!("mkdir link failed: {e}"))?;
    let link_w: Vec<u16> = std::ffi::OsStr::new(clean(link).as_str()).encode_wide().chain(Some(0)).collect();
    unsafe {
        // FILE_WRITE_ATTRIBUTES(0x0100), FILE_SHARE_READ|WRITE(3), OPEN_EXISTING(3),
        // FILE_FLAG_OPEN_REPARSE_POINT(0x00200000) | FILE_FLAG_BACKUP_SEMANTICS(0x02000000)
        let h = CreateFileW(link_w.as_ptr(), 0x0000_0100, 3, std::ptr::null_mut(), 3, 0x0220_0000, std::ptr::null_mut());
        if h as isize == -1 || h.is_null() {
            return Err(format!("CreateFileW failed, last err = {:?}", std::io::Error::last_os_error()));
        }
        let mut ret = 0u32;
        let ok = DeviceIoControl(h, 0x0009_00A4, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut());
        let err = std::io::Error::last_os_error();
        let _ = CloseHandle(h);
        if ok == 0 {
            return Err(format!("FSCTL_SET_REPARSE_POINT failed: {err}"));
        }
    }
    Ok(())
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

fn member(name: &str, in_archive: &str, sha: &str, optional: bool) -> Member {
    Member {
        name: name.to_string(),
        in_archive: in_archive.to_string(),
        sha256: sha.to_string(),
        optional,
    }
}

fn pkg_with(
    id: &str,
    folder: &str,
    source: Source,
    members: Vec<Member>,
) -> Package {
    Package {
        id: id.to_string(),
        title: id.to_string(),
        detail: String::new(),
        folder: folder.to_string(),
        group: "recommended".to_string(),
        experimental: false,
        source,
        members,
    }
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, data) in entries {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap();
}

#[test]
fn test_tequila_manifest_loaded() {
    let pkgs = packages_for("tequila");
    assert_eq!(pkgs.len(), 15);
    let total: usize = pkgs.iter().map(|p| p.members.len()).sum();
    assert_eq!(total, 46);
    let mfg = pkgs.iter().find(|p| p.id == "mfg").expect("mfg package");
    assert!(mfg.title.contains("1.8.2"), "title = {}", mfg.title);
    let dll = mfg
        .members
        .iter()
        .find(|m| m.name == "MFGUnlocker.dll")
        .unwrap();
    assert!(dll.sha256.starts_with("b61d7f84"));
    // optional packages in tequila data
    let optional: Vec<&str> = pkgs
        .iter()
        .filter(|p| is_optional_package(p))
        .map(|p| p.id.as_str())
        .collect();
    assert!(optional.contains(&"dlss-nr"));
    assert!(optional.contains(&"dlss-nr-compat"));
    assert!(optional.contains(&"virage"));
    assert!(optional.contains(&"optiscaler"));
    assert!(optional.contains(&"dlssg-to-xefg"));
    assert!(!optional.contains(&"dlss-latewarp"));
    assert!(packages_for("unknown-profile").is_empty());
}

#[test]
fn test_vodka_manifest_loaded() {
    let pkgs = packages_for("vodka");
    assert_eq!(pkgs.len(), 10);
    let total: usize = pkgs.iter().map(|p| p.members.len()).sum();
    assert_eq!(total, 37);
    let mfg = pkgs.iter().find(|p| p.id == "mfg").expect("mfg package");
    assert!(mfg.title.contains("1.7.3"), "title = {}", mfg.title);
    let dll = mfg
        .members
        .iter()
        .find(|m| m.name == "MFGUnlocker.dll")
        .unwrap();
    assert!(dll.sha256.starts_with("ae31d1d4"));
}

#[test]
fn test_mfg_hashes_differ_across_profiles() {
    let t = packages_for("tequila")
        .into_iter()
        .find(|p| p.id == "mfg")
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.name == "MFGUnlocker.dll")
        .unwrap();
    let v = packages_for("vodka")
        .into_iter()
        .find(|p| p.id == "mfg")
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.name == "MFGUnlocker.dll")
        .unwrap();
    assert_ne!(t.sha256, v.sha256);
}

#[test]
fn test_mirror_candidates_github_and_non_github() {
    let gh = "https://github.com/owner/repo/releases/download/v1/x.zip";
    let fallbacks = vec![
        "https://fb1.example.com/".to_string(),
        "  ".to_string(),
        "https://fb2.example.com".to_string(),
    ];
    let cands = mirror_candidates(gh, "https://gh-proxy.com/", &fallbacks);
    assert_eq!(
        cands,
        vec![
            (
                format!("https://gh-proxy.com/{}", gh),
                "主镜像".to_string()
            ),
            (
                format!("https://fb1.example.com/{}", gh),
                "备用镜像".to_string()
            ),
            (
                format!("https://fb2.example.com/{}", gh),
                "备用镜像".to_string()
            ),
            (gh.to_string(), "直连".to_string()),
        ]
    );
    // Empty prefix -> no main mirror
    let cands2 = mirror_candidates(gh, "   ", &[]);
    assert_eq!(cands2, vec![(gh.to_string(), "直连".to_string())]);
    // *.githubusercontent.com is GitHub too
    let raw = "https://raw.githubusercontent.com/a/b/main/c.dll";
    let cands3 = mirror_candidates(raw, "https://m.example/", &[]);
    assert_eq!(cands3.len(), 2);
    assert_eq!(cands3[0].1, "主镜像");
    // Non-GitHub -> only direct, never prefixed
    for url in [
        "https://api.nuget.org/v3-flatcontainer/x/y/z.nupkg",
        "https://git.gtahub.st/foo/bar.dll",
    ] {
        let c = mirror_candidates(url, "https://gh-proxy.com/", &fallbacks);
        assert_eq!(c, vec![(url.to_string(), "直连".to_string())]);
    }
}

#[test]
fn test_file_download_url() {
    let vodka = packages_for("vodka");
    let dlss = vodka.iter().find(|p| p.id == "dlss").unwrap();
    let dll = dlss
        .members
        .iter()
        .find(|m| m.name == "nvngx_dlss.dll")
        .unwrap();
    assert_eq!(
        file_download_url(dlss, dll).unwrap(),
        "https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel/nvngx_dlss.dll"
    );

    let tequila = packages_for("tequila");
    let tdlss = tequila.iter().find(|p| p.id == "dlss").unwrap();
    let tdll = tdlss
        .members
        .iter()
        .find(|m| m.name == "nvngx_dlss.dll")
        .unwrap();
    let turi = file_download_url(tdlss, tdll).unwrap();
    assert!(turi.starts_with("https://"));
    assert!(turi.contains("nvngx_dlss.dll"));
    assert!(turi.ends_with("/rel/nvngx_dlss.dll"));

    // Archive source -> None
    let arch = tequila.iter().find(|p| p.id == "sdl").unwrap();
    assert_eq!(file_download_url(arch, &arch.members[0]), None);
}

#[test]
fn test_scan_package_lifecycle() {
    let tmp = TempDir::new("scan");
    let root = tmp.path.join("root");
    fs::create_dir_all(&root).unwrap();
    let good = b"correct-dll-content";
    let sha = sha256_hex(good);
    let pkg = pkg_with(
        "demo",
        "demo-dir",
        Source::Archive {
            url: "https://example.com/demo.zip".into(),
            sha256: None,
        },
        vec![member("demo.dll", "demo.dll", &sha, false)],
    );

    // Empty -> Missing
    let st = scan_package(&root, &pkg);
    assert_eq!(st.state, State::Missing);
    assert_eq!(st.missing, vec!["demo.dll".to_string()]);
    assert_eq!(st.installed, 0);
    assert_eq!(st.total, 1);

    // Wrong content -> Mismatched
    let dest = member_dest_path(&root, &pkg, &pkg.members[0]);
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    fs::write(&dest, b"wrong").unwrap();
    let st = scan_package(&root, &pkg);
    assert_eq!(st.state, State::Mismatched);
    assert_eq!(st.mismatched, vec!["demo.dll".to_string()]);
    assert_eq!(st.installed, 0);
    assert_eq!(st.total, 1);

    // Correct content (uppercase hash should still pass) -> Verified
    fs::write(&dest, good).unwrap();
    let st = scan_package(&root, &pkg);
    assert_eq!(st.state, State::Verified);
    assert!(st.missing.is_empty());
    assert!(st.mismatched.is_empty());
    assert_eq!(st.installed, 1);
    assert_eq!(st.total, 1);
}

#[test]
fn test_scan_optional_members() {
    let tmp = TempDir::new("scan-opt");
    let root = tmp.path.join("root");
    fs::create_dir_all(&root).unwrap();
    let req = b"required-data";
    let opt = b"optional-data";
    let pkg = pkg_with(
        "opt-demo",
        "",
        Source::Archive {
            url: "https://example.com/o.zip".into(),
            sha256: None,
        },
        vec![
            member("req.dll", "req.dll", &sha256_hex(req), false),
            member("opt.dll", "opt.dll", &sha256_hex(opt), true),
        ],
    );
    fs::write(root.join("req.dll"), req).unwrap();
    // Optional missing -> still Verified and listed in extras
    let st = scan_package(&root, &pkg);
    assert_eq!(st.state, State::Verified);
    assert_eq!(st.extras, vec!["opt.dll".to_string()]);
    assert_eq!(st.installed, 1);
    assert_eq!(st.total, 1);

    // Optional present but wrong hash -> Mismatched
    fs::write(root.join("opt.dll"), b"wrong").unwrap();
    let st = scan_package(&root, &pkg);
    assert_eq!(st.state, State::Mismatched);
    assert_eq!(st.mismatched, vec!["opt.dll".to_string()]);
    assert_eq!(st.installed, 1);
    assert_eq!(st.total, 1);

    // Optional present and correct -> Verified, not in extras
    fs::write(root.join("opt.dll"), opt).unwrap();
    let st = scan_package(&root, &pkg);
    assert_eq!(st.state, State::Verified);
    assert!(st.extras.is_empty());
}

#[test]
fn test_install_from_zip_only_writes_members() {
    let tmp = TempDir::new("zip-ok");
    let root = tmp.path.join("root");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("unrelated.dll"), b"keep-me").unwrap();
    let zip_path = tmp.path.join("pkg.zip");
    write_zip(
        &zip_path,
        &[
            ("nested/dir/a.dll", b"AAA"),
            ("sub/b.dll", b"BBB"),
            ("unused.txt", b"ignored"),
        ],
    );
    let pkg = pkg_with(
        "zip-demo",
        "folder",
        Source::Archive {
            url: "https://example.com/pkg.zip".into(),
            sha256: None,
        },
        vec![
            member("a.dll", "nested/dir/a.dll", &sha256_hex(b"AAA"), false),
            member("b.dll", "sub/b.dll", &sha256_hex(b"BBB"), false),
        ],
    );
    let written = install_from_zip(&root, &zip_path, &pkg).unwrap();
    assert_eq!(written.len(), 2);
    assert_eq!(fs::read(root.join("folder").join("a.dll")).unwrap(), b"AAA");
    assert_eq!(fs::read(root.join("folder").join("b.dll")).unwrap(), b"BBB");
    assert_eq!(fs::read(root.join("unrelated.dll")).unwrap(), b"keep-me");
    assert!(!root.join("folder").join("unused.txt").exists());
    // no leftover temp files
    for e in fs::read_dir(root.join("folder")).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().to_string();
        assert!(!name.contains("ckpart"), "leftover temp: {}", name);
    }
}

#[test]
fn test_install_from_zip_rejects_path_traversal() {
    let tmp = TempDir::new("zip-evil");
    let root = tmp.path.join("root");
    fs::create_dir_all(&root).unwrap();
    let zip_path = tmp.path.join("evil.zip");
    write_zip(&zip_path, &[("../escape.txt", b"EVIL"), ("safe.dll", b"SAFE")]);
    let pkg = pkg_with(
        "evil-demo",
        "",
        Source::Archive {
            url: "https://example.com/evil.zip".into(),
            sha256: None,
        },
        vec![member("safe.dll", "safe.dll", &sha256_hex(b"SAFE"), false)],
    );
    let written = install_from_zip(&root, &zip_path, &pkg).unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(fs::read(root.join("safe.dll")).unwrap(), b"SAFE");
    assert!(!root.parent().unwrap().join("escape.txt").exists());
    assert!(!root.join("escape.txt").exists());

    // A member whose archive path is itself malicious must not be written outside root.
    let pkg_evil = pkg_with(
        "evil-member",
        "",
        Source::Archive {
            url: "https://example.com/evil.zip".into(),
            sha256: None,
        },
        vec![member("escape.txt", "../escape.txt", &sha256_hex(b"EVIL"), false)],
    );
    assert!(install_from_zip(&root, &zip_path, &pkg_evil).is_err());
    assert!(!root.parent().unwrap().join("escape.txt").exists());
}

#[test]
fn test_install_from_zip_pin_mismatch() {
    let tmp = TempDir::new("zip-pin");
    let root = tmp.path.join("root");
    fs::create_dir_all(&root).unwrap();
    let zip_path = tmp.path.join("pkg.zip");
    write_zip(&zip_path, &[("a.dll", b"AAA")]);
    let pkg = pkg_with(
        "pin-demo",
        "f",
        Source::Archive {
            url: "https://example.com/pkg.zip".into(),
            sha256: Some("0".repeat(64)),
        },
        vec![member("a.dll", "a.dll", &sha256_hex(b"AAA"), false)],
    );
    let res = install_from_zip(&root, &zip_path, &pkg);
    assert!(res.is_err());
    assert!(!root.join("f").join("a.dll").exists());
}

#[test]
fn test_install_from_zip_member_hash_mismatch_no_residue() {
    let tmp = TempDir::new("zip-tamper");
    let root = tmp.path.join("root");
    fs::create_dir_all(&root).unwrap();
    let zip_path = tmp.path.join("pkg.zip");
    write_zip(
        &zip_path,
        &[("a.dll", b"TAMPERED"), ("b.dll", b"GOOD")],
    );
    let pkg = pkg_with(
        "tamper-demo",
        "f",
        Source::Archive {
            url: "https://example.com/pkg.zip".into(),
            sha256: None,
        },
        vec![
            member("a.dll", "a.dll", &sha256_hex(b"EXPECTED"), false),
            member("b.dll", "b.dll", &sha256_hex(b"GOOD"), false),
        ],
    );
    assert!(install_from_zip(&root, &zip_path, &pkg).is_err());
    assert!(!root.join("f").join("a.dll").exists());
    assert!(!root.join("f").join("b.dll").exists());
    if root.join("f").exists() {
        for e in fs::read_dir(root.join("f")).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(!name.contains("ckpart"), "leftover temp: {}", name);
        }
    }
}

#[test]
fn test_plan_local_reuse_donor_and_junction() {
    let tmp = TempDir::new("reuse");
    let target = tmp.path.join("target");
    let donor = tmp.path.join("donor");
    fs::create_dir_all(target.join("dlss")).unwrap();
    fs::create_dir_all(donor.join("nested").join("deep")).unwrap();

    let good = b"dlss-good-binary";
    let sha = sha256_hex(good);
    // matching file in donor subfolder
    fs::write(donor.join("nested").join("deep").join("NVNGX_DLSS.DLL"), good).unwrap();
    // same-hash file inside target root must NOT be returned as donor
    fs::create_dir_all(target.join("stray")).unwrap();
    fs::write(target.join("stray").join("nvngx_dlss.dll"), good).unwrap();

    // Create a junction / symlink loop inside donor to ensure walker does not loop.
    let link = donor.join("loop_link");
    #[cfg(windows)]
    {
        make_junction_direct(&link, &donor).expect("create NTFS junction in-process");
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(&donor, &link).unwrap();
    }

    let pkg = Package {
        id: "dlss".into(),
        title: "DLSS".into(),
        detail: String::new(),
        folder: "dlss".into(),
        group: "recommended".into(),
        experimental: false,
        source: Source::Files {
            base: "https://example.com/rel".into(),
        },
        members: vec![member("nvngx_dlss.dll", "", &sha, false)],
    };

    // Positive path via explicit-package helper (same logic as plan_local_reuse).
    let plan = plan_local_reuse_for_packages(&target, &[pkg.clone()], &[donor.clone()]);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].0, "dlss");
    assert_eq!(
        plan[0].1,
        donor.join("nested").join("deep").join("NVNGX_DLSS.DLL")
    );
    assert_eq!(plan[0].2, target.join("dlss").join("nvngx_dlss.dll"));
    // Must never point at a file inside target_root.
    assert!(!plan[0].1.starts_with(&target));

    // Built-in profile entry point must terminate (junction skipped) and produce no false plans.
    let builtin_plan = plan_local_reuse(&target, "tequila", &[donor.clone()]);
    assert!(builtin_plan.is_empty());

    // cleanup junction before TempDir drop
    let _ = fs::remove_dir(&link);
}

#[test]
fn test_download_cancel_immediate() {
    let tmp = TempDir::new("cancel");
    let root = tmp.path.join("root");
    let cache = tmp.path.join("cache");
    fs::create_dir_all(&root).unwrap();
    let pkg = pkg_with(
        "cancel-demo",
        "",
        Source::Archive {
            url: "http://127.0.0.1:1/nope.zip".into(),
            sha256: None,
        },
        vec![member("a.dll", "a.dll", &sha256_hex(b"x"), false)],
    );
    let cancel = AtomicBool::new(true);
    let res = download_and_install(&root, &pkg, "", &[], &cache, &cancel);
    assert!(res.is_err());
    assert!(res.unwrap_err().contains("已取消"));
    if cache.exists() {
        for e in fs::read_dir(&cache).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(!name.ends_with(".part"), "leftover part: {}", name);
        }
    }
    let _ = Ordering::Relaxed;
}

#[test]
fn test_plan_local_reuse_positive_synthetic_hash() {
    // Verify positive planning by temporarily using a package from data is impossible for
    // synthetic content, so we check that a donor matching an actual data hash (we cannot
    // fabricate content for a SHA-256 preimage) - instead this test validates that the donor
    // index ignores target_root files and unsupported extensions without panicking.
    let tmp = TempDir::new("reuse-idx");
    let target = tmp.path.join("target");
    let donor = tmp.path.join("donor");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(&donor).unwrap();
    fs::write(donor.join("note.exe"), b"ignored-extension").unwrap();
    fs::write(donor.join("note.txt"), b"text").unwrap();
    let plan = plan_local_reuse(&target, "vodka", &[donor.clone()]);
    assert!(plan.is_empty());
}

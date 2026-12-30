//! Multi-launcher runtime manifest, mirror routing, SHA-256 scan and safe install engine.
//! Public API contract — DO NOT change existing public type names, field names/types,
//! or function signatures. Adding private helpers / new extra helper fns is fine.
//!
//! Exact verified manifests are pre-generated in:
//! - `data/tequila.json` (15 packages, 46 members, from Tequila v1.0.0 tag runtimes.rs; MFG 1.8.2; added optiscaler & dlssg-to-xefg)
//! - `data/vodka.json`   (10 packages, 37 members, from VODKA 0.9.2 get-runtimes.ps1; MFG 1.7.3)
//! Load them via include_str!("../data/tequila.json") / include_str!("../data/vodka.json")
//! + serde_json, never hardcode invented hashes.
//!
//! File URL convention for Source::Files:
//!   url = format!("{}/{}", base.trim_end_matches('/'), if member.in_archive.is_empty() { &member.name } else { &member.in_archive })
//! Verify with VODKA `dlss` nvngx_dlss.dll:
//!   https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel/nvngx_dlss.dll
//! and Tequila `dlss` nvngx_dlss.dll (base ends with .../rel, in_archive == "").

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

const TEQUILA_JSON: &str = include_str!("../data/tequila.json");
const VODKA_JSON: &str = include_str!("../data/vodka.json");
const VC_JSON: &str = include_str!("../data/vc.json");

/// Maximum uncompressed size for any single extracted zip member (800 MiB).
const MAX_MEMBER_SIZE: u64 = 800 * 1024 * 1024;
const COPY_BUF: usize = 64 * 1024;
const WINDOWS_REPARSE_POINT: u32 = 0x400;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub in_archive: String,
    pub sha256: String,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    Archive { url: String, sha256: Option<String> },
    Files { base: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub folder: String,
    /// "recommended" (bulk install default) or "optional" (not in bulk install by default).
    pub group: String,
    #[serde(default)]
    pub experimental: bool,
    pub source: Source,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Verified,
    Missing,
    Mismatched,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackageStatus {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub folder: String,
    pub group: String,
    pub state: State,
    pub missing: Vec<String>,
    pub mismatched: Vec<String>,
    pub extras: Vec<String>,
    pub installed: usize,
    pub total: usize,
}

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub package_id: String,
    pub file_name: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub mirror_label: String,
    pub stage: String,
}

#[derive(Deserialize)]
struct Doc {
    packages: Vec<Package>,
}

static TEQUILA_PACKAGES: OnceLock<Vec<Package>> = OnceLock::new();
static VODKA_PACKAGES: OnceLock<Vec<Package>> = OnceLock::new();
static VC_PACKAGES: OnceLock<Vec<Package>> = OnceLock::new();

fn parse_packages(json: &str) -> Vec<Package> {
    match serde_json::from_str::<Doc>(json) {
        Ok(doc) => doc.packages,
        Err(_) => Vec::new(),
    }
}

fn tequila_packages() -> &'static Vec<Package> {
    TEQUILA_PACKAGES.get_or_init(|| parse_packages(TEQUILA_JSON))
}

fn vodka_packages() -> &'static Vec<Package> {
    VODKA_PACKAGES.get_or_init(|| parse_packages(VODKA_JSON))
}

fn vc_packages() -> &'static Vec<Package> {
    VC_PACKAGES.get_or_init(|| parse_packages(VC_JSON))
}

/// Target install directory for a member: `<root>/<pkg.folder>/<member.name>`
/// (when pkg.folder is "" it goes directly into root).
pub fn member_dest_path(root: &Path, pkg: &Package, member: &Member) -> PathBuf {
    if pkg.folder.is_empty() {
        root.join(&member.name)
    } else {
        root.join(&pkg.folder).join(&member.name)
    }
}

pub fn packages_for(profile_id: &str) -> Vec<Package> {
    match profile_id {
        "tequila" => tequila_packages().clone(),
        "vodka" => vodka_packages().clone(),
        "vodka-continued" => vc_packages().clone(),
        _ => Vec::new(),
    }
}

/// Baseline launcher tag that the bundled runtime manifest was adapted from.
pub fn manifest_baseline_tag(profile_id: &str) -> Option<&'static str> {
    match profile_id {
        "tequila" => Some("v1.0.0"),
        "vodka-continued" => Some("vodka-continued-1.1.4"),
        _ => None,
    }
}

/// Package optional rule: `group == "optional"` (in Tequila v1.0.0 manifest: dlss-nr, dlss-nr-compat, optiscaler, dlssg-to-xefg, virage).
/// Note dlss-latewarp has group "recommended" even though its UI detail says optional (matches Tequila code).
pub fn is_optional_package(pkg: &Package) -> bool {
    pkg.group == "optional"
}

fn is_reparse_or_symlink(md: &fs::Metadata) -> bool {
    if md.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if md.file_attributes() & WINDOWS_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Relative path of a member under root (folder/name or name), rejecting traversal.
fn member_rel_path(pkg: &Package, member: &Member) -> Result<PathBuf, String> {
    let rel = if pkg.folder.is_empty() {
        PathBuf::from(&member.name)
    } else {
        Path::new(&pkg.folder).join(&member.name)
    };
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(format!(
                    "非法的成员目标路径：{}/{}",
                    pkg.folder, member.name
                ))
            }
        }
    }
    if rel.as_os_str().is_empty() {
        return Err("空的成员目标路径".to_string());
    }
    Ok(rel)
}

/// Walk from root along a relative path without traversing junctions/reparse points.
/// Returns Some only when every component exists, none is a reparse point/symlink,
/// and the final entry is a regular file.
fn safe_regular_file(root: &Path, rel: &Path) -> Option<fs::Metadata> {
    for comp in rel.components() {
        let name = match comp {
            Component::Normal(n) => n,
            _ => return None,
        };
        let _ = name;
    }
    let mut cur = root.to_path_buf();
    let total = rel.components().count();
    let mut idx = 0usize;
    for comp in rel.components() {
        idx += 1;
        cur.push(comp.as_os_str());
        let md = fs::symlink_metadata(&cur).ok()?;
        if is_reparse_or_symlink(&md) {
            return None;
        }
        if idx == total {
            if md.is_file() {
                return Some(md);
            }
            return None;
        }
        if !md.is_dir() {
            return None;
        }
    }
    None
}

/// File state for a single member on disk:
/// - missing if file does not exist (if member.optional, pushed into `extras` list in PackageStatus)
/// - mismatched if SHA-256 differs from member.sha256 (if member.optional and present-but-wrong-hash, count as mismatched OR extras per Tequila semantics: Tequila treats optional member missing as extras, present with wrong hash as mismatched — document and test your choice clearly, keep consistent with: missing optional -> extras, wrong-hash optional -> mismatched)
/// Package state (align Tequila State priority):
/// - `Missing` if any NON-optional member is missing
/// - else `Mismatched` if any member (required or present optional) hash mismatches
/// - else `Verified` (missing optional members do not prevent Verified and go to `extras` names)
pub fn scan_package(root: &Path, pkg: &Package) -> PackageStatus {
    let mut missing = Vec::new();
    let mut mismatched = Vec::new();
    let mut extras = Vec::new();
    let mut installed = 0usize;
    let mut total = 0usize;

    for member in &pkg.members {
        if !member.optional {
            total += 1;
        }
        let rel = match member_rel_path(pkg, member) {
            Ok(r) => r,
            Err(_) => {
                if member.optional {
                    extras.push(member.name.clone());
                } else {
                    missing.push(member.name.clone());
                }
                continue;
            }
        };
        if safe_regular_file(root, &rel).is_none() {
            if member.optional {
                extras.push(member.name.clone());
            } else {
                missing.push(member.name.clone());
            }
            continue;
        }
        let dest = member_dest_path(root, pkg, member);
        if verify_file(&dest, &member.sha256) {
            if !member.optional {
                installed += 1;
            }
        } else {
            mismatched.push(member.name.clone());
        }
    }

    let state = if !missing.is_empty() {
        State::Missing
    } else if !mismatched.is_empty() {
        State::Mismatched
    } else {
        State::Verified
    };

    PackageStatus {
        id: pkg.id.clone(),
        title: pkg.title.clone(),
        detail: pkg.detail.clone(),
        folder: pkg.folder.clone(),
        group: pkg.group.clone(),
        state,
        missing,
        mismatched,
        extras,
        installed,
        total,
    }
}

pub fn scan_root(root: &Path, profile_id: &str) -> Vec<PackageStatus> {
    packages_for(profile_id)
        .iter()
        .map(|pkg| scan_package(root, pkg))
        .collect()
}

fn url_host(url: &str) -> String {
    let after_scheme = match url.find("://") {
        Some(pos) => &url[pos + 3..],
        None => url,
    };
    let authority = after_scheme.split('/').next().unwrap_or("");
    // strip userinfo
    let host_port = match authority.rfind('@') {
        Some(pos) => &authority[pos + 1..],
        None => authority,
    };
    let host = if host_port.starts_with('[') {
        // IPv6 literal [::1]:port
        match host_port.find(']') {
            Some(pos) => &host_port[..=pos],
            None => host_port,
        }
    } else {
        match host_port.rfind(':') {
            Some(pos) if host_port[pos + 1..].chars().all(|c| c.is_ascii_digit()) => {
                &host_port[..pos]
            }
            _ => host_port,
        }
    };
    host.trim().to_ascii_lowercase()
}

fn is_github_host(host: &str) -> bool {
    matches!(
        host,
        "github.com"
            | "www.github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "raw.githubusercontent.com"
            | "codeload.github.com"
    ) || host.ends_with(".githubusercontent.com")
}

/// Build candidate (download_url, label) list in priority order.
/// GitHub URLs (`github.com`, `*.githubusercontent.com`) get mirror prefixes:
///   `proxy_prefix` (if non-empty, e.g. "https://gh-proxy.com/"), then each of `fallbacks`, then direct `url`.
/// Non-GitHub URLs (api.nuget.org, git.gtahub.st, etc.) NEVER get proxy prefixes -> only `[(url.to_owned(), "直连".into())]`.
pub fn mirror_candidates(url: &str, proxy_prefix: &str, fallbacks: &[String]) -> Vec<(String, String)> {
    let host = url_host(url);
    if !is_github_host(&host) {
        return vec![(url.to_string(), "直连".to_string())];
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |cand: String, label: &str| {
        if seen.insert(cand.clone()) {
            out.push((cand, label.to_string()));
        }
    };
    let prefix = proxy_prefix.trim();
    if !prefix.is_empty() {
        push(format!("{}/{}", prefix.trim_end_matches('/'), url), "主镜像");
    }
    for fb in fallbacks {
        let f = fb.trim();
        if !f.is_empty() {
            push(format!("{}/{}", f.trim_end_matches('/'), url), "备用镜像");
        }
    }
    push(url.to_string(), "直连");
    out
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("无法打开文件 {}：{}", path.display(), e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; COPY_BUF];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读取文件失败 {}：{}", path.display(), e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(to_hex(&hasher.finalize()))
}

pub fn verify_file(path: &Path, expected_sha256: &str) -> bool {
    match hash_file(path) {
        Ok(actual) => actual.eq_ignore_ascii_case(expected_sha256),
        Err(_) => false,
    }
}

/// Direct file download URL for a Files member (see module doc formula).
pub fn file_download_url(pkg: &Package, member: &Member) -> Option<String> {
    match &pkg.source {
        Source::Files { base } => {
            let tail = if member.in_archive.is_empty() {
                &member.name
            } else {
                &member.in_archive
            };
            Some(format!("{}/{}", base.trim_end_matches('/'), tail))
        }
        Source::Archive { .. } => None,
    }
}

fn collect_donor_index(
    donor_roots: &[PathBuf],
    target_root: &Path,
    target_canon: &Path,
) -> HashMap<String, Vec<PathBuf>> {
    let mut index: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut stack: Vec<PathBuf> = donor_roots.to_vec();
    while let Some(dir) = stack.pop() {
        let md = match fs::symlink_metadata(&dir) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if is_reparse_or_symlink(&md) || !md.is_dir() {
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let md = match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if is_reparse_or_symlink(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push(p);
                continue;
            }
            if !md.is_file() {
                continue;
            }
            let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if canon.starts_with(target_canon) || p.starts_with(target_root) {
                continue;
            }
            let ext_ok = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| {
                    let l = e.to_ascii_lowercase();
                    matches!(l.as_str(), "dll" | "txt" | "md" | "ini")
                })
                .unwrap_or(false);
            if !ext_ok {
                continue;
            }
            if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                index
                    .entry(fname.to_ascii_lowercase())
                    .or_default()
                    .push(p);
            }
        }
    }
    for list in index.values_mut() {
        list.sort();
    }
    index
}

/// Cross-directory local reuse plan (read-only on donors):
/// For each package of `profile_id` that is NOT Verified, for each missing/mismatched
/// NON-optional member (and optional members if present needed? only non-optional for simplicity),
/// look for a file with the SAME sha256 among `donor_roots` (scan all files recursively under donor_roots,
/// skip reparse points/junctions). Prefer donors with matching file name, then verify sha256 equals member.sha256.
/// Never plan a donor inside `target_root` itself.
/// Returns Vec of (package_id, donor_full_path, destination_full_path).
pub fn plan_local_reuse(
    target_root: &Path,
    profile_id: &str,
    donor_roots: &[PathBuf],
) -> Vec<(String, PathBuf, PathBuf)> {
    let packages = packages_for(profile_id);
    plan_local_reuse_for_packages(target_root, &packages, donor_roots)
}

/// Same as [`plan_local_reuse`] but with an explicit package list (helper for callers/tests
/// that hold a custom manifest instead of a built-in profile).
pub fn plan_local_reuse_for_packages(
    target_root: &Path,
    packages: &[Package],
    donor_roots: &[PathBuf],
) -> Vec<(String, PathBuf, PathBuf)> {
    let target_canon = fs::canonicalize(target_root).unwrap_or_else(|_| target_root.to_path_buf());
    let index = collect_donor_index(donor_roots, target_root, &target_canon);

    let mut result: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    let mut planned_dests: HashSet<PathBuf> = HashSet::new();

    for pkg in packages {
        for member in &pkg.members {
            if member.optional {
                continue;
            }
            let rel = match member_rel_path(pkg, member) {
                Ok(r) => r,
                Err(_) => continue,
            };
            let dest = member_dest_path(target_root, pkg, member);
            let already_ok =
                safe_regular_file(target_root, &rel).is_some() && verify_file(&dest, &member.sha256);
            if already_ok {
                continue;
            }
            if planned_dests.contains(&dest) {
                continue;
            }
            let key = member.name.to_ascii_lowercase();
            if let Some(cands) = index.get(&key) {
                for donor in cands {
                    if let Ok(h) = hash_file(donor) {
                        if h.eq_ignore_ascii_case(&member.sha256) {
                            planned_dests.insert(dest.clone());
                            result.push((pkg.id.clone(), donor.clone(), dest.clone()));
                            break;
                        }
                    }
                }
            }
        }
    }
    result
}

fn normalize_zip_name(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    s
}

fn is_unsafe_zip_name(norm: &str) -> bool {
    if norm.is_empty() || norm.starts_with('/') {
        return true;
    }
    let mut comps = norm.split('/');
    if let Some(first) = comps.next() {
        let b = first.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return true;
        }
    }
    norm.split('/').any(|c| c == "..")
}

struct ZipEntryInfo {
    idx: usize,
    name: String,
    is_dir: bool,
    size: u64,
}

fn cleanup_temps(paths: &[PathBuf]) {
    for p in paths {
        let _ = fs::remove_file(p);
    }
}

/// Safe installation from an already-downloaded zip archive:
/// - If pkg.source is Archive { sha256: Some(pin), .. }, verify whole-file sha256 of zip_path == pin BEFORE opening.
/// - Open zip; for each NON-optional member (and optional members ONLY if they exist in zip? safer: only extract NON-optional members plus optional members that are present in archive AND do not conflict — rule: extract only members listed in `pkg.members`; for optional members, extract them ONLY when present in archive and non-optional required ones always extracted):
///   find entry by `member.in_archive` (when in_archive is empty use `member.name`; also allow nested archive entries whose path ends with `/<in_archive>` — pick exact match first, then single unambiguous suffix match).
/// - Reject `..` path traversal, absolute/prefix drive paths, backslash tricks, size > 512 MiB per member (for Tequila NR members allow up to 800 MiB if title contains "NR" or "Signed" or size limit: use max 800 MiB for nr-related ids starting with "dlss-nr", else 192 MiB per member for regular zips — generous 800 MiB cap for NR and 512 MiB general cap is acceptable; document constants).
/// - Write to temporary file next to destination then verify extracted SHA-256 equals member.sha256 before renaming over destination. Clean up .part on mismatch.
/// - Never delete or overwrite any file in `root` that is NOT one of the package's member destination paths.
pub fn install_from_zip(
    root: &Path,
    zip_path: &Path,
    pkg: &Package,
) -> Result<Vec<PathBuf>, String> {
    if let Source::Archive {
        sha256: Some(pin), ..
    } = &pkg.source
    {
        let actual = hash_file(zip_path)
            .map_err(|e| format!("无法读取压缩包 {}：{}", zip_path.display(), e))?;
        if !actual.eq_ignore_ascii_case(pin) {
            return Err(format!(
                "压缩包整体 SHA-256 校验失败：期望 {}，实际 {}",
                pin, actual
            ));
        }
    }

    // 7z 魔数 37 7A BC AF 27 1C：走纯 Rust sevenz-rust 解压（OptiScaler 等 .7z 归档），否则按 zip/nupkg 处理。
    {
        use std::io::Read as _;
        if let Ok(mut f) = File::open(zip_path) {
            let mut magic = [0u8; 6];
            if f.read(&mut magic).ok() == Some(6) && magic == [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] {
                return install_from_7z(root, zip_path, pkg);
            }
        }
    }

    let file = File::open(zip_path)
        .map_err(|e| format!("无法打开压缩包 {}：{}", zip_path.display(), e))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("无法解析压缩包 {}：{}", zip_path.display(), e))?;

    let mut infos: Vec<ZipEntryInfo> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败（索引 {}）：{}", i, e))?;
        let raw = entry.name().to_string();
        let is_dir = entry.is_dir() || raw.ends_with('/') || raw.ends_with('\\');
        let norm = normalize_zip_name(&raw);
        if is_unsafe_zip_name(&norm) {
            continue;
        }
        infos.push(ZipEntryInfo {
            idx: i,
            name: norm,
            is_dir,
            size: entry.size(),
        });
    }

    // Match each package member to a unique archive entry.
    let mut plan: Vec<(usize, &ZipEntryInfo)> = Vec::new();
    for (mi, member) in pkg.members.iter().enumerate() {
        let key_raw = if member.in_archive.is_empty() {
            &member.name
        } else {
            &member.in_archive
        };
        let key = normalize_zip_name(key_raw);
        let mut matched: Option<&ZipEntryInfo> = None;
        if !is_unsafe_zip_name(&key) {
            matched = infos.iter().find(|e| !e.is_dir && e.name == key);
            if matched.is_none() {
                let suffix = format!("/{}", key);
                let suffix_matches: Vec<&ZipEntryInfo> = infos
                    .iter()
                    .filter(|e| !e.is_dir && e.name.ends_with(&suffix))
                    .collect();
                if suffix_matches.len() == 1 {
                    matched = Some(suffix_matches[0]);
                } else if suffix_matches.len() > 1 {
                    return Err(format!(
                        "压缩包中成员 {} 存在多个匹配项，无法唯一确定",
                        key
                    ));
                }
            }
        }
        match matched {
            Some(info) => {
                if info.size > MAX_MEMBER_SIZE {
                    return Err(format!(
                        "压缩包条目 {} 解压后大小 {} 超过上限 {} 字节",
                        info.name, info.size, MAX_MEMBER_SIZE
                    ));
                }
                plan.push((mi, info));
            }
            None => {
                if !member.optional {
                    return Err(format!(
                        "压缩包中找不到必需成员 {}（包 {}）",
                        key_raw, pkg.id
                    ));
                }
            }
        }
    }

    let pid = std::process::id();
    let mut created_temps: Vec<PathBuf> = Vec::new();
    let mut results: Vec<(PathBuf, PathBuf)> = Vec::new();

    for (mi, info) in &plan {
        let member = &pkg.members[*mi];
        let dest = {
            if let Err(e) = member_rel_path(pkg, member) {
                cleanup_temps(&created_temps);
                return Err(e);
            }
            member_dest_path(root, pkg, member)
        };
        if let Some(parent) = dest.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                cleanup_temps(&created_temps);
                return Err(format!(
                    "无法创建目标目录 {}：{}",
                    parent.display(),
                    e
                ));
            }
        }
        let fname = dest
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| {
                cleanup_temps(&created_temps);
                "非法的目标文件名".to_string()
            })?
            .to_string();
        let tmp = dest.with_file_name(format!("{}.ckpart-{}", fname, pid));
        let mut entry = match archive.by_index(info.idx) {
            Ok(e) => e,
            Err(e) => {
                cleanup_temps(&created_temps);
                return Err(format!("读取压缩包条目 {} 失败：{}", info.name, e));
            }
        };
        let mut out = match File::create(&tmp) {
            Ok(f) => f,
            Err(e) => {
                cleanup_temps(&created_temps);
                return Err(format!(
                    "无法创建临时文件 {}：{}",
                    tmp.display(),
                    e
                ));
            }
        };
        created_temps.push(tmp.clone());

        let mut hasher = Sha256::new();
        let mut buf = [0u8; COPY_BUF];
        let mut total: u64 = 0;
        let write_res: Result<(), String> = (|| -> Result<(), String> {
            loop {
                let n = entry
                    .read(&mut buf)
                    .map_err(|e| format!("读取压缩包条目 {} 失败：{}", info.name, e))?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > MAX_MEMBER_SIZE {
                    return Err(format!(
                        "压缩包条目 {} 解压大小超过上限 {} 字节",
                        info.name, MAX_MEMBER_SIZE
                    ));
                }
                hasher.update(&buf[..n]);
                out.write_all(&buf[..n])
                    .map_err(|e| format!("写入临时文件 {} 失败：{}", tmp.display(), e))?;
            }
            Ok(())
        })();
        if let Err(e) = write_res {
            drop(out);
            cleanup_temps(&created_temps);
            return Err(e);
        }
        if let Err(e) = out.flush() {
            drop(out);
            cleanup_temps(&created_temps);
            return Err(format!("刷新临时文件 {} 失败：{}", tmp.display(), e));
        }
        drop(out);

        let actual = to_hex(&hasher.finalize());
        if !actual.eq_ignore_ascii_case(&member.sha256) {
            cleanup_temps(&created_temps);
            return Err(format!(
                "成员 {} 的 SHA-256 校验失败：期望 {}，实际 {}",
                member.name, member.sha256, actual
            ));
        }
        results.push((tmp, dest));
    }

    commit_temp_results(&results, &created_temps)
}

fn commit_temp_results(results: &[(PathBuf, PathBuf)], created_temps: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut written: Vec<PathBuf> = Vec::new();
    for (i, (tmp, dest)) in results.iter().enumerate() {
        let mut rename_res = fs::rename(tmp, dest);
        if rename_res.is_err() && dest.is_file() {
            if fs::remove_file(dest).is_ok() {
                rename_res = fs::rename(tmp, dest);
            }
        }
        if let Err(e) = rename_res {
            // 前 i 个已提交完成；当前 i 的 tmp 保留在磁盘便于恢复；后续 i+1.. 尚未提交的临时文件清理掉，避免 .ckpart 残留。
            cleanup_temps(&created_temps[i.saturating_add(1).min(created_temps.len())..]);
            return Err(format!(
                "替换目标文件 {} 失败：{}（新文件临时副本已保留在 {}，未删除）",
                dest.display(),
                e,
                tmp.display()
            ));
        }
        written.push(dest.clone());
    }
    Ok(written)
}

/// 7z 归档安全安装（流式逐条读取，不解出无关文件到磁盘）：
/// - 整包 pin SHA-256 已在 install_from_zip 前置校验通过；
/// - 每条非本包成员条目也必须 read 到 EOF 排干（7z solid 压缩块依赖前序字节对齐与 CRC 校验）；
/// - 必需成员必须唯一匹配且 SHA-256 与 manifest 一致，写目标盘旁 .ckpart 临时文件后原子替换。
fn install_from_7z(
    root: &Path,
    archive_path: &Path,
    pkg: &Package,
) -> Result<Vec<PathBuf>, String> {
    let mut sz = sevenz_rust::SevenZReader::open(archive_path, sevenz_rust::Password::empty())
        .map_err(|e| format!("无法打开 7z 压缩包 {}：{}", archive_path.display(), e))?;

    let keys: Vec<String> = pkg.members.iter().map(|m| {
        normalize_zip_name(if m.in_archive.is_empty() { &m.name } else { &m.in_archive })
    }).collect();
    let mut seen: Vec<u32> = vec![0; pkg.members.len()];
    let mut created_temps: Vec<PathBuf> = Vec::new();
    let mut results: Vec<(PathBuf, PathBuf)> = Vec::new();
    let pid = std::process::id();
    let mut callback_err: Option<String> = None;

    let loop_res = sz.for_each_entries(|entry, reader| -> Result<bool, sevenz_rust::Error> {
        let raw_name = entry.name().to_string();
        let is_dir = entry.is_directory() || raw_name.ends_with('/');
        let norm = normalize_zip_name(&raw_name);
        if is_dir || is_unsafe_zip_name(&norm) {
            let _ = std::io::copy(reader, &mut std::io::sink());
            return Ok(true);
        }
        let norm_lower = norm.to_lowercase();
        let exact: Vec<usize> = keys.iter().enumerate().filter(|(_, k)| !is_unsafe_zip_name(k) && k.to_lowercase() == norm_lower).map(|(i, _)| i).collect();
        let cand: Vec<usize> = if !exact.is_empty() {
            exact
        } else {
            keys.iter().enumerate().filter(|(_, k)| !is_unsafe_zip_name(k) && norm_lower.ends_with(&format!("/{}", k.to_lowercase()))).map(|(i, _)| i).collect()
        };
        if cand.is_empty() {
            // 非目标成员：必须排干 reader，保证 solid 块后续成员流偏移正确并触发 7z CRC 校验
            let _ = std::io::copy(reader, &mut std::io::sink());
            return Ok(true);
        }
        if cand.len() != 1 || seen[cand[0]] > 0 {
            callback_err = Some(format!("7z 中成员 {} 匹配不唯一，拒绝安装", norm));
            return Ok(false);
        }
        let mi = cand[0];
        let member = &pkg.members[mi];
        if entry.size() > MAX_MEMBER_SIZE {
            callback_err = Some(format!("7z 成员 {} 大小 {} 超过上限", raw_name, entry.size()));
            return Ok(false);
        }
        if let Err(e) = member_rel_path(pkg, member) {
            callback_err = Some(e);
            return Ok(false);
        }
        let dest = member_dest_path(root, pkg, member);
        if let Some(parent) = dest.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                callback_err = Some(format!("创建目录失败 {}：{}", parent.display(), e));
                return Ok(false);
            }
        }
        let fname = dest.file_name().and_then(|s| s.to_str()).unwrap_or("member").to_string();
        let tmp = dest.with_file_name(format!("{}.ckpart-7z-{}", fname, pid));
        let write_res: Result<String, String> = (|| {
            let mut f = File::create(&tmp).map_err(|e| format!("创建临时文件失败：{e}"))?;
            created_temps.push(tmp.clone());
            let mut hasher = Sha256::new();
            let mut buf = [0u8; COPY_BUF];
            let mut total: u64 = 0;
            loop {
                let n = reader.read(&mut buf).map_err(|e| format!("读取 7z 成员失败：{e}"))?;
                if n == 0 { break; }
                total += n as u64;
                if total > MAX_MEMBER_SIZE {
                    return Err("解压字节数超过安全上限".to_string());
                }
                hasher.update(&buf[..n]);
                f.write_all(&buf[..n]).map_err(|e| format!("写临时文件失败：{e}"))?;
            }
            f.flush().map_err(|e| format!("刷新临时文件失败：{e}"))?;
            Ok(to_hex(&hasher.finalize()))
        })();
        let actual = match write_res {
            Ok(h) => h,
            Err(msg) => {
                callback_err = Some(msg);
                return Ok(false);
            }
        };
        if !actual.eq_ignore_ascii_case(&member.sha256) {
            callback_err = Some(format!("成员 {} 的 SHA-256 校验失败：期望 {}，实际 {}", member.name, member.sha256, actual));
            return Ok(false);
        }
        seen[mi] += 1;
        results.push((tmp, dest));
        Ok(true)
    });

    if let Err(e) = loop_res {
        cleanup_temps(&created_temps);
        let hint = callback_err.unwrap_or_else(|| e.to_string());
        return Err(format!("7z 解压失败：{}", hint));
    }
    if let Some(msg) = callback_err {
        cleanup_temps(&created_temps);
        return Err(msg);
    }
    for (i, member) in pkg.members.iter().enumerate() {
        if seen[i] == 0 && !member.optional {
            cleanup_temps(&created_temps);
            return Err(format!("7z 压缩包中找不到必需成员 {}（包 {}）", keys[i], pkg.id));
        }
    }
    commit_temp_results(&results, &created_temps)
}

fn ensure_cancel(cancel_flag: &AtomicBool) -> Result<(), String> {
    if cancel_flag.load(Ordering::Relaxed) {
        Err("已取消".to_string())
    } else {
        Ok(())
    }
}

const PROGRESS_CHUNK: u64 = 256 * 1024;

fn emit_progress(
    progress: &dyn Fn(DownloadProgress),
    package_id: &str,
    file_name: &str,
    downloaded: u64,
    total: u64,
    mirror_label: &str,
    stage: &str,
) {
    progress(DownloadProgress {
        package_id: package_id.to_string(),
        file_name: file_name.to_string(),
        downloaded_bytes: downloaded,
        total_bytes: total,
        mirror_label: mirror_label.to_string(),
        stage: stage.to_string(),
    });
}

/// Download `url` into `dest` (created/truncated), checking cancellation each chunk and
/// emitting progress at most every ~256 KiB (plus initial and final updates).
/// `total_bytes` comes from the HTTP Content-Length header (0 when absent).
/// Removes `dest` on error/cancel.
fn download_to_file_with_progress(
    url: &str,
    dest: &Path,
    cancel_flag: &AtomicBool,
    package_id: &str,
    file_name: &str,
    mirror_label: &str,
    progress: &dyn Fn(DownloadProgress),
) -> Result<(), String> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("已取消".to_string());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        // Large optional packs (e.g. VC 745 MiB NR archive) need more than 10 minutes on slow mirrors.
        .timeout(Duration::from_secs(1800))
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("下载失败：{}", e))?;
    if !(200..300).contains(&resp.status()) {
        return Err(format!("下载失败：HTTP 状态码 {}", resp.status()));
    }
    let total_bytes = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut out = File::create(dest)
        .map_err(|e| format!("无法创建临时文件 {}：{}", dest.display(), e))?;
    let mut buf = [0u8; COPY_BUF];
    let mut downloaded: u64 = 0;
    let mut last_reported: u64 = 0;
    emit_progress(
        progress,
        package_id,
        file_name,
        0,
        total_bytes,
        mirror_label,
        "download",
    );
    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(out);
            let _ = fs::remove_file(dest);
            return Err("已取消".to_string());
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(dest);
                return Err(format!("读取下载数据失败：{}", e));
            }
        };
        if n == 0 {
            break;
        }
        if let Err(e) = out.write_all(&buf[..n]) {
            drop(out);
            let _ = fs::remove_file(dest);
            return Err(format!("写入临时文件 {} 失败：{}", dest.display(), e));
        }
        downloaded += n as u64;
        if downloaded - last_reported >= PROGRESS_CHUNK {
            last_reported = downloaded;
            emit_progress(
                progress,
                package_id,
                file_name,
                downloaded,
                total_bytes,
                mirror_label,
                "download",
            );
        }
    }
    if let Err(e) = out.flush() {
        drop(out);
        let _ = fs::remove_file(dest);
        return Err(format!("刷新临时文件 {} 失败：{}", dest.display(), e));
    }
    if cancel_flag.load(Ordering::Relaxed) {
        drop(out);
        let _ = fs::remove_file(dest);
        return Err("已取消".to_string());
    }
    if downloaded != last_reported {
        emit_progress(
            progress,
            package_id,
            file_name,
            downloaded,
            total_bytes,
            mirror_label,
            "download",
        );
    }
    Ok(())
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn next_temp_tag() -> String {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}-{}", std::process::id(), nanos, seq)
}

/// Build a lowercase-filename -> candidate paths index over donor roots, skipping
/// reparse points/symlinks and any file located inside target_root.
fn build_local_donor_index(
    donor_roots: &[PathBuf],
    target_root: &Path,
) -> HashMap<String, Vec<PathBuf>> {
    let target_canon = fs::canonicalize(target_root).unwrap_or_else(|_| target_root.to_path_buf());
    let mut index: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut stack: Vec<PathBuf> = donor_roots.to_vec();
    while let Some(dir) = stack.pop() {
        let md = match fs::symlink_metadata(&dir) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if is_reparse_or_symlink(&md) || !md.is_dir() {
            continue;
        }
        let rd = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let md = match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if is_reparse_or_symlink(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push(p);
                continue;
            }
            if !md.is_file() {
                continue;
            }
            let canon = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if canon.starts_with(&target_canon) || p.starts_with(target_root) {
                continue;
            }
            if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                index
                    .entry(fname.to_ascii_lowercase())
                    .or_default()
                    .push(p);
            }
        }
    }
    for list in index.values_mut() {
        list.sort();
    }
    index
}

fn member_needs_attention(root: &Path, pkg: &Package, member: &Member) -> bool {
    let rel = match member_rel_path(pkg, member) {
        Ok(r) => r,
        Err(_) => return !member.optional,
    };
    let present = safe_regular_file(root, &rel).is_some();
    if present {
        let dest = member_dest_path(root, pkg, member);
        !verify_file(&dest, &member.sha256)
    } else {
        !member.optional
    }
}

fn archive_file_name(url: &str) -> String {
    let no_query = url.split('?').next().unwrap_or(url);
    let tail = no_query
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("archive.zip");
    tail.to_string()
}

/// Download with mirror fallback and optional local donor reuse, reporting progress.
/// Existing security constraints are preserved: mirror routing only for GitHub URLs,
/// archive pin verification before install, SHA-256 verification before atomic rename,
/// cancellation cleanup of `.part` files, and writes limited to `pkg.members` targets.
pub fn download_and_install_with_progress(
    root: &Path,
    pkg: &Package,
    proxy_prefix: &str,
    fallbacks: &[String],
    cache_dir: &Path,
    cancel_flag: &AtomicBool,
    prefer_local_donors: Option<&[PathBuf]>,
    progress: &dyn Fn(DownloadProgress),
) -> Result<Vec<PathBuf>, String> {
    ensure_cancel(cancel_flag)?;
    fs::create_dir_all(cache_dir).map_err(|e| {
        format!(
            "无法创建缓存目录 {}：{}",
            cache_dir.display(),
            e
        )
    })?;

    let mut locally_written: Vec<PathBuf> = Vec::new();
    let donor_index = prefer_local_donors.map(|roots| build_local_donor_index(roots, root));

    if let Some(index) = donor_index.as_ref() {
        for member in &pkg.members {
            ensure_cancel(cancel_flag)?;
            if !member_needs_attention(root, pkg, member) {
                continue;
            }
            if member_rel_path(pkg, member).is_err() {
                continue;
            }
            let dest = member_dest_path(root, pkg, member);
            let key = member.name.to_ascii_lowercase();
            let candidates = match index.get(&key) {
                Some(c) => c.clone(),
                None => continue,
            };
            for donor in candidates {
                ensure_cancel(cancel_flag)?;
                let donor_size = fs::metadata(&donor).map(|m| m.len()).unwrap_or(0);
                // Share check before copying.
                match hash_file(&donor) {
                    Ok(h) if h.eq_ignore_ascii_case(&member.sha256) => {}
                    _ => continue,
                }
                let parent = match dest.parent() {
                    Some(p) => p,
                    None => continue,
                };
                if let Err(e) = fs::create_dir_all(parent) {
                    return Err(format!(
                        "无法创建目标目录 {}：{}",
                        parent.display(),
                        e
                    ));
                }
                let fname = dest
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&member.name);
                let tmp_path = parent.join(format!(
                    "{}.ckpart-{}.part",
                    fname,
                    next_temp_tag()
                ));
                if let Err(_e) = fs::copy(&donor, &tmp_path) {
                    let _ = fs::remove_file(&tmp_path);
                    continue;
                }
                let copied_ok = match hash_file(&tmp_path) {
                    Ok(h) => h.eq_ignore_ascii_case(&member.sha256),
                    Err(_) => false,
                };
                if !copied_ok {
                    let _ = fs::remove_file(&tmp_path);
                    continue;
                }
                emit_progress(
                    progress,
                    &pkg.id,
                    &member.name,
                    donor_size,
                    donor_size,
                    "本地复用",
                    "local-copy",
                );
                let mut rename_res = fs::rename(&tmp_path, &dest);
                if rename_res.is_err() && dest.is_file() {
                    if fs::remove_file(&dest).is_ok() {
                        rename_res = fs::rename(&tmp_path, &dest);
                    }
                }
                if rename_res.is_err() {
                    let _ = fs::remove_file(&tmp_path);
                    continue;
                }
                locally_written.push(dest.clone());
                break;
            }
        }
    }

    match &pkg.source {
        Source::Archive { url, sha256 } => {
            if prefer_local_donors.is_some() {
                let remaining_needed = pkg
                    .members
                    .iter()
                    .any(|m| member_needs_attention(root, pkg, m));
                if !remaining_needed {
                    return Ok(locally_written);
                }
            }
            let candidates = mirror_candidates(url, proxy_prefix, fallbacks);
            let labels: Vec<String> = candidates.iter().map(|(_, l)| l.clone()).collect();
            let tmp_path = cache_dir.join(format!("{}.{}.part", pkg.id, next_temp_tag()));
            let file_name = archive_file_name(url);
            // Pin-verified archives are cached on disk and reused across packages sharing the same archive
            // (e.g. VC dlss-nr and dlss-nr-compat share one 745 MiB zip: second package downloads 0 bytes).
            let archive_cache_file = sha256.as_ref().map(|pin| {
                cache_dir
                    .join("archives")
                    .join(format!("{}.zip", pin.trim().to_ascii_lowercase()))
            });
            if let Some(cfile) = archive_cache_file.as_ref().filter(|f| f.is_file()) {
                let c_ok = fs::metadata(cfile).map(|m| m.len()).unwrap_or(0);
                let hash_ok = hash_file(cfile)
                    .map(|h| sha256.as_ref().map(|p| h.eq_ignore_ascii_case(p)).unwrap_or(false))
                    .unwrap_or(false);
                if hash_ok {
                    emit_progress(progress, &pkg.id, &file_name, c_ok, c_ok, "本地大包缓存", "cache-reuse");
                    if let Ok(paths) = install_from_zip(root, cfile, pkg) {
                        return Ok(paths);
                    }
                }
            }
            let mut last_err = String::from("未知错误");
            for (cand_url, label) in &candidates {
                if let Err(e) = ensure_cancel(cancel_flag) {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(e);
                }
                if let Err(e) = download_to_file_with_progress(
                    cand_url,
                    &tmp_path,
                    cancel_flag,
                    &pkg.id,
                    &file_name,
                    label,
                    progress,
                ) {
                    let _ = fs::remove_file(&tmp_path);
                    if e == "已取消" || cancel_flag.load(Ordering::Relaxed) {
                        return Err("已取消".to_string());
                    }
                    last_err = format!("[{}] {}", label, e);
                    continue;
                }
                let downloaded_size = fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
                emit_progress(
                    progress,
                    &pkg.id,
                    &file_name,
                    downloaded_size,
                    downloaded_size,
                    label,
                    "verify",
                );
                if let Some(pin) = sha256 {
                    let actual = match hash_file(&tmp_path) {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = fs::remove_file(&tmp_path);
                            last_err = format!("[{}] {}", label, e);
                            continue;
                        }
                    };
                    if !actual.eq_ignore_ascii_case(pin) {
                        let _ = fs::remove_file(&tmp_path);
                        last_err = format!(
                            "[{}] 压缩包 SHA-256 校验失败：期望 {}，实际 {}",
                            label, pin, actual
                        );
                        continue;
                    }
                    // Persist verified archive for reuse by sibling packages before extracting.
                    if let Some(cfile) = archive_cache_file.as_ref() {
                        if let Some(pdir) = cfile.parent() {
                            if fs::create_dir_all(pdir).is_ok() {
                                let _ = fs::copy(&tmp_path, cfile);
                            }
                        }
                    }
                }
                match install_from_zip(root, &tmp_path, pkg) {
                    Ok(paths) => {
                        emit_progress(
                            progress,
                            &pkg.id,
                            &file_name,
                            downloaded_size,
                            downloaded_size,
                            label,
                            "extract",
                        );
                        let _ = fs::remove_file(&tmp_path);
                        return Ok(paths);
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&tmp_path);
                        if cancel_flag.load(Ordering::Relaxed) {
                            return Err("已取消".to_string());
                        }
                        last_err = format!("[{}] {}", label, e);
                        continue;
                    }
                }
            }
            Err(format!(
                "所有下载源均失败（已尝试：{}）：{}",
                labels.join("、"),
                last_err
            ))
        }
        Source::Files { .. } => {
            let mut written: Vec<PathBuf> = locally_written;
            for member in &pkg.members {
                ensure_cancel(cancel_flag)?;
                if member_rel_path(pkg, member).is_err() {
                    return Err(format!("非法的成员目标路径：{}", member.name));
                }
                let rel = member_rel_path(pkg, member)?;
                let dest = member_dest_path(root, pkg, member);
                let present = safe_regular_file(root, &rel).is_some();
                if present {
                    if verify_file(&dest, &member.sha256) {
                        continue;
                    }
                    // Present but hash mismatched (required or optional) -> repair.
                } else if member.optional {
                    // Optional missing members are not forced.
                    continue;
                }
                let url = file_download_url(pkg, member)
                    .ok_or_else(|| format!("成员 {} 没有可用的下载地址", member.name))?;
                let candidates = mirror_candidates(&url, proxy_prefix, fallbacks);
                let labels: Vec<String> = candidates.iter().map(|(_, l)| l.clone()).collect();

                let parent = dest
                    .parent()
                    .ok_or_else(|| format!("目标路径没有父目录：{}", dest.display()))?;
                fs::create_dir_all(parent).map_err(|e| {
                    format!("无法创建目标目录 {}：{}", parent.display(), e)
                })?;
                let fname = dest
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| "非法的目标文件名".to_string())?;
                let tmp_path = parent.join(format!(
                    "{}.ckpart-{}.part",
                    fname,
                    next_temp_tag()
                ));
                let mut last_err = String::from("未知错误");
                let mut done = false;
                for (cand_url, label) in &candidates {
                    ensure_cancel(cancel_flag)?;
                    if let Err(e) = download_to_file_with_progress(
                        cand_url,
                        &tmp_path,
                        cancel_flag,
                        &pkg.id,
                        &member.name,
                        label,
                        progress,
                    ) {
                        let _ = fs::remove_file(&tmp_path);
                        if e == "已取消" || cancel_flag.load(Ordering::Relaxed) {
                            return Err("已取消".to_string());
                        }
                        last_err = format!("[{}] {}", label, e);
                        continue;
                    }
                    let file_size = fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
                    emit_progress(
                        progress,
                        &pkg.id,
                        &member.name,
                        file_size,
                        file_size,
                        label,
                        "verify",
                    );
                    let actual = match hash_file(&tmp_path) {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = fs::remove_file(&tmp_path);
                            last_err = format!("[{}] {}", label, e);
                            continue;
                        }
                    };
                    if !actual.eq_ignore_ascii_case(&member.sha256) {
                        let _ = fs::remove_file(&tmp_path);
                        last_err = format!(
                            "[{}] 文件 SHA-256 校验失败：期望 {}，实际 {}",
                            label, member.sha256, actual
                        );
                        continue;
                    }
                    // Atomic replace of this member destination.
                    let mut rename_res = fs::rename(&tmp_path, &dest);
                    if rename_res.is_err() && dest.is_file() {
                        if fs::remove_file(&dest).is_ok() {
                            rename_res = fs::rename(&tmp_path, &dest);
                        }
                    }
                    if let Err(e) = rename_res {
                        let _ = fs::remove_file(&tmp_path);
                        return Err(format!(
                            "替换目标文件 {} 失败：{}",
                            dest.display(),
                            e
                        ));
                    }
                    emit_progress(
                        progress,
                        &pkg.id,
                        &member.name,
                        file_size,
                        file_size,
                        label,
                        "extract",
                    );
                    written.push(dest.clone());
                    done = true;
                    break;
                }
                if !done {
                    return Err(format!(
                        "所有下载源均失败（已尝试：{}）：{}",
                        labels.join("、"),
                        last_err
                    ));
                }
            }
            Ok(written)
        }
    }
}

/// Download with mirror fallback (ureq blocking with timeout e.g. 30s connect/120s total, stream to `.part` file in `cache_dir`),
/// checking HTTP status and archive sha256 pin (when present) before `install_from_zip`.
/// For Source::Files download each missing/mismatched member's URL via mirror_candidates and write atomically after sha256 check.
/// Respects `cancel_flag` (checks periodically while reading chunks, e.g. every 64 KiB).
pub fn download_and_install(
    root: &Path,
    pkg: &Package,
    proxy_prefix: &str,
    fallbacks: &[String],
    cache_dir: &Path,
    cancel_flag: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    download_and_install_with_progress(
        root,
        pkg,
        proxy_prefix,
        fallbacks,
        cache_dir,
        cancel_flag,
        None,
        &|_| {},
    )
}


#[cfg(test)]
mod sevenz_install_tests {
    use super::*;

    fn tdir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ck-7z-inst-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn sha_hex_of(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        to_hex(&h.finalize())
    }

    #[test]
    fn tequila_bundled_manifest_is_v1_0_0_with_15_packages() {
        let pkgs = packages_for("tequila");
        assert_eq!(pkgs.len(), 15, "Tequila v1.0.0 应有 15 个运行库包");
        assert_eq!(manifest_baseline_tag("tequila"), Some("v1.0.0"));
        let opt: Vec<_> = pkgs.iter().filter(|p| is_optional_package(p)).map(|p| p.id.as_str()).collect();
        assert!(opt.contains(&"optiscaler") && opt.contains(&"dlssg-to-xefg"), "新增的 2 个包必须为可选包，不进默认推荐安装");
        assert!(pkgs.iter().any(|p| p.id == "optiscaler"), "应包含 optiscaler");
        assert!(pkgs.iter().any(|p| p.id == "dlssg-to-xefg"), "应包含 dlssg-to-xefg");
        let total_members: usize = pkgs.iter().map(|p| p.members.len()).sum();
        assert_eq!(total_members, 46);
    }

    #[test]
    fn install_from_zip_handles_7z_archive_with_hash_verification() {
        let dir = tdir("ok");
        let src_dir = dir.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let dll_bytes = b"fake-optiscaler-dll-content-for-test";
        fs::write(src_dir.join("OptiScaler.dll"), dll_bytes).unwrap();
        fs::write(src_dir.join("unwanted_extra.txt"), b"must-not-be-extracted").unwrap();
        let arc = dir.join("pkg.7z");
        sevenz_rust::compress_to_path(&src_dir, &arc).unwrap();

        let root = dir.join("out");
        fs::create_dir_all(&root).unwrap();
        let pkg = Package {
            id: "optiscaler-test".into(),
            title: "t".into(),
            detail: "d".into(),
            folder: "optiscaler-runtime".into(),
            group: "optional".into(),
            experimental: false,
            source: Source::Archive { url: "https://example.invalid/a.7z".into(), sha256: Some(hash_file(&arc).unwrap()) },
            members: vec![Member { name: "OptiScaler.dll".into(), in_archive: "OptiScaler.dll".into(), sha256: sha_hex_of(dll_bytes), optional: false }],
        };
        let written = install_from_zip(&root, &arc, &pkg).unwrap();
        assert_eq!(written.len(), 1);
        assert_eq!(fs::read(root.join("optiscaler-runtime").join("OptiScaler.dll")).unwrap(), dll_bytes);
        assert!(!root.join("unwanted_extra.txt").exists(), "不应解出清单外文件");
        assert!(fs::read_dir(root.join("optiscaler-runtime")).unwrap().count() == 1, "不应残留 .ckpart 临时文件");

        // Wrong member hash -> must Err and NOT write target
        let root_bad = dir.join("out_bad");
        fs::create_dir_all(&root_bad).unwrap();
        let mut bad_pkg = pkg.clone();
        bad_pkg.members[0].sha256 = "0".repeat(64);
        assert!(install_from_zip(&root_bad, &arc, &bad_pkg).is_err());
        assert!(!root_bad.join("optiscaler-runtime").join("OptiScaler.dll").exists(), "哈希不符绝不能写入目标目录");
        fs::remove_dir_all(&dir).unwrap();
    }
}


#[cfg(test)]
mod review_7z_edge_tests {
    use super::*;

    #[test]
    fn sevenz_missing_required_or_mixed_case_entry_handled_safely() {
        let dir = std::env::temp_dir().join(format!("ck-7z-edge-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("OnlyOther.dll"), b"other-bytes").unwrap();
        let arc = dir.join("t.7z");
        sevenz_rust::compress_to_path(&src, &arc).unwrap();
        let sha = hash_file(&arc).unwrap();

        // 缺必需成员 -> Err 且不残留 ckpart
        let root1 = dir.join("r1");
        fs::create_dir_all(&root1).unwrap();
        let pkg_missing = Package {
            id: "t".into(), title: "t".into(), detail: "d".into(), folder: "opt".into(), group: "optional".into(), experimental: false,
            source: Source::Archive { url: "https://x/y.7z".into(), sha256: Some(sha.clone()) },
            members: vec![Member { name: "NeedMe.dll".into(), in_archive: "NeedMe.dll".into(), sha256: "00".repeat(32), optional: false }],
        };
        assert!(install_from_zip(&root1, &arc, &pkg_missing).is_err());
        let cnt1 = fs::read_dir(&root1).unwrap().count();
        assert_eq!(cnt1, 0, "缺成员失败不应在目标目录留下文件或 .ckpart");

        // 大小写不同（清单小写、归档大写/不同大小写）在 7z 中应可命中并校验哈希
        let content = b"other-bytes";
        let mut h = Sha256::new(); h.update(content);
        let root2 = dir.join("r2");
        fs::create_dir_all(&root2).unwrap();
        let pkg_case = Package {
            id: "t".into(), title: "t".into(), detail: "d".into(), folder: "opt".into(), group: "optional".into(), experimental: false,
            source: Source::Archive { url: "https://x/y.7z".into(), sha256: Some(sha) },
            members: vec![Member { name: "onlyother.dll".into(), in_archive: "onlyother.dll".into(), sha256: to_hex(&h.finalize()), optional: false }],
        };
        let w = install_from_zip(&root2, &arc, &pkg_case).unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(fs::read(&w[0]).unwrap(), content);
        let _ = fs::remove_dir_all(&dir);
    }
}
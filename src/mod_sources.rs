//! 修改器（Kerosene / Menyoo DX12）上游 Release 查询、镜像加速下载、官方 SHA256SUMS 强制校验、
//! 安全解压与本地包导入/缓存定位。
//! 边界：本模块只操作 CityKit 自己的 mod-cache 目录与用户显式导入的本地包路径（读取），
//! 绝不向启动器/游戏目录写入，也不改动上游官方发行包文件本身。

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeroZipKind {
    Larp,
    VictoryDarner,
}

impl KeroZipKind {
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Larp => "larp",
            Self::VictoryDarner => "victory-darner",
        }
    }

    pub fn asset_name(self, tag: &str) -> String {
        let ver = tag.trim().trim_start_matches(['v', 'V']);
        format!("Kerosene-{ver}-{}.zip", self.as_key())
    }

    pub fn sums_name(self, tag: &str) -> String {
        let ver = tag.trim().trim_start_matches(['v', 'V']);
        format!("Kerosene-{ver}-SHA256SUMS.txt")
    }

    pub fn from_zip_kind_str(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("vd") || s.to_lowercase().contains("victory") {
            Self::VictoryDarner
        } else {
            Self::Larp
        }
    }
}

pub fn kerosene_repo() -> &'static str {
    "ACDevkit/Kerosene"
}

pub fn menyoo_repo() -> &'static str {
    ck_menyoo::MENYOO_UPSTREAM_REPO
}

pub fn menyoo_full_asset_name(tag: &str) -> String {
    let t = tag.trim();
    let norm_tag = if t.starts_with('v') || t.starts_with('V') { t.to_string() } else { format!("v{t}") };
    format!("Menyoo-DX12-{norm_tag}-Windows-x64.zip")
}

pub fn official_release_asset_url(repo: &str, tag: &str, asset_name: &str) -> String {
    format!("https://github.com/{repo}/releases/download/{tag}/{asset_name}")
}

pub fn release_page_url(repo: &str, tag: &str) -> String {
    format!("https://github.com/{repo}/releases/tag/{tag}")
}

// ---------------------------------------------------------------------------
// Semver-ish version compare (handles v-prefix, numeric core, alpha/beta prerelease)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct VerParts {
    core: [u64; 3],
    pre: Option<Vec<String>>,
}

fn parse_ver(s: &str) -> VerParts {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let mut split = s.splitn(2, '-');
    let core_s = split.next().unwrap_or("");
    let pre_s = split.next();
    let mut nums = [0u64; 3];
    for (i, p) in core_s.split('.').take(3).enumerate() {
        let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
        nums[i] = digits.parse::<u64>().unwrap_or(0);
    }
    let pre = pre_s.map(|p| p.split('.').map(|x| x.to_string()).collect::<Vec<_>>());
    VerParts { core: nums, pre }
}

fn compare_pre_token(a: &str, b: &str) -> Ordering {
    let na = a.parse::<u64>();
    let nb = b.parse::<u64>();
    match (na, nb) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        (Ok(_), Err(_)) => Ordering::Less, // numeric identifiers have lower precedence than alphanumeric
        (Err(_), Ok(_)) => Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let va = parse_ver(a);
    let vb = parse_ver(b);
    let c = va.core.cmp(&vb.core);
    if c != Ordering::Equal {
        return c;
    }
    match (&va.pre, &vb.pre) {
        (None, None) => Ordering::Equal,
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (Some(x), Some(y)) => {
            for (ta, tb) in x.iter().zip(y.iter()) {
                let o = compare_pre_token(ta, tb);
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
    }
}

pub fn is_version_older(local: &str, remote_tag: &str) -> bool {
    let l = local.trim().trim_start_matches(['v', 'V']);
    if l.is_empty() || l == "-" || l == "?" || l.contains("未知") {
        return false;
    }
    compare_semver(l, remote_tag.trim()) == Ordering::Less
}

// ---------------------------------------------------------------------------
// Upstream GitHub Releases query (include prereleases for Kerosene; direct -> mirror -> atom)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct UpstreamRelease {
    pub tag: String,
    pub html_url: String,
    pub published_at: String,
    pub source: String,
}

fn http_agent(timeout_secs: u64, overall_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(timeout_secs))
        .timeout(Duration::from_secs(overall_secs))
        .build()
}

fn http_get_text(url: &str, timeout_secs: u64) -> Result<String, String> {
    let resp = http_agent(8, timeout_secs)
        .get(url)
        .set("User-Agent", concat!("CityKit/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/json, application/atom+xml, text/plain;q=0.9, */*;q=0.5")
        .call()
        .map_err(|e| format!("{e}"))?;
    if !(200..300).contains(&resp.status()) {
        return Err(format!("HTTP {}", resp.status()));
    }
    let mut reader = resp.into_reader().take(8 * 1024 * 1024);
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    String::from_utf8(buf).map_err(|e| e.to_string())
}

pub fn query_latest_mod_release(repo: &str, primary_mirror: &str, fallbacks: &[String], include_prerelease: bool) -> Result<UpstreamRelease, String> {
    let api_url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let mut urls: Vec<(String, String)> = vec![(api_url.clone(), "GitHub API 直连".into())];
    for (mu, label) in ck_runtimes::mirror_candidates(&api_url, primary_mirror, fallbacks) {
        if mu != api_url {
            urls.push((mu, format!("GitHub 镜像 API（{label}）")));
        }
    }

    let mut errs: Vec<String> = Vec::new();
    for (u, label) in &urls {
        match http_get_text(u, 10).and_then(|body| pick_release_from_json(&body, include_prerelease, repo)) {
            Ok(mut rel) => {
                rel.source = label.clone();
                return Ok(rel);
            }
            Err(e) => errs.push(format!("{label}: {e}")),
        }
    }

    let atom_url = format!("https://github.com/{repo}/releases.atom");
    let mut atom_urls = vec![(atom_url.clone(), "releases.atom 直连".to_string())];
    for (au, label) in ck_runtimes::mirror_candidates(&atom_url, primary_mirror, fallbacks) {
        if au != atom_url {
            atom_urls.push((au, format!("releases.atom（{label}）")));
        }
    }
    for (au, label) in &atom_urls {
        match http_get_text(au, 10).and_then(|body| crate::updater::parse_atom_latest_tag(&body)) {
            Ok((tag, html_url)) => {
                let html_url = if html_url.trim().is_empty() { release_page_url(repo, &tag) } else { html_url };
                return Ok(UpstreamRelease {
                    tag: tag.clone(),
                    html_url,
                    published_at: String::new(),
                    source: label.clone(),
                });
            }
            Err(e) => errs.push(format!("{label}: {e}")),
        }
    }
    Err(format!("查询 {} 最新版本失败：{}", repo, errs.into_iter().take(3).collect::<Vec<_>>().join("；")))
}

fn pick_release_from_json(body: &str, include_prerelease: bool, repo: &str) -> Result<UpstreamRelease, String> {
    if body.trim_start().starts_with('<') {
        return Err("返回 HTML 而非 JSON".into());
    }
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let arr = v.as_array().ok_or_else(|| {
        v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()).unwrap_or_else(|| "返回不是 Release 列表".into())
    })?;
    let mut best: Option<UpstreamRelease> = None;
    for r in arr {
        if r.get("draft").and_then(|x| x.as_bool()).unwrap_or(false) {
            continue;
        }
        let pre = r.get("prerelease").and_then(|x| x.as_bool()).unwrap_or(false);
        if !include_prerelease && pre {
            continue;
        }
        let tag = r.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if tag.is_empty() {
            continue;
        }
        let html_url = r.get("html_url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let published_at = r.get("published_at").and_then(|x| x.as_str()).unwrap_or("").chars().take(10).collect::<String>();
        let cand = UpstreamRelease {
            html_url: if html_url.is_empty() { release_page_url(repo, &tag) } else { html_url },
            tag,
            published_at,
            source: String::new(),
        };
        match &best {
            None => best = Some(cand),
            Some(cur) if compare_semver(&cand.tag, &cur.tag) == Ordering::Greater => best = Some(cand),
            _ => {}
        }
    }
    best.ok_or_else(|| "Release 列表中没有符合条件的版本".into())
}

pub fn fetch_text_via_mirrors(official_url: &str, primary_mirror: &str, fallbacks: &[String], cancel: &AtomicBool) -> Result<(String, String), String> {
    // Integrity manifests (SHA256SUMS.txt) prefer direct official GitHub first so a single mirror cannot forge both zip and sums.
    // Mirrors are fallback only when direct GitHub is unreachable; their label is returned and logged to the user.
    let mut cands = ck_runtimes::mirror_candidates(official_url, primary_mirror, fallbacks);
    cands.sort_by_key(|(_, label)| if label == "直连" { 0 } else { 1 });
    let mut errs = Vec::new();
    for (u, label) in cands {
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("已取消".into());
        }
        let res = http_agent(10, 25)
            .get(&u)
            .set("User-Agent", concat!("CityKit/", env!("CARGO_PKG_VERSION")))
            .call();
        match res {
            Ok(resp) if (200..300).contains(&resp.status()) => {
                let mut reader = resp.into_reader().take(2 * 1024 * 1024);
                let mut buf = Vec::new();
                if reader.read_to_end(&mut buf).is_ok() {
                    if let Ok(text) = String::from_utf8(buf) {
                        if text.trim_start().starts_with("<!DOCTYPE html") || text.trim_start().starts_with("<html") {
                            errs.push(format!("{label}: 返回 HTML 网页"));
                            continue;
                        }
                        return Ok((text, label));
                    }
                }
                errs.push(format!("{label}: 内容读取或编码失败"));
            }
            Ok(resp) => errs.push(format!("{label}: HTTP {}", resp.status())),
            Err(e) => errs.push(format!("{label}: {e}")),
        }
    }
    Err(format!("下载校验清单失败（{}）：{}", official_url, errs.into_iter().take(3).collect::<Vec<_>>().join("；")))
}

// ---------------------------------------------------------------------------
// SHA256SUMS parser + verified mirror download
// ---------------------------------------------------------------------------

pub fn parse_sha256_sums(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hex = match parts.next() {
            Some(h) if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) => h.to_ascii_lowercase(),
            _ => continue,
        };
        let rest = parts.collect::<Vec<_>>().join(" ");
        let name = rest.trim_start_matches('*').trim().trim_start_matches("./").to_string();
        if name.is_empty() {
            continue;
        }
        out.push((name.to_ascii_lowercase(), hex));
    }
    out
}

pub fn find_sum_for_asset(sums: &[(String, String)], asset_name: &str) -> Option<String> {
    let want = asset_name.to_ascii_lowercase();
    for (n, h) in sums {
        if n == &want {
            return Some(h.clone());
        }
    }
    for (n, h) in sums {
        let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
        if base == want {
            return Some(h.clone());
        }
    }
    None
}

pub fn download_file_verified(
    official_url: &str,
    asset_name: &str,
    primary_mirror: &str,
    fallbacks: &[String],
    dest_zip: &Path,
    expected_sha256: &str,
    cancel: &AtomicBool,
    log: &dyn Fn(&str),
    progress: &dyn Fn(u64, Option<u64>, &str),
) -> Result<PathBuf, String> {
    let expected_clean = expected_sha256.trim();
    if expected_clean.len() != 64 || !expected_clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("官方校验哈希格式无效（长度 {}，应为 64 位十六进制），已中止下载。", expected_clean.len()));
    }
    let cands = ck_runtimes::mirror_candidates(official_url, primary_mirror, fallbacks);
    if let Some(parent) = dest_zip.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建下载缓存目录失败：{e}"))?;
        if let Ok(rd) = fs::read_dir(parent) {
            for e in rd.filter_map(|x| x.ok()) {
                let p = e.path();
                if p.file_name().map(|n| n.to_string_lossy().contains(".part-")).unwrap_or(false) {
                    if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                        if m.elapsed().map(|d| d.as_secs() > 3600).unwrap_or(false) {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let part_path = dest_zip.with_file_name(format!("{}.zip.part-{}-{}", dest_zip.file_name().unwrap_or_default().to_string_lossy(), std::process::id(), nanos));
    let mut errs: Vec<String> = Vec::new();

    for (u, label) in &cands {
        if cancel.load(AtomicOrdering::Relaxed) {
            let _ = fs::remove_file(&part_path);
            return Err("已取消".into());
        }
        log(&format!("正在通过 {label} 下载 {asset_name} ..."));
        let _ = fs::remove_file(&part_path);
        let attempt = (|| -> Result<(), String> {
            let resp = http_agent(15, 1800)
                .get(u)
                .set("User-Agent", concat!("CityKit/", env!("CARGO_PKG_VERSION")))
                .call()
                .map_err(|e| format!("{label} 连接失败：{e}"))?;
            if !(200..300).contains(&resp.status()) {
                return Err(format!("{label} 返回 HTTP {}", resp.status()));
            }
            let total = resp.header("Content-Length").and_then(|s| s.parse::<u64>().ok());
            let mut reader = BufReader::new(resp.into_reader());
            let mut file = File::create(&part_path).map_err(|e| format!("创建临时下载文件失败：{e}"))?;
            let mut downloaded: u64 = 0;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                if cancel.load(AtomicOrdering::Relaxed) {
                    return Err("已取消".into());
                }
                let n = reader.read(&mut buf).map_err(|e| format!("{label} 读取中断：{e}"))?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n]).map_err(|e| format!("写入临时文件失败：{e}"))?;
                downloaded += n as u64;
                progress(downloaded, total, label);
            }
            file.flush().map_err(|e| format!("刷新文件失败：{e}"))?;
            drop(file);
            if let Some(t) = total {
                if downloaded != t {
                    return Err(format!("{label} 下载字节数不完整（{downloaded}/{t}）"));
                }
            }
            if downloaded == 0 {
                return Err(format!("{label} 下载到 0 字节文件"));
            }
            let actual = ck_runtimes::hash_file(&part_path)?;
            if !actual.eq_ignore_ascii_case(expected_clean) {
                log(&format!("[安全拦截] {label} 下载文件 SHA-256 与官方清单不符，已丢弃该文件。"));
                return Err(format!("{label} SHA-256 校验不匹配（实际 {actual}，期望 {expected_clean}）"));
            }
            if dest_zip.exists() {
                fs::remove_file(dest_zip).map_err(|e| format!("替换缓存压缩包失败：{e}"))?;
            }
            fs::rename(&part_path, dest_zip).map_err(|e| format!("保存缓存压缩包失败：{e}"))?;
            Ok(())
        })();

        match attempt {
            Ok(()) => {
                log(&format!("{asset_name} 下载完成，SHA-256 与官方 SHA256SUMS 完全一致（来源：{label}）。"));
                return Ok(dest_zip.to_path_buf());
            }
            Err(e) => {
                let _ = fs::remove_file(&part_path);
                errs.push(e.clone());
                if e == "已取消" {
                    return Err(e);
                }
                log(&format!("{label} 未成功：{e}，尝试下一个来源..."));
            }
        }
    }
    Err(format!("下载 {asset_name} 失败：{}", errs.into_iter().take(4).collect::<Vec<_>>().join("；")))
}

// ---------------------------------------------------------------------------
// Safe zip extraction (zip-slip guard + symlink skip + size cap + atomic staging dir)
// ---------------------------------------------------------------------------

pub fn safe_extract_zip(zip_path: &Path, dest_dir: &Path, max_total_bytes: u64) -> Result<usize, String> {
    let file = File::open(zip_path).map_err(|e| format!("无法打开压缩包 {}：{e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("压缩包损坏或格式无效：{e}"))?;
    if archive.len() == 0 {
        return Err("压缩包为空".into());
    }
    if archive.len() > 100_000 {
        return Err(format!("压缩包条目异常（{} 项），拒绝解压", archive.len()));
    }
    let mut declared_total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| format!("读取压缩包目录项失败：{e}"))?;
        if entry.enclosed_name().is_none() {
            return Err(format!("压缩包包含非法路径（疑似 Zip-Slip）：{}", entry.name()));
        }
        declared_total = declared_total.saturating_add(entry.size());
        if declared_total > max_total_bytes {
            return Err(format!("压缩包解压后总大小超出安全上限（{} MB）", max_total_bytes / (1024 * 1024)));
        }
    }

    let parent = dest_dir.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("创建解压父目录失败：{e}"))?;
    let stamp = format!("{}.{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
    let base_name = dest_dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "pkg".into());
    let stage_dir = parent.join(format!(".{base_name}.extracting-{stamp}"));
    if stage_dir.exists() {
        let _ = fs::remove_dir_all(&stage_dir);
    }
    fs::create_dir_all(&stage_dir).map_err(|e| format!("创建临时解压目录失败：{e}"))?;

    let result = (|| -> Result<usize, String> {
        let mut actual_total: u64 = 0;
        let mut file_count = 0usize;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| format!("解压读取失败：{e}"))?;
            if entry.is_symlink() {
                continue;
            }
            let enclosed = entry.enclosed_name().ok_or_else(|| format!("非法条目路径：{}", entry.name()))?;
            let target = stage_dir.join(&enclosed);
            if entry.is_dir() {
                fs::create_dir_all(&target).map_err(|e| format!("创建目录 {} 失败：{e}", target.display()))?;
                continue;
            }
            if let Some(pd) = target.parent() {
                fs::create_dir_all(pd).map_err(|e| format!("创建父目录失败：{e}"))?;
            }
            let mut out = File::create(&target).map_err(|e| format!("写入文件 {} 失败：{e}", target.display()))?;
            let copied = io::copy(&mut entry.take(max_total_bytes.saturating_sub(actual_total) + 1), &mut out)
                .map_err(|e| format!("解压文件 {} 失败：{e}", target.display()))?;
            out.flush().map_err(|e| format!("写入刷新失败：{e}"))?;
            actual_total = actual_total.saturating_add(copied);
            if actual_total > max_total_bytes {
                return Err("解压实际写入大小超出安全上限（疑似压缩炸弹）".into());
            }
            file_count += 1;
        }
        fs::write(stage_dir.join(".ck-extract-complete"), b"ok").map_err(|e| format!("写入解压完成标记失败：{e}"))?;
        Ok(file_count)
    })();

    match result {
        Ok(count) => {
            if dest_dir.exists() {
                fs::remove_dir_all(dest_dir).map_err(|e| { let _ = fs::remove_dir_all(&stage_dir); format!("清理旧解压目录失败：{e}") })?;
            }
            fs::rename(&stage_dir, dest_dir).map_err(|e| { let _ = fs::remove_dir_all(&stage_dir); format!("替换解压目录失败：{e}") })?;
            Ok(count)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&stage_dir);
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// Package root / version recognition (pure FS, no writes to packages)
// ---------------------------------------------------------------------------

pub fn is_menyoo_pkg_root(d: &Path) -> bool {
    d.join("scripts").join("install.ps1").is_file() && d.join("dxgi.dll").is_file()
}

pub fn resolve_menyoo_pkg_root(d: &Path) -> Option<PathBuf> {
    if is_menyoo_pkg_root(d) {
        return Some(d.to_path_buf());
    }
    let mut children: Vec<PathBuf> = fs::read_dir(d)
        .ok()?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir())
        .collect();
    children.sort();
    for c in &children {
        if is_menyoo_pkg_root(c) {
            return Some(c.clone());
        }
    }
    for c in &children {
        if let Ok(sub) = fs::read_dir(c) {
            let mut subdirs: Vec<PathBuf> = sub.filter_map(|e| e.ok().map(|x| x.path())).filter(|p| p.is_dir()).collect();
            subdirs.sort();
            for s in subdirs {
                if is_menyoo_pkg_root(&s) {
                    return Some(s);
                }
            }
        }
    }
    None
}

pub fn menoo_script_version(pkg_root: &Path) -> Option<String> {
    let content = fs::read_to_string(pkg_root.join("scripts").join("install.ps1")).ok()?;
    for line in content.lines().take(200) {
        let t = line.trim();
        if t.starts_with("$SCRIPT_VERSION") {
            let eq = t.find('=')?;
            let rhs = t[eq + 1..].trim();
            let quote_end = rhs.find(|c: char| c == '\'' || c == '"')?;
            let quote = &rhs[quote_end..quote_end + 1];
            let after = &rhs[quote_end + 1..];
            let end = after.find(quote).unwrap_or(after.len());
            let val = after[..end].trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

pub fn is_kerosene_pkg_root(d: &Path) -> bool {
    d.join("install.bat").is_file()
        && d.join("mods").join("Kerosene.asi").is_file()
        && d.join("mods").join("ViceHook.dll").is_file()
        && d.join("mods").join("Kerosene").is_dir()
}

pub fn resolve_kerosene_pkg_root(d: &Path) -> Option<PathBuf> {
    if is_kerosene_pkg_root(d) {
        return Some(d.to_path_buf());
    }
    let mut children: Vec<PathBuf> = fs::read_dir(d)
        .ok()?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir())
        .collect();
    children.sort();
    for c in children {
        if is_kerosene_pkg_root(&c) {
            return Some(c);
        }
    }
    None
}

fn is_ver_char(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'.' | b'+' | b'-')
}

fn is_digit_dot(b: u8) -> bool {
    b.is_ascii_digit() || b == b'.'
}

/// 按官方 update.bat KV 逻辑读取 Kerosene 版本：
/// 1) Kerosene.asi ASCII `KEROSENE-VERSION:<ver>:`；2) `\x00v<semver>\x00`；3) 同级 `Kerosene/version.txt`。
pub fn kerosene_asi_version(asi_path: &Path) -> Option<String> {
    if let Ok(bytes) = fs::read(asi_path) {
        let marker = b"KEROSENE-VERSION:";
        for i in 0..bytes.len().saturating_sub(marker.len()) {
            if &bytes[i..i + marker.len()] == marker {
                let start = i + marker.len();
                let mut end = start;
                while end < bytes.len() && end - start < 64 && is_ver_char(bytes[end]) {
                    end += 1;
                }
                if end > start && end < bytes.len() && bytes[end] == b':' {
                    return Some(String::from_utf8_lossy(&bytes[start..end]).trim().to_string());
                }
            }
        }
        for i in 0..bytes.len().saturating_sub(8) {
            if bytes[i] == 0 && bytes[i + 1] == b'v' && bytes[i + 2].is_ascii_digit() {
                let start = i + 2;
                let mut end = start;
                while end < bytes.len() && end - start < 48 && (is_digit_dot(bytes[end]) || bytes[end] == b'-' || bytes[end].is_ascii_lowercase()) {
                    end += 1;
                }
                if end < bytes.len() && bytes[end] == 0 {
                    let cand = String::from_utf8_lossy(&bytes[start..end]).to_string();
                    if cand.split('.').count() == 3 {
                        return Some(cand);
                    }
                }
            }
        }
    }
    let vt = asi_path.parent()?.join("Kerosene").join("version.txt");
    if let Ok(txt) = fs::read_to_string(vt) {
        if let Some(first) = txt.lines().next() {
            let t = first.trim();
            if !t.is_empty() && !t.starts_with('{') {
                return Some(t.to_string());
            }
        }
    }
    None
}

fn kerosene_pkg_version(pkg_root: &Path) -> Option<String> {
    kerosene_asi_version(&pkg_root.join("mods").join("Kerosene.asi"))
}

#[derive(Debug, Clone)]
pub struct PreparedPkg {
    pub root: PathBuf,
    pub version_display: String,
    pub asset_name: String,
    pub sha256_verified: bool,
    pub source_label: String,
}

fn read_cache_marker(cache_dir: &Path, expected_sha: &str) -> bool {
    let marker = cache_dir.join(".ck-ready.json");
    let Ok(txt) = fs::read_to_string(marker) else { return false; };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else { return false; };
    let sha_ok = v.get("sha256").and_then(|s| s.as_str()).map(|s| s.eq_ignore_ascii_case(expected_sha)).unwrap_or(false);
    if !sha_ok {
        return false;
    }
    // Verify recorded critical script/DLL hashes strictly: missing/empty files index is treated as cache miss
    let Some(files) = v.get("files").and_then(|f| f.as_object()) else { return false; };
    if files.is_empty() || (!files.keys().any(|k| k == "scripts/install.ps1" || k.ends_with("/scripts/install.ps1")) && !files.keys().any(|k| k == "install.bat" || k.ends_with("/install.bat"))) {
        return false;
    }
    for (rel, val) in files {
        if rel.contains("..") || rel.contains(':') {
            return false;
        }
        let Some(want) = val.as_str() else { return false; };
        if want.len() != 64 || !want.chars().all(|c| c.is_ascii_hexdigit()) {
            return false;
        }
        let clean_rel = rel.replace('/', "\\");
        let p = cache_dir.join(&clean_rel);
        if !p.is_file() {
            return false;
        }
        if !ck_runtimes::hash_file(&p).map(|h| h.eq_ignore_ascii_case(want)).unwrap_or(false) {
            return false;
        }
    }
    true
}

fn write_cache_marker(cache_dir: &Path, asset_name: &str, sha256: &str, pkg_root_for_critical: Option<&Path>, menyoo: bool) -> Result<(), String> {
    let mut files_map = serde_json::Map::new();
    if let Some(root) = pkg_root_for_critical {
        let rels: &[&str] = if menyoo { &["scripts/install.ps1", "dxgi.dll"] } else { &["install.bat", "mods/Kerosene.asi", "mods/ViceHook.dll"] };
        for rel in rels {
            let abs = root.join(rel);
            if !abs.is_file() {
                return Err(format!("关键校验文件缺失，拒绝写入缓存标记：{rel}"));
            }
            let h = ck_runtimes::hash_file(&abs)?;
            let key = abs.strip_prefix(cache_dir).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| rel.to_string());
            files_map.insert(key, serde_json::Value::String(h));
        }
        if !menyoo {
            let extra = root.join("bin").join("xinput1_4.dll");
            if extra.is_file() {
                let h = ck_runtimes::hash_file(&extra)?;
                let key = extra.strip_prefix(cache_dir).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| "bin/xinput1_4.dll".into());
                files_map.insert(key, serde_json::Value::String(h));
            }
        }
    }
    let v = serde_json::json!({ "asset": asset_name, "sha256": sha256, "files": files_map });
    fs::write(cache_dir.join(".ck-ready.json"), serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("写入缓存校验标记失败：{e}"))
}

// ---------------------------------------------------------------------------
// Ensure Menyoo package (local dir / local zip / online download + SHA256SUMS)
// ---------------------------------------------------------------------------

pub fn ensure_menyoo_package(
    cache_base: &Path,
    tag: &str,
    local_src: Option<&str>,
    primary_mirror: &str,
    fallbacks: &[String],
    cancel: &AtomicBool,
    log: &dyn Fn(&str),
    progress: &dyn Fn(u64, Option<u64>, &str),
) -> Result<PreparedPkg, String> {
    let repo = menyoo_repo();
    if let Some(raw) = local_src.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_dir() {
            let root = resolve_menyoo_pkg_root(&p).ok_or_else(|| format!("本地目录不是 Menyoo 完整安装包（需含 scripts/install.ps1 与 dxgi.dll）：{}", p.display()))?;
            let ver = menoo_script_version(&root).unwrap_or_else(|| "未知".into());
            log(&format!("使用本地导入的 Menyoo 安装包目录：{}（脚本版本 {ver}，未做整包哈希比对）", root.display()));
            return Ok(PreparedPkg {
                root,
                version_display: ver.clone(),
                asset_name: menyoo_full_asset_name(&ver),
                sha256_verified: false,
                source_label: "本地导入包目录".into(),
            });
        }
        if p.is_file() {
            if p.extension().and_then(|s| s.to_str()).map(|s| !s.eq_ignore_ascii_case("zip")).unwrap_or(true) {
                return Err("本地导入 Menyoo 包请提供完整 zip 文件或解压后的包目录".into());
            }
            let zip_sha = ck_runtimes::hash_file(&p)?;
            let cache_dir = cache_base.join("menyoo-local").join(&zip_sha[..16]);
            let root_opt = if read_cache_marker(&cache_dir, &zip_sha) && cache_dir.join(".ck-extract-complete").is_file() {
                resolve_menyoo_pkg_root(&cache_dir)
            } else {
                None
            };
            let root = if let Some(r) = root_opt {
                log("本地导入 zip 已解压且缓存哈希一致，直接复用本地缓存。");
                r
            } else {
                log("正在解压本地导入的 Menyoo zip 到缓存目录...");
                safe_extract_zip(&p, &cache_dir, 2_500_000_000)?;
                resolve_menyoo_pkg_root(&cache_dir).ok_or_else(|| "导入的 zip 内未找到完整 Menyoo 安装包（scripts/install.ps1 与 dxgi.dll）".to_string())?
            };
            let script_ver = menoo_script_version(&root).unwrap_or_else(|| tag.to_string());
            let norm_script_tag = if script_ver.starts_with('v') || script_ver.starts_with('V') { script_ver.clone() } else { format!("v{script_ver}") };
            let asset = menyoo_full_asset_name(&norm_script_tag);
            let mut verified = false;
            let sums_url = official_release_asset_url(repo, &norm_script_tag, "SHA256SUMS.txt");
            match fetch_text_via_mirrors(&sums_url, primary_mirror, fallbacks, cancel) {
                Ok((txt, sums_src)) => {
                    log(&format!("本地导入 zip 官方清单来源：{sums_src}"));
                    let sums = parse_sha256_sums(&txt);
                    let exp = find_sum_for_asset(&sums, &asset).ok_or_else(|| format!("官方 {norm_script_tag} 的 SHA256SUMS.txt 中未找到 {asset}，请确认包名是否正确"))?;
                    if !exp.eq_ignore_ascii_case(&zip_sha) {
                        return Err(format!("本地导入 zip 的 SHA-256 与官方 {norm_script_tag} 清单不一致，出于安全已中止（如为自行修改包请确认来源）。"));
                    }
                    verified = true;
                    write_cache_marker(&cache_dir, &asset, &zip_sha, Some(&root), true)?;
                    log("本地导入 zip 已与官方 SHA256SUMS.txt 比对一致。");
                }
                Err(e) => {
                    if let Some(known_tag) = tag_opt_non_unknown(tag) {
                        let exp_asset = menyoo_full_asset_name(known_tag);
                        if exp_asset != asset {
                            return Err(format!("在线校验清单获取失败（{e}），且包内版本 {script_ver} 与目标 {known_tag} 不一致，已中止。"));
                        }
                    }
                    log(&format!("[提示] 本地导入包暂未获取到官方在线清单（{e}），将按用户本地导入包使用。"));
                }
            }
            let _ = write_cache_marker(&cache_dir, &asset, &zip_sha, Some(&root), true);
            return Ok(PreparedPkg {
                root,
                version_display: script_ver,
                asset_name: asset,
                sha256_verified: verified,
                source_label: if verified { "本地 zip（已过官方哈希校验）".into() } else { "本地导入 zip".into() },
            });
        }
        return Err(format!("导入路径不存在：{}", p.display()));
    }

    let tag = if tag.starts_with('v') || tag.starts_with('V') { tag.trim().to_string() } else { format!("v{}", tag.trim()) };
    if tag.contains("..") || !tag.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(format!("上游 tag 含有非法路径字符，已拒绝作为缓存目录名：{tag}"));
    }
    let asset = menyoo_full_asset_name(&tag);
    let sums_name = "SHA256SUMS.txt";
    let zip_path = cache_base.join("archives").join("menyoo").join(&asset);
    let cache_dir = cache_base.join("menyoo").join(&tag);

    let sums_url = official_release_asset_url(repo, &tag, sums_name);
    log(&format!("获取 Menyoo {tag} 官方 SHA256SUMS.txt 校验清单..."));
    let (sums_txt, sums_src_label) = fetch_text_via_mirrors(&sums_url, primary_mirror, fallbacks, cancel)?;
    log(&format!("官方 SHA256SUMS 获取来源：{sums_src_label}{}", if sums_src_label != "直连" { "（镜像回退清单）" } else { "" }));
    let sums = parse_sha256_sums(&sums_txt);
    let expected_sha = find_sum_for_asset(&sums, &asset).ok_or_else(|| format!("官方 {tag} SHA256SUMS.txt 中缺少 {asset} 条目，已中止安装"))?;

    if cache_dir.join(".ck-extract-complete").is_file()
        && zip_path.is_file()
        && read_cache_marker(&cache_dir, &expected_sha)
        && ck_runtimes::verify_file(&zip_path, &expected_sha)
    {
        if let Some(root) = resolve_menyoo_pkg_root(&cache_dir) {
            if menoo_script_version(&root).as_deref() == Some(tag.as_str()) {
                log(&format!("复用已校验通过的本地缓存包 {asset}（SHA-256 匹配）。"));
                return Ok(PreparedPkg {
                    root,
                    version_display: tag.clone(),
                    asset_name: asset,
                    sha256_verified: true,
                    source_label: "本地已校验缓存".into(),
                });
            }
        }
    }

    // Reuse archive zip if its SHA-256 already matches official sums (avoids re-downloading 88MB).
    if zip_path.is_file() && ck_runtimes::verify_file(&zip_path, &expected_sha) {
        log(&format!("本地已有 {asset} 且 SHA-256 匹配，跳过下载直接校验解压。"));
    } else {
        download_file_verified(
            &official_release_asset_url(repo, &tag, &asset),
            &asset,
            primary_mirror,
            fallbacks,
            &zip_path,
            &expected_sha,
            cancel,
            log,
            progress,
        )?;
    }

    log("正在安全解压 Menyoo 完整安装包...");
    safe_extract_zip(&zip_path, &cache_dir, 2_500_000_000)?;
    let root = resolve_menyoo_pkg_root(&cache_dir).ok_or_else(|| "解压后的包内未找到 scripts/install.ps1 与 dxgi.dll".to_string())?;
    let script_ver = menoo_script_version(&root).ok_or_else(|| "解压后的官方脚本缺少 $SCRIPT_VERSION，已中止".to_string())?;
    if !script_ver.eq_ignore_ascii_case(&tag) {
        let _ = fs::remove_dir_all(&cache_dir);
        return Err(format!("压缩包内脚本版本 {script_ver} 与 Release tag {tag} 不一致，已按官方校验规则中止。"));
    }
    write_cache_marker(&cache_dir, &asset, &expected_sha, Some(&root), true)?;
    log(&format!("Menyoo 包已就绪并通过官方 SHA-256 校验：{}", root.display()));
    Ok(PreparedPkg {
        root,
        version_display: tag,
        asset_name: asset,
        sha256_verified: true,
        source_label: "官方在线包（SHA-256 已核验）".into(),
    })
}

fn tag_opt_non_unknown(tag: &str) -> Option<&str> {
    let t = tag.trim();
    if t.is_empty() || t == "未知" { None } else { Some(t) }
}

// ---------------------------------------------------------------------------
// Ensure Kerosene package (larp vs victory-darner, local or online)
// ---------------------------------------------------------------------------

pub fn ensure_kerosene_package(
    cache_base: &Path,
    tag: &str,
    kind: KeroZipKind,
    local_src: Option<&str>,
    primary_mirror: &str,
    fallbacks: &[String],
    cancel: &AtomicBool,
    log: &dyn Fn(&str),
    progress: &dyn Fn(u64, Option<u64>, &str),
) -> Result<PreparedPkg, String> {
    let repo = kerosene_repo();
    if let Some(raw) = local_src.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_dir() {
            let root = resolve_kerosene_pkg_root(&p).ok_or_else(|| format!("本地目录不是有效的 Kerosene 官方包目录（需含 install.bat、mods/Kerosene.asi、mods/ViceHook.dll）：{}", p.display()))?;
            let ver = kerosene_pkg_version(&root).unwrap_or_else(|| "未知".into());
            log(&format!("使用本地导入的 Kerosene 包目录：{}（包内版本 {ver}，未做整包哈希比对）", root.display()));
            let use_kind = if root.join("bin").join("xinput1_4.dll").is_file() { KeroZipKind::Larp } else { KeroZipKind::VictoryDarner };
            return Ok(PreparedPkg {
                root,
                version_display: ver.clone(),
                asset_name: use_kind.asset_name(&ver),
                sha256_verified: false,
                source_label: "本地导入包目录".into(),
            });
        }
        if p.is_file() {
            if p.extension().and_then(|s| s.to_str()).map(|s| !s.eq_ignore_ascii_case("zip")).unwrap_or(true) {
                return Err("本地导入 Kerosene 包请提供官方 zip 文件或解压后的包目录".into());
            }
            let zip_sha = ck_runtimes::hash_file(&p)?;
            let cache_dir = cache_base.join("kerosene-local").join(&zip_sha[..16]);
            let root_opt = if read_cache_marker(&cache_dir, &zip_sha) && cache_dir.join(".ck-extract-complete").is_file() { resolve_kerosene_pkg_root(&cache_dir) } else { None };
            let root = if let Some(r) = root_opt {
                log("本地导入 Kerosene zip 已解压且缓存哈希一致，直接复用缓存。");
                r
            } else {
                log("正在解压本地导入的 Kerosene zip...");
                safe_extract_zip(&p, &cache_dir, 500_000_000)?;
                resolve_kerosene_pkg_root(&cache_dir).ok_or_else(|| "导入的 zip 内未找到 Kerosene 官方包结构".to_string())?
            };
            let ver = kerosene_pkg_version(&root).ok_or_else(|| "无法从包内 Kerosene.asi 读取版本标记，文件可能不完整，已中止".to_string())?;
            let use_kind = if root.join("bin").join("xinput1_4.dll").is_file() { KeroZipKind::Larp } else { KeroZipKind::VictoryDarner };
            let tag_v = format!("v{ver}");
            let asset = use_kind.asset_name(&tag_v);
            let mut verified = false;
            let sums_url = official_release_asset_url(repo, &tag_v, &use_kind.sums_name(&tag_v));
            match fetch_text_via_mirrors(&sums_url, primary_mirror, fallbacks, cancel) {
                Ok((txt, sums_src)) => {
                    log(&format!("本地导入 Kerosene zip 官方清单来源：{sums_src}"));
                    let sums = parse_sha256_sums(&txt);
                    let exp = find_sum_for_asset(&sums, &asset).ok_or_else(|| format!("官方 {tag_v} SHA256SUMS 中未找到 {asset}，已中止"))?;
                    if !exp.eq_ignore_ascii_case(&zip_sha) {
                        return Err(format!("本地导入 zip 的 SHA-256 与官方 {tag_v} 清单不一致，已中止安装。"));
                    }
                    verified = true;
                    log("本地导入 Kerosene zip 已通过官方 SHA-256 校验。");
                }
                Err(e) => {
                    log(&format!("[提示] 未能获取在线 SHA256SUMS（{e}），本地导入包按用户指定包使用。"));
                }
            }
            let _ = write_cache_marker(&cache_dir, &asset, &zip_sha, Some(&root), false);
            return Ok(PreparedPkg {
                root,
                version_display: ver,
                asset_name: asset,
                sha256_verified: verified,
                source_label: if verified { "本地 zip（已过官方哈希校验）".into() } else { "本地导入 zip".into() },
            });
        }
        return Err(format!("导入路径不存在：{}", p.display()));
    }

    let tag_norm = if tag.starts_with('v') || tag.starts_with('V') { tag.trim().to_string() } else { format!("v{}", tag.trim()) };
    if tag_norm.contains("..") || !tag_norm.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(format!("上游 tag 含有非法路径字符，已拒绝作为缓存目录名：{tag_norm}"));
    }
    let expected_ver = tag_norm.trim_start_matches(['v', 'V']);
    let asset = kind.asset_name(&tag_norm);
    let sums_name = kind.sums_name(&tag_norm);
    let zip_path = cache_base.join("archives").join("kerosene").join(&asset);
    let cache_dir = cache_base.join("kerosene").join(&tag_norm).join(kind.as_key());

    log(&format!("获取 Kerosene {tag_norm} 官方 {sums_name} 校验清单..."));
    let (sums_txt, sums_src_label) = fetch_text_via_mirrors(&sums_url(repo, &tag_norm, &sums_name), primary_mirror, fallbacks, cancel)?;
    log(&format!("官方 SHA256SUMS 获取来源：{sums_src_label}{}", if sums_src_label != "直连" { "（镜像回退清单）" } else { "" }));
    let sums = parse_sha256_sums(&sums_txt);
    let expected_sha = find_sum_for_asset(&sums, &asset).ok_or_else(|| format!("官方 {tag_norm} SHA256SUMS 中缺少 {asset} 条目，已中止安装"))?;

    if cache_dir.join(".ck-extract-complete").is_file()
        && zip_path.is_file()
        && read_cache_marker(&cache_dir, &expected_sha)
        && ck_runtimes::verify_file(&zip_path, &expected_sha)
    {
        if let Some(root) = resolve_kerosene_pkg_root(&cache_dir) {
            if kerosene_pkg_version(&root).as_deref() == Some(expected_ver) {
                log(&format!("复用已校验通过的本地缓存包 {asset}（SHA-256 匹配）。"));
                return Ok(PreparedPkg {
                    root,
                    version_display: expected_ver.to_string(),
                    asset_name: asset,
                    sha256_verified: true,
                    source_label: "本地已校验缓存".into(),
                });
            }
        }
    }

    if zip_path.is_file() && ck_runtimes::verify_file(&zip_path, &expected_sha) {
        log(&format!("本地已有 {asset} 且 SHA-256 匹配，跳过下载直接解压。"));
    } else {
        download_file_verified(
            &official_release_asset_url(repo, &tag_norm, &asset),
            &asset,
            primary_mirror,
            fallbacks,
            &zip_path,
            &expected_sha,
            cancel,
            log,
            progress,
        )?;
    }

    log("正在安全解压 Kerosene 包...");
    safe_extract_zip(&zip_path, &cache_dir, 500_000_000)?;
    let root = resolve_kerosene_pkg_root(&cache_dir).ok_or_else(|| "解压后的目录缺少 install.bat 或 mods 核心文件".to_string())?;
    let zv = kerosene_pkg_version(&root).unwrap_or_default();
    if zv != expected_ver {
        let _ = fs::remove_dir_all(&cache_dir);
        return Err(format!("包内 Kerosene.asi 实际版本为 {zv}，与 Release tag {tag_norm} 不符，已按官方规则拒绝安装。"));
    }
    write_cache_marker(&cache_dir, &asset, &expected_sha, Some(&root), false)?;
    log(&format!("Kerosene {asset} 已就绪，SHA-256 与包内版本双重校验通过。"));
    Ok(PreparedPkg {
        root,
        version_display: expected_ver.to_string(),
        asset_name: asset,
        sha256_verified: true,
        source_label: "官方在线包（SHA-256 已核验）".into(),
    })
}

fn sums_url(repo: &str, tag: &str, name: &str) -> String {
    official_release_asset_url(repo, tag, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ck-modsrc-test-{}-{}-{}", tag, std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn semver_handles_prerelease_and_alpha_numbers() {
        assert_eq!(compare_semver("v0.15.5-alpha", "0.15.5-alpha"), Ordering::Equal);
        assert!(compare_semver("v0.15.10-alpha", "v0.15.5-alpha") == Ordering::Greater);
        assert!(compare_semver("0.15.5", "0.15.5-alpha") == Ordering::Greater);
        assert!(compare_semver("v4.3.2", "v4.3.1") == Ordering::Greater);
        assert!(compare_semver("0.15.4-alpha", "0.15.5-alpha") == Ordering::Less);
        assert!(is_version_older("0.15.0-alpha", "v0.15.5-alpha"));
        assert!(!is_version_older("-", "v0.15.5-alpha"));
        assert!(!is_version_older("0.15.5-alpha", "v0.15.5-alpha"));
    }

    #[test]
    fn asset_naming_matches_real_upstream_conventions() {
        assert_eq!(KeroZipKind::Larp.asset_name("v0.15.5-alpha"), "Kerosene-0.15.5-alpha-larp.zip");
        assert_eq!(KeroZipKind::VictoryDarner.asset_name("0.15.5-alpha"), "Kerosene-0.15.5-alpha-victory-darner.zip");
        assert_eq!(KeroZipKind::Larp.sums_name("v0.15.5-alpha"), "Kerosene-0.15.5-alpha-SHA256SUMS.txt");
        assert_eq!(menyoo_full_asset_name("4.3.2"), "Menyoo-DX12-v4.3.2-Windows-x64.zip");
        assert_eq!(menyoo_full_asset_name("v4.3.2"), "Menyoo-DX12-v4.3.2-Windows-x64.zip");
    }

    #[test]
    fn parse_real_sums_formats_and_lookup() {
        let text = "602a640a27c4ccfacbbb2aa9e0bfa9a93eae3d27cae3893f09a11299175d25a2  Kerosene-0.15.5-alpha-victory-darner.zip\nd8c1159554286f4cb423ab3f9dc8732b1d1e8a0ceef175598af71cc74eb6534f *Kerosene-0.15.5-alpha-larp.zip\nbad line ignored\n";
        let sums = parse_sha256_sums(text);
        assert_eq!(sums.len(), 2);
        let larp = find_sum_for_asset(&sums, "Kerosene-0.15.5-alpha-larp.zip").unwrap();
        assert!(larp.starts_with("d8c11595"));
        assert!(find_sum_for_asset(&sums, "other.zip").is_none());
    }

    #[test]
    fn pick_release_json_respects_prerelease_and_draft() {
        let body = r#"[
          {"tag_name":"v0.15.4-alpha","draft":false,"prerelease":true,"html_url":"https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.4-alpha","published_at":"2026-12-20T10:00:00Z"},
          {"tag_name":"v0.15.9-draft","draft":true,"prerelease":true},
          {"tag_name":"v0.15.5-alpha","draft":false,"prerelease":true,"html_url":"https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.5-alpha","published_at":"2026-12-30T08:00:00Z"},
          {"tag_name":"v0.14.0","draft":false,"prerelease":false,"html_url":"https://github.com/ACDevkit/Kerosene/releases/tag/v0.14.0"}
        ]"#;
        let kero = pick_release_from_json(body, true, "ACDevkit/Kerosene").unwrap();
        assert_eq!(kero.tag, "v0.15.5-alpha");
        assert_eq!(kero.published_at, "2026-12-30");
        let stable_only = pick_release_from_json(body, false, "ACDevkit/Kerosene").unwrap();
        assert_eq!(stable_only.tag, "v0.14.0");
    }

    #[test]
    fn kerosene_version_marker_and_fallbacks() {
        let d = temp_dir("kver");
        let asi = d.join("Kerosene.asi");
        fs::write(&asi, b"\x00binary garbage KEROSENE-VERSION:0.15.5-alpha:more bytes").unwrap();
        assert_eq!(kerosene_asi_version(&asi).as_deref(), Some("0.15.5-alpha"));

        fs::write(&asi, b"\x00junk\x00v0.14.2-beta2\x00tail").unwrap();
        assert_eq!(kerosene_asi_version(&asi).as_deref(), Some("0.14.2-beta2"));

        fs::write(&asi, b"no marker here").unwrap();
        fs::create_dir_all(d.join("Kerosene")).unwrap();
        fs::write(d.join("Kerosene").join("version.txt"), "0.15.1-alpha\r\n").unwrap();
        assert_eq!(kerosene_asi_version(&asi).as_deref(), Some("0.15.1-alpha"));

        let real = Path::new("D:\\Cache\\CityKitTest\\packages\\kero-larp-0.15.5\\mods\\Kerosene.asi");
        if real.is_file() {
            assert_eq!(kerosene_asi_version(real).as_deref(), Some("0.15.5-alpha"));
        }
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn safe_extract_rejects_zip_slip_and_accepts_valid_nested_zip() {
        let d = temp_dir("zipslip");
        let good_zip = d.join("good.zip");
        {
            let f = File::create(&good_zip).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            w.start_file("Outer/scripts/install.ps1", opts).unwrap();
            w.write_all(b"param()").unwrap();
            w.start_file("Outer/dxgi.dll", opts).unwrap();
            w.write_all(b"MZfake").unwrap();
            w.finish().unwrap();
        }
        let out = d.join("out");
        let n = safe_extract_zip(&good_zip, &out, 1024 * 1024).unwrap();
        assert_eq!(n, 2);
        let root = resolve_menyoo_pkg_root(&out).expect("should find inner package root");
        assert!(is_menyoo_pkg_root(&root));

        // Build a zip entry with ../ traversal (bypass enclosed_name on write by raw name)
        let evil_zip = d.join("evil.zip");
        {
            let f = File::create(&evil_zip).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            w.start_file("../evil.txt", opts).unwrap();
            w.write_all(b"pwn").unwrap();
            w.finish().unwrap();
        }
        let dest = d.join("dest");
        assert!(safe_extract_zip(&evil_zip, &dest, 1024).is_err());
        assert!(!d.join("evil.txt").exists());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn real_downloaded_packages_integrity_smoke() {
        // Only runs on machine where the reference packages were downloaded; pure local verification, offline.
        let pdir = Path::new("D:\\Cache\\CityKitTest\\packages");
        let kzip = pdir.join("Kerosene-0.15.5-alpha-larp.zip");
        let ksums = pdir.join("Kerosene-0.15.5-alpha-SHA256SUMS.txt");
        if kzip.is_file() && ksums.is_file() {
            let sums = parse_sha256_sums(&fs::read_to_string(&ksums).unwrap());
            let exp = find_sum_for_asset(&sums, "Kerosene-0.15.5-alpha-larp.zip").unwrap();
            assert!(ck_runtimes::verify_file(&kzip, &exp));
        }
        let mzip = pdir.join("Menyoo-DX12-v4.3.2-Windows-x64.zip");
        let msums = pdir.join("Menyoo-v4.3.2-SHA256SUMS.txt");
        if mzip.is_file() && msums.is_file() {
            let sums = parse_sha256_sums(&fs::read_to_string(&msums).unwrap());
            let exp = find_sum_for_asset(&sums, "Menyoo-DX12-v4.3.2-Windows-x64.zip").unwrap();
            assert!(ck_runtimes::verify_file(&mzip, &exp));
        }
        let cancel = AtomicBool::new(false);
        assert!(!cancel.load(AtomicOrdering::Relaxed));
    }

    #[test]
    fn real_official_menyoo_install_then_guarded_uninstall_preserves_mods() {
        let pkg_root = Path::new("D:\\Cache\\CityKitTest\\packages\\menyoo-4.3.2\\Menyoo-DX12-v4.3.2-Windows-x64");
        if !pkg_root.join("scripts").join("install.ps1").is_file() || !pkg_root.join("dxgi.dll").is_file() {
            eprintln!("skip: local reference Menyoo package not present");
            return;
        }
        let sandbox = temp_dir("menyoo-e2e-guard");
        let target = sandbox.join("FakeVodkaRunner");
        fs::create_dir_all(target.join("mods")).unwrap();
        fs::write(target.join("vodka.exe"), b"MZ-fake-runner-for-test-only").unwrap();
        fs::write(target.join("mods").join("keep-other-mod.asi"), b"third-party-asi-untouched").unwrap();

        let cancel = AtomicBool::new(false);
        let req = ck_menyoo::InstallRequest {
            package_dir: pkg_root.to_path_buf(),
            target_dir: target.clone(),
            mode: ck_menyoo::MenyooMode::Both,
            proxy: ck_menyoo::MenyooProxy::Mods,
            chaos: false,
            lang_zh_cn: true,
            open_key: Some("118".into()),
        };
        let ins = ck_menyoo::execute_install(&req, &cancel, &|_| {});
        assert!(ins.is_ok(), "install should succeed: {:?}", ins.err());
        assert!(target.join("mods").join("MenyooDX12.dll").is_file());

        let backup_root = sandbox.join("ck-uninstall-backup");
        let un = ck_menyoo::execute_uninstall(pkg_root, &[target.clone()], &backup_root, &cancel, &|_| {});
        assert!(un.is_ok(), "guarded uninstall must NOT block a genuinely installed Menyoo dir: {:?}", un.err());
        assert!(target.join("mods").join("keep-other-mod.asi").is_file(), "unrelated third-party mod must remain untouched");
        assert!(!target.join("Update").join("Uninstall-Menyoo.cmd").exists(), "official uninstall maintenance script should be cleaned");

        fs::remove_dir_all(&sandbox).ok();
    }
}

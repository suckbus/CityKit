use crate::scanner::{BgMsg, ReleaseInfo};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

pub fn github_repo_from_release_page(url: &str) -> Option<String> {
    let u = url.strip_prefix("https://github.com/")?;
    let parts: Vec<&str> = u.split('/').collect();
    if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
        Some(format!("{}/{}", parts[0], parts[1]))
    } else {
        None
    }
}

fn http_get_text(url: &str, timeout_secs: u64) -> Result<String, String> {
    let resp = ureq::get(url)
        .set("User-Agent", concat!("CityKit/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/json, application/atom+xml, text/xml;q=0.9, */*;q=0.5")
        .timeout(Duration::from_secs(timeout_secs))
        .call()
        .map_err(|e| e.to_string())?;
    resp.into_string().map_err(|e| e.to_string())
}

pub fn clean_mirror_prefixes(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for m in raw {
        let t = m.trim();
        if t.starts_with("https://") || t.starts_with("http://") {
            let norm = format!("{}/", t.trim_end_matches('/'));
            if !out.iter().any(|x| x == &norm) {
                out.push(norm);
            }
        }
    }
    out
}

fn mirror_wrap(mirror_prefix: &str, url: &str) -> String {
    format!("{}{}", mirror_prefix.trim_end_matches('/').to_string() + "/", url)
}

pub fn parse_github_api_json(body: &str) -> Result<(String, String), String> {
    if body.trim_start().starts_with('<') {
        return Err("返回 HTML 网页而非 Release JSON（可能被反代拦截）".into());
    }
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let url = v.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if tag.is_empty() {
        let msg = v.get("message").and_then(|x| x.as_str()).unwrap_or("Release 返回无 tag_name");
        Err(msg.to_string())
    } else {
        Ok((tag, url))
    }
}

/// 解析 GitHub releases.atom：取第一条 entry 的 releases/tag/<tag> 链接（无则退标题）。
pub fn parse_atom_latest_tag(body: &str) -> Result<(String, String), String> {
    let e0 = body.find("<entry>").or_else(|| body.find("<entry ")).ok_or_else(|| "Atom 无 entry（仓库可能无 Release）".to_string())?;
    let sub = &body[e0..];
    let e1 = sub.find("</entry>").ok_or_else(|| "Atom entry 未闭合".to_string())?;
    let entry = &sub[..e1];
    // 优先从带 /releases/tag/ 的 <link ...> 标签里提取 href（兼容双/单引号与相对 URL，避免误拿 rel="self" 的链接）
    for part in entry.split("<link").skip(1) {
        let tag_end = part.find('>').unwrap_or(part.len());
        let link_tag = &part[..tag_end];
        if let Some(pos) = link_tag.find("/releases/tag/") {
            let rest = &link_tag[pos + "/releases/tag/".len()..];
            let end = rest.find(|c: char| c == '"' || c == '\'' || c == '>' || c.is_whitespace()).unwrap_or(rest.len());
            let t = &rest[..end];
            if !t.is_empty() {
                let url = link_tag
                    .find("href=\"")
                    .map(|s| &link_tag[s + 6..])
                    .and_then(|tail| tail.find('"').map(|qe| tail[..qe].to_string()))
                    .or_else(|| {
                        link_tag.find("href='").map(|s| &link_tag[s + 6..]).and_then(|tail| tail.find('\'').map(|qe| tail[..qe].to_string()))
                    })
                    .unwrap_or_default();
                return Ok((t.to_string(), url));
            }
        }
    }
    if let Some(ts) = entry.find("<title>") {
        if let Some(te) = entry[ts + 7..].find("</title>") {
            let t = entry[ts + 7..ts + 7 + te].trim().to_string();
            if !t.is_empty() { return Ok((t, String::new())); }
        }
    }
    Err("Atom entry 未找到 tag 链接".into())
}

pub fn parse_gitea_releases_json(body: &str, fallback_html_url: &str) -> Result<(String, String), String> {
    if body.trim_start().starts_with('<') {
        return Err("上游接口返回 HTML 网页而非 JSON（可能已跳转到 Discord/社区页），请打开发布页核对".into());
    }
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("JSON 解析失败：{e}"))?;
    if let Some(arr) = v.as_array() {
        let chosen = arr
            .iter()
            .find(|r| !r.get("draft").and_then(|x| x.as_bool()).unwrap_or(false) && !r.get("prerelease").and_then(|x| x.as_bool()).unwrap_or(false))
            .or_else(|| arr.first())
            .ok_or_else(|| "上游 Releases 列表为空（可能尚未在 Releases 发布版本）".to_string())?;
        let tag = chosen.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let url = chosen.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if tag.is_empty() {
            Err("Release 项无 tag_name".into())
        } else {
            Ok((tag, if url.is_empty() { fallback_html_url.to_string() } else { url }))
        }
    } else if let Some(msg) = v.get("message").and_then(|x| x.as_str()) {
        Err(msg.to_string())
    } else {
        Err("无法识别的 Release 返回结构".into())
    }
}

/// Gitea 站点（含 GTA Hub、git.larpcity.xyz 等）由发布页 URL 推导 /releases 列表 API。
pub fn gitea_api_from_page(page: &str) -> Option<(String, String)> {
    let u = page.strip_prefix("https://").or_else(|| page.strip_prefix("http://"))?;
    let mut segs = u.split('/');
    let host = segs.next()?;
    let owner = segs.next()?;
    let repo = segs.next()?;
    if owner.is_empty() || repo.is_empty() || repo.contains('.') || host.is_empty() {
        return None;
    }
    Some((
        format!("https://{host}/api/v1/repos/{owner}/{repo}/releases?limit=10"),
        format!("https://{host}/{owner}/{repo}/releases"),
    ))
}

fn fetch_github_latest(repo: &str, mirrors: &[String]) -> Result<(String, String, String), String> {
    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut errs: Vec<String> = Vec::new();
    // 1. 直连 GitHub API
    match http_get_text(&api_url, 8).and_then(|b| parse_github_api_json(&b)) {
        Ok((t, u)) => return Ok((t, u, "GitHub API 直连".into())),
        Err(e) => errs.push(format!("直连: {e}")),
    }
    // 2. 镜像加速 API
    for m in mirrors {
        let mu = mirror_wrap(m, &api_url);
        match http_get_text(&mu, 10).and_then(|b| parse_github_api_json(&b)) {
            Ok((t, u)) => return Ok((t, if u.is_empty() { format!("https://github.com/{repo}/releases/latest") } else { u }, format!("GitHub 镜像 API（{m}）"))),
            Err(e) => errs.push(format!("镜像 {m}: {e}")),
        }
    }
    // 3. releases.atom（直连 -> 镜像），绕开 GitHub API 60次/小时匿名限流
    let atom_url = format!("https://github.com/{repo}/releases.atom");
    match http_get_text(&atom_url, 8).and_then(|b| parse_atom_latest_tag(&b)) {
        Ok((t, u)) => return Ok((t, if u.is_empty() { format!("https://github.com/{repo}/releases/latest") } else { u }, "releases.atom 直连（绕过 API 限流）".into())),
        Err(e) => errs.push(format!("Atom 直连: {e}")),
    }
    for m in mirrors {
        let mu = mirror_wrap(m, &atom_url);
        match http_get_text(&mu, 10).and_then(|b| parse_atom_latest_tag(&b)) {
            Ok((t, u)) => return Ok((t, if u.is_empty() { format!("https://github.com/{repo}/releases/latest") } else { u }, format!("releases.atom 镜像（{m}）"))),
            Err(e) => errs.push(format!("Atom 镜像 {m}: {e}")),
        }
    }
    Err(errs.into_iter().take(3).collect::<Vec<_>>().join("；"))
}

fn fetch_gitea_latest(page: &str) -> Result<(String, String, String), String> {
    let (api, fallback) = gitea_api_from_page(page).ok_or_else(|| "非标准 Releases 页面 URL，无法推导接口".to_string())?;
    let body = http_get_text(&api, 10)?;
    let (tag, url) = parse_gitea_releases_json(&body, &fallback)?;
    Ok((tag, url, "官方 Gitea Releases API".into()))
}

fn fetch_latest_tag(repo: &str) -> Result<(String, String), String> {
    fetch_github_latest(repo, &["https://gh-proxy.com".to_string()]).map(|(t, u, _)| (t, u))
}

struct QueryJob {
    key: String,
    page: String,
    zh_repo: String,
    is_stopped: bool,
    stopped_note: &'static str,
}

fn stopped_note_for(id: &str) -> &'static str {
    match id {
        "vodka" => "官方已停更且原 GitHub 仓库目前返回 404，不执行自动检查",
        "victory" => "Victory Bogdy 官方仓库已删除，上游已停更，不执行自动检查",
        _ => "",
    }
}

/// 上游 Release 标签规范化用于界面展示：去掉项目名前缀（如 `vodka-continued-1.1.4` → `1.1.4`），
/// 保留错误/停更等状态文本与带 `-zh` 等后缀的标签原样。
pub fn display_release_tag(tag: &str) -> String {
    let t = tag.trim();
    if t.is_empty() { return String::new(); }
    if matches!(t, "停更" | "查询失败") { return t.to_string(); }
    let lower = t.to_lowercase();
    let prefixes = [
        "vodka continued", "vodka-continued", "vodka_continued", "vodkacontinued",
        "larpmorebetter", "larp-more-better", "larp_more_better", "lmb",
        "larpcity", "larp-city", "larp_city",
        "victory bogdy", "victory-bogdy", "victory_bogdy", "victorybogdy", "victory",
        "tequila", "vodka", "suspect", "citykit",
    ];
    for p in prefixes {
        if lower.starts_with(p) {
            let rest = t[p.len()..].trim_start_matches(['-', '_', ' ', ':']);
            if !rest.is_empty() && rest.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return rest.to_string();
            }
            if rest.len() > 1 && (rest.starts_with('v') || rest.starts_with('V')) && rest[1..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return rest[1..].to_string();
            }
        }
    }
    t.to_string()
}

fn run_one_job(job: QueryJob, mirrors: Vec<String>) -> Vec<ReleaseInfo> {
    let mut out = Vec::new();
    if job.is_stopped {
        out.push(ReleaseInfo {
            key: job.key.clone(),
            tag: "停更".into(),
            html_url: job.page.clone(),
            note: job.stopped_note.to_string(),
        });
    } else if let Some(repo) = github_repo_from_release_page(&job.page) {
        match fetch_github_latest(&repo, &mirrors) {
            Ok((tag, html, via)) => out.push(ReleaseInfo {
                key: job.key.clone(),
                tag,
                html_url: if html.is_empty() { job.page.clone() } else { html },
                note: format!("GitHub 最新 Release（{via}；仅提示，不自动下载）"),
            }),
            Err(e) => out.push(ReleaseInfo {
                key: job.key.clone(),
                tag: "查询失败".into(),
                html_url: job.page.clone(),
                note: format!("官方源与镜像/Atom 回退均失败：{e}。可能是网络或临时限流，可点右侧「打开官网」核对最新版本。"),
            }),
        }
    } else if !job.page.is_empty() {
        match fetch_gitea_latest(&job.page) {
            Ok((tag, html, via)) => out.push(ReleaseInfo {
                key: job.key.clone(),
                tag,
                html_url: if html.is_empty() { job.page.clone() } else { html },
                note: format!("上游最新 Release（{via}；仅提示，不自动下载）"),
            }),
            Err(e) => {
                out.push(ReleaseInfo {
                    key: job.key.clone(),
                    tag: "查询失败".into(),
                    html_url: job.page.clone(),
                    note: format!("自建源查询失败：{e}。可直接点右侧「打开官网」打开发布页核对。"),
                });
            }
        }
    }

    if !job.zh_repo.is_empty() {
        let repo = job.zh_repo.trim_start_matches("https://github.com/").to_string();
        match fetch_github_latest(&repo, &mirrors) {
            Ok((tag, html, via)) => out.push(ReleaseInfo {
                key: format!("zh:{}", job.key),
                tag: tag.clone(),
                html_url: if html.is_empty() { format!("https://github.com/{repo}/releases") } else { html },
                note: format!("汉化仓库 {repo} 最新 Release（{via}；仅提示，不下载）"),
            }),
            Err(e) => out.push(ReleaseInfo {
                key: format!("zh:{}", job.key),
                tag: "查询失败".into(),
                html_url: format!("https://github.com/{repo}/releases"),
                note: format!("汉化仓库查询失败：{e}（已尝试直连、镜像与 Atom 回退）"),
            }),
        }
    }
    out
}

/// 并发后台查询 GitHub（含镜像与 Atom 回退）+ 自建 Gitea 上游 + 用户自有汉化仓库。绝不下载附件。
pub fn spawn_update_check(
    instances: Vec<(String, String, String, String, Option<String>)>,
    raw_mirrors: Vec<String>,
    tx: Sender<BgMsg>,
    ctx: egui::Context,
) {
    let mirrors = clean_mirror_prefixes(&raw_mirrors);
    std::thread::spawn(move || {
        let jobs: Vec<QueryJob> = instances.into_iter().map(|(id, _name, page, zh_repo, _local)| QueryJob {
            is_stopped: ck_profiles::is_discontinued(&id),
            stopped_note: stopped_note_for(&id),
            key: id,
            page,
            zh_repo,
        }).collect();
        let expected_results: usize = jobs.iter().map(|j| {
            (if j.is_stopped || !j.page.is_empty() { 1 } else { 0 }) + (if j.zh_repo.is_empty() { 0 } else { 1 })
        }).sum();
        let expected_keys: Vec<(String, String)> = jobs.iter().flat_map(|j| {
            let mut v = Vec::new();
            if j.is_stopped || !j.page.is_empty() {
                v.push((j.key.clone(), j.page.clone()));
            }
            if !j.zh_repo.is_empty() {
                v.push((format!("zh:{}", j.key), format!("https://github.com/{}/releases", j.zh_repo.trim_start_matches("https://github.com/"))));
            }
            v
        }).collect();
        let (m_tx, m_rx) = mpsc::channel::<Vec<ReleaseInfo>>();
        for job in jobs {
            let m_tx = m_tx.clone();
            let ms = mirrors.clone();
            std::thread::spawn(move || {
                let res = run_one_job(job, ms);
                let _ = m_tx.send(res);
            });
        }
        drop(m_tx);
        let mut results = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(90);
        while results.len() < expected_results {
            let now = Instant::now();
            if now >= deadline { break; }
            match m_rx.recv_timeout((deadline - now).min(Duration::from_secs(5))) {
                Ok(mut part) => results.append(&mut part),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        // 超时仍未返回的查询补明确「查询超时」结果，避免旧值静默残留
        for (k, page) in expected_keys {
            if !results.iter().any(|r| r.key == k) {
                results.push(ReleaseInfo {
                    key: k,
                    tag: "查询失败".into(),
                    html_url: page,
                    note: "查询超时（90 秒内未完成网络请求），可稍后重试或直接打开 Release 页核对。".into(),
                });
            }
        }
        let _ = tx.send(BgMsg::UpdateResults(results));
        ctx.request_repaint();
    });
}

pub fn spawn_self_update_check(tx: Sender<BgMsg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let msg = match fetch_latest_tag("suckbus/CityKit") {
            Ok((tag, html)) => {
                let cur = format!("v{}", env!("CARGO_PKG_VERSION"));
                if tag.trim_start_matches(['v', 'V']).eq_ignore_ascii_case(env!("CARGO_PKG_VERSION")) {
                    format!("当前已是最新版本（{tag}）")
                } else {
                    format!("发现新版本 {tag}（当前 {cur}）— 发布页：{html}")
                }
            }
            Err(e) => format!("当前版本 v{} · 未获取到远端发布版本（新仓库尚未创建/发布首个 Release）— {e}", env!("CARGO_PKG_VERSION")),
        };
        let _ = tx.send(BgMsg::SelfUpdateResult(msg));
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod updater_tests {
    use super::*;

    #[test]
    fn atom_parser_extracts_tag_from_entry_link() {
        let xml = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
          <entry><id>tag:github.com,2008:Repository/1/v3.2.0</id><title>Suspect v3.2.0</title>
          <link rel="alternate" type="text/html" href="https://github.com/DKSus17/Suspect/releases/tag/v3.2.0"/></entry>
        </feed>"#;
        let (tag, url) = parse_atom_latest_tag(xml).unwrap();
        assert_eq!(tag, "v3.2.0");
        assert!(url.contains("/releases/tag/v3.2.0"));
    }

    #[test]
    fn atom_parser_prefers_link_tag_over_self_or_id() {
        let xml = r#"<feed><link rel="self" href="https://github.com/x/y/releases.atom"/><entry>
          <id>tag:github.com,2008:Repository/1/releases/tag/v9.9.9</id>
          <link rel="alternate" type="text/html" href='https://github.com/x/y/releases/tag/v9.9.9'/></entry></feed>"#;
        let (tag, url) = parse_atom_latest_tag(xml).unwrap();
        assert_eq!(tag, "v9.9.9");
        assert_eq!(url, "https://github.com/x/y/releases/tag/v9.9.9");
    }

    #[test]
    fn gitea_parser_handles_array_error_and_html() {
        let arr = r#"[{"tag_name":"v1.1.4-beta.1","prerelease":true,"draft":false,"html_url":"https://git.gtahub.st/a/b/releases/tag/b"},{"tag_name":"vodka-continued-1.1.4","prerelease":false,"draft":false,"html_url":"https://git.gtahub.st/a/b/releases/tag/v"}]"#;
        let (t, _) = parse_gitea_releases_json(arr, "https://fallback").unwrap();
        assert_eq!(t, "vodka-continued-1.1.4", "应优先选非 prerelease 的正式 Release");
        assert!(parse_gitea_releases_json("<html><body>Discord</body></html>", "").is_err());
        assert!(parse_gitea_releases_json(r#"{"message":"Not Found"}"#, "").is_err());
        let (api, _) = gitea_api_from_page("https://git.larpcity.xyz/larpcity/larp/releases").unwrap();
        assert_eq!(api, "https://git.larpcity.xyz/api/v1/repos/larpcity/larp/releases?limit=10");
    }

    #[test]
    fn mirror_prefix_cleanup_dedupes() {
        let m = clean_mirror_prefixes(&["https://gh-proxy.com/".into(), "https://gh-proxy.com".into(), "bad".into(), "https://m2.example".into()]);
        assert_eq!(m, vec!["https://gh-proxy.com/".to_string(), "https://m2.example/".to_string()]);
        assert_eq!(mirror_wrap("https://gh-proxy.com/", "https://api.github.com/x"), "https://gh-proxy.com/https://api.github.com/x");
    }

    #[test]
    fn display_tag_strips_project_prefix_only() {
        assert_eq!(display_release_tag("vodka-continued-1.1.4"), "1.1.4");
        assert_eq!(display_release_tag("Vodka Continued-1.1.4"), "1.1.4");
        assert_eq!(display_release_tag("vodka-continued-v1.1.4"), "1.1.4");
        assert_eq!(display_release_tag("tequila-1.0.0"), "1.0.0");
        assert_eq!(display_release_tag("v3.2.0"), "v3.2.0");
        assert_eq!(display_release_tag("v1.1.4-zh.1"), "v1.1.4-zh.1");
        assert_eq!(display_release_tag("停更"), "停更");
        assert_eq!(display_release_tag("查询失败"), "查询失败");
        // 版本号本身不是项目前缀时不能误删开头数字
        assert_eq!(display_release_tag("1.1.4"), "1.1.4");
    }
}

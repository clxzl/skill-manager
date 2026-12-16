use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AppError, scan, sync, upstream};

pub const DEFAULT_MARKET_REPO: &str = "https://github.com/clxzl/skill-market";
const INDEX_BRANCH: &str = "main";
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FILES: usize = 200;
const MAX_TOTAL_BYTES: u64 = 5 * 1024 * 1024;
const MAX_SKILL_MD_CHARS: usize = 50_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketSkill {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub skill_md: String,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketCatalog {
    pub repo: String,
    pub skills: Vec<MarketSkill>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishResult {
    pub url: String,
    pub direct: bool,
}

#[derive(Deserialize)]
struct MarketIndex {
    #[serde(default)]
    skills: Vec<MarketSkill>,
}

/// 规范化市场地址为 https://github.com/owner/repo，返回（地址, owner, repo）
pub fn normalize_repo(input: &str) -> Result<(String, String, String), AppError> {
    let trimmed = input.trim().trim_end_matches('/');
    let rest = if let Some(rest) = trimmed.strip_prefix("https://github.com/") {
        rest
    } else if !trimmed.contains("://")
        && !trimmed.contains('@')
        && !trimmed.chars().any(char::is_whitespace)
    {
        trimmed
    } else {
        return Err(AppError::Msg(
            "市场仅支持 GitHub 仓库：owner/repo 或 https://github.com/owner/repo".into(),
        ));
    };
    let mut parts = rest.split('/');
    let owner = parts.next().unwrap_or_default();
    let repo = parts.next().unwrap_or_default().trim_end_matches(".git");
    let valid = |segment: &str| {
        !segment.is_empty()
            && !segment.starts_with('.')
            && segment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if parts.next().is_some() || !valid(owner) || !valid(repo) {
        return Err(AppError::Msg(
            "市场地址无效，应为 owner/repo 或 https://github.com/owner/repo".into(),
        ));
    }
    Ok((
        format!("https://github.com/{owner}/{repo}"),
        owner.to_string(),
        repo.to_string(),
    ))
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

fn parse_index(raw: &str) -> Result<Vec<MarketSkill>, AppError> {
    let index: MarketIndex = serde_json::from_str(raw)
        .map_err(|error| AppError::Msg(format!("市场索引格式无效：{error}")))?;
    let mut seen = BTreeSet::new();
    Ok(index
        .skills
        .into_iter()
        .filter_map(|mut skill| {
            skill.name = skill.name.trim().to_string();
            if !scan::valid_name(&skill.name) {
                return None;
            }
            skill.description = truncate_chars(&skill.description, 400);
            skill.category = truncate_chars(&skill.category, 60);
            skill.author = truncate_chars(&skill.author, 80);
            skill.skill_md = truncate_chars(&skill.skill_md, MAX_SKILL_MD_CHARS);
            skill.files.truncate(MAX_FILES);
            seen.insert(skill.name.clone()).then_some(skill)
        })
        .collect())
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .build()
}

pub fn catalog(repo_input: &str) -> Result<MarketCatalog, AppError> {
    let (repo, owner, name) = normalize_repo(repo_input)?;
    let url = format!("https://raw.githubusercontent.com/{owner}/{name}/{INDEX_BRANCH}/index.json");
    let response = http_agent().get(&url).call();
    let mut text = String::new();
    match response {
        Ok(resp) => {
            resp.into_reader()
                .take(MAX_INDEX_BYTES + 1)
                .read_to_string(&mut text)
                .map_err(|error| AppError::Msg(format!("读取市场索引失败：{error}")))?;
            if text.len() as u64 > MAX_INDEX_BYTES {
                return Err(AppError::Msg("市场索引过大".into()));
            }
        }
        Err(ureq::Error::Status(404, _)) => {
            return Err(AppError::Msg(
                "市场仓库还没有 index.json，请确认市场模板已推送且默认分支为 main".into(),
            ));
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(AppError::Msg(format!("读取市场索引失败：HTTP {code}")));
        }
        Err(error) => return Err(AppError::Msg(format!("无法连接 GitHub：{error}"))),
    }
    Ok(MarketCatalog {
        repo,
        skills: parse_index(&text)?,
    })
}

pub fn install(root: &Path, repo_input: &str, skill: &str) -> Result<(), AppError> {
    let (repo, _, _) = normalize_repo(repo_input)?;
    install_from(root, &repo, skill)
}

fn install_from(root: &Path, repo: &str, skill: &str) -> Result<(), AppError> {
    if !scan::valid_name(skill) {
        return Err(AppError::Msg("无效的技能名".into()));
    }
    if fs::symlink_metadata(root.join(skill)).is_ok() {
        return Err(AppError::Msg(format!("中央库已有同名技能：{skill}")));
    }
    upstream::validate_repo(repo)?;
    let clone = upstream::clone_shallow(repo)?;
    let staging = upstream::staging_dir(root);
    let result = (|| -> Result<(), AppError> {
        let subdir = format!("skills/{skill}");
        let from = upstream::resolve_subdir(&clone, &subdir)?;
        let staged = staging.join(skill);
        scan::copy_dir(&from, &staged)?;
        let source = upstream::SkillSource {
            repo: repo.to_string(),
            subdir,
            commit: upstream::head_commit(&clone)?,
            files: upstream::hash_files(&staged).unwrap_or_default(),
        };
        upstream::write_source(&staged, &source)?;
        fs::create_dir_all(root)?;
        let dest = root.join(skill);
        if fs::symlink_metadata(&dest).is_ok() {
            return Err(AppError::Msg(format!("中央库已有同名技能：{skill}")));
        }
        fs::rename(&staged, &dest)?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&clone);
    let _ = fs::remove_dir_all(&staging);
    result
}

struct GitHub {
    token: String,
    agent: ureq::Agent,
}

impl GitHub {
    fn new(token: &str) -> Self {
        Self {
            token: token.to_string(),
            agent: http_agent(),
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, AppError> {
        let url = format!("https://api.github.com{path}");
        let request = self.agent.request(method, &url);
        let request = request
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("Accept", "application/vnd.github+json")
            .set("User-Agent", "Skill-Manager")
            .set("X-GitHub-Api-Version", "2022-11-28");
        let response = match body {
            Some(body) => request.send_json(body),
            None => request.call(),
        };
        match response {
            Ok(resp) => {
                let text = resp
                    .into_string()
                    .map_err(|error| AppError::Msg(format!("读取 GitHub 响应失败：{error}")))?;
                if text.trim().is_empty() {
                    Ok(Value::Null)
                } else {
                    serde_json::from_str(&text)
                        .map_err(|error| AppError::Msg(format!("GitHub 响应格式无效：{error}")))
                }
            }
            Err(ureq::Error::Status(code, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                let message = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|value| value["message"].as_str().map(str::to_string))
                    .unwrap_or(text);
                Err(AppError::Msg(format!(
                    "GitHub API（{code}）：{}",
                    truncate_chars(message.trim(), 200)
                )))
            }
            Err(ureq::Error::Transport(error)) => {
                Err(AppError::Msg(format!("无法连接 GitHub：{error}")))
            }
        }
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, AppError> {
        self.call("POST", path, Some(body))
    }
}

fn sha_of(value: &Value, field: &str) -> Result<String, AppError> {
    value[field]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AppError::Msg("GitHub 返回的数据缺少提交信息".into()))
}

fn ensure_fork(api: &GitHub, owner: &str, repo: &str, login: &str) -> Result<String, AppError> {
    let fork = format!("{login}/{repo}");
    if api.call("GET", &format!("/repos/{fork}"), None).is_ok() {
        return Ok(fork);
    }
    api.post(&format!("/repos/{owner}/{repo}/forks"), json!({}))?;
    for _ in 0..10 {
        if api.call("GET", &format!("/repos/{fork}"), None).is_ok() {
            return Ok(fork);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Err(AppError::Msg(format!(
        "Fork 仓库 {fork} 尚未就绪，请稍后重试"
    )))
}

/// 将中央库技能发布到市场：有推送权限时直接提交默认分支，否则创建 PR
pub fn publish(root: &Path, skill: &str, repo_input: &str) -> Result<PublishResult, AppError> {
    let (_, owner, repo) = normalize_repo(repo_input)?;
    let dir = scan::skill_dir(root, skill)?;
    if fs::symlink_metadata(root.join(skill)).is_ok_and(|md| md.file_type().is_symlink()) {
        return Err(AppError::Msg("外部目录链接不能发布，请先把技能放入中央库".into()));
    }
    if !dir.join("SKILL.md").is_file() {
        return Err(AppError::Msg("技能目录里没有 SKILL.md".into()));
    }
    let mut files = Vec::new();
    upstream::collect_files(&dir, &dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.len() > MAX_FILES {
        return Err(AppError::Msg(format!(
            "技能文件过多（{} 个，上限 {MAX_FILES} 个）",
            files.len()
        )));
    }
    let mut total = 0u64;
    let mut payload = Vec::new();
    for (relative, path) in files {
        let bytes = fs::read(&path)
            .map_err(|error| AppError::Msg(format!("读取 {relative} 失败：{error}")))?;
        total += bytes.len() as u64;
        if total > MAX_TOTAL_BYTES {
            return Err(AppError::Msg(format!(
                "技能总大小超过 {} MB 上限",
                MAX_TOTAL_BYTES / 1024 / 1024
            )));
        }
        payload.push((relative, bytes));
    }
    if payload.is_empty() {
        return Err(AppError::Msg("技能目录里没有可发布的文件".into()));
    }

    let api = GitHub::new(&sync::github_token()?);
    let info = api.call("GET", &format!("/repos/{owner}/{repo}"), None)?;
    let default_branch = info["default_branch"].as_str().unwrap_or("main").to_string();
    let can_push = info["permissions"]["push"].as_bool().unwrap_or(false);
    let user = api.call("GET", "/user", None)?;
    let login = user["login"].as_str().unwrap_or_default().to_string();
    if login.is_empty() {
        return Err(AppError::Msg("无法读取 GitHub 账号信息，请检查访问令牌".into()));
    }
    let target = if can_push {
        format!("{owner}/{repo}")
    } else {
        ensure_fork(&api, &owner, &repo, &login)?
    };

    let base_ref = api.call(
        "GET",
        &format!("/repos/{owner}/{repo}/git/ref/heads/{default_branch}"),
        None,
    )?;
    let base_commit = base_ref["object"]["sha"]
        .as_str()
        .ok_or_else(|| AppError::Msg("无法读取市场仓库默认分支".into()))?
        .to_string();
    let base = api.call(
        "GET",
        &format!("/repos/{owner}/{repo}/git/commits/{base_commit}"),
        None,
    )?;
    let base_tree = base["tree"]["sha"]
        .as_str()
        .ok_or_else(|| AppError::Msg("无法读取市场仓库目录树".into()))?
        .to_string();

    let prefix = format!("skills/{skill}/");
    let tree = api.call(
        "GET",
        &format!("/repos/{owner}/{repo}/git/trees/{base_tree}?recursive=1"),
        None,
    )?;
    let truncated = tree["truncated"].as_bool().unwrap_or(false);
    let mut remote_paths = BTreeSet::new();
    for item in tree["tree"].as_array().into_iter().flatten() {
        if item["type"] == "blob"
            && let Some(path) = item["path"].as_str()
            && path.starts_with(&prefix)
        {
            remote_paths.insert(path.to_string());
        }
    }
    let has_remote = !remote_paths.is_empty();

    let mut entries = Vec::new();
    let mut local_paths = BTreeSet::new();
    for (relative, bytes) in &payload {
        let blob = api.post(
            &format!("/repos/{target}/git/blobs"),
            json!({
                "content": base64::engine::general_purpose::STANDARD.encode(bytes),
                "encoding": "base64",
            }),
        )?;
        let sha = sha_of(&blob, "sha")?;
        let path = format!("{prefix}{relative}");
        entries.push(json!({"path": path, "mode": "100644", "type": "blob", "sha": sha}));
        local_paths.insert(path);
    }
    if !truncated {
        for path in remote_paths.difference(&local_paths) {
            entries.push(json!({"path": path, "mode": "100644", "type": "blob", "sha": null}));
        }
    }
    let tree = api.post(
        &format!("/repos/{target}/git/trees"),
        json!({"base_tree": base_tree, "tree": entries}),
    )?;
    let tree_sha = sha_of(&tree, "sha")?;
    let identity = json!({"name": login, "email": format!("{login}@users.noreply.github.com")});
    let commit = api.post(
        &format!("/repos/{target}/git/commits"),
        json!({
            "message": format!("sync: 发布技能 {skill}"),
            "tree": tree_sha,
            "parents": [base_commit],
            "author": identity,
            "committer": identity,
        }),
    )?;
    let commit_sha = sha_of(&commit, "sha")?;
    if can_push {
        api.call(
            "PATCH",
            &format!("/repos/{owner}/{repo}/git/refs/heads/{default_branch}"),
            Some(json!({"sha": commit_sha, "force": false})),
        )?;
        return Ok(PublishResult {
            url: format!("https://github.com/{owner}/{repo}/commit/{commit_sha}"),
            direct: true,
        });
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let branch = format!("market/{skill}-{stamp}");
    api.post(
        &format!("/repos/{target}/git/refs"),
        json!({"ref": format!("refs/heads/{branch}"), "sha": commit_sha}),
    )?;
    let pr = api.post(
        &format!("/repos/{owner}/{repo}/pulls"),
        json!({
            "title": format!("{}技能 {skill}", if has_remote { "更新" } else { "新增" }),
            "head": format!("{login}:{branch}"),
            "base": default_branch,
            "body": format!(
                "由 Skill Manager 发布，包含 {} 个文件。合并后会自动更新市场索引。",
                payload.len()
            ),
        }),
    )?;
    let url = pr["html_url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AppError::Msg("GitHub 没有返回 PR 链接".into()))?;
    Ok(PublishResult { url, direct: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn commit(dir: &Path, message: &str) {
        for args in [
            vec!["add", "-A"],
            vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", message],
        ] {
            let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[test]
    fn normalizes_github_repo_inputs() {
        let expected = (
            "https://github.com/a/skill-market".to_string(),
            "a".to_string(),
            "skill-market".to_string(),
        );
        assert_eq!(normalize_repo("a/skill-market").unwrap(), expected);
        assert_eq!(
            normalize_repo("https://github.com/a/skill-market.git/").unwrap(),
            expected
        );
        assert!(normalize_repo("ext::sh").is_err());
        assert!(normalize_repo("https://gitlab.com/a/b").is_err());
        assert!(normalize_repo("https://token@github.com/a/b").is_err());
        assert!(normalize_repo("a/b/c").is_err());
        assert!(normalize_repo("a/..").is_err());
    }

    #[test]
    fn index_filters_unsafe_entries() {
        let skills = parse_index(
            r##"{"skills":[
                {"name":"alpha","description":"A","author":"u","skillMd":"# A","files":["SKILL.md"]},
                {"name":"../escape"},
                {"name":"beta/gamma"},
                {"name":"alpha","description":"dup"}
            ]}"##,
        )
        .unwrap();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "alpha");
        assert_eq!(skills[0].skill_md, "# A");
    }

    #[test]
    fn installs_from_market_repo_and_tracks_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("market");
        fs::create_dir_all(repo.join("skills/alpha/ref")).unwrap();
        fs::write(repo.join("skills/alpha/SKILL.md"), "v1").unwrap();
        fs::write(repo.join("skills/alpha/ref/a.md"), "a").unwrap();
        fs::write(repo.join("index.json"), r#"{"skills":[{"name":"alpha"}]}"#).unwrap();
        let out = Command::new("git").args(["init", "-q"]).arg(&repo).output().unwrap();
        assert!(out.status.success());
        commit(&repo, "v1");
        let url = format!("file:///{}", repo.to_string_lossy().replace('\\', "/"));

        let root = tmp.path().join("central");
        install_from(&root, &url, "alpha").unwrap();
        let source = upstream::read_source(&root.join("alpha")).unwrap();
        assert_eq!(source.subdir, "skills/alpha");
        assert!(source.files.contains_key("SKILL.md"));
        assert!(root.join("alpha").join(upstream::SOURCE_FILE).is_file());
        assert!(!source.files.contains_key(upstream::SOURCE_FILE));
        assert!(install_from(&root, &url, "alpha").is_err());
        assert!(install_from(&root, &url, "../alpha").is_err());
        assert!(install_from(&root, &url, "missing").is_err());
        assert!(upstream::check_updates(&root).updates.is_empty());

        fs::write(repo.join("skills/alpha/SKILL.md"), "v2").unwrap();
        commit(&repo, "v2");
        assert_eq!(upstream::check_updates(&root).updates.len(), 1);
        upstream::update_skill(&root, "alpha").unwrap();
        assert_eq!(fs::read_to_string(root.join("alpha/SKILL.md")).unwrap(), "v2");
    }
}

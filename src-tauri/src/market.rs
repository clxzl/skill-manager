use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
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
    pub publisher: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub skill_md: String,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Publisher {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub login: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketAccount {
    pub provider: String,
    pub login: Option<String>,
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

const GITHUB_HOST: &str = "https://github.com";
const GITEE_HOST: &str = "https://gitee.com";

/// 规范化市场地址为 https://github.com/owner/repo 或 https://gitee.com/owner/repo，返回（地址, owner, repo）
pub fn normalize_repo(input: &str) -> Result<(String, String, String), AppError> {
    let trimmed = input.trim().trim_end_matches('/');
    let (host, rest) = if let Some(rest) = trimmed.strip_prefix("https://github.com/") {
        (GITHUB_HOST, rest)
    } else if let Some(rest) = trimmed.strip_prefix("https://gitee.com/") {
        (GITEE_HOST, rest)
    } else if !trimmed.contains("://")
        && !trimmed.contains('@')
        && !trimmed.chars().any(char::is_whitespace)
    {
        (GITHUB_HOST, trimmed)
    } else {
        return Err(AppError::Msg(
            "市场仅支持 GitHub / Gitee 仓库：owner/repo、https://github.com/owner/repo 或 https://gitee.com/owner/repo".into(),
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
            "市场地址无效，应为 owner/repo 或 GitHub / Gitee 仓库链接".into(),
        ));
    }
    Ok((format!("{host}/{owner}/{repo}"), owner.to_string(), repo.to_string()))
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

fn is_yaml_block_marker(value: &str) -> bool {
    matches!(
        value.trim(),
        "|" | ">" | "|-" | ">-" | "|+" | ">+"
    )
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
            // 兼容旧索引：description 可能被解析成 YAML 块标量符号（| / >），从 SKILL.md 重新提取
            let (derived_desc, derived_category, _) = describe_skill(&skill.skill_md);
            let description = if skill.description.trim().is_empty()
                || is_yaml_block_marker(&skill.description)
            {
                derived_desc
            } else {
                normalize_whitespace(&skill.description)
            };
            let category = if skill.category.trim().is_empty() {
                derived_category
            } else {
                normalize_whitespace(&skill.category)
            };
            skill.description = truncate_chars(&description, 400);
            skill.category = truncate_chars(&category, 60);
            skill.author = truncate_chars(&normalize_whitespace(&skill.author), 80);
            skill.publisher = truncate_chars(skill.publisher.trim(), 80);
            let provider = skill.provider.trim().to_lowercase();
            skill.provider = truncate_chars(&provider, 20);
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

enum FetchError {
    Status(u16),
    Transport(String),
    TooLarge,
    Io(String),
}

fn fetch_text(agent: &ureq::Agent, url: &str) -> Result<String, FetchError> {
    match agent.get(url).call() {
        Ok(resp) => {
            let mut text = String::new();
            resp.into_reader()
                .take(MAX_INDEX_BYTES + 1)
                .read_to_string(&mut text)
                .map_err(|error| FetchError::Io(format!("读取市场索引失败：{error}")))?;
            if text.len() as u64 > MAX_INDEX_BYTES {
                return Err(FetchError::TooLarge);
            }
            Ok(text)
        }
        Err(ureq::Error::Status(code, _)) => Err(FetchError::Status(code)),
        Err(ureq::Error::Transport(error)) => Err(FetchError::Transport(error.to_string())),
    }
}

const GITEE_AUTH_HINT: &str =
    "请先在「设置 › OAuth 登录」登录 Gitee，或在「同步」页连接 Gitee 仓库并保存访问令牌";

fn valid_gitee_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 120
        && !branch.contains("..")
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

fn fetch_text_with_token(
    agent: &ureq::Agent,
    url: &str,
    token: &str,
) -> Result<String, FetchError> {
    let response = agent
        .get(url)
        .set("Authorization", &format!("token {token}"))
        .set("Accept", "application/json")
        .set("User-Agent", "Skill-Manager")
        .call();
    match response {
        Ok(resp) => {
            let mut text = String::new();
            resp.into_reader()
                .take(MAX_INDEX_BYTES + 1)
                .read_to_string(&mut text)
                .map_err(|error| FetchError::Io(format!("读取市场索引失败：{error}")))?;
            if text.len() as u64 > MAX_INDEX_BYTES {
                return Err(FetchError::TooLarge);
            }
            Ok(text)
        }
        Err(ureq::Error::Status(code, _)) => Err(FetchError::Status(code)),
        Err(ureq::Error::Transport(error)) => Err(FetchError::Transport(error.to_string())),
    }
}

fn decode_gitee_content(value: &Value) -> Result<String, AppError> {
    let content = value["content"]
        .as_str()
        .ok_or_else(|| AppError::Msg("Gitee 返回的市场索引缺少内容".into()))?;
    let cleaned: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .map_err(|error| AppError::Msg(format!("Gitee 索引解码失败：{error}")))?;
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return Err(AppError::Msg("市场索引过大".into()));
    }
    String::from_utf8(bytes).map_err(|_| AppError::Msg("Gitee 索引不是有效的 UTF-8 文本".into()))
}

fn fetch_gitee_index_with_token(
    agent: &ureq::Agent,
    owner: &str,
    name: &str,
    token: &str,
) -> Result<String, AppError> {
    let base = format!("https://gitee.com/api/v5/repos/{owner}/{name}");
    let info = match fetch_text_with_token(agent, &base, token) {
        Ok(text) => text,
        Err(FetchError::Status(code @ (401 | 403))) => {
            return Err(AppError::Msg(format!(
                "访问 Gitee 市场仓库失败（HTTP {code}）：Gitee 凭据无效或没有该仓库权限，请刷新 Gitee 令牌或重新登录后重试"
            )));
        }
        Err(FetchError::Status(404)) => {
            return Err(AppError::Msg(
                "无法访问 Gitee 市场仓库：仓库不存在，或当前 Gitee 账号没有访问权限（HTTP 404）"
                    .into(),
            ));
        }
        Err(FetchError::Status(code)) => {
            return Err(AppError::Msg(format!("读取 Gitee 仓库信息失败：HTTP {code}")));
        }
        Err(FetchError::Transport(error)) => {
            return Err(AppError::Msg(format!("无法连接 Gitee：{error}")));
        }
        Err(FetchError::TooLarge) => return Err(AppError::Msg("市场索引过大".into())),
        Err(FetchError::Io(error)) => return Err(AppError::Msg(error)),
    };
    let branch = serde_json::from_str::<Value>(&info)
        .ok()
        .and_then(|value| value["default_branch"].as_str().map(str::to_string))
        .filter(|branch| valid_gitee_branch(branch))
        .unwrap_or_else(|| INDEX_BRANCH.to_string());
    let url = format!("{base}/contents/index.json?ref={branch}");
    let body = match fetch_text_with_token(agent, &url, token) {
        Ok(text) => text,
        Err(FetchError::Status(404)) => {
            return Err(AppError::Msg(
                "市场仓库还没有 index.json，请先在「技能库」中发布技能，或按市场模板推送初始内容"
                    .into(),
            ));
        }
        Err(FetchError::Status(code @ (401 | 403))) => {
            return Err(AppError::Msg(format!(
                "读取 Gitee 市场索引失败（HTTP {code}）：当前 Gitee 账号没有该仓库权限，请刷新令牌或重新登录"
            )));
        }
        Err(FetchError::Status(code)) => {
            return Err(AppError::Msg(format!("读取 Gitee 市场索引失败：HTTP {code}")));
        }
        Err(FetchError::Transport(error)) => {
            return Err(AppError::Msg(format!("无法连接 Gitee：{error}")));
        }
        Err(FetchError::TooLarge) => return Err(AppError::Msg("市场索引过大".into())),
        Err(FetchError::Io(error)) => return Err(AppError::Msg(error)),
    };
    let value: Value = serde_json::from_str(&body)
        .map_err(|error| AppError::Msg(format!("Gitee 返回的索引格式无效：{error}")))?;
    decode_gitee_content(&value)
}

fn gitee_access_error(error: AppError) -> AppError {
    let text = error.to_string();
    if text.contains("could not read Username")
        || text.contains("terminal prompts disabled")
        || text.contains("Authentication failed")
        || text.contains("403")
        || text.contains("401")
    {
        AppError::Msg(format!(
            "无法访问 Gitee 市场仓库：需要登录或没有访问权限。{GITEE_AUTH_HINT}"
        ))
    } else {
        error
    }
}

fn fetch_gitee_index_by_clone(repo: &str) -> Result<String, AppError> {
    let clone = upstream::clone_shallow(repo).map_err(gitee_access_error)?;
    let result = (|| {
        let path = clone.join("index.json");
        let meta = fs::metadata(&path).map_err(|_| {
            AppError::Msg(
                "市场仓库还没有 index.json，请先在「技能库」中发布技能，或按市场模板推送初始内容".into(),
            )
        })?;
        if meta.len() > MAX_INDEX_BYTES {
            return Err(AppError::Msg("市场索引过大".into()));
        }
        fs::read_to_string(&path)
            .map_err(|error| AppError::Msg(format!("读取市场索引失败：{error}")))
    })();
    let _ = fs::remove_dir_all(&clone);
    result
}

/// Gitee 公开仓库先走 raw 快速读取；受限仓库用已保存的 Gitee 令牌走 OpenAPI；
/// API 令牌无效时回退到 Git 浅克隆（复用系统凭据管理器里已登录的 Gitee 账号）
fn fetch_gitee_index(repo: &str, owner: &str, name: &str) -> Result<String, AppError> {
    let agent = http_agent();
    let mut denied = None;
    for branch in [INDEX_BRANCH, "master"] {
        let url = format!("https://gitee.com/{owner}/{name}/raw/{branch}/index.json");
        match fetch_text(&agent, &url) {
            Ok(text) => return Ok(text),
            Err(FetchError::Status(404)) => {}
            Err(FetchError::Status(code @ (401 | 403))) => {
                denied = Some(code);
                break;
            }
            Err(FetchError::Status(code)) => {
                return Err(AppError::Msg(format!("读取 Gitee 市场索引失败：HTTP {code}")));
            }
            Err(FetchError::Transport(error)) => {
                return Err(AppError::Msg(format!("无法连接 Gitee：{error}")));
            }
            Err(FetchError::TooLarge) => return Err(AppError::Msg("市场索引过大".into())),
            Err(FetchError::Io(error)) => return Err(AppError::Msg(error)),
        }
    }
    let mut tokens = Vec::new();
    if let Some(token) = sync::gitee_token() {
        tokens.push(token);
    }
    if let Some(token) = crate::oauth::gitee_access_token()
        && !tokens.contains(&token)
    {
        tokens.push(token);
    }
    let mut last_error = None;
    for token in tokens {
        match fetch_gitee_index_with_token(&agent, owner, name, &token) {
            Ok(text) => return Ok(text),
            Err(error) => last_error = Some(error),
        }
    }
    match fetch_gitee_index_by_clone(repo) {
        Ok(text) => Ok(text),
        Err(clone_error) => {
            if let Some(error) = last_error {
                return Err(error);
            }
            if let Some(code) = denied {
                return Err(AppError::Msg(format!(
                    "无法访问 Gitee 市场仓库（HTTP {code}）：仓库可能需要登录或没有访问权限。{GITEE_AUTH_HINT}"
                )));
            }
            Err(clone_error)
        }
    }
}

pub fn catalog(repo_input: &str) -> Result<MarketCatalog, AppError> {
    let (repo, owner, name) = normalize_repo(repo_input)?;
    let text = if repo.starts_with(GITEE_HOST) {
        fetch_gitee_index(&repo, &owner, &name)?
    } else {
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
        text
    };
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
    let clone = upstream::clone_shallow(repo).map_err(|error| {
        if repo.starts_with(GITEE_HOST) {
            gitee_access_error(error)
        } else {
            error
        }
    })?;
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

fn git_command() -> Command {
    let mut command = Command::new("git");
    command
        .args(["-c", "credential.helper=", "-c", "credential.helper=manager"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn git_output(dir: &Path, args: &[&str]) -> Result<Output, AppError> {
    git_command()
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| AppError::Msg("未找到 Git，请先安装 Git for Windows".into()))
}

fn git_last_line(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("Git 命令失败")
        .to_string()
}

fn git_run(dir: &Path, args: &[&str]) -> Result<String, AppError> {
    let out = git_output(dir, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(AppError::Msg(git_last_line(&out)))
    }
}

fn git_identity(root: &Path) -> (String, String) {
    let name = git_run(root, &["config", "user.name"])
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Skill Manager".into());
    let email = git_run(root, &["config", "user.email"])
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "skill-manager@localhost".into());
    (name, email)
}

fn take_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn yaml_unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let inner = &value[1..value.len() - 1];
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        return out;
    }
    value.to_string()
}

/// 解析 frontmatter 文本字段，支持 YAML 块标量（| / >）、引号与多行续写
fn frontmatter_field(head: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    let lines: Vec<&str> = head.split('\n').collect();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with(&prefix) {
            continue;
        }
        let raw = trimmed[prefix.len()..].trim();
        if is_yaml_block_marker(raw) {
            let folded = raw.starts_with('>');
            let mut block: Vec<&str> = Vec::new();
            let mut indent: Option<usize> = None;
            for next in lines.iter().skip(index + 1) {
                if next.trim().is_empty() {
                    if indent.is_some() {
                        block.push("");
                    }
                    continue;
                }
                let current = next.len() - next.trim_start().len();
                if current == 0 {
                    break;
                }
                let base = *indent.get_or_insert(current);
                if current < base {
                    break;
                }
                block.push(&next[base..]);
            }
            while block.last().is_some_and(|line| line.is_empty()) {
                block.pop();
            }
            let value = if folded {
                let mut out = String::new();
                for line in block {
                    if line.trim().is_empty() {
                        out.push('\n');
                    } else {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push(' ');
                        }
                        out.push_str(line.trim());
                    }
                }
                out
            } else {
                block.join("\n")
            };
            return value.trim().to_string();
        }
        if raw.is_empty() {
            let mut parts: Vec<&str> = Vec::new();
            for next in lines.iter().skip(index + 1) {
                if next.trim().is_empty() {
                    continue;
                }
                if next.starts_with(' ') || next.starts_with('\t') {
                    parts.push(next.trim());
                } else {
                    break;
                }
            }
            return parts.join(" ").trim().to_string();
        }
        let quote = raw.chars().next().unwrap_or_default();
        if (quote == '"' || quote == '\'') && !(raw.len() >= 2 && raw.ends_with(quote)) {
            let mut joined = raw.to_string();
            for next in lines.iter().skip(index + 1) {
                let part = next.trim();
                if part.is_empty() {
                    continue;
                }
                joined.push(' ');
                joined.push_str(part);
                if part.ends_with(quote) {
                    break;
                }
            }
            return yaml_unquote(&joined);
        }
        let mut value = yaml_unquote(raw);
        for next in lines.iter().skip(index + 1) {
            if next.trim().is_empty() {
                continue;
            }
            if next.starts_with(' ') || next.starts_with('\t') {
                value.push(' ');
                value.push_str(next.trim());
            } else {
                break;
            }
        }
        return value;
    }
    String::new()
}

fn describe_skill(text: &str) -> (String, String, String) {
    let cleaned = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = cleaned.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let (head, body) = if lines.first().map(|line| line.trim()) == Some("---") {
        match lines.iter().skip(1).position(|line| line.trim() == "---") {
            Some(index) => {
                let end = index + 1;
                (lines[1..end].join("\n"), lines[end + 1..].to_vec())
            }
            None => (String::new(), lines),
        }
    } else {
        (String::new(), lines)
    };
    let category = normalize_whitespace(&frontmatter_field(&head, "category"));
    let author = normalize_whitespace(&frontmatter_field(&head, "author"));
    let mut description = normalize_whitespace(&frontmatter_field(&head, "description"));
    if description.is_empty() || is_yaml_block_marker(&description) {
        let fallback = body
            .iter()
            .map(|line| line.trim())
            .find(|line| {
                !line.is_empty()
                    && !line.starts_with('#')
                    && !line.starts_with("```")
                    && !line.starts_with("~~~")
                    && !line.starts_with("---")
            })
            .unwrap_or("");
        description = normalize_whitespace(fallback);
    }
    (description, category, author)
}

const INDEX_SKIP: [&str; 5] = [
    ".git",
    ".skill-source.json",
    upstream::MARKET_META_FILE,
    ".DS_Store",
    "Thumbs.db",
];

fn sanitize_publisher(publisher: &Publisher) -> Publisher {
    let provider = publisher.provider.trim().to_lowercase();
    Publisher {
        provider: truncate_chars(&provider, 20),
        login: truncate_chars(publisher.login.trim(), 80),
    }
}

fn publisher_bytes(publisher: &Publisher) -> Result<Vec<u8>, AppError> {
    let mut raw = serde_json::to_string_pretty(publisher)?;
    raw.push('\n');
    Ok(raw.into_bytes())
}

fn read_publisher(dir: &Path) -> Option<Publisher> {
    let raw = fs::read_to_string(dir.join(upstream::MARKET_META_FILE)).ok()?;
    let publisher: Publisher = serde_json::from_str(&raw).ok()?;
    let publisher = sanitize_publisher(&publisher);
    (!publisher.login.is_empty()).then_some(publisher)
}

fn write_publisher(dir: &Path, publisher: &Publisher) -> Result<(), AppError> {
    fs::write(
        dir.join(upstream::MARKET_META_FILE),
        publisher_bytes(publisher)?,
    )?;
    Ok(())
}

fn publisher_from_index(repo_dir: &Path, skill: &str) -> Option<Publisher> {
    let raw = fs::read_to_string(repo_dir.join("index.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let item = value["skills"]
        .as_array()?
        .iter()
        .find(|item| item["name"].as_str() == Some(skill))?;
    let publisher = sanitize_publisher(&Publisher {
        provider: item["provider"].as_str().unwrap_or("").to_string(),
        login: item["publisher"].as_str().unwrap_or("").to_string(),
    });
    (!publisher.login.is_empty()).then_some(publisher)
}

fn ensure_publisher(
    existing: Option<Publisher>,
    current: &Publisher,
    action: &str,
) -> Result<(), AppError> {
    if let Some(owner) = existing {
        let same_provider = owner.provider.eq_ignore_ascii_case(&current.provider);
        let same_login = owner.login.eq_ignore_ascii_case(&current.login);
        if !same_provider || !same_login {
            return Err(AppError::Msg(format!(
                "该技能由 {} 账号 @{} 发布，当前账号 @{} 无权{}",
                owner.provider, owner.login, current.login, action
            )));
        }
    }
    Ok(())
}

fn collect_market_files(
    base: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), AppError> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|error| AppError::Msg(format!("读取市场目录失败：{error}")))?
        .flatten()
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let file_name = entry.file_name();
        if INDEX_SKIP.contains(&file_name.to_string_lossy().as_ref()) {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|error| AppError::Msg(format!("读取市场文件失败：{error}")))?;
        let path = entry.path();
        if kind.is_symlink() {
            return Err(AppError::Msg(format!(
                "市场仓库不允许符号链接：{}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )));
        }
        if kind.is_dir() {
            collect_market_files(base, &path, out)?;
        } else if kind.is_file() {
            let relative = path
                .strip_prefix(base)
                .map(|item| item.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push((relative, path));
        }
    }
    Ok(())
}

/// 按 market-template/scripts/build-index.mjs 的规则重建市场索引
fn build_market_index(repo_dir: &Path, fallback_author: &str) -> Result<(), AppError> {
    // 浅克隆里 git log 无法按路径追溯历史，且可能把所有无 author 的技能误判成最近提交者；
    // 改用旧索引保留下来的作者/发布者信息，新技能则回退到发布者账号。
    let previous: BTreeMap<String, MarketSkill> = fs::read_to_string(repo_dir.join("index.json"))
        .ok()
        .and_then(|raw| parse_index(&raw).ok())
        .map(|items| items.into_iter().map(|item| (item.name.clone(), item)).collect())
        .unwrap_or_default();
    let skills_dir = repo_dir.join("skills");
    let mut skills = Vec::new();
    if skills_dir.is_dir() {
        let mut dirs: Vec<_> = fs::read_dir(&skills_dir)
            .map_err(|error| AppError::Msg(format!("读取市场技能目录失败：{error}")))?
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
            .collect();
        dirs.sort_by_key(|entry| entry.file_name());
        for entry in dirs {
            let name = entry.file_name().to_string_lossy().into_owned();
            let dir = entry.path();
            if !dir.join("SKILL.md").is_file() {
                return Err(AppError::Msg(format!("skills/{name} 缺少 SKILL.md")));
            }
            let mut files = Vec::new();
            collect_market_files(&dir, &dir, &mut files)?;
            files.sort_by(|a, b| a.0.cmp(&b.0));
            if files.len() > MAX_FILES {
                return Err(AppError::Msg(format!(
                    "{name} 文件数超过 {MAX_FILES} 个上限"
                )));
            }
            let mut total = 0u64;
            for (_, path) in &files {
                total += fs::metadata(path)
                    .map_err(|error| AppError::Msg(format!("读取 {name} 文件信息失败：{error}")))?
                    .len();
            }
            if total > MAX_TOTAL_BYTES {
                return Err(AppError::Msg(format!("{name} 总大小超过 5 MB 上限")));
            }
            let text = fs::read_to_string(dir.join("SKILL.md"))
                .map_err(|error| AppError::Msg(format!("读取 {name}/SKILL.md 失败：{error}")))?;
            let (description, category, mut author) = describe_skill(&text);
            let prev = previous.get(&name);
            let publisher = read_publisher(&dir).or_else(|| {
                let prev = prev?;
                let publisher = sanitize_publisher(&Publisher {
                    provider: prev.provider.clone(),
                    login: prev.publisher.clone(),
                });
                (!publisher.login.is_empty()).then_some(publisher)
            });
            if author.is_empty()
                && let Some(prev_author) = prev
                    .map(|item| item.author.trim())
                    .filter(|value| !value.is_empty())
            {
                author = prev_author.to_string();
            }
            if author.is_empty()
                && let Some(publisher) = publisher.as_ref()
            {
                author = publisher.login.clone();
            }
            if author.is_empty() {
                author = fallback_author.to_string();
            }
            skills.push(MarketSkill {
                name,
                description: take_chars(&description, 400),
                category: take_chars(&category, 60),
                author: take_chars(&author, 80),
                publisher: publisher
                    .as_ref()
                    .map(|item| take_chars(&item.login, 80))
                    .unwrap_or_default(),
                provider: publisher
                    .as_ref()
                    .map(|item| take_chars(&item.provider, 20))
                    .unwrap_or_default(),
                skill_md: take_chars(&text, MAX_SKILL_MD_CHARS),
                files: files.into_iter().map(|(relative, _)| relative).collect(),
            });
        }
    }
    let index = json!({ "skills": skills });
    let mut raw = serde_json::to_string_pretty(&index)?;
    raw.push('\n');
    fs::write(repo_dir.join("index.json"), raw)?;
    Ok(())
}

fn gitee_push_error(output: &Output) -> AppError {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = git_last_line(output);
    if stderr.contains("non-fast-forward") || stderr.contains("fetch first") || stderr.contains("rejected") {
        AppError::Msg(format!(
            "推送失败：市场仓库有新的提交，请稍后重新发布（{line}）"
        ))
    } else if stderr.contains("Authentication failed")
        || stderr.contains("could not read Username")
        || stderr.contains("terminal prompts disabled")
        || stderr.contains("403")
        || stderr.contains("404")
    {
        AppError::Msg(format!(
            "推送 Gitee 市场失败：请确认系统凭据管理器里的 gitee.com 账号有该仓库的推送权限（{line}）"
        ))
    } else {
        AppError::Msg(format!("推送 Gitee 市场失败：{line}"))
    }
}

fn gitee_identity() -> Result<Publisher, AppError> {
    let credential = sync::credential_fill("https://gitee.com").ok();
    if let Some(cred) = credential.as_ref() {
        let token = cred.password.trim();
        if !token.is_empty() {
            let response = http_agent()
                .get("https://gitee.com/api/v5/user")
                .set("Authorization", &format!("token {token}"))
                .set("Accept", "application/json")
                .set("User-Agent", "Skill-Manager")
                .call();
            if let Ok(resp) = response
                && let Ok(value) = serde_json::from_str::<Value>(
                    &resp.into_string().unwrap_or_default(),
                )
                && let Some(login) = value["login"]
                    .as_str()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
            {
                return Ok(Publisher {
                    provider: "gitee".into(),
                    login: login.to_string(),
                });
            }
        }
    }
    if let Some(login) = crate::oauth::stored_login("gitee") {
        return Ok(Publisher {
            provider: "gitee".into(),
            login,
        });
    }
    if let Some(cred) = credential {
        let username = cred.username.trim();
        if !username.is_empty() && username != "oauth2" {
            return Ok(Publisher {
                provider: "gitee".into(),
                login: username.to_string(),
            });
        }
    }
    Err(AppError::Msg(
        "无法识别当前 Gitee 账号，请先在「设置 › OAuth 登录」登录 Gitee，或连接 Gitee 同步仓库".into(),
    ))
}

fn github_login(api: &GitHub) -> Result<String, AppError> {
    let user = api.call("GET", "/user", None)?;
    let login = user["login"].as_str().unwrap_or_default().trim().to_string();
    if login.is_empty() {
        return Err(AppError::Msg(
            "无法读取 GitHub 账号信息，请检查访问令牌".into(),
        ));
    }
    Ok(login)
}

fn github_identity() -> Result<Publisher, AppError> {
    let api = GitHub::new(&sync::github_token()?);
    Ok(Publisher {
        provider: "github".into(),
        login: github_login(&api)?,
    })
}

/// 当前市场仓库对应的登录账号（用于前端判断撤回发布等权限）
pub fn account(repo_input: &str) -> MarketAccount {
    let provider = match normalize_repo(repo_input) {
        Ok((repo, _, _)) if repo.starts_with(GITEE_HOST) => "gitee",
        _ => "github",
    };
    let identity = if provider == "gitee" {
        gitee_identity()
    } else {
        github_identity()
    };
    MarketAccount {
        provider: provider.to_string(),
        login: identity.ok().map(|item| item.login),
    }
}

fn decode_github_blob(value: &Value) -> Option<String> {
    let content = value["content"].as_str()?;
    let compact: String = content.chars().filter(|ch| !ch.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(compact)
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn commit_and_push_gitee(
    repo_dir: &Path,
    root: &Path,
    message: &str,
    no_change: &str,
) -> Result<String, AppError> {
    let (name, email) = git_identity(root);
    git_run(repo_dir, &["add", "-A"])?;
    let status = git_output(repo_dir, &["diff", "--cached", "--quiet"])?;
    if status.status.code() == Some(0) {
        return Err(AppError::Msg(no_change.into()));
    }
    git_run(
        repo_dir,
        &[
            "-c",
            &format!("user.name={name}"),
            "-c",
            &format!("user.email={email}"),
            "commit",
            "-qm",
            message,
        ],
    )?;
    let branch = git_run(repo_dir, &["symbolic-ref", "--short", "HEAD"])
        .map(|value| value.trim().to_string())
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "main".into());
    let push = git_output(
        repo_dir,
        &["push", "--quiet", "origin", &format!("HEAD:refs/heads/{branch}")],
    )?;
    if !push.status.success() {
        return Err(gitee_push_error(&push));
    }
    Ok(git_run(repo_dir, &["rev-parse", "HEAD"])?.trim().to_string())
}

/// 发布前检查：本地副本基于的远端版本是否已被别人更新
fn ensure_publish_fresh(
    dir: &Path,
    repo_url: &str,
    skill: &str,
    remote_files: &BTreeMap<String, String>,
) -> Result<(), AppError> {
    if remote_files.is_empty() {
        return Ok(());
    }
    let Some(source) = upstream::read_source(dir) else {
        return Ok(());
    };
    let subdir = format!("skills/{skill}");
    if source.repo != repo_url || source.subdir != subdir || source.files.is_empty() {
        return Ok(());
    }
    if source.files == *remote_files {
        return Ok(());
    }
    let local_files = upstream::hash_files(dir).unwrap_or_default();
    if local_files == *remote_files {
        return Ok(());
    }
    Err(AppError::Msg(format!(
        "市场仓库中的技能 {skill} 已有新版本，请先在「技能库」中合并或更新远端改动后再发布"
    )))
}

/// 发布成功后把本地技能记录的来源版本更新为刚发布的提交，避免自己立即被提示有更新
fn record_publish_source(dir: &Path, repo_url: &str, skill: &str, commit: &str) {
    if !dir.is_dir() {
        return;
    }
    let subdir = format!("skills/{skill}");
    if let Some(existing) = upstream::read_source(dir)
        && (existing.repo != repo_url || existing.subdir != subdir)
    {
        return;
    }
    let Ok(files) = upstream::hash_files(dir) else {
        return;
    };
    let source = upstream::SkillSource {
        repo: repo_url.to_string(),
        subdir,
        commit: commit.to_string(),
        files,
    };
    let _ = upstream::write_source(dir, &source);
}

/// Gitee 市场通过 Git 直接提交默认分支，并重建 index.json（Gitee 上不运行 GitHub Action）
fn publish_gitee(
    root: &Path,
    skill: &str,
    repo_url: &str,
    owner: &str,
    repo: &str,
    payload: &[(String, Vec<u8>)],
    publisher: &Publisher,
) -> Result<PublishResult, AppError> {
    let clone = upstream::clone_shallow(repo_url).map_err(gitee_access_error)?;
    let result = (|| -> Result<PublishResult, AppError> {
        let dir = clone.join("skills").join(skill);
        let local_dir = root.join(skill);
        let mut exists = false;
        let mut existing_publisher = None;
        if let Ok(meta) = fs::symlink_metadata(&dir) {
            exists = true;
            let real_dir = meta.is_dir() && !meta.file_type().is_symlink();
            existing_publisher = if real_dir {
                read_publisher(&dir)
            } else {
                None
            }
            .or_else(|| publisher_from_index(&clone, skill));
            if real_dir {
                let remote_files = upstream::hash_files(&dir)?;
                ensure_publish_fresh(&local_dir, repo_url, skill, &remote_files)?;
            }
            if real_dir {
                fs::remove_dir_all(&dir)?;
            } else {
                fs::remove_file(&dir)?;
            }
        }
        for (relative, bytes) in payload {
            let path = dir.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, bytes)?;
        }
        // 同仓库协作者都可以更新技能，保留首次发布者用于展示与撤回权限
        let effective_publisher = existing_publisher.unwrap_or_else(|| publisher.clone());
        write_publisher(&dir, &effective_publisher)?;
        let (name, _) = git_identity(root);
        build_market_index(&clone, &name)?;
        let message = if exists {
            format!("sync: 更新技能 {skill}")
        } else {
            format!("sync: 发布技能 {skill}")
        };
        let sha = commit_and_push_gitee(
            &clone,
            root,
            &message,
            "技能内容与市场仓库相同，无需发布",
        )?;
        record_publish_source(&local_dir, repo_url, skill, &sha);
        Ok(PublishResult {
            url: format!("{GITEE_HOST}/{owner}/{repo}/commit/{sha}"),
            direct: true,
        })
    })();
    let _ = fs::remove_dir_all(&clone);
    result
}

fn withdraw_gitee(
    root: &Path,
    skill: &str,
    repo_url: &str,
    owner: &str,
    repo: &str,
    publisher: &Publisher,
) -> Result<PublishResult, AppError> {
    let clone = upstream::clone_shallow(repo_url).map_err(gitee_access_error)?;
    let result = (|| -> Result<PublishResult, AppError> {
        let dir = clone.join("skills").join(skill);
        let meta = fs::symlink_metadata(&dir)
            .map_err(|_| AppError::Msg(format!("技能市场中不存在技能：{skill}")))?;
        let is_real_dir = meta.is_dir() && !meta.file_type().is_symlink();
        let existing = if is_real_dir {
            read_publisher(&dir)
        } else {
            None
        }
        .or_else(|| publisher_from_index(&clone, skill));
        ensure_publisher(existing, publisher, "撤回发布")?;
        if is_real_dir {
            fs::remove_dir_all(&dir)?;
        } else {
            fs::remove_file(&dir)?;
        }
        let (name, _) = git_identity(root);
        build_market_index(&clone, &name)?;
        let sha = commit_and_push_gitee(
            &clone,
            root,
            &format!("sync: 撤回技能 {skill}"),
            "市场中没有可撤回的技能",
        )?;
        Ok(PublishResult {
            url: format!("{GITEE_HOST}/{owner}/{repo}/commit/{sha}"),
            direct: true,
        })
    })();
    let _ = fs::remove_dir_all(&clone);
    result
}

/// 将中央库技能发布到市场：有推送权限时直接提交默认分支，否则创建 PR
pub fn publish(root: &Path, skill: &str, repo_input: &str) -> Result<PublishResult, AppError> {
    let (repo_url, owner, repo) = normalize_repo(repo_input)?;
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
    if repo_url.starts_with(GITEE_HOST) {
        let publisher = gitee_identity()?;
        return publish_gitee(root, skill, &repo_url, &owner, &repo, &payload, &publisher);
    }

    let api = GitHub::new(&sync::github_token()?);
    let info = api.call("GET", &format!("/repos/{owner}/{repo}"), None)?;
    let default_branch = info["default_branch"].as_str().unwrap_or("main").to_string();
    let can_push = info["permissions"]["push"].as_bool().unwrap_or(false);
    let login = github_login(&api)?;
    let publisher = Publisher {
        provider: "github".into(),
        login: login.clone(),
    };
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
    let meta_path = format!("{prefix}{}", upstream::MARKET_META_FILE);
    let mut remote_paths = BTreeSet::new();
    let mut remote_files = BTreeMap::new();
    let mut remote_meta_sha: Option<String> = None;
    for item in tree["tree"].as_array().into_iter().flatten() {
        if item["type"] == "blob"
            && let Some(path) = item["path"].as_str()
            && let Some(relative) = path.strip_prefix(&prefix)
        {
            if path == meta_path {
                remote_meta_sha = item["sha"].as_str().map(str::to_string);
            }
            let file_name = relative.rsplit('/').next().unwrap_or(relative);
            if file_name != upstream::SOURCE_FILE
                && file_name != upstream::MARKET_META_FILE
                && let Some(sha) = item["sha"].as_str()
            {
                remote_files.insert(relative.to_string(), sha.to_string());
            }
            remote_paths.insert(path.to_string());
        }
    }
    ensure_publish_fresh(&dir, &repo_url, skill, &remote_files)?;
    let mut existing_publisher = None;
    if let Some(sha) = remote_meta_sha {
        let blob = api.call(
            "GET",
            &format!("/repos/{owner}/{repo}/git/blobs/{sha}"),
            None,
        )?;
        if let Some(content) = decode_github_blob(&blob)
            && let Ok(metadata) = serde_json::from_str::<Publisher>(&content)
        {
            let metadata = sanitize_publisher(&metadata);
            if !metadata.login.is_empty() {
                existing_publisher = Some(metadata);
            }
        }
    }
    // 同仓库协作者都可以更新技能，保留首次发布者用于展示与撤回权限
    let effective_publisher = existing_publisher.unwrap_or_else(|| publisher.clone());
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
    let meta_blob = api.post(
        &format!("/repos/{target}/git/blobs"),
        json!({
            "content": base64::engine::general_purpose::STANDARD.encode(publisher_bytes(&effective_publisher)?),
            "encoding": "base64",
        }),
    )?;
    let meta_sha = sha_of(&meta_blob, "sha")?;
    entries.push(json!({"path": meta_path.clone(), "mode": "100644", "type": "blob", "sha": meta_sha}));
    local_paths.insert(meta_path);

    // 同步更新 index.json，市场无需等待 GitHub Action 即可展示新版本
    let existing_index = api.call(
        "GET",
        &format!("/repos/{owner}/{repo}/contents/index.json?ref={default_branch}"),
        None,
    );
    let mut index_skills = match existing_index {
        Ok(value) => match decode_github_blob(&value) {
            Some(raw) => parse_index(&raw)
                .map_err(|error| AppError::Msg(format!("市场索引 index.json 格式无效：{error}")))?,
            None => return Err(AppError::Msg("市场索引 index.json 内容无法读取".into())),
        },
        Err(error) if error.to_string().contains("（404）") => Vec::new(),
        Err(error) => return Err(error),
    };
    let skill_md = payload
        .iter()
        .find(|(relative, _)| relative == "SKILL.md")
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default();
    let (description, category, author) = describe_skill(&skill_md);
    let author = if author.is_empty() { login.clone() } else { author };
    index_skills.retain(|item| item.name != skill);
    index_skills.push(MarketSkill {
        name: skill.to_string(),
        description: take_chars(&description, 400),
        category: take_chars(&category, 60),
        author: take_chars(&author, 80),
        publisher: take_chars(&effective_publisher.login, 80),
        provider: take_chars(&effective_publisher.provider, 20),
        skill_md: take_chars(&skill_md, MAX_SKILL_MD_CHARS),
        files: payload.iter().map(|(relative, _)| relative.clone()).collect(),
    });
    index_skills.sort_by(|a, b| a.name.cmp(&b.name));
    let mut index_raw = serde_json::to_string_pretty(&json!({ "skills": index_skills }))?;
    index_raw.push('\n');
    let index_blob = api.post(
        &format!("/repos/{target}/git/blobs"),
        json!({
            "content": base64::engine::general_purpose::STANDARD.encode(index_raw),
            "encoding": "base64",
        }),
    )?;
    let index_sha = sha_of(&index_blob, "sha")?;
    entries.push(json!({"path": "index.json", "mode": "100644", "type": "blob", "sha": index_sha}));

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
            "message": format!("sync: {}技能 {skill}", if has_remote { "更新" } else { "发布" }),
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
        record_publish_source(&dir, &repo_url, skill, &commit_sha);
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

fn withdraw_github(skill: &str, owner: &str, repo: &str) -> Result<PublishResult, AppError> {
    let api = GitHub::new(&sync::github_token()?);
    let info = api.call("GET", &format!("/repos/{owner}/{repo}"), None)?;
    let default_branch = info["default_branch"].as_str().unwrap_or("main").to_string();
    let can_push = info["permissions"]["push"].as_bool().unwrap_or(false);
    let login = github_login(&api)?;
    let publisher = Publisher {
        provider: "github".into(),
        login: login.clone(),
    };
    let target = if can_push {
        format!("{owner}/{repo}")
    } else {
        ensure_fork(&api, owner, repo, &login)?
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
    let tree = api.call(
        "GET",
        &format!("/repos/{owner}/{repo}/git/trees/{base_tree}?recursive=1"),
        None,
    )?;
    if tree["truncated"].as_bool().unwrap_or(false) {
        return Err(AppError::Msg(
            "市场仓库目录树过大，无法在应用内撤回，请在仓库中手动删除".into(),
        ));
    }
    let prefix = format!("skills/{skill}/");
    let meta_path = format!("{prefix}{}", upstream::MARKET_META_FILE);
    let mut entries = Vec::new();
    let mut meta_sha: Option<String> = None;
    for item in tree["tree"].as_array().into_iter().flatten() {
        if item["type"] != "blob" {
            continue;
        }
        let Some(path) = item["path"].as_str() else {
            continue;
        };
        if !path.starts_with(&prefix) {
            continue;
        }
        if path == meta_path {
            meta_sha = item["sha"].as_str().map(str::to_string);
        }
        entries.push(json!({"path": path, "mode": "100644", "type": "blob", "sha": null}));
    }
    if entries.is_empty() {
        return Err(AppError::Msg(format!("技能市场中不存在技能：{skill}")));
    }
    if let Some(sha) = meta_sha {
        let blob = api.call(
            "GET",
            &format!("/repos/{owner}/{repo}/git/blobs/{sha}"),
            None,
        )?;
        if let Some(content) = decode_github_blob(&blob)
            && let Ok(metadata) = serde_json::from_str::<Publisher>(&content)
        {
            let metadata = sanitize_publisher(&metadata);
            if !metadata.login.is_empty() {
                ensure_publisher(Some(metadata), &publisher, "撤回发布")?;
            }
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
            "message": format!("sync: 撤回技能 {skill}"),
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
    let branch = format!("market/remove-{skill}-{stamp}");
    api.post(
        &format!("/repos/{target}/git/refs"),
        json!({"ref": format!("refs/heads/{branch}"), "sha": commit_sha}),
    )?;
    let pr = api.post(
        &format!("/repos/{owner}/{repo}/pulls"),
        json!({
            "title": format!("撤回技能 {skill}"),
            "head": format!("{login}:{branch}"),
            "base": default_branch,
            "body": "由 Skill Manager 撤回技能，合并后会自动更新市场索引。",
        }),
    )?;
    let url = pr["html_url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AppError::Msg("GitHub 没有返回 PR 链接".into()))?;
    Ok(PublishResult { url, direct: false })
}

/// 按发布账号撤回市场技能：只有记录的发布账号可以撤回，已安装的用户不受影响
pub fn withdraw(root: &Path, skill: &str, repo_input: &str) -> Result<PublishResult, AppError> {
    if !scan::valid_name(skill) {
        return Err(AppError::Msg("无效的技能名".into()));
    }
    let (repo_url, owner, repo) = normalize_repo(repo_input)?;
    if repo_url.starts_with(GITEE_HOST) {
        let publisher = gitee_identity()?;
        return withdraw_gitee(root, skill, &repo_url, &owner, &repo, &publisher);
    }
    withdraw_github(skill, &owner, &repo)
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
    fn normalizes_gitee_repo_inputs() {
        let expected = (
            "https://gitee.com/tkxxkj/ka-skill-market".to_string(),
            "tkxxkj".to_string(),
            "ka-skill-market".to_string(),
        );
        assert_eq!(
            normalize_repo("https://gitee.com/tkxxkj/ka-skill-market.git").unwrap(),
            expected
        );
        assert_eq!(
            normalize_repo("https://gitee.com/tkxxkj/ka-skill-market/").unwrap(),
            expected
        );
        assert!(normalize_repo("https://gitee.com/tkxxkj").is_err());
        assert!(normalize_repo("https://gitee.com/a/../b").is_err());
    }

    #[test]
    fn decodes_gitee_index_content_and_checks_branches() {
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(r#"{"skills":[{"name":"alpha"}]}"#);
        let wrapped = format!("{}\n{}", &encoded[..4], &encoded[4..]);
        let value = json!({ "content": wrapped, "encoding": "base64" });
        let text = decode_gitee_content(&value).unwrap();
        assert_eq!(parse_index(&text).unwrap().len(), 1);
        assert!(decode_gitee_content(&json!({ "content": "!!!", "encoding": "base64" })).is_err());
        assert!(decode_gitee_content(&json!({ "encoding": "base64" })).is_err());

        assert!(valid_gitee_branch("main"));
        assert!(valid_gitee_branch("release/v1.0"));
        assert!(!valid_gitee_branch("../secret"));
        assert!(!valid_gitee_branch("main?x=1"));
        assert!(!valid_gitee_branch(""));
    }

    #[test]
    fn gitee_clone_auth_errors_include_login_hint() {
        let error = gitee_access_error(AppError::Msg(
            "克隆仓库失败：fatal: could not read Username for 'https://gitee.com': terminal prompts disabled"
                .into(),
        ));
        let text = error.to_string();
        assert!(text.contains("OAuth 登录"));
        assert!(text.contains("访问令牌"));

        let other = gitee_access_error(AppError::Msg("克隆仓库失败：network timeout".into()));
        assert_eq!(other.to_string(), "克隆仓库失败：network timeout");
    }

    #[test]
    fn publishes_and_builds_index_for_empty_gitee_market() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("market.git");
        let init = Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&remote)
            .output()
            .unwrap();
        assert!(init.status.success());
        let url = format!("file:///{}", remote.to_string_lossy().replace('\\', "/"));

        let root = tmp.path().join("central");
        fs::create_dir_all(&root).unwrap();
        let payload = vec![
            (
                "SKILL.md".to_string(),
                b"---\ndescription: A skill\ncategory: test\nauthor: tester\n---\n# Alpha\n".to_vec(),
            ),
            ("ref/a.md".to_string(), b"a".to_vec()),
        ];
        let publisher = Publisher {
            provider: "gitee".into(),
            login: "alice".into(),
        };
        let result =
            publish_gitee(&root, "alpha", &url, "me", "market", &payload, &publisher).unwrap();
        assert!(result.direct);
        assert!(result.url.contains("/commit/"));

        let check = tmp.path().join("check");
        let out = Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&remote)
            .arg(&check)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            fs::read_to_string(check.join("skills/alpha/ref/a.md")).unwrap(),
            "a"
        );
        let index = fs::read_to_string(check.join("index.json")).unwrap();
        let skills = parse_index(&index).unwrap();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "alpha");
        assert_eq!(skills[0].description, "A skill");
        assert_eq!(skills[0].category, "test");
        assert_eq!(skills[0].publisher, "alice");
        assert_eq!(skills[0].provider, "gitee");
        assert_eq!(skills[0].files, vec!["SKILL.md", "ref/a.md"]);
        assert!(skills[0].skill_md.contains("# Alpha"));
        assert!(
            publish_gitee(&root, "alpha", &url, "me", "market", &payload, &publisher).is_err()
        );
    }

    #[test]
    fn allows_collaborator_update_but_only_publisher_can_withdraw() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("market.git");
        let init = Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&remote)
            .output()
            .unwrap();
        assert!(init.status.success());
        let url = format!("file:///{}", remote.to_string_lossy().replace('\\', "/"));
        let root = tmp.path().join("central");
        fs::create_dir_all(&root).unwrap();
        let alice = Publisher {
            provider: "gitee".into(),
            login: "alice".into(),
        };
        let bob = Publisher {
            provider: "gitee".into(),
            login: "bob".into(),
        };
        let payload = vec![(
            "SKILL.md".to_string(),
            b"---\ndescription: A skill\n---\n# Alpha\n".to_vec(),
        )];
        publish_gitee(&root, "alpha", &url, "me", "market", &payload, &alice).unwrap();

        let updated = vec![(
            "SKILL.md".to_string(),
            b"---\ndescription: A skill\n---\n# Alpha v2\n".to_vec(),
        )];
        publish_gitee(&root, "alpha", &url, "me", "market", &updated, &bob).unwrap();
        let check = tmp.path().join("check-update");
        let out = Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&remote)
            .arg(&check)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let skills = parse_index(&fs::read_to_string(check.join("index.json")).unwrap()).unwrap();
        assert_eq!(skills[0].publisher, "alice");
        assert!(skills[0].skill_md.contains("Alpha v2"));

        let error = withdraw_gitee(&root, "alpha", &url, "me", "market", &bob)
            .err()
            .unwrap();
        assert!(error.to_string().contains("无权撤回发布"));
        withdraw_gitee(&root, "alpha", &url, "me", "market", &alice).unwrap();

        let check = tmp.path().join("check-withdraw");
        let out = Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&remote)
            .arg(&check)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(!check.join("skills/alpha").exists());
        let skills = parse_index(&fs::read_to_string(check.join("index.json")).unwrap()).unwrap();
        assert!(skills.is_empty());
    }

    #[test]
    fn blocks_stale_publish_and_updates_local_source_after_publish() {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("market.git");
        let init = Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&remote)
            .output()
            .unwrap();
        assert!(init.status.success());
        let url = format!("file:///{}", remote.to_string_lossy().replace('\\', "/"));
        let alice = Publisher {
            provider: "gitee".into(),
            login: "alice".into(),
        };
        let bob = Publisher {
            provider: "gitee".into(),
            login: "bob".into(),
        };
        let v1 = vec![(
            "SKILL.md".to_string(),
            b"---\ndescription: A skill\n---\n# Alpha v1\n".to_vec(),
        )];
        let v2 = vec![(
            "SKILL.md".to_string(),
            b"---\ndescription: A skill\n---\n# Alpha v2\n".to_vec(),
        )];
        let v3 = vec![(
            "SKILL.md".to_string(),
            b"---\ndescription: A skill\n---\n# Alpha v3\n".to_vec(),
        )];

        let alice_root = tmp.path().join("alice");
        fs::create_dir_all(alice_root.join("alpha")).unwrap();
        fs::write(alice_root.join("alpha/SKILL.md"), &v1[0].1).unwrap();
        publish_gitee(&alice_root, "alpha", &url, "me", "market", &v1, &alice).unwrap();
        let first = upstream::read_source(&alice_root.join("alpha")).unwrap();
        assert_eq!(first.repo, url);
        assert_eq!(first.subdir, "skills/alpha");
        assert!(!first.commit.is_empty());

        // B 从市场安装 v1，本地优化后又基于该版本发布
        let bob_root = tmp.path().join("bob");
        fs::create_dir_all(&bob_root).unwrap();
        install_from(&bob_root, &url, "alpha").unwrap();
        fs::write(bob_root.join("alpha/SKILL.md"), &v2[0].1).unwrap();

        // A 先发布了 v3，B 基于旧版本发布应被拦截
        fs::write(alice_root.join("alpha/SKILL.md"), &v3[0].1).unwrap();
        publish_gitee(&alice_root, "alpha", &url, "me", "market", &v3, &alice).unwrap();
        let error = publish_gitee(&bob_root, "alpha", &url, "me", "market", &v2, &bob)
            .err()
            .unwrap();
        assert!(error.to_string().contains("已有新版本"));

        // 重新安装到最新 v3 后再修改发布，发布成功且本地来源提交已同步
        let bob_latest = tmp.path().join("bob-latest");
        fs::create_dir_all(&bob_latest).unwrap();
        install_from(&bob_latest, &url, "alpha").unwrap();
        let v4 = vec![(
            "SKILL.md".to_string(),
            b"---\ndescription: A skill\n---\n# Alpha v4 by bob\n".to_vec(),
        )];
        fs::write(bob_latest.join("alpha/SKILL.md"), &v4[0].1).unwrap();
        let before = upstream::read_source(&bob_latest.join("alpha")).unwrap();
        publish_gitee(&bob_latest, "alpha", &url, "me", "market", &v4, &bob).unwrap();
        let after = upstream::read_source(&bob_latest.join("alpha")).unwrap();
        assert_ne!(before.commit, after.commit);
        assert_eq!(
            after.files.get("SKILL.md"),
            upstream::hash_files(&bob_latest.join("alpha"))
                .unwrap()
                .get("SKILL.md")
        );
        assert!(upstream::check_updates(&bob_latest).updates.is_empty());
    }

    #[test]
    fn builds_market_index_with_existing_skills() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        fs::create_dir_all(repo.join("skills/beta")).unwrap();
        fs::write(
            repo.join("skills/beta/SKILL.md"),
            "---\r\nauthor: \"bob\"\r\n---\r\n# Beta\r\n第一行说明\r\n",
        )
        .unwrap();
        fs::write(repo.join("skills/beta/.DS_Store"), "skip").unwrap();
        build_market_index(repo, "fallback").unwrap();
        let skills = parse_index(&fs::read_to_string(repo.join("index.json")).unwrap()).unwrap();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "beta");
        assert_eq!(skills[0].author, "bob");
        assert_eq!(skills[0].description, "第一行说明");
        assert_eq!(skills[0].files, vec!["SKILL.md"]);
    }

    #[test]
    fn keeps_previous_author_and_publisher_when_rebuilding_index() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path();
        fs::create_dir_all(repo.join("skills/old")).unwrap();
        fs::write(
            repo.join("skills/old/SKILL.md"),
            "---\ndescription: Old skill\n---\n# Old\n",
        )
        .unwrap();
        fs::write(
            repo.join("index.json"),
            r#"{"skills":[{"name":"old","description":"Old skill","author":"alice","publisher":"alice","provider":"gitee"}]}"#,
        )
        .unwrap();

        build_market_index(repo, "uploader").unwrap();
        let skills = parse_index(&fs::read_to_string(repo.join("index.json")).unwrap()).unwrap();
        assert_eq!(skills[0].author, "alice");
        assert_eq!(skills[0].publisher, "alice");
        assert_eq!(skills[0].provider, "gitee");

        fs::create_dir_all(repo.join("skills/fresh")).unwrap();
        fs::write(
            repo.join("skills/fresh/SKILL.md"),
            "---\ndescription: Fresh skill\n---\n# Fresh\n",
        )
        .unwrap();
        fs::write(
            repo.join("skills/fresh/.market.json"),
            r#"{"provider":"gitee","login":"bob"}"#,
        )
        .unwrap();
        build_market_index(repo, "uploader").unwrap();
        let skills = parse_index(&fs::read_to_string(repo.join("index.json")).unwrap()).unwrap();
        let old = skills.iter().find(|item| item.name == "old").unwrap();
        let fresh = skills.iter().find(|item| item.name == "fresh").unwrap();
        assert_eq!(old.author, "alice");
        assert_eq!(fresh.author, "bob");
        assert_eq!(fresh.publisher, "bob");
    }

    #[test]
    fn parses_multiline_frontmatter_descriptions() {
        let literal = "---\nname: alpha\ndescription: |\n  第一行说明，\n  触发词：alpha、beta。\ncategory: test\nauthor: \"bob\"\n---\n# Alpha\n";
        let (desc, category, author) = describe_skill(literal);
        assert_eq!(desc, "第一行说明， 触发词：alpha、beta。");
        assert_eq!(category, "test");
        assert_eq!(author, "bob");

        let folded = "---\ndescription: >-\n  Folded line one\n  folded line two.\n---\nbody";
        assert_eq!(describe_skill(folded).0, "Folded line one folded line two.");

        let multiline_plain = "---\ndescription: first part\n  second part\n---\nbody";
        assert_eq!(describe_skill(multiline_plain).0, "first part second part");

        let legacy = parse_index(
            r##"{"skills":[{"name":"alpha","description":"|","skillMd":"---\nname: alpha\ndescription: |\n  真正的描述\n---\n# Alpha\n"}]}"##,
        )
        .unwrap();
        assert_eq!(legacy[0].description, "真正的描述");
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

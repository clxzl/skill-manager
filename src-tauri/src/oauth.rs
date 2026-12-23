use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AppError, sync};

const SERVICE: &str = "com.skillmanager.desktop.oauth";
const GITHUB_KEY: &str = "github-token";
const GITEE_KEY: &str = "gitee-token";
const GITEE_SECRET_KEY: &str = "gitee-client-secret";
const GITHUB_HOST: &str = "https://github.com";
const GITEE_HOST: &str = "https://gitee.com";
pub const DEFAULT_GITEE_REDIRECT_URI: &str = "http://127.0.0.1:17890/oauth/callback";
/// 访问令牌到期前提前刷新，避免请求正好撞上过期时间
const GITEE_REFRESH_LEEWAY_SECS: i64 = 300;
static GITEE_REFRESH_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthConfig {
    #[serde(default)]
    pub github_client_id: String,
    #[serde(default)]
    pub gitee_client_id: String,
    #[serde(default)]
    pub gitee_redirect_uri: String,
}

impl OAuthConfig {
    pub fn gitee_redirect(&self) -> String {
        let value = self.gitee_redirect_uri.trim();
        if value.is_empty() {
            DEFAULT_GITEE_REDIRECT_URI.to_string()
        } else {
            value.to_string()
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub configured: bool,
    pub client_id: String,
    pub has_secret: bool,
    pub redirect_uri: String,
    pub logged_in: bool,
    pub login: Option<String>,
    pub name: Option<String>,
    pub expires_at: Option<i64>,
    pub expired: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStatus {
    pub github: ProviderStatus,
    pub gitee: ProviderStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubPoll {
    pub status: String,
    pub interval: Option<u64>,
    pub oauth: Option<OAuthStatus>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GithubToken {
    access_token: String,
    login: String,
    #[serde(default)]
    name: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GiteeToken {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_at: i64,
    login: String,
    #[serde(default)]
    name: String,
}

fn entry(key: &str) -> Result<keyring::Entry, AppError> {
    keyring::Entry::new(SERVICE, key)
        .map_err(|error| AppError::Msg(format!("无法访问系统凭据管理器：{error}")))
}

fn save_secret(key: &str, value: &str) -> Result<(), AppError> {
    entry(key)?
        .set_password(value)
        .map_err(|error| AppError::Msg(format!("写入系统凭据管理器失败：{error}")))
}

fn read_secret(key: &str) -> Option<String> {
    let entry = entry(key).ok()?;
    match entry.get_password() {
        Ok(value) if !value.is_empty() => Some(value),
        _ => None,
    }
}

fn delete_secret(key: &str) -> Result<(), AppError> {
    let entry = entry(key)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(AppError::Msg(format!("删除系统凭据失败：{error}"))),
    }
}

fn read_github_token() -> Option<GithubToken> {
    let raw = read_secret(GITHUB_KEY)?;
    serde_json::from_str::<GithubToken>(&raw)
        .ok()
        .filter(|token| !token.access_token.is_empty())
}

fn read_gitee_token() -> Option<GiteeToken> {
    let raw = read_secret(GITEE_KEY)?;
    serde_json::from_str::<GiteeToken>(&raw)
        .ok()
        .filter(|token| !token.access_token.is_empty())
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn gitee_token_needs_refresh(token: &GiteeToken, now: i64) -> bool {
    token.expires_at > 0 && now.saturating_add(GITEE_REFRESH_LEEWAY_SECS) >= token.expires_at
}

fn lock_gitee_refresh() -> MutexGuard<'static, ()> {
    GITEE_REFRESH_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn has_gitee_secret() -> bool {
    read_secret(GITEE_SECRET_KEY).is_some()
}

pub fn save_gitee_secret(secret: &str) -> Result<(), AppError> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err(AppError::Msg("Gitee client_secret 不能为空".into()));
    }
    save_secret(GITEE_SECRET_KEY, trimmed)
}

/// 已登录的 Gitee OAuth 令牌（用于读取私有市场索引）
pub(crate) fn gitee_access_token() -> Option<String> {
    read_gitee_token()
        .map(|token| token.access_token.trim().to_string())
        .filter(|token| !token.is_empty())
}

pub fn stored_login(provider: &str) -> Option<String> {
    let login = match provider {
        "github" => read_github_token().map(|token| token.login),
        "gitee" => read_gitee_token().map(|token| token.login),
        _ => None,
    }?;
    (!login.trim().is_empty()).then_some(login)
}

pub fn status(config: &OAuthConfig) -> OAuthStatus {
    let now = now_unix();
    let github_token = read_github_token();
    let github_client_id = config.github_client_id.trim().to_string();
    let gitee_token = read_gitee_token();
    let gitee_secret = has_gitee_secret();
    let gitee_client_id = config.gitee_client_id.trim().to_string();
    let gitee_expired = gitee_token
        .as_ref()
        .is_some_and(|token| token.expires_at > 0 && now >= token.expires_at);
    let gitee_status = ProviderStatus {
        configured: !gitee_client_id.is_empty() && gitee_secret,
        client_id: gitee_client_id,
        has_secret: gitee_secret,
        redirect_uri: config.gitee_redirect(),
        logged_in: gitee_token.is_some(),
        login: gitee_token.as_ref().map(|token| token.login.clone()),
        name: gitee_token.as_ref().map(|token| token.name.clone()),
        expires_at: gitee_token
            .as_ref()
            .filter(|token| token.expires_at > 0)
            .map(|token| token.expires_at),
        expired: gitee_expired,
    };
    let github_status = ProviderStatus {
        configured: !github_client_id.is_empty(),
        client_id: github_client_id,
        has_secret: false,
        redirect_uri: String::new(),
        logged_in: github_token.is_some(),
        login: github_token.as_ref().map(|token| token.login.clone()),
        name: github_token.as_ref().map(|token| token.name.clone()),
        expires_at: None,
        expired: false,
    };
    OAuthStatus {
        github: github_status,
        gitee: gitee_status,
    }
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .build()
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|text| u8::from_str_radix(text, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form_body(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn query_string(fields: &[(&str, &str)]) -> String {
    form_body(fields)
}

fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(key), percent_decode(value))
        })
        .collect()
}

fn truncate_message(text: &str) -> String {
    let mut out: String = text.chars().take(200).collect();
    if text.chars().count() > 200 {
        out.push('…');
    }
    out
}

fn parse_response(
    response: Result<ureq::Response, ureq::Error>,
    label: &str,
) -> Result<Value, AppError> {
    match response {
        Ok(resp) => {
            let text = resp
                .into_string()
                .map_err(|error| AppError::Msg(format!("读取 {label} 响应失败：{error}")))?;
            serde_json::from_str(&text)
                .map_err(|error| AppError::Msg(format!("{label} 响应格式无效：{error}")))
        }
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| {
                    value["error_description"]
                        .as_str()
                        .or_else(|| value["error"].as_str())
                        .or_else(|| value["message"].as_str())
                        .map(str::to_string)
                })
                .unwrap_or(text);
            Err(AppError::Msg(format!(
                "{label}失败（HTTP {code}）：{}",
                truncate_message(message.trim())
            )))
        }
        Err(ureq::Error::Transport(_)) => {
            let service = if label.starts_with("Gitee") {
                "Gitee"
            } else if label.starts_with("GitHub") {
                "GitHub"
            } else {
                label
            };
            Err(AppError::Msg(format!("无法连接 {service}")))
        }
    }
}

fn post_form(url: &str, fields: &[(&str, &str)], label: &str) -> Result<Value, AppError> {
    let body = form_body(fields);
    let response = http_agent()
        .post(url)
        .set("Accept", "application/json")
        .set("User-Agent", "Skill-Manager")
        .set("Content-Type", "application/x-www-form-urlencoded")
        .send_string(&body);
    parse_response(response, label)
}

fn get_json(url: &str, label: &str) -> Result<Value, AppError> {
    let response = http_agent()
        .get(url)
        .set("Accept", "application/json")
        .set("User-Agent", "Skill-Manager")
        .call();
    parse_response(response, label)
}

fn value_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

fn error_text(value: &Value) -> Option<String> {
    ["error_description", "message", "error"]
        .into_iter()
        .find_map(|field| value[field].as_str().filter(|text| !text.is_empty()).map(str::to_string))
}

pub fn github_start(client_id: &str) -> Result<DeviceStart, AppError> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err(AppError::Msg(
            "请先在「设置 › OAuth 登录」配置 GitHub OAuth App 的 client_id".into(),
        ));
    }
    let value = post_form(
        "https://github.com/login/device/code",
        &[("client_id", client_id), ("scope", "repo read:user")],
        "GitHub 设备码请求",
    )?;
    if value["device_code"].as_str().is_none() {
        let message = error_text(&value).unwrap_or_else(|| "GitHub 未返回设备码".into());
        return Err(AppError::Msg(format!("GitHub 授权启动失败：{message}")));
    }
    Ok(DeviceStart {
        device_code: value["device_code"].as_str().unwrap_or_default().to_string(),
        user_code: value["user_code"].as_str().unwrap_or_default().to_string(),
        verification_uri: value["verification_uri"]
            .as_str()
            .unwrap_or("https://github.com/login/device")
            .to_string(),
        expires_in: value["expires_in"].as_u64().unwrap_or(900),
        interval: value["interval"].as_u64().unwrap_or(5),
    })
}

fn fetch_github_user(token: &str) -> Result<(String, String), AppError> {
    let response = http_agent()
        .get("https://api.github.com/user")
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "Skill-Manager")
        .call();
    let value = parse_response(response, "GitHub 用户信息")?;
    let login = value["login"]
        .as_str()
        .filter(|login| !login.is_empty())
        .ok_or_else(|| AppError::Msg("GitHub 未返回账号信息".into()))?
        .to_string();
    let name = value["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or(&login)
        .to_string();
    Ok((login, name))
}

pub fn github_poll(config: &OAuthConfig, device_code: &str, interval: u64) -> Result<GithubPoll, AppError> {
    let client_id = config.github_client_id.trim();
    if client_id.is_empty() {
        return Err(AppError::Msg("未配置 GitHub OAuth App 的 client_id".into()));
    }
    let value = post_form(
        "https://github.com/login/oauth/access_token",
        &[
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
        "GitHub 令牌请求",
    )?;
    if let Some(token) = value["access_token"].as_str().filter(|token| !token.is_empty()) {
        let (login, name) = fetch_github_user(token)?;
        let record = GithubToken {
            access_token: token.to_string(),
            login: login.clone(),
            name,
        };
        sync::store_credential(GITHUB_HOST, &login, token)?;
        if let Err(error) = save_secret(GITHUB_KEY, &serde_json::to_string(&record)?) {
            let _ = sync::remove_credential(GITHUB_HOST, &login);
            return Err(error);
        }
        return Ok(GithubPoll {
            status: "done".into(),
            interval: None,
            oauth: Some(status(config)),
        });
    }
    let wait = interval.clamp(5, 60);
    match value["error"].as_str() {
        Some("authorization_pending") => Ok(GithubPoll {
            status: "pending".into(),
            interval: Some(wait),
            oauth: None,
        }),
        Some("slow_down") => Ok(GithubPoll {
            status: "pending".into(),
            interval: Some((wait + 5).min(60)),
            oauth: None,
        }),
        Some("expired_token") => Err(AppError::Msg("GitHub 设备授权已过期，请重新登录".into())),
        Some("access_denied") => Err(AppError::Msg("已取消 GitHub 授权".into())),
        Some(error) => {
            let description = value["error_description"].as_str().unwrap_or(error);
            Err(AppError::Msg(format!("GitHub 授权失败：{description}")))
        }
        None => Err(AppError::Msg("GitHub 令牌响应缺少 access_token".into())),
    }
}

fn parse_redirect(uri: &str) -> Result<(String, String), AppError> {
    let trimmed = uri.trim();
    let rest = trimmed
        .strip_prefix("http://")
        .ok_or_else(|| AppError::Msg("Gitee 回调地址必须以 http://127.0.0.1:端口 开头".into()))?;
    let (hostport, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let (host, port_text) = hostport
        .rsplit_once(':')
        .ok_or_else(|| AppError::Msg("Gitee 回调地址缺少端口".into()))?;
    if !matches!(host, "127.0.0.1" | "localhost") {
        return Err(AppError::Msg(
            "Gitee 回调地址只支持本机 127.0.0.1 或 localhost".into(),
        ));
    }
    let port: u16 = port_text
        .parse()
        .map_err(|_| AppError::Msg("Gitee 回调地址端口无效".into()))?;
    if port == 0 || path.contains(['?', '#']) {
        return Err(AppError::Msg("Gitee 回调地址无效".into()));
    }
    Ok((format!("{host}:{port}"), path.to_string()))
}

pub fn validate_redirect_uri(uri: &str) -> Result<(), AppError> {
    parse_redirect(uri).map(|_| ())
}

fn random_state() -> String {
    let mut out = String::new();
    for _ in 0..2 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0),
        );
        hasher.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", hasher.finish()));
    }
    out
}

fn respond(mut stream: TcpStream, status: u16, reason: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn callback_page(title: &str, message: &str) -> String {
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>{title}</title><style>body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#f5f5f7;color:#1d1d1f;font-family:-apple-system,\"Segoe UI\",\"Microsoft YaHei\",sans-serif}}main{{background:#fff;border-radius:18px;padding:28px 34px;box-shadow:0 8px 30px rgba(0,0,0,.08);text-align:center}}h1{{font-size:20px;margin:0 0 8px}}p{{margin:0;font-size:14px;color:#58585d}}</style></head><body><main><h1>{title}</h1><p>{message}</p></main></body></html>"
    )
}

fn wait_gitee_callback(
    listener: &TcpListener,
    callback_path: &str,
    state: &str,
) -> Result<String, AppError> {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        if Instant::now() >= deadline {
            return Err(AppError::Msg("等待 Gitee 授权超时，请重新登录".into()));
        }
        let (mut stream, _) = match listener.accept() {
            Ok(connection) => connection,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            Err(error) => {
                return Err(AppError::Msg(format!("接收 Gitee 授权回调失败：{error}")));
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut buffer = [0u8; 8192];
        let size = match stream.read(&mut buffer) {
            Ok(size) if size > 0 => size,
            _ => continue,
        };
        let request = String::from_utf8_lossy(&buffer[..size]);
        let target = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("");
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if path != callback_path {
            respond(
                stream,
                404,
                "Not Found",
                &callback_page("页面不存在", "请返回 Skill Manager 重新登录。"),
            );
            continue;
        }
        let params = parse_query(query);
        if let Some(error) = params.get("error").filter(|value| !value.is_empty()) {
            respond(
                stream,
                200,
                "OK",
                &callback_page("授权未完成", "已取消或拒绝了 Gitee 授权，可关闭此页面。"),
            );
            return Err(AppError::Msg(format!("Gitee 授权失败：{error}")));
        }
        if params.get("state").map(String::as_str) != Some(state) {
            respond(
                stream,
                400,
                "Bad Request",
                &callback_page("授权校验失败", "state 不匹配，请关闭此页面并重试。"),
            );
            return Err(AppError::Msg("Gitee OAuth state 校验失败，请重试".into()));
        }
        if let Some(code) = params.get("code").filter(|value| !value.is_empty()) {
            respond(
                stream,
                200,
                "OK",
                &callback_page("授权成功", "可以关闭此页面，返回 Skill Manager。"),
            );
            return Ok(code.clone());
        }
        respond(
            stream,
            400,
            "Bad Request",
            &callback_page("授权失败", "回调缺少授权码，请返回应用重试。"),
        );
        return Err(AppError::Msg("Gitee 授权回调缺少授权码".into()));
    }
}

fn fetch_gitee_user(token: &str) -> Result<(String, String), AppError> {
    let url = format!(
        "https://gitee.com/api/v5/user?access_token={}",
        percent_encode(token)
    );
    let value = get_json(&url, "Gitee 用户信息")?;
    let login = value["login"]
        .as_str()
        .filter(|login| !login.is_empty())
        .ok_or_else(|| AppError::Msg("Gitee 未返回账号信息".into()))?
        .to_string();
    let name = value["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or(&login)
        .to_string();
    Ok((login, name))
}

fn save_gitee_record(record: &GiteeToken) -> Result<(), AppError> {
    sync::store_credential(GITEE_HOST, &record.login, &record.access_token)?;
    if let Err(error) = save_secret(GITEE_KEY, &serde_json::to_string(record)?) {
        let _ = sync::remove_credential(GITEE_HOST, &record.login);
        return Err(error);
    }
    Ok(())
}

fn apply_gitee_refresh_response(
    record: &mut GiteeToken,
    value: &Value,
    now: i64,
) -> Result<(), AppError> {
    let access_token = value["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            AppError::Msg(format!(
                "Gitee 刷新令牌失败：{}",
                error_text(value).unwrap_or_else(|| "未知错误".into())
            ))
        })?;
    let expires_in = value_i64(&value["expires_in"]).unwrap_or(0);
    record.access_token = access_token.to_string();
    if let Some(refresh) = value["refresh_token"]
        .as_str()
        .filter(|value| !value.is_empty())
    {
        record.refresh_token = refresh.to_string();
    }
    record.expires_at = if expires_in > 0 {
        now.saturating_add(expires_in)
    } else {
        0
    };
    Ok(())
}

fn refresh_gitee_record_locked(
    config: &OAuthConfig,
    mut record: GiteeToken,
) -> Result<GiteeToken, AppError> {
    if record.refresh_token.trim().is_empty() {
        return Err(AppError::Msg(
            "Gitee 登录信息缺少 refresh_token，请退出后重新登录".into(),
        ));
    }
    let client_id = config.gitee_client_id.trim();
    if client_id.is_empty() {
        return Err(AppError::Msg("未配置 Gitee OAuth 应用的 client_id".into()));
    }
    let client_secret = read_secret(GITEE_SECRET_KEY).ok_or_else(|| {
        AppError::Msg("未找到 Gitee OAuth 应用的 client_secret，请在设置中重新填写".into())
    })?;
    let redirect_uri = config.gitee_redirect();
    let value = post_form(
        "https://gitee.com/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", record.refresh_token.as_str()),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri.as_str()),
            ("client_secret", &client_secret),
        ],
        "Gitee 刷新令牌",
    )?;
    apply_gitee_refresh_response(&mut record, &value, now_unix())?;
    save_gitee_record(&record)?;
    Ok(record)
}

fn exchange_gitee_code(
    client_id: &str,
    client_secret: &str,
    redirect_uri: &str,
    code: &str,
) -> Result<(), AppError> {
    let value = post_form(
        "https://gitee.com/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("client_secret", client_secret),
        ],
        "Gitee 令牌请求",
    )?;
    let access_token = value["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            AppError::Msg(format!(
                "Gitee 令牌响应缺少 access_token：{}",
                error_text(&value).unwrap_or_else(|| "未知错误".into())
            ))
        })?;
    let expires_in = value_i64(&value["expires_in"]).unwrap_or(0);
    let (login, name) = fetch_gitee_user(access_token)?;
    let record = GiteeToken {
        access_token: access_token.to_string(),
        refresh_token: value["refresh_token"].as_str().unwrap_or("").to_string(),
        expires_at: if expires_in > 0 {
            now_unix() + expires_in
        } else {
            0
        },
        login,
        name,
    };
    save_gitee_record(&record)
}

pub fn gitee_login(
    config: &OAuthConfig,
    open_browser: impl FnOnce(&str) -> Result<(), AppError>,
) -> Result<(), AppError> {
    let client_id = config.gitee_client_id.trim();
    if client_id.is_empty() {
        return Err(AppError::Msg(
            "请先在「设置 › OAuth 登录」配置 Gitee OAuth 应用的 client_id".into(),
        ));
    }
    let client_secret = read_secret(GITEE_SECRET_KEY).ok_or_else(|| {
        AppError::Msg("请先在「设置 › OAuth 登录」配置 Gitee OAuth 应用的 client_secret".into())
    })?;
    let redirect_uri = config.gitee_redirect();
    let (bind_addr, callback_path) = parse_redirect(&redirect_uri)?;
    let listener = TcpListener::bind(&bind_addr).map_err(|error| {
        AppError::Msg(format!(
            "无法监听回调地址 {bind_addr}：{error}，请确认端口未被占用"
        ))
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|error| AppError::Msg(format!("设置回调监听失败：{error}")))?;
    let state = random_state();
    let authorize_url = format!(
        "https://gitee.com/oauth/authorize?{}",
        query_string(&[
            ("client_id", client_id),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", "projects user_info"),
            ("state", state.as_str()),
        ])
    );
    open_browser(&authorize_url)?;
    let code = wait_gitee_callback(&listener, &callback_path, &state)?;
    exchange_gitee_code(client_id, &client_secret, &redirect_uri, &code)
}

pub fn gitee_refresh(config: &OAuthConfig) -> Result<(), AppError> {
    let _guard = lock_gitee_refresh();
    let record = read_gitee_token().ok_or_else(|| AppError::Msg("尚未登录 Gitee".into()))?;
    refresh_gitee_record_locked(config, record)?;
    Ok(())
}

/// 确保 Gitee OAuth 访问令牌可用：未登录时返回 `Ok(None)`；
/// 令牌已过期或即将过期时使用 refresh_token 自动刷新，并同步更新系统凭据。
pub fn ensure_gitee_token(config: &OAuthConfig) -> Result<Option<String>, AppError> {
    let Some(record) = read_gitee_token() else {
        return Ok(None);
    };
    if !gitee_token_needs_refresh(&record, now_unix()) {
        return Ok(Some(record.access_token));
    }
    let _guard = lock_gitee_refresh();
    let Some(record) = read_gitee_token() else {
        return Ok(None);
    };
    if !gitee_token_needs_refresh(&record, now_unix()) {
        return Ok(Some(record.access_token));
    }
    let refreshed = refresh_gitee_record_locked(config, record)?;
    Ok(Some(refreshed.access_token))
}

pub fn logout(provider: &str) -> Result<(), AppError> {
    match provider {
        "github" => {
            let record = read_github_token();
            delete_secret(GITHUB_KEY)?;
            if let Some(record) = record {
                sync::remove_credential(GITHUB_HOST, &record.login)?;
            }
            Ok(())
        }
        "gitee" => {
            let _guard = lock_gitee_refresh();
            let record = read_gitee_token();
            delete_secret(GITEE_KEY)?;
            if let Some(record) = record {
                sync::remove_credential(GITEE_HOST, &record.login)?;
            }
            Ok(())
        }
        _ => Err(AppError::Msg("未知的 OAuth 平台".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_form_values() {
        let encoded = percent_encode("http://127.0.0.1:17890/oauth/callback?a=b c");
        assert_eq!(
            encoded,
            "http%3A%2F%2F127.0.0.1%3A17890%2Foauth%2Fcallback%3Fa%3Db%20c"
        );
        assert_eq!(
            percent_decode("code%20a+b%2F%E4%B8%AD"),
            "code a b/中"
        );
        assert_eq!(
            form_body(&[("client_id", "a b"), ("scope", "repo read:user")]),
            "client_id=a%20b&scope=repo%20read%3Auser"
        );
    }

    #[test]
    fn parses_loopback_redirect_uris() {
        assert_eq!(
            parse_redirect("http://127.0.0.1:17890/oauth/callback").unwrap(),
            ("127.0.0.1:17890".to_string(), "/oauth/callback".to_string())
        );
        assert_eq!(
            parse_redirect("http://localhost:8080").unwrap(),
            ("localhost:8080".to_string(), "/".to_string())
        );
        assert!(parse_redirect("https://example.com/callback").is_err());
        assert!(parse_redirect("http://127.0.0.1/callback").is_err());
        assert!(parse_redirect("http://127.0.0.1:0/callback").is_err());
        assert!(parse_redirect("http://127.0.0.1:17890/cb?x=1").is_err());
    }

    #[test]
    fn parses_callback_query_params() {
        let params = parse_query("code=abc%2F123&state=deadbeef&empty=");
        assert_eq!(params.get("code").map(String::as_str), Some("abc/123"));
        assert_eq!(params.get("state").map(String::as_str), Some("deadbeef"));
        assert_eq!(params.get("empty").map(String::as_str), Some(""));
    }

    fn sample_gitee_token(expires_at: i64) -> GiteeToken {
        GiteeToken {
            access_token: "old-access".into(),
            refresh_token: "old-refresh".into(),
            expires_at,
            login: "tester".into(),
            name: "Tester".into(),
        }
    }

    #[test]
    fn detects_gitee_tokens_needing_refresh() {
        assert!(!gitee_token_needs_refresh(&sample_gitee_token(0), 1_000));
        assert!(!gitee_token_needs_refresh(&sample_gitee_token(1_301), 1_000));
        assert!(gitee_token_needs_refresh(&sample_gitee_token(1_300), 1_000));
        assert!(gitee_token_needs_refresh(&sample_gitee_token(1_000), 1_000));
        assert!(gitee_token_needs_refresh(&sample_gitee_token(999), 1_000));
    }

    #[test]
    fn applies_gitee_refresh_response() {
        let mut token = sample_gitee_token(1);
        let response = serde_json::json!({
            "access_token": "new-access",
            "refresh_token": "new-refresh",
            "expires_in": 86400
        });
        apply_gitee_refresh_response(&mut token, &response, 1_000).unwrap();
        assert_eq!(token.access_token, "new-access");
        assert_eq!(token.refresh_token, "new-refresh");
        assert_eq!(token.expires_at, 87_400);
        assert_eq!(token.login, "tester");

        let response = serde_json::json!({"access_token": "third", "expires_in": 60});
        apply_gitee_refresh_response(&mut token, &response, 2_000).unwrap();
        assert_eq!(token.access_token, "third");
        assert_eq!(token.refresh_token, "new-refresh");
        assert_eq!(token.expires_at, 2_060);
    }

    #[test]
    fn rejects_gitee_refresh_response_without_access_token() {
        let mut token = sample_gitee_token(1);
        let response = serde_json::json!({"error": "invalid_grant"});
        let error = apply_gitee_refresh_response(&mut token, &response, 2_000)
            .unwrap_err()
            .to_string();
        assert!(error.contains("invalid_grant"), "{error}");
        assert_eq!(token.access_token, "old-access");
        assert_eq!(token.expires_at, 1);
    }
}

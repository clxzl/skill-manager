mod market;
mod oauth;
mod scan;
mod scope;
mod sync;
mod upstream;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, State, WindowEvent};

use scan::ScanResult;
use sync::SyncStatus;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Msg(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    central_root: String,
    #[serde(default)]
    remote_user: Option<String>,
    #[serde(default)]
    credential: bool,
    #[serde(default)]
    market_repo: String,
    #[serde(default)]
    oauth: oauth::OAuthConfig,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    libraries: BTreeMap<PathBuf, BTreeMap<String, scan::SkillOrganization>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    projects: Vec<scope::Project>,
}

fn decorate(mut status: SyncStatus, config: &Config) -> SyncStatus {
    status.credential = config.credential
        && status
            .remote
            .as_deref()
            .is_some_and(|remote| remote.starts_with("https://"));
    status.remote_user = config.remote_user.clone();
    status
}

struct AppState {
    home: PathBuf,
    config_path: PathBuf,
    config: Mutex<Config>,
    archive_lock: Mutex<()>,
    tray_available: bool,
}

const RELEASES_URL: &str = "https://github.com/clxzl/skill-manager/releases/latest";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlatformInfo {
    os: &'static str,
    link_kind: &'static str,
    credential_store: &'static str,
    updater_supported: bool,
    tray_available: bool,
}

fn current_platform_info(tray_available: bool) -> PlatformInfo {
    #[cfg(windows)]
    {
        PlatformInfo {
            os: "windows",
            link_kind: "Junction",
            credential_store: "Windows 凭据管理器",
            updater_supported: true,
            tray_available,
        }
    }
    #[cfg(target_os = "linux")]
    {
        PlatformInfo {
            os: "linux",
            link_kind: "符号链接",
            credential_store: "系统密钥环",
            updater_supported: std::env::var_os("APPIMAGE").is_some(),
            tray_available,
        }
    }
    #[cfg(target_os = "macos")]
    {
        PlatformInfo {
            os: "macos",
            link_kind: "符号链接",
            credential_store: "系统钥匙串",
            updater_supported: true,
            tray_available,
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        PlatformInfo {
            os: std::env::consts::OS,
            link_kind: "符号链接",
            credential_store: "系统凭据管理器",
            updater_supported: false,
            tray_available,
        }
    }
}

#[tauri::command]
fn platform_info(state: State<AppState>) -> PlatformInfo {
    current_platform_info(state.tray_available)
}

#[tauri::command]
fn open_releases_page(app: tauri::AppHandle) -> Result<(), AppError> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(RELEASES_URL, None::<&str>)
        .map_err(|error| AppError::Msg(format!("无法打开浏览器：{error}")))
}

/// 当程序以 `--git-credential <action>` 启动时直接作为 Git 凭据助手运行，不初始化 GUI。
pub fn maybe_run_git_credential_helper() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--git-credential") {
        return None;
    }
    let action = args.next().unwrap_or_default();
    Some(sync::run_git_credential_helper(&action))
}

impl AppState {
    fn root(&self) -> PathBuf {
        PathBuf::from(&self.config.lock().unwrap().central_root)
    }

    fn market_repo(&self) -> String {
        let repo = self.config.lock().unwrap().market_repo.trim().to_string();
        if repo.is_empty() {
            market::DEFAULT_MARKET_REPO.to_string()
        } else {
            repo
        }
    }

    fn scan(&self, root: &Path) -> ScanResult {
        let mut result = scan::scan(root, &self.home);
        let key = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
        let (entries, projects) = {
            let config = self.config.lock().unwrap();
            let entries = config.libraries.get(&key).cloned().unwrap_or_default();
            let projects = config.projects.clone();
            (entries, projects)
        };
        for skill in result.skills.iter_mut().chain(&mut result.archived) {
            if let Some(value) = entries.get(&skill.name) {
                skill.organization = value.clone();
            }
        }
        let scopes: BTreeMap<String, scope::SkillScope> = entries
            .iter()
            .map(|(name, org)| (name.clone(), org.scope.clone()))
            .collect();
        result.projects = scope::project_views(root, &self.home, &projects, &scopes);
        result
    }

    fn scopes_for(&self, root: &Path) -> BTreeMap<String, scope::SkillScope> {
        let key = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
        let config = self.config.lock().unwrap();
        config
            .libraries
            .get(&key)
            .map(|entries| {
                entries
                    .iter()
                    .map(|(name, org)| (name.clone(), org.scope.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn projects(&self) -> Vec<scope::Project> {
        self.config.lock().unwrap().projects.clone()
    }

    /// 按当前配置对齐项目/全局链接，然后返回最新扫描结果与报告
    fn reconcile_result(&self) -> Result<scope::ScopeResult, AppError> {
        let root = self.root();
        let canonical = fs::canonicalize(&root)?;
        let scopes = self.scopes_for(&canonical);
        let projects = self.projects();
        let report = scope::reconcile(&canonical, &self.home, &projects, &scopes);
        Ok((self.scan(&root), report).into())
    }

    fn organize(
        &self,
        library: &str,
        skill: &str,
        category: Option<String>,
        favorite: Option<bool>,
    ) -> Result<scan::SkillOrganization, AppError> {
        self.edit_config(|config| {
            if config.central_root != library {
                return Err(AppError::Msg("中央库已切换，请刷新".into()));
            }
            let root = fs::canonicalize(&config.central_root)?;
            scan::skill_entry(&root, skill)?;
            let entries = config.libraries.entry(root).or_default();
            let value = entries.entry(skill.to_owned()).or_default();
            if let Some(category) = category {
                value.category = category.trim().to_owned();
            }
            if let Some(favorite) = favorite {
                value.favorite = favorite;
            }
            let updated = value.clone();
            if updated == scan::SkillOrganization::default() {
                entries.remove(skill);
            }
            Ok(updated)
        })
    }

    fn edit_config<T>(
        &self,
        edit: impl FnOnce(&mut Config) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let mut current = self.config.lock().unwrap();
        let mut updated = current.clone();
        let result = edit(&mut updated)?;
        save_config(&self.config_path, &updated)?;
        *current = updated;
        Ok(result)
    }
}

fn load_config(path: &Path, default_root: &Path) -> Config {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Config>(&raw).ok())
        .filter(|config| !config.central_root.is_empty())
        .unwrap_or_else(|| Config {
            central_root: default_root.to_string_lossy().into_owned(),
            remote_user: None,
            credential: false,
            market_repo: String::new(),
            oauth: oauth::OAuthConfig::default(),
            libraries: BTreeMap::new(),
            projects: Vec::new(),
        })
}

fn save_config(path: &Path, config: &Config) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    serde_json::to_writer_pretty(&mut tmp, config)?;
    tmp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[tauri::command]
fn add_project(
    path: String,
    name: String,
    tags: Vec<String>,
    agents: Vec<String>,
    state: State<AppState>,
) -> Result<scope::ScopeResult, AppError> {
    let root = state.root();
    let canonical = scope::validate_project_path(&root, &path)?;
    let canonical_text = scope::clean_path(&canonical);
    let project = scope::Project {
        id: String::new(),
        name: name.trim().to_owned(),
        path: canonical_text.clone(),
        tags: scope::normalize_project_tags(tags),
        agents: scope::normalize_project_agents(agents),
    };
    state.edit_config(|config| {
        if config
            .projects
            .iter()
            .any(|item| fs::canonicalize(&item.path).ok().as_deref() == Some(canonical.as_path()))
        {
            return Err(AppError::Msg("该项目已添加".into()));
        }
        let mut project = project.clone();
        if project.name.is_empty() {
            project.name = canonical
                .file_name()
                .map(|part| part.to_string_lossy().into_owned())
                .unwrap_or_else(|| "未命名项目".into());
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut id = format!("p{nanos:x}");
        let mut seq = 0usize;
        while config.projects.iter().any(|item| item.id == id) {
            seq += 1;
            id = format!("p{nanos:x}-{seq}");
        }
        project.id = id;
        config.projects.push(project);
        Ok(())
    })?;
    state.reconcile_result()
}

#[tauri::command]
fn update_project(
    id: String,
    name: String,
    tags: Vec<String>,
    agents: Vec<String>,
    state: State<AppState>,
) -> Result<scope::ScopeResult, AppError> {
    let tags = scope::normalize_project_tags(tags);
    let agents = scope::normalize_project_agents(agents);
    let name = name.trim().to_owned();
    state.edit_config(|config| {
        let project = config
            .projects
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| AppError::Msg("项目不存在，请刷新".into()))?;
        if !name.is_empty() {
            project.name = name.clone();
        }
        project.tags = tags.clone();
        project.agents = agents.clone();
        Ok(())
    })?;
    state.reconcile_result()
}

#[tauri::command]
fn remove_project(id: String, state: State<AppState>) -> Result<scope::ScopeResult, AppError> {
    let root = state.root();
    let removed = state.edit_config(|config| {
        let index = config
            .projects
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| AppError::Msg("项目不存在，请刷新".into()))?;
        Ok(config.projects.remove(index))
    })?;
    scope::unlink_project(&root, &removed);
    state.reconcile_result()
}

#[tauri::command]
fn set_skill_scope(
    skills: Vec<String>,
    scope: scope::SkillScope,
    state: State<AppState>,
) -> Result<scope::ScopeResult, AppError> {
    if skills.is_empty() {
        return Err(AppError::Msg("请选择至少一个技能".into()));
    }
    let scope = scope.normalized();
    match &scope {
        scope::SkillScope::Tags { tags } if tags.is_empty() => {
            return Err(AppError::Msg("请至少选择一个项目类型标签".into()));
        }
        scope::SkillScope::Projects { projects } if projects.is_empty() => {
            return Err(AppError::Msg("请至少选择一个项目".into()));
        }
        _ => {}
    }
    let library = state.root();
    let root = fs::canonicalize(&library)?;
    state.edit_config(|config| {
        let current = fs::canonicalize(&config.central_root).unwrap_or_default();
        if current != root {
            return Err(AppError::Msg("中央库已切换，请刷新".into()));
        }
        for skill in &skills {
            scan::skill_entry(&root, skill)?;
        }
        if let scope::SkillScope::Projects { projects } = &scope {
            for id in projects {
                if !config.projects.iter().any(|project| &project.id == id) {
                    return Err(AppError::Msg("指定的项目已不存在，请刷新".into()));
                }
            }
        }
        let entries = config.libraries.entry(root.clone()).or_default();
        for skill in &skills {
            let value = entries.entry(skill.clone()).or_default();
            value.scope = scope.clone();
            if *value == scan::SkillOrganization::default() {
                entries.remove(skill);
            }
        }
        Ok(())
    })?;
    state.reconcile_result()
}

#[tauri::command]
fn reconcile_links(state: State<AppState>) -> Result<scope::ScopeResult, AppError> {
    state.reconcile_result()
}

#[tauri::command]
fn reveal_project(path: String) -> Result<(), AppError> {
    let dir = PathBuf::from(path.trim());
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(AppError::Msg("项目目录不存在".into()));
    }
    let canonical = fs::canonicalize(&dir)?;
    tauri_plugin_opener::reveal_item_in_dir(scope::clean_path(&canonical))
        .map_err(|e| AppError::Msg(format!("打开目录失败：{e}")))
}

#[tauri::command]
fn scan_library(state: State<AppState>) -> Result<ScanResult, AppError> {
    Ok(state.scan(&state.root()))
}

#[tauri::command]
fn set_central_root(path: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = PathBuf::from(&path);
    if !root.is_absolute() || !root.is_dir() {
        return Err(AppError::Msg("请选择一个存在的绝对路径".into()));
    }
    state.edit_config(|config| {
        config.central_root = path;
        Ok(())
    })?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn organize_skill(
    library: String,
    skill: String,
    category: Option<String>,
    favorite: Option<bool>,
    state: State<AppState>,
) -> Result<scan::SkillOrganization, AppError> {
    state.organize(&library, &skill, category, favorite)
}

fn ensure_global_scope(state: &AppState, root: &Path, skill: &str) -> Result<(), AppError> {
    let scope = state
        .scopes_for(root)
        .get(skill)
        .cloned()
        .unwrap_or_default();
    if scope.is_global() {
        Ok(())
    } else {
        Err(AppError::Msg(
            "该项目级技能由项目范围管理链接，不能直接链接到全局 Agent".into(),
        ))
    }
}

#[tauri::command]
fn create_link(
    skill: String,
    agent: String,
    state: State<AppState>,
) -> Result<ScanResult, AppError> {
    let root = state.root();
    ensure_global_scope(&state, &root, &skill)?;
    scan::create_link(&root, &state.home, &skill, &agent)?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn remove_link(
    skill: String,
    agent: String,
    state: State<AppState>,
) -> Result<ScanResult, AppError> {
    let root = state.root();
    scan::remove_link(&root, &state.home, &skill, &agent)?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn replace_with_link(
    skill: String,
    agent: String,
    state: State<AppState>,
) -> Result<ScanResult, AppError> {
    let root = state.root();
    ensure_global_scope(&state, &root, &skill)?;
    scan::replace_with_link(&root, &state.home, &skill, &agent)?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn merge_copies(skill: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = state.root();
    ensure_global_scope(&state, &root, &skill)?;
    scan::merge_copies(&root, &state.home, &skill)?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn remove_orphans(agent: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = state.root();
    scan::remove_orphans(&root, &state.home, &agent)?;
    Ok(state.scan(&root))
}

#[tauri::command(async)]
fn add_skill(source: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = state.root();
    scan::add_skill(&root, &source)?;
    Ok(state.scan(&root))
}

#[tauri::command(async)]
fn add_skill_repo(source: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = state.root();
    scan::add_skill_from_repo(&root, &source)?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn archive_skill(
    skill: String,
    copy_agents: Option<Vec<String>>,
    state: State<AppState>,
) -> Result<ScanResult, AppError> {
    let _guard = state.archive_lock.lock().unwrap();
    let root = state.root();
    let projects = state.projects();
    let target = fs::canonicalize(&root)
        .ok()
        .and_then(|canonical| fs::canonicalize(canonical.join(&skill)).ok());
    scan::archive_skill(
        &root,
        &state.home,
        &skill,
        copy_agents.as_deref().unwrap_or_default(),
    )?;
    if let Some(target) = target {
        let _ = scope::unlink_skill_from_projects(&projects, &skill, &target);
    }
    Ok(state.scan(&root))
}

#[tauri::command]
fn restore_skill(skill: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let _guard = state.archive_lock.lock().unwrap();
    let root = state.root();
    scan::restore_skill(&root, &skill)?;
    Ok(state.scan(&root))
}

#[tauri::command]
fn delete_archived(skill: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let _guard = state.archive_lock.lock().unwrap();
    let root = state.root();
    scan::delete_archived(&root, &skill)?;
    Ok(state.scan(&root))
}

#[tauri::command(async)]
fn check_updates(state: State<AppState>) -> upstream::UpdateReport {
    upstream::check_updates(&state.root())
}

#[tauri::command(async)]
fn update_skill(skill: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = state.root();
    upstream::update_skill(&root, &skill)?;
    Ok(state.scan(&root))
}

#[tauri::command(async)]
fn attach_source(
    skill: String,
    source: String,
    state: State<AppState>,
) -> Result<ScanResult, AppError> {
    let root = state.root();
    upstream::attach_source(&root, &skill, &source)?;
    Ok(state.scan(&root))
}

#[tauri::command(async)]
fn market_catalog(state: State<AppState>) -> Result<market::MarketCatalog, AppError> {
    let repo = state.market_repo();
    ensure_gitee_token_best_effort(&state, &repo);
    market::catalog(&repo)
}

#[tauri::command(async)]
fn market_account(state: State<AppState>) -> market::MarketAccount {
    let repo = state.market_repo();
    ensure_gitee_token_best_effort(&state, &repo);
    market::account(&repo)
}

#[tauri::command]
fn get_market_repo(state: State<AppState>) -> String {
    state.market_repo()
}

#[tauri::command]
fn set_market_repo(repo: String, state: State<AppState>) -> Result<String, AppError> {
    let (url, _, _) = market::normalize_repo(&repo)?;
    state.edit_config(|config| {
        config.market_repo = url.clone();
        Ok(())
    })?;
    Ok(url)
}

#[tauri::command(async)]
fn market_install(skill: String, state: State<AppState>) -> Result<ScanResult, AppError> {
    let root = state.root();
    let repo = state.market_repo();
    ensure_gitee_token_best_effort(&state, &repo);
    market::install(&root, &repo, &skill)?;
    for agent in scan::agents(&state.home, &root) {
        let _ = scan::create_link(&root, &state.home, &skill, &agent.id);
    }
    Ok(state.scan(&root))
}

#[tauri::command(async)]
fn market_publish(skill: String, state: State<AppState>) -> Result<market::PublishResult, AppError> {
    let repo = state.market_repo();
    ensure_gitee_token_required(&state, &repo)?;
    market::publish(&state.root(), &skill, &repo)
}

#[tauri::command(async)]
fn market_withdraw(
    skill: String,
    state: State<AppState>,
) -> Result<market::PublishResult, AppError> {
    let repo = state.market_repo();
    ensure_gitee_token_required(&state, &repo)?;
    market::withdraw(&state.root(), &skill, &repo)
}

#[tauri::command(async)]
fn oauth_status(state: State<AppState>) -> oauth::OAuthStatus {
    let config = oauth_config(&state);
    let _ = oauth::ensure_gitee_token(&config);
    oauth::status(&config)
}

#[tauri::command]
fn set_oauth_app(
    provider: String,
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    state: State<AppState>,
) -> Result<oauth::OAuthStatus, AppError> {
    let provider = provider.trim().to_lowercase();
    let client_id = client_id.trim().to_string();
    match provider.as_str() {
        "github" => {
            if client_id.is_empty() {
                return Err(AppError::Msg("请填写 GitHub OAuth App 的 client_id".into()));
            }
            state.edit_config(|config| {
                config.oauth.github_client_id = client_id;
                Ok(())
            })?;
        }
        "gitee" => {
            if client_id.is_empty() {
                return Err(AppError::Msg("请填写 Gitee OAuth 应用的 client_id".into()));
            }
            let redirect = redirect_uri.trim();
            let redirect = if redirect.is_empty() {
                oauth::DEFAULT_GITEE_REDIRECT_URI.to_string()
            } else {
                redirect.to_string()
            };
            oauth::validate_redirect_uri(&redirect)?;
            let secret = client_secret.trim();
            if !secret.is_empty() {
                oauth::save_gitee_secret(secret)?;
            }
            if !oauth::has_gitee_secret() {
                return Err(AppError::Msg("请填写 Gitee OAuth 应用的 client_secret".into()));
            }
            state.edit_config(|config| {
                config.oauth.gitee_client_id = client_id;
                config.oauth.gitee_redirect_uri = redirect;
                Ok(())
            })?;
        }
        _ => return Err(AppError::Msg("未知的 OAuth 平台".into())),
    }
    Ok(oauth::status(&state.config.lock().unwrap().oauth))
}

#[tauri::command(async)]
fn oauth_github_start(
    app: tauri::AppHandle,
    state: State<AppState>,
) -> Result<oauth::DeviceStart, AppError> {
    use tauri_plugin_opener::OpenerExt;
    let client_id = state.config.lock().unwrap().oauth.github_client_id.clone();
    let start = oauth::github_start(&client_id)?;
    app.opener()
        .open_url(start.verification_uri.clone(), None::<&str>)
        .map_err(|error| AppError::Msg(format!("无法打开浏览器：{error}")))?;
    Ok(start)
}

#[tauri::command(async)]
fn oauth_github_poll(
    device_code: String,
    interval: u64,
    state: State<AppState>,
) -> Result<oauth::GithubPoll, AppError> {
    let config = state.config.lock().unwrap().oauth.clone();
    oauth::github_poll(&config, &device_code, interval)
}

#[tauri::command(async)]
fn oauth_gitee_login(
    app: tauri::AppHandle,
    state: State<AppState>,
) -> Result<oauth::OAuthStatus, AppError> {
    use tauri_plugin_opener::OpenerExt;
    let config = state.config.lock().unwrap().oauth.clone();
    oauth::gitee_login(&config, |url| {
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|error| AppError::Msg(format!("无法打开浏览器：{error}")))
    })?;
    Ok(oauth::status(&state.config.lock().unwrap().oauth))
}

#[tauri::command(async)]
fn oauth_gitee_refresh(state: State<AppState>) -> Result<oauth::OAuthStatus, AppError> {
    let config = state.config.lock().unwrap().oauth.clone();
    oauth::gitee_refresh(&config)?;
    Ok(oauth::status(&config))
}

#[tauri::command]
fn oauth_logout(
    provider: String,
    state: State<AppState>,
) -> Result<oauth::OAuthStatus, AppError> {
    let provider = provider.trim().to_lowercase();
    let host = match provider.as_str() {
        "github" => "https://github.com",
        "gitee" => "https://gitee.com",
        _ => return Err(AppError::Msg("未知的 OAuth 平台".into())),
    };
    let remote = sync::status(&state.root()).remote;
    oauth::logout(&provider)?;
    state.edit_config(|config| {
        if remote
            .as_deref()
            .is_some_and(|remote| remote.starts_with(host))
        {
            config.credential = false;
            config.remote_user = None;
        }
        Ok(())
    })?;
    Ok(oauth::status(&state.config.lock().unwrap().oauth))
}

#[tauri::command(async)]
fn sync_status(state: State<AppState>) -> SyncStatus {
    let status = sync::status(&state.root());
    decorate(status, &state.config.lock().unwrap())
}

#[tauri::command(async)]
fn connect_remote(
    remote: String,
    username: String,
    token: String,
    state: State<AppState>,
) -> Result<SyncStatus, AppError> {
    let root = state.root();
    let remote = remote.trim().to_string();
    let username = username.trim().to_string();
    let token = token.trim().to_string();
    if token.is_empty() {
        ensure_gitee_token_required(&state, &remote)?;
    }
    let credential = sync::connect(&root, &remote, &username, &token)?;
    state.edit_config(|config| {
        config.remote_user = Some(username.clone()).filter(|value| !value.is_empty());
        config.credential = credential;
        Ok(())
    })?;
    Ok(decorate(sync::status(&root), &state.config.lock().unwrap()))
}

#[tauri::command(async)]
fn sync_now(state: State<AppState>) -> Result<SyncStatus, AppError> {
    let root = state.root();
    let remote = sync::status(&root).remote.unwrap_or_default();
    ensure_gitee_token_required(&state, &remote)?;
    let skills = scan::scan(&root, &state.home).skills.len();
    let status = sync::sync_now(&root, skills)?;
    Ok(decorate(status, &state.config.lock().unwrap()))
}

#[tauri::command]
fn list_skill_dir(
    skill: String,
    dir: Option<String>,
    state: State<AppState>,
) -> Result<scan::SkillDirListing, AppError> {
    scan::list_skill_dir(&state.root(), &skill, dir.as_deref())
}

#[tauri::command]
fn read_skill_file(
    skill: String,
    path: String,
    state: State<AppState>,
) -> Result<scan::SkillFileContent, AppError> {
    scan::read_skill_file(&state.root(), &skill, &path)
}

#[tauri::command]
fn reveal_skill(skill: String, state: State<AppState>) -> Result<(), AppError> {
    let root = state.root();
    scan::skill_dir(&root, &skill)?;
    tauri_plugin_opener::reveal_item_in_dir(root.join(&skill))
        .map_err(|e| AppError::Msg(format!("打开目录失败：{e}")))
}

#[tauri::command]
fn reveal_agent(agent: String, state: State<AppState>) -> Result<(), AppError> {
    let target = scan::agents(&state.home, &state.root())
        .into_iter()
        .find(|a| a.id == agent)
        .ok_or_else(|| AppError::Msg(format!("未知 Agent：{agent}")))?;
    let dir = PathBuf::from(&target.dir);
    if !dir.is_dir() {
        return Err(AppError::Msg("目录不存在，先安装该 Agent 或创建一个技能链接".into()));
    }
    tauri_plugin_opener::reveal_item_in_dir(&dir)
        .map_err(|e| AppError::Msg(format!("打开目录失败：{e}")))
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn gitee_https_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed == "https://gitee.com" || trimmed.starts_with("https://gitee.com/")
}

fn oauth_config(state: &AppState) -> oauth::OAuthConfig {
    state.config.lock().unwrap().oauth.clone()
}

fn ensure_gitee_token_best_effort(state: &AppState, url: &str) {
    if gitee_https_url(url) {
        let _ = oauth::ensure_gitee_token(&oauth_config(state));
    }
}

fn ensure_gitee_token_required(state: &AppState, url: &str) -> Result<(), AppError> {
    if gitee_https_url(url) {
        oauth::ensure_gitee_token(&oauth_config(state))?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let home = app.path().home_dir()?;
            let default_root = home.join(".agents").join("skills");
            let config_path = app.path().app_config_dir()?.join("config.json");
            let config = load_config(&config_path, &default_root);

            let tray_available = (|| -> tauri::Result<()> {
                let open = MenuItem::with_id(app, "open", "打开主窗口", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&open, &quit])?;
                let mut builder = TrayIconBuilder::with_id("main")
                    .tooltip("Skill Manager")
                    .menu(&menu)
                    .show_menu_on_left_click(cfg!(target_os = "linux"))
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "open" => show_main(app),
                        "quit" => app.exit(0),
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_main(tray.app_handle());
                        }
                    });
                if let Some(icon) = app.default_window_icon().cloned() {
                    builder = builder.icon(icon);
                }
                builder.build(app)?;
                Ok(())
            })()
            .is_ok();

            app.manage(AppState {
                home,
                config_path,
                config: Mutex::new(config),
                archive_lock: Mutex::new(()),
                tray_available,
            });

            // 后台定时检查 Gitee OAuth 令牌，快过期或已过期时自动刷新
            let refresh_app = app.handle().clone();
            std::thread::spawn(move || loop {
                let config = refresh_app
                    .state::<AppState>()
                    .config
                    .lock()
                    .unwrap()
                    .oauth
                    .clone();
                let wait = match oauth::ensure_gitee_token(&config) {
                    Ok(_) => Duration::from_secs(60),
                    Err(_) => Duration::from_secs(300),
                };
                std::thread::sleep(wait);
            });

            if !tray_available || !std::env::args().any(|arg| arg == "--hidden") {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<AppState>().tray_available
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            platform_info,
            open_releases_page,
            scan_library,
            add_project,
            update_project,
            remove_project,
            set_skill_scope,
            reconcile_links,
            reveal_project,
            organize_skill,
            set_central_root,
            create_link,
            remove_link,
            replace_with_link,
            merge_copies,
            remove_orphans,
            add_skill,
            add_skill_repo,
            archive_skill,
            restore_skill,
            delete_archived,
            check_updates,
            update_skill,
            attach_source,
            sync_status,
            connect_remote,
            sync_now,
            list_skill_dir,
            read_skill_file,
            reveal_skill,
            reveal_agent,
            market_catalog,
            market_account,
            get_market_repo,
            set_market_repo,
            market_install,
            market_publish,
            market_withdraw,
            oauth_status,
            set_oauth_app,
            oauth_github_start,
            oauth_github_poll,
            oauth_gitee_login,
            oauth_gitee_refresh,
            oauth_logout
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod organization_tests {
    use super::*;

    #[test]
    fn preferences_survive_restart_archive_and_restore_and_stay_with_library() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let root = home.join("skills");
        let path = home.join("config.json");
        fs::create_dir_all(root.join("one")).unwrap();
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({"centralRoot":root})).unwrap(),
        )
        .unwrap();
        let start = || AppState {
            home: home.to_owned(),
            config_path: path.clone(),
            config: Mutex::new(load_config(&path, &root)),
            archive_lock: Mutex::new(()),
            tray_available: true,
        };
        let state = start();
        let library = root.to_str().unwrap();
        state
            .organize(library, "one", Some(" 开发 ".into()), None)
            .unwrap();
        state.organize(library, "one", None, Some(true)).unwrap();
        let state = start();
        let saved = state.scan(&root).skills[0].organization.clone();
        assert_eq!(saved.category, "开发");
        assert!(saved.favorite);
        scan::archive_skill(&root, home, "one", &[]).unwrap();
        assert_eq!(state.scan(&root).archived[0].organization, saved);
        scan::restore_skill(&root, "one").unwrap();
        assert_eq!(state.scan(&root).skills[0].organization, saved);
        let other = home.join("other");
        fs::create_dir_all(other.join("one")).unwrap();
        assert_eq!(
            state.scan(&other).skills[0].organization,
            Default::default()
        );
        assert!(
            state
                .organize(other.to_str().unwrap(), "one", None, Some(false))
                .is_err()
        );
        state
            .organize(library, "one", Some(String::new()), Some(false))
            .unwrap();
        assert_eq!(
            start().scan(&root).skills[0].organization,
            Default::default()
        );
    }
}

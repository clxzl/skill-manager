use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::scan::{self, AgentInfo, SkillStatus};
use crate::AppError;

/// 技能作用域：默认全局；可按项目标签或指定项目投放链接。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum SkillScope {
    #[default]
    Global,
    Tags {
        #[serde(default)]
        tags: Vec<String>,
    },
    Projects {
        #[serde(default)]
        projects: Vec<String>,
    },
}

impl SkillScope {
    pub fn normalized(self) -> Self {
        match self {
            SkillScope::Global => SkillScope::Global,
            SkillScope::Tags { tags } => SkillScope::Tags {
                tags: normalize_list(tags),
            },
            SkillScope::Projects { projects } => SkillScope::Projects {
                projects: normalize_list(projects),
            },
        }
    }

    pub fn is_global(&self) -> bool {
        matches!(self, SkillScope::Global)
    }

    fn matches(&self, project: &Project) -> bool {
        match self {
            SkillScope::Global => false,
            SkillScope::Tags { tags } => {
                !tags.is_empty() && tags.iter().any(|tag| project.tags.contains(tag))
            }
            SkillScope::Projects { projects } => projects.contains(&project.id),
        }
    }
}

fn normalize_list(items: Vec<String>) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    for item in items {
        let value = item.trim();
        if !value.is_empty() {
            set.insert(value.to_owned());
        }
    }
    set.into_iter().collect()
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    normalize_list(tags)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// 空表示使用本机已安装且支持项目级目录的全部 Agent
    #[serde(default)]
    pub agents: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLink {
    pub skill: String,
    pub agent: String,
    /// link | missing | conflict
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub id: String,
    pub name: String,
    pub path: String,
    pub tags: Vec<String>,
    pub agents: Vec<String>,
    pub exists: bool,
    /// 按当前作用域匹配到该项目的技能
    pub skills: Vec<String>,
    pub links: Vec<ProjectLink>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconcileReport {
    pub created: usize,
    pub removed: usize,
    pub conflicts: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeResult {
    pub scan: scan::ScanResult,
    pub created: usize,
    pub removed: usize,
    pub conflicts: Vec<String>,
    pub warnings: Vec<String>,
}

impl From<(scan::ScanResult, ReconcileReport)> for ScopeResult {
    fn from((scan, report): (scan::ScanResult, ReconcileReport)) -> Self {
        Self {
            scan,
            created: report.created,
            removed: report.removed,
            conflicts: report.conflicts,
            warnings: report.warnings,
        }
    }
}

pub fn validate_project_path(root: &Path, raw: &str) -> Result<PathBuf, AppError> {
    let path = PathBuf::from(raw.trim());
    if !path.is_absolute() || !path.is_dir() {
        return Err(AppError::Msg("请选择一个存在的项目文件夹".into()));
    }
    let canonical = fs::canonicalize(&path)?;
    if let Ok(central) = fs::canonicalize(root) {
        if canonical == central || canonical.starts_with(&central) {
            return Err(AppError::Msg("项目目录不能位于中央库内".into()));
        }
        if central.starts_with(&canonical) {
            return Err(AppError::Msg("项目目录不能包含中央库".into()));
        }
    }
    Ok(canonical)
}

pub fn normalize_project_agents(agents: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = normalize_list(agents)
        .into_iter()
        .filter(|id| scan::agent_project_level(id))
        .collect();
    out.sort();
    out
}

pub fn normalize_project_tags(tags: Vec<String>) -> Vec<String> {
    normalize_tags(tags)
}

/// Windows canonicalize 会带 \\?\ 前缀，存储与展示时去掉
pub fn clean_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        text.into_owned()
    }
}

fn canonical_project_path(path: &str) -> Option<PathBuf> {
    let path = fs::canonicalize(path).ok()?;
    path.is_dir().then_some(path)
}

/// 项目中某个 Agent 的技能目录；拒绝经过链接重定向，避免写到项目外。
fn project_skill_dir(project_root: &Path, base: &str) -> Result<PathBuf, String> {
    let agent_dir = project_root.join(base);
    if let Ok(meta) = fs::symlink_metadata(&agent_dir)
        && meta.file_type().is_symlink()
    {
        return Err(format!("项目中的 {base} 是链接，已跳过"));
    }
    let dir = agent_dir.join("skills");
    if let Ok(meta) = fs::symlink_metadata(&dir)
        && meta.file_type().is_symlink()
    {
        return Err(format!("项目中的 {base}/skills 是链接，已跳过"));
    }
    Ok(dir)
}

fn is_managed_link(link: &Path, target: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(link) else {
        return false;
    };
    if !meta.file_type().is_symlink() {
        return false;
    }
    if fs::canonicalize(link).ok().as_deref() == Some(target) {
        return true;
    }
    // 目标已归档等情况下 canonicalize 失败，用原始链接目标兜底判断
    fs::read_link(link).ok().is_some_and(|raw| {
        let raw = raw.to_string_lossy();
        let raw = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        let expected = target.to_string_lossy();
        let expected = expected.strip_prefix(r"\\?\").unwrap_or(&expected);
        #[cfg(windows)]
        {
            raw.eq_ignore_ascii_case(expected)
        }
        #[cfg(not(windows))]
        {
            raw == expected
        }
    })
}

fn remove_link_entry(link: &Path) -> Result<(), AppError> {
    fs::remove_dir(link)
        .or_else(|_| fs::remove_file(link))
        .map_err(AppError::from)
}

fn desired_project_agents(project: &Project, installed: &[AgentInfo]) -> Vec<AgentInfo> {
    installed
        .iter()
        .filter(|agent| {
            agent.project_level
                && (project.agents.is_empty() || project.agents.contains(&agent.id))
        })
        .cloned()
        .collect()
}

fn project_matches(scope: &SkillScope, project: &Project) -> bool {
    scope.matches(project)
}

const EXCLUDE_START: &str = "# skill-manager project links (local only)";
const EXCLUDE_END: &str = "# end skill-manager project links";

/// 只写入项目本地的 .git/info/exclude，不改动被跟踪的 .gitignore
fn update_git_exclude(project_root: &Path, patterns: &[String]) {
    let git_dir = project_root.join(".git");
    if !git_dir.is_dir() {
        return;
    }
    let info = git_dir.join("info");
    if fs::create_dir_all(&info).is_err() {
        return;
    }
    let path = info.join("exclude");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed == EXCLUDE_START {
            inside = true;
            continue;
        }
        if trimmed == EXCLUDE_END {
            inside = false;
            continue;
        }
        if !inside {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|line| line.trim().is_empty()) {
        kept.pop();
    }
    let mut content = kept.join("\n");
    if !patterns.is_empty() {
        if !content.is_empty() {
            content.push('\n');
        }
        content.push_str(EXCLUDE_START);
        content.push('\n');
        for pattern in patterns {
            content.push_str(pattern);
            content.push('\n');
        }
        content.push_str(EXCLUDE_END);
        content.push('\n');
    } else if !content.is_empty() {
        content.push('\n');
    }
    let _ = fs::write(path, content);
}

pub fn reconcile(
    root: &Path,
    home: &Path,
    projects: &[Project],
    scopes: &BTreeMap<String, SkillScope>,
) -> ReconcileReport {
    let mut report = ReconcileReport::default();
    let central = scan::central_index(root);
    let installed = scan::agents(home, root);

    // 1. 非全局技能：移除所有全局 Agent 目录中由本应用创建的链接
    for (name, target) in &central {
        let scope = scopes.get(name).cloned().unwrap_or_default();
        if scope.is_global() {
            continue;
        }
        for agent in &installed {
            let link = Path::new(&agent.dir).join(name);
            if is_managed_link(&link, target) && remove_link_entry(&link).is_ok() {
                report.removed += 1;
            }
        }
    }

    // 2. 项目级技能：按标签/指定项目对齐项目目录中的链接
    for project in projects {
        let Some(project_root) = canonical_project_path(&project.path) else {
            report
                .warnings
                .push(format!("项目 {} 的目录不存在：{}", project.name, project.path));
            continue;
        };
        let desired_skills: BTreeSet<String> = central
            .iter()
            .filter(|(name, _)| {
                let scope = scopes.get(*name).cloned().unwrap_or_default();
                project_matches(&scope, project)
            })
            .map(|(name, _)| name.clone())
            .collect();
        let mut desired_agent_ids: BTreeSet<String> = desired_project_agents(project, &installed)
            .into_iter()
            .map(|agent| agent.id)
            .collect();
        let mut exclude_patterns: BTreeSet<String> = BTreeSet::new();

        // 清理项目下所有支持项目级目录的 Agent 目录中的过期托管链接
        for (agent_id, _, _, _, project_base, project_level) in scan::CATALOG {
            if !project_level {
                continue;
            }
            let Ok(dir) = project_skill_dir(&project_root, project_base) else {
                continue;
            };
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let keep_agent = desired_agent_ids.contains(agent_id);
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(target) = central.get(&name) else {
                    continue;
                };
                let path = entry.path();
                if !is_managed_link(&path, target) {
                    continue;
                }
                if keep_agent && desired_skills.contains(&name) {
                    exclude_patterns.insert(format!("/{project_base}/skills/{name}"));
                    continue;
                }
                if remove_link_entry(&path).is_ok() {
                    report.removed += 1;
                }
            }
        }

        // 仅对选中的 Agent 创建缺失链接
        for agent in &installed {
            if !agent.project_level || !desired_agent_ids.contains(&agent.id) {
                continue;
            }
            let Some(base) = scan::agent_project_base(&agent.id) else {
                continue;
            };
            let dir = match project_skill_dir(&project_root, base) {
                Ok(dir) => dir,
                Err(message) => {
                    report.warnings.push(format!("{}：{message}", project.name));
                    desired_agent_ids.remove(&agent.id);
                    continue;
                }
            };
            if desired_skills.is_empty() {
                continue;
            }
            if !dir.exists() && fs::create_dir_all(&dir).is_err() {
                report
                    .warnings
                    .push(format!("{}：无法创建目录 {}", project.name, dir.display()));
                continue;
            }
            if fs::canonicalize(&dir)
                .map(|canon| !canon.starts_with(&project_root))
                .unwrap_or(true)
            {
                report
                    .warnings
                    .push(format!("{}：技能目录不在项目内，已跳过", project.name));
                continue;
            }
            for skill in &desired_skills {
                let Some(target) = central.get(skill) else {
                    continue;
                };
                let link = dir.join(skill);
                if fs::symlink_metadata(&link).is_ok() {
                    if is_managed_link(&link, target) {
                        exclude_patterns.insert(format!("/{base}/skills/{skill}"));
                    } else {
                        report.conflicts.push(format!(
                            "{}：{} 已存在同名条目，已跳过 {skill}",
                            project.name,
                            link.display()
                        ));
                    }
                    continue;
                }
                match scan::make_link(target, &link) {
                    Ok(()) => {
                        report.created += 1;
                        exclude_patterns.insert(format!("/{base}/skills/{skill}"));
                    }
                    Err(error) => report.conflicts.push(format!(
                        "{}：为 {skill} 创建链接失败：{error}",
                        project.name
                    )),
                }
            }
        }
        let patterns: Vec<String> = exclude_patterns.into_iter().collect();
        update_git_exclude(&project_root, &patterns);
    }
    report
}

/// 移除某个项目中由本应用创建的所有技能链接（删除项目记录时使用）
pub fn unlink_project(root: &Path, project: &Project) -> usize {
    let Some(project_root) = canonical_project_path(&project.path) else {
        return 0;
    };
    let central = scan::central_index(root);
    let mut removed = 0;
    for (_, _, _, _, base, project_level) in scan::CATALOG {
        if !project_level {
            continue;
        }
        let Ok(dir) = project_skill_dir(&project_root, base) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(target) = central.get(&name) else {
                continue;
            };
            let path = entry.path();
            if is_managed_link(&path, target) && remove_link_entry(&path).is_ok() {
                removed += 1;
            }
        }
    }
    update_git_exclude(&project_root, &[]);
    removed
}

/// 技能归档时清理已登记项目中的链接
pub fn unlink_skill_from_projects(projects: &[Project], skill: &str, target: &Path) -> usize {
    let mut removed = 0;
    for project in projects {
        let Some(project_root) = canonical_project_path(&project.path) else {
            continue;
        };
        let mut patterns = Vec::new();
        for (_, _, _, _, base, project_level) in scan::CATALOG {
            if !project_level {
                continue;
            }
            let Ok(dir) = project_skill_dir(&project_root, base) else {
                continue;
            };
            let link = dir.join(skill);
            if is_managed_link(&link, target) {
                if remove_link_entry(&link).is_ok() {
                    removed += 1;
                } else {
                    patterns.push(format!("/{base}/skills/{skill}"));
                }
            }
        }
        update_git_exclude(&project_root, &patterns);
    }
    removed
}

pub fn project_views(
    root: &Path,
    home: &Path,
    projects: &[Project],
    scopes: &BTreeMap<String, SkillScope>,
) -> Vec<ProjectView> {
    let central = scan::central_index(root);
    let installed = scan::agents(home, root);
    projects
        .iter()
        .map(|project| {
            let project_root = canonical_project_path(&project.path);
            let exists = project_root.is_some();
            let skills: Vec<String> = central
                .keys()
                .filter(|name| {
                    let scope = scopes.get(*name).cloned().unwrap_or_default();
                    project_matches(&scope, project)
                })
                .cloned()
                .collect();
            let mut links = Vec::new();
            if let Some(project_root) = &project_root {
                let agents = desired_project_agents(project, &installed);
                for skill in &skills {
                    let Some(target) = central.get(skill) else {
                        continue;
                    };
                    for agent in &agents {
                        let Some(base) = scan::agent_project_base(&agent.id) else {
                            continue;
                        };
                        let dir = match project_skill_dir(project_root, base) {
                            Ok(dir) => dir,
                            Err(_) => continue,
                        };
                        let link = dir.join(skill);
                        let status = match fs::symlink_metadata(&link) {
                            Err(_) => "missing",
                            Ok(_) if is_managed_link(&link, target) => "link",
                            Ok(_) => "conflict",
                        };
                        links.push(ProjectLink {
                            skill: skill.clone(),
                            agent: agent.id.clone(),
                            status: status.to_owned(),
                        });
                    }
                }
            }
            ProjectView {
                id: project.id.clone(),
                name: project.name.clone(),
                path: project.path.clone(),
                tags: project.tags.clone(),
                agents: project.agents.clone(),
                exists,
                skills,
                links,
            }
        })
        .collect()
}

/// 供测试与调用方判断项目链接状态的小工具
#[allow(dead_code)]
pub fn link_status(link: &Path, root: &Path, skill: &str) -> Option<SkillStatus> {
    let target = fs::canonicalize(root.join(skill)).ok()?;
    let meta = fs::symlink_metadata(link).ok()?;
    if !meta.file_type().is_symlink() {
        return Some(SkillStatus::Copy);
    }
    Some(if is_managed_link(link, &target) {
        SkillStatus::Link
    } else {
        SkillStatus::None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("central");
        fs::create_dir_all(root.join("alpha")).unwrap();
        fs::write(root.join("alpha/SKILL.md"), "alpha").unwrap();
        fs::create_dir_all(root.join("beta")).unwrap();
        fs::write(root.join("beta/SKILL.md"), "beta").unwrap();
        fs::create_dir_all(tmp.path().join(".claude/skills")).unwrap();
        let alpha = fs::canonicalize(root.join("alpha")).unwrap();
        scan::make_link(&alpha, &tmp.path().join(".claude/skills/alpha")).unwrap();
        tmp
    }

    fn scopes(items: &[(&str, SkillScope)]) -> BTreeMap<String, SkillScope> {
        items
            .iter()
            .map(|(name, scope)| ((*name).to_owned(), scope.clone()))
            .collect()
    }

    fn project(_tmp: &tempfile::TempDir, id: &str, path: PathBuf, tags: &[&str]) -> Project {
        fs::create_dir_all(&path).unwrap();
        fs::create_dir_all(path.join(".git/info")).unwrap();
        Project {
            id: id.to_owned(),
            name: id.to_owned(),
            path: path.to_string_lossy().into_owned(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            agents: Vec::new(),
        }
    }

    #[test]
    fn tag_scope_moves_link_from_global_to_matching_projects() {
        let tmp = setup();
        let root = tmp.path().join("central");
        let home = tmp.path();
        let proj_a = project(&tmp, "a", tmp.path().join("proj-a"), &["backend"]);
        let proj_b = project(&tmp, "b", tmp.path().join("proj-b"), &["frontend"]);
        let projects = vec![proj_a, proj_b];
        let scopes = scopes(&[(
            "alpha",
            SkillScope::Tags {
                tags: vec!["backend".into()],
            },
        )]);
        let report = reconcile(&root, home, &projects, &scopes);

        assert_eq!(report.removed, 1);
        assert_eq!(report.created, 1);
        assert!(
            !tmp.path().join(".claude/skills/alpha").exists(),
            "全局链接应被移除"
        );
        assert!(
            tmp.path().join("proj-a/.claude/skills/alpha").is_symlink(),
            "匹配标签的项目应建立链接"
        );
        assert!(!tmp.path().join("proj-b/.claude/skills/alpha").exists());
        let exclude = fs::read_to_string(tmp.path().join("proj-a/.git/info/exclude")).unwrap();
        assert!(exclude.contains("/.claude/skills/alpha"));
    }

    #[test]
    fn opencode_uses_xdg_global_dir_and_project_opencode_dir() {
        let tmp = setup();
        let root = tmp.path().join("central");
        let home = tmp.path();
        fs::create_dir_all(home.join(".config/opencode/skills")).unwrap();
        let installed = scan::agents(home, &root);
        let opencode = installed
            .iter()
            .find(|agent| agent.id == "opencode")
            .expect("应识别已安装的 OpenCode");
        assert!(opencode.project_level);
        assert_eq!(opencode.project_base, ".opencode");
        assert!(
            opencode
                .dir
                .replace('\\', "/")
                .ends_with(".config/opencode/skills")
        );

        let proj = project(&tmp, "a", tmp.path().join("proj-a"), &["backend"]);
        let projects = vec![proj];
        let scoped = scopes(&[(
            "alpha",
            SkillScope::Tags {
                tags: vec!["backend".into()],
            },
        )]);
        reconcile(&root, home, &projects, &scoped);

        assert!(tmp.path().join("proj-a/.opencode/skills/alpha").is_symlink());
        assert!(!tmp.path().join("proj-a/.config/opencode").exists());
        let exclude = fs::read_to_string(tmp.path().join("proj-a/.git/info/exclude")).unwrap();
        assert!(exclude.contains("/.opencode/skills/alpha"));
    }

    #[test]
    fn global_scope_removes_project_links_and_never_overwrites_real_dirs() {
        let tmp = setup();
        let root = tmp.path().join("central");
        let home = tmp.path();
        let proj = project(&tmp, "a", tmp.path().join("proj-a"), &["backend"]);
        let projects = vec![proj];
        let project_dir = tmp.path().join("proj-a/.claude/skills");
        fs::create_dir_all(project_dir.join("beta")).unwrap();
        fs::write(project_dir.join("beta/SKILL.md"), "real copy").unwrap();

        let scoped = scopes(&[(
            "alpha",
            SkillScope::Projects {
                projects: vec!["a".into()],
            },
        )]);
        reconcile(&root, home, &projects, &scoped);
        assert!(project_dir.join("alpha").is_symlink());

        let report = reconcile(&root, home, &projects, &scopes(&[("alpha", SkillScope::Global)]));
        assert!(!project_dir.join("alpha").exists());
        assert_eq!(report.removed, 1);
        let exclude = fs::read_to_string(tmp.path().join("proj-a/.git/info/exclude")).unwrap();
        assert!(!exclude.contains("/.claude/skills/alpha"));

        let conflict = scopes(&[(
            "beta",
            SkillScope::Projects {
                projects: vec!["a".into()],
            },
        )]);
        let report = reconcile(&root, home, &projects, &conflict);
        assert!(report.conflicts.iter().any(|msg| msg.contains("beta")));
        assert_eq!(
            fs::read_to_string(project_dir.join("beta/SKILL.md")).unwrap(),
            "real copy"
        );
    }

    #[test]
    fn removing_project_unlinks_only_managed_links() {
        let tmp = setup();
        let root = tmp.path().join("central");
        let home = tmp.path();
        let proj = project(&tmp, "a", tmp.path().join("proj-a"), &["backend"]);
        let project_dir = tmp.path().join("proj-a/.claude/skills");
        fs::create_dir_all(project_dir.join("alpha")).unwrap();
        fs::write(project_dir.join("alpha/SKILL.md"), "keep").unwrap();
        let scopes = scopes(&[(
            "alpha",
            SkillScope::Tags {
                tags: vec!["backend".into()],
            },
        )]);
        // 同名真实目录存在，不应覆盖
        reconcile(&root, home, &[proj.clone()], &scopes);
        assert!(!project_dir.join("alpha").is_symlink());
        assert_eq!(
            fs::read_to_string(project_dir.join("alpha/SKILL.md")).unwrap(),
            "keep"
        );
        assert_eq!(unlink_project(&root, &proj), 0);
    }

    #[test]
    fn unlink_skill_from_projects_removes_links_after_archive() {
        let tmp = setup();
        let root = tmp.path().join("central");
        let proj = project(&tmp, "a", tmp.path().join("proj-a"), &["backend"]);
        let scopes = scopes(&[(
            "alpha",
            SkillScope::Tags {
                tags: vec!["backend".into()],
            },
        )]);
        reconcile(&root, tmp.path(), &[proj.clone()], &scopes);
        let link = tmp.path().join("proj-a/.claude/skills/alpha");
        assert!(link.is_symlink());
        let target = fs::canonicalize(root.join("alpha")).unwrap();
        let archive = tmp.path().join("archive");
        fs::create_dir_all(&archive).unwrap();
        fs::rename(root.join("alpha"), archive.join("alpha")).unwrap();
        assert_eq!(unlink_skill_from_projects(&[proj], "alpha", &target), 1);
        assert!(fs::symlink_metadata(&link).is_err());
        let exclude = fs::read_to_string(tmp.path().join("proj-a/.git/info/exclude")).unwrap();
        assert!(!exclude.contains("/.claude/skills/alpha"));
    }

    #[test]
    fn reconcile_ignores_symlinked_agent_dir_and_missing_project() {
        let tmp = setup();
        let root = tmp.path().join("central");
        let project_root = tmp.path().join("proj-a");
        fs::create_dir_all(&project_root).unwrap();
        fs::create_dir_all(tmp.path().join("proj-a/.claude/skills")).unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::remove_dir(project_root.join(".claude/skills")).unwrap();
        scan::make_link(&outside, &project_root.join(".claude/skills")).unwrap();
        let proj = Project {
            id: "a".into(),
            name: "a".into(),
            path: project_root.to_string_lossy().into_owned(),
            tags: vec!["x".into()],
            agents: Vec::new(),
        };
        let missing = Project {
            id: "b".into(),
            name: "b".into(),
            path: tmp.path().join("nope").to_string_lossy().into_owned(),
            tags: vec!["x".into()],
            agents: Vec::new(),
        };
        let scopes = scopes(&[(
            "alpha",
            SkillScope::Tags {
                tags: vec!["x".into()],
            },
        )]);
        let report = reconcile(&root, tmp.path(), &[proj, missing], &scopes);
        assert!(report.warnings.iter().any(|msg| msg.contains("链接")));
        assert!(report.warnings.iter().any(|msg| msg.contains("不存在")));
        assert!(!outside.join("alpha").exists());
    }
}

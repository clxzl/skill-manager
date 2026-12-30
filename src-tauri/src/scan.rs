use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::{sync, upstream, AppError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillStatus {
    Link,
    Copy,
    Source,
    None,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: String,
    pub name: String,
    pub abbr: String,
    pub dir: String,
    pub project_base: String,
    pub project_level: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub size_bytes: u64,
    pub files: u64,
    pub modified: i64,
    pub agents: BTreeMap<String, SkillStatus>,
    pub source: Option<upstream::SourceInfo>,
    pub directory_link: bool,
    #[serde(flatten)]
    pub organization: SkillOrganization,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct SkillOrganization {
    pub category: String,
    pub favorite: bool,
    pub scope: crate::scope::SkillScope,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanLink {
    pub agent: String,
    pub name: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StraySkill {
    pub agent: String,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub home: String,
    pub central_root: String,
    pub archive_root: String,
    pub agents: Vec<AgentInfo>,
    pub skills: Vec<SkillInfo>,
    pub archived: Vec<SkillInfo>,
    pub orphans: Vec<OrphanLink>,
    pub strays: Vec<StraySkill>,
    pub projects: Vec<crate::scope::ProjectView>,
}

/// Agent 目录定义：(id, 名称, 缩写, 全局目录, 项目内目录, 是否支持项目级作用域)
pub(crate) const CATALOG: [(&str, &str, &str, &str, &str, bool); 12] = [
    ("claude", "Claude Code", "CC", ".claude", ".claude", true),
    ("codex", "Codex", "X", ".codex", ".codex", true),
    ("qoder", "Qoder", "Q", ".qoder", ".qoder", true),
    ("qoder-cn", "Qoder CN", "QC", ".qoder-cn", ".qoder-cn", true),
    ("cursor", "Cursor", "C", ".cursor", ".cursor", true),
    ("zcode", "Zcode", "Z", ".zcode", ".zcode", false),
    ("deepseek", "DeepSeek Harness", "DS", ".dsh", ".dsh", false),
    ("workbuddy", "Workbuddy", "WB", ".workbuddy", ".workbuddy", false),
    ("workbuddy-ai", "Workbuddy AI", "WA", ".workbuddy-ai", ".workbuddy-ai", false),
    ("trae", "Trae", "T", ".trae", ".trae", true),
    ("trae-cn", "Trae CN", "TC", ".trae-cn", ".trae-cn", true),
    ("opencode", "OpenCode", "OC", ".config/opencode", ".opencode", true),
];

pub(crate) fn agent_project_base(id: &str) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|(agent, ..)| *agent == id)
        .map(|(_, _, _, _, project_base, _)| *project_base)
}

pub(crate) fn agent_project_level(id: &str) -> bool {
    CATALOG
        .iter()
        .find(|(agent, ..)| *agent == id)
        .is_some_and(|(_, _, _, _, _, supported)| *supported)
}

pub fn agents(home: &Path, root: &Path) -> Vec<AgentInfo> {
    let central = fs::canonicalize(root).ok();
    CATALOG
        .iter()
        .filter_map(|(id, name, abbr, base, project_base, project_level)| {
            let base = home.join(base);
            if !base.is_dir() {
                return None;
            }
            let dir = base.join("skills");
            // skills 目录被整个链接到中央库时跳过，避免对中央库自身建链
            if central.is_some() && fs::canonicalize(&dir).ok() == central {
                return None;
            }
            Some(AgentInfo {
                id: id.to_string(),
                name: name.to_string(),
                abbr: abbr.to_string(),
                dir: dir.to_string_lossy().into_owned(),
                project_base: project_base.to_string(),
                project_level: *project_level,
            })
        })
        .collect()
}

pub fn scan(root: &Path, home: &Path) -> ScanResult {
    let agents = agents(home, root);
    let mut skills = scan_skills(root);
    let archive = archive_dir(root);
    let mut orphans = Vec::new();
    let mut strays = Vec::new();
    let central = central_index(root);

    for agent in &agents {
        let dir = Path::new(&agent.dir);
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if ft.is_symlink() {
                let managed = fs::canonicalize(&path)
                    .ok()
                    .zip(central.get(&name))
                    .is_some_and(|(target, known)| &target == known);
                if managed {
                    if let Some(skill) = skills.iter_mut().find(|s| s.name == name) {
                        skill.agents.insert(agent.id.clone(), SkillStatus::Link);
                    }
                    continue;
                }
                let target = fs::canonicalize(&path)
                    .or_else(|_| fs::read_link(&path))
                    .map(|p| {
                        let text = p.to_string_lossy().into_owned();
                        text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
                    })
                    .unwrap_or_default();
                orphans.push(OrphanLink {
                    agent: agent.id.clone(),
                    name,
                    target,
                });
            } else if ft.is_dir() {
                if let Some(skill) = skills.iter_mut().find(|s| s.name == name) {
                    let source = fs::canonicalize(&path).ok();
                    let status = if source
                        .as_ref()
                        .is_some_and(|p| central.values().any(|s| s.starts_with(p)))
                    {
                        SkillStatus::Source
                    } else {
                        SkillStatus::Copy
                    };
                    skill.agents.insert(agent.id.clone(), status);
                } else if path.join("SKILL.md").is_file() {
                    strays.push(StraySkill {
                        agent: agent.id.clone(),
                        name,
                        path: path.to_string_lossy().into_owned(),
                    });
                }
            }
        }
    }

    for skill in &mut skills {
        for agent in &agents {
            skill
                .agents
                .entry(agent.id.clone())
                .or_insert(SkillStatus::None);
        }
    }

    ScanResult {
        home: home.to_string_lossy().into_owned(),
        central_root: root.to_string_lossy().into_owned(),
        archive_root: archive.to_string_lossy().into_owned(),
        agents,
        skills,
        archived: scan_entries(&archive, true),
        orphans,
        strays,
        projects: Vec::new(),
    }
}

/// 归档目录与中央库同级，不随中央库同步
fn archive_dir(root: &Path) -> PathBuf {
    root.parent()
        .map(|parent| parent.join("archive"))
        .unwrap_or_else(|| root.join("archive"))
}

fn skill_description(path: &Path) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let text = text.trim_start_matches('\u{feff}');
    let mut body = text;
    if let Some(rest) = text.strip_prefix("---")
        && let Some(end) = rest.find("\n---")
    {
        let lines: Vec<&str> = rest[..end].lines().collect();
        if let Some(i) = lines.iter().position(|line| line.trim().starts_with("description:")) {
            let raw = lines[i].trim().strip_prefix("description:").unwrap_or("").trim();
            // YAML 折叠/块标量：description: > 之后的缩进行才是正文
            let value = if raw.starts_with('>') || raw.starts_with('|') {
                clean_inline(
                    &lines[i + 1..]
                        .iter()
                        .skip_while(|line| line.trim().is_empty())
                        .take_while(|line| line.starts_with(' ') || line.starts_with('\t'))
                        .map(|line| line.trim())
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            } else {
                clean_inline(raw)
            };
            if !value.is_empty() {
                return value;
            }
        }
        body = &rest[end + 4..];
    }
    body.lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty()
                && !line.starts_with('#')
                && !line.starts_with("```")
                && !line.starts_with("<!--")
                && !line.starts_with('>')
                && !line.starts_with('|')
        })
        .map(clean_inline)
        .unwrap_or_default()
}

fn clean_inline(text: &str) -> String {
    text.trim()
        .trim_matches('"')
        .trim_matches('\'')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 中央库中的技能条目允许是指向目录的链接（如 ego-browser 的 junction），
/// 判定时只跟随这一层；技能内部的链接仍不跟随，避免越出允许范围。
pub(crate) fn is_dir_entry(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|t| t.is_dir())
        || (entry.file_type().is_ok_and(|t| t.is_symlink())
            && fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()))
}

fn scan_skills(root: &Path) -> Vec<SkillInfo> {
    scan_entries(root, false)
}

fn scan_entries(root: &Path, archived: bool) -> Vec<SkillInfo> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut skills: Vec<SkillInfo> = entries
        .flatten()
        .filter(|entry| {
            (archived && entry.file_type().is_ok_and(is_directory_link)) || is_dir_entry(entry)
        })
        // 中央库即 Git 工作区，.git 不是技能
        .filter(|e| e.file_name() != ".git")
        .map(|entry| {
            let path = entry.path();
            let directory_link = entry.file_type().is_ok_and(is_directory_link);
            let archived_link = archived && directory_link;
            let (files, size_bytes, modified) = if archived_link {
                (0, 0, 0)
            } else {
                dir_stats(&path)
            };
            SkillInfo {
                name: entry.file_name().to_string_lossy().into_owned(),
                description: if archived_link {
                    String::new()
                } else {
                    skill_description(&path.join("SKILL.md"))
                },
                size_bytes,
                files,
                modified,
                agents: BTreeMap::new(),
                source: if archived_link {
                    None
                } else {
                    upstream::source_info(&path)
                },
                directory_link,
                organization: SkillOrganization::default(),
            }
        })
        .collect();
    skills.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    skills
}

fn dir_stats(dir: &Path) -> (u64, u64, i64) {
    let mut files = 0;
    let mut size = 0;
    let mut modified = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if entry.file_name() == upstream::SOURCE_FILE
                || entry.file_name() == upstream::MARKET_META_FILE
            {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
                continue;
            }
            files += 1;
            if let Ok(md) = entry.metadata() {
                size += md.len();
                if let Ok(time) = md.modified()
                    && let Ok(since) = time.duration_since(UNIX_EPOCH)
                {
                    modified = modified.max(since.as_secs() as i64);
                }
            }
        }
    }
    (files, size, modified)
}

pub(crate) fn central_index(root: &Path) -> HashMap<String, PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return HashMap::new();
    };
    entries
        .flatten()
        .filter(is_dir_entry)
        .filter_map(|entry| {
            fs::canonicalize(entry.path())
                .ok()
                .map(|p| (entry.file_name().to_string_lossy().into_owned(), p))
        })
        .collect()
}

pub(crate) fn valid_name(name: &str) -> bool {
    Path::new(name).file_name() == Some(std::ffi::OsStr::new(name))
        && !name.contains(['/', '\\', ':'])
        && !name.ends_with(['.', ' '])
        && !name.eq_ignore_ascii_case(".git")
        && !name.contains('\0')
}

fn entry_path(base: &Path, name: &str) -> Result<PathBuf, AppError> {
    if !valid_name(name) {
        return Err(AppError::Msg("无效的技能名".into()));
    }
    let canon_base = fs::canonicalize(base)
        .map_err(|_| AppError::Msg(format!("目录不可用：{}", base.display())))?;
    Ok(canon_base.join(name))
}

fn child_dir(base: &Path, name: &str) -> Result<PathBuf, AppError> {
    let entry = entry_path(base, name)?;
    let canon =
        fs::canonicalize(&entry).map_err(|_| AppError::Msg(format!("技能不存在：{name}")))?;
    if canon.parent() != entry.parent() || !canon.is_dir() {
        return Err(AppError::Msg("技能路径越界".into()));
    }
    Ok(canon)
}

/// 归档和恢复移动目录项本身。只解析父目录，最后一级允许是目录链接。
pub(crate) fn skill_entry(base: &Path, name: &str) -> Result<PathBuf, AppError> {
    let entry = entry_path(base, name)?;
    let kind = fs::symlink_metadata(&entry)?.file_type();
    if !kind.is_dir() && !is_directory_link(kind) {
        return Err(AppError::Msg(format!("不是技能目录：{name}")));
    }
    Ok(entry)
}

pub(crate) fn is_directory_link(kind: fs::FileType) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        kind.is_symlink_dir()
    }
    #[cfg(not(windows))]
    {
        kind.is_symlink()
    }
}

pub fn skill_dir(root: &Path, name: &str) -> Result<PathBuf, AppError> {
    child_dir(root, name)
}

const MAX_DIR_ENTRIES: usize = 2000;
const MAX_PREVIEW_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDirListing {
    pub entries: Vec<SkillEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillFileContent {
    pub path: String,
    pub size: u64,
    pub content: String,
    pub truncated: bool,
}

/// 列出技能内某个目录的直接子项，不跟随符号链接。
pub fn list_skill_dir(
    root: &Path,
    skill: &str,
    dir: Option<&str>,
) -> Result<SkillDirListing, AppError> {
    let base = skill_dir(root, skill)?;
    let target = match dir {
        Some(path) if !path.is_empty() => resolve_skill_path(&base, path)?,
        _ => base.clone(),
    };
    if !target.is_dir() {
        return Err(AppError::Msg("不是目录".into()));
    }
    let entries = fs::read_dir(&target).map_err(|_| AppError::Msg("无法读取目录".into()))?;
    let mut items = Vec::new();
    let mut truncated = false;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink()
            || entry.file_name() == upstream::SOURCE_FILE
            || entry.file_name() == upstream::MARKET_META_FILE
        {
            continue;
        }
        if !ft.is_dir() && !ft.is_file() {
            continue;
        }
        if items.len() >= MAX_DIR_ENTRIES {
            truncated = true;
            break;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(&base)
            .unwrap_or(&path)
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let md = entry.metadata().ok();
        let size = if ft.is_file() {
            md.as_ref().map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };
        let modified = md
            .and_then(|m| m.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_secs() as i64)
            .unwrap_or(0);
        items.push(SkillEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: rel,
            is_dir: ft.is_dir(),
            size,
            modified,
        });
    }
    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(SkillDirListing {
        entries: items,
        truncated,
    })
}

fn resolve_skill_path(base: &Path, path: &str) -> Result<PathBuf, AppError> {
    if path.contains('\0') {
        return Err(AppError::Msg("无效的文件路径".into()));
    }
    let mut rel = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => rel.push(part),
            _ => return Err(AppError::Msg("无效的文件路径".into())),
        }
    }
    let mut current = base.to_path_buf();
    for part in rel.iter() {
        current.push(part);
        let meta = fs::symlink_metadata(&current)
            .map_err(|_| AppError::Msg(format!("文件不存在：{path}")))?;
        if meta.file_type().is_symlink() {
            return Err(AppError::Msg("不读取符号链接".into()));
        }
    }
    let target = fs::canonicalize(&current)
        .map_err(|_| AppError::Msg(format!("文件不存在：{path}")))?;
    if !target.starts_with(base) {
        return Err(AppError::Msg("文件路径越界".into()));
    }
    Ok(target)
}

/// 读取技能内单个文本文件；过大时截断预览，二进制文件返回错误。
pub fn read_skill_file(
    root: &Path,
    skill: &str,
    path: &str,
) -> Result<SkillFileContent, AppError> {
    if path.is_empty() {
        return Err(AppError::Msg("无效的文件路径".into()));
    }
    let base = skill_dir(root, skill)?;
    let target = resolve_skill_path(&base, path)?;
    let meta = fs::metadata(&target)?;
    if !meta.is_file() {
        return Err(AppError::Msg(format!("不是文件：{path}")));
    }
    let size = meta.len();
    let mut bytes = Vec::new();
    fs::File::open(&target)?
        .take((MAX_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    let truncated = bytes.len() > MAX_PREVIEW_BYTES;
    if truncated {
        bytes.truncate(MAX_PREVIEW_BYTES);
    }
    if bytes.contains(&0) {
        return Err(AppError::Msg("这是二进制文件，无法以文本方式预览".into()));
    }
    let content = match std::str::from_utf8(&bytes) {
        Ok(text) => text.to_owned(),
        Err(error) if truncated && error.error_len().is_none() => {
            let valid = error.valid_up_to();
            String::from_utf8_lossy(&bytes[..valid]).into_owned()
        }
        Err(_) => return Err(AppError::Msg("文件不是 UTF-8 文本，无法预览".into())),
    };
    let content = content.trim_start_matches('\u{feff}').to_owned();
    Ok(SkillFileContent {
        path: path.to_owned(),
        size,
        content,
        truncated,
    })
}

fn find_agent(root: &Path, home: &Path, id: &str) -> Result<AgentInfo, AppError> {
    agents(home, root)
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| AppError::Msg(format!("未知 Agent：{id}")))
}

pub(crate) fn make_link(target: &Path, link: &Path) -> Result<(), AppError> {
    #[cfg(windows)]
    {
        junction::create(target, link)
            .map_err(|e| AppError::Msg(format!("创建链接失败：{e}")))
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).map_err(AppError::from)
    }
}

pub fn create_link(root: &Path, home: &Path, skill: &str, agent: &str) -> Result<(), AppError> {
    let target = skill_dir(root, skill)?;
    let agent = find_agent(root, home, agent)?;
    let dir = Path::new(&agent.dir);
    fs::create_dir_all(dir)?;
    let link = dir.join(skill);
    if fs::symlink_metadata(&link).is_ok() {
        return Err(AppError::Msg("目标位置已有同名条目".into()));
    }
    make_link(&target, &link)
}

/// 只删除指向中央库的链接；副本与外部链接一律不动
pub fn remove_link(root: &Path, home: &Path, skill: &str, agent: &str) -> Result<(), AppError> {
    let target = skill_dir(root, skill)?;
    let agent = find_agent(root, home, agent)?;
    let link = Path::new(&agent.dir).join(skill);
    let md = fs::symlink_metadata(&link).map_err(|_| AppError::Msg("未找到链接".into()))?;
    if !md.file_type().is_symlink()
        || fs::canonicalize(&link).ok().as_deref() != Some(target.as_path())
    {
        return Err(AppError::Msg("目标不是指向中央库的链接".into()));
    }
    fs::remove_dir(&link).or_else(|_| fs::remove_file(&link))?;
    Ok(())
}

pub fn replace_with_link(
    root: &Path,
    home: &Path,
    skill: &str,
    agent: &str,
) -> Result<(), AppError> {
    let target = skill_dir(root, skill)?;
    let agent = find_agent(root, home, agent)?;
    let link = Path::new(&agent.dir).join(skill);
    let md = fs::symlink_metadata(&link).map_err(|_| AppError::Msg("未找到独立副本".into()))?;
    if md.file_type().is_symlink() || !md.is_dir() {
        return Err(AppError::Msg("目标不是独立副本".into()));
    }
    trash::delete(&link).map_err(|e| AppError::Msg(format!("移到回收站失败：{e}")))?;
    make_link(&target, &link)
        .map_err(|e| AppError::Msg(format!("副本已移到回收站，但创建链接失败：{e}")))
}

pub fn merge_copies(root: &Path, home: &Path, skill: &str) -> Result<(), AppError> {
    let target = skill_dir(root, skill)?;
    for agent in agents(home, root) {
        let link = Path::new(&agent.dir).join(skill);
        let Ok(md) = fs::symlink_metadata(&link) else {
            continue;
        };
        if md.file_type().is_symlink() || !md.is_dir() {
            continue;
        }
        trash::delete(&link).map_err(|e| AppError::Msg(format!("移到回收站失败：{e}")))?;
        make_link(&target, &link)
            .map_err(|e| AppError::Msg(format!("副本已移到回收站，但创建链接失败：{e}")))?;
    }
    Ok(())
}

pub fn remove_orphans(root: &Path, home: &Path, agent: &str) -> Result<(), AppError> {
    let agent = find_agent(root, home, agent)?;
    let central = central_index(root);
    let dir = Path::new(&agent.dir);
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let managed = fs::canonicalize(entry.path())
            .ok()
            .zip(central.get(&name))
            .is_some_and(|(target, known)| &target == known);
        if managed {
            continue;
        }
        let path = entry.path();
        fs::remove_dir(&path).or_else(|_| fs::remove_file(&path))?;
    }
    Ok(())
}

pub fn add_skill(root: &Path, source: &str) -> Result<(), AppError> {
    let source = fs::canonicalize(source).map_err(|_| AppError::Msg("来源文件夹不存在".into()))?;
    if !source.is_dir() || !source.join("SKILL.md").is_file() {
        return Err(AppError::Msg("请选择包含 SKILL.md 的技能文件夹".into()));
    }
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| AppError::Msg("无效的技能文件夹".into()))?;
    install_dir(root, &source, &name)
}

fn install_dir(root: &Path, source: &Path, name: &str) -> Result<(), AppError> {
    let dest = root.join(name);
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(AppError::Msg(format!("中央库已有同名技能：{name}")));
    }
    fs::create_dir_all(root)?;
    if let Err(error) = copy_dir(source, &dest) {
        let _ = fs::remove_dir_all(&dest);
        return Err(error);
    }
    Ok(())
}

/// 解析「技能名@owner/repo」、owner/repo 或 https:// 仓库地址，返回（可选技能名, 克隆地址, 仓库名）
pub(crate) fn parse_repo_input(input: &str) -> Result<(Option<String>, String, String), AppError> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AppError::Msg("请输入仓库地址".into()));
    }
    let mut name: Option<String> = None;
    let mut source = input;
    if let Some(at) = input.find('@') {
        let (head, tail) = (&input[..at], &input[at + 1..]);
        let tail_is_repo = tail.starts_with("https://")
            || tail.starts_with("file://")
            || (!tail.contains(':')
                && !tail.contains('@')
                && !tail.starts_with('-')
                && tail.split('/').filter(|s| !s.is_empty()).count() == 2);
        if tail_is_repo && !head.is_empty() && !head.contains('/') {
            name = Some(head.to_string());
            source = tail;
        }
    }
    let (url, repo_name) = if let Some(rest) = source.strip_prefix("https://") {
        if rest.contains('@') {
            return Err(AppError::Msg("请不要把令牌写进仓库地址".into()));
        }
        let mut segments = rest.split('/').filter(|s| !s.is_empty());
        let host = segments.next().unwrap_or_default();
        let owner = segments.next().unwrap_or_default();
        let repo = segments.next().unwrap_or_default().trim_end_matches(".git");
        if host.is_empty() || owner.is_empty() || repo.is_empty() {
            return Err(AppError::Msg("无法识别仓库地址，支持 https:// 链接或 owner/repo".into()));
        }
        (format!("https://{host}/{owner}/{repo}"), repo.to_string())
    } else if source.starts_with("file://") {
        let repo_name = source
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .trim_end_matches(".git")
            .to_string();
        if repo_name.is_empty() {
            return Err(AppError::Msg("无法识别 file:// 仓库名".into()));
        }
        (source.to_string(), repo_name)
    } else if !source.contains("://") {
        let parts: Vec<&str> = source.split('/').collect();
        if parts.len() != 2 || parts.iter().any(|p| p.is_empty()) || source.contains(':') {
            return Err(AppError::Msg("无法识别仓库地址，支持 https:// 链接或 owner/repo".into()));
        }
        let repo = parts[1].trim_end_matches(".git");
        (format!("https://github.com/{}/{}", parts[0], repo), repo.to_string())
    } else {
        return Err(AppError::Msg("仅支持 https:// 的 Git 仓库地址".into()));
    };
    Ok((name, url, repo_name))
}

/// 从 Git 仓库浅克隆并安装技能，返回结果描述
pub fn add_skill_from_repo(root: &Path, input: &str) -> Result<String, AppError> {
    let (preferred, url, repo_name) = parse_repo_input(input)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 + d.as_secs())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("skill-manager-clone-{nanos}"));
    let _ = fs::remove_dir_all(&tmp);
    let out = sync::git_command()
        .args(["clone", "--depth", "1", "--quiet"])
        .arg(&url)
        .arg(&tmp)
        .stdin(Stdio::null())
        .output();
    let result = match out {
        Ok(out) if out.status.success() => {
            install_from_clone(root, &tmp, &repo_name, &url, preferred.as_deref())
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            let message = stderr
                .lines()
                .map(str::trim)
                .rfind(|line| !line.is_empty())
                .unwrap_or("Git 命令失败");
            Err(AppError::Msg(format!("克隆仓库失败：{message}")))
        }
        Err(_) => Err(AppError::Msg(sync::GIT_MISSING_MSG.into())),
    };
    let _ = fs::remove_dir_all(&tmp);
    result
}

pub(crate) fn repo_candidates(
    clone: &Path,
    repo_name: &str,
) -> Result<Vec<(String, PathBuf)>, AppError> {
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    if clone.join("SKILL.md").is_file() {
        candidates.push((repo_name.to_string(), clone.to_path_buf()));
    }
    let skills_dir = clone.join("skills");
    if skills_dir.is_dir() {
        for entry in fs::read_dir(&skills_dir)?.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !candidates.iter().any(|(n, _)| *n == name)
                && clone.join("skills").join(&name).join("SKILL.md").is_file()
            {
                candidates.push((name, entry.path()));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(candidates)
}

fn install_from_clone(
    root: &Path,
    clone: &Path,
    repo_name: &str,
    repo: &str,
    preferred: Option<&str>,
) -> Result<String, AppError> {
    let candidates = repo_candidates(clone, repo_name)?;
    if candidates.is_empty() {
        return Err(AppError::Msg("仓库里没有找到 SKILL.md".into()));
    }
    let chosen: Vec<(String, PathBuf)> = match preferred {
        Some(name) => vec![candidates
            .iter()
            .find(|(n, _)| n == name)
            .ok_or_else(|| {
                let names: Vec<&str> = candidates.iter().map(|(n, _)| n.as_str()).collect();
                AppError::Msg(format!("仓库里没有技能 {name}，可用：{}", names.join("、")))
            })?
            .clone()],
        None => candidates,
    };
    for (name, _) in &chosen {
        if fs::symlink_metadata(root.join(name)).is_ok() {
            return Err(AppError::Msg(format!("中央库已有同名技能：{name}")));
        }
    }
    let commit = upstream::head_commit(clone).ok();
    for (name, dir) in &chosen {
        install_dir(root, dir, name)?;
        if let Some(commit) = &commit {
            let subdir = dir
                .strip_prefix(clone)
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let dest = root.join(name);
            let source = upstream::SkillSource {
                repo: repo.to_string(),
                subdir,
                commit: commit.clone(),
                files: upstream::hash_files(&dest).unwrap_or_default(),
            };
            let _ = upstream::write_source(&dest, &source);
        }
    }
    let names: Vec<&str> = chosen.iter().map(|(n, _)| n.as_str()).collect();
    if names.len() == 1 {
        Ok(format!("已安装技能 {}", names[0]))
    } else {
        Ok(format!("已安装 {} 个技能：{}", names.len(), names.join("、")))
    }
}

pub(crate) fn copy_dir(from: &Path, to: &Path) -> Result<(), AppError> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink()
            || entry.file_name() == ".git"
            || entry.file_name() == upstream::MARKET_META_FILE
        {
            continue; // 链接可能指向库外，.git 与市场发布元数据不属于技能内容
        }
        let dest = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

fn checked_archive_dir(root: &Path, create: bool) -> Result<PathBuf, AppError> {
    let path = archive_dir(root);
    let expected = fs::canonicalize(
        path.parent()
            .ok_or_else(|| AppError::Msg("归档位置无效".into()))?,
    )?
    .join("archive");
    if create && !expected.exists() {
        fs::create_dir(&expected)?;
    }
    let actual = fs::canonicalize(&expected)?;
    if actual != expected || fs::canonicalize(root).is_ok_and(|central| actual == central) {
        return Err(AppError::Msg("归档位置必须是中央库旁的独立目录".into()));
    }
    Ok(actual)
}

pub fn archive_skill(
    root: &Path,
    home: &Path,
    skill: &str,
    copies: &[String],
) -> Result<(), AppError> {
    let entry = skill_entry(root, skill)?;
    let archive = checked_archive_dir(root, true)?;
    let dest = archive.join(skill);
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(AppError::Msg(format!("归档中已有同名技能：{skill}")));
    }
    let catalog = agents(home, root);
    let central = central_index(root);
    let mut recycle = Vec::new();
    let mut links = Vec::new();
    let allowed_home = fs::canonicalize(home)?;
    if copies
        .iter()
        .any(|id| !catalog.iter().any(|agent| &agent.id == id))
    {
        return Err(AppError::Msg("待清理的 Agent 已变化，请刷新".into()));
    }
    for agent in catalog {
        let dir = Path::new(&agent.dir);
        let path = dir.join(skill);
        let selected = copies.contains(&agent.id);
        let kind = fs::symlink_metadata(&path).map(|m| m.file_type());
        let managed = kind.as_ref().is_ok_and(|k| k.is_symlink())
            && fs::canonicalize(&path)
                .ok()
                .as_ref()
                .zip(central.get(skill))
                .is_some_and(|(a, b)| a == b);
        if !managed && !selected {
            continue;
        }
        let expected = allowed_home.join(
            dir.strip_prefix(home)
                .map_err(|_| AppError::Msg("Agent 目录无效".into()))?,
        );
        if fs::canonicalize(dir)? != expected {
            return Err(AppError::Msg(format!(
                "{} 的技能目录是重定向目录，无法安全清理",
                agent.name
            )));
        }
        if selected {
            let candidate = child_dir(dir, skill)?;
            if !kind?.is_dir()
                || central
                    .values()
                    .any(|p| p.starts_with(&candidate) || candidate.starts_with(p))
                || archive.starts_with(&candidate)
                || candidate.starts_with(&archive)
            {
                return Err(AppError::Msg(format!(
                    "{} 中的技能不是可清理的独立副本",
                    agent.name
                )));
            }
            recycle.push(candidate);
        } else {
            links.push((path.clone(), fs::read_link(path)?));
        }
    }
    fs::rename(&entry, &dest).map_err(|e| AppError::Msg(format!("移动到归档失败：{e}")))?;
    let cleanup = || -> Result<(), AppError> {
        for path in recycle {
            if !fs::symlink_metadata(&path)?.is_dir() || fs::canonicalize(&path)? != path {
                return Err(AppError::Msg("副本位置已变化，请刷新".into()));
            }
            trash::delete(&path)
                .map_err(|e| AppError::Msg(format!("{} 移到回收站失败：{e}", path.display())))?;
        }
        for (link, original) in links {
            if fs::read_link(&link)? != original {
                return Err(AppError::Msg("Agent 链接已变化，请刷新".into()));
            }
            fs::remove_dir(&link).or_else(|_| fs::remove_file(&link))?;
        }
        Ok(())
    };
    if let Err(error) = cleanup() {
        if fs::symlink_metadata(&entry).is_ok() || fs::rename(&dest, &entry).is_err() {
            return Err(AppError::Msg(format!(
                "技能已归档，Agent 清理未完成：{error}"
            )));
        }
        return Err(AppError::Msg(format!(
            "技能已放回中央库，部分 Agent 清理未完成：{error}"
        )));
    }
    Ok(())
}

pub fn restore_skill(root: &Path, skill: &str) -> Result<(), AppError> {
    let source = skill_entry(&checked_archive_dir(root, false)?, skill)?;
    fs::create_dir_all(root)?;
    let dest = entry_path(root, skill)?;
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(AppError::Msg(format!("中央库已有同名技能：{skill}")));
    }
    fs::rename(&source, &dest).map_err(|e| AppError::Msg(format!("恢复失败：{e}")))
}

pub fn delete_archived(root: &Path, skill: &str) -> Result<(), AppError> {
    let target = skill_entry(&checked_archive_dir(root, false)?, skill)?;
    trash::delete(&target).map_err(|e| AppError::Msg(format!("移到回收站失败：{e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(".agents/skills");
        fs::create_dir_all(root.join("alpha")).unwrap();
        fs::write(
            root.join("alpha/SKILL.md"),
            "---\nname: alpha\ndescription: Alpha 描述\n---\n# Alpha\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("beta")).unwrap();
        fs::write(root.join("beta/SKILL.md"), "beta").unwrap();

        let claude = tmp.path().join(".claude/skills");
        fs::create_dir_all(&claude).unwrap();
        make_link(
            &fs::canonicalize(root.join("alpha")).unwrap(),
            &claude.join("alpha"),
        )
        .unwrap();
        fs::create_dir_all(claude.join("beta")).unwrap();
        fs::create_dir_all(tmp.path().join(".qoder/skills")).unwrap();

        let old = tmp.path().join("old/skills/gone");
        fs::create_dir_all(&old).unwrap();
        make_link(&fs::canonicalize(&old).unwrap(), &claude.join("gone")).unwrap();
        tmp
    }

    #[test]
    fn list_and_read_skill_files_without_following_links() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let skill = root.join("alpha");
        fs::create_dir_all(skill.join("ref")).unwrap();
        fs::write(skill.join("ref/guide.md"), "guide").unwrap();
        fs::write(skill.join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
        fs::write(
            skill.join(upstream::SOURCE_FILE),
            r#"{"repo":"x"}"#,
        )
        .unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        make_link(&fs::canonicalize(&outside).unwrap(), &skill.join("ext")).unwrap();

        let list = list_skill_dir(&root, "alpha", None).unwrap();
        assert!(!list.truncated);
        let names: Vec<_> = list.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["ref", "run.sh", "SKILL.md"]);
        assert!(list.entries[0].is_dir);
        assert_eq!(
            list.entries[2].size,
            fs::metadata(skill.join("SKILL.md")).unwrap().len()
        );
        let nested = list_skill_dir(&root, "alpha", Some("ref")).unwrap();
        assert_eq!(nested.entries.len(), 1);
        assert_eq!(nested.entries[0].path, "ref/guide.md");
        assert!(list_skill_dir(&root, "alpha", Some("run.sh")).is_err());
        assert!(list_skill_dir(&root, "alpha", Some("ext")).is_err());

        let read = read_skill_file(&root, "alpha", "ref/guide.md").unwrap();
        assert_eq!(read.content, "guide");
        assert_eq!(read.size, 5);
        assert!(!read.truncated);

        assert!(read_skill_file(&root, "alpha", "ext/secret.txt").is_err());
        assert!(read_skill_file(&root, "alpha", "../beta/SKILL.md").is_err());
        assert!(read_skill_file(&root, "alpha", "/etc/passwd").is_err());
        assert!(read_skill_file(&root, "alpha", "ref").is_err());
        assert!(read_skill_file(&root, "alpha", "nope.txt").is_err());
    }

    #[test]
    fn read_skill_file_rejects_binary_and_truncates_large_text() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let skill = root.join("alpha");
        fs::write(skill.join("bin.dat"), [0u8, 1, 2]).unwrap();
        assert!(read_skill_file(&root, "alpha", "bin.dat").is_err());
        let large = "a".repeat(MAX_PREVIEW_BYTES + 10);
        fs::write(skill.join("large.txt"), &large).unwrap();
        let read = read_skill_file(&root, "alpha", "large.txt").unwrap();
        assert!(read.truncated);
        assert_eq!(read.content.len(), MAX_PREVIEW_BYTES);
        assert_eq!(read.size, large.len() as u64);
    }

    #[test]
    fn scan_classifies_links_copies_and_orphans() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let result = scan(&root, tmp.path());

        assert_eq!(result.skills.len(), 2);
        let alpha = result.skills.iter().find(|s| s.name == "alpha").unwrap();
        assert_eq!(alpha.agents["claude"], SkillStatus::Link);
        assert_eq!(alpha.description, "Alpha 描述");
        let beta = result.skills.iter().find(|s| s.name == "beta").unwrap();
        assert_eq!(beta.agents["claude"], SkillStatus::Copy);
        assert_eq!(beta.description, "beta");

        assert_eq!(result.orphans.len(), 1);
        assert_eq!(result.orphans[0].name, "gone");
        assert!(result.strays.is_empty());
    }

    #[test]
    fn scan_collects_stray_skill_dirs() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let claude = tmp.path().join(".claude/skills");
        fs::create_dir_all(claude.join("gamma")).unwrap();
        fs::write(claude.join("gamma/SKILL.md"), "gamma").unwrap();
        fs::create_dir_all(tmp.path().join(".qoder/skills/not-a-skill")).unwrap();

        let result = scan(&root, tmp.path());
        assert_eq!(result.strays.len(), 1);
        assert_eq!(result.strays[0].agent, "claude");
        assert_eq!(result.strays[0].name, "gamma");
        assert!(result.strays[0].path.ends_with("gamma"));
        assert!(result.skills.iter().all(|s| s.name != "gamma"));
    }

    #[test]
    fn remove_link_only_removes_managed_links() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let claude = tmp.path().join(".claude/skills");

        assert!(remove_link(&root, tmp.path(), "beta", "claude").is_err());
        assert!(claude.join("beta").is_dir());
        assert!(remove_link(&root, tmp.path(), "gone", "claude").is_err());

        remove_link(&root, tmp.path(), "alpha", "claude").unwrap();
        assert!(fs::symlink_metadata(claude.join("alpha")).is_err());
        assert!(root.join("alpha/SKILL.md").is_file());
        let result = scan(&root, tmp.path());
        assert_eq!(
            result
                .skills
                .iter()
                .find(|s| s.name == "alpha")
                .unwrap()
                .agents["claude"],
            SkillStatus::None
        );
    }

    #[test]
    fn tidy_stray_into_central_and_link() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let claude = tmp.path().join(".claude/skills");
        fs::create_dir_all(claude.join("gamma")).unwrap();
        fs::write(claude.join("gamma/SKILL.md"), "gamma").unwrap();

        let stray = scan(&root, tmp.path()).strays.remove(0);
        add_skill(&root, &stray.path).unwrap();
        replace_with_link(&root, tmp.path(), "gamma", "claude").unwrap();

        let result = scan(&root, tmp.path());
        assert!(result.strays.is_empty());
        assert_eq!(
            result
                .skills
                .iter()
                .find(|s| s.name == "gamma")
                .unwrap()
                .agents["claude"],
            SkillStatus::Link
        );
    }

    #[test]
    fn description_handles_yaml_block_scalar() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("SKILL.md");
        fs::write(&path, "---\nname: x\ndescription: >\n  第一行\n  第二行\n---\n# X\n").unwrap();
        assert_eq!(skill_description(&path), "第一行 第二行");
    }

    #[test]
    fn description_skips_markup_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("SKILL.md");
        fs::write(&path, "# T\n\n> 引用\n\n| a | b |\n\n真正的介绍\n").unwrap();
        assert_eq!(skill_description(&path), "真正的介绍");
    }

    #[test]
    fn remove_orphans_keeps_managed_links() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        remove_orphans(&root, tmp.path(), "claude").unwrap();

        let claude = tmp.path().join(".claude/skills");
        assert!(!claude.join("gone").exists());
        assert!(claude.join("alpha").exists());
        assert!(scan(&root, tmp.path()).orphans.is_empty());
    }

    #[test]
    fn create_and_replace_links() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");

        create_link(&root, tmp.path(), "alpha", "qoder").unwrap();
        let result = scan(&root, tmp.path());
        assert_eq!(
            result.skills.iter().find(|s| s.name == "alpha").unwrap().agents["qoder"],
            SkillStatus::Link
        );

        replace_with_link(&root, tmp.path(), "beta", "claude").unwrap();
        let result = scan(&root, tmp.path());
        assert_eq!(
            result.skills.iter().find(|s| s.name == "beta").unwrap().agents["claude"],
            SkillStatus::Link
        );
    }

    #[test]
    fn detects_only_supported_agents() {
        let tmp = setup();
        fs::create_dir_all(tmp.path().join(".foo/skills")).unwrap();
        fs::create_dir_all(tmp.path().join(".qoder-cn/skills")).unwrap();
        fs::create_dir_all(tmp.path().join(".trae-cn/skills")).unwrap();
        fs::create_dir_all(tmp.path().join(".trae/skills")).unwrap();
        fs::create_dir_all(tmp.path().join(".config/opencode/skills")).unwrap();
        let root = tmp.path().join(".agents/skills");

        let result = scan(&root, tmp.path());
        let ids: Vec<&str> = result.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["claude", "qoder", "qoder-cn", "trae", "trae-cn", "opencode"]
        );

        let cn = result.agents.iter().find(|a| a.id == "qoder-cn").unwrap();
        assert_eq!(cn.name, "Qoder CN");
        assert!(cn.dir.ends_with(".qoder-cn\\skills") || cn.dir.ends_with(".qoder-cn/skills"));

        let opencode = result.agents.iter().find(|a| a.id == "opencode").unwrap();
        assert_eq!(opencode.name, "OpenCode");
        assert_eq!(opencode.project_base, ".opencode");
        assert!(opencode.project_level);
        assert!(
            opencode
                .dir
                .replace('\\', "/")
                .ends_with(".config/opencode/skills")
        );
        create_link(&root, tmp.path(), "alpha", "opencode").unwrap();
        assert!(tmp.path().join(".config/opencode/skills/alpha").is_symlink());
    }

    #[test]
    fn rejects_path_traversal() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        assert!(skill_dir(&root, "../skills/alpha").is_err());
        assert!(skill_dir(&root, "..").is_err());
        assert!(create_link(&root, tmp.path(), "alpha", "unknown").is_err());
    }

    #[test]
    fn scan_skips_git_dir_in_library() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        fs::create_dir_all(root.join(".git/objects")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let result = scan(&root, tmp.path());
        assert!(result.skills.iter().all(|s| s.name != ".git"));
        assert_eq!(result.skills.len(), 2);
    }

    #[test]
    fn scan_lists_skill_that_is_directory_link() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let external = tmp.path().join("ego/ego-browser");
        fs::create_dir_all(&external).unwrap();
        fs::write(
            external.join("SKILL.md"),
            "---\nname: ego-browser\ndescription: Ego 浏览器\n---\n",
        )
        .unwrap();
        let target = fs::canonicalize(&external).unwrap();
        make_link(&target, &root.join("ego-browser")).unwrap();
        make_link(&target, &tmp.path().join(".claude/skills/ego-browser")).unwrap();

        let result = scan(&root, tmp.path());
        let skill = result
            .skills
            .iter()
            .find(|s| s.name == "ego-browser")
            .expect("目录链接形式的技能应出现在列表中");
        assert_eq!(skill.description, "Ego 浏览器");
        assert_eq!(skill.agents["claude"], SkillStatus::Link);
        assert!(result.orphans.iter().all(|o| o.name != "ego-browser"));
    }

    #[test]
    fn parse_repo_input_variants() {
        let (name, url, repo) = parse_repo_input("https://github.com/a/b").unwrap();
        assert_eq!(name, None);
        assert_eq!(url, "https://github.com/a/b");
        assert_eq!(repo, "b");
        let (_, url, _) = parse_repo_input("https://github.com/a/b.git/").unwrap();
        assert_eq!(url, "https://github.com/a/b");
        let (name, url, _) = parse_repo_input("ponytail@DietrichGebert/ponytail").unwrap();
        assert_eq!(name.as_deref(), Some("ponytail"));
        assert_eq!(url, "https://github.com/DietrichGebert/ponytail");
        let (_, url, _) = parse_repo_input("a/b").unwrap();
        assert_eq!(url, "https://github.com/a/b");
        assert!(parse_repo_input("").is_err());
        assert!(parse_repo_input("ponytail").is_err());
        assert!(parse_repo_input("git@github.com:a/b.git").is_err());
        assert!(parse_repo_input("https://token@github.com/a/b").is_err());
    }

    #[test]
    fn add_skill_from_repo_installs_named_and_all() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("repo");
        fs::create_dir_all(src.join("skills/alpha/ref")).unwrap();
        fs::write(
            src.join("skills/alpha/SKILL.md"),
            "---\nname: alpha\ndescription: A\n---\n",
        )
        .unwrap();
        fs::write(src.join("skills/alpha/ref/x.md"), "x").unwrap();
        fs::create_dir_all(src.join("skills/beta")).unwrap();
        fs::write(src.join("skills/beta/SKILL.md"), "b").unwrap();
        fs::create_dir_all(src.join("skills/not-a-skill")).unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["add", "-A"],
            vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"],
        ] {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&src)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success());
        }
        let url = format!(
            "file:///{}",
            src.to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );

        let root = tmp.path().join("central");
        let message = add_skill_from_repo(&root, &format!("alpha@{url}")).unwrap();
        assert_eq!(message, "已安装技能 alpha");
        assert!(root.join("alpha/SKILL.md").is_file());
        assert!(root.join("alpha/ref/x.md").is_file());
        assert!(!root.join("alpha/.git").exists());
        assert!(!root.join("beta").exists());
        assert!(add_skill_from_repo(&root, &format!("alpha@{url}")).is_err());

        let root2 = tmp.path().join("central2");
        let message = add_skill_from_repo(&root2, &url).unwrap();
        assert_eq!(message, "已安装 2 个技能：alpha、beta");
        assert!(root2.join("beta/SKILL.md").is_file());
        assert!(!root2.join("not-a-skill").exists());
    }

    #[test]
    fn add_skill_copies_folder_into_library() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(".agents/skills");
        let source = tmp.path().join("incoming/new-skill");
        fs::create_dir_all(source.join("ref")).unwrap();
        fs::write(source.join("SKILL.md"), "new").unwrap();
        fs::write(source.join("ref/a.md"), "a").unwrap();

        add_skill(&root, source.to_str().unwrap()).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("new-skill/ref/a.md")).unwrap(),
            "a"
        );
        assert!(add_skill(&root, source.to_str().unwrap()).is_err());
        assert!(add_skill(&root, tmp.path().to_str().unwrap()).is_err());
    }

    #[test]
    fn archive_junction_round_trip_and_delete_preserve_source_and_unselected_copy() {
        let tmp = setup();
        let home = tmp.path();
        let root = home.join(".agents/skills");
        let name = "linked";
        let source = home.join(".claude/skills").join(name);
        fs::create_dir(&source).unwrap();
        fs::write(source.join("SKILL.md"), "keep source").unwrap();
        make_link(&fs::canonicalize(&source).unwrap(), &root.join(name)).unwrap();
        let other = home.join(".cursor/skills").join(name);
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("SKILL.md"), "keep copy").unwrap();
        let agent_link = home.join(".qoder/skills").join(name);
        make_link(&root.join(name), &agent_link).unwrap();
        assert!(archive_skill(&root, home, name, &["claude".into()]).is_err());
        assert!(root.join(name).exists());
        archive_skill(&root, home, name, &[]).unwrap();
        assert!(fs::symlink_metadata(&agent_link).is_err());
        let archived = archive_dir(&root).join(name);
        assert!(
            fs::symlink_metadata(&archived)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        restore_skill(&root, name).unwrap();
        assert_eq!(
            fs::canonicalize(root.join(name)).unwrap(),
            fs::canonicalize(&source).unwrap()
        );
        archive_skill(&root, home, name, &[]).unwrap();
        delete_archived(&root, name).unwrap();
        assert!(fs::symlink_metadata(&archived).is_err());
        assert_eq!(
            fs::read_to_string(source.join("SKILL.md")).unwrap(),
            "keep source"
        );
        assert_eq!(
            fs::read_to_string(other.join("SKILL.md")).unwrap(),
            "keep copy"
        );
    }

    #[test]
    fn archive_recycles_only_selected_agent_copies() {
        let tmp = setup();
        let home = tmp.path();
        let root = home.join(".agents/skills");
        let retained = home.join(".qoder/skills/beta");
        fs::create_dir(&retained).unwrap();
        assert!(archive_skill(&root, home, "../beta", &["claude".into()]).is_err());
        assert!(archive_skill(&root, home, ".git", &[]).is_err());
        let collision = archive_dir(&root).join("beta");
        fs::create_dir_all(&collision).unwrap();
        assert!(archive_skill(&root, home, "beta", &["claude".into()]).is_err());
        assert!(home.join(".claude/skills/beta").is_dir());
        fs::remove_dir(&collision).unwrap();
        archive_skill(&root, home, "beta", &["claude".into()]).unwrap();
        assert!(!home.join(".claude/skills/beta").exists());
        assert!(retained.is_dir());
        assert_eq!(
            fs::read_to_string(collision.join("SKILL.md")).unwrap(),
            "beta"
        );
    }

    #[test]
    fn archive_rejects_redirected_archive_directory() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let outside = tmp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        make_link(&outside, &archive_dir(&root)).unwrap();
        assert!(archive_skill(&root, tmp.path(), "beta", &["claude".into()]).is_err());
        assert!(root.join("beta/SKILL.md").is_file());
        assert!(tmp.path().join(".claude/skills/beta").is_dir());
        assert!(!outside.join("beta").exists());
    }

    #[test]
    fn archive_moves_skill_and_removes_links_but_keeps_copies() {
        let tmp = setup();
        let root = tmp.path().join(".agents/skills");
        let claude = tmp.path().join(".claude/skills");

        archive_skill(&root, tmp.path(), "alpha", &[]).unwrap();
        assert!(fs::symlink_metadata(claude.join("alpha")).is_err());
        assert!(archive_dir(&root).join("alpha/SKILL.md").is_file());

        let result = scan(&root, tmp.path());
        assert!(result.skills.iter().all(|s| s.name != "alpha"));
        assert_eq!(result.archived.len(), 1);
        assert_eq!(result.archived[0].name, "alpha");
        assert!(result.orphans.iter().all(|o| o.name != "alpha"));

        restore_skill(&root, "alpha").unwrap();
        assert!(root.join("alpha/SKILL.md").is_file());
        assert!(scan(&root, tmp.path()).archived.is_empty());

        archive_skill(&root, tmp.path(), "beta", &[]).unwrap();
        assert!(claude.join("beta").is_dir());
        assert!(scan(&root, tmp.path()).archived[0].name == "beta");
    }
}

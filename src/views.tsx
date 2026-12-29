import {
  Fragment,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type FormEvent,
  type ReactNode,
} from "react";
import {
  autostartEnabled,
  formatDate,
  formatHome,
  formatSize,
  listSkillDir,
  marketCatalog,
  oauthGiteeLogin,
  oauthGiteeRefresh,
  oauthGithubPoll,
  oauthGithubStart,
  oauthLogout,
  oauthStatus,
  readSkillFile,
  setAutostart,
  setOAuthApp,
  skillColor,
  skillGlyph,
  type AgentInfo,
  type MarketCatalog,
  type MarketSkill,
  type OAuthDeviceStart,
  type OAuthStatus,
  type PlatformInfo,
  type ProjectView,
  type ScanResult,
  type SkillDirListing,
  type SkillEntry,
  type SkillFileContent,
  type SkillInfo,
  type SkillScope,
  type SkillUpdate,
  type Status,
  type SyncStatus,
} from "./api";
import { Icon, type IconName } from "./icons";
import {
  highlightLines,
  highlightTokens,
  languageFromFileName,
  type CodeToken,
} from "./highlight";
import { AUTO_SYNC_INTERVALS, type AutoSyncSetting } from "./autoSync";
import type { Theme } from "./theme";
import claudeIcon from "./assets/agents/claude.svg";
import cursorIcon from "./assets/agents/cursor.svg";
import deepseekIcon from "./assets/agents/deepseek.svg";
import openaiIcon from "./assets/agents/openai.svg";
import qoderIcon from "./assets/agents/qoder.svg";
import traeIcon from "./assets/agents/trae.svg";
import workbuddyIcon from "./assets/agents/workbuddy.svg";
import zcodeIcon from "./assets/agents/zcode.png";

const agentIcons: Record<string, string> = {
  claude: claudeIcon,
  codex: openaiIcon,
  qoder: qoderIcon,
  "qoder-cn": qoderIcon,
  cursor: cursorIcon,
  zcode: zcodeIcon,
  deepseek: deepseekIcon,
  workbuddy: workbuddyIcon,
  "workbuddy-ai": workbuddyIcon,
  trae: traeIcon,
  "trae-cn": traeIcon,
};

function AgentAvatar({ agent, className }: { agent: AgentInfo; className: string }) {
  const src = agentIcons[agent.id];
  return (
    <span className={className} title={agent.name}>
      {src ? <img src={src} alt="" /> : agent.abbr}
    </span>
  );
}

const statusMeta: Record<Status, { label: string; icon: IconName }> = {
  source: { label: "源目录", icon: "folder" },
  link: { label: "已链接", icon: "link" },
  copy: { label: "独立副本", icon: "copy" },
  none: { label: "未安装", icon: "dash" },
};

const THEMES: { value: Theme; label: string }[] = [
  { value: "system", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
];

export type AppUpdateState =
  | { status: "idle" }
  | { status: "checking" }
  | { status: "latest"; checkedAt: number }
  | { status: "available"; version: string; date?: string; body?: string }
  | { status: "downloading"; version: string; downloaded: number; total: number | null }
  | { status: "ready"; version: string; date?: string; body?: string }
  | { status: "installing"; version: string }
  | { status: "error"; message: string };

export function UpdateNotes({ body, className }: { body: string; className?: string }) {
  const lines = body
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  if (lines.length === 0) return null;
  return (
    <div className={`update-notes${className ? ` ${className}` : ""}`}>
      {lines.map((line, index) => {
        const heading = /^#{1,6}\s+/.test(line);
        const item = /^([-*+]|\d+\.)\s+/.test(line);
        const text = line
          .replace(/^#{1,6}\s+/, "")
          .replace(/^([-*+]|\d+\.)\s+/, "")
          .replace(/\*\*([^*]+)\*\*/g, "$1");
        return (
          <p key={index} className={heading ? "note-head" : item ? "note-item" : "note-line"}>
            {text}
          </p>
        );
      })}
    </div>
  );
}

function matchesSearch(query: string, fields: (string | null | undefined)[]): boolean {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return true;
  const haystack = fields.filter(Boolean).join("\n").toLowerCase();
  return terms.every((term) => haystack.includes(term));
}

function SkillIcon({ skill, index, big }: { skill: { name: string }; index: number; big?: boolean }) {
  const style = { "--c": skillColor(index) } as CSSProperties;
  return (
    <span className={big ? "dicon" : "sicon"} style={style}>
      {skillGlyph(skill.name)}
    </span>
  );
}

function countByStatus(data: ScanResult) {
  let links = 0;
  let copies = 0;
  for (const skill of data.skills) {
    for (const agent of data.agents) {
      const status = skill.agents[agent.id] ?? "none";
      if (status === "link") links += 1;
      if (status === "copy") copies += 1;
    }
  }
  return { links, copies, orphans: data.orphans.length };
}

const totalFiles = (data: ScanResult) =>
  data.skills.reduce((sum, skill) => sum + skill.files, 0);
const totalSize = (data: ScanResult) =>
  data.skills.reduce((sum, skill) => sum + skill.sizeBytes, 0);

interface LibraryFilters {
  query: string;
  category: string;
  favorites: boolean;
  scope: "all" | "global" | "project";
}

export function scopeLabel(scope: SkillScope, projects: ProjectView[] = []): string {
  if (scope.mode === "global") return "全局";
  if (scope.mode === "tags") {
    if (scope.tags.length === 0) return "项目级";
    return scope.tags.length === 1
      ? `类型 · ${scope.tags[0]}`
      : `类型 · ${scope.tags[0]} 等 ${scope.tags.length} 个`;
  }
  const names = scope.projects
    .map((id) => projects.find((project) => project.id === id)?.name)
    .filter((name): name is string => !!name);
  if (names.length === 0) return scope.projects.length > 0 ? "项目 · 已移除" : "项目 · 未指定";
  return names.length === 1
    ? `项目 · ${names[0]}`
    : `项目 · ${names[0]} 等 ${names.length} 个`;
}

function fullScopeLabel(scope: SkillScope, projects: ProjectView[] = []): string {
  if (scope.mode === "global") return "全局";
  if (scope.mode === "tags") return `项目类型：${scope.tags.join("、")}`;
  const names = scope.projects
    .map((id) => projects.find((project) => project.id === id)?.name ?? id)
    .join("、");
  return `指定项目：${names}`;
}

interface OrganizationActions {
  onFavorite: (skill: SkillInfo) => void;
  onCategory: (skill: SkillInfo) => void;
}

export function Library({
  data,
  filters,
  onFilters,
  onFavorite,
  onCategory,
  onOpen,
  onAdd,
  onMergeAll,
  onTidy,
  tidying,
  onSeeOrphans,
  onRefresh,
  onArchive,
  onReveal,
  updates,
  checking,
  onCheckUpdates,
  onUpdate,
  onEditScope,
}: OrganizationActions & {
  data: ScanResult;
  filters: LibraryFilters;
  onFilters: (filters: LibraryFilters) => void;
  onOpen: (name: string) => void;
  onAdd: () => void;
  onMergeAll: (skills: string[]) => void;
  onTidy: () => void;
  tidying: boolean;
  onSeeOrphans: () => void;
  onRefresh: () => Promise<void>;
  onArchive: (name: string) => void;
  onReveal: (name: string) => void;
  updates: Record<string, SkillUpdate>;
  checking: boolean;
  onCheckUpdates: () => void;
  onUpdate: (name: string) => void;
  onEditScope: (skills: string[], initial: SkillScope) => void;
}) {
  const [refreshing, setRefreshing] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [scopeMenuOpen, setScopeMenuOpen] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const menuRef = useRef<HTMLDivElement>(null);
  const scopeMenuRef = useRef<HTMLDivElement>(null);
  const totals = countByStatus(data);
  const copiesBySkill = data.skills
    .filter((skill) => Object.values(skill.agents).includes("copy"))
    .map((skill) => skill.name);
  const categories = [...new Set(data.skills.map(skill => skill.category).filter(Boolean))].sort();
  const categoryFilter = filters.category.startsWith("category:") && !categories.includes(filters.category.slice(9))
    ? "*" : filters.category;
  const categoryOptions = [
    { value: "*", label: "全部分类" },
    { value: "", label: "未分类" },
    ...categories.map(name => ({ value: "category:" + name, label: name })),
  ];
  const categoryLabel = categoryOptions.find(option => option.value === categoryFilter)?.label ?? "全部分类";
  const scopeOptions: { value: LibraryFilters["scope"]; label: string }[] = [
    { value: "all", label: "全部范围" },
    { value: "global", label: "全局技能" },
    { value: "project", label: "项目级技能" },
  ];
  const scopeLabelText =
    scopeOptions.find(option => option.value === filters.scope)?.label ?? "全部范围";
  useEffect(() => {
    if (!menuOpen && !scopeMenuOpen) return;
    const onDown = (event: MouseEvent) => {
      if (!menuRef.current?.contains(event.target as Node)) setMenuOpen(false);
      if (!scopeMenuRef.current?.contains(event.target as Node)) setScopeMenuOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setMenuOpen(false);
        setScopeMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [menuOpen, scopeMenuOpen]);
  const filtered = data.skills.filter((skill) =>
    matchesSearch(filters.query, [skill.name, skill.description, skill.category, skill.source?.repo])
    && (!filters.favorites || skill.favorite)
    && (filters.scope === "all"
      || (filters.scope === "global" ? skill.scope.mode === "global" : skill.scope.mode !== "global"))
    && (categoryFilter === "*" || categoryFilter === (skill.category ? "category:" + skill.category : "")),
  );
  const selectable = filtered.map((skill) => skill.name);
  const selectedVisible = selected.filter((name) => selectable.includes(name));
  const toggleSelected = (name: string) =>
    setSelected((prev) => (prev.includes(name) ? prev.filter((item) => item !== name) : [...prev, name]));
  const toggleSelecting = () => {
    setSelecting((prev) => !prev);
    setSelected([]);
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>技能库</h1>
          <p className="sub">
            中央库是唯一真实副本，链接分发到 {data.agents.length} 个 Agent。单击卡片查看安装位置。
          </p>
        </div>
        <div className="head-actions">
          <button className="btn primary" onClick={onAdd}>
            <Icon name="plus" />
            添加技能
          </button>
          <label className="search">
            <Icon name="search" />
            <input
              value={filters.query}
              onChange={(event) => onFilters({ ...filters, query: event.currentTarget.value })}
              placeholder="搜索名称、描述或分类"
              aria-label="搜索名称、描述或分类"
            />
          </label>
        </div>
      </div>
      <div className="statsline">
        <span>
          <i className="dot blue" />
          <b>{data.skills.length}</b> 个技能
        </span>
        <span>
          <i className="dot blue" />
          <b>{totals.links}</b> 个链接
        </span>
        <span>
          <i className="dot orange" />
          <b>{totals.copies}</b> 个独立副本
        </span>
        <span>
          <i className="dot orange" />
          <b>{totals.orphans}</b> 个孤立链接
        </span>
      </div>
      {(totals.copies > 0 || totals.orphans > 0) && (
        <div className="alert">
          <span className="alert-ic">
            <Icon name="warn" />
          </span>
          <div className="alert-copy">
            <b>
              {totals.copies > 0
                ? `有 ${totals.copies} 个独立副本`
                : `有 ${totals.orphans} 个孤立链接`}
            </b>
            <p>
              {totals.copies > 0
                ? `${copiesBySkill.join("、")} 在 Agent 目录中是副本，中央库的修改不会同步过去。`
                : ""}
              {totals.orphans > 0
                ? `${totals.copies > 0 ? " " : ""}Agent 目录里还有 ${totals.orphans} 个链接指向中央库之外。`
                : ""}
            </p>
          </div>
          {totals.copies > 0 && (
            <button className="btn primary" onClick={() => onMergeAll(copiesBySkill)}>
              合并为链接
            </button>
          )}
          {totals.orphans > 0 && (
            <button className="btn secondary" onClick={onSeeOrphans}>
              查看孤立链接
            </button>
          )}
        </div>
      )}
      <section className="group plain">
        <div className="group-head library-heading">
          <div className="gh-title">
            <div className="seg" role="group" aria-label="收藏筛选">
              <button className={!filters.favorites ? "on" : ""} aria-pressed={!filters.favorites}
                onClick={() => onFilters({ ...filters, favorites: false })}>全部技能</button>
              <button className={filters.favorites ? "on" : ""} aria-pressed={filters.favorites}
                onClick={() => onFilters({ ...filters, favorites: true })}>我的收藏</button>
            </div>
            <div className="filter-menu" ref={menuRef}>
              <button
                type="button"
                className="filter-trigger"
                aria-haspopup="listbox"
                aria-expanded={menuOpen}
                onClick={() => setMenuOpen(open => !open)}
              >
                <span className="label">{categoryLabel}</span>
                <Icon name="chevdown" />
              </button>
              {menuOpen && (
                <div className="filter-pop" role="listbox" aria-label="筛选分类">
                  {categoryOptions.map(option => (
                    <button
                      key={option.value || "none"}
                      type="button"
                      role="option"
                      aria-selected={categoryFilter === option.value}
                      className={categoryFilter === option.value ? "on" : undefined}
                      onClick={() => {
                        onFilters({ ...filters, category: option.value });
                        setMenuOpen(false);
                      }}
                    >
                      <span>{option.label}</span>
                      {categoryFilter === option.value && <Icon name="check" />}
                    </button>
                  ))}
                </div>
              )}
            </div>
            <div className="filter-menu" ref={scopeMenuRef}>
              <button
                type="button"
                className="filter-trigger"
                aria-haspopup="listbox"
                aria-expanded={scopeMenuOpen}
                onClick={() => setScopeMenuOpen(open => !open)}
              >
                <span className="label">{scopeLabelText}</span>
                <Icon name="chevdown" />
              </button>
              {scopeMenuOpen && (
                <div className="filter-pop" role="listbox" aria-label="筛选范围">
                  {scopeOptions.map(option => (
                    <button
                      key={option.value}
                      type="button"
                      role="option"
                      aria-selected={filters.scope === option.value}
                      className={filters.scope === option.value ? "on" : undefined}
                      onClick={() => {
                        onFilters({ ...filters, scope: option.value });
                        setScopeMenuOpen(false);
                      }}
                    >
                      <span>{option.label}</span>
                      {filters.scope === option.value && <Icon name="check" />}
                    </button>
                  ))}
                </div>
              )}
            </div>
            <span className="count">{filtered.length} 个</span>
          </div>
          <span className="gh-tools">
            <button
              className="btn ghost"
              disabled={refreshing}
              onClick={() => {
                setRefreshing(true);
                void onRefresh().finally(() => setRefreshing(false));
              }}
            >
              <Icon name="sync" className={refreshing ? "spin" : undefined} />
              刷新
            </button>
            <button className="btn ghost" onClick={toggleSelecting}>
              {selecting ? "退出批量" : "批量范围"}
            </button>
            <button className="btn ghost" disabled={tidying} onClick={onTidy}>
              一键整理
              {data.strays.length + totals.copies > 0 &&
                `（${data.strays.length + totals.copies}）`}
            </button>
            <button
              className="btn secondary"
              disabled={checking}
              onClick={onCheckUpdates}
            >
              <Icon name="sync" className={checking ? "spin" : undefined} />
              检查更新
            </button>
          </span>
        </div>
        {selecting && (
          <div className="bulkbar">
            <span>
              已选 <b>{selectedVisible.length}</b> 个技能
            </span>
            <button
              className="btn ghost"
              onClick={() =>
                setSelected(
                  selectedVisible.length === selectable.length ? [] : [...selectable],
                )
              }
            >
              {selectedVisible.length === selectable.length ? "取消全选" : `全选当前（${selectable.length}）`}
            </button>
            <button
              className="btn secondary"
              disabled={selectedVisible.length === 0}
              onClick={() => {
                const initial = data.skills.find((item) => item.name === selectedVisible[0])?.scope ?? { mode: "global" as const };
                onEditScope(selectedVisible, initial);
              }}
            >
              设置范围…
            </button>
            <button className="btn ghost" onClick={toggleSelecting}>
              完成
            </button>
          </div>
        )}
        {filtered.length > 0 && (
          <div className="cards">
            {filtered.map((skill) => {
              const linked = data.agents.filter((agent) => skill.agents[agent.id] === "link");
              const copies = data.agents.filter(
                (agent) => skill.agents[agent.id] === "copy",
              ).length;
              const update = updates[skill.name];
              const picked = selected.includes(skill.name);
              const matchedProjects = data.projects.filter((project) =>
                project.skills.includes(skill.name),
              );
              const projectEntries = matchedProjects.map((project) => ({
                project,
                links: project.links.filter((link) => link.skill === skill.name),
              }));
              const projectConflicts = projectEntries.reduce(
                (sum, entry) =>
                  sum + entry.links.filter((link) => link.status === "conflict").length,
                0,
              );
              const projectPending = projectEntries.reduce(
                (sum, entry) =>
                  sum +
                  entry.links.filter((link) => link.status === "missing").length +
                  (entry.links.length === 0 ? 1 : 0),
                0,
              );
              const linkedProjectCount = projectEntries.filter((entry) =>
                entry.links.some((link) => link.status === "link"),
              ).length;
              return (
                <div
                  className={`card${selecting ? " selecting" : ""}`}
                  key={skill.name}
                  role="button"
                  tabIndex={0}
                  aria-pressed={selecting ? picked : undefined}
                  onClick={() => (selecting ? toggleSelected(skill.name) : onOpen(skill.name))}
                  onKeyDown={(event) => {
                    if (event.target !== event.currentTarget) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      if (selecting) toggleSelected(skill.name);
                      else onOpen(skill.name);
                    }
                  }}
                >
                  <div className="card-head">
                    {selecting && (
                      <input
                        className="pick"
                        type="checkbox"
                        checked={picked}
                        aria-label={`选择 ${skill.name}`}
                        onClick={(event) => event.stopPropagation()}
                        onChange={() => toggleSelected(skill.name)}
                      />
                    )}
                    <SkillIcon skill={skill} index={data.skills.indexOf(skill)} />
                    <span className="nm">
                      <b>{skill.name}</b>
                      <em>
                        {formatSize(skill.sizeBytes)} · {skill.files.toLocaleString()} 个文件 ·{" "}
                        {formatDate(skill.modified)}修改
                      </em>
                    </span>
                    <span className="card-acts">
                      <button className="favorite" aria-pressed={skill.favorite}
                        title={skill.favorite ? "取消收藏" : "收藏"}
                        aria-label={`${skill.favorite ? "取消收藏" : "收藏"} ${skill.name}`}
                        onClick={event => { event.stopPropagation(); onFavorite(skill); }}>
                        <Icon name="star" />
                      </button>
                      {update && (
                        <button
                          title={`更新到 ${update.latest.slice(0, 7)}`}
                          aria-label={`更新 ${skill.name}`}
                          onClick={(event) => {
                            event.stopPropagation();
                            onUpdate(skill.name);
                          }}
                        >
                          <Icon name="sync" />
                        </button>
                      )}
                      <button
                        title="归档"
                        aria-label={`归档 ${skill.name}`}
                        onClick={(event) => {
                          event.stopPropagation();
                          onArchive(skill.name);
                        }}
                      >
                        <Icon name="archive" />
                      </button>
                      <button
                        title="在资源管理器中显示"
                        aria-label={`在资源管理器中显示 ${skill.name}`}
                        onClick={(event) => {
                          event.stopPropagation();
                          onReveal(skill.name);
                        }}
                      >
                        <Icon name="open" />
                      </button>
                    </span>
                    <span className="chev">
                      <Icon name="chev" />
                    </span>
                  </div>
                  {skill.description && <p className="card-desc">{skill.description}</p>}
                  <div className="card-foot">
                    <span className="left">
                      {update && (
                        <span className="pill link">
                          <Icon name="sync" />
                          有更新
                        </span>
                      )}
                      {linked.length > 0 && (
                        <span className="stack">
                          {linked.slice(0, 6).map((agent) => (
                            <AgentAvatar key={agent.id} agent={agent} className="stack-icon" />
                          ))}
                          {linked.length > 6 && (
                            <span className="stack-icon stack-more">+{linked.length - 6}</span>
                          )}
                        </span>
                      )}
                      {copies > 0 && <span className="copy-pill">{copies} 个副本</span>}
                      {Object.values(skill.agents).includes("source") && <span className="none">源目录</span>}
                      {skill.scope.mode === "global" &&
                        Object.values(skill.agents).every(status => status === "none") && <span className="none">未安装</span>}
                      {skill.scope.mode !== "global" && (
                        matchedProjects.length === 0 ? (
                          <span className="none">未匹配项目</span>
                        ) : projectConflicts > 0 ? (
                          <span className="pill copy" title={`有 ${projectConflicts} 处同名冲突，请到「项目」页处理`}>
                            <Icon name="warn" />
                            有冲突
                          </span>
                        ) : projectPending > 0 ? (
                          <span className="pill copy" title="项目链接尚未对齐，可到「项目」页点击「对齐全部链接」">
                            <Icon name="warn" />
                            待对齐
                          </span>
                        ) : (
                          <span
                            className="proj-ok"
                            title={`已链接到：${matchedProjects.map((project) => project.name).join("、")}`}
                          >
                            <Icon name="check" />
                            已生效 · {linkedProjectCount} 个项目
                          </span>
                        )
                      )}
                    </span>
                    <span className="card-tags">
                      <button
                        className="scope-chip"
                        data-mode={skill.scope.mode}
                        title={`设置 ${skill.name} 的适用范围（当前：${fullScopeLabel(skill.scope, data.projects)}）`}
                        aria-label={`设置 ${skill.name} 的适用范围：${fullScopeLabel(skill.scope, data.projects)}`}
                        onClick={event => {
                          event.stopPropagation();
                          onEditScope([skill.name], skill.scope);
                        }}
                      >
                        {scopeLabel(skill.scope, data.projects)}
                      </button>
                      <button className="category-chip" data-set={skill.category ? "true" : "false"}
                        title={`设置 ${skill.name} 的分类`}
                        aria-label={`设置 ${skill.name} 的分类`}
                        onClick={event => { event.stopPropagation(); onCategory(skill); }}>
                        {skill.category || "设置分类"}
                      </button>
                    </span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
        {filtered.length === 0 && (
          <div className="empty">
            <Icon name="stack" />
            <b>{data.skills.length === 0 ? "中央库还没有技能" : "没有匹配的技能"}</b>
            <p>
              {data.skills.length === 0
                ? "点右上角「添加技能」，选择包含 SKILL.md 的文件夹。"
                : "试试其他分类、收藏范围或关键词。"}
            </p>
          </div>
        )}
      </section>
      <div style={{ height: 26 }} />
    </div>
  );
}

function fileBadge(name: string): string {
  const ext = name.includes(".") ? name.split(".").pop() ?? "" : "";
  return ext.slice(0, 3).toUpperCase() || "·";
}

function formatModified(unix: number): string {
  if (!unix) return "—";
  const date = new Date(unix * 1000);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function FolderNode({
  skill,
  path,
  name,
  depth,
  current,
  onOpen,
  defaultExpanded,
}: {
  skill: string;
  path: string;
  name: string;
  depth: number;
  current: string;
  onOpen: (path: string) => void;
  defaultExpanded?: boolean;
}) {
  const [expanded, setExpanded] = useState(Boolean(defaultExpanded));
  const [children, setChildren] = useState<SkillEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!expanded || children) return;
    let active = true;
    listSkillDir(skill, path || undefined)
      .then((listing) => {
        if (active) setChildren(listing.entries.filter((entry) => entry.isDir));
      })
      .catch((reason) => {
        if (active) setError(String(reason));
      });
    return () => {
      active = false;
    };
  }, [expanded, children, skill, path]);

  const indent = 6 + depth * 14;
  return (
    <div>
      <div className={`tree-row ${current === path ? "active" : ""}`} style={{ paddingLeft: indent }}>
        <button
          className="tree-toggle"
          aria-label={expanded ? "折叠文件夹" : "展开文件夹"}
          aria-expanded={expanded}
          onClick={() => setExpanded((value) => !value)}
        >
          <Icon name={expanded ? "chevdown" : "chev"} />
        </button>
        <button className="tree-label" onClick={() => onOpen(path)} title={path || name}>
          <Icon name="folder" />
          <span>{name}</span>
        </button>
      </div>
      {expanded && (
        <>
          {children?.map((child) => (
            <FolderNode
              key={child.path}
              skill={skill}
              path={child.path}
              name={child.name}
              depth={depth + 1}
              current={current}
              onOpen={onOpen}
            />
          ))}
          {!children && !error && (
            <div className="tree-note" style={{ paddingLeft: indent + 18 }}>
              加载中…
            </div>
          )}
          {error && (
            <div className="tree-note" style={{ paddingLeft: indent + 18 }}>
              {error}
            </div>
          )}
          {children?.length === 0 && (
            <div className="tree-note" style={{ paddingLeft: indent + 18 }}>
              没有子文件夹
            </div>
          )}
        </>
      )}
    </div>
  );
}

function renderInline(text: string, keyPrefix = "i"): ReactNode[] {
  const nodes: ReactNode[] = [];
  const pattern = /(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\))/g;
  let last = 0;
  let key = 0;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(text))) {
    if (match.index > last) nodes.push(text.slice(last, match.index));
    const token = match[0];
    if (token.startsWith("`")) {
      nodes.push(<code key={`${keyPrefix}-${key++}`}>{token.slice(1, -1)}</code>);
    } else if (token.startsWith("**")) {
      nodes.push(<strong key={`${keyPrefix}-${key++}`}>{token.slice(2, -2)}</strong>);
    } else {
      const link = /^\[([^\]]+)\]\(([^)]+)\)$/.exec(token);
      if (link) {
        nodes.push(
          <a key={`${keyPrefix}-${key++}`} href={link[2]} target="_blank" rel="noreferrer">
            {link[1]}
          </a>,
        );
      } else {
        nodes.push(token);
      }
    }
    last = match.index + token.length;
  }
  if (last < text.length) nodes.push(text.slice(last));
  return nodes;
}

function expandedIndent(whitespace: string): number {
  let width = 0;
  for (const char of whitespace) width += char === "\t" ? 4 : 1;
  return width;
}

function parseList(
  lines: string[],
  start: number,
  baseIndent: number,
  ordered: boolean,
): { node: ReactNode; next: number } {
  const itemPattern = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;
  const items: { content: string; children: ReactNode }[] = [];
  let i = start;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      const next = lines[i + 1];
      if (next !== undefined) {
        const nextMatch = itemPattern.exec(next);
        if (nextMatch && expandedIndent(nextMatch[1]) >= baseIndent) {
          i++;
          continue;
        }
      }
      break;
    }
    const match = itemPattern.exec(line);
    if (!match) {
      if (items.length > 0 && /^\s+/.test(line)) {
        items[items.length - 1].content += ` ${line.trim()}`;
        i++;
        continue;
      }
      break;
    }
    const indent = expandedIndent(match[1]);
    const itemOrdered = /\d/.test(match[2]);
    if (indent < baseIndent) break;
    if (indent === baseIndent && itemOrdered !== ordered) break;
    if (indent > baseIndent) {
      if (items.length === 0) break;
      const nested = parseList(lines, i, indent, itemOrdered);
      items[items.length - 1].children = nested.node;
      i = nested.next;
      continue;
    }
    items.push({ content: match[3], children: null });
    i++;
  }
  const List = ordered ? "ol" : "ul";
  return {
    node: (
      <List>
        {items.map((item, index) => (
          <li key={index}>
            {renderInline(item.content, `li${index}`)}
            {item.children}
          </li>
        ))}
      </List>
    ),
    next: i,
  };
}

function parseTableRow(line: string): string[] {
  let row = line.trim();
  if (row.startsWith("|")) row = row.slice(1);
  if (row.endsWith("|")) row = row.slice(0, -1);
  return row.split("|").map((cell) => cell.trim());
}

function Markdown({ source }: { source: string }) {
  const lines = source.replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;
  let key = 0;
  const itemPattern = /^(\s*)([-*+]|\d+[.)])\s+/;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }
    const fence = /^(```|~~~)\s*(\S*)/.exec(line.trim());
    if (fence) {
      const marker = fence[1];
      const lang = fence[2];
      const code: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(marker)) {
        code.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push(
        <div className="md-code" key={key++}>
          {lang && <span className="md-code-lang">{lang}</span>}
          <pre>
            <code>
              <TokenText tokens={highlightTokens(code.join("\n"), lang)} />
            </code>
          </pre>
        </div>,
      );
      continue;
    }
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    if (heading) {
      const level = heading[1].length;
      const content = renderInline(heading[2].replace(/\s+#+\s*$/, ""), `h${key}`);
      if (level === 1) blocks.push(<h1 key={key++}>{content}</h1>);
      else if (level === 2) blocks.push(<h2 key={key++}>{content}</h2>);
      else if (level === 3) blocks.push(<h3 key={key++}>{content}</h3>);
      else if (level === 4) blocks.push(<h4 key={key++}>{content}</h4>);
      else blocks.push(<h5 key={key++}>{content}</h5>);
      i++;
      continue;
    }
    if (/^\s*([-*_])\s*\1\s*\1[\s\-*_]*$/.test(line)) {
      blocks.push(<hr key={key++} />);
      i++;
      continue;
    }
    if (line.includes("|") && i + 1 < lines.length && /^\s*\|?\s*:?-{2,}/.test(lines[i + 1])) {
      const head = parseTableRow(line);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].includes("|") && lines[i].trim()) {
        rows.push(parseTableRow(lines[i]));
        i++;
      }
      blocks.push(
        <div className="md-table-wrap" key={key++}>
          <table>
            <thead>
              <tr>
                {head.map((cell, index) => (
                  <th key={index}>{renderInline(cell, `th${index}`)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row, rowIndex) => (
                <tr key={rowIndex}>
                  {row.map((cell, cellIndex) => (
                    <td key={cellIndex}>{renderInline(cell, `td${rowIndex}-${cellIndex}`)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quote: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) {
        quote.push(lines[i].replace(/^\s*>\s?/, ""));
        i++;
      }
      blocks.push(
        <blockquote key={key++}>{renderInline(quote.join(" "), `q${key}`)}</blockquote>,
      );
      continue;
    }
    if (itemPattern.test(line)) {
      const match = itemPattern.exec(line)!;
      const ordered = /\d/.test(match[2]);
      const indent = expandedIndent(match[1]);
      const list = parseList(lines, i, indent, ordered);
      blocks.push(<Fragment key={key++}>{list.node}</Fragment>);
      i = list.next;
      continue;
    }
    const paragraph: string[] = [line.trim()];
    i++;
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^(#{1,6})\s+/.test(lines[i]) &&
      !/^\s*(```|~~~)/.test(lines[i]) &&
      !/^\s*>/.test(lines[i]) &&
      !itemPattern.test(lines[i]) &&
      !/^\s*([-*_])\s*\1\s*\1[\s\-*_]*$/.test(lines[i])
    ) {
      paragraph.push(lines[i].trim());
      i++;
    }
    blocks.push(<p key={key++}>{renderInline(paragraph.join(" "), `p${key}`)}</p>);
  }
  return <div className="md-body">{blocks}</div>;
}

function TokenText({ tokens }: { tokens: CodeToken[] }) {
  return (
    <>
      {tokens.map((token, index) =>
        token.kind === "plain" ? (
          <Fragment key={index}>{token.text}</Fragment>
        ) : (
          <span key={index} className={`tok-${token.kind}`}>
            {token.text}
          </span>
        ),
      )}
    </>
  );
}

function CodeView({ source, fileName }: { source: string; fileName: string }) {
  const text = source;
  const language = languageFromFileName(fileName);
  const lineCount = useMemo(() => text.split("\n").length, [text]);
  const highlighted = useMemo(() => {
    if (!text || text.length > 200_000 || lineCount > 4000) return null;
    return highlightLines(text, language);
  }, [text, language, lineCount]);
  if (!highlighted) {
    return <pre className="code-plain">{text || "（空文件）"}</pre>;
  }
  return (
    <div className="code-view">
      <div className="code-lines">
        {highlighted.map((tokens, index) => (
          <div className="code-line" key={index}>
            <span className="ln">{index + 1}</span>
            <code className="lc">
              {tokens.length === 0 ? " " : <TokenText tokens={tokens} />}
            </code>
          </div>
        ))}
      </div>
    </div>
  );
}

function parseDelimited(source: string, delimiter: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  for (let i = 0; i < source.length; i++) {
    const char = source[i];
    if (quoted) {
      if (char === '"') {
        if (source[i + 1] === '"') {
          cell += '"';
          i++;
        } else {
          quoted = false;
        }
      } else {
        cell += char;
      }
    } else if (char === '"') {
      quoted = true;
    } else if (char === delimiter) {
      row.push(cell);
      cell = "";
    } else if (char === "\n") {
      row.push(cell);
      rows.push(row);
      row = [];
      cell = "";
    } else if (char !== "\r") {
      cell += char;
    }
  }
  if (cell.length > 0 || row.length > 0) {
    row.push(cell);
    rows.push(row);
  }
  return rows.filter((items) => items.some((item) => item.trim() !== ""));
}

function CsvView({ source, delimiter }: { source: string; delimiter: string }) {
  const all = useMemo(() => parseDelimited(source, delimiter), [source, delimiter]);
  const rows = all.slice(0, 1000);
  if (rows.length === 0) {
    return <p className="explorer-empty">（空文件）</p>;
  }
  const [head, ...body] = rows;
  return (
    <div>
      <div className="csv-wrap">
        <table className="csv-table">
          <thead>
            <tr>
              {head.map((cell, index) => (
                <th key={index}>{cell}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {body.map((row, rowIndex) => (
              <tr key={rowIndex}>
                {head.map((_, cellIndex) => (
                  <td key={cellIndex}>{row[cellIndex] ?? ""}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {all.length > 1000 && <p className="csv-note">共 {all.length} 行，仅显示前 1000 行。</p>}
    </div>
  );
}

function fileViewerKind(name: string): "markdown" | "csv" | "tsv" | "code" {
  const lower = name.toLowerCase();
  if (/\.(md|markdown|mdx)$/.test(lower)) return "markdown";
  if (lower.endsWith(".csv")) return "csv";
  if (lower.endsWith(".tsv")) return "tsv";
  return "code";
}

function FileExplorer({
  skill,
  initialFile,
  onClose,
}: {
  skill: string;
  initialFile?: string;
  onClose: () => void;
}) {
  const initialDir =
    initialFile && initialFile.includes("/")
      ? initialFile.slice(0, initialFile.lastIndexOf("/"))
      : "";
  const [current, setCurrent] = useState(initialDir);
  const [history, setHistory] = useState<string[]>([initialDir]);
  const [historyIndex, setHistoryIndex] = useState(0);
  const [listing, setListing] = useState<SkillDirListing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selectedPath, setSelectedPath] = useState<string | null>(initialFile ?? null);
  const [preview, setPreview] = useState<SkillFileContent | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);

  useEffect(() => {
    let active = true;
    setListing(null);
    setError(null);
    listSkillDir(skill, current || undefined)
      .then((result) => {
        if (active) setListing(result);
      })
      .catch((reason) => {
        if (active) setError(String(reason));
      });
    return () => {
      active = false;
    };
  }, [skill, current]);

  useEffect(() => {
    if (!selectedPath) {
      setPreview(null);
      setPreviewError(null);
      setPreviewLoading(false);
      return;
    }
    let active = true;
    setPreview(null);
    setPreviewError(null);
    setPreviewLoading(true);
    readSkillFile(skill, selectedPath)
      .then((result) => {
        if (active) setPreview(result);
      })
      .catch((reason) => {
        if (active) setPreviewError(String(reason));
      })
      .finally(() => {
        if (active) setPreviewLoading(false);
      });
    return () => {
      active = false;
    };
  }, [skill, selectedPath]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const navigate = (path: string) => {
    setSelectedPath(null);
    if (path === current) return;
    setCurrent(path);
    const next = history.slice(0, historyIndex + 1);
    next.push(path);
    setHistory(next);
    setHistoryIndex(next.length - 1);
  };

  const goHistory = (index: number) => {
    if (index < 0 || index >= history.length) return;
    setSelectedPath(null);
    setHistoryIndex(index);
    setCurrent(history[index]);
  };

  const parent = current.includes("/") ? current.slice(0, current.lastIndexOf("/")) : "";
  const crumbs = current.split("/").filter(Boolean);
  const selectedName = selectedPath?.split("/").pop() ?? selectedPath ?? "";

  return (
    <div
      className="overlay show"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="sheet explorer-sheet" role="dialog" aria-modal="true" aria-label={`${skill} 文件`}>
        <div className="explorer-head">
          <div className="explorer-title">
            <h2>{skill}</h2>
            <span className="explorer-sub">文件</span>
          </div>
          <button className="btn secondary" onClick={onClose} autoFocus>
            关闭
          </button>
        </div>
        <div className="explorer-bar">
          <div className="explorer-nav">
            <button
              className="icon-btn"
              aria-label="后退"
              title="后退"
              disabled={historyIndex <= 0}
              onClick={() => goHistory(historyIndex - 1)}
            >
              <Icon name="back" />
            </button>
            <button
              className="icon-btn"
              aria-label="前进"
              title="前进"
              disabled={historyIndex >= history.length - 1}
              onClick={() => goHistory(historyIndex + 1)}
            >
              <Icon name="chev" />
            </button>
            <button
              className="icon-btn"
              aria-label="上一级"
              title="上一级"
              disabled={!current}
              onClick={() => navigate(parent)}
            >
              <Icon name="up" />
            </button>
          </div>
          <div className="breadcrumbs">
            <button onClick={() => navigate("")}>{skill}</button>
            {crumbs.map((crumb, i) => (
              <Fragment key={crumbs.slice(0, i + 1).join("/")}>
                <Icon name="chev" />
                <button onClick={() => navigate(crumbs.slice(0, i + 1).join("/"))}>{crumb}</button>
              </Fragment>
            ))}
          </div>
        </div>
        <div className="explorer-body">
          <aside className="explorer-tree" aria-label="文件夹">
            <FolderNode
              skill={skill}
              path=""
              name={skill}
              depth={0}
              current={current}
              onOpen={navigate}
              defaultExpanded
            />
          </aside>
          <div className="explorer-main">
            {selectedPath ? (
              <div className="explorer-reader">
                <div className="reader-head">
                  <button className="btn ghost" onClick={() => setSelectedPath(null)}>
                    <Icon name="back" />
                    文件列表
                  </button>
                  <span className="avatar filebadge entry-badge">
                    {fileBadge(selectedName)}
                  </span>
                  <div className="reader-title">
                    <b>{selectedName}</b>
                    <span>
                      {selectedPath}
                      {preview ? ` · ${formatSize(preview.size)}` : ""}
                    </span>
                  </div>
                </div>
                <div className="reader-scroll">
                  {previewError ? (
                    <div className="file-state error">{previewError}</div>
                  ) : previewLoading ? (
                    <div className="file-state">正在读取文件…</div>
                  ) : preview ? (
                    <div
                      className={`reader-doc ${fileViewerKind(selectedName) === "code" ? "code" : "table"}`}
                    >
                      {fileViewerKind(selectedName) === "markdown" ? (
                        <Markdown source={preview.content} />
                      ) : fileViewerKind(selectedName) === "csv" ? (
                        <CsvView source={preview.content} delimiter="," />
                      ) : fileViewerKind(selectedName) === "tsv" ? (
                        <CsvView source={preview.content} delimiter="\t" />
                      ) : (
                        <CodeView source={preview.content} fileName={selectedName} />
                      )}
                      {preview.truncated && (
                        <p className="file-truncated">
                          文件较大，仅预览前 1 MB，完整内容请在资源管理器中查看。
                        </p>
                      )}
                    </div>
                  ) : null}
                </div>
              </div>
            ) : (
              <>
                <div className="explorer-columns">
                  <span>名称</span>
                  <span>修改时间</span>
                  <span>大小</span>
                </div>
                <div className="explorer-list">
                  {error ? (
                    <p className="explorer-empty">读取目录失败：{error}</p>
                  ) : !listing ? (
                    <p className="explorer-empty">正在读取目录…</p>
                  ) : listing.entries.length === 0 ? (
                    <p className="explorer-empty">此文件夹为空</p>
                  ) : (
                    listing.entries.map((entry) => (
                      <button
                        key={entry.path}
                        className="explorer-row"
                        onClick={() =>
                          entry.isDir ? navigate(entry.path) : setSelectedPath(entry.path)
                        }
                        title={entry.name}
                      >
                        <span className="explorer-name">
                          {entry.isDir ? (
                            <span className="entry-ic">
                              <Icon name="folder" />
                            </span>
                          ) : (
                            <span className="avatar filebadge entry-badge">
                              {fileBadge(entry.name)}
                            </span>
                          )}
                          <span>{entry.name}</span>
                        </span>
                        <span className="explorer-date">{formatModified(entry.modified)}</span>
                        <span className="explorer-size">
                          {entry.isDir ? "—" : formatSize(entry.size)}
                        </span>
                      </button>
                    ))
                  )}
                  {listing?.truncated && (
                    <p className="explorer-empty">项目过多，仅显示前 2000 个。</p>
                  )}
                </div>
                <div className="explorer-status">
                  <span>
                    {listing
                      ? `${listing.entries.length} 个项目`
                      : error
                        ? "读取失败"
                        : "正在读取…"}
                  </span>
                  {current && <span>{current}</span>}
                </div>
              </>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

export function Detail({
  data,
  skill,
  onFavorite,
  onCategory,
  onBack,
  onCreateLink,
  onRemoveLink,
  onLinkAll,
  onUnlinkAll,
  onReplace,
  onReveal,
  onRevealAgent,
  onCopyPath,
  onOpenSync,
  onArchive,
  update,
  checking,
  onCheckUpdates,
  onUpdate,
  onAttachSource,
  onPublish,
  onEditScope,
}: OrganizationActions & {
  data: ScanResult;
  skill: SkillInfo;
  onBack: () => void;
  onCreateLink: (agent: string) => void;
  onRemoveLink: (agent: string) => void;
  onLinkAll: (agents: string[]) => void;
  onUnlinkAll: (agents: string[]) => void;
  onReplace: (agent: string) => void;
  onReveal: () => void;
  onRevealAgent: (agent: string) => void;
  onCopyPath: () => void;
  onOpenSync: () => void;
  onArchive: () => void;
  update?: SkillUpdate;
  checking: boolean;
  onCheckUpdates: () => void;
  onUpdate: () => void;
  onAttachSource: () => void;
  onPublish: () => void;
  onEditScope: (skills: string[], initial: SkillScope) => void;
}) {
  const index = data.skills.indexOf(skill);
  const isGlobal = skill.scope.mode === "global";
  const linkedProjects = data.projects.filter((project) => project.skills.includes(skill.name));
  const absolute = `${data.centralRoot}\\${skill.name}`;
  const unlinked = data.agents.filter(
    (agent) => (skill.agents[agent.id] ?? "none") === "none",
  );
  const linked = data.agents.filter((agent) => skill.agents[agent.id] === "link");
  const [explorer, setExplorer] = useState<{ file?: string } | null>(null);

  return (
    <div className="page">
      <button className="back" onClick={onBack}>
        <Icon name="back" />
        技能库
      </button>
      <div className="dhead">
        <SkillIcon skill={skill} index={index} big />
        <div className="t">
          <h1>{skill.name}</h1>
          {skill.description && <p className="ddesc">{skill.description}</p>}
          <div className="meta">
            {formatSize(skill.sizeBytes)} · {skill.files.toLocaleString()} 个文件 ·{" "}
            {formatDate(skill.modified)}修改
          </div>
        </div>
        <div className="acts">
          <button className="btn secondary favorite" aria-pressed={skill.favorite} onClick={() => onFavorite(skill)}>
            <Icon name="star" />{skill.favorite ? "已收藏" : "收藏"}
          </button>
          <button className="btn secondary" onClick={onPublish}>
            <Icon name="cloud" />
            发布到市场
          </button>
          <button className="btn secondary" onClick={onArchive}>
            <Icon name="archive" />
            归档
          </button>
          <button className="btn secondary" onClick={onReveal}>
            <Icon name="open" />
            在资源管理器中显示
          </button>
        </div>
      </div>
      <div className="pathrow">
        <code>{absolute}</code>
        <button className="btn ghost" onClick={() => setExplorer({})}>
          <Icon name="folder" />
          浏览文件
        </button>
        <button className="btn ghost" onClick={onCopyPath}>
          复制
        </button>
      </div>
      <div className="cols">
        <div className="colmain">
          <section className="group">
            <div className="group-head">
              <span className="gh-title">
                <b>全局安装位置</b>
                {isGlobal ? (
                  <>
                    <button
                      className="btn ghost"
                      onClick={() => onLinkAll(unlinked.map((agent) => agent.id))}
                    >
                      全部链接{unlinked.length > 0 && `（${unlinked.length}）`}
                    </button>
                    <button
                      className="btn ghost"
                      onClick={() => onUnlinkAll(linked.map((agent) => agent.id))}
                    >
                      全部取消链接{linked.length > 0 && `（${linked.length}）`}
                    </button>
                  </>
                ) : (
                  <span className="scope-inline-note">项目级技能，由项目链接管理</span>
                )}
              </span>
              <span>{data.agents.length} 个 Agent</span>
            </div>
            {!isGlobal && (
              <div className="scope-note">
                <Icon name="folder" />
                <span>该技能不会出现在全局 Agent 目录中，只在下方匹配项目的对应目录里创建链接。</span>
              </div>
            )}
            {data.agents.map((agent) => {
              const status = skill.agents[agent.id] ?? "none";
              const meta = statusMeta[status];
              return (
                <div className="arow" key={agent.id}>
                  <AgentAvatar agent={agent} className="avatar" />
                  <span className="a-t">
                    <b>{agent.name}</b>
                    <code>
                      {formatHome(agent.dir, data.home)}/{skill.name}
                    </code>
                  </span>
                  <span className={`pill ${status}`}>
                    <Icon name={meta.icon} />
                    {meta.label}
                  </span>
                  {status === "link" && (
                    <>
                      <button className="btn ghost" onClick={() => onRevealAgent(agent.id)}>
                        打开目录
                      </button>
                      <button className="btn ghost" onClick={() => onRemoveLink(agent.id)}>
                        取消链接
                      </button>
                    </>
                  )}
                  {status === "copy" && isGlobal && (
                    <button className="btn ghost" onClick={() => onReplace(agent.id)}>
                      替换为链接
                    </button>
                  )}
                  {status === "none" && isGlobal && (
                    <button className="btn ghost" onClick={() => onCreateLink(agent.id)}>
                      创建链接
                    </button>
                  )}
                </div>
              );
            })}
          </section>
          {!isGlobal && (
            <section className="group">
              <div className="group-head">
                <b>项目链接</b>
                <span>{linkedProjects.length} 个项目</span>
              </div>
              {linkedProjects.length === 0 && (
                <div className="scope-note">
                  <Icon name="warn" />
                  <span>当前没有匹配的项目，请到「项目」页登记项目并配置标签。</span>
                </div>
              )}
              {linkedProjects.map((project) => {
                const links = project.links.filter((link) => link.skill === skill.name);
                return (
                  <div className="proj-link-row" key={project.id}>
                    <span className="a-t">
                      <b>{project.name}</b>
                      <code>
                        {project.tags.length ? project.tags.join(" · ") : "无标签"} · {project.path}
                      </code>
                    </span>
                    <span className="pill-set">
                      {!project.exists && <span className="pill copy">目录不存在</span>}
                      {links.length === 0 && project.exists && (
                        <span className="pill none">没有可用 Agent</span>
                      )}
                      {links.map((link) => {
                        const agentName =
                          data.agents.find((agent) => agent.id === link.agent)?.name ??
                          link.agent;
                        const cls =
                          link.status === "link"
                            ? "link"
                            : link.status === "conflict"
                              ? "copy"
                              : "none";
                        const label =
                          link.status === "link"
                            ? "已链接"
                            : link.status === "conflict"
                              ? "同名冲突"
                              : "未链接";
                        return (
                          <span className={`pill ${cls}`} key={link.agent}>
                            {agentName} · {label}
                          </span>
                        );
                      })}
                    </span>
                  </div>
                );
              })}
            </section>
          )}
        </div>
        <div className="colside">
          <section className="group">
            <div className="group-head">
              <b>详细信息</b>
              {skill.source ? (
                <span className="gh-title">
                  <button
                    className="btn ghost"
                    disabled={checking}
                    onClick={onCheckUpdates}
                  >
                    <Icon name="sync" className={checking ? "spin" : undefined} />
                    检查更新
                  </button>
                  {update && (
                    <button className="btn ghost" onClick={onUpdate}>
                      更新到 {update.latest.slice(0, 7)}
                    </button>
                  )}
                </span>
              ) : (
                <button className="btn ghost" onClick={onAttachSource}>
                  关联更新来源
                </button>
              )}
            </div>
            <div className="irow">
              <span className="k">适用范围</span>
              <button
                className="scope-chip"
                data-mode={skill.scope.mode}
                title={`设置 ${skill.name} 的适用范围（当前：${fullScopeLabel(skill.scope, data.projects)}）`}
                onClick={() => onEditScope([skill.name], skill.scope)}
              >
                {scopeLabel(skill.scope, data.projects)}
              </button>
            </div>
            <div className="irow">
              <span className="k">分类</span>
              <button className="category-chip" data-set={skill.category ? "true" : "false"} onClick={() => onCategory(skill)}>{skill.category || "设置分类"}</button>
            </div>
            <div className="irow">
              <span className="k">大小</span>
              <span className="v">{formatSize(skill.sizeBytes)}</span>
            </div>
            <div className="irow">
              <span className="k">文件</span>
              <span className="v">{skill.files.toLocaleString()} 个</span>
            </div>
            <div className="irow">
              <span className="k">修改时间</span>
              <span className="v">{formatDate(skill.modified)}</span>
            </div>
            {skill.source && (
              <>
                <div className="irow">
                  <span className="k">更新来源</span>
                  <span className="v">
                    <code>
                      {skill.source.repo}
                      {skill.source.subdir ? ` / ${skill.source.subdir}` : ""}
                    </code>
                  </span>
                </div>
                <div className="irow">
                  <span className="k">已装版本</span>
                  <span className="v">
                    <code>{skill.source.commit.slice(0, 7)}</code>
                    {update && ` → ${update.latest.slice(0, 7)}`}
                  </span>
                </div>
              </>
            )}
            <div className="irow">
              <span className="k">中央库</span>
              <span className="v">
                <code>{formatHome(absolute, data.home)}</code>
              </span>
            </div>
          </section>
          <section className="group">
            <div className="group-head">
              <b>同步</b>
            </div>
            <div className="syncbox">
              <b>{data.agents.length} 个 Agent 共用中央库</b>
              <p>在「同步」页连接私有 Git 仓库，即可把中央库推送到远端。</p>
              <button className="btn secondary" onClick={onOpenSync}>
                查看同步状态
              </button>
            </div>
          </section>
        </div>
      </div>
      <div style={{ height: 26 }} />
      {explorer && (
        <FileExplorer
          skill={skill.name}
          initialFile={explorer.file}
          onClose={() => setExplorer(null)}
        />
      )}
    </div>
  );
}

const MARKET_CACHE_TTL = 30_000;

interface MarketCacheEntry {
  catalog: MarketCatalog;
  fetchedAt: number;
}

let marketCache: MarketCacheEntry | null = null;

export function clearMarketCache() {
  marketCache = null;
}

function stripFrontmatter(source: string): string {
  const text = source.replace(/^﻿/, "").replace(/\r\n/g, "\n");
  const match = /^---[ \t]*\n[\s\S]*?\n---[ \t]*(?:\n|$)/.exec(text);
  return match ? text.slice(match[0].length) : text;
}

export function MarketView({
  data,
  onInstall,
}: {
  data: ScanResult;
  onInstall: (name: string) => Promise<boolean>;
}) {
  const [catalog, setCatalog] = useState<MarketCatalog | null>(
    () => marketCache?.catalog ?? null,
  );
  const [loading, setLoading] = useState(() => !marketCache);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("*");
  const [menuOpen, setMenuOpen] = useState(false);
  const [selected, setSelected] = useState<MarketSkill | null>(null);
  const [installing, setInstalling] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  const load = (silent = false) => {
    if (!silent) {
      setRefreshing(true);
      if (!marketCache) setLoading(true);
      setError(null);
    }
    marketCatalog()
      .then((next) => {
        marketCache = { catalog: next, fetchedAt: Date.now() };
        setCatalog(next);
        setError(null);
      })
      .catch((err) => {
        if (!silent) setError(String(err));
      })
      .finally(() => {
        if (!silent) {
          setLoading(false);
          setRefreshing(false);
        }
      });
  };

  useEffect(() => {
    const cached = marketCache;
    if (cached) {
      setCatalog(cached.catalog);
      setLoading(false);
      if (Date.now() - cached.fetchedAt > MARKET_CACHE_TTL) load(true);
    } else {
      load();
    }
  }, []);

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (event: MouseEvent) => {
      if (!menuRef.current?.contains(event.target as Node)) setMenuOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenuOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  useEffect(() => {
    if (!selected) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setSelected(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected]);

  const skills = catalog?.skills ?? [];
  const installed = new Set(data.skills.map((skill) => skill.name));
  const categories = [...new Set(skills.map((skill) => skill.category).filter(Boolean))].sort();
  const categoryFilter =
    category.startsWith("category:") && !categories.includes(category.slice(9))
      ? "*"
      : category;
  const categoryOptions = [
    { value: "*", label: "全部分类" },
    { value: "", label: "未分类" },
    ...categories.map((name) => ({ value: "category:" + name, label: name })),
  ];
  const categoryLabel =
    categoryOptions.find((option) => option.value === categoryFilter)?.label ?? "全部分类";
  const filtered = skills.filter(
    (skill) =>
      matchesSearch(query, [skill.name, skill.description, skill.category, skill.author]) &&
      (categoryFilter === "*" ||
        categoryFilter === (skill.category ? "category:" + skill.category : "")),
  );

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>技能市场</h1>
          <p className="sub">
            浏览并安装其他用户共享的技能。安装后写入中央库并链接到可用 Agent，更新在「技能库」中确认。
          </p>
        </div>
        <div className="head-actions">
          <button
            className="btn secondary"
            onClick={() => load()}
            disabled={refreshing || (loading && !catalog)}
          >
            <Icon name="sync" className={refreshing || loading ? "spin" : undefined} />
            刷新
          </button>
          <label className="search">
            <Icon name="search" />
            <input
              value={query}
              onChange={(event) => setQuery(event.currentTarget.value)}
              placeholder="搜索名称、描述或分类"
              aria-label="搜索市场技能（名称、描述或分类）"
            />
          </label>
        </div>
      </div>
      <section className="group plain" style={{ marginTop: 2 }}>
        <div className="group-head library-heading">
          <div className="gh-title">
            <div className="filter-menu" ref={menuRef}>
              <button
                type="button"
                className="filter-trigger"
                aria-haspopup="listbox"
                aria-expanded={menuOpen}
                onClick={() => setMenuOpen((open) => !open)}
              >
                <span className="label">{categoryLabel}</span>
                <Icon name="chevdown" />
              </button>
              {menuOpen && (
                <div className="filter-pop" role="listbox" aria-label="筛选市场分类">
                  {categoryOptions.map((option) => (
                    <button
                      key={option.value || "none"}
                      type="button"
                      role="option"
                      aria-selected={categoryFilter === option.value}
                      className={categoryFilter === option.value ? "on" : undefined}
                      onClick={() => {
                        setCategory(option.value);
                        setMenuOpen(false);
                      }}
                    >
                      <span>{option.label}</span>
                      {categoryFilter === option.value && <Icon name="check" />}
                    </button>
                  ))}
                </div>
              )}
            </div>
            <span className="count">{filtered.length} 个</span>
          </div>
          <span className="gh-tools">
            {catalog && <span>{catalog.repo.replace("https://", "")}</span>}
          </span>
        </div>
        {loading && !catalog && (
          <div className="empty">
            <Icon name="cloud" />
            <b>正在加载市场…</b>
            <p>从市场仓库读取技能索引。</p>
          </div>
        )}
        {!loading && error && (
          <div className="empty">
            <Icon name="warn" />
            <b>市场加载失败</b>
            <p>{error}</p>
            <button className="btn secondary" onClick={() => load()}>
              重试
            </button>
          </div>
        )}
        {catalog && filtered.length > 0 && (
          <div className="cards">
            {filtered.map((skill) => {
              const isInstalled = installed.has(skill.name);
              return (
                <div
                  className="card"
                  key={skill.name}
                  role="button"
                  tabIndex={0}
                  onClick={() => setSelected(skill)}
                  onKeyDown={(event) => {
                    if (event.target !== event.currentTarget) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      setSelected(skill);
                    }
                  }}
                >
                  <div className="card-head">
                    <SkillIcon skill={skill} index={skills.indexOf(skill)} />
                    <span className="nm">
                      <b>{skill.name}</b>
                      <em>
                        {skill.author || "匿名"} · {skill.files.length} 个文件
                      </em>
                    </span>
                    <span className="chev">
                      <Icon name="chev" />
                    </span>
                  </div>
                  <p className="card-desc">{skill.description || "暂无描述"}</p>
                  <div className="card-foot">
                    <span className="left">
                      {isInstalled ? (
                        <span className="pill link">
                          <Icon name="check" />
                          已安装
                        </span>
                      ) : (
                        <span className="pill none">
                          <Icon name="dash" />
                          未安装
                        </span>
                      )}
                    </span>
                    <span className="none">{skill.category || "未分类"}</span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
        {catalog && filtered.length === 0 && (
          <div className="empty">
            <Icon name="store" />
            <b>{skills.length === 0 ? "市场还没有技能" : "没有匹配的技能"}</b>
            <p>
              {skills.length === 0
                ? "在技能详情页点「发布到市场」，直接发布第一个技能。"
                : "试试其他分类或关键词。"}
            </p>
          </div>
        )}
      </section>
      {selected && (
        <div
          className="overlay show"
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) setSelected(null);
          }}
        >
          <div
            className="sheet wide market-sheet"
            role="dialog"
            aria-modal="true"
            aria-label={selected.name}
          >
            <div className="market-detail-head">
              <SkillIcon
                skill={selected}
                index={Math.max(
                  0,
                  skills.findIndex((skill) => skill.name === selected.name),
                )}
              />
              <div className="market-detail-title">
                <h2>{selected.name}</h2>
                <p className="sd">
                  {selected.author || "匿名"} · {selected.files.length} 个文件 ·{" "}
                  {selected.category || "未分类"}
                </p>
              </div>
              <span
                className={`pill ${installed.has(selected.name) ? "link" : "none"}`}
              >
                <Icon name={installed.has(selected.name) ? "check" : "dash"} />
                {installed.has(selected.name) ? "已安装" : "未安装"}
              </span>
            </div>
            {selected.description && (
              <p className="market-detail-desc">{selected.description}</p>
            )}
            <div className="warnbox">
              <Icon name="warn" />
              <span>
                技能是给 AI Agent 的指令，可能包含脚本或提示注入。安装前请阅读下面的 SKILL.md；更新前会再确认一次。
              </span>
            </div>
            <div className="market-detail-doc">
              {selected.skillMd ? (
                <Markdown source={stripFrontmatter(selected.skillMd)} />
              ) : (
                <p className="market-detail-empty">
                  索引中没有 SKILL.md 内容，请在市场仓库查看。
                </p>
              )}
            </div>
            {selected.files.length > 0 && (
              <div className="market-files" aria-label="包含的文件">
                {selected.files.slice(0, 60).map((file) => (
                  <code key={file}>{file}</code>
                ))}
                {selected.files.length > 60 && <code>+{selected.files.length - 60}</code>}
              </div>
            )}
            <div className="actions">
              <button className="btn secondary" onClick={() => setSelected(null)}>
                关闭
              </button>
              <button
                className="btn primary"
                disabled={installing || installed.has(selected.name)}
                onClick={() => {
                  const name = selected.name;
                  setInstalling(true);
                  void onInstall(name).then((ok) => {
                    setInstalling(false);
                    if (ok) setSelected(null);
                  });
                }}
              >
                {installed.has(selected.name)
                  ? "已安装"
                  : installing
                    ? "安装中…"
                    : "安装到中央库"}
              </button>
            </div>
          </div>
        </div>
      )}
      <div style={{ height: 26 }} />
    </div>
  );
}

export function Targets({
  data,
  onOpenAgent,
  onRemoveOrphans,
}: {
  data: ScanResult;
  onOpenAgent: (agent: string) => void;
  onRemoveOrphans: (agent: string, count: number) => void;
}) {
  const totals = countByStatus(data);

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>目标 Agent</h1>
          <p className="sub">
            {data.agents.length} 个 Agent 目录，共 {totals.links} 个链接、{totals.copies} 个独立副本。
          </p>
        </div>
      </div>
      <div className="statsline">
        <span>
          <i className="dot blue" />
          <b>{totals.links}</b> 个链接
        </span>
        <span>
          <i className="dot orange" />
          <b>{totals.copies}</b> 个独立副本
        </span>
        <span>
          <i className="dot orange" />
          <b>{totals.orphans}</b> 个孤立链接
        </span>
      </div>
      <section className="group" style={{ marginTop: 2 }}>
        {data.agents.map((agent) => {
          const installed = data.skills.filter(
            (skill) => (skill.agents[agent.id] ?? "none") !== "none",
          );
          const links = installed.filter((skill) => skill.agents[agent.id] === "link").length;
          const copies = installed.filter((skill) => skill.agents[agent.id] === "copy").length;
          const orphans = data.orphans.filter((orphan) => orphan.agent === agent.id);
          const orphanDir = orphans[0]
            ? orphans[0].target.replace(/[\\/][^\\/]+$/, "") || orphans[0].target
            : "";
          return (
            <div key={agent.id}>
              <div className="target-row">
                <AgentAvatar agent={agent} className="t-av" />
                <span className="t-t">
                  <b>{agent.name}</b>
                  <code>{formatHome(agent.dir, data.home)}</code>
                </span>
                <span className="counts">
                  <b>{installed.length}</b> 个技能 · {links} 个链接
                  {copies > 0 && (
                    <>
                      {" · "}
                      <em>{copies} 个副本</em>
                    </>
                  )}
                  {orphans.length > 0 && (
                    <>
                      {" · "}
                      <em>{orphans.length} 个孤立链接</em>
                    </>
                  )}
                </span>
                <button className="btn secondary" onClick={() => onOpenAgent(agent.id)}>
                  打开目录
                </button>
              </div>
              {orphans.length > 0 && (
                <div className="orphans">
                  <div className="oh">
                    <Icon name="warn" />
                    {orphans.length} 个链接指向中央库之外
                  </div>
                  <div className="op">
                    <code>{formatHome(orphanDir, data.home)}</code>
                    {orphans.length > 1 ? " 等位置" : ""} 不在中央库中。链接不会被自动删除。
                  </div>
                  <div className="opills">
                    {orphans.map((orphan) => (
                      <span className="opill" key={orphan.name}>
                        {orphan.name}
                        <code>→ 旧路径</code>
                      </span>
                    ))}
                  </div>
                  <div className="orphan-actions">
                    <button onClick={() => onRemoveOrphans(agent.id, orphans.length)}>
                      移除 {orphans.length} 个链接
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })}
      </section>
      <p className="sub" style={{ marginTop: 14, fontSize: 12 }}>
        孤立链接只存在于 Agent 目录，中央库没有对应技能。移除只删链接，不动中央库。
      </p>
      <div style={{ height: 26 }} />
    </div>
  );
}

type ProjectSkillState = {
  kind: "ok" | "pending" | "conflict" | "noagent" | "missing";
  cls: "link" | "copy" | "none";
  label: string;
  links: ProjectView["links"];
};

function projectAgentBase(agent: AgentInfo): string {
  const parts = agent.dir.replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts.length >= 2 ? parts[parts.length - 2] : `.${agent.id}`;
}

function projectAgentDir(projectPath: string, agent: AgentInfo): string {
  return `${projectPath.replace(/[\\/]+$/, "")}/${projectAgentBase(agent)}/skills`;
}

function projectSkillState(project: ProjectView, skillName: string): ProjectSkillState {
  const links = project.links.filter((link) => link.skill === skillName);
  if (!project.exists) {
    return { kind: "missing", cls: "copy", label: "目录不存在", links };
  }
  if (links.length === 0) {
    return { kind: "noagent", cls: "none", label: "没有可用 Agent", links };
  }
  if (links.some((link) => link.status === "conflict")) {
    return { kind: "conflict", cls: "copy", label: "同名冲突", links };
  }
  if (links.some((link) => link.status === "missing")) {
    return { kind: "pending", cls: "copy", label: "待对齐", links };
  }
  return { kind: "ok", cls: "link", label: "已生效", links };
}

function projectAgentsFor(data: ScanResult, project: ProjectView): AgentInfo[] {
  return data.agents.filter(
    (agent) =>
      agent.projectLevel &&
      (project.agents.length === 0 || project.agents.includes(agent.id)),
  );
}

function linkStatusMeta(link: ProjectView["links"][number]) {
  if (link.status === "link") return { cls: "link", label: "已链接" };
  if (link.status === "conflict") return { cls: "copy", label: "同名冲突" };
  return { cls: "none", label: "待对齐" };
}

function ProjectDetail({
  data,
  project,
  onBack,
  onEdit,
  onRemove,
  onReveal,
  onReconcile,
  onOpenSkill,
  onOpenLibrary,
}: {
  data: ScanResult;
  project: ProjectView;
  onBack: () => void;
  onEdit: () => void;
  onRemove: () => void;
  onReveal: () => void;
  onReconcile: () => void;
  onOpenSkill: (name: string) => void;
  onOpenLibrary: () => void;
}) {
  const agents = projectAgentsFor(data, project);
  const globalCount = data.skills.filter((skill) => skill.scope.mode === "global").length;
  const entries = project.skills.flatMap((name) => {
    const skill = data.skills.find((item) => item.name === name);
    return skill ? [{ skill, state: projectSkillState(project, name) }] : [];
  });
  const conflictLinks = project.links.filter((link) => link.status === "conflict");
  const explicitAgents = project.agents
    .map((id) => data.agents.find((agent) => agent.id === id)?.name)
    .filter((name): name is string => !!name);

  return (
    <div className="page">
      <button className="back" onClick={onBack}>
        <Icon name="back" />
        项目
      </button>
      <div className="dhead">
        <span className={`pdicon${project.exists ? "" : " missing"}`}>
          <Icon name="folder" />
        </span>
        <div className="t">
          <h1>{project.name}</h1>
          <div className="pd-tags">
            {project.tags.length === 0 ? (
              <span className="tag-empty">未设置标签</span>
            ) : (
              project.tags.map((tag) => (
                <span className="tag-pill" key={tag}>
                  {tag}
                </span>
              ))
            )}
          </div>
          <div className="meta">
            {project.skills.length} 个项目级技能 · {agents.length} 个生效 Agent
            {project.agents.length === 0 ? "（默认全部）" : ""}
          </div>
        </div>
        <div className="acts">
          <button className="btn secondary" onClick={onReconcile}>
            <Icon name="sync" />
            对齐链接
          </button>
          <button className="btn secondary" onClick={onEdit}>
            <Icon name="gear" />
            编辑项目
          </button>
          <button className="btn secondary" onClick={onRemove}>
            <Icon name="archive" />
            移除
          </button>
        </div>
      </div>
      <div className="pathrow">
        <code>{project.path}</code>
        <button className="btn ghost" onClick={onReveal}>
          <Icon name="open" />
          打开目录
        </button>
      </div>
      {!project.exists && (
        <div className="alert" style={{ marginTop: 12 }}>
          <span className="alert-ic">
            <Icon name="warn" />
          </span>
          <div className="alert-copy">
            <b>项目目录不存在</b>
            <p>可能已被移动或删除；请移除后重新添加，或把目录恢复到原路径再对齐链接。</p>
          </div>
        </div>
      )}
      {conflictLinks.length > 0 && (
        <div className="alert" style={{ marginTop: 12 }}>
          <span className="alert-ic">
            <Icon name="warn" />
          </span>
          <div className="alert-copy">
            <b>有 {conflictLinks.length} 处同名真实目录冲突</b>
            <p>为避免覆盖，应用不会改动这些目录；请先在项目中处理同名目录后重新对齐。</p>
          </div>
        </div>
      )}
      <div className="cols" style={{ marginTop: 16 }}>
        <div className="colmain">
          <section className="group">
            <div className="group-head">
              <span className="gh-title">
                <b>项目级技能</b>
                <button className="btn ghost" onClick={onOpenLibrary}>
                  去技能库设置范围
                </button>
              </span>
              <span>{entries.length} 个</span>
            </div>
            {entries.length === 0 ? (
              <div className="empty">
                <Icon name="stack" />
                <b>还没有匹配此项目的技能</b>
                <p>到技能库把技能的适用范围设为这个项目的标签，或指定到此项目。</p>
              </div>
            ) : (
              entries.map(({ skill, state }) => (
                <div className="pds-row" key={skill.name}>
                  <div className="pds-head">
                    <SkillIcon skill={skill} index={data.skills.indexOf(skill)} />
                    <span className="a-t">
                      <b>{skill.name}</b>
                      <em>
                        {scopeLabel(skill.scope, data.projects)}
                        {skill.category ? ` · ${skill.category}` : " · 未分类"}
                      </em>
                    </span>
                    <span className={`pill ${state.cls}`}>{state.label}</span>
                    <button className="btn ghost" onClick={() => onOpenSkill(skill.name)}>
                      查看技能
                    </button>
                  </div>
                  {skill.description && <p className="pds-desc">{skill.description}</p>}
                  <div className="pds-links">
                    {state.links.length === 0 ? (
                      <span className="tag-empty">当前没有可用的项目级 Agent</span>
                    ) : (
                      state.links.map((link) => {
                        const agentName =
                          data.agents.find((agent) => agent.id === link.agent)?.name ??
                          link.agent;
                        const meta = linkStatusMeta(link);
                        return (
                          <span className={`pill ${meta.cls}`} key={link.agent}>
                            {agentName} · {meta.label}
                          </span>
                        );
                      })
                    )}
                  </div>
                </div>
              ))
            )}
          </section>
          <section className="group">
            <div className="group-head">
              <b>项目 Agent 目录</b>
              <span>{agents.length} 个</span>
            </div>
            {agents.length === 0 ? (
              <div className="empty">
                <Icon name="branch" />
                <b>没有可用的项目级 Agent</b>
                <p>需要本机已安装 Claude Code、Cursor 等支持项目级技能目录的 Agent。</p>
              </div>
            ) : (
              agents.map((agent) => {
                const links = project.links.filter((link) => link.agent === agent.id);
                const linked = links.filter((link) => link.status === "link").length;
                const pending = links.filter((link) => link.status === "missing").length;
                const conflicts = links.filter((link) => link.status === "conflict").length;
                return (
                  <div className="arow" key={agent.id}>
                    <AgentAvatar agent={agent} className="avatar" />
                    <span className="a-t">
                      <b>{agent.name}</b>
                      <code>{projectAgentDir(project.path, agent)}</code>
                    </span>
                    <span className="pill-set">
                      {linked > 0 && <span className="pill link">{linked} 个已链接</span>}
                      {pending > 0 && <span className="pill copy">{pending} 个待对齐</span>}
                      {conflicts > 0 && <span className="pill copy">{conflicts} 个冲突</span>}
                      {links.length === 0 && <span className="pill none">无项目级技能</span>}
                    </span>
                  </div>
                );
              })
            )}
          </section>
        </div>
        <div className="colside">
          <section className="group">
            <div className="group-head">
              <b>项目信息</b>
            </div>
            <div className="irow">
              <span className="k">项目名称</span>
              <span className="v">{project.name}</span>
            </div>
            <div className="irow">
              <span className="k">项目目录</span>
              <span className="v">
                <code>{project.path}</code>
              </span>
            </div>
            <div className="irow">
              <span className="k">项目类型</span>
              <span className="v">
                {project.tags.length === 0 ? (
                  <span className="tag-empty">未设置标签</span>
                ) : (
                  <span className="pill-set">
                    {project.tags.map((tag) => (
                      <span className="tag-pill" key={tag}>
                        {tag}
                      </span>
                    ))}
                  </span>
                )}
              </span>
            </div>
            <div className="irow">
              <span className="k">参与 Agent</span>
              <span className="v">
                {explicitAgents.length > 0 ? explicitAgents.join("、") : "默认全部支持项目级的 Agent"}
              </span>
            </div>
            <div className="irow">
              <span className="k">项目级技能</span>
              <span className="v">{project.skills.length} 个</span>
            </div>
            <div className="irow">
              <span className="k">全局技能</span>
              <span className="v">{globalCount} 个（所有项目可用）</span>
            </div>
            <div className="irow">
              <span className="k">目录状态</span>
              <span className="v">
                {project.exists ? (
                  "正常"
                ) : (
                  <span className="scope-inline-note">不存在</span>
                )}
              </span>
            </div>
          </section>
          <section className="group">
            <div className="group-head">
              <b>链接说明</b>
            </div>
            <div className="syncbox">
              <b>按项目隔离的技能链接</b>
              <p>
                匹配的项目会在各 Agent 的技能目录中创建指向中央库的目录链接，同时从全局目录移除；
                链接会写入项目本地的 .git/info/exclude，不会污染仓库。
              </p>
              <button className="btn secondary" onClick={onReconcile}>
                <Icon name="sync" />
                对齐链接
              </button>
            </div>
          </section>
        </div>
      </div>
      <div style={{ height: 26 }} />
    </div>
  );
}

export function Projects({
  data,
  onAdd,
  onEdit,
  onRemove,
  onReconcile,
  onReveal,
  onOpenSkill,
  onOpenLibrary,
}: {
  data: ScanResult;
  onAdd: () => void;
  onEdit: (project: ProjectView) => void;
  onRemove: (project: ProjectView) => void;
  onReconcile: () => void;
  onReveal: (project: ProjectView) => void;
  onOpenSkill: (name: string) => void;
  onOpenLibrary: () => void;
}) {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const selected = data.projects.find((project) => project.id === selectedId);
  const projectSkills = data.skills.filter((skill) => skill.scope.mode !== "global");

  let readyPairs = 0;
  let pendingPairs = 0;
  let conflictPairs = 0;
  for (const project of data.projects) {
    for (const skillName of project.skills) {
      const state = projectSkillState(project, skillName);
      if (state.kind === "ok") readyPairs += 1;
      else if (state.kind === "conflict") conflictPairs += 1;
      else pendingPairs += 1;
    }
  }

  if (selected) {
    return (
      <ProjectDetail
        data={data}
        project={selected}
        onBack={() => setSelectedId(null)}
        onEdit={() => onEdit(selected)}
        onRemove={() => onRemove(selected)}
        onReveal={() => onReveal(selected)}
        onReconcile={onReconcile}
        onOpenSkill={onOpenSkill}
        onOpenLibrary={onOpenLibrary}
      />
    );
  }

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>项目</h1>
          <p className="sub">
            按项目类型或指定项目投放技能链接：项目级技能只出现在匹配项目的技能目录中，不占用全局 Agent 上下文。
          </p>
        </div>
        <div className="head-actions">
          <button className="btn ghost" onClick={onReconcile}>
            <Icon name="sync" />
            对齐全部链接
          </button>
          <button className="btn primary" onClick={onAdd}>
            <Icon name="plus" />
            添加项目
          </button>
        </div>
      </div>
      <div className="statsline">
        <span>
          <i className="dot blue" />
          <b>{data.projects.length}</b> 个项目
        </span>
        <span>
          <i className="dot blue" />
          <b>{projectSkills.length}</b> 个项目级技能
        </span>
        <span>
          <i className="dot blue" />
          <b>{readyPairs}</b> 项项目技能已生效
        </span>
        {pendingPairs + conflictPairs > 0 && (
          <span>
            <i className="dot orange" />
            <b>{pendingPairs + conflictPairs}</b> 项待处理
          </span>
        )}
      </div>
      {conflictPairs > 0 && (
        <div className="alert">
          <span className="alert-ic">
            <Icon name="warn" />
          </span>
          <div className="alert-copy">
            <b>有 {conflictPairs} 个技能在项目目录遇到同名冲突</b>
            <p>为避免覆盖，应用不会改动真实目录。进入项目详情查看具体位置后重新对齐。</p>
          </div>
        </div>
      )}
      <section className="group plain" style={{ marginTop: 2 }}>
        <div className="group-head">
          <b>已登记项目</b>
          <span>{data.projects.length} 个</span>
        </div>
        {data.projects.length > 0 ? (
          <div className="proj-cards">
            {data.projects.map((project) => {
              const agents = projectAgentsFor(data, project);
              const states = project.skills.map((name) => projectSkillState(project, name));
              const okCount = states.filter((state) => state.kind === "ok").length;
              const conflictCount = states.filter((state) => state.kind === "conflict").length;
              const pendingCount = states.filter(
                (state) => state.kind === "pending" || state.kind === "noagent",
              ).length;
              return (
                <div
                  className="card project-card"
                  key={project.id}
                  role="button"
                  tabIndex={0}
                  onClick={() => setSelectedId(project.id)}
                  onKeyDown={(event) => {
                    if (event.target !== event.currentTarget) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      setSelectedId(project.id);
                    }
                  }}
                >
                  <div className="card-head">
                    <span className={`proj-ic${project.exists ? "" : " missing"}`}>
                      <Icon name="folder" />
                    </span>
                    <span className="nm">
                      <b>{project.name}</b>
                      <em>{project.path}</em>
                    </span>
                    <span className="chev">
                      <Icon name="chev" />
                    </span>
                  </div>
                  <div className="proj-card-tags">
                    {project.tags.length === 0 ? (
                      <span className="tag-empty">未设置标签</span>
                    ) : (
                      project.tags.map((tag) => (
                        <span className="tag-pill" key={tag}>
                          {tag}
                        </span>
                      ))
                    )}
                  </div>
                  <div className="card-foot">
                    <span className="left">
                      {agents.length > 0 ? (
                        <span className="stack">
                          {agents.slice(0, 6).map((agent) => (
                            <AgentAvatar key={agent.id} agent={agent} className="stack-icon" />
                          ))}
                          {agents.length > 6 && (
                            <span className="stack-icon stack-more">+{agents.length - 6}</span>
                          )}
                        </span>
                      ) : (
                        <span className="none">无可用 Agent</span>
                      )}
                      <span className="proj-card-count">{project.skills.length} 个技能</span>
                    </span>
                    {!project.exists ? (
                      <span className="pill copy">
                        <Icon name="warn" />
                        目录不存在
                      </span>
                    ) : conflictCount > 0 ? (
                      <span className="pill copy">
                        <Icon name="warn" />
                        {conflictCount} 个冲突
                      </span>
                    ) : pendingCount > 0 ? (
                      <span className="pill copy">
                        <Icon name="warn" />
                        {pendingCount} 个待对齐
                      </span>
                    ) : project.skills.length === 0 ? (
                      <span className="none">暂无项目技能</span>
                    ) : (
                      <span className="proj-ok">
                        <Icon name="check" />
                        已生效 · {okCount} 个技能
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        ) : (
          <div className="empty">
            <Icon name="folder" />
            <b>还没有登记项目</b>
            <p>点右上角「添加项目」选择项目文件夹，再给项目打上类型标签。</p>
          </div>
        )}
      </section>
      <p className="sub" style={{ fontSize: 12, marginTop: 14 }}>
        项目链接通过目录链接（Windows 为 Junction，Linux 为符号链接）指向中央库，并写入项目本地的 .git/info/exclude，不会污染仓库。
      </p>
      <div style={{ height: 26 }} />
    </div>
  );
}

export function Archive({
  data,
  onRestore,
  onDelete,
}: {
  data: ScanResult;
  onRestore: (name: string) => void;
  onDelete: (name: string) => void;
}) {
  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>归档</h1>
          <p className="sub">
            归档的技能已移出中央库，指向它的链接也一并移除。恢复后可重新创建链接。
          </p>
        </div>
      </div>
      <section className="group" style={{ marginTop: 2 }}>
        <div className="group-head">
          <b>已归档技能</b>
          <span>{data.archived.length} 个</span>
        </div>
        {data.archived.map((skill, index) => (
          <div className="arow" key={skill.name}>
            <SkillIcon skill={skill} index={index} />
            <span className="a-t">
              <b>{skill.name}</b>
              <code>
                {skill.directoryLink ? "目录链接" : `${formatSize(skill.sizeBytes)} · ${skill.files.toLocaleString()} 个文件 · ${formatDate(skill.modified)}修改`}
                {skill.category && ` · ${skill.category}`}{skill.favorite && " · 已收藏"}
              </code>
            </span>
            <button className="btn ghost" onClick={() => onRestore(skill.name)}>
              恢复
            </button>
            <button className="btn ghost" onClick={() => onDelete(skill.name)}>
              删除
            </button>
          </div>
        ))}
        {data.archived.length === 0 && (
          <div className="empty">
            <Icon name="archive" />
            <b>归档是空的</b>
            <p>在技能详情页点「归档」，技能会移到这里。</p>
          </div>
        )}
      </section>
      <p className="sub" style={{ fontSize: 12, marginTop: 14 }}>
        归档位置：<code>{formatHome(data.archiveRoot, data.home)}</code>。删除会移到系统回收站。
      </p>
      <div style={{ height: 26 }} />
    </div>
  );
}

export function SyncView({
  data,
  sync,
  platform,
  autoSync,
  onConnect,
  onSync,
}: {
  data: ScanResult;
  sync: SyncStatus | null;
  platform: PlatformInfo | null;
  autoSync: AutoSyncSetting;
  onConnect: (remote: string, username: string, token: string) => Promise<boolean>;
  onSync: () => Promise<boolean>;
}) {
  const credentialStore = platform?.credentialStore ?? "系统凭据管理器";
  const [editing, setEditing] = useState(false);
  const [url, setUrl] = useState("");
  const [user, setUser] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);

  const remote = sync?.remote ?? null;
  const connected = remote !== null;
  const isHttps = remote?.startsWith("https://") ?? false;
  const showForm = !connected || editing;
  const largest = data.skills.reduce<SkillInfo | null>(
    (best, skill) => (!best || skill.sizeBytes > best.sizeBytes ? skill : best),
    null,
  );
  const commits = sync?.commits ?? [];

  const startEdit = () => {
    setUrl(remote ?? "");
    setUser(sync?.remoteUser ?? "");
    setToken("");
    setEditing(true);
  };

  const cancelEdit = () => {
    setEditing(false);
    setToken("");
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!url.trim() || busy) return;
    setBusy(true);
    const ok = await onConnect(url.trim(), user.trim(), token.trim());
    setBusy(false);
    if (ok) {
      setEditing(false);
      setToken("");
    }
  };

  const runNow = async () => {
    if (busy) return;
    setBusy(true);
    await onSync();
    setBusy(false);
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>同步</h1>
          <p className="sub">中央库与私有 Git 仓库双向同步，冲突时由你决定。</p>
        </div>
      </div>

      {showForm ? (
        <form className="sync-hero form" onSubmit={(event) => void submit(event)}>
          <span className="cloud">
            <Icon name="cloud" />
          </span>
          <div className="sync-form">
            <div className="h wide">
              <h2>{connected ? "更换远端仓库" : "连接远端仓库"}</h2>
              <p>
                中央库本身就是 Git 工作区。地址支持 HTTPS、SSH（git@host:path）和 file://。
                令牌只保存在{credentialStore}，不会写进仓库或配置。也可在「设置 › OAuth 登录」完成登录后，这里访问令牌留空直接连接。
              </p>
            </div>
            <label className="wide">
              仓库地址
              <input
                value={url}
                onChange={(event) => setUrl(event.currentTarget.value)}
                placeholder="https://github.com/you/skills.git"
                spellCheck={false}
                autoFocus
              />
            </label>
            <label>
              用户名
              <input
                value={user}
                onChange={(event) => setUser(event.currentTarget.value)}
                placeholder="Gitee 填用户名；GitHub 可留空"
                spellCheck={false}
              />
            </label>
            <label>
              访问令牌
              <input
                type="password"
                value={token}
                onChange={(event) => setToken(event.currentTarget.value)}
                placeholder={
                  connected && sync?.credential
                    ? "留空则沿用已保存的凭据"
                    : "PAT，仅保存在系统凭据管理器"
                }
                autoComplete="off"
              />
            </label>
            {sync && !sync.gitAvailable && (
              <p className="form-warn wide">
                未检测到 Git，请先安装 Git 并重启应用。
              </p>
            )}
            <div className="form-actions wide">
              <button
                className="btn primary"
                type="submit"
                disabled={busy || !url.trim() || sync?.gitAvailable === false}
              >
                {busy ? "连接中…" : connected ? "保存并拉取" : "连接并拉取"}
              </button>
              {editing && (
                <button className="btn secondary" type="button" onClick={cancelEdit}>
                  取消
                </button>
              )}
            </div>
          </div>
        </form>
      ) : (
        <div className="sync-hero">
          <span className="cloud">
            <Icon name="cloud" />
          </span>
          <div className="h">
            <h2>已连接远端仓库</h2>
            <p>
              <code>{remote}</code> · 分支 {sync?.branch}
            </p>
            <p className="credline">
              {isHttps
                ? sync?.credential
                  ? `凭据已保存到${credentialStore}`
                  : "未保存访问令牌，推送可能失败；点「更换仓库」重新填写"
                : "使用 SSH 密钥认证，由系统 ssh-agent 管理"}
            </p>
            <p className="credline">
              {autoSync.enabled
                ? `自动同步：每 ${autoSync.minutes} 分钟，隐藏到托盘后仍会运行`
                : "自动同步：未开启，可在「设置 › 同步」中打开"}
            </p>
          </div>
          <div className="hero-actions">
            <button className="btn primary" onClick={() => void runNow()} disabled={busy}>
              {busy ? "同步中…" : "立即同步"}
            </button>
            <button className="btn secondary" onClick={startEdit} disabled={busy}>
              更换仓库
            </button>
          </div>
        </div>
      )}

      <div className="grid2">
        <section className="group">
          <div className="group-head">
            <b>{connected ? "本地状态" : "首次同步"}</b>
            <span>{connected ? `分支 ${sync?.branch}` : "等待连接"}</span>
          </div>
          {connected ? (
            <>
              <div className="stats3">
                <div>
                  <b>{sync?.dirty ?? 0}</b>
                  <span>未提交改动</span>
                </div>
                <div>
                  <b>{sync?.ahead ?? 0}</b>
                  <span>待推送</span>
                </div>
                <div>
                  <b>{sync?.behind ?? 0}</b>
                  <span>待拉取</span>
                </div>
              </div>
              <p className="hint">
                同步顺序：提交本地改动 → 拉取远端 → 变基 → 推送。冲突时停止并保留远端提交，不会强推。
              </p>
            </>
          ) : (
            <>
              <div className="stats3">
                <div>
                  <b>{data.skills.length}</b>
                  <span>个技能</span>
                </div>
                <div>
                  <b>{totalFiles(data).toLocaleString()}</b>
                  <span>个文件</span>
                </div>
                <div>
                  <b>约 {formatSize(totalSize(data))}</b>
                  <span>总大小</span>
                </div>
              </div>
              <p className="hint">
                连接后首次推送会创建 1 个提交，信息为{" "}
                <code>sync: 首次推送 {data.skills.length} 个技能</code>。
                {largest ? ` ${largest.name} 占 ${formatSize(largest.sizeBytes)}。` : ""}
              </p>
            </>
          )}
        </section>
        <section className="group">
          <div className="group-head">
            <b>最近提交</b>
            <span>{commits.length} 条</span>
          </div>
          {commits.map((commit) => (
            <div className="sync-commit" key={commit.hash}>
              <code>{commit.hash}</code>
              <span>{commit.message}</span>
              <em>{formatDate(commit.time)}</em>
            </div>
          ))}
          {commits.length === 0 && (
            <div className="empty">
              <Icon name="clock" />
              <b>{connected ? "还没有提交" : "还没有同步记录"}</b>
              <p>
                {connected
                  ? "点「立即同步」创建第一个提交。"
                  : "连接仓库并完成首次推送后，这里会显示提交。"}
              </p>
            </div>
          )}
        </section>
      </div>
      <div style={{ height: 26 }} />
    </div>
  );
}

export function Settings({
  data,
  sync,
  platform,
  theme,
  autoSync,
  onChangeAutoSync,
  onChangeRoot,
  marketRepo,
  onChangeMarketRepo,
  onTheme,
  onToast,
  appVersion,
  appUpdate,
  onCheckAppUpdate,
  onInstallAppUpdate,
  onOpenReleases,
}: {
  data: ScanResult;
  sync: SyncStatus | null;
  platform: PlatformInfo | null;
  theme: Theme;
  autoSync: AutoSyncSetting;
  onChangeAutoSync: (next: AutoSyncSetting) => void;
  onChangeRoot: () => void;
  marketRepo: string;
  onChangeMarketRepo: () => void;
  onTheme: (theme: Theme) => void;
  onToast: (message: string) => void;
  appVersion: string | null;
  appUpdate: AppUpdateState;
  onCheckAppUpdate: () => void;
  onInstallAppUpdate: () => void;
  onOpenReleases: () => void;
}) {
  const credentialStore = platform?.credentialStore ?? "系统凭据管理器";
  const linkKind = platform?.linkKind ?? "自动";
  const trayAvailable = platform?.trayAvailable ?? true;
  const updaterSupported = platform?.updaterSupported ?? true;
  const remote = sync?.remote ?? null;
  const isHttps = remote?.startsWith("https://") ?? false;
  const [auto, setAuto] = useState<boolean | null>(null);
  const [oauth, setOauth] = useState<OAuthStatus | null>(null);
  const [oauthBusy, setOauthBusy] = useState<string | null>(null);
  const [oauthEdit, setOauthEdit] = useState<"github" | "gitee" | null>(null);
  const [oauthClientId, setOauthClientId] = useState("");
  const [oauthSecret, setOauthSecret] = useState("");
  const [oauthRedirect, setOauthRedirect] = useState("");
  const [device, setDevice] = useState<OAuthDeviceStart | null>(null);
  const [oauthLogoutConfirm, setOauthLogoutConfirm] = useState<"github" | "gitee" | null>(null);
  const githubCancelRef = useRef(false);
  const updateBusy =
    appUpdate.status === "checking" ||
    appUpdate.status === "downloading" ||
    appUpdate.status === "ready" ||
    appUpdate.status === "installing";
  const updateSummary =
    appUpdate.status === "checking"
      ? "正在检查更新…"
      : appUpdate.status === "latest"
        ? "已是最新版本。每 10 分钟自动检查一次。"
        : appUpdate.status === "available"
          ? "发现新版本，下载失败，可重新下载。"
          : appUpdate.status === "downloading"
            ? "正在后台下载更新包，完成后会提醒你重启安装。"
            : appUpdate.status === "ready"
              ? "新版本已下载完成，重启应用即可完成安装。"
              : appUpdate.status === "installing"
                ? "正在安装更新…"
                : appUpdate.status === "error"
                  ? `检查更新失败：${appUpdate.message}`
                  : "每 10 分钟自动检查 GitHub Releases 中的新版本，发现更新后后台下载并提醒重启。";
  const releaseTimestamp =
    (appUpdate.status === "available" || appUpdate.status === "ready") && appUpdate.date
      ? Date.parse(appUpdate.date)
      : NaN;
  const releaseDate = Number.isNaN(releaseTimestamp)
    ? ""
    : formatDate(Math.floor(releaseTimestamp / 1000));
  const progress =
    appUpdate.status === "downloading" && appUpdate.total && appUpdate.total > 0
      ? Math.min(100, Math.round((appUpdate.downloaded / appUpdate.total) * 100))
      : null;

  useEffect(() => {
    autostartEnabled()
      .then(setAuto)
      .catch(() => setAuto(false));
  }, []);

  useEffect(() => {
    oauthStatus()
      .then(setOauth)
      .catch(() => {});
  }, []);

  const openOauthConfig = (provider: "github" | "gitee") => {
    const current = oauth?.[provider];
    setOauthClientId(current?.clientId ?? "");
    setOauthSecret("");
    setOauthRedirect(
      provider === "gitee"
        ? current?.redirectUri || "http://127.0.0.1:17890/oauth/callback"
        : "",
    );
    setOauthEdit(provider);
  };

  const saveOauthConfig = async () => {
    if (!oauthEdit || oauthBusy) return;
    setOauthBusy("save");
    try {
      const next = await setOAuthApp(
        oauthEdit,
        oauthClientId.trim(),
        oauthSecret.trim(),
        oauthRedirect.trim(),
      );
      setOauth(next);
      setOauthEdit(null);
      setOauthSecret("");
      onToast("OAuth 应用配置已保存");
    } catch (error) {
      onToast(String(error));
    } finally {
      setOauthBusy((current) => (current === "save" ? null : current));
    }
  };

  const loginGithub = async () => {
    if (oauthBusy) return;
    if (!oauth?.github.configured) {
      onToast("请先配置 GitHub OAuth App 的 client_id");
      return;
    }
    setOauthBusy("github");
    githubCancelRef.current = false;
    try {
      const start = await oauthGithubStart();
      setDevice(start);
      let wait = start.interval;
      const deadline = Date.now() + start.expiresIn * 1000;
      let done: OAuthStatus | null = null;
      while (!githubCancelRef.current) {
        if (Date.now() >= deadline) {
          throw new Error("GitHub 设备授权已过期，请重新登录");
        }
        await new Promise((resolve) => window.setTimeout(resolve, wait * 1000));
        if (githubCancelRef.current) break;
        const poll = await oauthGithubPoll(start.deviceCode, wait);
        if (poll.status === "done") {
          done = poll.oauth;
          break;
        }
        if (poll.interval) wait = poll.interval;
      }
      if (done && !githubCancelRef.current) {
        setOauth(done);
        onToast(`已登录 GitHub：${done.github.login ?? ""}`);
      }
    } catch (error) {
      if (!githubCancelRef.current) onToast(String(error));
    } finally {
      setDevice(null);
      setOauthBusy((current) => (current === "github" ? null : current));
    }
  };

  const cancelGithubLogin = () => {
    githubCancelRef.current = true;
    setDevice(null);
    setOauthBusy((current) => (current === "github" ? null : current));
  };

  const loginGitee = async () => {
    if (oauthBusy) return;
    if (!oauth?.gitee.configured) {
      onToast("请先配置 Gitee OAuth 应用的 client_id 和 client_secret");
      return;
    }
    setOauthBusy("gitee");
    try {
      const next = await oauthGiteeLogin();
      setOauth(next);
      onToast(`已登录 Gitee：${next.gitee.login ?? ""}`);
    } catch (error) {
      onToast(String(error));
    } finally {
      setOauthBusy((current) => (current === "gitee" ? null : current));
    }
  };

  const refreshGitee = async () => {
    if (oauthBusy) return;
    setOauthBusy("refresh");
    try {
      const next = await oauthGiteeRefresh();
      setOauth(next);
      onToast("Gitee 令牌已刷新");
    } catch (error) {
      onToast(String(error));
    } finally {
      setOauthBusy((current) => (current === "refresh" ? null : current));
    }
  };

  const confirmOauthLogout = async () => {
    if (!oauthLogoutConfirm || oauthBusy) return;
    const provider = oauthLogoutConfirm;
    setOauthBusy("logout");
    try {
      const next = await oauthLogout(provider);
      setOauth(next);
      setOauthLogoutConfirm(null);
      onToast(`已退出 ${provider === "github" ? "GitHub" : "Gitee"}`);
    } catch (error) {
      onToast(String(error));
    } finally {
      setOauthBusy((current) => (current === "logout" ? null : current));
    }
  };

  const toggleAuto = async () => {
    const next = !auto;
    setAuto(next);
    try {
      await setAutostart(next);
    } catch (error) {
      setAuto(!next);
      onToast(String(error));
    }
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>设置</h1>
          <p className="sub">外观、启动、中央库、同步与凭据。</p>
        </div>
      </div>
      <div style={{ display: "grid", gap: 18 }}>
        <section className="group">
          <div className="group-head">
            <b>通用</b>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>主题</b>
              <p>跟随系统，或固定使用浅色、深色。</p>
            </div>
            <div className="seg" role="group" aria-label="主题">
              {THEMES.map((item) => (
                <button
                  key={item.value}
                  className={theme === item.value ? "on" : undefined}
                  aria-pressed={theme === item.value}
                  onClick={() => onTheme(item.value)}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>开机自启</b>
              <p>登录系统后在后台启动，从托盘打开主窗口。</p>
            </div>
            <button
              className={auto ? "switch on" : "switch"}
              role="switch"
              aria-checked={auto === true}
              aria-label="开机自启"
              disabled={auto === null}
              onClick={() => void toggleAuto()}
            >
              <i />
            </button>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>关闭窗口</b>
              <p>
                {trayAvailable
                  ? "关闭时隐藏到系统托盘；退出请使用托盘菜单。"
                  : "当前桌面环境未启用系统托盘，关闭窗口将直接退出应用。"}
              </p>
            </div>
            <span className="val">{trayAvailable ? "隐藏到托盘" : "退出应用"}</span>
          </div>
        </section>
        <section className="group">
          <div className="group-head">
            <b>中央库</b>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>位置</b>
              <p>所有技能的唯一真实副本，也是 Git 工作区。</p>
            </div>
            <span className="val">
              <code>{formatHome(data.centralRoot, data.home)}</code>
            </span>
            <button className="btn secondary" onClick={onChangeRoot}>
              更改
            </button>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>链接方式</b>
              <p>Windows 上优先使用 Junction，Linux 等系统使用符号链接。</p>
            </div>
            <span className="val">自动（{linkKind}）</span>
          </div>
        </section>
        <section className="group">
          <div className="group-head">
            <b>技能市场</b>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>市场仓库</b>
              <p>GitHub / Gitee 仓库，main（Gitee 兼容 master）分支的 index.json 为市场索引；发布到 GitHub 时有推送权限会直接提交到默认分支，否则创建 PR；发布到 Gitee 时直接提交默认分支并自动更新 index.json。</p>
            </div>
            <span className="val">
              <code>{marketRepo ? marketRepo.replace(/^https:\/\//, "") : "—"}</code>
            </span>
            <button className="btn secondary" onClick={onChangeMarketRepo}>
              更改
            </button>
          </div>
        </section>
        <section className="group">
          <div className="group-head">
            <b>同步</b>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>状态</b>
              <p>
                {sync && !sync.gitAvailable
                  ? "未检测到 Git。"
                  : remote
                    ? "已连接远端仓库。"
                    : "未连接远端仓库。"}
              </p>
            </div>
            <span className="val">
              {remote ? <code>{remote}</code> : sync && !sync.gitAvailable ? "缺少 Git" : "未连接"}
            </span>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>自动同步</b>
              <p>按间隔在后台自动同步；未连接远端时不运行，冲突时停止并提醒。</p>
            </div>
            <button
              className={autoSync.enabled ? "switch on" : "switch"}
              role="switch"
              aria-checked={autoSync.enabled}
              aria-label="自动同步"
              onClick={() => onChangeAutoSync({ ...autoSync, enabled: !autoSync.enabled })}
            >
              <i />
            </button>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>同步间隔</b>
              <p>窗口隐藏到托盘后仍按时同步。</p>
            </div>
            <div className="seg" role="group" aria-label="同步间隔">
              {AUTO_SYNC_INTERVALS.map((minutes) => (
                <button
                  key={minutes}
                  className={autoSync.minutes === minutes ? "on" : undefined}
                  aria-pressed={autoSync.minutes === minutes}
                  onClick={() => onChangeAutoSync({ ...autoSync, minutes })}
                >
                  {minutes} 分钟
                </button>
              ))}
            </div>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>提交信息</b>
              <p>每次同步使用同一种格式。</p>
            </div>
            <span className="val">
              <code>sync: &lt;描述&gt;</code>
            </span>
          </div>
        </section>
        <section className="group">
          <div className="group-head">
            <b>凭据</b>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>存储位置</b>
              <p>访问令牌只保存在{credentialStore}，不落盘、不进日志。</p>
            </div>
            <span className="val">
              {remote && isHttps
                ? sync?.credential
                  ? `已保存（${credentialStore}）`
                  : "未保存"
                : remote
                  ? "SSH Key（由 Git 管理）"
                  : "尚未配置"}
            </span>
          </div>
        </section>
        <section className="group">
          <div className="group-head">
            <b>OAuth 登录</b>
            <span>同步与市场共用令牌</span>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>GitHub</b>
              <p>
                {oauth
                  ? oauth.github.configured
                    ? `已配置 OAuth App（${oauth.github.clientId}），登录时使用 Device Flow。`
                    : "未配置 OAuth App；点击「配置」填写 client_id，并在 GitHub 应用设置中开启 Device Flow。"
                  : "正在读取 OAuth 状态…"}
              </p>
            </div>
            <span className="val">
              {oauth?.github.loggedIn
                ? `已登录：${oauth.github.login ?? "未知"}`
                : "未登录"}
            </span>
            <div className="hero-actions">
              <button
                className="btn secondary"
                onClick={() => openOauthConfig("github")}
                disabled={oauthBusy !== null}
              >
                配置
              </button>
              {oauth?.github.loggedIn ? (
                <button
                  className="btn ghost"
                  onClick={() => setOauthLogoutConfirm("github")}
                  disabled={oauthBusy !== null}
                >
                  退出登录
                </button>
              ) : (
                <button
                  className="btn secondary"
                  onClick={() =>
                    oauth?.github.configured ? void loginGithub() : openOauthConfig("github")
                  }
                  disabled={oauthBusy !== null}
                >
                  {oauthBusy === "github" ? "登录中…" : "登录"}
                </button>
              )}
            </div>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>Gitee</b>
              <p>
                {oauth
                  ? oauth.gitee.configured
                    ? `回调地址：${oauth.gitee.redirectUri}。请确保 OAuth 应用登记的回调地址一致；访问令牌过期前会自动刷新。`
                    : "未配置 OAuth 应用；点击「配置」填写 client_id、client_secret 和本机回调地址。"
                  : "正在读取 OAuth 状态…"}
              </p>
            </div>
            <span className="val">
              {oauth?.gitee.loggedIn
                ? `已登录：${oauth.gitee.login ?? "未知"}${
                    oauth.gitee.expired
                      ? "（令牌已过期）"
                      : oauth.gitee.expiresAt
                        ? `（${formatDate(oauth.gitee.expiresAt)} 到期）`
                        : ""
                  }`
                : "未登录"}
            </span>
            <div className="hero-actions">
              <button
                className="btn secondary"
                onClick={() => openOauthConfig("gitee")}
                disabled={oauthBusy !== null}
              >
                配置
              </button>
              {oauth?.gitee.loggedIn && (
                <button
                  className="btn ghost"
                  onClick={() => void refreshGitee()}
                  disabled={oauthBusy !== null}
                >
                  {oauthBusy === "refresh" ? "刷新中…" : "刷新令牌"}
                </button>
              )}
              {oauth?.gitee.loggedIn ? (
                <button
                  className="btn ghost"
                  onClick={() => setOauthLogoutConfirm("gitee")}
                  disabled={oauthBusy !== null}
                >
                  退出登录
                </button>
              ) : (
                <button
                  className="btn secondary"
                  onClick={() =>
                    oauth?.gitee.configured ? void loginGitee() : openOauthConfig("gitee")
                  }
                  disabled={oauthBusy !== null}
                >
                  {oauthBusy === "gitee" ? "登录中…" : "登录"}
                </button>
              )}
            </div>
          </div>
        </section>
        <section className="group">
          <div className="group-head">
            <b>软件更新</b>
          </div>
          <div className="setrow">
            <div className="s-t">
              <b>当前版本</b>
              <p>
                {updaterSupported
                  ? updateSummary
                  : "当前安装方式（如 .deb）不支持应用内自动更新；请前往 GitHub Releases 下载新版，或改用 AppImage 以启用在线升级。"}
              </p>
            </div>
            <span className="val">
              <code>{appVersion ? `v${appVersion}` : "—"}</code>
            </span>
            {updaterSupported ? (
              <button
                className="btn secondary"
                disabled={updateBusy}
                onClick={onCheckAppUpdate}
              >
                <Icon name="sync" className={appUpdate.status === "checking" ? "spin" : undefined} />
                {appUpdate.status === "checking" ? "检查中…" : "检查更新"}
              </button>
            ) : (
              <button className="btn secondary" onClick={onOpenReleases}>
                前往 Releases
              </button>
            )}
          </div>
          {appUpdate.status === "available" && (
            <div className="setrow update-row">
              <div className="s-t">
                <b>发现新版本 v{appUpdate.version}</b>
                <p>
                  {releaseDate ? `发布于 ${releaseDate}。` : ""}
                  更新下载失败，点击重新下载，完成后会提醒你重启安装。
                </p>
                {appUpdate.body && <UpdateNotes body={appUpdate.body} />}
              </div>
              <button className="btn primary" onClick={onInstallAppUpdate}>
                <Icon name="download" />
                重新下载
              </button>
            </div>
          )}
          {appUpdate.status === "downloading" && (
            <div className="setrow update-row">
              <div className="s-t">
                <b>正在后台下载 v{appUpdate.version}</b>
                <p>
                  {formatSize(appUpdate.downloaded)}
                  {appUpdate.total ? ` / ${formatSize(appUpdate.total)}` : ""}
                  {progress === null ? "" : ` · ${progress}%`}
                  ，完成后会提醒你重启安装。
                </p>
                <div
                  className={`update-progress${progress === null ? " indeterminate" : ""}`}
                  role="progressbar"
                  aria-label="下载进度"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={progress ?? undefined}
                >
                  <i style={progress === null ? undefined : { width: `${progress}%` }} />
                </div>
              </div>
              <span className="val">{progress === null ? "下载中" : `${progress}%`}</span>
            </div>
          )}
          {appUpdate.status === "ready" && (
            <div className="setrow update-row">
              <div className="s-t">
                <b>新版本 v{appUpdate.version} 已下载完成</b>
                <p>
                  {releaseDate ? `发布于 ${releaseDate}。` : ""}
                  重启应用即可完成安装。
                </p>
                {appUpdate.body && <UpdateNotes body={appUpdate.body} />}
              </div>
              <button className="btn primary" onClick={onInstallAppUpdate}>
                <Icon name="sync" />
                重启并安装
              </button>
            </div>
          )}
          {appUpdate.status === "installing" && (
            <div className="setrow update-row">
              <div className="s-t">
                <b>正在安装 v{appUpdate.version}</b>
                <p>安装程序会关闭应用并自动重启，请稍候。</p>
              </div>
              <span className="val">安装中…</span>
            </div>
          )}
        </section>
      </div>
      <p className="sub" style={{ fontSize: 12, marginTop: 16 }}>
        同步不会强推；拉取与推送冲突时会停止，交给你在 Git 中解决。
      </p>
      <div style={{ height: 26 }} />
      {oauthEdit && (
        <div
          className="overlay show"
          onMouseDown={(event) => {
            if (event.target === event.currentTarget && oauthBusy !== "save") setOauthEdit(null);
          }}
        >
          <div
            className="sheet"
            role="dialog"
            aria-modal="true"
            aria-label={oauthEdit === "github" ? "配置 GitHub OAuth App" : "配置 Gitee OAuth 应用"}
          >
            <h2>{oauthEdit === "github" ? "配置 GitHub OAuth App" : "配置 Gitee OAuth 应用"}</h2>
            <p className="sd">
              {oauthEdit === "github"
                ? "在 GitHub Settings › Developer settings › OAuth Apps 创建应用，并勾选 Enable Device Flow。只需填写 Client ID，令牌保存在系统凭据管理器。"
                : "在 Gitee 设置 › 第三方应用 创建 OAuth 应用，并登记与下方一致的回调地址。Client Secret 与令牌保存在系统凭据管理器。"}
            </p>
            <div className="sync-form" style={{ marginTop: 14, gridTemplateColumns: "1fr" }}>
              <label>
                Client ID
                <input
                  value={oauthClientId}
                  onChange={(event) => setOauthClientId(event.currentTarget.value)}
                  placeholder="OAuth 应用的 Client ID"
                  spellCheck={false}
                  autoFocus
                />
              </label>
              {oauthEdit === "gitee" && (
                <>
                  <label>
                    Client Secret
                    <input
                      type="password"
                      value={oauthSecret}
                      onChange={(event) => setOauthSecret(event.currentTarget.value)}
                      placeholder={
                        oauth?.gitee.hasSecret ? "留空则沿用已保存的密钥" : "OAuth 应用的 Client Secret"
                      }
                      autoComplete="off"
                    />
                  </label>
                  <label>
                    回调地址
                    <input
                      value={oauthRedirect}
                      onChange={(event) => setOauthRedirect(event.currentTarget.value)}
                      placeholder="http://127.0.0.1:17890/oauth/callback"
                      spellCheck={false}
                    />
                  </label>
                </>
              )}
            </div>
            <div className="actions">
              <button
                className="btn secondary"
                onClick={() => setOauthEdit(null)}
                disabled={oauthBusy === "save"}
              >
                取消
              </button>
              <button
                className="btn primary"
                onClick={() => void saveOauthConfig()}
                disabled={oauthBusy === "save"}
              >
                {oauthBusy === "save" ? "保存中…" : "保存"}
              </button>
            </div>
          </div>
        </div>
      )}
      {device && (
        <div className="overlay show">
          <div className="sheet" role="dialog" aria-modal="true" aria-label="GitHub 设备登录">
            <h2>GitHub 设备登录</h2>
            <p className="sd">
              浏览器已打开 GitHub 授权页面。请在页面中输入下面的设备码并完成授权，完成后此窗口会自动关闭。
            </p>
            <div className="oauth-code">{device.userCode}</div>
            <p className="sd" style={{ marginTop: 10 }}>
              如果浏览器没有自动打开，请访问 <code>{device.verificationUri}</code>。
            </p>
            <div className="actions">
              <button className="btn secondary" onClick={cancelGithubLogin}>
                取消
              </button>
            </div>
          </div>
        </div>
      )}
      {oauthBusy === "gitee" && (
        <div className="overlay show">
          <div className="sheet" role="dialog" aria-modal="true" aria-label="等待 Gitee 授权">
            <h2>等待 Gitee 授权</h2>
            <p className="sd">
              浏览器已打开 Gitee 授权页面，请使用要连接的账号点击「同意授权」。完成后窗口会自动关闭，超时时间 3 分钟。
            </p>
          </div>
        </div>
      )}
      {oauthLogoutConfirm && (
        <div
          className="overlay show"
          onMouseDown={(event) => {
            if (event.target === event.currentTarget && oauthBusy !== "logout") {
              setOauthLogoutConfirm(null);
            }
          }}
        >
          <div className="sheet" role="dialog" aria-modal="true" aria-label="退出 OAuth 登录">
            <h2>退出 {oauthLogoutConfirm === "github" ? "GitHub" : "Gitee"} OAuth 登录？</h2>
            <p className="sd">
              会从系统凭据管理器移除 OAuth 令牌并清除 Git 凭据；如果同步远端依赖该账号，需要重新登录或填写访问令牌。
            </p>
            <div className="actions">
              <button
                className="btn secondary"
                onClick={() => setOauthLogoutConfirm(null)}
                disabled={oauthBusy === "logout"}
              >
                取消
              </button>
              <button
                className="btn primary"
                onClick={() => void confirmOauthLogout()}
                disabled={oauthBusy === "logout"}
              >
                {oauthBusy === "logout" ? "退出中…" : "退出登录"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

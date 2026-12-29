import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { relaunch } from "@tauri-apps/plugin-process";
import { check as checkUpdater } from "@tauri-apps/plugin-updater";

export type Status = "link" | "copy" | "source" | "none";

export interface AgentInfo {
  id: string;
  name: string;
  abbr: string;
  dir: string;
  projectBase: string;
  projectLevel: boolean;
}

export interface SkillSource {
  repo: string;
  subdir: string;
  commit: string;
}

export type SkillScope =
  | { mode: "global" }
  | { mode: "tags"; tags: string[] }
  | { mode: "projects"; projects: string[] };

export interface SkillOrganization {
  category: string;
  favorite: boolean;
  scope: SkillScope;
}

export interface ProjectLink {
  skill: string;
  agent: string;
  status: "link" | "missing" | "conflict";
}

export interface ProjectView {
  id: string;
  name: string;
  path: string;
  tags: string[];
  agents: string[];
  exists: boolean;
  skills: string[];
  links: ProjectLink[];
}

export interface ScopeResult {
  scan: ScanResult;
  created: number;
  removed: number;
  conflicts: string[];
  warnings: string[];
}

export interface SkillInfo extends SkillOrganization {
  name: string;
  description: string;
  sizeBytes: number;
  files: number;
  modified: number;
  agents: Record<string, Status>;
  source: SkillSource | null;
  directoryLink: boolean;
}

export interface SkillEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  modified: number;
}

export interface SkillDirListing {
  entries: SkillEntry[];
  truncated: boolean;
}

export interface SkillFileContent {
  path: string;
  size: number;
  content: string;
  truncated: boolean;
}

export interface SkillUpdate {
  name: string;
  repo: string;
  installed: string;
  latest: string;
  localChanges: string[];
  localChangesKnown: boolean;
}

export interface UpdateReport {
  updates: SkillUpdate[];
  errors: string[];
}

export interface OrphanLink {
  agent: string;
  name: string;
  target: string;
}

export interface StraySkill {
  agent: string;
  name: string;
  path: string;
}

export interface ScanResult {
  home: string;
  centralRoot: string;
  archiveRoot: string;
  agents: AgentInfo[];
  skills: SkillInfo[];
  archived: SkillInfo[];
  orphans: OrphanLink[];
  strays: StraySkill[];
  projects: ProjectView[];
}

export interface MarketSkill {
  name: string;
  description: string;
  category: string;
  author: string;
  skillMd: string;
  files: string[];
}

export interface MarketCatalog {
  repo: string;
  skills: MarketSkill[];
}

export interface MarketPublishResult {
  url: string;
  direct: boolean;
}

export interface OAuthProviderStatus {
  configured: boolean;
  clientId: string;
  hasSecret: boolean;
  redirectUri: string;
  loggedIn: boolean;
  login: string | null;
  name: string | null;
  expiresAt: number | null;
  expired: boolean;
}

export interface OAuthStatus {
  github: OAuthProviderStatus;
  gitee: OAuthProviderStatus;
}

export interface OAuthDeviceStart {
  deviceCode: string;
  userCode: string;
  verificationUri: string;
  expiresIn: number;
  interval: number;
}

export interface OAuthGithubPoll {
  status: "pending" | "done";
  interval: number | null;
  oauth: OAuthStatus | null;
}

export interface SyncCommit {
  hash: string;
  message: string;
  time: number;
}

export interface SyncStatus {
  gitAvailable: boolean;
  repo: boolean;
  remote: string | null;
  branch: string;
  dirty: number;
  ahead: number;
  behind: number;
  credential: boolean;
  remoteUser: string | null;
  commits: SyncCommit[];
}

export interface PlatformInfo {
  os: string;
  linkKind: string;
  credentialStore: string;
  updaterSupported: boolean;
  trayAvailable: boolean;
}

export const getPlatformInfo = () => invoke<PlatformInfo>("platform_info");
export const openReleasesPage = () => invoke<void>("open_releases_page");
export const scanLibrary = () => invoke<ScanResult>("scan_library");
export const addProject = (
  path: string,
  name: string,
  tags: string[],
  agents: string[],
) => invoke<ScopeResult>("add_project", { path, name, tags, agents });
export const updateProject = (
  id: string,
  name: string,
  tags: string[],
  agents: string[],
) => invoke<ScopeResult>("update_project", { id, name, tags, agents });
export const removeProject = (id: string) => invoke<ScopeResult>("remove_project", { id });
export const setSkillScope = (skills: string[], scope: SkillScope) =>
  invoke<ScopeResult>("set_skill_scope", { skills, scope });
export const reconcileLinks = () => invoke<ScopeResult>("reconcile_links");
export const revealProject = (path: string) => invoke<void>("reveal_project", { path });
export const organizeSkill = (library: string, skill: string, change: Partial<SkillOrganization>) =>
  invoke<SkillOrganization>("organize_skill", { library, skill, ...change });
export const setCentralRoot = (path: string) =>
  invoke<ScanResult>("set_central_root", { path });
export const createLink = (skill: string, agent: string) =>
  invoke<ScanResult>("create_link", { skill, agent });
export const removeLink = (skill: string, agent: string) =>
  invoke<ScanResult>("remove_link", { skill, agent });
export const replaceWithLink = (skill: string, agent: string) =>
  invoke<ScanResult>("replace_with_link", { skill, agent });
export const mergeCopies = (skill: string) =>
  invoke<ScanResult>("merge_copies", { skill });
export const removeOrphans = (agent: string) =>
  invoke<ScanResult>("remove_orphans", { agent });
export const addSkill = (source: string) =>
  invoke<ScanResult>("add_skill", { source });
export const addSkillRepo = (source: string) =>
  invoke<ScanResult>("add_skill_repo", { source });
export const archiveSkill = (skill: string, copyAgents: string[]) =>
  invoke<ScanResult>("archive_skill", { skill, copyAgents });
export const restoreSkill = (skill: string) =>
  invoke<ScanResult>("restore_skill", { skill });
export const deleteArchived = (skill: string) =>
  invoke<ScanResult>("delete_archived", { skill });
export const checkUpdates = () => invoke<UpdateReport>("check_updates");
export const updateSkill = (skill: string) =>
  invoke<ScanResult>("update_skill", { skill });
export const attachSource = (skill: string, source: string) =>
  invoke<ScanResult>("attach_source", { skill, source });
export const listSkillDir = (skill: string, dir?: string) =>
  invoke<SkillDirListing>("list_skill_dir", { skill, dir: dir ?? null });
export const readSkillFile = (skill: string, path: string) =>
  invoke<SkillFileContent>("read_skill_file", { skill, path });
export const revealSkill = (skill: string) =>
  invoke<void>("reveal_skill", { skill });
export const revealAgent = (agent: string) =>
  invoke<void>("reveal_agent", { agent });
export const syncStatus = () => invoke<SyncStatus>("sync_status");
export const connectRemote = (remote: string, username: string, token: string) =>
  invoke<SyncStatus>("connect_remote", { remote, username, token });
export const syncNow = () => invoke<SyncStatus>("sync_now");
export const marketCatalog = () => invoke<MarketCatalog>("market_catalog");
export const getMarketRepo = () => invoke<string>("get_market_repo");
export const setMarketRepo = (repo: string) => invoke<string>("set_market_repo", { repo });
export const marketInstall = (skill: string) => invoke<ScanResult>("market_install", { skill });
export const marketPublish = (skill: string) =>
  invoke<MarketPublishResult>("market_publish", { skill });
export const oauthStatus = () => invoke<OAuthStatus>("oauth_status");
export const setOAuthApp = (
  provider: "github" | "gitee",
  clientId: string,
  clientSecret: string,
  redirectUri: string,
) =>
  invoke<OAuthStatus>("set_oauth_app", {
    provider,
    clientId,
    clientSecret,
    redirectUri,
  });
export const oauthGithubStart = () => invoke<OAuthDeviceStart>("oauth_github_start");
export const oauthGithubPoll = (deviceCode: string, interval: number) =>
  invoke<OAuthGithubPoll>("oauth_github_poll", { deviceCode, interval });
export const oauthGiteeLogin = () => invoke<OAuthStatus>("oauth_gitee_login");
export const oauthGiteeRefresh = () => invoke<OAuthStatus>("oauth_gitee_refresh");
export const oauthLogout = (provider: "github" | "gitee") =>
  invoke<OAuthStatus>("oauth_logout", { provider });
export const autostartEnabled = () => isEnabled();
export const setAutostart = (on: boolean) => (on ? enable() : disable());
export const currentAppVersion = () => getVersion();
export const checkAppUpdate = () => checkUpdater({ timeout: 15000 });
export const relaunchApp = () => relaunch();
export type { Update as AppUpdateHandle } from "@tauri-apps/plugin-updater";

export function formatSize(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

export function formatDate(unix: number): string {
  if (!unix) return "—";
  const date = new Date(unix * 1000);
  return `${date.getMonth() + 1} 月 ${date.getDate()} 日`;
}

export function formatHome(path: string, home: string): string {
  const relative = path.startsWith(home) ? `~${path.slice(home.length)}` : path;
  return relative.replace(/\\/g, "/");
}

const PALETTE = [
  "#FF9500",
  "#007AFF",
  "#AF52DE",
  "#34C759",
  "#FF3B30",
  "#30B0C7",
  "#5856D6",
];

export const skillColor = (index: number) => PALETTE[index % PALETTE.length];
export const skillGlyph = (name: string) => name.slice(0, 1).toUpperCase();

import { useCallback, useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  addProject,
  addSkill,
  addSkillRepo,
  archiveSkill,
  attachSource,
  checkAppUpdate,
  checkUpdates,
  connectRemote,
  currentAppVersion,
  createLink,
  deleteArchived,
  formatDate,
  formatHome,
  formatSize,
  getMarketRepo,
  getPlatformInfo,
  marketInstall,
  marketPublish,
  mergeCopies,
  openReleasesPage,
  organizeSkill,
  type PlatformInfo,
  reconcileLinks,
  removeProject,
  setSkillScope,
  removeLink,
  removeOrphans,
  replaceWithLink,
  relaunchApp,
  restoreSkill,
  revealAgent,
  revealSkill,
  scanLibrary,
  setCentralRoot,
  setMarketRepo as saveMarketRepo,
  syncNow,
  syncStatus,
  updateSkill,
  type AppUpdateHandle,
  revealProject,
  updateProject,
  type ProjectView,
  type ScanResult,
  type ScopeResult,
  type SkillInfo,
  type SkillOrganization,
  type SkillScope,
  type SkillUpdate,
  type SyncStatus,
} from "./api";
import { Icon, type IconName } from "./icons";
import { applyTheme, getTheme, type Theme } from "./theme";
import { getAutoSync, setAutoSync as saveAutoSync, type AutoSyncSetting } from "./autoSync";
import logo from "./assets/logo.png";
import {
  Archive,
  Detail,
  Library,
  MarketView,
  Projects,
  clearMarketCache,
  Settings,
  SyncView,
  Targets,
  UpdateNotes,
  type AppUpdateState,
} from "./views";
import { ProjectDialog, ScopeDialog } from "./project-ui";
import "./styles.css";

type View = "library" | "projects" | "market" | "targets" | "archive" | "sync" | "settings";

interface SheetState {
  title: string;
  desc: string;
  warn?: string;
  confirmLabel: string;
  inputPlaceholder?: string;
  suggestions?: string[];
  copyOptions?: { id: string; name: string }[];
  altLabel?: string;
  onAlt?: () => void;
  onConfirm: (input: string, copyAgents: string[]) => void | Promise<unknown>;
}

const NAV: { id: View; label: string; icon: IconName; tint: string }[] = [
  { id: "library", label: "技能库", icon: "stack", tint: "blue" },
  { id: "projects", label: "项目", icon: "folder", tint: "blue" },
  { id: "market", label: "技能市场", icon: "store", tint: "orange" },
  { id: "targets", label: "目标 Agent", icon: "branch", tint: "purple" },
  { id: "archive", label: "归档", icon: "archive", tint: "gray" },
  { id: "sync", label: "同步", icon: "sync", tint: "green" },
  { id: "settings", label: "设置", icon: "gear", tint: "gray" },
];

const DISMISSED_UPDATE_KEY = "dismissedUpdateVersion";
const UPDATE_CHECK_INTERVAL = 10 * 60 * 1000;

export default function App() {
  const [data, setData] = useState<ScanResult | null>(null);
  const [sync, setSync] = useState<SyncStatus | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [view, setView] = useState<View>("library");
  const [detail, setDetail] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [sheet, setSheet] = useState<SheetState | null>(null);
  const [sheetInput, setSheetInput] = useState("");
  const [copyAgents, setCopyAgents] = useState<string[]>([]);
  const [libraryFilters, setLibraryFilters] = useState<{
    query: string;
    category: string;
    favorites: boolean;
    scope: "all" | "global" | "project";
  }>({ query: "", category: "*", favorites: false, scope: "all" });
  const [scopeEditor, setScopeEditor] = useState<{
    skills: string[];
    initial: SkillScope;
  } | null>(null);
  const [projectEditor, setProjectEditor] = useState<{
    project?: ProjectView;
    path?: string;
  } | null>(null);
  const [theme, setTheme] = useState<Theme>(getTheme);
  const [autoSync, setAutoSyncState] = useState<AutoSyncSetting>(getAutoSync);
  const [tidying, setTidying] = useState(false);
  const [checking, setChecking] = useState(false);
  const [updates, setUpdates] = useState<Record<string, SkillUpdate>>({});
  const [marketRepo, setMarketRepo] = useState("");
  const [platform, setPlatform] = useState<PlatformInfo | null>(null);
  const [appVersion, setAppVersion] = useState<string | null>(null);
  const [appUpdate, setAppUpdate] = useState<AppUpdateState>({ status: "idle" });
  const [dismissedUpdate, setDismissedUpdate] = useState(() => {
    try {
      return window.localStorage.getItem(DISMISSED_UPDATE_KEY) ?? "";
    } catch {
      return "";
    }
  });
  const appUpdateRef = useRef<AppUpdateHandle | null>(null);
  const appUpdateDismissedRef = useRef(dismissedUpdate);
  const appCheckingRef = useRef(false);
  const appDownloadingRef = useRef(false);
  const appReadyRef = useRef(false);
  const appInstallingRef = useRef(false);
  const toastTimer = useRef<number | undefined>(undefined);
  const syncingRef = useRef(false);

  const showToast = useCallback((message: string) => {
    setToast(message);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 2600);
  }, []);

  useEffect(() => () => window.clearTimeout(toastTimer.current), []);

  const refresh = useCallback(async () => {
    try {
      const [next, nextSync] = await Promise.all([
        scanLibrary(),
        syncStatus().catch(() => null),
      ]);
      setData(next);
      if (nextSync) setSync(nextSync);
      setLoadError(null);
    } catch (error) {
      setLoadError(String(error));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    getMarketRepo()
      .then(setMarketRepo)
      .catch(() => {});
  }, []);

  useEffect(() => {
    currentAppVersion()
      .then(setAppVersion)
      .catch(() => {});
  }, []);

  useEffect(() => {
    getPlatformInfo()
      .then(setPlatform)
      .catch(() => {});
  }, []);

  useEffect(
    () => () => {
      void appUpdateRef.current?.close().catch(() => {});
    },
    [],
  );

  const downloadAppUpdate = useCallback(
    async (update: AppUpdateHandle, silent: boolean) => {
      if (appDownloadingRef.current || appReadyRef.current) return;
      appDownloadingRef.current = true;
      let downloaded = 0;
      let total: number | null = null;
      setAppUpdate({ status: "downloading", version: update.version, downloaded: 0, total: null });
      try {
        await update.download((event) => {
          if (appUpdateRef.current !== update) return;
          if (event.event === "Started") {
            total = event.data.contentLength ?? null;
            setAppUpdate({
              status: "downloading",
              version: update.version,
              downloaded: 0,
              total,
            });
          } else if (event.event === "Progress") {
            downloaded += event.data.chunkLength;
            setAppUpdate({
              status: "downloading",
              version: update.version,
              downloaded,
              total,
            });
          }
        });
        if (appUpdateRef.current !== update) return;
        appReadyRef.current = true;
        setAppUpdate({
          status: "ready",
          version: update.version,
          date: update.date,
          body: update.body,
        });
        if (appUpdateDismissedRef.current !== update.version) {
          showToast(`新版本 v${update.version} 已下载完成，重启即可安装`);
        }
      } catch (error) {
        if (appUpdateRef.current !== update) return;
        setAppUpdate({
          status: "available",
          version: update.version,
          date: update.date,
          body: update.body,
        });
        if (!silent) showToast(`下载更新失败：${String(error)}`);
      } finally {
        appDownloadingRef.current = false;
      }
    },
    [showToast],
  );

  const runAppUpdateCheck = useCallback(
    async (silent = false) => {
      if (platform && !platform.updaterSupported) return;
      if (appInstallingRef.current) return;
      if (appReadyRef.current) {
        if (!silent) showToast("新版本已下载完成，请重启安装");
        return;
      }
      if (appDownloadingRef.current) {
        if (!silent) showToast("正在下载更新…");
        return;
      }
      if (appCheckingRef.current) {
        if (!silent) showToast("正在检查更新…");
        return;
      }
      appCheckingRef.current = true;
      if (!silent) setAppUpdate({ status: "checking" });
      try {
        const update = await checkAppUpdate();
        const previous = appUpdateRef.current;
        appUpdateRef.current = update ?? null;
        if (previous && previous !== update) void previous.close().catch(() => {});
        if (!update) {
          appReadyRef.current = false;
          setAppUpdate({ status: "latest", checkedAt: Date.now() });
          if (!silent) showToast("当前已是最新版本");
          return;
        }
        appReadyRef.current = false;
        setAppUpdate({
          status: "available",
          version: update.version,
          date: update.date,
          body: update.body,
        });
        if (!silent) showToast(`发现新版本 v${update.version}，正在后台下载…`);
        void downloadAppUpdate(update, silent);
      } catch (error) {
        if (silent) {
          setAppUpdate((prev) =>
            prev.status === "available" ||
            prev.status === "downloading" ||
            prev.status === "ready"
              ? prev
              : { status: "idle" },
          );
        } else {
          const message = String(error);
          setAppUpdate({ status: "error", message });
          showToast(`检查更新失败：${message}`);
        }
      } finally {
        appCheckingRef.current = false;
      }
    },
    [downloadAppUpdate, platform, showToast],
  );

  const dismissAppUpdate = useCallback((version: string) => {
    appUpdateDismissedRef.current = version;
    setDismissedUpdate(version);
    try {
      window.localStorage.setItem(DISMISSED_UPDATE_KEY, version);
    } catch {
      // 无法持久化时只在本次会话隐藏
    }
  }, []);

  const installAppUpdate = useCallback(async () => {
    const update = appUpdateRef.current;
    if (!update || appInstallingRef.current) return;
    if (!appReadyRef.current) {
      if (appDownloadingRef.current) return;
      void downloadAppUpdate(update, false);
      return;
    }
    appInstallingRef.current = true;
    setAppUpdate({ status: "installing", version: update.version });
    try {
      await update.install({ restartAfterInstall: true });
      await relaunchApp();
    } catch (error) {
      const message = String(error);
      appReadyRef.current = false;
      appUpdateRef.current = null;
      void update.close().catch(() => {});
      setAppUpdate({ status: "error", message });
      showToast(`更新失败：${message}`);
    } finally {
      appInstallingRef.current = false;
    }
  }, [downloadAppUpdate, showToast]);

  useEffect(() => {
    if (!platform?.updaterSupported) return;
    const timer = window.setTimeout(() => void runAppUpdateCheck(true), 1500);
    const interval = window.setInterval(() => void runAppUpdateCheck(true), UPDATE_CHECK_INTERVAL);
    return () => {
      window.clearTimeout(timer);
      window.clearInterval(interval);
    };
  }, [platform?.updaterSupported, runAppUpdateCheck]);

  useEffect(() => {
    if (!sheet) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setSheet(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [sheet]);

  const apply = useCallback(
    async (action: () => Promise<ScanResult>, done: string) => {
      showToast("处理中…");
      try {
        setData(await action());
        setLoadError(null);
        showToast(done);
        return true;
      } catch (error) {
        showToast(String(error));
        return false;
      }
    },
    [showToast],
  );

  const applyScopeResult = useCallback(
    async (action: () => Promise<ScopeResult>, done: string) => {
      showToast("处理中…");
      try {
        const result = await action();
        setData(result.scan);
        setLoadError(null);
        const summary = [
          result.created > 0 ? `新建 ${result.created} 个链接` : "",
          result.removed > 0 ? `移除 ${result.removed} 个链接` : "",
        ]
          .filter(Boolean)
          .join("，");
        const notice =
          result.conflicts.length > 0
            ? `；${result.conflicts.length} 个同名冲突（${result.conflicts[0]}）`
            : result.warnings.length > 0
              ? `；${result.warnings[0]}`
              : "";
        showToast(`${done}${summary ? `：${summary}` : ""}${notice}`);
        return result;
      } catch (error) {
        showToast(String(error));
        return null;
      }
    },
    [showToast],
  );

  const editScope = useCallback((skills: string[], initial: SkillScope) => {
    setScopeEditor({ skills, initial });
  }, []);

  const addProjectFromFolder = async () => {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "选择项目文件夹",
    });
    if (typeof picked === "string") {
      setProjectEditor({ path: picked });
    }
  };

  const saveProject = async (value: { name: string; tags: string[]; agents: string[] }) => {
    const editor = projectEditor;
    setProjectEditor(null);
    if (!editor) return;
    if (editor.project) {
      await applyScopeResult(
        () => updateProject(editor.project!.id, value.name, value.tags, value.agents),
        "项目已更新",
      );
    } else {
      await applyScopeResult(
        () => addProject(editor.path ?? "", value.name, value.tags, value.agents),
        "项目已添加",
      );
    }
  };

  const openAgent = async (agent: string) => {
    try {
      await revealAgent(agent);
    } catch (error) {
      showToast(String(error));
    }
  };

  const connectSync = async (remote: string, username: string, token: string) => {
    if (syncingRef.current) {
      showToast("正在同步，请稍候再连接");
      return false;
    }
    syncingRef.current = true;
    showToast("正在连接…");
    try {
      setSync(await connectRemote(remote, username, token));
      showToast("已连接远端仓库");
      return true;
    } catch (error) {
      showToast(String(error));
      return false;
    } finally {
      syncingRef.current = false;
    }
  };

  const runSync = useCallback(
    async (silent = false) => {
      if (syncingRef.current) return false;
      syncingRef.current = true;
      if (!silent) showToast("正在同步…");
      try {
        setSync(await syncNow());
        setData(await scanLibrary());
        if (!silent) showToast("同步完成");
        return true;
      } catch (error) {
        showToast(String(error));
        void syncStatus().then(setSync).catch(() => {});
        return false;
      } finally {
        syncingRef.current = false;
      }
    },
    [showToast],
  );

  const changeAutoSync = (next: AutoSyncSetting) => {
    setAutoSyncState(next);
    saveAutoSync(next);
  };

  useEffect(() => {
    if (!autoSync.enabled || !sync?.remote) return;
    const timer = window.setInterval(() => void runSync(true), autoSync.minutes * 60_000);
    return () => window.clearInterval(timer);
  }, [autoSync, sync?.remote, runSync]);

  const current = data?.skills.find((skill) => skill.name === detail) ?? null;
  const totalFiles = data?.skills.reduce((sum, skill) => sum + skill.files, 0) ?? 0;
  const orphanCount = data?.orphans.length ?? 0;

  const mergeAll = (skills: string[]) => {
    setSheet({
      title: `合并 ${skills.length} 个技能的副本？`,
      desc: `${skills.join("、")} 在多个 Agent 目录中是独立副本。合并后这些目录会改为指向中央库的链接。`,
      warn: "副本会移到回收站，然后创建指向中央库的链接。中央库内容不受影响。",
      confirmLabel: "合并为链接",
      onConfirm: async () => {
        showToast("处理中…");
        try {
          let latest: ScanResult | null = null;
          for (const skill of skills) {
            latest = await mergeCopies(skill);
          }
          if (latest) setData(latest);
          showToast(`已合并 ${skills.length} 个技能的副本`);
        } catch (error) {
          showToast(String(error));
        }
      },
    });
  };

  const tidyAll = () => {
    if (!data || tidying) return;
    const strays = data.strays;
    const strayNames = [...new Set(strays.map((item) => item.name))];
    const copyNames = data.skills
      .filter((skill) => Object.values(skill.agents).includes("copy"))
      .map((skill) => skill.name);
    const names = [...new Set([...strayNames, ...copyNames])];
    if (names.length === 0) {
      showToast("无需整理：技能都在中央库，Agent 目录只有链接");
      return;
    }
    const parts: string[] = [];
    if (strayNames.length > 0) parts.push(`收集 ${strayNames.length} 个未入库技能（${strayNames.join("、")}）`);
    if (copyNames.length > 0) parts.push(`合并 ${copyNames.length} 个技能的独立副本（${copyNames.join("、")}）`);
    setSheet({
      title: `一键整理 ${names.length} 个技能？`,
      desc: `${parts.join("；")}。整理后 Agent 目录只保留指向中央库的链接。`,
      warn: "Agent 里的原件与副本会移到回收站，可恢复；同名技能以先入库的版本为准。",
      confirmLabel: "开始整理",
      onConfirm: async () => {
        setTidying(true);
        const total = strays.length + copyNames.length;
        let step = 0;
        let latest: ScanResult = data;
        try {
          for (const stray of strays) {
            step += 1;
            showToast(`整理中… ${step}/${total}`);
            if (!latest.skills.some((skill) => skill.name === stray.name)) {
              latest = await addSkill(stray.path);
            }
            latest = await replaceWithLink(stray.name, stray.agent);
          }
          const copies = latest.skills
            .filter((skill) => Object.values(skill.agents).includes("copy"))
            .map((skill) => skill.name);
          for (const name of copies) {
            step += 1;
            showToast(`整理中… ${step}/${total}`);
            latest = await mergeCopies(name);
          }
          setData(latest);
          setLoadError(null);
          showToast(`整理完成：入库 ${strayNames.length} 个，合并副本 ${copies.length} 个`);
        } catch (error) {
          setData(latest);
          showToast(`整理中断：${String(error)}`);
        } finally {
          setTidying(false);
        }
      },
    });
  };

  const replaceCopy = (skill: string, agent: string) => {
    const agentName = data?.agents.find((item) => item.id === agent)?.name ?? agent;
    setSheet({
      title: "替换为链接？",
      desc: `${agentName} 中的 ${skill} 会从独立副本改为指向中央库的链接。之后修改中央库就会同步到这里。`,
      warn: "副本会移到回收站，然后创建链接。",
      confirmLabel: "替换为链接",
      onConfirm: () => apply(() => replaceWithLink(skill, agent), "已替换为链接"),
    });
  };

  const removeAgentLink = (skill: string, agent: string) => {
    const agentName = data?.agents.find((item) => item.id === agent)?.name ?? agent;
    setSheet({
      title: "取消链接？",
      desc: `${agentName} 中的 ${skill} 链接会被移除，中央库技能不受影响。`,
      confirmLabel: "取消链接",
      onConfirm: () => apply(() => removeLink(skill, agent), "已取消链接"),
    });
  };

  const linkAllAgents = async (skill: string, agents: string[]) => {
    if (agents.length === 0) {
      showToast("没有需要建立链接的 Agent");
      return;
    }
    showToast("处理中…");
    let latest: ScanResult | null = null;
    try {
      for (const agent of agents) latest = await createLink(skill, agent);
      if (latest) setData(latest);
      showToast(`已链接 ${agents.length} 个 Agent`);
    } catch (error) {
      if (latest) setData(latest);
      showToast(String(error));
    }
  };

  const unlinkAllAgents = (skill: string, agents: string[]) => {
    if (agents.length === 0) {
      showToast("没有可取消的链接");
      return;
    }
    setSheet({
      title: `取消 ${agents.length} 个链接？`,
      desc: `${skill} 在这 ${agents.length} 个 Agent 目录中的链接会被移除，中央库技能不受影响。`,
      confirmLabel: "全部取消链接",
      onConfirm: async () => {
        showToast("取消链接中… 0/" + agents.length);
        let latest: ScanResult | null = null;
        try {
          let step = 0;
          for (const agent of agents) {
            step += 1;
            showToast(`取消链接中… ${step}/${agents.length}`);
            latest = await removeLink(skill, agent);
          }
          if (latest) setData(latest);
          showToast(`已取消 ${agents.length} 个链接`);
        } catch (error) {
          if (latest) setData(latest);
          showToast(String(error));
        }
      },
    });
  };

  const removeOrphanLinks = (agent: string, count: number) => {
    const agentName = data?.agents.find((item) => item.id === agent)?.name ?? agent;
    setSheet({
      title: `移除 ${count} 个链接？`,
      desc: `${agentName} 中指向中央库之外的链接会被删除。中央库里的技能文件不受影响。`,
      confirmLabel: "移除链接",
      onConfirm: () => apply(() => removeOrphans(agent), `已移除 ${count} 个链接`),
    });
  };

  const copyPath = async (skill: string) => {
    if (!data) return;
    const text = `${data.centralRoot}\\${skill}`;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const field = document.createElement("textarea");
      field.value = text;
      document.body.appendChild(field);
      field.select();
      document.execCommand("copy");
      field.remove();
    }
    showToast("已复制路径");
  };

  const changeRoot = async () => {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "选择中央库目录",
    });
    if (typeof picked === "string") {
      await apply(() => setCentralRoot(picked), "中央库位置已更新");
    }
  };

  const addFromFolder = async () => {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "选择技能文件夹（包含 SKILL.md）",
    });
    if (typeof picked === "string") {
      await apply(() => addSkill(picked), "已添加技能");
    }
  };

  const addFromRepo = () => {
    setSheetInput("");
    setSheet({
      title: "从仓库添加技能",
      desc: "粘贴 GitHub 仓库链接或 owner/repo，克隆后安装其中的技能；用「技能名@owner/repo」可以只装其中一个。",
      inputPlaceholder: "https://github.com/DietrichGebert/ponytail 或 ponytail@DietrichGebert/ponytail",
      confirmLabel: "克隆并安装",
      altLabel: "选择本地文件夹…",
      onAlt: () => {
        setSheet(null);
        void addFromFolder();
      },
      onConfirm: (input) => apply(() => addSkillRepo(input), "已从仓库安装"),
    });
  };

  const checkAllUpdates = async () => {
    if (checking) return;
    setChecking(true);
    showToast("正在检查更新…");
    try {
      const report = await checkUpdates();
      setUpdates(
        Object.fromEntries(report.updates.map((item) => [item.name, item])),
      );
      if (report.errors.length > 0) {
        showToast(
          `部分仓库检查失败：${report.errors[0]}${
            report.errors.length > 1 ? ` 等 ${report.errors.length} 个` : ""
          }`,
        );
      } else if (report.updates.length === 0) {
        showToast("没有发现可更新的技能");
      } else {
        showToast(`${report.updates.length} 个技能有更新`);
      }
    } catch (error) {
      showToast(String(error));
    } finally {
      setChecking(false);
    }
  };

  const updateNow = (name: string) => {
    const update = updates[name];
    if (!update) return;
    const warn = update.localChangesKnown
      ? update.localChanges.length > 0
        ? `本地有 ${update.localChanges.length} 处改动会被覆盖：${update.localChanges
            .slice(0, 5)
            .join("、")}${update.localChanges.length > 5 ? " 等" : ""}。旧版本会移到系统回收站。`
        : "旧版本会移到系统回收站。"
      : "无法判断本地改动，更新会覆盖技能目录内容；旧版本会移到系统回收站。";
    setSheet({
      title: `更新 ${name}？`,
      desc: `将拉取 ${update.repo} 的最新版本：${update.installed.slice(0, 7)} → ${update.latest.slice(0, 7)}。`,
      warn,
      confirmLabel: "更新",
      onConfirm: async () => {
        if (await apply(() => updateSkill(name), "已更新")) {
          setUpdates((prev) => {
            const next = { ...prev };
            delete next[name];
            return next;
          });
        }
      },
    });
  };

  const attachSourceNow = (name: string) => {
    setSheetInput("");
    setSheet({
      title: `关联 ${name} 的更新来源`,
      desc: "输入技能所在的 Git 仓库（owner/repo 或 https 链接）。当前远端版本会记为基线，之后可以在技能库检查更新。",
      inputPlaceholder: "https://github.com/owner/repo 或 技能名@owner/repo",
      confirmLabel: "关联",
      onConfirm: (input) => apply(() => attachSource(name, input), "已关联更新来源"),
    });
  };

  const installFromMarket = async (name: string) => {
    showToast("正在安装…");
    try {
      setData(await marketInstall(name));
      setLoadError(null);
      showToast(`已安装 ${name}，并链接到可用 Agent`);
      return true;
    } catch (error) {
      showToast(String(error));
      return false;
    }
  };

  const publishToMarket = (name: string) => {
    const gitee = marketRepo.startsWith("https://gitee.com/");
    setSheet({
      title: `发布 ${name} 到技能市场？`,
      desc: gitee
        ? "技能文件会直接提交到 Gitee 市场仓库的默认分支，并自动重建 index.json，发布后其他人即可在「技能市场」安装。"
        : "技能文件会直接提交到市场仓库的默认分支，发布后其他人即可在「技能市场」安装；没有推送权限时仍会创建 Pull Request。",
      warn: gitee
        ? "复用系统凭据管理器里保存的 gitee.com 账号，需要对市场仓库的推送权限。符号链接与 .skill-source.json 不会上传。"
        : "需要 GitHub 访问令牌（复用「同步」页保存在凭据管理器里的凭据，需 repo 权限）。符号链接与 .skill-source.json 不会上传。",
      confirmLabel: "直接发布",
      onConfirm: async () => {
        showToast("正在发布到市场…");
        try {
          const result = await marketPublish(name);
          clearMarketCache();
          showToast(result.direct ? "已发布到技能市场" : "已创建 PR，合并后可见");
        } catch (error) {
          showToast(String(error));
        }
      },
    });
  };

  const editMarketRepo = () => {
    setSheetInput(marketRepo);
    setSheet({
      title: "设置市场仓库",
      desc: "输入 GitHub 或 Gitee 仓库地址（owner/repo 或完整链接）。市场索引 index.json 位于该仓库 main 分支（Gitee 兼容 master）。",
      inputPlaceholder: "owner/repo、https://github.com/owner/repo 或 https://gitee.com/owner/repo",
      confirmLabel: "保存",
      onConfirm: async (input) => {
        try {
          const url = await saveMarketRepo(input);
          setMarketRepo(url);
          clearMarketCache();
          showToast("市场仓库已更新");
        } catch (error) {
          showToast(String(error));
        }
      },
    });
  };

  const archiveCurrent = (name: string) => {
    const skill = data?.skills.find((item) => item.name === name);
    const copies = data?.agents.filter((agent) => skill?.agents[agent.id] === "copy") ?? [];
    setCopyAgents([]);
    setSheet({
      title: "归档技能？",
      desc: skill?.directoryLink
        ? `${name} 是目录链接。归档会移动链接本身，并移除对应的 Agent 链接。源文件保留在原位置。`
        : `${name} 会移入归档，并移除对应的 Agent 链接。可在归档页恢复。`,
      copyOptions: copies,
      confirmLabel: "归档",
      onConfirm: async (_, selected) => {
        const message = selected.length ? `已归档，${selected.length} 个副本已移到回收站` : "已归档";
        if (await apply(() => archiveSkill(name, selected), message)) {
          setDetail(null);
        } else {
          await refresh();
        }
      },
    });
  };

  const saveOrganization = async (skill: SkillInfo, change: Partial<SkillOrganization>) => {
    if (!data) return;
    const library = data.centralRoot;
    try {
      const saved = await organizeSkill(library, skill.name, change);
      setData(prev => {
        if (prev?.centralRoot !== library) return prev;
        const patch = change.favorite === undefined ? { category: saved.category } : { favorite: saved.favorite };
        return { ...prev, skills: prev.skills.map(item => item.name === skill.name ? { ...item, ...patch } : item) };
      });
    } catch (error) {
      showToast(String(error));
    }
  };

  const editCategory = (skill: SkillInfo) => {
    setSheetInput(skill.category);
    setSheet({
      title: `设置 ${skill.name} 的分类`,
      desc: "选择已有分类或输入新名称。清空后保存即可移除分类。",
      inputPlaceholder: "分类名称",
      suggestions: [...new Set(data?.skills.map(item => item.category).filter(Boolean))].sort(),
      confirmLabel: "保存",
      onConfirm: (category) => saveOrganization(skill, { category }),
    });
  };

  const toggleFavorite = (skill: SkillInfo) => void saveOrganization(skill, { favorite: !skill.favorite });

  const restoreArchived = (name: string) => {
    void apply(() => restoreSkill(name), "已恢复到中央库");
  };

  const deleteArchivedSkill = (name: string) => {
    setSheet({
      title: "删除归档中的技能？",
      desc: `${name} 会被移到系统回收站，中央库和归档里都不再保留。`,
      warn: "可从系统回收站找回。目录链接只移除链接本身。",
      confirmLabel: "删除",
      onConfirm: () => apply(() => deleteArchived(name), "已删除"),
    });
  };

  const renderView = () => {
    if (!data) return null;
    if (view === "library") {
      return current ? (
        <Detail
          data={data}
          skill={current}
          onFavorite={toggleFavorite}
          onCategory={editCategory}
          onBack={() => setDetail(null)}
          onCreateLink={(agent) =>
            void apply(() => createLink(current.name, agent), "已创建链接")
          }
          onRemoveLink={(agent) => removeAgentLink(current.name, agent)}
          onLinkAll={(agents) => void linkAllAgents(current.name, agents)}
          onUnlinkAll={(agents) => unlinkAllAgents(current.name, agents)}
          onReplace={(agent) => replaceCopy(current.name, agent)}
          onReveal={() => {
            revealSkill(current.name).catch((error) => showToast(String(error)));
          }}
          onRevealAgent={(agent) => {
            revealAgent(agent).catch((error) => showToast(String(error)));
          }}
          onCopyPath={() => void copyPath(current.name)}
          onArchive={() => archiveCurrent(current.name)}
          onOpenSync={() => {
            setView("sync");
            setDetail(null);
          }}
          update={updates[current.name]}
          checking={checking}
          onCheckUpdates={() => void checkAllUpdates()}
          onUpdate={() => updateNow(current.name)}
          onAttachSource={() => attachSourceNow(current.name)}
          onPublish={() => publishToMarket(current.name)}
          onEditScope={editScope}
        />
      ) : (
        <Library
          data={data}
          filters={libraryFilters}
          onFilters={setLibraryFilters}
          onFavorite={toggleFavorite}
          onCategory={editCategory}
          onOpen={setDetail}
          onAdd={addFromRepo}
          onMergeAll={mergeAll}
          onTidy={tidyAll}
          tidying={tidying}
          onSeeOrphans={() => setView("targets")}
          onRefresh={refresh}
          onArchive={archiveCurrent}
          onReveal={(name) => {
            revealSkill(name).catch((error) => showToast(String(error)));
          }}
          updates={updates}
          checking={checking}
          onCheckUpdates={() => void checkAllUpdates()}
          onUpdate={updateNow}
          onEditScope={editScope}
        />
      );
    }
    if (view === "projects") {
      return (
        <Projects
          data={data}
          onAdd={() => void addProjectFromFolder()}
          onEdit={(project) => setProjectEditor({ project })}
          onRemove={(project) => {
            setSheet({
              title: `移除项目 ${project.name}？`,
              desc: "项目目录中由本应用创建的所有技能链接会被移除，中央库中的技能内容不受影响。",
              confirmLabel: "移除项目",
              onConfirm: () =>
                applyScopeResult(() => removeProject(project.id), "已移除项目"),
            });
          }}
          onReconcile={() => void applyScopeResult(reconcileLinks, "已对齐项目链接")}
          onReveal={(project) => {
            revealProject(project.path).catch((error) => showToast(String(error)));
          }}
          onOpenSkill={(name) => {
            setView("library");
            setDetail(name);
          }}
          onOpenLibrary={() => setView("library")}
        />
      );
    }
    if (view === "market") {
      return <MarketView data={data} onInstall={installFromMarket} />;
    }
    if (view === "targets") {
      return (
        <Targets data={data} onOpenAgent={openAgent} onRemoveOrphans={removeOrphanLinks} />
      );
    }
    if (view === "archive") {
      return (
        <Archive data={data} onRestore={restoreArchived} onDelete={deleteArchivedSkill} />
      );
    }
    if (view === "sync")
      return (
        <SyncView
          data={data}
          sync={sync}
          platform={platform}
          autoSync={autoSync}
          onConnect={connectSync}
          onSync={runSync}
        />
      );
    return (
      <Settings
        data={data}
        sync={sync}
        platform={platform}
        theme={theme}
        autoSync={autoSync}
        onChangeAutoSync={changeAutoSync}
        onChangeRoot={() => void changeRoot()}
        marketRepo={marketRepo}
        onChangeMarketRepo={editMarketRepo}
        onTheme={(next) => {
          setTheme(next);
          applyTheme(next);
        }}
        onToast={showToast}
        appVersion={appVersion}
        appUpdate={appUpdate}
        onCheckAppUpdate={() => void runAppUpdateCheck()}
        onInstallAppUpdate={() => void installAppUpdate()}
        onOpenReleases={() => {
          openReleasesPage().catch((error) => showToast(String(error)));
        }}
      />
    );
  };

  const updateBannerVisible =
    (appUpdate.status === "available" ||
      appUpdate.status === "downloading" ||
      appUpdate.status === "ready" ||
      appUpdate.status === "installing") &&
    appUpdate.version !== dismissedUpdate;
  const updateReleaseTimestamp =
    (appUpdate.status === "available" || appUpdate.status === "ready") && appUpdate.date
      ? Date.parse(appUpdate.date)
      : NaN;
  const updateReleaseDate = Number.isNaN(updateReleaseTimestamp)
    ? ""
    : formatDate(Math.floor(updateReleaseTimestamp / 1000));
  const updateProgress =
    appUpdate.status === "downloading" && appUpdate.total && appUpdate.total > 0
      ? Math.min(100, Math.round((appUpdate.downloaded / appUpdate.total) * 100))
      : null;

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <span className="appicon">
            <img src={logo} alt="" />
          </span>
          <div>
            <b>Skill Manager</b>
            <span>本机技能</span>
          </div>
        </div>
        <nav className="nav">
          {NAV.map((item) => (
            <button
              key={item.id}
              className={view === item.id ? "on" : undefined}
              onClick={() => {
                setView(item.id);
                setDetail(null);
              }}
            >
              <span className={`nvi ${item.tint}`}>
                <Icon name={item.icon} />
              </span>
              {item.label}
              {item.id === "targets" && orphanCount > 0 && (
                <span className="badge">{orphanCount}</span>
              )}
              {item.id === "sync" && !sync?.remote && (
                <span className="ndot" title="未连接远端" />
              )}
              {item.id === "settings" &&
                (appUpdate.status === "available" ||
                  appUpdate.status === "downloading" ||
                  appUpdate.status === "ready") && (
                  <span
                    className="ndot update"
                    title={
                      appUpdate.status === "ready"
                        ? `新版本 v${appUpdate.version} 已下载，等待重启`
                        : `发现新版本 v${appUpdate.version}`
                    }
                  />
                )}
            </button>
          ))}
        </nav>
        <div className="sidefoot">
          <span>中央库</span>
          <code title={data?.centralRoot}>{data ? formatHome(data.centralRoot, data.home) : "—"}</code>
          <em>
            {data ? `${data.skills.length} 个技能 · ${totalFiles.toLocaleString()} 个文件` : "正在扫描…"}
          </em>
          <div className="proto">
            <i />
            {sync?.remote ? "已连接远端仓库" : "v1.1 · 仅本地"}
          </div>
        </div>
      </aside>
      <main className="main">
        {updateBannerVisible && (
          <div className="update-banner" role="status">
            <span className="alert-ic update-ic">
              <Icon name="download" />
            </span>
            <div className="update-banner-copy">
              <b>
                {appUpdate.status === "ready"
                  ? `新版本 v${appUpdate.version} 已下载完成`
                  : appUpdate.status === "downloading"
                    ? `正在后台下载新版本 v${appUpdate.version}`
                    : `发现新版本 v${appUpdate.version}`}
                {(appUpdate.status === "available" || appUpdate.status === "ready") &&
                updateReleaseDate
                  ? ` · 发布于 ${updateReleaseDate}`
                  : ""}
              </b>
              {appUpdate.status === "available" && (
                <>
                  {appUpdate.body && <UpdateNotes body={appUpdate.body} className="compact" />}
                  <p>更新下载失败，可以重新下载，下载完成后会提醒你重启安装。</p>
                </>
              )}
              {appUpdate.status === "ready" && (
                <>
                  {appUpdate.body && <UpdateNotes body={appUpdate.body} className="compact" />}
                  <p>更新已在后台下载完成，重启应用即可完成安装。</p>
                </>
              )}
              {appUpdate.status === "downloading" && (
                <>
                  <p>
                    正在下载 {formatSize(appUpdate.downloaded)}
                    {appUpdate.total ? ` / ${formatSize(appUpdate.total)}` : ""}
                    {updateProgress === null ? "" : ` · ${updateProgress}%`}
                    ，下载完成后会提醒你重启安装
                  </p>
                  <div
                    className={`update-progress${updateProgress === null ? " indeterminate" : ""}`}
                    role="progressbar"
                    aria-label="下载进度"
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={updateProgress ?? undefined}
                  >
                    <i style={updateProgress === null ? undefined : { width: `${updateProgress}%` }} />
                  </div>
                </>
              )}
              {appUpdate.status === "installing" && (
                <p>安装程序会关闭应用并自动重启，请稍候。</p>
              )}
            </div>
            {appUpdate.status === "available" && (
              <div className="update-banner-actions">
                <button className="btn primary" onClick={() => void installAppUpdate()}>
                  <Icon name="download" />
                  重试下载
                </button>
                <button className="btn ghost" onClick={() => dismissAppUpdate(appUpdate.version)}>
                  稍后
                </button>
              </div>
            )}
            {appUpdate.status === "ready" && (
              <div className="update-banner-actions">
                <button className="btn primary" onClick={() => void installAppUpdate()}>
                  <Icon name="sync" />
                  重启并安装
                </button>
                <button className="btn ghost" onClick={() => dismissAppUpdate(appUpdate.version)}>
                  稍后
                </button>
              </div>
            )}
          </div>
        )}
        {loadError ? (
          <div className="page">
            <div className="errorpage">
              <b>读取中央库失败</b>
              <p>{loadError}</p>
              <button className="btn primary" onClick={() => void refresh()}>
                重试
              </button>
            </div>
          </div>
        ) : data ? (
          renderView()
        ) : (
          <div className="page loading">正在扫描中央库…</div>
        )}
      </main>

      {sheet && (
        <div
          className="overlay show"
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) setSheet(null);
          }}
        >
          <div className="sheet" role="dialog" aria-modal="true" aria-label={sheet.title}>
            <h2>{sheet.title}</h2>
            <p className="sd">{sheet.desc}</p>
            {sheet.inputPlaceholder !== undefined && (
              <input
                className="sheet-input"
                value={sheetInput}
                onChange={(event) => setSheetInput(event.currentTarget.value)}
                placeholder={sheet.inputPlaceholder}
                list={sheet.suggestions ? "skill-categories" : undefined}
                aria-label={sheet.inputPlaceholder}
                spellCheck={false}
                autoFocus
              />
            )}
            {sheet.suggestions && <datalist id="skill-categories">
              {sheet.suggestions.map(category => <option key={category} value={category} />)}
            </datalist>}
            {!!sheet.copyOptions?.length && (
              <fieldset className="archive-copies">
                <legend>同时移到回收站的独立副本</legend>
                {sheet.copyOptions.map(agent => (
                  <label key={agent.id}>
                    <input type="checkbox" checked={copyAgents.includes(agent.id)}
                      onChange={event => setCopyAgents(event.target.checked
                        ? [...copyAgents, agent.id] : copyAgents.filter(id => id !== agent.id))} />
                    {agent.name}
                  </label>
                ))}
              </fieldset>
            )}
            {sheet.warn && (
              <div className="warnbox">
                <Icon name="warn" />
                <span>{sheet.warn}</span>
              </div>
            )}
            <div className="actions">
              {sheet.altLabel && (
                <button
                  className="btn ghost"
                  onClick={() => {
                    const alt = sheet.onAlt;
                    setSheet(null);
                    alt?.();
                  }}
                >
                  {sheet.altLabel}
                </button>
              )}
              <button className="btn secondary" onClick={() => setSheet(null)}>
                取消
              </button>
              <button
                className="btn primary"
                disabled={sheet.inputPlaceholder !== undefined && !sheet.suggestions && !sheetInput.trim()}
                onClick={() => {
                  const action = sheet.onConfirm;
                  const input = sheetInput;
                  setSheet(null);
                  void action(input, copyAgents);
                }}
              >
                {sheet.confirmLabel}
              </button>
            </div>
          </div>
        </div>
      )}
      {scopeEditor && data && (
        <ScopeDialog
          skillNames={scopeEditor.skills}
          initial={scopeEditor.initial}
          allTags={[
            ...new Set([
              ...data.projects.flatMap((project) => project.tags),
              ...data.skills.flatMap((skill) =>
                skill.scope.mode === "tags" ? skill.scope.tags : [],
              ),
            ]),
          ].sort()}
          projects={data.projects}
          onCancel={() => setScopeEditor(null)}
          onSave={(scope) => {
            const skills = scopeEditor.skills;
            setScopeEditor(null);
            void applyScopeResult(
              () => setSkillScope(skills, scope),
              "已更新适用范围",
            );
          }}
        />
      )}
      {projectEditor && data && (
        <ProjectDialog
          project={projectEditor.project}
          path={projectEditor.path}
          agents={data.agents}
          allTags={[
            ...new Set([
              ...data.projects.flatMap((project) => project.tags),
              ...data.skills.flatMap((skill) =>
                skill.scope.mode === "tags" ? skill.scope.tags : [],
              ),
            ]),
          ].sort()}
          onCancel={() => setProjectEditor(null)}
          onSave={(value) => void saveProject(value)}
        />
      )}
      <div className={toast ? "toast show" : "toast"}>{toast}</div>
    </div>
  );
}

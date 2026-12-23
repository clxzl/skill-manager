import { useState } from "react";
import { Icon } from "./icons";
import type { AgentInfo, ProjectView, SkillScope } from "./api";

function TagEditor({
  tags,
  allTags,
  onChange,
}: {
  tags: string[];
  allTags: string[];
  onChange: (tags: string[]) => void;
}) {
  const [input, setInput] = useState("");
  const options = [...new Set([...allTags, ...tags])].sort();
  const add = (raw: string) => {
    const value = raw.trim();
    if (!value || tags.includes(value)) return;
    onChange([...tags, value].sort());
  };
  const toggle = (tag: string) =>
    onChange(tags.includes(tag) ? tags.filter((item) => item !== tag) : [...tags, tag].sort());
  return (
    <div className="tag-editor">
      {options.length > 0 && (
        <div className="chip-row">
          {options.map((tag) => (
            <button
              key={tag}
              type="button"
              className="pick-chip"
              aria-pressed={tags.includes(tag)}
              data-set={tags.includes(tag) ? "true" : "false"}
              onClick={() => toggle(tag)}
            >
              {tags.includes(tag) && <Icon name="check" />}
              {tag}
            </button>
          ))}
        </div>
      )}
      <div className="tag-add">
        <input
          className="sheet-input"
          value={input}
          onChange={(event) => setInput(event.currentTarget.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add(input);
              setInput("");
            }
          }}
          placeholder="输入新的标签后回车，例如 dji-cloudapi2"
          aria-label="添加标签"
          spellCheck={false}
        />
        <button
          type="button"
          className="btn secondary"
          disabled={!input.trim()}
          onClick={() => {
            add(input);
            setInput("");
          }}
        >
          添加
        </button>
      </div>
    </div>
  );
}

export function ScopeDialog({
  skillNames,
  initial,
  allTags,
  projects,
  onCancel,
  onSave,
}: {
  skillNames: string[];
  initial: SkillScope;
  allTags: string[];
  projects: ProjectView[];
  onCancel: () => void;
  onSave: (scope: SkillScope) => void;
}) {
  const [mode, setMode] = useState<SkillScope["mode"]>(initial.mode);
  const [tags, setTags] = useState<string[]>(initial.mode === "tags" ? initial.tags : []);
  const [projectIds, setProjectIds] = useState<string[]>(
    initial.mode === "projects" ? initial.projects : [],
  );
  const title =
    skillNames.length === 1 ? `设置 ${skillNames[0]} 的适用范围` : `设置 ${skillNames.length} 个技能的适用范围`;
  const ready = mode === "global" || (mode === "tags" ? tags.length > 0 : projectIds.length > 0);

  return (
    <div
      className="overlay show"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onCancel();
      }}
    >
      <div className="sheet scope-dialog" role="dialog" aria-modal="true" aria-label={title}>
        <h2>{title}</h2>
        <p className="sd">
          全局技能只链接到各 Agent 的全局目录；项目级技能只在匹配的项目目录中建立链接，并自动移除全局链接。
        </p>
        <div className="seg scope-seg" role="group" aria-label="适用范围类型">
          <button
            type="button"
            className={mode === "global" ? "on" : undefined}
            aria-pressed={mode === "global"}
            onClick={() => setMode("global")}
          >
            全局
          </button>
          <button
            type="button"
            className={mode === "tags" ? "on" : undefined}
            aria-pressed={mode === "tags"}
            onClick={() => setMode("tags")}
          >
            项目类型
          </button>
          <button
            type="button"
            className={mode === "projects" ? "on" : undefined}
            aria-pressed={mode === "projects"}
            onClick={() => setMode("projects")}
          >
            指定项目
          </button>
        </div>
        {mode === "global" && (
          <div className="scope-hint">
            <Icon name="stack" />
            <span>所有项目可用。此技能保留在全局 Agent 目录中的链接状态，由你在详情页单独管理。</span>
          </div>
        )}
        {mode === "tags" && (
          <div className="scope-body">
            <label className="scope-label">匹配以下任一项目类型标签</label>
            <TagEditor tags={tags} allTags={allTags} onChange={setTags} />
            {projects.length === 0 && (
              <p className="scope-tip">还没有登记项目，可在「项目」页添加项目并打标签。</p>
            )}
          </div>
        )}
        {mode === "projects" && (
          <div className="scope-body">
            <label className="scope-label">只在这些项目中生效</label>
            {projects.length === 0 ? (
              <p className="scope-tip">还没有登记项目，请先到「项目」页添加。</p>
            ) : (
              <div className="pick-list">
                {projects.map((project) => (
                  <label key={project.id} className="pick-row">
                    <input
                      type="checkbox"
                      checked={projectIds.includes(project.id)}
                      onChange={(event) =>
                        setProjectIds(
                          event.currentTarget.checked
                            ? [...projectIds, project.id]
                            : projectIds.filter((id) => id !== project.id),
                        )
                      }
                    />
                    <span>
                      <b>{project.name}</b>
                      <code>{project.path}</code>
                    </span>
                  </label>
                ))}
              </div>
            )}
          </div>
        )}
        <div className="warnbox">
          <Icon name="warn" />
          <span>切换到项目级后，原有全局 Agent 目录中的链接会被移除；中央库内容不受影响。</span>
        </div>
        <div className="actions">
          <button type="button" className="btn secondary" onClick={onCancel}>
            取消
          </button>
          <button
            type="button"
            className="btn primary"
            disabled={!ready}
            onClick={() => {
              if (mode === "global") onSave({ mode: "global" });
              else if (mode === "tags") onSave({ mode: "tags", tags });
              else onSave({ mode: "projects", projects: projectIds });
            }}
          >
            保存并对齐链接
          </button>
        </div>
      </div>
    </div>
  );
}

export function ProjectDialog({
  project,
  path,
  agents,
  allTags,
  onCancel,
  onSave,
}: {
  project?: ProjectView;
  path?: string;
  agents: AgentInfo[];
  allTags: string[];
  onCancel: () => void;
  onSave: (value: { name: string; tags: string[]; agents: string[] }) => void;
}) {
  const [name, setName] = useState(project?.name ?? "");
  const [tags, setTags] = useState<string[]>(project?.tags ?? []);
  const [selectedAgents, setSelectedAgents] = useState<string[]>(project?.agents ?? []);
  const targetPath = project?.path ?? path ?? "";
  const projectAgents = agents.filter((agent) => agent.projectLevel);
  const title = project ? `编辑项目 ${project.name}` : "添加项目";
  return (
    <div
      className="overlay show"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onCancel();
      }}
    >
      <div className="sheet scope-dialog" role="dialog" aria-modal="true" aria-label={title}>
        <h2>{title}</h2>
        <div className="scope-body">
          <label className="scope-label" htmlFor="project-name">
            项目名称
          </label>
          <input
            id="project-name"
            className="sheet-input"
            value={name}
            onChange={(event) => setName(event.currentTarget.value)}
            placeholder="留空则使用文件夹名"
            spellCheck={false}
          />
          <div className="project-path">
            <span>目录</span>
            <code>{targetPath}</code>
          </div>
          <label className="scope-label">项目类型标签</label>
          <TagEditor tags={tags} allTags={allTags} onChange={setTags} />
          <label className="scope-label">参与项目级链接的 Agent</label>
          {projectAgents.length === 0 ? (
            <p className="scope-tip">本机没有已安装且支持项目级目录的 Agent。</p>
          ) : (
            <>
              <div className="pick-list compact">
                {projectAgents.map((agent) => (
                  <label key={agent.id} className="pick-row inline">
                    <input
                      type="checkbox"
                      checked={selectedAgents.includes(agent.id)}
                      onChange={(event) =>
                        setSelectedAgents(
                          event.currentTarget.checked
                            ? [...selectedAgents, agent.id]
                            : selectedAgents.filter((id) => id !== agent.id),
                        )
                      }
                    />
                    <span>
                      <b>{agent.name}</b>
                      <code>{agent.dir.replace(/[\\/]skills$/, "")}</code>
                    </span>
                  </label>
                ))}
              </div>
              <p className="scope-tip">不勾选时使用本机所有已安装支持项目级目录的 Agent。</p>
            </>
          )}
        </div>
        <div className="actions">
          <button type="button" className="btn secondary" onClick={onCancel}>
            取消
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => onSave({ name, tags, agents: selectedAgents })}
          >
            {project ? "保存并重新对齐" : "添加并对齐链接"}
          </button>
        </div>
      </div>
    </div>
  );
}

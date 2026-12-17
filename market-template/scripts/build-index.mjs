import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";

const root = process.cwd();
const skillsDir = join(root, "skills");
const MAX_FILES = 200;
const MAX_BYTES = 5 * 1024 * 1024;
const MAX_SKILL_MD = 50000;
const SKIP = new Set([".git", ".skill-source.json", ".market.json", ".DS_Store", "Thumbs.db"]);

function frontmatterField(head, key) {
  const lines = head.split(/\r?\n/);
  const prefix = `${key}:`;
  for (let i = 0; i < lines.length; i++) {
    const trimmed = lines[i].trimStart();
    if (!trimmed.startsWith(prefix)) continue;
    const raw = trimmed.slice(prefix.length).trim();
    if (/^[|>][+-]?$/.test(raw)) {
      const folded = raw.startsWith(">");
      const block = [];
      let indent = null;
      for (let j = i + 1; j < lines.length; j++) {
        const next = lines[j];
        if (!next.trim()) {
          if (indent !== null) block.push("");
          continue;
        }
        const current = next.length - next.trimStart().length;
        if (current === 0) break;
        if (indent === null) indent = current;
        if (current < indent) break;
        block.push(next.slice(indent));
      }
      while (block.length && !block[block.length - 1].trim()) block.pop();
      return folded ? block.map((line) => line.trim()).join(" ") : block.join("\n").trim();
    }
    return raw.replace(/^["']|["']$/g, "");
  }
  return "";
}

function describe(text, name) {
  const trimmed = text.replace(/^﻿/, "");
  const match = trimmed.match(/^---\r?\n([\s\S]*?)\r?\n---/);
  const head = match ? match[1] : "";
  const body = match ? trimmed.slice(match[0].length) : trimmed;
  const description = (
    frontmatterField(head, "description") ||
    body
      .split(/\r?\n/)
      .map((line) => line.trim())
      .find(
        (line) =>
          line &&
          !line.startsWith("#") &&
          !line.startsWith("```") &&
          !line.startsWith("~~~") &&
          !line.startsWith("---"),
      ) ||
    ""
  )
    .replace(/\s+/g, " ")
    .trim();
  return {
    name,
    description: description.slice(0, 400),
    category: frontmatterField(head, "category").replace(/\s+/g, " ").trim().slice(0, 60),
    author: frontmatterField(head, "author").replace(/\s+/g, " ").trim().slice(0, 80),
  };
}

function readPublisher(dir) {
  try {
    const parsed = JSON.parse(readFileSync(join(dir, ".market.json"), "utf8"));
    return {
      provider: String(parsed.provider ?? "").trim().toLowerCase().slice(0, 20),
      login: String(parsed.login ?? "").trim().slice(0, 80),
    };
  } catch {
    return { provider: "", login: "" };
  }
}

function walk(dir, base = dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (SKIP.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isSymbolicLink()) throw new Error(`不允许符号链接：${relative(root, full)}`);
    if (entry.isDirectory()) walk(full, base, out);
    else if (entry.isFile()) out.push({ rel: relative(base, full).split(sep).join("/"), full });
  }
  return out;
}

// 浅克隆里 git log 无法按路径追溯历史，作者沿用旧索引，新技能回退到发布者账号
const previous = new Map();
try {
  const parsed = JSON.parse(readFileSync(join(root, "index.json"), "utf8"));
  for (const item of parsed.skills ?? []) {
    if (item?.name) previous.set(item.name, item);
  }
} catch {
  // 首次生成索引时没有旧索引
}

const skills = [];
if (existsSync(skillsDir)) {
  for (const entry of readdirSync(skillsDir, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  )) {
    if (!entry.isDirectory() || entry.name.startsWith(".")) continue;
    const dir = join(skillsDir, entry.name);
    if (!existsSync(join(dir, "SKILL.md"))) throw new Error(`skills/${entry.name} 缺少 SKILL.md`);
    const files = walk(dir);
    if (files.length > MAX_FILES) throw new Error(`${entry.name} 文件数超过 ${MAX_FILES}`);
    let total = 0;
    for (const file of files) total += statSync(file.full).size;
    if (total > MAX_BYTES) throw new Error(`${entry.name} 总大小超过 5 MB`);
    const text = readFileSync(join(dir, "SKILL.md"), "utf8");
    const meta = describe(text, entry.name);
    const prev = previous.get(entry.name);
    const publisher = readPublisher(dir);
    if (!publisher.login && prev) {
      publisher.provider = String(prev.provider ?? "").trim().toLowerCase().slice(0, 20);
      publisher.login = String(prev.publisher ?? "").trim().slice(0, 80);
    }
    let author = meta.author;
    if (!author) author = String(prev?.author ?? "").trim();
    if (!author) author = publisher.login;
    skills.push({
      ...meta,
      author: author.slice(0, 80),
      publisher: publisher.login,
      provider: publisher.provider,
      skillMd: text.slice(0, MAX_SKILL_MD),
      files: files.map((f) => f.rel),
    });
  }
}

writeFileSync(join(root, "index.json"), JSON.stringify({ skills }, null, 2) + "\n");
console.log(`index.json: ${skills.length} 个技能`);

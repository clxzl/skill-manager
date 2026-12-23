import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (rel) => readFileSync(join(root, rel), "utf8");
const write = (rel, text) => writeFileSync(join(root, rel), text);

const pkg = JSON.parse(read("package.json"));
const current = String(pkg.version ?? "").trim();
if (!/^\d+\.\d+\.\d+$/.test(current)) {
  throw new Error(`package.json 版本号格式无效：${current}`);
}
const next = current.replace(/(\d+)$/, (_, patch) => String(Number(patch) + 1));
const tag = `v${next}`;

const escape = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const currentRe = escape(current);

function replaceOnce(rel, pattern, replacement) {
  const text = read(rel);
  const all = new RegExp(pattern.source, "g");
  const matches = text.match(all);
  if (!matches) {
    throw new Error(`${rel} 中未找到当前版本号 ${current}`);
  }
  if (matches.length > 1) {
    throw new Error(`${rel} 中匹配到多处当前版本号 ${current}`);
  }
  write(rel, text.replace(pattern, replacement));
}

replaceOnce(
  "package.json",
  new RegExp(`("version"\\s*:\\s*")${currentRe}(")`),
  `$1${next}$2`,
);
replaceOnce(
  "src-tauri/Cargo.toml",
  new RegExp(`(\\[package\\][\\s\\S]*?\\nversion\\s*=\\s*")${currentRe}(")`),
  `$1${next}$2`,
);
replaceOnce(
  "src-tauri/Cargo.lock",
  new RegExp(`(name = "skill-manager"\\nversion = ")${currentRe}(")`),
  `$1${next}$2`,
);
replaceOnce(
  "src-tauri/tauri.conf.json",
  new RegExp(`("version"\\s*:\\s*")${currentRe}(")`),
  `$1${next}$2`,
);

if (process.env.GITHUB_OUTPUT) {
  appendFileSync(process.env.GITHUB_OUTPUT, `version=${next}\ntag=${tag}\n`);
}
console.log(`${current} -> ${next} (${tag})`);

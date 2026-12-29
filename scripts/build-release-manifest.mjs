import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, join } from "node:path";
import { pathToFileURL } from "node:url";

const ALLOWED_SUFFIXES = [
  ".exe",
  ".exe.sig",
  ".msi",
  ".msi.sig",
  ".deb",
  ".AppImage",
  ".AppImage.sig",
];

function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith("--")) continue;
    const key = token.slice(2);
    if (key === "require-signatures") {
      args.requireSignatures = true;
      continue;
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`参数缺少值：--${key}`);
    }
    args[key] = value;
    i += 1;
  }
  return args;
}

function collectFiles(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    const st = statSync(full);
    if (st.isDirectory()) {
      collectFiles(full, out);
    } else if (st.isFile()) {
      out.push(full);
    }
  }
  return out;
}

function normalizeAssetName(name) {
  return name.trim().replace(/\s+/g, "-");
}

function assetUrl(repo, tag, fileName) {
  return `https://github.com/${repo}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(fileName)}`;
}

export function buildReleaseManifest({
  inputDir,
  outputDir,
  tag,
  repo,
  notesFile,
  requireSignatures = false,
  pubDate = new Date().toISOString(),
}) {
  if (!inputDir || !outputDir || !tag || !repo) {
    throw new Error("必须提供 inputDir、outputDir、tag 和 repo");
  }
  const version = tag.replace(/^v/, "").trim();
  if (!version) {
    throw new Error(`无效的版本标签：${tag}`);
  }
  const notes = notesFile ? readFileSync(notesFile, "utf8").trim() : "";

  rmSync(outputDir, { recursive: true, force: true });
  mkdirSync(outputDir, { recursive: true });

  const assets = new Map();
  for (const srcPath of collectFiles(inputDir)) {
    const original = basename(srcPath);
    if (!ALLOWED_SUFFIXES.some((suffix) => original.endsWith(suffix))) {
      continue;
    }
    const normalized = normalizeAssetName(original);
    if (assets.has(normalized)) {
      throw new Error(`存在重名发布产物：${normalized}`);
    }
    const destPath = join(outputDir, normalized);
    copyFileSync(srcPath, destPath);
    assets.set(normalized, destPath);
  }

  if (assets.size === 0) {
    throw new Error(`在 ${inputDir} 中未找到任何可发布的安装包产物`);
  }

  const names = [...assets.keys()].sort();
  const findSignedPair = (predicate) => {
    const file = names.find((name) => !name.endsWith(".sig") && predicate(name));
    if (!file) return null;
    const sigPath = assets.get(`${file}.sig`);
    if (!sigPath) return null;
    const signature = readFileSync(sigPath, "utf8").trim();
    if (!signature) return null;
    return {
      url: assetUrl(repo, tag, file),
      signature,
    };
  };

  const platforms = {};
  const nsis = findSignedPair((name) => name.endsWith(".exe"));
  const msi = findSignedPair((name) => name.endsWith(".msi"));
  const appimage = findSignedPair((name) => name.endsWith(".AppImage"));

  if (nsis) {
    platforms["windows-x86_64-nsis"] = nsis;
    platforms["windows-x86_64"] = nsis;
  }
  if (msi) {
    platforms["windows-x86_64-msi"] = msi;
    if (!platforms["windows-x86_64"]) {
      platforms["windows-x86_64"] = msi;
    }
  }
  if (appimage) {
    platforms["linux-x86_64-appimage"] = appimage;
    platforms["linux-x86_64"] = appimage;
  }

  if (requireSignatures) {
    const missing = [];
    if (!platforms["windows-x86_64"]) missing.push("windows-x86_64");
    if (!platforms["linux-x86_64"]) missing.push("linux-x86_64");
    if (missing.length > 0) {
      throw new Error(`缺少必需的在线更新签名产物：${missing.join(", ")}`);
    }
  }

  let manifest = null;
  if (Object.keys(platforms).length > 0) {
    manifest = {
      version,
      notes,
      pub_date: pubDate,
      platforms,
    };
    writeFileSync(join(outputDir, "latest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  }

  return { assets: names, manifest };
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isMain) {
  const args = parseArgs(process.argv.slice(2));
  const result = buildReleaseManifest({
    inputDir: args.input,
    outputDir: args.output,
    tag: args.tag,
    repo: args.repo,
    notesFile: args["notes-file"],
    requireSignatures: Boolean(args.requireSignatures),
  });
  console.log(`Prepared ${result.assets.length} release assets: ${result.assets.join(", ")}`);
  if (result.manifest) {
    console.log(
      `Generated latest.json for platforms: ${Object.keys(result.manifest.platforms).join(", ")}`,
    );
  } else {
    console.log("Skipped latest.json (no updater signatures found)");
  }
}

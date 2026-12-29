import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildReleaseManifest } from "./build-release-manifest.mjs";

const base = mkdtempSync(join(tmpdir(), "skill-manager-manifest-"));
try {
  const inputDir = join(base, "artifacts");
  const outputDir = join(base, "upload");
  const notesFile = join(base, "notes.md");

  mkdirSync(join(inputDir, "release-windows"), { recursive: true });
  mkdirSync(join(inputDir, "release-linux"), { recursive: true });

  writeFileSync(join(inputDir, "release-windows", "Skill Manager_0.3.11_x64-setup.exe"), "nsis");
  writeFileSync(
    join(inputDir, "release-windows", "Skill Manager_0.3.11_x64-setup.exe.sig"),
    "sig-nsis\n",
  );
  writeFileSync(join(inputDir, "release-windows", "Skill Manager_0.3.11_x64_en-US.msi"), "msi");
  writeFileSync(
    join(inputDir, "release-windows", "Skill Manager_0.3.11_x64_en-US.msi.sig"),
    "sig-msi\n",
  );
  writeFileSync(join(inputDir, "release-linux", "Skill Manager_0.3.11_amd64.deb"), "deb");
  writeFileSync(
    join(inputDir, "release-linux", "Skill Manager_0.3.11_amd64.AppImage"),
    "appimage",
  );
  writeFileSync(
    join(inputDir, "release-linux", "Skill Manager_0.3.11_amd64.AppImage.sig"),
    "sig-appimage\n",
  );
  writeFileSync(notesFile, "## v0.3.11\n\n- Linux support\n");

  const { assets, manifest } = buildReleaseManifest({
    inputDir,
    outputDir,
    tag: "v0.3.11",
    repo: "clxzl/skill-manager",
    notesFile,
    requireSignatures: true,
    pubDate: "2026-12-29T00:00:00.000Z",
  });

  assert.ok(assets.includes("Skill-Manager_0.3.11_x64-setup.exe"));
  assert.ok(assets.includes("Skill-Manager_0.3.11_amd64.deb"));
  assert.ok(assets.includes("Skill-Manager_0.3.11_amd64.AppImage"));
  assert.ok(manifest);

  const written = JSON.parse(readFileSync(join(outputDir, "latest.json"), "utf8"));
  assert.equal(written.version, "0.3.11");
  assert.equal(written.pub_date, "2026-12-29T00:00:00.000Z");
  assert.equal(written.notes, "## v0.3.11\n\n- Linux support");
  assert.equal(
    written.platforms["windows-x86_64"].url,
    "https://github.com/clxzl/skill-manager/releases/download/v0.3.11/Skill-Manager_0.3.11_x64-setup.exe",
  );
  assert.equal(written.platforms["windows-x86_64"].signature, "sig-nsis");
  assert.equal(written.platforms["windows-x86_64-msi"].signature, "sig-msi");
  assert.equal(
    written.platforms["linux-x86_64"].url,
    "https://github.com/clxzl/skill-manager/releases/download/v0.3.11/Skill-Manager_0.3.11_amd64.AppImage",
  );
  assert.equal(written.platforms["linux-x86_64"].signature, "sig-appimage");
  assert.equal(written.platforms["linux-x86_64-appimage"].signature, "sig-appimage");

  // Missing Linux signature should fail when requireSignatures is true
  const partialInput = join(base, "partial");
  mkdirSync(partialInput, { recursive: true });
  writeFileSync(join(partialInput, "Skill Manager_0.3.11_x64-setup.exe"), "nsis");
  writeFileSync(join(partialInput, "Skill Manager_0.3.11_x64-setup.exe.sig"), "sig-nsis");
  assert.throws(() =>
    buildReleaseManifest({
      inputDir: partialInput,
      outputDir: join(base, "partial-out"),
      tag: "v0.3.11",
      repo: "clxzl/skill-manager",
      requireSignatures: true,
    }),
  );

  console.log("release-manifest self-check passed");
} finally {
  rmSync(base, { recursive: true, force: true });
}

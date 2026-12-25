// Builds the Windows release from committed source and assembles a release folder:
// ronin-pocket.exe, pocket-agent.exe, LICENSE, THIRD_PARTY_NOTICES.md, the font licence,
// README.md, an example agent config, SHA256SUMS.txt and BUILD.txt.
//
//   node scripts/release.mjs [--out DIR] [--allow-dirty] [--no-build]
//
// The default folder is release/ronin-pocket-<version>-windows-x64 (git-ignored).
// The test server (pocket-testserver) is a development tool and is not part of a release.
import { createHash } from "node:crypto";
import { execFileSync, execSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const opt = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const version = JSON.parse(fs.readFileSync(path.join(ROOT, "package.json"), "utf8")).version;
const out = path.resolve(opt("--out") ?? path.join(ROOT, "release", `ronin-pocket-${version}-windows-x64`));
const git = (...a) => execFileSync("git", a, { cwd: ROOT, encoding: "utf8" }).trim();

if (process.platform !== "win32") {
  console.error("release.mjs assembles the Windows build; other platforms are not set up yet (see ROADMAP.md).");
  process.exit(2);
}
const dirty = git("status", "--porcelain");
if (dirty && !args.includes("--allow-dirty")) {
  console.error(`The working tree has uncommitted changes; a release is built from committed source only.\n${dirty}`);
  process.exit(1);
}
const commit = git("rev-parse", "HEAD");

const commands = ["npm run build:app", "cargo build --release -p pocket-agent"];
if (!args.includes("--no-build")) {
  for (const c of commands) {
    console.log(`\n== ${c}`);
    const r = spawnSync(c, { cwd: ROOT, stdio: "inherit", shell: true });
    if (r.status !== 0) {
      console.error(`${c} failed with ${r.status}`);
      process.exit(1);
    }
  }
}

fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(path.join(out, "licenses"), { recursive: true });
fs.mkdirSync(path.join(out, "examples"), { recursive: true });
const files = [
  ["target/release/ronin-pocket.exe", "ronin-pocket.exe"],
  ["target/release/pocket-agent.exe", "pocket-agent.exe"],
  ["LICENSE", "LICENSE"],
  ["THIRD_PARTY_NOTICES.md", "THIRD_PARTY_NOTICES.md"],
  ["README.md", "README.md"],
  ["node_modules/@fontsource/b612/LICENSE", "licenses/OFL-B612.txt"],
  ["examples/pocket-agent.example.toml", "examples/pocket-agent.example.toml"],
  ["examples/deploy-hook.sh", "examples/deploy-hook.sh"],
];
for (const [from, to] of files) fs.copyFileSync(path.join(ROOT, from), path.join(out, to));

// Fixed version queries only (no user input), run through the shell so npm.cmd is found on Windows.
const tool = (command) => {
  try {
    return execSync(command, { cwd: ROOT, encoding: "utf8" }).trim().split(/\r?\n/)[0];
  } catch {
    return "not found";
  }
};
const npmVersion = tool("npm -v");
// The command as typed, with the output folder relative to the repository (no local paths).
const shownArgs = args
  .map((a, i) => (args[i - 1] === "--out" ? path.relative(ROOT, out).replace(/\\/g, "/") : a))
  .map((a) => (/\s/.test(a) ? `"${a}"` : a));
const buildTxt = `Ronin Pocket ${version} - Windows x64 release folder

Built from commit: ${commit}${dirty ? " (with uncommitted changes)" : ""}
Built on: ${new Date().toISOString()}
Machine: ${os.type()} ${os.release()} ${os.arch()}
Toolchain: ${tool("rustc -V")}; ${tool("cargo -V")}; Node ${process.version}; npm ${npmVersion}

Commands (from the repository root):
  npm ci
  node scripts/release.mjs${shownArgs.length ? " " + shownArgs.join(" ") : ""}
which ran:
  ${args.includes("--no-build") ? "(nothing: --no-build, using the binaries already in target/release)" : commands.join("\n  ")}
and copied the files listed in SHA256SUMS.txt.

ronin-pocket.exe   the app (Tauri 2, WebView2). Not signed. Needs the Microsoft Edge WebView2
                   Runtime, which Windows 11 includes. Its data folder is %APPDATA%\\dev.roninlabs.pocket
                   unless RONIN_POCKET_DATA_DIR is set.
pocket-agent.exe   the server agent built for Windows, for trying it locally. Servers are expected to
                   run a Linux build (cargo build --release -p pocket-agent on the server), which has
                   not been built or tested from this repository yet.
The app has not been built for or run on Android or iOS.
`;
fs.writeFileSync(path.join(out, "BUILD.txt"), buildTxt);

const sums = [];
const walk = (dir) => {
  for (const e of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (e.name !== "SHA256SUMS.txt") sums.push(`${createHash("sha256").update(fs.readFileSync(p)).digest("hex")}  ${path.relative(out, p).replace(/\\/g, "/")}`);
  }
};
walk(out);
fs.writeFileSync(path.join(out, "SHA256SUMS.txt"), sums.join("\n") + "\n");
console.log(`\nrelease folder: ${out}\n${sums.join("\n")}`);

// Builds the Windows release from committed source and writes, into the output folder:
//   ronin-pocket-<version>-windows-x64.zip   ronin-pocket.exe, pocket-agent.exe, LICENSE,
//                                            THIRD_PARTY_NOTICES.md, README.md, BUILD.txt, the font
//                                            licence and the examples, in one top folder
//   BUILD.txt                                commit, date, toolchain and commands
//   SHA256SUMS.txt                           the hashes of the files above
//
//   node scripts/release.mjs [--out DIR] [--allow-dirty] [--no-build]
//
// The default output folder is release/ (git-ignored); the folder is emptied first. The files are
// staged in .scratch/release-stage, which is removed afterwards. scripts/smoke-release.mjs then
// starts the packaged app once from an unpacked copy and adds SMOKE-TEST.txt.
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
const NAME = `ronin-pocket-${version}-windows-x64`;
const out = path.resolve(opt("--out") ?? path.join(ROOT, "release"));
const STAGE_ROOT = path.join(ROOT, ".scratch", "release-stage");
const stage = path.join(STAGE_ROOT, NAME);
// Windows' own bsdtar writes zip files; Git Bash's tar does not.
const TAR = path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
const git = (...a) => execFileSync("git", a, { cwd: ROOT, encoding: "utf8" }).trim();

if (process.platform !== "win32") {
  console.error("release.mjs assembles the Windows build; other platforms are not set up yet (see ROADMAP.md).");
  process.exit(2);
}
// The output folder is emptied: never let that be the repository or a folder above it.
if (out === ROOT || ROOT.startsWith(out + path.sep) || fs.existsSync(path.join(out, ".git"))) {
  console.error(`refusing to empty ${out}: it is or contains this repository`);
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

fs.rmSync(STAGE_ROOT, { recursive: true, force: true });
fs.mkdirSync(path.join(stage, "licenses"), { recursive: true });
fs.mkdirSync(path.join(stage, "examples"), { recursive: true });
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
for (const [from, to] of files) fs.copyFileSync(path.join(ROOT, from), path.join(stage, to));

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
const zipName = `${NAME}.zip`;
const buildTxt = `Ronin Pocket ${version} - Windows x64 release

Built from commit: ${commit}${dirty ? " (with uncommitted changes)" : ""}
Built on: ${new Date().toISOString()}
Machine: ${os.type()} ${os.release()} ${os.arch()}
Toolchain: ${tool("rustc -V")}; ${tool("cargo -V")}; Node ${process.version}; npm ${npmVersion}

Commands (from the repository root):
  npm ci
  node scripts/release.mjs${shownArgs.length ? " " + shownArgs.join(" ") : ""}
which ran:
  ${args.includes("--no-build") ? "(nothing: --no-build, using the binaries already in target/release)" : commands.join("\n  ")}
  C:\\Windows\\System32\\tar.exe -a -c -f ${zipName} ${NAME}
and wrote SHA256SUMS.txt. The smoke test of the packaged app is a separate step:
  node scripts/smoke-release.mjs ${path.relative(ROOT, out).replace(/\\/g, "/")}
which adds SMOKE-TEST.txt.

${zipName} holds one folder, ${NAME}/:
ronin-pocket.exe   the app (Tauri 2, WebView2). Not signed, no installer: unpack and start it. Needs
                   the Microsoft Edge WebView2 Runtime, which Windows 11 includes. Its data folder is
                   %APPDATA%\\dev.roninlabs.pocket unless RONIN_POCKET_DATA_DIR is set.
pocket-agent.exe   the server agent built for Windows, for trying it locally. Servers are expected to
                   run a Linux build (cargo build --release -p pocket-agent on the server), which has
                   not been built or tested from this repository yet.
LICENSE, THIRD_PARTY_NOTICES.md, licenses/OFL-B612.txt (the bundled B612 fonts), README.md,
BUILD.txt (this file) and examples/ (an agent config and a deploy hook).
The app has not been built for or run on Android or iOS.
`;
fs.writeFileSync(path.join(stage, "BUILD.txt"), buildTxt);

fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
const zip = path.join(out, zipName);
execFileSync(TAR, ["-a", "-c", "-f", zip, "-C", STAGE_ROOT, NAME], { stdio: "inherit" });
fs.writeFileSync(path.join(out, "BUILD.txt"), buildTxt);
fs.rmSync(STAGE_ROOT, { recursive: true, force: true });

const sha256 = (p) => createHash("sha256").update(fs.readFileSync(p)).digest("hex");
const sums = [zipName, "BUILD.txt"].map((n) => `${sha256(path.join(out, n))}  ${n}`);
fs.writeFileSync(path.join(out, "SHA256SUMS.txt"), sums.join("\n") + "\n");
console.log(`\nrelease folder: ${out}\n${sums.join("\n")}`);
console.log(`\nzip contents:\n${execFileSync(TAR, ["-t", "-v", "-f", zip], { encoding: "utf8" })}`);

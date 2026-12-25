// Writes THIRD_PARTY_NOTICES.md from package metadata: package-lock.json for npm and
// `cargo metadata` (offline) for Rust crates. Licences are the SPDX expressions the packages
// declare; nothing is typed in by hand except the fonts and the runtime pieces that are not
// packages (WebView2, the shell tools a server provides).
//
//   node scripts/third-party.mjs
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const lock = JSON.parse(fs.readFileSync(path.join(ROOT, "package-lock.json"), "utf8"));
const table = (rows, cols) =>
  [`| ${cols.map((c) => c[0]).join(" | ")} |`, `| ${cols.map(() => "---").join(" | ")} |`, ...rows.map((r) => `| ${cols.map((c) => String(c[1](r)).replace(/\|/g, "\\|")).join(" | ")} |`)].join("\n");
const licenceSummary = (rows) => {
  const m = new Map();
  for (const r of rows) m.set(r.license, (m.get(r.license) ?? 0) + 1);
  return [...m]
    .sort((a, b) => b[1] - a[1])
    .map(([l, n]) => `${l} (${n})`)
    .join(", ");
};

// ------------------------------------------------------------------ npm
// Development dependencies whose files Vite copies into the app (the B612 fonts): they ship.
const BUNDLED_DEV = new Set(["@fontsource/b612", "@fontsource/b612-mono"]);
const BUNDLED = "bundled into the app";
const npmRows = Object.entries(lock.packages)
  .filter(([key]) => key)
  .map(([key, p]) => {
    const name = key.replace(/^.*node_modules\//, "");
    return {
      name,
      version: p.version,
      license: p.license ?? "not declared",
      use: BUNDLED_DEV.has(name) ? `${BUNDLED} (font files)` : p.dev ? (p.optional ? "dev tool (platform binary, optional)" : "dev tool") : BUNDLED,
    };
  })
  .sort((a, b) => {
    const ab = a.use.startsWith(BUNDLED), bb = b.use.startsWith(BUNDLED);
    return ab !== bb ? (ab ? -1 : 1) : a.use === b.use ? a.name.localeCompare(b.name) : a.use.localeCompare(b.use);
  });
const npmBundled = npmRows.filter((r) => r.use.startsWith(BUNDLED)).length;

// ------------------------------------------------------------------ cargo
function cargoMeta(platform) {
  return JSON.parse(
    execFileSync("cargo", ["metadata", "--format-version", "1", "--offline", "--filter-platform", platform, "--manifest-path", path.join(ROOT, "Cargo.toml")], {
      encoding: "utf8",
      maxBuffer: 256 * 1024 * 1024,
    }),
  );
}

/** Crates each workspace binary is built from, split into compiled-in, macro, build-only and test-only. */
function classify(meta) {
  const byId = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const members = new Set(meta.workspace_members);
  const memberId = (name) => meta.workspace_members.find((id) => byId.get(id)?.name === name);
  const isMacro = (id) => byId.get(id)?.targets.some((t) => t.kind.includes("proc-macro"));
  const walk = (start, kinds) => {
    const seen = new Set();
    const stack = [start];
    while (stack.length) {
      const id = stack.pop();
      for (const d of nodes.get(id)?.deps ?? []) {
        const ok = d.dep_kinds.some((k) => kinds.includes(k.kind ?? "normal"));
        if (ok && !seen.has(d.pkg)) {
          seen.add(d.pkg);
          // a proc-macro's own dependencies only run inside the compiler
          if (!isMacro(d.pkg)) stack.push(d.pkg);
        }
      }
    }
    return seen;
  };
  const runtimeOf = (name) => new Set([...walk(memberId(name), ["normal"])].filter((id) => !isMacro(id)));
  const app = runtimeOf("ronin-pocket");
  const agent = runtimeOf("pocket-agent");
  const testserver = runtimeOf("pocket-testserver");
  // everything needed to build or test any member
  const everything = new Set();
  for (const m of members) {
    for (const id of walk(m, ["normal", "build", "dev"])) everything.add(id);
    // macros and build scripts pull in their own normal deps
  }
  const grow = [...everything];
  while (grow.length) {
    const id = grow.pop();
    for (const d of nodes.get(id)?.deps ?? []) {
      if (!everything.has(d.pkg)) {
        everything.add(d.pkg);
        grow.push(d.pkg);
      }
    }
  }
  const devOnly = new Set();
  for (const m of members) for (const d of nodes.get(m)?.deps ?? []) if (d.dep_kinds.every((k) => k.kind === "dev")) devOnly.add(d.pkg);
  const rows = [...everything]
    .filter((id) => !members.has(id))
    .map((id) => byId.get(id))
    .filter(Boolean)
    .map((p) => {
      const into = [app.has(p.id) && "app", agent.has(p.id) && "agent", testserver.has(p.id) && "test server"].filter(Boolean);
      const use = into.length ? `compiled into: ${into.join(", ")}` : isMacro(p.id) ? "build time only (macro)" : "build or test time only";
      return { id: p.id, name: p.name, version: p.version, license: p.license ?? (p.license_file ? `see ${p.license_file}` : "not declared"), use, inApp: app.has(p.id), inAgent: agent.has(p.id) };
    })
    .sort((a, b) => {
      const rank = (r) => (r.use.startsWith("compiled into: app") ? 0 : r.use.startsWith("compiled into") ? 1 : r.use.includes("macro") ? 2 : 3);
      return rank(a) - rank(b) || a.name.localeCompare(b.name) || a.version.localeCompare(b.version);
    });
  return { rows, devOnly };
}

const win = classify(cargoMeta("x86_64-pc-windows-msvc"));
// The agent's Linux build (its real target). `cargo tree` resolves just that subgraph offline; full
// workspace metadata for Linux would need the Linux-only crates of the app's webview downloaded.
const linuxAgent = execFileSync("cargo", ["tree", "-p", "pocket-agent", "--target", "x86_64-unknown-linux-gnu", "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}|{l}", "--offline", "--manifest-path", path.join(ROOT, "Cargo.toml")], { encoding: "utf8" })
  .split(/\r?\n/)
  .filter((l) => l.includes("|") && !l.includes("(proc-macro)") && !/\(.*[\\/].*\)/.test(l.split("|")[0]))
  .map((l) => {
    const [pkg, license] = l.replace(/\s*\(\*\)\s*$/, "").split("|");
    const [name, v] = pkg.trim().split(" ");
    return { name, version: v.replace(/^v/, ""), license: license.trim() || "not declared" };
  });
const linuxAgentOnly = [...new Map(linuxAgent.map((r) => [`${r.name}@${r.version}`, r])).values()].filter((r) => !win.rows.some((w) => w.name === r.name && w.version === r.version && w.inAgent));
const crateRows = win.rows;
const n = (pred) => crateRows.filter(pred).length;

const lockVersion = (name) => lock.packages[`node_modules/${name}`]?.version ?? "?";
const md = `# Third-party notices

Ronin Pocket is licensed under Apache-2.0 (see LICENSE). It is built from, and ships, the work of
other projects listed below. The npm and Rust tables are generated by \`node scripts/third-party.mjs\`
from \`package-lock.json\` and \`cargo metadata\`; each licence is the SPDX expression the package
itself declares. Regenerate this file after changing dependencies.

## Fonts (bundled into the app)

| Font | Files | Licence | Source |
| --- | --- | --- | --- |
| B612 400 and 700 (Latin and Latin Extended subsets) | \`b612-*.woff2\` inside the app | SIL Open Font License 1.1 | npm \`@fontsource/b612\` ${lockVersion("@fontsource/b612")}, from the B612 project (Airbus, Intactile Design, ENAC; https://github.com/polarsys/b612) |
| B612 Mono 400 and 700 (Latin and Latin Extended subsets) | \`b612-mono-*.woff2\` inside the app | SIL Open Font License 1.1 | npm \`@fontsource/b612-mono\` ${lockVersion("@fontsource/b612-mono")}, same project |

Copyright 2012 The B612 Project Authors. The files are the unmodified Fontsource builds, embedded in
\`ronin-pocket.exe\` with the rest of the interface. The release folder carries the licence text as
\`licenses/OFL-B612.txt\` (the two packages ship the same text).

## Original assets

The application icon (\`assets/icon.svg\`, \`assets/icon-1024.png\`, \`src-tauri/icons/*\`) was drawn
for this project by \`scripts/make-icon.mjs\` and is covered by the project's Apache-2.0 licence. The
interface icons are SVG paths written for this project (\`src/lib/dom.ts\`). All test data (log lines,
deploy events, the test server's scripted outputs) is generated by this project's tests and scripts.

## Programs used at run time, not shipped

| Program | Licence | How Ronin Pocket uses it |
| --- | --- | --- |
| Microsoft Edge WebView2 Runtime | Microsoft software licence terms (part of Windows 11) | Renders the interface of the Windows build (Tauri's webview) |
| A server's own \`sh\`, \`cat\`, \`df\`, \`tail\`, \`systemctl\`, \`journalctl\` | Their own licences (GNU coreutils, systemd and so on) | Run on the user's server over SSH when no pocket-agent is installed; nothing is shipped to the server |

## npm packages

${npmRows.length} packages in \`package-lock.json\`: ${npmBundled} ${npmBundled === 1 ? "is" : "are"} bundled into the app's frontend (${npmRows.filter((r) => r.use.startsWith(BUNDLED)).map((r) => `\`${r.name}\``).join(", ")}), the rest are
development tools (build, type check, tests, the Tauri CLI, screenshot and test drivers) that are not
shipped. Platform binaries marked optional are only installed on the platform they are for.
Licences: ${licenceSummary(npmRows)}.

${table(npmRows, [
  ["Package", (r) => r.name],
  ["Version", (r) => r.version],
  ["Licence", (r) => r.license],
  ["Use", (r) => r.use],
])}

## Rust crates

${crateRows.length} crates in the Windows x64 build of the workspace. ${n((r) => r.inApp)} are compiled into
\`ronin-pocket.exe\` (the app), ${n((r) => r.inAgent)} into \`pocket-agent.exe\`; the test server
(\`pocket-testserver\`, a development tool that is not part of a release) is listed for completeness.
${n((r) => !r.use.startsWith("compiled"))} run only while building or testing (build scripts, code generators,
procedural macros, test-only dependencies). Licences: ${licenceSummary(crateRows)}.

${(() => {
  const mpl = crateRows.filter((r) => /MPL/.test(r.license));
  return mpl.length
    ? `The MPL-2.0 crates (${mpl.map((r) => r.name).join(", ")}) are used unmodified and their source is on crates.io; MPL-2.0
covers those files only and allows them inside a larger work under other terms.\n`
    : "";
})()}
${linuxAgentOnly.length ? `pocket-agent is meant for Linux servers. A Linux build adds ${linuxAgentOnly.length} crate(s) that the Windows build does not use: ${linuxAgentOnly.map((r) => `${r.name} ${r.version} (${r.license})`).join(", ")}. The Linux build has not been made or tested from this repository yet.\n` : "pocket-agent is meant for Linux servers; a Linux build uses no crates beyond the ones below (checked with `cargo metadata --filter-platform x86_64-unknown-linux-gnu`). The Linux build has not been made or tested from this repository yet.\n"}
${table(crateRows, [
  ["Crate", (r) => r.name],
  ["Version", (r) => r.version],
  ["Licence", (r) => r.license],
  ["Use", (r) => r.use],
])}
`;
fs.writeFileSync(path.join(ROOT, "THIRD_PARTY_NOTICES.md"), md);
console.log(`THIRD_PARTY_NOTICES.md: ${npmRows.length} npm packages, ${crateRows.length} crates (${n((r) => r.inApp)} in the app, ${n((r) => r.inAgent)} in the agent), ${linuxAgentOnly.length} Linux-only agent crates`);
const odd = crateRows.filter((r) => /not declared|see /.test(r.license));
if (odd.length) console.log("crates without an SPDX licence field:", odd.map((r) => `${r.name} ${r.version}: ${r.license}`).join("; "));
const oddNpm = npmRows.filter((r) => r.license === "not declared");
if (oddNpm.length) console.log("npm packages without a licence field:", oddNpm.map((r) => `${r.name} ${r.version}`).join("; "));

// Starts the test lab so you can try Ronin Pocket by hand without a real server:
// the scripted russh test server on 127.0.0.1:47262 and a pocket-agent (port 47261, reached through
// the test server). Nothing here is a real machine except the agent's readings of this computer.
//
//   node scripts/try-lab.mjs [--fresh] [--profile release|debug]
//
// Then, in Ronin Pocket:
//   1. VAULT: MAKE A KEY, press the copy button next to PUBLIC KEY, paste the key here, Enter.
//   2. SERVERS: + with host 127.0.0.1, port 47262, user demo, agent port 47261; CONNECT; compare
//      the fingerprint with the one printed here; KEYS MATCH - TRUST AND CONNECT; ENROL AGENT.
//   3. Record a deploy: node scripts/try-lab.mjs prints the exact `notify deploy` command.
// Ctrl+C or the end of input stops both programs. The lab keeps its keys in tests/.tmp/try
// (git-ignored); --fresh starts over with a new host key.
import readline from "node:readline";
import { makeLab, PORTS } from "../tests/e2e/lab.mjs";

const args = process.argv.slice(2);
const profile = args.includes("--profile") ? args[args.indexOf("--profile") + 1] : undefined;
const lab = makeLab("try", { fresh: args.includes("--fresh"), profile });

let stopping = false;
async function stop(code = 0) {
  if (stopping) return;
  stopping = true;
  console.log("\nstopping the test lab");
  await lab.stopAll();
  process.exit(code);
}
process.on("SIGINT", () => void stop(0));
process.on("SIGTERM", () => void stop(0));

try {
  await lab.startAgent();
  await lab.startSsh();
} catch (err) {
  console.error(String(err?.message ?? err));
  await stop(1);
}

console.log(`Ronin Pocket test lab (a scripted test server, not a real machine)

  SSH test server   127.0.0.1:${PORTS.ssh}   user: demo
  host key          ${lab.fingerprint()}
  pocket-agent      agent port ${PORTS.agent} (reached through the test server; it reads this computer)
  agent config      ${lab.agentConfig}

Record a deploy event:
  "${lab.agentBin}" notify deploy --config "${lab.agentConfig}" --project shop-api --version 1.0.0 --status succeeded --message "tried by hand"
Add a log line:
  append a line to ${lab.agentLog}

Paste a public key from Ronin Pocket (VAULT > SSH KEYS > copy button) and press Enter to let it log in.
Ctrl+C (or the end of input) stops the lab.`);

const rl = readline.createInterface({ input: process.stdin });
rl.on("line", (line) => {
  const key = line.trim();
  if (!key) return;
  if (!/^ssh-ed25519 [A-Za-z0-9+/=]+( [\x21-\x7e]{1,64})?$/.test(key)) {
    console.log("That is not an ssh-ed25519 public key line; nothing added.");
    return;
  }
  lab.authorize(key);
  console.log(`authorized: ${key.split(" ").slice(2).join(" ") || "(no comment)"}`);
});
// End of input (Ctrl+D, Ctrl+Z then Enter on Windows, or a closed pipe) also stops the lab.
rl.on("close", () => void stop(0));

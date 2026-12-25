# Examples

| File | What it is | Checked how |
| --- | --- | --- |
| `pocket-agent.example.toml` | A full agent config for a Linux server: four kinds of service check, two logs, two projects. | Parsed by the unit test `the_example_config_parses` in `crates/pocket-agent/src/config.rs` on every `cargo test`. |
| `deploy-hook.sh` | One line for a deploy script or CI job on the server: records `started`, `succeeded`, `failed` or `rolled_back` with the version, commit and a message. | Run with Git Bash's `sh` against a local pocket-agent on 127.0.0.1 on 2026-12-25: the event was recorded; with the agent stopped it was queued and recorded when the agent started again. Not run on Linux. |
| `pocket-agent.service` | A systemd unit that runs the agent as the SSH login user, with sandboxing options. | Not tested: the Linux build of the agent has not been made from this repository yet. |

## Setting up a server (Linux, by hand)

These steps follow from how the agent works; they have not been run on a Linux server from this
repository yet.

```sh
# 1. Build the agent on the server (stable Rust; built here with 1.100.1) and put it on PATH.
cargo build --release -p pocket-agent
sudo install -m 755 target/release/pocket-agent /usr/local/bin/pocket-agent

# 2. Config and token, owned by the user you log in with from Ronin Pocket (here: deploy).
sudo install -d -o deploy -g deploy /etc/ronin-pocket /var/lib/ronin-pocket
sudo -u deploy pocket-agent init --dir /etc/ronin-pocket --label "web-01"
sudo -u deploy cp examples/pocket-agent.example.toml /etc/ronin-pocket/agent.toml   # then edit it
sudo -u deploy pocket-agent check --config /etc/ronin-pocket/agent.toml

# 3. Run it.
sudo cp examples/pocket-agent.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now pocket-agent

# 4. Let the phone log in: add the public key from Ronin Pocket (VAULT > SSH KEYS > PUBLIC KEY)
#    to ~deploy/.ssh/authorized_keys.
```

Then add the server in Ronin Pocket with agent port 47261, connect, check the host-key fingerprint
against `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`, and press ENROL AGENT: the app runs
`pocket-agent token` over SSH and keeps the token in its vault.

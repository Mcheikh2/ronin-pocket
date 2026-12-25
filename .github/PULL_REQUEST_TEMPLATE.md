**What this changes and why**

**How it was tested**
- [ ] `npm test` passes (Rust, frontend unit, types, UI end-to-end on a release build)
- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` are clean
- [ ] New behaviour has a test (Rust unit, an end-to-end step or a frontend unit test), or the PR says why not
- [ ] Visible changes: screenshots re-taken with `npm run screenshots -- --profile release` and looked at

**Checklist**
- [ ] Tests only talk to servers they start on 127.0.0.1 in the project's port block
- [ ] Text from servers is bounded and passed through `make_visible`; no `innerHTML`
- [ ] Any new backend command is in `src-tauri/build.rs` and `src-tauri/capabilities/main.json` and validates its input
- [ ] Nothing weakens host-key pinning, the vault or the agent's loopback-and-token rule
- [ ] Docs updated where it matters (README, SECURITY.md, ARCHITECTURE.md, CHANGELOG.md)
- [ ] New dependencies are in THIRD_PARTY_NOTICES.md (`npm run notices`)

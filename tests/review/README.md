# Review checks

Scripts written during the independent review of 2026-12-25 and extended in the wave-3 pass
([VERIFICATION.md](../../VERIFICATION.md)).
They are not part of `npm test`; run them by hand from the repository root after
`npm run build:app` and `npm run build:tools`. Each one prints what it saw and exits non-zero when a
check fails. Everything runs on 127.0.0.1 with test data.

| Script | What it checks | Ports |
| --- | --- | --- |
| `hostile-agent.mjs [exe] [label] [png]` | A fake pocket-agent behind the scripted SSH test server sends control and bidirectional characters, an `<img onerror>` tag and a `../../etc/passwd` log name. Passes when the rendered page holds no raw control or bidirectional character, no element was created and the log name was dropped. | 47261, 47262, 47267 |
| `vault-cases.mjs [exe] [case] [png]` | The app started on nine damaged or crafted vault files (not a vault, newer format, cut header, 4 GiB KDF, extra bytes, weak KDF, random ciphertext, and since wave 3 the old KDF ceiling of 1 GiB/16 passes/8 lanes and the new one of 256 MiB/8/4). Passes when each is refused with a message, no unlock succeeds and the file is left untouched; prints the time of the unlock try and the app's peak memory for each. | 47267 |
| `agent-probe.mjs [pocket-agent]` | A real pocket-agent probed from outside: non-loopback config, missing, wrong and lower-case tokens (`bearer` gets 401 up to 0.1.0 and 200 from 0.1.1), traversal, a 9 KiB header, a 20 KB body, a chunked body, a client that never finishes, and the 33rd connection. Prints each answer. | 47264 |

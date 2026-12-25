# Accessibility

What was checked, how, and what was not. All checks ran on the Windows build in phone-sized windows;
nothing has been tried with a phone's screen reader (TalkBack or VoiceOver) because the app has not run
on a phone yet.

## Checked automatically (UI end-to-end test, every run)

`tests/e2e/ui-e2e.mjs` runs these checks on the real app through its WebView2:

| Check | Where | Rule |
| --- | --- | --- |
| axe-core 4.14.1, rule sets `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa` | server list and server detail at 390x844; at 412x915 the server list, a server detail, an unreachable server, deploys, logs, vault and the add-server form, then the server list, a server detail, deploys, logs and vault again in the day theme | zero violations, including colour contrast |
| Touch targets | the same screens | every visible button, link, input, select and textarea at least 44x44 px |
| No sideways scrolling | the same screens | nothing extends past the right edge |
| The page itself never scrolls | the same screens | only the main area scrolls; the tab bar sits on the bottom edge |
| Keyboard | server list | Tab reaches the DEPLOYS tab with a visible focus outline, and Enter opens it |
| Console | whole run | no errors in the page console |

The last results are in `tests/last-run.txt`.

## Built in

* **Colour is never the only signal.** Every lamp carries a word (OK, LOST, FAIL, CHANGED, STBY, a
  value or "- -"), deploys carry FAILED, STARTED, SUCCEEDED, and log levels keep their level word in the
  line besides the amber or red colour and edge bar.
* **Names for screen readers.** Server tiles are buttons whose name is the server name followed by a
  hidden summary of every lamp ("LINK connected, on. CPU 55%, normal. ..."); disk gauges have a hidden text equivalent; the
  host-key lamps and fingerprints are labelled images; on the lock screen a hidden status line says how
  many digits are in ("2 digits entered", checked by the UI test), never which, and the vault lamp
  announces WRONG PIN and waits.
* **Live regions.** The banner (NO LINK, OFFLINE) and toasts are `role="status"` with `aria-live="polite"`;
  the log pane is `role="log"`; warnings on the host-key screens are `role="alert"`.
* **State on controls.** Filter and source chips use `aria-pressed`; the current tab has
  `aria-current="page"`; the public-key toggle uses `aria-expanded`; the DEPLOYS badge reads "N unread".
* **Keyboard.** Every control is a native `button`, `input`, `select` or `textarea`; focus is drawn with a
  3 px outline in both themes. On the lock screen, digits, Backspace and Enter work from the keyboard.
* **Text size.** Body text is 16 px; nothing is set below 11 px; values on lamps and readouts are 18 to
  32 px.
* **Motion.** There are no animations or transitions.
* **Themes.** Night (default) and day, both checked for contrast by axe-core; "auto" follows the
  system setting.

## Not checked yet

* A real screen reader (NVDA on Windows, TalkBack on Android): the names and live regions above are set
  but have not been listened to.
* System font scaling beyond 100 % and the Windows high-contrast mode.
* Landscape orientation and tablet sizes.
* Pull to refresh has a button equivalent (REFRESH on the server list), so it is not the only way; the
  gesture itself was tested with a mouse drag, not a finger.

// Vault create and unlock: a keypad for a PIN of 6 or more digits, or a passphrase field for
// anything longer. The PIN never leaves the device; the vault key is derived from it with
// Argon2id on the Rust side.

import type { Ctx } from "../ctx.ts";
import { ApiError, api } from "../lib/api.ts";
import { h } from "../lib/dom.ts";

interface Local {
  entered: string;
  first: string | null;
  message: string;
  tone: "off" | "caution" | "warning" | "on";
  busy: boolean;
  passphrase: boolean;
  waitUntil: number;
}

const s: Local = { entered: "", first: null, message: "", tone: "off", busy: false, passphrase: false, waitUntil: 0 };
let countdown: number | undefined;
let rerender: () => void = () => undefined;

function reset(message = "", tone: Local["tone"] = "off"): void {
  s.entered = "";
  s.message = message;
  s.tone = tone;
}

function startCountdown(ms: number): void {
  s.waitUntil = Date.now() + ms;
  window.clearInterval(countdown);
  countdown = window.setInterval(() => {
    const left = s.waitUntil - Date.now();
    if (left <= 0) {
      window.clearInterval(countdown);
      s.message = "TRY AGAIN";
      s.tone = "off";
      rerender();
      return;
    }
    paint();
  }, 1000);
}

async function submit(ctx: Ctx): Promise<void> {
  const vault = ctx.store.status?.vault;
  if (s.busy || !s.entered) return;
  if (Date.now() < s.waitUntil) return;
  if (vault === "missing") {
    if (s.entered.length < 6) {
      reset("AT LEAST 6 DIGITS", "caution");
      rerender();
      return;
    }
    if (s.first === null) {
      s.first = s.entered;
      reset("REPEAT THE PIN");
      rerender();
      return;
    }
    if (s.first !== s.entered) {
      s.first = null;
      reset("PINS DIFFER - START AGAIN", "caution");
      rerender();
      return;
    }
  }
  s.busy = true;
  s.message = vault === "missing" ? "CREATING VAULT..." : "UNLOCKING...";
  s.tone = "off";
  rerender();
  try {
    ctx.store.status = vault === "missing" ? await api.create(s.entered) : await api.unlock(s.entered);
    s.first = null;
    reset();
    await ctx.reload();
    ctx.store.route = { tab: "servers", view: "list", id: null };
    ctx.render(true);
    void ctx.refreshAll(false);
  } catch (err) {
    const e = err instanceof ApiError ? err : new ApiError({ code: "internal", message: String(err) });
    if (e.code === "throttled" || (e.code === "wrong_pin" && e.waitMs > 0)) {
      reset(e.code === "throttled" ? "LOCKED OUT" : "WRONG PIN", "warning");
      startCountdown(e.waitMs);
    } else if (e.code === "wrong_pin") {
      reset(`WRONG PIN - ${e.attemptsLeft ?? 0} BEFORE A WAIT`, "caution");
    } else {
      reset(e.message.toUpperCase(), "warning");
    }
  } finally {
    s.busy = false;
    rerender();
  }
}

function press(ctx: Ctx, key: string): void {
  if (s.busy) return;
  if (key === "del") s.entered = s.entered.slice(0, -1);
  else if (key === "enter") {
    void submit(ctx);
    return;
  } else if (s.entered.length < 64) s.entered += key;
  if (s.tone === "caution" && s.entered.length === 1) {
    s.message = "";
    s.tone = "off";
  }
  paint();
}

let dotsEl: HTMLElement | null = null;
let countEl: HTMLElement | null = null;
let lampEl: HTMLElement | null = null;
let lampTextEl: HTMLElement | null = null;
let lampValue: () => [string, string] = () => ["", "off"];

/** Updates the PIN slots and the lamp in place, so the focused key keeps its focus. */
function paint(): void {
  if (dotsEl) {
    const slots = Math.max(6, s.entered.length);
    dotsEl.replaceChildren(...Array.from({ length: slots }, (_, i) => h("span", { class: i < s.entered.length ? "set" : "" }, i < s.entered.length ? "*" : "")));
  }
  if (countEl) {
    // Screen readers hear how many digits are in, never which.
    const n = s.entered.length;
    countEl.textContent = n === 0 ? "" : `${n} ${n === 1 ? "digit" : "digits"} entered`;
  }
  if (lampEl && lampTextEl) {
    const [text, tone] = lampValue();
    lampTextEl.textContent = text;
    lampEl.className = `lamp ${tone}`;
  }
}

let keysBound = false;

export function renderUnlock(ctx: Ctx): HTMLElement {
  rerender = () => ctx.render(true);
  if (!keysBound) {
    keysBound = true;
    document.addEventListener("keydown", (ev) => {
      if (ctx.store.status?.vault === "unlocked" || s.passphrase) return;
      if (/^[0-9]$/.test(ev.key)) press(ctx, ev.key);
      else if (ev.key === "Backspace") press(ctx, "del");
      else if (ev.key === "Enter") press(ctx, "enter");
      else return;
      ev.preventDefault();
    });
  }
  const status = ctx.store.status;
  const vault = status?.vault ?? "locked";
  if (vault === "unreadable") {
    return h(
      "div",
      { class: "unlock" },
      h("p", { class: "title" }, "RONIN POCKET"),
      h("div", { class: "lamp warning", role: "img", "aria-label": "Vault unreadable, warning" }, h("span", { class: "label" }, "VAULT"), h("span", { class: "value" }, "UNREADABLE")),
      h("p", {}, status?.detail ?? "The vault file cannot be read."),
      h("p", { class: "note" }, "The file was left untouched. Folder: ", h("code", {}, status?.data_dir ?? "")),
    );
  }
  const creating = vault === "missing";
  const waiting = Math.max(0, s.waitUntil - Date.now());
  lampValue = () => {
    const left = Math.max(0, s.waitUntil - Date.now());
    const text = s.message || (creating ? (s.first === null ? "CHOOSE A PIN" : "REPEAT THE PIN") : "LOCKED");
    return [left > 0 ? `${text} - WAIT ${Math.ceil(left / 1000)} S` : text, left > 0 ? "warning" : s.tone];
  };
  const [shown, lampTone] = lampValue();
  const dots = h("div", { class: "pin-dots", "aria-hidden": "true", "data-test": "pin-dots" });
  dotsEl = dots;
  const count = h("span", { class: "sr-only", role: "status", "aria-live": "polite", "data-test": "pin-count" });
  countEl = count;
  const disabled = s.busy || waiting > 0;
  const keypad = h(
    "div",
    { class: "keypad", role: "group", "aria-label": "PIN keypad" },
    ["1", "2", "3", "4", "5", "6", "7", "8", "9"].map((d) =>
      h("button", { class: "key", disabled, "data-key": d, on: { click: () => press(ctx, d) } }, d),
    ),
    h("button", { class: "key word", disabled, "aria-label": "Delete last digit", "data-key": "del", on: { click: () => press(ctx, "del") } }, "DEL"),
    h("button", { class: "key", disabled, "data-key": "0", on: { click: () => press(ctx, "0") } }, "0"),
    h(
      "button",
      { class: "key word enter", disabled, "aria-label": creating ? "Confirm PIN" : "Unlock", "data-key": "enter", on: { click: () => press(ctx, "enter") } },
      creating ? "OK" : "UNLOCK",
    ),
  );
  const passInput = h("input", {
    type: "password",
    id: "passphrase",
    autocomplete: "off",
    spellcheck: "false",
    "aria-label": creating ? "New passphrase, 6 to 64 characters" : "Passphrase",
    value: s.entered,
    disabled,
    on: {
      input: (ev: Event) => {
        s.entered = (ev.target as HTMLInputElement).value;
      },
      keydown: (ev: KeyboardEvent) => {
        if (ev.key === "Enter") void submit(ctx);
      },
    },
  });
  const pass = h(
    "div",
    {},
    h("label", { class: "field", for: "passphrase" }, creating ? (s.first === null ? "PASSPHRASE" : "REPEAT PASSPHRASE") : "PASSPHRASE"),
    passInput,
    h("button", { class: "btn primary block", disabled, "data-test": "pass-submit", on: { click: () => void submit(ctx) } }, creating ? "OK" : "UNLOCK"),
  );
  const view = h(
    "div",
    { class: "unlock" },
    h("p", { class: "title" }, "RONIN POCKET"),
    (lampEl = h(
      "div",
      { class: `lamp ${lampTone}`, role: "status", "aria-live": "polite", "data-test": "vault-lamp" },
      h("span", { class: "label" }, creating ? "NEW VAULT" : "VAULT"),
      (lampTextEl = h("span", { class: "value" }, shown)),
    )),
    s.passphrase ? pass : [dots, count, keypad],
    h(
      "button",
      {
        class: "btn block",
        "aria-pressed": s.passphrase ? "true" : "false",
        on: {
          click: () => {
            s.passphrase = !s.passphrase;
            s.entered = "";
            rerender();
            if (s.passphrase) document.getElementById("passphrase")?.focus();
          },
        },
      },
      s.passphrase ? "USE KEYPAD" : "USE PASSPHRASE",
    ),
    h(
      "p",
      { class: "note" },
      creating
        ? "Your keys, tokens and pinned host keys are kept in one encrypted file on this device. The PIN cannot be recovered: forgetting it means starting a new vault."
        : `Encrypted vault on this device. ${status && status.attempts_left < 5 ? `${status.attempts_left} tries before a wait.` : "Five tries, then a growing wait."}`,
    ),
  );
  if (status && status.wait_ms > 0 && s.waitUntil === 0) startCountdown(status.wait_ms);
  paint();
  return view;
}

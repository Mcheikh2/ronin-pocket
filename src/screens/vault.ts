// VAULT tab: lock, settings, SSH keys made on this device, pinned host keys, PIN change.

import type { Ctx } from "../ctx.ts";
import { ApiError, api } from "../lib/api.ts";
import { h, icon } from "../lib/dom.ts";
import { address } from "../lib/format.ts";
import type { Settings, Theme } from "../lib/types.ts";

const AUTO_LOCK = [1, 2, 5, 10, 15, 30, 60];
const REFRESH = [10, 15, 30, 60, 120, 300, 600];

function stepper(label: string, values: number[], current: number, unit: string, test: string, onChange: (v: number) => void): HTMLElement {
  const i = Math.max(0, values.indexOf(current));
  const out = h("output", { "aria-live": "polite", "data-test": `${test}-value` }, `${current} ${unit}`);
  return h(
    "div",
    { class: "setting", role: "group", "aria-label": label },
    h("div", { class: "name" }, label),
    h(
      "div",
      { class: "stepper" },
      h("button", { class: "btn step", "aria-label": `Less ${label.toLowerCase()}`, disabled: i === 0, "data-test": `${test}-down`, on: { click: () => onChange(values[i - 1]) } }, "\u2212"),
      out,
      h("button", { class: "btn step", "aria-label": `More ${label.toLowerCase()}`, disabled: i === values.length - 1, "data-test": `${test}-up`, on: { click: () => onChange(values[i + 1]) } }, "+"),
    ),
  );
}

export function renderVault(ctx: Ctx): HTMLElement {
  const o = ctx.store.overview;
  if (!o) return h("p", {}, "Locked.");
  const save = async (next: Partial<Settings>) => {
    try {
      const settings = await api.saveSettings({ ...o.settings, ...next });
      o.settings = settings;
      document.documentElement.dataset.theme =
        settings.theme === "night" || (settings.theme === "auto" && !window.matchMedia("(prefers-color-scheme: light)").matches) ? "night" : "day";
      ctx.render(true);
    } catch (err) {
      if (err instanceof ApiError) ctx.toast(err.message, "red");
    }
  };
  const themes: [Theme, string][] = [
    ["auto", "AUTO"],
    ["night", "NIGHT"],
    ["day", "DAY"],
  ];
  const keyLabel = h("input", { id: "k-label", value: "phone", maxlength: 40, autocomplete: "off" });
  const keyError = h("p", { class: "form-error", role: "alert" });
  const oldPin = h("input", { id: "p-old", type: "password", autocomplete: "off", inputmode: "numeric" });
  const newPin = h("input", { id: "p-new", type: "password", autocomplete: "off", inputmode: "numeric" });
  const newPin2 = h("input", { id: "p-new2", type: "password", autocomplete: "off", inputmode: "numeric" });
  const pinMsg = h("p", { class: "form-error", role: "alert" });
  const shown = new Set<string>();
  const keyList = h("ul", { class: "list", "data-test": "keys" });
  const paintKeys = () => {
    keyList.replaceChildren(
      ...o.keys.map((k) => {
        let confirm = false;
        const del: HTMLButtonElement = h(
          "button",
          {
            class: "btn danger",
            disabled: k.used_by.length > 0,
            "aria-label": `Delete key ${k.label}`,
            on: {
              click: async () => {
                if (!confirm) {
                  confirm = true;
                  del.textContent = "AGAIN";
                  return;
                }
                try {
                  await api.deleteKey(k.id);
                  await ctx.reload();
                  ctx.render(true);
                } catch (err) {
                  if (err instanceof ApiError) ctx.toast(err.message, "red");
                }
              },
            },
          },
          "DELETE",
        );
        return h(
          "li",
          { class: "item", "data-key-label": k.label },
          h(
            "div",
            { class: "main" },
            h("div", { class: "title" }, `${k.label} - ${k.algorithm}`),
            h("div", { class: "meta" }, k.fingerprint),
            h("div", { class: "meta" }, k.used_by.length ? `used by ${k.used_by.join(", ")}` : "not used by a server"),
            shown.has(k.id) ? h("code", { class: "code", "data-test": "pubkey" }, k.public_openssh) : null,
            h(
              "div",
              { class: "row" },
              h(
                "button",
                {
                  class: "btn",
                  "aria-expanded": shown.has(k.id) ? "true" : "false",
                  "data-test": "show-pubkey",
                  on: {
                    click: () => {
                      if (shown.has(k.id)) shown.delete(k.id);
                      else shown.add(k.id);
                      paintKeys();
                    },
                  },
                },
                shown.has(k.id) ? "HIDE PUBLIC KEY" : "PUBLIC KEY",
              ),
              h(
                "button",
                {
                  class: "btn",
                  "aria-label": `Copy the public key of ${k.label}`,
                  on: {
                    click: async () => {
                      try {
                        await navigator.clipboard.writeText(k.public_openssh);
                        ctx.toast("PUBLIC KEY COPIED");
                      } catch {
                        shown.add(k.id);
                        paintKeys();
                        ctx.toast("COPY NOT ALLOWED HERE - SELECT THE KEY TEXT INSTEAD");
                      }
                    },
                  },
                },
                icon("copy"),
              ),
              del,
            ),
          ),
        );
      }),
    );
  };
  paintKeys();
  return h(
    "section",
    { "aria-labelledby": "vault-h", "data-test": "vault-screen" },
    h("h2", { id: "vault-h" }, "VAULT"),
    h(
      "div",
      { class: "panel" },
      h("div", { class: "lamp on", role: "img", "aria-label": "Vault unlocked" }, h("span", { class: "label" }, "VAULT"), h("span", { class: "value" }, "UNLOCKED")),
      h("p", { class: "note" }, `Keys, agent tokens and pinned host keys in one file, sealed with XChaCha20-Poly1305 under a key from your PIN (${o.kdf}).`),
      h(
        "button",
        {
          class: "btn primary block",
          "data-test": "lock-now",
          on: {
            click: async () => {
              ctx.store.status = await api.lock();
              ctx.store.overview = null;
              ctx.render(true);
            },
          },
        },
        icon("lock"),
        "LOCK NOW",
      ),
    ),
    h(
      "div",
      { class: "panel" },
      h("h3", {}, "SETTINGS"),
      stepper("AUTO-LOCK", AUTO_LOCK, o.settings.auto_lock_minutes, "MIN", "autolock", (v) => void save({ auto_lock_minutes: v })),
      stepper("REFRESH EVERY", REFRESH, o.settings.refresh_seconds, "S", "refresh", (v) => void save({ refresh_seconds: v })),
      h(
        "div",
        { class: "setting", role: "group", "aria-label": "Theme" },
        h("div", { class: "name" }, "THEME"),
        h(
          "div",
          { class: "segmented" },
          themes.map(([t, label]) =>
            h("button", { class: "chip", "aria-pressed": o.settings.theme === t ? "true" : "false", "data-theme-choice": t, on: { click: () => void save({ theme: t }) } }, label),
          ),
        ),
      ),
    ),
    h(
      "div",
      { class: "panel" },
      h("h3", {}, "SSH KEYS"),
      h("p", { class: "note" }, "Made on this device (ed25519). Only the public half is ever shown or copied."),
      keyList,
      h("label", { class: "field", for: "k-label" }, "NEW KEY LABEL", keyLabel),
      keyError,
      h(
        "button",
        {
          class: "btn block",
          "data-test": "generate-key",
          on: {
            click: async () => {
              keyError.textContent = "";
              try {
                const k = await api.generateKey(keyLabel.value.trim());
                await ctx.reload();
                ctx.toast(`KEY ${k.label} MADE - ADD ITS PUBLIC KEY TO THE SERVER`);
                ctx.render(true);
              } catch (err) {
                keyError.textContent = err instanceof ApiError ? err.message : String(err);
              }
            },
          },
        },
        "MAKE A KEY",
      ),
    ),
    h(
      "div",
      { class: "panel" },
      h("h3", {}, "PINNED HOST KEYS"),
      o.pins.length === 0
        ? h("p", { class: "note" }, "None yet. A host key is pinned when you confirm it at the first connection.")
        : h(
            "ul",
            { class: "list", "data-test": "pins" },
            o.pins.map((p) =>
              h(
                "li",
                { class: "item" },
                h(
                  "div",
                  { class: "main" },
                  h("div", { class: "title" }, address(p.host, p.port)),
                  h("div", { class: "meta" }, p.fingerprint),
                  h("div", { class: "meta" }, `${p.algorithm} - pinned ${new Date(p.pinned_at).toISOString().slice(0, 10)}`),
                ),
              ),
            ),
          ),
    ),
    h(
      "div",
      { class: "panel" },
      h("h3", {}, "CHANGE PIN"),
      h("label", { class: "field", for: "p-old" }, "CURRENT PIN", oldPin),
      h("label", { class: "field", for: "p-new" }, "NEW PIN", newPin),
      h("label", { class: "field", for: "p-new2" }, "REPEAT NEW PIN", newPin2),
      pinMsg,
      h(
        "button",
        {
          class: "btn block",
          "data-test": "change-pin",
          on: {
            click: async () => {
              pinMsg.textContent = "";
              if (newPin.value !== newPin2.value) {
                pinMsg.textContent = "The new PINs differ.";
                return;
              }
              try {
                await api.changePin(oldPin.value, newPin.value);
                oldPin.value = newPin.value = newPin2.value = "";
                ctx.toast("PIN CHANGED", "green");
              } catch (err) {
                pinMsg.textContent = err instanceof ApiError ? err.message : String(err);
              }
            },
          },
        },
        "CHANGE PIN",
      ),
    ),
    h(
      "div",
      { class: "panel" },
      h("h3", {}, "ABOUT"),
      h(
        "dl",
        { class: "kv" },
        h("dt", {}, "VERSION"),
        h("dd", {}, ctx.store.status?.version ?? ""),
        h("dt", {}, "LICENCE"),
        h("dd", {}, "Apache-2.0"),
        h("dt", {}, "DATA"),
        h("dd", { class: "mono" }, ctx.store.status?.data_dir ?? ""),
      ),
      h("p", { class: "note" }, "Fonts: B612 and B612 Mono (SIL Open Font License 1.1). THIRD_PARTY_NOTICES.md lists all bundled software."),
    ),
  );
}

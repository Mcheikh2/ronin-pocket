// DEPLOYS tab: deploy events recorded on servers with `pocket-agent notify deploy`, newest first.
// They arrive with each refresh while the app is open; phone push notifications are not part of
// this version.

import type { Ctx } from "../ctx.ts";
import { ApiError, api } from "../lib/api.ts";
import { h } from "../lib/dom.ts";
import { ago, clock, shortCommit } from "../lib/format.ts";
import { DEPLOY_CAP, cap } from "./servers.ts";

export function renderDeploys(ctx: Ctx): HTMLElement {
  const feed = ctx.store.feed;
  const now = Date.now();
  const seconds = ctx.store.overview?.settings.refresh_seconds ?? 30;
  return h(
    "section",
    { "aria-labelledby": "dep-h", "data-test": "deploys-screen" },
    h(
      "div",
      { class: "section-head" },
      h("h2", { id: "dep-h" }, `DEPLOYS${feed.unread ? ` - ${feed.unread} NEW` : ""}`),
      h(
        "button",
        {
          class: "btn",
          disabled: feed.unread === 0,
          "data-test": "mark-read",
          on: {
            click: async () => {
              try {
                ctx.store.feed = await api.markSeen();
                ctx.render(true);
              } catch (err) {
                if (err instanceof ApiError) ctx.toast(err.message, "red");
              }
            },
          },
        },
        "MARK READ",
      ),
    ),
    feed.items.length === 0
      ? h(
          "div",
          { class: "empty" },
          h("p", {}, h("strong", {}, "NO DEPLOY EVENTS")),
          h("p", { class: "note" }, "Servers with an enrolled pocket-agent report deploys recorded on them, for example from a CI step:"),
          h("code", { class: "code" }, "pocket-agent notify deploy --project api --version 1.4.2 --status succeeded --commit $GIT_SHA"),
        )
      : h(
          "ul",
          { class: "list", "data-test": "deploy-list" },
          feed.items.map((i) => {
            const e = i.event;
            const [text, lvl] = DEPLOY_CAP[e.status];
            return h(
              "li",
              {
                class: `event${i.unread ? " unread" : ""}`,
                "data-status": e.status,
                "data-project": e.project,
                "aria-label": `${i.unread ? "New. " : ""}${e.project} ${e.version} ${text.toLowerCase()} on ${i.server_name}, ${e.environment}, ${ago(e.at, now)} ago`,
              },
              cap(text, lvl),
              h("div", { class: "what", "aria-hidden": "true" }, `${e.project} ${e.version}`, i.unread ? h("span", { class: "new-tag" }, "NEW") : null),
              e.message ? h("div", { class: "msg", "aria-hidden": "true" }, e.message) : null,
              h(
                "div",
                { class: "meta", "aria-hidden": "true" },
                `${i.server_name} - ${e.environment} - ${clock(e.at)} (${ago(e.at, now)})${e.commit ? ` - ${shortCommit(e.commit)}` : ""}${e.actor ? ` - ${e.actor}` : ""}`,
              ),
            );
          }),
        ),
    h("p", { class: "note" }, `Checked every ${seconds} s while the app is open. Phone push notifications are not part of this version.`),
  );
}

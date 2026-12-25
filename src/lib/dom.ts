// A small DOM builder. Text always goes in through textContent and attributes through
// setAttribute, so nothing a server sends (host names, log lines, deploy messages) is ever parsed
// as HTML. There is no innerHTML anywhere in the app.

type Child = Node | string | number | null | undefined | false | Child[];

export interface Attrs {
  class?: string;
  text?: string;
  on?: Partial<{ [K in keyof HTMLElementEventMap]: (ev: HTMLElementEventMap[K]) => void }>;
  [attr: string]: unknown;
}

function append(parent: Node, child: Child): void {
  if (child === null || child === undefined || child === false) return;
  if (Array.isArray(child)) {
    for (const c of child) append(parent, c);
    return;
  }
  parent.appendChild(typeof child === "string" || typeof child === "number" ? document.createTextNode(String(child)) : child);
}

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, attrs: Attrs = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === undefined || value === null || value === false) continue;
    if (key === "class") el.className = String(value);
    else if (key === "text") el.textContent = String(value);
    else if (key === "on") {
      for (const [name, fn] of Object.entries(value as Record<string, EventListener>)) el.addEventListener(name, fn);
    } else if (key === "value" && (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement)) {
      el.value = String(value);
    } else if (value === true) el.setAttribute(key, "");
    else el.setAttribute(key, String(value));
  }
  for (const c of children) append(el, c);
  return el;
}

const SVG_NS = "http://www.w3.org/2000/svg";

export function svg(tag: string, attrs: Record<string, string | number> = {}, ...children: SVGElement[]): SVGElement {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  for (const c of children) el.appendChild(c);
  return el;
}

export function clear(el: Element): void {
  while (el.firstChild) el.removeChild(el.firstChild);
}

/** Replaces the children of `el`. */
export function mount(el: Element, ...children: Child[]): void {
  clear(el);
  for (const c of children) append(el, c);
}

/** Simple line icons drawn with SVG paths (no icon font, no emoji). */
export function icon(name: "servers" | "deploys" | "logs" | "vault" | "refresh" | "back" | "plus" | "lock" | "copy", label?: string): SVGElement {
  const paths: Record<string, string[]> = {
    servers: ["M3 4h18v6H3z", "M3 14h18v6H3z", "M6 7h2", "M6 17h2"],
    deploys: ["M12 3v12", "M7 10l5 5 5-5", "M4 20h16"],
    logs: ["M4 5h16", "M4 10h16", "M4 15h10", "M4 20h12"],
    vault: ["M5 10h14v11H5z", "M8 10V7a4 4 0 0 1 8 0v3", "M12 14v3"],
    refresh: ["M20 12a8 8 0 1 1-2.3-5.7", "M20 4v5h-5"],
    back: ["M15 5l-7 7 7 7"],
    plus: ["M12 5v14", "M5 12h14"],
    lock: ["M6 11h12v9H6z", "M9 11V8a3 3 0 0 1 6 0v3"],
    copy: ["M8 8h11v12H8z", "M5 16V4h11"],
  };
  const el = svg("svg", { viewBox: "0 0 24 24", width: 24, height: 24, fill: "none", stroke: "currentColor", "stroke-width": 2, "stroke-linecap": "square" });
  for (const d of paths[name]) el.appendChild(svg("path", { d }));
  if (label) {
    el.setAttribute("role", "img");
    el.setAttribute("aria-label", label);
  } else {
    el.setAttribute("aria-hidden", "true");
  }
  return el;
}

// LT Macbook 8.1 window: theme, components table, details panel and the
// check / progress / results dialogs. Everything that changes the system goes
// through `pkexec ltmb` in src/main.rs; this page only calls the commands
// registered there.

import { S } from "./strings.js";

const tauri = window.__TAURI__;
const invoke = tauri ? tauri.core.invoke : async () => null;

// ---- Small DOM helper ------------------------------------------------------

/** Create an element: el("td", {class: "x"}, child, "text", ...). */
function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === false || value == null) continue;
    if (key === "class") node.className = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat()) {
    if (child != null && child !== false) node.append(child);
  }
  return node;
}

const icon = (name, size = "") => el("span", { class: `icon ${size} i-${name}`, "aria-hidden": "true" });

const STATUS = {
  ok: { word: S.ok, icon: "circle-check" },
  warning: { word: S.warning, icon: "triangle-alert" },
  error: { word: S.error, icon: "circle-alert" },
};

/** Status always as icon plus word, with the reason as tooltip (design guide 6.7). */
function statusBadge(status, reason) {
  const s = STATUS[status];
  return el("span", { class: `status ${status}`, title: reason || null }, icon(s.icon), s.word);
}

/** Turn `code` spans in messages into <code> without using innerHTML. */
function richText(text) {
  return text.split("`").map((part, i) => (i % 2 ? el("code", {}, part) : part));
}

// Static labels in index.html come from strings.js too.
for (const node of document.querySelectorAll("[data-s]")) node.textContent = S[node.dataset.s];
for (const node of document.querySelectorAll("[data-s-title]")) node.title = S[node.dataset.sTitle];
for (const node of document.querySelectorAll("[data-s-label]")) node.setAttribute("aria-label", S[node.dataset.sLabel]);

// ---- Theme (design guide section 4) ----------------------------------------
// With no saved choice the window follows the desktop. The button saves a
// choice; choosing the desktop's current theme clears it. A desktop theme
// change clears the choice, so nobody is stuck in the old theme.

let desktopTheme = "light";
let savedChoice = null;

function applyTheme() {
  const theme = savedChoice || desktopTheme;
  document.documentElement.dataset.theme = theme;
  const next = theme === "dark" ? "light" : "dark";
  document.getElementById("theme-icon").className = `icon ${theme === "dark" ? "i-sun" : "i-moon"}`;
  const button = document.getElementById("theme-button");
  button.title = S.themeTip(next, savedChoice, desktopTheme);
  button.setAttribute("aria-label", S.switchTheme(next));
}

async function initTheme() {
  if (tauri) {
    const win = tauri.window.getCurrentWindow();
    desktopTheme = (await win.theme()) || "light";
    win.onThemeChanged(({ payload }) => {
      desktopTheme = payload;
      savedChoice = null;
      invoke("set_theme_choice", { theme: null });
      applyTheme();
    });
  } else {
    // Opened in a normal browser for layout work.
    desktopTheme = window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  savedChoice = await invoke("get_theme_choice");
  applyTheme();

  document.getElementById("theme-button").addEventListener("click", async () => {
    const next = (savedChoice || desktopTheme) === "dark" ? "light" : "dark";
    savedChoice = next === desktopTheme ? null : next;
    await invoke("set_theme_choice", { theme: savedChoice });
    applyTheme();
  });
}

document.getElementById("help-button").addEventListener("click", () => invoke("open_help"));

// ---- Components ------------------------------------------------------------
// State owned by this page: the last overview, the selected row and the picked rows.

let overview = null;
let selectedId = null;
const picked = new Set();
let removeNames = false; // Advanced options: uninstall also removes added names
const choices = {}; // component id -> value picked in its choice (CPU limit)

function renderComponents() {
  const host = document.getElementById("components");
  host.replaceChildren();

  if (!overview.supported) {
    const problems = overview.preflight.filter((f) => f.status === "error");
    host.append(
      el("div", { class: "empty" },
        icon("circle-alert", "icon-32"),
        el("strong", {}, S.notSupported),
        ...problems.map((f) => el("span", { class: "muted" }, richText(f.message))),
      ),
    );
    return;
  }

  const rows = overview.components.map((c) =>
    el("tr", {
        class: c.id === selectedId ? "selected" : null,
        tabindex: "0",
        "aria-selected": c.id === selectedId ? "true" : "false",
        "data-id": c.id,
        onclick: () => selectRow(c.id),
        onkeydown: (e) => rowKey(e, c.id),
      },
      el("td", { class: "check" },
        el("input", {
          type: "checkbox",
          "aria-label": S.pick(c.name),
          checked: picked.has(c.id),
          disabled: !c.installable,
          title: c.installable ? null : S.checkOnly,
          onclick: (e) => e.stopPropagation(),
          onchange: (e) => {
            if (e.target.checked) picked.add(c.id); else picked.delete(c.id);
            renderFooter();
          },
        }),
      ),
      el("td", { class: "nowrap" }, el("span", { class: "component-name" }, icon(c.icon), c.name)),
      el("td", { class: "nowrap" }, statusBadge(c.status, c.summary)),
      el("td", { class: "reason ellipsis", title: c.summary }, richText(c.summary)),
      el("td", { class: "action" }, rowAction(c)),
    ),
  );

  const installable = overview.components.filter((c) => c.installable);
  const all = installable.length > 0 && installable.every((c) => picked.has(c.id));
  host.append(
    el("table", { class: "components" },
      el("thead", {}, el("tr", {},
        el("th", { class: "check" },
          el("input", {
            type: "checkbox",
            "aria-label": S.pickAll,
            title: S.pickAll,
            checked: all,
            disabled: !installable.length,
            onchange: (e) => {
              for (const c of installable) if (e.target.checked) picked.add(c.id); else picked.delete(c.id);
              renderComponents();
              renderFooter();
            },
          }),
        ),
        el("th", {}, S.colComponent), el("th", {}, S.colStatus), el("th", {}, S.colDetails),
        el("th", { class: "action" }, el("span", { class: "visually-hidden" }, S.colAction)),
      )),
      el("tbody", {}, rows),
    ),
  );
}

/** The row's own button: Install, Repair or Apply; "Installed" when nothing is left to do. */
function rowAction(c) {
  if (!c.installable) return el("span", { class: "muted", title: S.checkOnly }, S.checkOnlyShort);
  const choiceChanged = c.choice && c.installed && chosen(c) !== c.choice.current;
  // Working already: the Status column says so, so only a quiet word here and
  // no Install button (it would only answer "already in place").
  if (c.status === "ok" && !choiceChanged && (c.installed || !c.optional)) {
    return c.installed
      ? el("span", { class: "muted" }, S.rowInstalled)
      : el("span", { class: "muted", title: S.rowInPlaceTip }, S.rowInPlace);
  }
  const label = choiceChanged ? S.rowApply : c.installed ? S.rowRepair : S.rowInstall;
  return el("button", {
      type: "button",
      class: c.installed ? "small" : "small primary",
      title: S.rowTip(label, c.name),
      onclick: (e) => {
        e.stopPropagation();
        startChange([c.id], "install");
      },
      onkeydown: (e) => e.stopPropagation(),
    },
    icon("download", "icon-14"), label);
}

/** Select a row and keep the focus on it after the table is redrawn. */
function selectRow(id) {
  selectedId = id;
  render();
  const row = document.querySelector(`#components tr[data-id="${id}"]`);
  if (row) row.focus();
}

/** Keyboard in the components table: Up and Down move, Space picks, Enter selects. */
function rowKey(e, id) {
  const ids = overview.components.map((c) => c.id);
  const i = ids.indexOf(id);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const next = ids[Math.min(ids.length - 1, Math.max(0, i + (e.key === "ArrowDown" ? 1 : -1)))];
    selectRow(next);
  } else if (e.key === " " && e.target === e.currentTarget) {
    e.preventDefault();
    const comp = overview.components.find((c) => c.id === id);
    if (!comp.installable) return;
    if (picked.has(id)) picked.delete(id); else picked.add(id);
    selectRow(id);
  } else if (e.key === "Enter" && e.target === e.currentTarget) {
    e.preventDefault();
    selectRow(id);
  }
}

function renderDetails() {
  const host = document.getElementById("details");
  host.replaceChildren();
  host.classList.add("details");
  const c = overview && overview.components.find((x) => x.id === selectedId);
  if (!c) {
    host.append(el("h2", { class: "section-header" }, S.detailsLabel),
      el("p", { class: "muted" }, S.selectComponent));
    return;
  }

  const banners = c.notes.map((f) =>
    el("div", { class: `banner ${f.status}` }, statusBadge(f.status, f.message), el("span", {}, richText(f.message))),
  );

  host.append(...[
    el("div", { class: "details-title" }, icon(c.icon, "icon-20"), c.name),
    el("p", { class: "muted" }, c.description),
    ...banners,
    c.choice && renderChoice(c),
    el("div", { class: "block" },
      el("h2", { class: "section-header" }, c.updates_label),
      el("div", { class: "line" }, statusBadge(c.updates.status), el("span", {}, richText(c.updates.message))),
    ),
    c.rows.length > 0 && el("div", { class: "block" },
      el("h2", { class: "section-header" }, c.rows_label),
      // A list, not a table: the side panel is narrow (label and status on one
      // line, the reason below).
      el("ul", { class: "check-list", "aria-label": c.rows_label }, c.rows.map((r) =>
        el("li", {},
          el("div", { class: "check-head" },
            el("span", { class: "check-label" }, r.label),
            statusBadge(r.status, r.reason),
          ),
          el("div", { class: "muted" }, richText(r.reason)),
        ),
      )),
    ),
    c.remove_names_option && renderRemoveNames(),
  ].filter(Boolean));
  if (c.installed && c.installable) {
    host.append(el("div", { class: "actions" },
      el("button", {
          type: "button",
          title: S.uninstallTip,
          onclick: () => startChange([c.id], "uninstall"),
        },
        icon("trash-2"), S.uninstall),
    ));
  }
}

/** A setting picked before installing (CPU limit). Changing it picks the row. */
function renderChoice(c) {
  const value = chosen(c);
  const select = el("select", {
      id: `choice-${c.id}`,
      onchange: (e) => {
        choices[c.id] = Number(e.target.value);
        renderComponents();
        renderFooter();
      },
    },
    c.choice.options.map((o) => el("option", { value: String(o.value), selected: o.value === value }, o.label)),
  );
  const note = c.installed && value !== c.choice.current
    ? el("span", { class: "muted" }, S.choiceChanged(c.choice.current, c.choice.unit))
    : null;
  return el("div", { class: "block" },
    el("div", { class: "field" },
      el("label", { for: `choice-${c.id}` }, c.choice.label),
      select,
      note,
    ),
  );
}

/** Keyboard: Advanced options, closed, with a summary of the choice. */
function renderRemoveNames() {
  const adv = el("details", { class: "advanced" },
    el("summary", {},
      icon("chevron-right", "icon-14 chevron"),
      el("h2", { class: "section-header" }, S.advancedOptions),
      el("span", { class: "summary-text" }, removeNames ? S.removesNames : S.keepsNames),
    ),
    el("label", {},
      el("input", { type: "checkbox", id: "remove-names", checked: removeNames }),
      S.removeNamesOption,
    ),
  );
  adv.addEventListener("toggle", () => {
    adv.querySelector(".chevron").className =
      `icon icon-14 chevron ${adv.open ? "i-chevron-down" : "i-chevron-right"}`;
  });
  adv.querySelector("#remove-names").addEventListener("change", (e) => {
    removeNames = e.target.checked;
    adv.querySelector(".summary-text").textContent = removeNames ? S.removesNames : S.keepsNames;
  });
  return adv;
}

/** The value picked for a component's choice, or the one in place now. */
function chosen(c) {
  return c.choice ? (choices[c.id] ?? c.choice.current) : null;
}

function renderFooter() {
  const summary = document.getElementById("summary");
  const primary = document.getElementById("primary");
  const label = document.getElementById("primary-label");
  if (!overview || !overview.supported) {
    summary.textContent = overview ? S.nothingHere : "";
    primary.disabled = true;
    return;
  }
  const comps = overview.components;
  const attention = comps.filter((c) => c.status !== "ok").length;
  summary.textContent = attention
    ? S.summaryAttention(comps.length, attention)
    : S.summaryOk(comps.length);

  // The footer button installs only the picked components; each row has its own button.
  const n = picked.size;
  label.textContent = S.installSelected(n);
  primary.disabled = n === 0;
  primary.title = n ? S.installTip : S.pickFirst;
}

function render() {
  renderComponents();
  renderDetails();
  renderFooter();
}

async function loadOverview() {
  try {
    overview = await invoke("overview");
    if (!overview) {
      document.getElementById("summary").textContent = S.notInApp;
      return;
    }
    if (!selectedId && overview.components.length) selectedId = overview.components[0].id;
    // Nothing is picked until the user picks it: the footer installs only the picked rows.
    picked.clear();
    for (const k of Object.keys(choices)) delete choices[k];
    render();
  } catch (e) {
    document.getElementById("summary").textContent = S.checkFailed(e);
  }
}

document.getElementById("recheck").addEventListener("click", loadOverview);
document.getElementById("primary").addEventListener("click", () => startChange([...picked], "install"));
document.getElementById("log-button").addEventListener("click", () => lastRun && showResults(lastRun));

// ---- Check before acting, progress, results (design guide 6.9) -------------

const dialog = document.getElementById("dialog");
let running = false;
let lastRun = null;

// Esc closes the dialog, except while work is running.
dialog.addEventListener("cancel", (e) => { if (running) e.preventDefault(); });

/** The CPU limit to pass to ltmb, or null for components without a choice. */
function mhzFor(id) {
  const c = overview.components.find((x) => x.id === id);
  return c && c.choice ? chosen(c) : null;
}

function componentName(id) {
  const c = overview.components.find((x) => x.id === id);
  return c ? c.name : id;
}

/** Fill the dialog: title with icon, body nodes, buttons (first primary is focused). */
function showDialog(title, iconName, iconClass, body, buttons) {
  document.getElementById("dialog-title").textContent = title;
  document.getElementById("dialog-icon").className = `icon icon-20 i-${iconName} ${iconClass || ""}`;
  document.getElementById("dialog-body").replaceChildren(...body);
  document.getElementById("dialog-buttons").replaceChildren(...buttons);
  if (!dialog.open) dialog.showModal();
  const focus = buttons.find((b) => b.classList && b.classList.contains("primary")) || buttons[buttons.length - 1];
  if (focus && focus.focus) focus.focus();
}

function closeButton(label = S.cancel) {
  return el("button", { type: "button", onclick: () => dialog.close() }, label);
}

/** Step 1: show what will change, ask before touching anything. */
async function startChange(ids, action) {
  if (!ids.length || running) return;
  const withRemoval = action === "uninstall" && removeNames;
  const plans = [];
  for (const id of ids) {
    try {
      const changes = await invoke("preview", { component: id, action, removeNames: withRemoval, mhz: mhzFor(id) });
      plans.push({ id, changes: changes || [] });
    } catch (e) {
      plans.push({ id, error: String(e) });
    }
  }
  const verb = S.verb(action);
  const blocked = plans.filter((p) => p.error);
  const todo = plans.filter((p) => !p.error && p.changes.length);

  const body = plans.map((p) =>
    el("div", {},
      el("h3", {}, componentName(p.id)),
      p.error
        ? el("div", { class: "banner error" }, icon("circle-alert"), el("span", {}, richText(`${p.error} ${S.blockedSuffix}`)))
        : p.changes.length
          ? el("ul", {}, p.changes.map((line) => el("li", {}, richText(line))))
          : el("p", { class: "muted" }, action === "install" ? S.alreadyInPlace : S.notInstalled),
    ),
  );

  if (!todo.length) {
    showDialog(blocked.length ? S.notPossible(verb) : S.nothingToDo,
      blocked.length ? "circle-alert" : "circle-check", blocked.length ? "status error" : "status ok",
      body, [closeButton(S.close)]);
    return;
  }
  body.push(el("p", { class: "note" }, icon("lock"),
    S.passwordNote));
  const what = todo.length === 1 ? componentName(todo[0].id) : null;
  showDialog(S.confirmTitle(verb, todo.length, what), action === "install" ? "download" : "trash-2", "",
    body, [
      closeButton(S.cancel),
      el("button", {
          class: "primary", type: "button",
          onclick: () => runChange(todo.map((p) => p.id), action, withRemoval),
        },
        icon(action === "install" ? "download" : "trash-2"), S.confirmButton(verb, todo.length, what)),
    ]);
}

/** Step 2: run ltmb for each component, showing steps as they arrive. */
async function runChange(ids, action, removeNames) {
  running = true;
  const many = ids.length > 1;
  const rows = el("tbody");
  const current = el("p", { class: "muted" }, S.waitingPassword);
  showDialog(S.running(action), action === "install" ? "download" : "trash-2", "", [
    el("div", { class: "progress" }, el("div")),
    current,
    el("table", {},
      el("thead", {}, el("tr", {}, many && el("th", {}, S.colComponent), el("th", {}, S.colStatus), el("th", {}, S.colMessage))),
      rows),
  ], [el("button", { type: "button", disabled: true, title: S.cannotStop }, S.close)]);

  const run = { action, steps: [], outcomes: [], time: new Date() };
  let currentId = ids[0];
  const unlisten = tauri
    ? await tauri.event.listen("ltmb-step", ({ payload }) => {
        const step = { component: componentName(currentId), status: payload.status, message: payload.message };
        run.steps.push(step);
        current.textContent = `${step.component}: ${payload.message}`;
        rows.append(el("tr", {},
          many && el("td", { class: "nowrap" }, step.component),
          el("td", { class: "nowrap" }, statusBadge(step.status, step.message)),
          el("td", {}, richText(step.message))));
      })
    : () => {};

  for (const id of ids) {
    currentId = id;
    current.textContent = S.waitingPasswordFor(componentName(id));
    let outcome;
    try {
      outcome = await invoke("run", { component: id, action, removeNames, mhz: mhzFor(id) });
    } catch (e) {
      outcome = { cancelled: false, exit_code: null, done: null, stderr: String(e) };
    }
    run.outcomes.push({ id, ...outcome });
    if (outcome.cancelled) break; // the user said no to the password prompt: stop here
  }
  unlisten();
  running = false;
  lastRun = run;
  const logButton = document.getElementById("log-button");
  logButton.disabled = false;
  logButton.title = S.logTip;
  showResults(run);
  loadOverview();
}

/** Worst result of a run: cancelled, error, warning or ok. */
function runVerdict(run) {
  if (run.outcomes.some((o) => o.cancelled)) return "cancelled";
  if (run.outcomes.some((o) => !o.done || o.done.errors > 0 || o.exit_code !== 0 && o.exit_code !== 1)) return "error";
  if (run.outcomes.some((o) => o.done.warnings > 0)) return "warning";
  return "ok";
}

function logText(run) {
  const lines = [S.logHeader(run.action, run.time.toISOString())];
  for (const s of run.steps) lines.push(`${STATUS[s.status].word.padEnd(8)} ${s.component}: ${s.message}`);
  for (const o of run.outcomes) {
    if (o.cancelled) lines.push(S.logCancelled(componentName(o.id)));
    if (o.stderr.trim()) lines.push(S.logOutput(componentName(o.id)), o.stderr.trim());
  }
  return lines.join("\n");
}

async function copyText(text, button) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const area = el("textarea", { style: "position:fixed;opacity:0" });
    area.value = text;
    dialog.append(area);
    area.select();
    document.execCommand("copy");
    area.remove();
  }
  button.lastChild.textContent = S.copied;
}

/** Step 3: results table, Copy log, Close. */
function showResults(run) {
  const verdict = runVerdict(run);
  const titles = {
    ok: [S.finished, "circle-check", "status ok"],
    warning: [S.finishedWarnings, "triangle-alert", "status warning"],
    error: [S.finishedErrors, "circle-alert", "status error"],
    cancelled: [S.cancelled, "x", "status"],
  };
  const [title, iconName, cls] = titles[verdict];
  const changed = run.outcomes.filter((o) => o.done && o.done.changed).length;
  const summary = verdict === "cancelled"
    ? S.cancelledSummary
    : S.resultSummary(run.action, run.outcomes.length, changed);

  const body = [el("p", {}, summary)];
  if (run.steps.length) {
    const many = run.outcomes.length > 1;
    body.push(el("table", {},
      el("thead", {}, el("tr", {}, many && el("th", {}, S.colComponent), el("th", {}, S.colStatus), el("th", {}, S.colMessage))),
      el("tbody", {}, run.steps.map((s) => el("tr", {},
        many && el("td", { class: "nowrap" }, s.component),
        el("td", { class: "nowrap" }, statusBadge(s.status, s.message)),
        el("td", {}, richText(s.message))))),
    ));
  }
  for (const o of run.outcomes) {
    if (!o.done && !o.cancelled) {
      body.push(el("div", { class: "banner error" }, icon("circle-alert"),
        el("span", {}, S.noResult(componentName(o.id), o.exit_code))));
    }
    if (o.stderr.trim() && verdict !== "ok") body.push(el("pre", { class: "stderr" }, o.stderr.trim()));
  }

  const copy = el("button", { type: "button", onclick: (e) => copyText(logText(run), e.currentTarget) },
    icon("copy"), el("span", {}, S.copyLog));
  showDialog(title, iconName, cls, body, [copy, el("span", { class: "spacer" }),
    el("button", { class: "primary", type: "button", onclick: () => dialog.close() }, S.close)]);
}

initTheme();
loadOverview();

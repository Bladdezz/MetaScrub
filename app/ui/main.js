// MetaScrub UI. Uses the global Tauri API (app.withGlobalTauri), so there is
// no bundler or npm runtime dependency.
const { invoke } = window.__TAURI__.core;
const { open, ask } = window.__TAURI__.dialog;
const { revealItemInDir } = window.__TAURI__.opener;
const { getCurrentWebview } = window.__TAURI__.webview;

const $ = (id) => document.getElementById(id);

/** path -> { view, result } in insertion order */
const files = new Map();
let outputDir = null;
let busy = false;

// ------------------------------------------------------------ adding files

async function addPaths(paths) {
  if (!paths || paths.length === 0) return;
  setBusy(true);
  try {
    const views = await invoke("inspect_paths", { paths });
    for (const view of views) {
      files.set(view.path, { view, result: null });
    }
  } finally {
    setBusy(false);
    render();
  }
}

$("add-files").addEventListener("click", async () => {
  const picked = await open({ multiple: true, directory: false, title: "Choose files to clean" });
  await addPaths(toArray(picked));
});

$("add-folder").addEventListener("click", async () => {
  const picked = await open({ multiple: true, directory: true, title: "Choose folders to clean" });
  await addPaths(toArray(picked));
});

function toArray(picked) {
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

getCurrentWebview().onDragDropEvent((event) => {
  const { type } = event.payload;
  $("drop-overlay").hidden = !(type === "enter" || type === "over");
  if (type === "drop") addPaths(event.payload.paths);
});

// ------------------------------------------------------------ output mode

$("output-mode").addEventListener("change", async (e) => {
  if (e.target.value === "directory") {
    const dir = await open({ directory: true, multiple: false, title: "Save cleaned files to" });
    if (dir) {
      outputDir = dir;
    } else if (!outputDir) {
      e.target.value = "copy";
    }
  }
  render();
});

function outputMode() {
  const mode = $("output-mode").value;
  if (mode === "directory" && outputDir) return { mode: "directory", path: outputDir };
  if (mode === "in_place") return { mode: "in_place" };
  return { mode: "copy", suffix: ".clean" };
}

// ------------------------------------------------------------ scrubbing

$("scrub").addEventListener("click", async () => {
  const targets = [...files.values()].filter(canScrub).map((f) => f.view.path);
  if (targets.length === 0) return;

  const mode = outputMode();
  if (mode.mode === "in_place") {
    const ok = await ask(
      `Replace ${targets.length} original file${targets.length === 1 ? "" : "s"} with cleaned versions? This cannot be undone.`,
      { title: "Replace originals?", kind: "warning", okLabel: "Replace", cancelLabel: "Cancel" },
    );
    if (!ok) return;
  }

  setBusy(true);
  try {
    const results = await invoke("scrub_paths", { paths: targets, output: mode });
    for (const r of results) {
      const f = files.get(r.path);
      if (f) f.result = r;
    }
  } finally {
    setBusy(false);
    render();
  }
});

$("clear").addEventListener("click", () => {
  files.clear();
  render();
});

/** Files with metadata left to remove (already-clean files are skipped). */
function canScrub(f) {
  return f.view.can_scrub && !f.view.error && f.view.entries.length > 0 && !(f.result && !f.result.error);
}

function setBusy(value) {
  busy = value;
  document.body.style.cursor = value ? "progress" : "";
  for (const id of ["scrub", "clear", "add-files", "add-folder"]) $(id).disabled = value;
}

// ------------------------------------------------------------ rendering

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") node.className = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else node[k] = v;
  }
  for (const c of children) if (c != null) node.append(c);
  return node;
}

function plural(n, word) {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

function render() {
  const list = $("file-list");
  const openPaths = new Set([...list.querySelectorAll("details[open]")].map((d) => d.dataset.path));
  list.replaceChildren(...[...files.values()].map((f) => renderFile(f, openPaths.has(f.view.path))));

  const has = files.size > 0;
  $("empty").hidden = has;
  list.hidden = !has;
  $("footer").hidden = !has;

  const dirLabel = $("output-dir");
  dirLabel.hidden = !(outputDir && $("output-mode").value === "directory");
  dirLabel.textContent = outputDir || "";
  dirLabel.title = outputDir || "";

  const pending = [...files.values()].filter(canScrub).length;
  const done = [...files.values()].filter((f) => f.result && !f.result.error).length;
  const parts = [];
  if (pending) parts.push(`${plural(pending, "file")} to clean`);
  if (done) parts.push(`${done} cleaned`);
  $("summary").textContent = parts.join(" · ");
  $("scrub").disabled = busy || pending === 0;
}

function renderFile(f, isOpen) {
  const { view, result } = f;
  const sensitive = view.entries.filter((e) => e.sensitive).length;

  let badge;
  if (result?.error) {
    badge = el("span", { class: "status error", textContent: "Failed" });
  } else if (result) {
    badge = el("span", { class: "status ok", textContent: `✓ Cleaned (${plural(result.removed, "item")} removed)` });
  } else if (view.error && !view.kind) {
    badge = el("span", { class: "status muted", textContent: "Not supported" });
  } else if (view.error) {
    badge = el("span", { class: "status error", textContent: "Can't read" });
  } else if (view.entries.length === 0) {
    badge = el("span", { class: "count", textContent: "No metadata found" });
  } else {
    badge = el("span", {
      class: sensitive ? "count sensitive" : "count",
      textContent: plural(view.entries.length, "item") + (sensitive ? ` · ${sensitive} personal` : ""),
    });
  }

  const summary = el(
    "summary",
    {},
    el("span", { class: "name", textContent: view.name, title: view.path }),
    view.kind_label ? el("span", { class: "kind", textContent: view.kind_label }) : null,
    badge,
    el("button", {
      class: "remove",
      type: "button",
      title: "Remove from list",
      ariaLabel: `Remove ${view.name} from list`,
      textContent: "×",
      onclick: (e) => {
        e.preventDefault();
        files.delete(view.path);
        render();
      },
    }),
  );

  const details = el("div", { class: "details" }, el("p", { class: "path", textContent: view.path }));

  if (result?.error) {
    details.append(el("p", { class: "message error", textContent: result.error }));
  } else if (result) {
    const msg = el("p", { class: "message ok" }, `Saved to ${result.output} `);
    msg.append(el("button", { class: "link", type: "button", textContent: "Show in folder", onclick: () => revealItemInDir(result.output) }));
    details.append(msg);
    if (result.remaining.length) {
      details.append(el("p", { class: "message", textContent: "Kept so the file displays correctly:" }), entriesTable(result.remaining));
    }
  } else if (view.error) {
    details.append(el("p", { class: "message error", textContent: view.error }));
  } else if (!view.can_scrub) {
    details.append(el("p", { class: "message", textContent: `${view.kind_label} files can be inspected but not cleaned yet.` }));
  }

  if (!result && view.entries.length) details.append(entriesTable(view.entries));

  const d = el("details", { open: isOpen }, summary, details);
  d.dataset.path = view.path;
  return el("li", { class: "file" }, d);
}

function entriesTable(entries) {
  const rows = entries.map((e) =>
    el(
      "tr",
      { class: e.sensitive ? "sensitive" : "" },
      el("td", { class: "group", textContent: e.group }),
      el("td", { class: "key", textContent: e.key }),
      el("td", { class: "value", textContent: e.value }),
    ),
  );
  return el("table", { class: "entries" }, el("tbody", {}, ...rows));
}

render();

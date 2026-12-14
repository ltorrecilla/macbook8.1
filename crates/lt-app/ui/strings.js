// Every user-facing string of the window, in one place (design guide 10 and 11).
// Messages about the system itself come from lt-core, shared with `ltmb`.
// No em or en dashes.

const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
const comps = (n) => plural(n, "component");

export const S = {
  // Static labels in index.html, by data-s / data-s-title / data-s-label key.
  appName: "LT Macbook 8.1",
  appDescription: "Fixes for CachyOS on the 12-inch MacBook (Early 2015)",
  help: "Help",
  helpTip: "Help: opens the project page in the browser",
  checking: "Checking this MacBook...",
  componentsLabel: "Components",
  detailsLabel: "Details",
  checkAgain: "Check again",
  checkAgainTip: "Run the read-only checks again",
  log: "Log",
  logTipEmpty: "No changes made yet in this session",
  logTip: "Show the results of the last change",
  install: "Install",

  // Status words (design guide 6.7).
  ok: "OK",
  warning: "Warning",
  error: "Error",

  // Theme button.
  switchTheme: (next) => `Switch to ${next} theme`,
  themeTip: (next, saved, desktop) =>
    `Switch to ${next} theme ${saved ? `(your choice, desktop is ${desktop})` : "(now following the desktop)"}`,

  // Components table and details.
  notSupported: "These fixes cannot be used on this computer.",
  pick: (name) => `Pick ${name}`,
  colComponent: "Component",
  colStatus: "Status",
  colDetails: "Details",
  colReason: "Reason",
  colMessage: "Message",
  selectComponent: "Select a component to see what it fixes.",
  advancedOptions: "Advanced options",
  keepsNames: "Uninstall keeps names",
  removesNames: "Uninstall removes added names",
  removeNamesOption: "Remove the names this app added when uninstalling",
  uninstall: "Uninstall",
  checkOnly: "Checked only for now; installing from the app comes later",
  checkOnlyShort: "Check only",
  pickAll: "Pick all components",
  colAction: "Action",
  rowInstall: "Install",
  rowRepair: "Repair",
  rowApply: "Apply",
  rowInstalled: "Installed",
  rowInPlace: "In place",
  rowInPlaceTip: "Already working, set up outside this app. Nothing to install.",
  rowTip: (label, name) => `${label} ${name}: check what will change first`,
  uninstallTip: "Check what will be removed, then uninstall",

  // Footer.
  nothingHere: "Nothing can be installed here.",
  summaryAttention: (n, bad) => `${comps(n)}, ${bad} ${bad === 1 ? "needs" : "need"} attention`,
  summaryOk: (n) => `${comps(n)}, all OK`,
  installSelected: (n) => (n ? `Install selected (${n})` : "Install selected"),
  installTip: "Check what will change, then install",
  choiceChanged: (current, unit) => `Now ${current} ${unit}. Press Apply on the row to switch.`,
  pickFirst: "Pick components with the boxes first, or use the button on a row",
  notInApp: "Not running inside the app.",
  checkFailed: (e) => `Check failed: ${e}`,

  // Check before acting.
  verb: (action) => (action === "install" ? "Install" : "Uninstall"),
  blockedSuffix: "Nothing will be changed.",
  alreadyInPlace: "Already in place, nothing to change.",
  notInstalled: "Not installed, nothing to remove.",
  notPossible: (verb) => `${verb} not possible`,
  nothingToDo: "Nothing to do",
  passwordNote: "You will be asked for your password. Only these changes are made.",
  confirmTitle: (verb, n, name) => `${verb} ${name || comps(n)}?`,
  confirmButton: (verb, n, name) => `${verb} ${name || comps(n)}`,
  cancel: "Cancel",
  close: "Close",

  // Progress.
  running: (action) => (action === "install" ? "Installing..." : "Uninstalling..."),
  waitingPassword: "Waiting for your password...",
  waitingPasswordFor: (name) => `${name}: waiting for your password...`,
  cannotStop: "A change cannot be stopped halfway",

  // Results.
  finished: "Finished",
  finishedWarnings: "Finished with warnings",
  finishedErrors: "Finished with errors",
  cancelled: "Cancelled",
  cancelledSummary: "The password prompt was closed. Nothing was changed.",
  resultSummary: (action, n, changed) =>
    `${action === "install" ? "Installed" : "Uninstalled"} ${comps(n)}, ${changed ? "changes were made" : "nothing needed changing"}.`,
  noResult: (name, code) =>
    `${name}: ltmb stopped without a result (exit code ${code ?? "none"}). See the output below.`,
  copyLog: "Copy log",
  copied: "Copied",
  logHeader: (action, time) => `LT Macbook 8.1, ${action}, ${time}`,
  logCancelled: (name) => `Cancelled ${name}: password prompt closed, nothing changed.`,
  logOutput: (name) => `--- ${name} output ---`,
};

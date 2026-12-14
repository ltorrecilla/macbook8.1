# LT Macbook 8.1 UI and design guide

Status: **agreed** · Created 2026-12-08, adapted 2026-12-12 for the MacBook8,1 standalone installer app · Owner: Luis · Personal project

How the installer app should look and behave. The command-line tools follow the Status and Writing sections (6.7 and 10) as well.

---

## 1. Principles

1. **Quiet and flat.** Plain surfaces, 1 px borders, no gradients, no decoration. Shadows only on popups, menus and dialogs.
2. **Sharp corners.** Radius 0 everywhere: buttons, inputs, tables, panels, menus, dialogs.
3. **Dense.** 32 px table rows, 28 to 32 px controls, 12 px body text.
4. **Tables first.** Lists of components, files and checks are flat tables, never cards.
5. **What on the left, how on the right.** The list of things to act on sits on the left, details and options on the right, and the main action bottom right.
6. **One accent.** Blue marks the main action, selection, focus, links and the active tab.
7. **Never colour alone.** Every status has an icon and a word ("OK", "Warning", "Error") and a reason.
8. **Follow the desktop theme.** Light when the desktop is light, dark when it is dark, and switch live (section 4).
9. **Show it before you do it.** Anything that writes files, changes boot settings or installs drivers gets a check first and a results list after.

---

## 2. Window anatomy

```
+---------------------------------------------------------------------------+
| [logo] LT Macbook 8.1                                 moon (i)  _ [] x    |  title bar
|        One-line description                                               |
+---------------------------------------------------------------------------+
| [ Tab 1 | Tab 2 | Tab 3 ]                                                 |  segmented tabs
| +-------------------------------------+  +------------------------------+ |
| | table of things to act on           |  | SECTION HEADER               | |
| |                                     |  | details and options          | |
| |                                     |  | > ADVANCED OPTIONS  summary  | |
| +-------------------------------------+  +------------------------------+ |
+---------------------------------------------------------------------------+
| [history] Log   Open backups             summary            [Install 3]   |  footer
+---------------------------------------------------------------------------+
```

| Part | Rules |
| --- | --- |
| Title bar | Logo (36 px tile, 22 px drawing), name **"LT Macbook 8.1"** in 20 px semibold, one-line description below in muted text. Right side: theme button (section 4), Help (section 9), then the window buttons. |
| Tabs | Segmented tabs (section 6.1). Each tab may show a small count, for example "2 of 3". |
| Body | Two columns: left flexible, right 400 px. Both scroll on their own. 12 px padding top and bottom, 16 px left and right, 16 px gap. |
| Footer | Left: secondary actions (log, backups). Right: a one-line summary ("3 components, 1 needs attention") and the primary button. The primary button acts on the current tab only. |
| Size | Default 1200 x 800, resizable, minimum 960 x 640, remembered per user. |

---

## 3. Colour tokens

Tailwind palette: blue for the accent, gray for neutrals, green, amber and red for status. Define the tokens once and refer to them by name; never hard-code a colour in a view.

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `Accent` | blue-600 `#2563eb` | blue-600 `#2563eb` | Primary button fill, checkboxes, active tab underline |
| `AccentHover` | blue-700 `#1d4ed8` | blue-700 `#1d4ed8` | Primary button hover |
| `AccentPressed` | blue-800 `#1e40af` | blue-800 `#1e40af` | Primary button pressed |
| `AccentText` | blue-600 `#2563eb` | blue-400 `#60a5fa` | Links, focus ring, info icons |
| `AccentTextStrong` | blue-800 `#1e40af` | blue-300 `#93c5fd` | Text of the active segment and selected menu item |
| `AccentSubtle` | blue-50 `#eff6ff` | blue-950 `#172554` | Selected row, active segment, info banner |
| `AccentBorder` | blue-200 `#bfdbfe` | blue-800 `#1e40af` | Selected row edge, info banner border |
| `Surface` | white `#ffffff` | Dark `#171717` (neutral-900) | Window, tables, inputs |
| `SurfaceAlt` | gray-50 `#f9fafb` | Dark light area `#262626` (neutral-800) | Side panel, table header row, footer |
| `RowHover` | gray-100 `#f3f4f6` | `#333333` | Row and button hover |
| `Border` | gray-200 `#e5e7eb` | neutral-700 `#404040` | Tables, panels, row separators |
| `BorderStrong` | gray-300 `#d1d5db` | neutral-600 `#525252` | Buttons, inputs, segmented controls |
| `Text` | gray-900 `#111827` | neutral-100 `#f5f5f5` | Body text |
| `TextMuted` | gray-600 `#4b5563` | neutral-400 `#a3a3a3` | Descriptions, column and section headers, hints |
| `Success` | green-700 `#15803d` | green-400 `#4ade80` | "OK", "Installed" |
| `Warning` | amber-700 `#b45309` | amber-400 `#fbbf24` | "Warning", warning banner icon |
| `Error` | red-700 `#b91c1c` | red-400 `#f87171` | "Error", "Failed", destructive buttons |
| `WarningSubtle` | amber-50 `#fffbeb`, border amber-200 `#fde68a` | amber-950 `#451a03`, border amber-800 `#92400e` | Warning banner |
| Shadow (popups only) | 16% black | 50% black | Menus, dialogs |

Rules:

- White text on the primary button in both themes (5.2:1 on blue-600).
- Every text token passes 4.5:1 on `Surface`, `SurfaceAlt`, `RowHover`, `AccentSubtle` and `WarningSubtle` in its theme. Checked for dark: `TextMuted` 7.1:1 on `#171717`, 6.0:1 on `#262626`, 5.0:1 on `#333333`; `Error` 6.5:1, 5.5:1 and 4.6:1.
- Dark neutrals are `#171717` for the background and `#262626` for lighter areas (Luis 2026-12-08), from Tailwind's neutral scale, not gray.
- The two logo tones (`#6366f1`, `#878aff`) are brand colours, used only in logos, never for UI states.

---

## 4. Light and dark theme

1. The app follows the desktop's light or dark setting by default and switches live when it changes.
2. Light and dark token sets have the same keys; every style uses the tokens, so the theme can switch while the window is open.
3. **Theme button.** A Lucide `moon` button in the title bar switches to dark; in dark it shows `sun` and switches to light. Tooltip: "Switch to dark theme" or "Switch to light theme", plus "(now following the desktop)" or "(your choice, desktop is light)".
4. **Rule:** with no choice saved, the app follows the desktop. Pressing the button saves the user's choice. Pressing it back to the desktop's current theme clears the choice. When the desktop theme changes, the saved choice is cleared, so a user who switches the desktop is never stuck in the old theme.
5. Test every window in both themes, with and without a saved choice, at 100% and 150% display scaling.

---

## 5. Shape, type and spacing

| Item | Value |
| --- | --- |
| Corner radius | 0 everywhere |
| Borders | 1 px. `Border` for tables and panels, `BorderStrong` for buttons and inputs |
| Shadows | Popups, menus and dialogs only: `0 10px 30px` at 16% black (light), 40% black (dark). Never on panels or buttons |
| Font | The desktop's UI font. 12 px body, 13 px inputs and buttons, 20 px window title, 16 px dialog title. Monospace for paths, commands and log output |
| Section and column headers | 11 px semibold, uppercase, letter spacing +0.04em, `TextMuted` |
| Spacing | 4, 8, 12, 16, 24 px only |
| Control height | 28 px in toolbars and table actions, 32 px in forms and the footer |
| Table row height | 32 px |
| Right column label width | 120 px, then the control |

---

## 6. Controls and patterns

### 6.1 Tabs and segmented controls

- **Tabs:** bordered segments in one row. Active tab: `AccentSubtle` fill, semibold text and a 2 px `Accent` underline. Icon (16 px) before the label, optional muted count after it.
- **Segmented control** for 2 to 4 exclusive choices. Same look as tabs, at 28 px. Use it instead of radio buttons or a dropdown when all choices fit on one line.
- Put the most used or default choice first.

### 6.2 Tables

- Small-caps header row on `SurfaceAlt`, sticky while scrolling. Row separators, no zebra stripes.
- Checkbox column first when rows can be picked. Clicking anywhere on the row toggles it. Selected rows get `AccentSubtle` and a 2 px `Accent` bar on the left.
- Numbers right-aligned. Status in its own column with icon and word. Row actions on the right: one text button plus an overflow button.
- Above a long table: search box (Ctrl+F), then All, None and a "n of N selected" count.
- Empty search shows one centred muted line: `No components match "xyz"`.

### 6.3 Buttons

| Kind | Look | Use |
| --- | --- | --- |
| Primary | `Accent` fill, white text, icon first | One per window, bottom right (Install, Apply changes) |
| Default | `Surface` fill, `BorderStrong` border | Everything else |
| Icon | Square, 28 or 32 px, tooltip required | Overflow (Lucide `ellipsis`), history |
| Link | `AccentText`, no border | "Open" next to a path |

Disabled buttons stay visible at 50% opacity with a tooltip that says why.

### 6.4 Advanced options

Options most users never change go in one collapsible area per panel:

- Header row: chevron (`chevron-right` closed, `chevron-down` open), the small-caps label **ADVANCED OPTIONS**, and a right-aligned muted summary of the current values.
- **Closed by default.**
- A problem with a hidden option shows as a warning banner **outside** the area, so it is never hidden.

### 6.5 Banners

One line, icon first, optional button on the right. Info: `AccentSubtle` with `AccentBorder` and Lucide `info`. Warning: `WarningSubtle` with Lucide `triangle-alert`. Error: Lucide `circle-alert` in `Error`. Use them for state that affects the whole tab (wrong hardware, no fallback kernel, reboot pending), not for field validation.

### 6.6 Dialogs

- **Check before acting:** a short dialog every time: what will happen (files written, services changed, reboot needed), anything the user must answer, and every problem with what will happen to it ("camera is skipped"). Buttons: "Cancel", then the primary action with the count ("Install 3 components").
- **Progress:** progress bar, current step, a growing results table. Cancel stops after the current step, never in the middle of a write.
- **Results:** title "Finished" or "Cancelled", a one-line summary ("Installed 2, failed 1"), the table with status and reason, then Copy log and Close. Say clearly when a reboot is needed.
- Esc closes a dialog except while work is running.

### 6.7 Status

| Status | Icon | Colour |
| --- | --- | --- |
| OK, Installed, Applied | `circle-check` | `Success` |
| Warning, Skipped, Reboot needed | `triangle-alert` | `Warning` |
| Error, Failed | `circle-alert` | `Error` |

The reason goes in the tooltip, and in a muted line under the status when the row has room. In terminal output, print the word first, then the reason: `Error: keyboard: initcall name for 7.3.8-1 missing from /etc/default/limine. Run install to add it.`

### 6.8 Menus and empty states

- Rare actions go under the overflow button (Lucide `ellipsis`). Menu items have a 14 px icon, the label and a muted shortcut on the right.
- When something the window depends on is missing (wrong hardware, no root access), show a centred block: 32 px muted icon, a bold sentence, one muted explanation, and the one or two buttons that fix it.

---

## 7. Icons and logos

### 7.1 Lucide

- [Lucide](https://lucide.dev) only, never emoji, never another set. Note the version used in the app.
- Drawn as 2 px strokes in the text or accent colour, so they follow the theme. 16 px in tables and buttons, 14 px in menus and small buttons, 20 px in headers and dialog titles.
- Use the same icon for the same meaning everywhere:

| Meaning | Lucide icon |
| --- | --- |
| Install | `download` |
| Uninstall | `trash-2` |
| Check | `list-checks` |
| Search | `search` |
| More actions | `ellipsis` |
| Folder, open folder | `folder`, `folder-open` |
| Locked, needs root | `lock` |
| History, log | `history` |
| Help | `info` |
| Dark theme, light theme | `moon`, `sun` |

### 7.2 Logos

- The app logo is `lt-macbook81-logo.svg`, kept in one brand folder in the repository.
- Style: 24 px grid, 2 px round strokes, no fill, two tones: `#6366f1` for the main lines and `#878aff` for the accent line. Simple geometric lines that read at 16 px.
- The logo appears in the title bar tile and the app icon, nowhere else in the window.

---

## 8. Keyboard and accessibility

| Key | Action |
| --- | --- |
| Ctrl+F | Focus the search box of the current list |
| Up, Down, Enter | Move in and pick from menus |
| Esc | Close the open menu or dialog |
| Enter | Primary action of a dialog |

- Visible focus ring (2 px `AccentText`) on every control. Tab order follows reading order: title bar, tabs, left column, right column, footer.
- Every icon-only button has a tooltip and an accessible name.
- Test at 100% and 150% display scaling.

---

## 9. Help button

Lucide `info` icon in the title bar. It opens the project README (https://github.com/ltorrecilla/macbook8.1) in the default browser. Tooltip "Help: opens the project page in the browser". No menu.

---

## 10. Writing

- **No em dashes or en dashes**, anywhere: UI text, tooltips, logs, docs, code comments, commits. Use a comma, a full stop or a single hyphen.
- English only. Keep user-facing strings in one place so they can be translated later.
- Sentence case for labels, buttons and titles ("Check components", "Advanced options"). Small caps only for section and column headers, done by style, not typed in capitals.
- Buttons say what happens, with the count when known: "Install 3 components".
- Messages name the item, the rule and the fix: `Keyboard: initcall name for 7.3.8-1 is missing from the boot line. Run install to add it.`
- Short, plain words. "Folder", not "directory".
- Dates as `yyyy-mm-dd`, numbers with thousands separators, units in column headers.

---

## 11. Checklist for a new window

- [ ] Title bar: logo, "LT Macbook 8.1", one-line description, theme button, Help, window buttons
- [ ] Left column = what, right column = how, primary action bottom right
- [ ] Only colour tokens, no hard-coded colours, radius 0, 32 px rows
- [ ] Follows the desktop's light or dark theme, switches live, and honours the theme button choice
- [ ] Rarely used options in a closed Advanced options area with a summary
- [ ] Status always icon plus word plus reason
- [ ] Check dialog before writing anything, results after
- [ ] Lucide icons only, logo SVG in the brand folder
- [ ] User-facing strings in one place, no em or en dashes
- [ ] Tested at 100% and 150% scaling, keyboard only, in both themes

# Coding and refactoring guidelines

Created 2026-11-05, adapted 2026-12-12 for LT Macbook 8.1, a personal project. Reusable guidance for cleaning up the existing scripts and for writing new code, including the planned standalone installer. Adapt the scope to each change; this is not an instruction to rewrite everything or introduce a new architecture.

## Core principles

1. **Polish as you go.** Finish each slice with working, reviewable, shippable code. Do not accumulate cleanup debt for a final polishing pass.
2. **Keep code simple.** Give functions clear responsibilities, use descriptive names and straightforward control flow, and question abstractions that add more complexity than they remove.
3. **Fix confirmed bugs before building on them.** Reproduce the issue, identify its cause, fix it, and verify the fix before continuing dependent work. Distinguish confirmed defects from suspected issues and untested scenarios.
4. **Code transparently.** Add brief comments explaining function responsibilities, non-obvious rules, ownership and side effects. Explain to reviewers what changed, why and how it was verified.
5. **Preserve behaviour deliberately.** A cleanup keeps supported workflows, installed files and boot behaviour. Document intentional behaviour changes separately from code movement.
6. **Work incrementally.** Prefer small, coherent changes over a broad rewrite. File length is a symptom to investigate, not a reduction target.

## 1. Inspect before changing code

Read the repository's README, plans, script reference and verification documents. Verify their claims against the current source: documentation and old passing test reports can be stale.

Identify:

- Entry-point scripts, sourced libraries, configuration files, systemd units and hooks.
- Responsibilities that are duplicated across scripts or concentrated in one large file.
- What each script writes: files under `/etc`, `/usr`, `~/.config`, boot configuration, DKMS state, running services.
- Critical workflows (install, check, uninstall, kernel update, resume) and the existing tests.
- Known defects, pending hardware checks and out-of-scope features.

Present a concrete plan before implementation when requested. Do not discard earlier useful work or duplicate an existing plan without reconciling it.

## 2. Establish a recoverable baseline

- Inspect the current checkout and existing changes (`git status`). Preserve unrelated work.
- Make sure the starting point is committed or otherwise recoverable before edits. For system state, keep a snapshot of the files the change touches (for example `/etc/default/limine`) outside the repository, and record how to restore it.
- Keep snapshots private; they can include machine IDs, paths and local configuration.
- Run the existing offline tests, `shellcheck` and the documentation link checker. Run the relevant read-only `--check` modes on the laptop.
- Record failures before making changes. Decide whether each is a real defect, a stale test expectation, a missing dependency or a tooling problem.
- Capture enough evidence to compare afterwards: command output, `dmesg` lines, sink lists, error counts.

Do not weaken assertions merely to obtain a passing baseline. When a test is stale, keep its original purpose and add coverage for the current contract where useful.

## 3. Map dependencies before moving or deleting

| Area | What to inspect |
| --- | --- |
| Scripts | Shebang, `source`d libraries, paths built from the script's own directory, environment overrides |
| System integration | systemd units, pacman hooks, DKMS registrations, Limine cmdline, udev rules, user services |
| Configuration | PipeWire and WirePlumber files, files under `/etc`, ownership markers and manifests |
| External inputs | Downloaded sources and firmware, pinned commits and hashes, kernel `System.map` and headers |
| Consumers | Tests, docs, README commands and other scripts that refer to a path or an output string |

Moving a script changes paths that units, hooks, tests and docs refer to. An apparent absence of references does not prove code is unused: check units, hooks, tests and docs before deletion.

## 4. Choose practical boundaries

Separate responsibilities where it makes ownership and interfaces clearer. For this repository, the agreed shape is one block per component with the same three entry points: `<name>_check`, `<name>_install`, `<name>_uninstall`. Shared concerns are written once:

- Preflight (hardware model, distribution, root or user, bootloader).
- Logging and status output.
- Backups, file writes and the manifest of what was installed.
- Error handling (`die`).

Before each extraction, define its inputs, outputs, the files it owns, and what uninstall must undo. Prefer explicit arguments over hidden globals.

Do not introduce a framework, build system or new language solely to make a cleanup look modern. Prefer existing distribution mechanisms (DKMS, pacman hooks, Limine's cmdline file) over new ones.

## 5. Write simple scripts

- Bash: `set -euo pipefail`, quote every expansion, `local` variables in functions, `shellcheck` clean.
- Python: standard library only unless agreed; read-only by default; `--check` before `--apply`.
- Every script that changes the system has a read-only check mode, refuses to run on the wrong hardware, backs up before writing, and prints what it changed.
- Use one status vocabulary in output: `OK`, `Warning`, `Error`, each followed by the reason (see the design guide, Writing).
- Use names that explain the action and its result. Reduce nesting and duplicated logic where it improves clarity; keep a small operation together instead of scattering it across trivial helpers.
- Remove obsolete wrappers, compatibility branches and dead code only after checking their consumers.
- Make error handling intentional. Never silence a failure (`|| true`, `2>/dev/null`) without a comment saying why.
- No hard-coded personal identifiers (machine IDs, user names, home paths) in reusable code.
- Keep vendored or upstream-derived files out of formatting sweeps.

Comments explain responsibilities or constraints, not syntax:

```bash
# The initcall name is compiler-generated and changes with every kernel build.
```

Replace outdated comments as the surrounding code changes. Avoid decorative banners and comments that claim more than the code guarantees.

## 6. Handle bugs as separate, traceable changes

When a suspected bug appears:

1. Reproduce it and determine whether it exists in the baseline or was introduced by the change.
2. Identify the smallest correct fix and its affected consumers.
3. Correct it before continuing work that depends on it.
4. Add a regression test where appropriate, and verify on hardware when the bug was on hardware.
5. Record the trigger, cause, fix and verification in the bug log, separately from mechanical cleanup.

Do not classify a tooling timeout as a defect without evidence, and do not silently turn a documented gap into a larger project. Record the distinction and scope separate work explicitly.

## 7. Verify each completed slice

| Change | Appropriate checks |
| --- | --- |
| Script cleanup or move | `shellcheck`, offline tests, `--help` and `--check` still run, every caller updated |
| Output wording | Tests that match output text, docs that quote it |
| Install or uninstall logic | Check, install twice (idempotent), uninstall restores every file in the manifest |
| Boot or kernel handling | Offline test against sample `System.map` and cmdline files, then a real reboot |
| Audio or input | The hardware acceptance check for that component, after reboot and after resume |
| Docs | Link checker, commands in the docs actually exist |

Offline tests do not verify hardware. Record exactly which checks ran, which passed and which were not possible. Never describe an unexecuted check as passed.

## 8. Keep one Markdown tracker current

Reuse the existing plan as the tracker; do not start a second one. Update it during the work, not only at the end. It holds:

- Scope, principles and current phase.
- Recoverable checkpoint and recovery procedure.
- Ordered tasks with explicit completion criteria.
- Findings, confirmed bugs and intentional behaviour changes.
- Test commands, results and evidence locations.
- Outstanding acceptance gaps and the next concrete step.

Mark a task done only when its work and verification are complete. Distinguish **implemented**, **verified** and **pending hardware check**.

| Date | Slice | Changes / findings | Verification | Status / next step |
| --- | --- | --- | --- | --- |
| yyyy-mm-dd | Baseline | Current structure and checkpoint recorded | Checks actually run | Remaining work |

## 9. Handoff between sessions

Before stopping, record enough that another session can continue without reconstructing the history:

- Branch, last commit and the tracker path.
- Completed slices and the next agreed one.
- Files changed, new interfaces and compatibility constraints.
- Latest verification results and known limitations.
- Snapshots, temporary files and system changes still in place on the laptop.
- Any open question that truly needs the owner's input.

A new session reads the tracker and the current source before acting. It does not repeat completed work or assume old verification still applies after later changes.

## Suggested starting instruction

> Read `docs/guidelines/app-refactoring-guidelines.md`, `docs/guidelines/design-guide.md` and the current tracker. Inspect the scripts and what they install. Explain the proposed scope and order before changing code if no plan is agreed. Establish a recoverable baseline, then work in small verified slices and update the tracker as you go. Preserve supported behaviour, fix confirmed bugs before dependent work, and report verification limits honestly.

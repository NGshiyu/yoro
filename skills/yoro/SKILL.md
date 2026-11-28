---
name: yoro
description: Inspect a yoro-managed dotfiles workspace and preview its Dotbot configuration through the yoro CLI.
---

# yoro workspace management

1. Run `yoro version --json` and `yoro capabilities --json`. Use the commands supported by the installed version. If `yoro` or a required capability is unavailable, report what is missing.
2. Use the workspace paths the user supplied, or run `yoro workspace current --json` to locate the registered workspace. If `data` is `null`, ask for the intended workspace paths.
3. Run `yoro inspect` with `--json` and pass the workspace paths as individual arguments after `--remote` and `--local`. Omit `--local` if inspecting only the shared configuration. Prefer a process runner that accepts an argument list. If using a shell, escape each path for that shell before inserting it into a command.
4. Run `yoro plan` with the same arguments when the user wants a preview. Summarize the reported steps, risk labels, and warnings. Treat failed checks as unresolved and keep private `local_configs` content out of shared output.

The current plan is read-only (`data.executable` is `false`). Its `planId` identifies a preview. The preview provides no exact file diff or execution authorization. Check `data.unavailable` for configuration editing, execution, history, and restore. If the requested operation is unavailable, stop before mutating the workspace. Do not bypass the CLI by running Dotbot or editing files directly.

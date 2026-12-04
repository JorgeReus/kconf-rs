---
name: kconf-usage
description: Use when selecting kubeconfig files or operating on Kubernetes contexts, namespaces, or imported kubeconfig entries with kconf.
---

# Using kconf safely

Inspect the target config before changing it and verify it afterward. Select a file explicitly with `--config FILE` when the default is not the intended config. Otherwise, kconf uses `KCONF_CONFIG`, then the first path in `KUBECONFIG`, then `$HOME/.kube/config`.

```sh
kconf --config /path/to/config list
kconf --config /path/to/config view prod
kconf --config /path/to/config verify
```

`list` marks the selected context with `*`. `view` shows a context's cluster, user, and namespace references. To inspect what an import would replace, compare the incoming kubeconfig's `clusters`, `users`, and `contexts` entries by name.

`kconf add FILE` rejects duplicate names. `kconf add FILE --force` (or `-f`) replaces every imported cluster, user, or context whose name already exists, and appends entries with new names. This can change cluster endpoints and user credentials. Inspect all same-name entries in both files before using force; the flag applies across all three sections. `--context-name NAME` renames imported context entries before collision checks. Add preserves the destination's `current-context` value.

```sh
kconf --config /path/to/config add /path/to/import.yaml --context-name prod --force
kconf --config /path/to/config verify
kconf --config /path/to/config list
```

Use `kconf use NAME` / `switch NAME` to select a context, and `kconf namespace NAME` to change the current context's namespace. `kconf kns` queries the cluster API; use `kconf kns NAME --offline` to set a namespace without an API request.

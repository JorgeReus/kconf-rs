# kconf

An opinionated CLI for managing contexts in a Kubernetes kubeconfig.

## Install with Nix

Run directly with `nix run github:<owner>/kconf-rs -- --help`, or install the
package from a checkout:

```sh
nix profile install "path:$PWD#kconf"
```

`flake.lock` pins nixpkgs, including the Rust toolchain used to build the CLI.
After a release, install that exact version with:

```sh
nix profile install github:JorgeReus/kconf-rs/vX.Y.Z#kconf
```

The release tag includes its own `flake.lock`, so this uses the nixpkgs pin
committed for that version. Release binaries and shell/PowerShell installers
are published on the corresponding GitHub Release.

## Releases

Conventional Commits on `main` drive a Release Please pull request. Merging it
creates a tagged draft release; cargo-dist uploads the artifacts and publishes
it when they are ready. Configure a
repository Actions secret named `RELEASE_PLEASE_TOKEN` with permission to write
contents, issues, and pull requests. Also enable **Settings → Actions → General
→ Workflow permissions → Allow GitHub Actions to create and approve pull
requests**.

## Development

With direnv installed, run `direnv allow` once in the repository. Entering the
directory then loads the pinned Nix development shell automatically. Without
direnv, run `nix develop "path:$PWD"` manually. Run unit and integration tests with
`cargo nextest run`.

Measure unit-test coverage only and generate an HTML report with
`cargo llvm-cov nextest --bin kconf --html`; open
`target/llvm-cov/html/index.html`. The e2e target is excluded from this run.

## Commands

```sh
kconf add ./cluster.yaml [--context-name dev] [--force]  # alias: a; -f also works
kconf list                                    # alias: ls
kconf use dev [-n namespace]                  # aliases: switch, s
kconf namespace NAME                          # alias: ns
kconf kx [QUERY]                              # fuzzy-select a context
kconf kns [QUERY] [--offline]                # fuzzy-select; offline sets the name directly
kconf view dev                                # alias: v
kconf rename dev development                  # alias: mv
kconf remove dev                              # aliases: rm, delete
kconf verify                                  # alias: check
kconf version                                 # also: --version
```

By default, kconf reads `$KUBECONFIG` (the first path when it contains multiple
paths), or `$HOME/.kube/config`. Use `--config FILE` or `KCONF_CONFIG` to select
another file.

`kx` switches contexts from the kubeconfig without contacting the cluster.
`kns` asks `kubectl` for namespaces in the current context, then saves the
selection to that context. Pass `--offline` with a namespace name (for example,
`kconf kns teleport-dev --offline`) to update the kubeconfig without contacting
the API server. `kx` and online `kns` open an interactive selector; pass an
optional query to narrow the initial list, and press Escape to cancel.

`kconf add` rejects duplicate cluster, user, and context names by default. Use
`--force` (or `-f`) to replace same-named entries from the imported kubeconfig;
this can update cluster endpoints and user credentials.

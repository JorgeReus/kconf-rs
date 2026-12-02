# kconf

An opinionated CLI for managing contexts in a Kubernetes kubeconfig.

## Install with Nix

Run directly with `nix run github:<owner>/kconf-rs -- --help`, or install the
package from a checkout:

```sh
nix profile install .#kconf
```

`flake.lock` pins nixpkgs, including the Rust toolchain used to build the CLI.

## Commands

```sh
kconf add ./cluster.yaml [--context-name dev]  # alias: a
kconf list                                    # alias: ls
kconf use dev [-n namespace]                  # aliases: switch, s
kconf namespace NAME                          # alias: ns
kconf view dev                                # alias: v
kconf rename dev development                  # alias: mv
kconf remove dev                              # aliases: rm, delete
kconf verify                                  # alias: check
kconf version                                 # also: --version
```

By default, kconf reads `$KUBECONFIG` (the first path when it contains multiple
paths), or `$HOME/.kube/config`. Use `--config FILE` or `KCONF_CONFIG` to select
another file.

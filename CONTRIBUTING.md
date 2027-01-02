# Contributing to nmrs-gui

Thanks for your interest in contributing!

## Finding something to work on

- Issues labelled [`good first issue`](https://github.com/freedesktop-rs/nmrs-gui/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) are small and don't need much background.
- For a small fix with no existing issue, opening a PR is fine.
  - This is generally judged on the fly. If a smaller patch has a larger surface impact, it probably deserves its own issue.
- For a larger change or anything that adds to the command line, the config file or the `--status` output, please open an issue first so we can agree on the approach before you write any code.

## Prerequisites

nmrs-gui is built on gpui and needs a few system libraries:

**Arch Linux**

```bash
sudo pacman -S pkgconf fontconfig freetype2 libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader
```

**Debian / Ubuntu**

```bash
sudo apt-get install -y \
  pkg-config \
  libfontconfig-dev \
  libfreetype-dev \
  libwayland-dev \
  libxkbcommon-dev \
  libxkbcommon-x11-dev \
  libx11-xcb-dev \
  libvulkan-dev
```

**Fedora**

```bash
sudo dnf install pkgconf fontconfig-devel freetype-devel libxkbcommon-devel libxkbcommon-x11-devel wayland-devel vulkan-loader-devel
```

**Nix**

```bash
nix develop
```

## Building

```bash
cargo build
cargo test
cargo run -- --demo
```

`--demo` runs the interface against sample data, so UI work never touches your live connections.

## Code Style

- `cargo fmt` before committing
- `cargo clippy --all-targets -- -D warnings` must pass
- `unwrap()`, `expect()` or `panic!` should not exist in ANY of this code.
    - They are however, fine to use in tests.

## Tests

- A bug fix needs a test that fails without the fix.
- All new behavior requires at least a small set of unit tests.

## Docs and changelog

If users will notice your change:

- Update the doc comments, and `README.md` if it covers that feature.
- Add an entry under `[Unreleased]` in `CHANGELOG.md` that links to your pull request, not the issue. You'll only know the number once the PR is open, so it's fine to push the entry afterwards.

## Commits

All commits must follow the format below:

```log
fix(#24): keep the saved password when reconnecting
```

You can omit the issue reference if there's no existing one or if the commit does not relate to the issue.
Please make each commit one logical change with a message that says what it does. PRs aren't squashed, so your commits end up in the history as you wrote them.

If your branch falls behind `master`, please rebase instead of merging `master` into it.

## Opening a pull request

Please keep your summary of changes brief and omit any superfluous information that is irrelevant to the patch.

Here is an example of a PR body that provides zero value and could have been condensed to a few sentences:

https://github.com/zerobrewhq/zerobrew/pull/531#issue-7288557061

After you open your PR:

- I'll review it and may ask for changes. Push them to the same branch.

## Using AI

If you used AI, you _must_ disclose how you used it in the PR. Along with this, you must disclose any applicable info for how you used an LLM.

For instance:

Code was written using Claude Opus 5.6, on Medium reasoning effort, and a sub-agent using Fable 5.1 on High reasoning effort was used to review the patch.

---

I will outright close PRs that are low-effort or purely LLM generated, and ones that don't disclose it, without any explanation or re-consideration.

You should also understand your change well enough to answer questions about it. If I suspect that you are laundering responses to issues, inline PR reviews or other discussion formats through an LLM, I will ban you from contributing to this repository.

Do not allow your agent to trail co-authorship. If I notice any commits that are co-authored by Claude or Codex, I will close the PR and you will need to open a new one without the attributions.

## Releases

Releases are cut by pushing a `v*` tag (e.g. `v1.6.0`). The release workflow
builds the binary and publishes a GitHub release automatically. Update
`CHANGELOG.md` and bump the version in `Cargo.toml` before tagging.

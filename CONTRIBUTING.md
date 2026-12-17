# Contributing to Olaria

Thanks for your interest. Bug reports, ideas and pull requests are welcome.

## Before you start

- For a bug, open an issue with your distribution, the Olaria version (`olaria --version`), the
  .NET SDK version (`dotnet --version`) and the steps to reproduce it.
- For a larger change, open an issue first so we can agree on the approach before you write code.
- Security problems go through [SECURITY.md](SECURITY.md), not public issues.

## Setting up

Follow "Build from source" in the [README](README.md). Then:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace
```

CI runs the same three commands, plus the tests that use the real .NET SDK
(`cargo test --workspace -- --include-ignored`). The workspace forbids `unsafe` code, and Clippy
denies `unwrap` and `expect` outside tests.

## Code layout

- `crates/olaria-core` is the backend and must not depend on the UI.
- `crates/olaria/src/views` only shows data and emits events.
- `crates/olaria/src/workspace` connects the views to the backend.

Write code, comments and commit messages in English. The app's interface text is in Portuguese.

## Branches

The project follows git-flow:

- `main`: released versions only, each marked with a tag
- `develop`: integration, and the base for new work
- `feature/OLARIA-<number>`: branches off `develop` and goes back to `develop`
- `release/<version>`: branches off `develop` and goes to `main` and `develop`
- `hotfix/<version>`: branches off `main` and goes to `main` and `develop`

Open pull requests against `develop`. Commit messages follow
[Conventional Commits](https://www.conventionalcommits.org/), such as `feat(core): ...` or
`fix: ...`.

## Releasing

1. In `release/<version>`, update `version` in `Cargo.toml` and the `CHANGELOG.md`
2. Merge into `main` and tag it `v<version>`
3. GitHub Actions builds, tests the installation and publishes the `.deb` to Releases
4. Merge back into `develop`

## License

Unless you say otherwise, any contribution you submit is dual licensed under
[MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE), like the rest of Olaria, with no additional
terms.

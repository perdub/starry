# Starry contributor instructions

- Work on `dev` unless the user requests another branch. Track implementation, acceptance results, and remaining gaps in `PLAN.md`.
- Keep `CONFIGURATION.md`, `starry.example.yaml`, and the CLI examples aligned with the actual YAML parser and runtime behavior. Update them in the same change as any schema or configuration contract change.
- Maintain the user journey in `docs/README.md`, the CLI inventory in `docs/cli.md`, and the corresponding walkthrough when a command or workflow changes. Validate documentation examples in a disposable local configuration and use only fixture addresses.
- Discuss work with the user in Russian. Write CLI messages, errors, help, code comments, and test diagnostics in English.
- Never use the Frankfurt or Netherlands servers, their addresses, or production credentials for testing. Run integration tests in the disposable two-VM GitHub Actions workflow. Temporary local fixtures may cover individual regressions.
- Inspect inventory before changing it. Adoption must preserve container ID and start time. Replacement requires an explicitly selected service and a fresh plan. Never remove an unowned container or delete a user volume.
- Keep secrets out of Git, logs, test fixtures, and generated artifacts. Resolve secret references for execution only. Treat network changes and rollback as part of the same operation.

## Repository layout

- `crates/starry-cli` contains commands, SSH orchestration, and deployment.
- `crates/starry-cli/src/cli/docker.rs` contains Docker plan, apply, adoption, and Compose service installation. Docker inventory conversion lives in `crates/starry-cli/src/cli/docker/import.rs`.
- `crates/starry-cli/src/cli/postgres.rs` and its modules own PostgreSQL provisioning and migration. Keep the two-VM scenarios and `docs/postgres.md` current when changing the contract. Keep source data and refuse to migrate into an occupied database.
- `crates/starry-core` contains the configuration loader, typed schema, Compose rendering, and network model.
- `crates/starry-core/src/tree.rs`, `config.rs`, `network.rs`, and `firewall.rs` define the configuration contract. Check those files before updating examples.
- `crates/starry-agent` contains the Linux service, Unix socket protocol, and Rama listeners. The Docker reconciliation timer is installed by the CLI.
- `scripts/apply-revision.sh` applies a committed configuration snapshot to one host and project. Its inputs are a Starry binary, a Git repository, a revision, a host, and a Compose project. Use `--sync-agent` to commit the healthy snapshot under the same lock as the installed Compose reconciler.
- `scripts/test-qemu.sh` and `.github/workflows/qemu.yml` exercise the two-VM fixture.

## Verification

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked` with current stable Rust. SSH tests require OpenSSH. For changes to provisioning, Compose reconciliation, networking, or GitOps, dispatch `qemu.yml` from a separate acceptance ref. The workflow provisions Ubuntu and Debian guests and generates temporary SSH credentials on the GitHub runner. Record the tested commit, run URL, and observed result in `PLAN.md`. The `dev` push workflow publishes releases. A partial run does not count as acceptance.

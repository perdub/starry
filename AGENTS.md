# Starry contributor instructions

- Work on `dev` unless the user requests another branch. Track implementation, acceptance results, and remaining gaps in `PLAN.md`.
- Keep `CONFIGURATION.md`, `starry.example.yaml`, and the CLI examples aligned with the actual YAML parser and runtime behavior. Update them in the same change as any schema or configuration contract change.
- Discuss work with the user in Russian. Write CLI messages, errors, help, code comments, and test diagnostics in English.
- Never use the Frankfurt or Netherlands servers, their addresses, or production credentials for testing. Run integration tests in the disposable two-VM GitHub Actions workflow. Temporary local fixtures may cover individual regressions.
- Inspect inventory before changing it. Adoption must preserve container ID and start time. Replacement requires an explicitly selected service and a fresh plan. Never remove an unowned container or delete a user volume.
- Keep secrets out of Git, logs, test fixtures, and generated artifacts. Resolve secret references for execution only. Treat network changes and rollback as part of the same operation.

## Repository layout

- `crates/starry-cli` contains commands, SSH orchestration, and deployment.
- `crates/starry-core` contains the configuration loader, typed schema, Compose rendering, and network model.
- `crates/starry-agent` contains the Linux service and Unix socket protocol.
- `scripts/test-qemu.sh` and `.github/workflows/qemu.yml` exercise the two-VM fixture.

## Verification

Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked` with current stable Rust. SSH tests require OpenSSH. For changes to provisioning, Compose reconciliation, networking, or GitOps, run the QEMU workflow and record the run URL and observed result in `PLAN.md`. Use a separate GitHub ref for acceptance while `dev` publishes releases. A partial run does not count as acceptance.

# Nex Kerbal Space Program (NexKSP)

A one-to-one clone of **Kerbal Space Program** (Squad, 2011) built in Rust.

- `crates/nksp-sim` — deterministic simulation core (orbits, physics, staging). Headless, unit-tested, no Bevy.
- `crates/nksp-app` — Bevy shell (rendering, input, UI).

Read **PLAN.md** for the research summary, architecture and milestone roadmap.

## Run

```sh
cargo run -p nksp-app      # M0: spinning Kerbin stand-in + orbit camera
cargo test -p nksp-sim     # simulation-core unit tests
```

Controls (M0): `A/D` yaw, `W/S` pitch, `Q/E` zoom.
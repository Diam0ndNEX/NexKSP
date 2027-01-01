# PLAN — Nex Kerbal Space Program (NexKSP)

A one-to-one clone of **Kerbal Space Program** (Squad, 2011 — "KSP1") in Rust.
Created 2026-12-28. Status: **M0 scaffold in place.**

---

## 1. Goal

Recreate the KSP1 experience: assemble rockets/planes in the VAB/SPH, launch,
reach orbit, fly to the Mun/Minmus/Duna, land, return, recover — with the same
mechanics, numbers and game feel as KSP1. "One to one" means:

- Same **mechanics and constants** (patched conics, atmospheres, part stats, Δv budgets).
- Same **content structure** (stock part catalog, stock Kerbol system, career/tech tree).
- Art starts procedural/simple and is upgraded later — KSP1's actual art is
  proprietary, so pixel-perfect visuals are not the target; feel is.

Reference game: **KSP1** (not KSP2). Mode order: sandbox/science first, full
career later (matches how KSP1 itself is played and tested).

## 2. Research summary — what KSP1 actually is

Sources: KSP wiki & community guides, TV Tropes, and three recent Rust/Bevy
reimplementation design docs (see §3).

**Game structure**
- Three modes: Sandbox, Science, **Career** (funds + reputation + tech tree + contracts).
- Facilities: Space Center (tracking station), VAB (rockets), SPH (planes/boats),
  Launch Pad, Runway, Astronaut Center, Admin.
- Stock system: Kerbol — SUN, Moho, Eve, **Kerbin** (+ Mun, Minmus), Duna (+ Ike),
  Jool (+ five moons), Eeloo, plus comets/asteroids. Kerbin is the Earth-analog
  starter; Mun/Minmus are the Moon-analogs.

**Parts (8 categories)**
1. Command pods (manned/unmanned; crew capacity, electricity).
2. Fuel tanks: liquid fuel + oxidizer, monopropellant (RCS), xenon (ion), solid fuel.
3. Engines: throttle, gimbal, Isp differs sea-level vs vacuum, pressure-dependent Isp.
4. Solid boosters (cannot throttle/restart).
5. Control: RCS thrusters, reaction wheels, SAS, control surfaces, avionics.
6. Structural: decouplers, adapters, struts, fuel lines, service tunnels.
7. Aerodynamic: nose cones, fins, wings, body lift.
8. Utility: landing gear, parachutes, batteries, solar panels, RTGs, radiators,
   crew, science experiments, antennas.

**Physics model (the heart of KSP)**
- **Patched conics / "on rails"**: a vessel in space follows an analytic Keplerian
  orbit around its *dominant* body (the body whose sphere of influence, SOI, it is
  inside). Only ONE gravity source acts at a time — this is why KSP orbits are so
  stable and why SOI transitions feel sudden.
- **Full 6-DOF rigid-body physics** only when: in atmosphere, near surface, or the
  player is actively watching (physics warp collapses to 1x near the ground).
- **Atmosphere**: exponential density model. Kerbin: scale height 5 km, sea-level
  density ≈1.225 kg/m³, hard top at 70 km. Drag = ½·ρ·v²·Cd·A summed per part.
- **Re-entry heating**: heat accumulates with ρ·v³; parts overheat/explode;
  heat shields ablate.
- Staging, throttling, gimballing, RCS, reaction wheels all act through the
  physics layer; part joints have force limits and can fail (vessel splits).

**Flight fundamentals (the skill curve KSP is famous for)**
- Gravity turn: straight up ~10 km → pitch over ~45° → horizontal by ~70 km →
  circularize at apoapsis. Low Kerbin orbit needs ≈ **2.2–2.3 km/s** of Δv
  (≈3.4–4 km/s total from pad incl. gravity/drag losses).
- Navball, apoapsis/periapsis + time-to-apoapsis readouts, maneuver nodes,
  map view with SOI/encounter markers, time warp 1x → 100,000x.
- Hohmann transfers to Mun/Minmus/Duna, plane changes, gravity assists,
  aerobraking, inclined-orbit matching (Minmus).

**Progression**: science from experiments/biomes → tech tree unlocks parts;
contracts pay funds; reputation gates. Save system: persistent DB + per-save
folders; `.craft` vessel files; `.sfs`/`persistent` saves.

## 3. Prior art — what we borrow

| Project | Stack | Lesson taken |
|---|---|---|
| **Kraken Space Program** (2026, Bevy+Rapier) | decompiled KSP1's 9,400-line `Part.cs` god class | Parts = focused ECS components, never a god class. f64 sim + **origin shifting** ("Krakensbane") for planet scale. One module (`render_sync`) owns the f64→f32 boundary. Fixed-timestep determinism; events between systems; systems communicate via events, never hidden coupling. |
| **Open Space Program** (Rust/Bevy) | realism-focused KSP-like | `osp_sim` (headless sim core, SI units, tested without Bevy) / `osp_app` (Bevy shell) split. Real engine behavior: pressure-dependent Isp, ullage, gimbal. |
| **Space Agency** (Rust/Bevy) | sim-first KSP-like | Same `sim_core`/`app` split; deterministic gameplay core separate from rendering. |

**Adopted decisions**
1. Workspace split: `nksp-sim` (headless, deterministic, unit-tested) + `nksp-app` (Bevy shell).
2. f64 simulation coordinates; origin-shift before rendering; single f64→f32 conversion point.
3. Parts are data (components/structs), behavior lives in systems.
4. Fixed 50 Hz physics tick; no frame-rate-dependent math; seeded RNG only.
5. Custom physics (like KSP itself) — **no Rapier in v1**. Rapier only as a later
   option for debris/impacts. Orbital mechanics are analytic (Kepler), not integrated.

## 4. Tech stack

- **Rust** stable — **iPad ARM64 is the primary dev/build machine** (aarch64-unknown-linux-gnu,
  1.101.0, LinuxRunner Ubuntu 24.04; repo at `~/nexksp`); the Windows PC (1.100.1,
  x86_64-pc-windows-msvc, `C:/AI/Projects/Nex Kerbal Space Program`) is a dormant
  backup kept idle to protect basalt. **Bevy 0.20** for
  rendering/ECS/input/UI/audio (wgpu → DX12/Vulkan; cross-platform for free).
- **nksp-sim**: custom deterministic physics — semi-implicit Euler for 6-DOF
  flight, analytic Kepler propagation on rails, RK4 where accuracy demands.
- **serde + TOML/JSON** for saves and the data-driven part catalog (KSP's part
  `.cfg` files are data; ours will be too). Lua modding API = later "maybe".
- **Assets**: procedural meshes + generated textures first; CC0 planet textures
  (e.g. Solar System Scope) later. Nothing external required to run.
- iPad-first target (LinuxRunner ARM64); Bevy keeps Windows/macOS possible later.

## 5. Architecture

### 5.1 Crate layout

```
Nex Kerbal Space Program/
├── PLAN.md            ← this file
├── Cargo.toml         ← workspace
├── crates/
│   ├── nksp-sim/      ← lib: orbital/, physics/, vessel/, staging/,
│   │                    part_defs/, celestial/, atmosphere/, save/
│   └── nksp-app/      ← bin: Bevy shell — render_sync, camera, UI, input
```

### 5.2 Coordinate spaces (from Kraken's DESIGN.md — adopted verbatim in spirit)

```
SOLAR INERTIAL (f64)  →  BODY-FIXED (f64)  →  SIM WORLD (f64, origin-shifted)
                                                      ↓  render_sync.rs ONLY
                                             RENDER WORLD (f32, camera-centered)
```

Rule: **only `render_sync.rs` casts f64→f32**, and only after subtracting the
local origin. Everything else stays f64.

### 5.3 Module rules

- `orbital/` knows nothing about rendering or physics integration.
- Forces flow through a `PendingForces`-style accumulation interface; the
  integrator is the only writer of position/velocity.
- Cross-system communication via events; vessel identity via components, not
  hierarchy at runtime (hierarchy only in save files).
- Unit tests required for anything in `orbital/` (known-answer Kepler tests).

## 6. Roadmap — milestones with exit criteria

| # | Milestone | Exit criterion (playable proof) |
|---|---|---|
| **M0** | Scaffold ✅ | Workspace compiles; window renders Kerbin stand-in + orbit cam; sim-core tests pass. |
| **M1** | **Flight** | A hardcoded 3-stage rocket launches from a pad: 6-DOF physics (thrust, drag, gravity), staging, throttle, basic SAS, crashes/explosions, reaches ~50 km suborbital. |
| **M2** | **Orbit & beyond** | Orbital elements + on-rails propagation; navball + apo/peri display; map view + time warp; SOI transitions; maneuver nodes; **Hohmann to the Mun, land on the Mun, return**. |
| **M3** | **VAB** | Real vehicle assembly: part catalog (~20 stock-equivalent parts), attach nodes + snap, symmetry, mass/TWR/Δv estimates, `.craft`-style save/load, launch from pad with player-built rockets. |
| **M4** | **The world** | Kerbin+Mun+Minmus (+Duna/Ike) with per-body atmospheres, re-entry heating + heat shields, parachutes, landing legs, science collection + vessel recovery, sandbox mode complete. |
| **M5** | **Career-lite** | Tech tree, contracts/mission chain, funds/reputation, Kerbals as crew, tracking station. |
| **M6** | **1:1 polish** | Space planes (per-part lift/drag), docking/rendezvous, SPH + runways, EVA, comets/asteroids, full stock system, audio/music, saves polish. |

Each milestone ends with: `cargo test` green, a playable demo, and a short
dev-log entry in this file (status updates below).

### Status log
- 2026-12-28 — M0 scaffold created (workspace, sim-core skeleton with Kerbin
  constants + atmosphere model + tests, Bevy M0 scene). Research + plan written.
- 2026-12-28 — **M1 sim core built & tested**: planar 6-DOF flight physics
  (gravity, exponential-atmosphere drag with CoP/CoM stability torque,
  thrust, reaction-wheel control, ground contact), vessel/part model with
  staging + KSP-style bottom-up fuel feed and flameout, template 3-stage
  launcher. 6/6 tests green; demo flight apex ≈ 340 km.
  Decisions (user): push to GitHub once M1 is demoable; user will supply KSP1
  game files (exe/GameData) for stat cross-reference; continue through M1–M2
  without pausing. Fuel drain order confirmed against KSP community sources
  (stacked tanks drain bottom-first by default; flow-priority/crossfeed
  tweaks deferred to M3).
- 2026-12-28 — **M1 app integrated**: Bevy launch scene runs the sim core at
  a fixed 50 Hz — rocket visuals with staging rebuilds + engine flames, chase
  camera, HUD (alt/speed/mass/fuel/stage/throttle/SAS), controls (Space stage,
  W/S SAS pitch, Shift/Ctrl throttle, T SAS). `cargo check --workspace` clean,
  6/6 sim tests green, app launched on the laptop.
- 2026-12-28 — **M1 verified running**: app stable on the laptop (Bevy 0.20 /
  Vulkan / RTX 5060). Fixed three Bevy 0.20 API issues: `delta_secs()` is f32;
  hierarchy `.get()`/`set_parent` gone → parts unparented, placed in render_sync;
  B0001 requires `Without<>` for provably disjoint queries (With<A> vs With<B>
  alone is not disjoint). KSP1 reference install located at
  `C:/games/kerbal space program` (Steam build 03187 ≈ 1.12.x): 753 stock part
  .cfg files (exact part stats), Physics.cfg, PartDatabase.cfg,
  Assembly-CSharp.dll (decompilable for behavior reference), OST, saves/Ships
  format references. User reports ~223 files missing vs a full install; nothing
  critical appears absent. Stock body orbital constants not found as .cfg under
  GameData (likely Unity assets) — locate during M2.
- 2026-12-29 — **M2 started: orbital mechanics core**. Added `nksp-sim::orbit`
  (Kepler equation solver, elements <-> state vectors, propagation, apo/peri/
  period, SOI formula) and `nksp-sim::bodies` (Kerbin/Mun/Minmus constants).
  14/14 sim tests green. Mun SMA resolved: the fandom infobox "11 400 000 m"
  contradicts its own period/velocity/SOI; 12 000 000 m is confirmed by all
  three (v = 542.5 m/s, T = 138 984 s, r_SOI = 2 429 559 m reproduce within
  0.1%). Minmus: a = 47 Mm, i = 6°, μ = 1.7658e9. Two transcription bugs
  caught by the roundtrip test: `f64::sin_cos()` returns (sin, cos), and
  clamping an acos *result* to [-1,1] truncates angles > 1 rad.
  Next M2 chunk: 3D orbit/vessel integration (surface flight <-> orbital
  flight), map view, maneuver planning (Hohmann + node UI).
- 2026-12-29 — **M2 chunk 2: on-rails flight + maneuvers**. `nksp-sim` now
  runs the KSP flight-mode machine: `rails::RailsFlight` switches Physics <->
  Rails (atmosphere top, engine thrusting, bound-orbit guard), with patched-
  conic SOI transitions (Mun/Minmus entry + moon exit; flyby capture drops to
  physics since rails is elliptical-only). `flight::step`/atmosphere are now
  parameterized by `Body` (Mun/Minmus airless). `maneuver` adds Hohmann
  planning, phase-angle departure windows, navball-frame maneuver nodes.
  New `template_rocket_orbital` (4-stage). The `full_mission_launch_to_mun_soi`
  test flies the whole chain: launch -> gravity turn -> staging -> circular
  parking orbit -> phase-angle wait -> Hohmann burn -> 26,700 s transfer ->
  Mun SOI capture (arrival prediction error 117 km). 25/25 sim tests green.
  Bugs found and fixed on the way (all documented in-code):
  1. `elements_from_state` lost periapsis orientation for *equatorial*
     orbits (lan degenerates to 0, argp fell to 0) — eccentric equatorial
     orbits re-propagated rotated; argp now carries the full +X->periapsis
     angle when the node vector vanishes.
  2. Planning must use the *position* angle (argp + M), not mean anomaly —
     added `maneuver::true_angle`; near-circular orbits carry a noisy argp
     from the tiny eccentricity vector, so mean_angle != position angle.
  3. `flight.rs` pitch is the *inertial* nose angle from +X, not from local
     vertical — "prograde" = velocity direction tracked per tick (a fixed
     PI/2 target points retrograde near apoapsis ~pi from the launch site).
  4. Circularization cutoff must be tight (~3 km peri-vs-apo): at transfer
     distances ~90 km of apoapsis error per m/s of local-velocity error, so
     residual e ~ 0.02 misses the Mun entirely.
  Next M2 chunk: Mun landing + return (surface flight near moons), navball/
  map-view UI + time warp in the app, then M3 (VAB).
- 2026-12-29 — **1:1 scope + stage 3 (exact data) started.** User clarified
  the goal: a true one-to-one copy of KSP1, everything the same — the install
  is the spec, nothing invented. (a) Stock config layer copied verbatim into
  `game-data/` (1,033 text files: 753 part cfgs, TechTree.cfg, contracts,
  science, Physics.cfg, PartDatabase.cfg; binary art stays in the install).
  (b) `tools/parse_gamedata.py` indexes them: `game-data-index/parts.json`
  (564 PART configs — name, category, tech node, cost, mass, modules,
  resources, English titles; spot-checked: noseCone 240, LV-T45 1200/1.5t)
  and `techtree.json` (63 nodes, 81 edges; graph validated: all nodes
  reachable from start, 19 multi-parent nodes = KSP's tech web).
  (c) Art pipeline proven: `tools/extract_textures.py` (UnityPy) —
  2,201 Texture2D objects inventoried; Kerbin 8K ScaledSpace maps, Mun
  4K surface map, 4K GalaxyTex skybox extract to PNG cleanly. Planet art
  layout: Kerbin ScaledSpace300/301, NewMunSurfaceMap*, per-body PQS
  terrain materials, GalaxyTex_* skybox. (d) .NET SDK installing (winget)
  for ilspycmd — next: decompile Assembly-CSharp.dll for exact body
  constants + part behaviors, replacing wiki-derived values.
- 2026-12-29 — **Stage 4: real stock parts** (commit 1ab5b47). Demo
  rockets rebuilt from real GameData stats via `tools/gen_part_stats.py`
  → `part_stats.rs` (564-part catalog): Mainsail/Wolfhound/Cheetah
  engines, S3-14400/7200/3600 tanks, TD-18 decouplers, Mk1 pod. Dual-Isp
  `EngineDef` (atmosphereCurve key 0 = vacuum / key 1 = sea level —
  confirmed across 20+ stock cfgs); per-stage TWR optimization; Mun SOI
  mission test green. 25/25.
- 2026-12-29 — **Stage 5: real stock atmosphere + 4-stage Mun stack**
  (commit de11086). Kerbin's curve-driven atmosphere decoded from
  sharedassets9 (21-key pressure + 9-key temperature FloatCurves, Unity
  Hermite evaluation, ideal-gas density chain) → machine-generated
  `atmo.rs` via `tools/gen_atmo_rs.py`; replaced the 5 km exponential
  approximation (real air is 1.4-2.5x denser at 5-40 km). `atm_ratio`
  is now pressure-driven per the decompiled `ModuleEngine`. The denser
  air cost the 3-stage E5 ~160 m/s of circularization margin (measured
  428 available vs 584 required) → added a dedicated 4th stage
  (Cheetah + S3-3600, ~2.2 km/s, ~3.5x margin), parking orbit 100→80
  km. Full mission green: launch → orbit → circularize → Hohmann → Mun
  SOI capture. 31/31.
- 2026-12-29 — **Stage 6: save/load in KSP's ConfigNode format.**
  `sfs.rs`: faithful ConfigNode parser/serializer, verified 1:1 against
  the user's install (reference files copied to `testdata/`: scenario
  save + craft file); implements the decompiled `PreFormatConfig`
  comment/trim/brace rules, CRLF + tab layout, KSP G9 float formatting,
  and the loose-header craft-file model (implicit anonymous root).
  `save.rs`: `RailsFlight` ↔ KSP vocabulary (`pid`/`sit`/`met`/
  `ORBIT{SMA,ECC,INC,LPE,LAN,MNA,EPH,REF}`/`PART` blocks with
  `istg`/`dstg` staging + `RESOURCE`), plus two documented extension
  blocks (`NEXSTATE` = exact resume state, `NEXPART` = inline part defs
  until the M3 catalog). `Vessel` gains a persisted KSP-style `pid`.
  Tests: parses both real KSP reference files; exact round-trip;
  save → load → resume bit-identical through 100 s of autopilot flight.
  40/40. Next: M3 VAB — part placement UI on top of this save layer.
- 2026-12-29 — **M3 step 1: full stock parts catalog** (commit 8ed0b4e).
  `tools/gen_catalog.py` → machine-generated `catalog.rs`: 506 deduped
  stock parts (52 engines, 34 pods, 33 decouplers, 5 parachutes) with
  category/cost/tech/mass/fuel/engine data from `parts.json`; KSP cfg
  masses are tons → converted to kg. Tests embedded in the generated
  file so they survive regeneration.
- 2026-12-29 — **M3 step 2: VAB domain logic** (`vab.rs`).
  `build_vessel(name, specs)` builds a `Vessel` from catalog parts in
  VAB placement order (root first) with KSP-faithful staging: specs
  carry `Part.inverseStage` (0-based, -1 = passive, **higher fires
  earlier** — verified against the install's own `Ariane 5.craft`
  (Mainsail+SRBs istg=3 = liftoff, boosters 2, fairing 1, Poodle+core
  decoupler 0 = upper stage last) and `Bug-E Buggy.craft` (all passive
  parts -1)). Separation model matches the tested template: decouplers
  drop at their own press; everything else drops when the nearest
  decoupler above fires. `summarize()` = the VAB panel (part count,
  mass, cost, fuel, stage presses, liftoff TWR). Geometry: the ten E5
  parts reproduce `template_rocket_orbital` exactly; the rest get
  documented per-category approximations until .mu mesh extraction.
  Equivalence test: the E5 Mun stack rebuilt from the catalog matches
  the template's totals (mass/fuel/thrust) and staging semantics.
  49/49. Next: M3 step 3 — the Bevy VAB UI (parts list, placement,
  stage +/- assignment) on top of `vab.rs`.
- 2026-12-29 — **M3 step 3: VAB screen** (`nksp-app/src/vab_ui.rs`).
  The app now boots into the Vehicle Assembly Builder: 506-part stock
  catalog browsable by 18 categories (paged, 8/page), root-first
  placement, per-part stage ± (KSP `inverseStage` semantics, clamped
  -1..15), remove/clear, live build summary (parts/mass/cost/fuel/
  stage presses/liftoff TWR via `vab::summarize`), and LAUNCH — which
  builds the vessel, swaps the sim's placeholder, despawns the editor
  and spawns the flight scene (ground/pad/camera/HUD). Flight systems
  gate on `GameMode`; `update_hud` takes `Option<Res<HudTexts>>`
  because the resource only exists after launch (parameter validation
  runs before the in-body mode gate). Bevy 0.20 notes: `Interaction`
  is deprecated-but-working (kept for full World access in the click
  system); `despawn_recursive` is gone → `despawn_children() +
  despawn()`; `ResMut::reborrow` now returns `Mut` → `as_mut()`.
  Smoke-run: window up, 20 s stable, no panic. 53/53 (49 sim + 4 UI).
  Next: M3 step 4 — drag-attach + 3D craft preview (needs .mu meshes),
  then EVA/docking.
- 2026-12-29 — **Dev environment moved to the iPad.** User decision:
  everything (edits, builds, tests, git) runs on the iPad (LinuxRunner
  Ubuntu 24.04 ARM64, 8 GB RAM, 9 cores) so the PC stays idle and
  basalt (22 GB) is never RAM-starved again. Installed on the iPad:
  passwordless sudo, curl, python3.12, gcc 13/make, Rust 1.101.0 +
  rustfmt/clippy. Primary repo copy: `~/nexksp`; the PC copy
  (`C:/AI/Projects/Nex Kerbal Space Program`) is a dormant backup.
  Pitfalls: iOS suspends LinuxRunner when the app is backgrounded →
  SSH and ALL tools go dark (disk persists; cargo resumes
  incrementally) — keep the app foregrounded during long builds.
  LinuxRunner under-reports RAM to sysinfo → `RUSTUP_IO_THREADS=8`
  (set in ~/.bashrc). GitHub token set up 2026-12-29 (fine-grained PAT
  for `Diam0ndNEX/NexKSP` in `~/.git-credentials`, chmod 600); pushes
  verified with a real push + `ls-remote` read-back.
  The KSP install (`C:\games\kerbal space program`) and the decompiled
  dump are PC-only; art-stage extraction (.mu meshes, textures) needs
  PC access or assets committed into the repo.
- 2026-12-29 — **M4 chunk 1: re-entry heating + parachutes (sim side).**
  `tools/gen_thermal.py` → machine-generated `thermal.rs`: per-part
  `maxTemp`/`emissiveConstant` for all 564 parts (9 fall back to 2000 K,
  346 to ε 0.8 — documented in the file header), 6 heat shields flagged,
  `ChuteSpec` table for the 5 stock parachutes (stowed/semi/full drag,
  deploy pressure/altitude/speed, `chuteMaxTemp`). `heating.rs`:
  ρ·v³ convection + Stefan-Boltzmann radiation + damage above each
  part's stock maxTemp + shield clamp/ablation; constants documented as
  tunables until the decompiled `Part.cs` (PC-only) can be checked.
  `parachutes.rs`: Stowed→Semi→Fully state machine gated by the real cfg
  values + overspeed auto-cut + thermal burn-through; a deployed chute
  REPLACES its part's drag in `Vessel::cda()` (KSP ModuleDragModifier
  semantics); `deploy_all` for the spacebar action. Parts now carry
  `temperature_k`/`damage`/`shield_mass_kg`/`chute_state` (initialised
  in `vessel::part` + `save.rs`; temperature/damage are not part of the
  KSP save format). `flight::step` drives both each tick. 15 new tests
  (4 heating + 5 thermal + 6 parachutes); one heating test re-scenarioed
  after finding HeatShield1's real maxTemp is 3300 K (the gentle 20 km
  case leaves it under limit by design — the test now uses a steeper
  entry where depletion → burn-through actually happens).
  Remaining M4: landing legs + splashdown/touchdown, science collection,
  vessel recovery, per-body atmosphere polish; then the app-side chute
  indicator.
- 2026-12-29 — **M4 chunk 1 fix: parachute arming model.** The first
  parachute implementation armed every attached chute unconditionally:
  the templates' Mk16s semi-deployed during the slow early climb
  (alt < 1000 m, v < 500 m/s), fully deployed below 120 m/s, and their
  500 m² of drag anchored the rockets (~2 km apex instead of 45+ km;
  the mission rocket burned dry at 4.2 km; the save round-trip diverged
  because `chute_state` is not in the SFS format and the reloaded chute
  never re-armed above 1000 m). Stock semantics (community-verified:
  KSP forum + MechJeb source) are **arm-then-deploy**: a chute arms only
  when its stage is active AND altitude ≤ deployAltitude; an armed chute
  deploys on pressure. Implemented: `chute_state == None` = unarmed;
  `step_parachutes` arms on `Part.ignited` (the flag `fire_stage` sets —
  and the save format carries, so arming survives save/load) + the
  altitude gate; `deploy_all` force-arms + semi-deploys (spacebar).
  Templates keep their chutes unstage-tagged (`preferredStage
  PARACHUTESTAGE` analogue: they arm only when the player stages to
  them). 6 chute tests updated/extended.
- 2026-12-29 — atmosphere curve keys eyeballed (closes the carried
  "tail 14 pressure keys never checked" item): all 21 pressure keys
  strictly decreasing 101.325 → 0 kPa with smooth exponential decay
  (sea-level scale height ~6.7–8.5 km, consistent with N₂/O₂ at 288 K)
  and widening key spacing; temperature curve Earth-like (288.15 K SL →
  216.65 K tropopause at 8.8 km → 270.65 K stratopause region →
  186.95 K mesopause at 68.8 km). `t_sl_k` 287 vs the curve's 288.15 K
  first key is expected: 287 feeds the analytic lapse-rate branch
  (287/70000, asserted in tests) which Kerbin never takes. No anomalies;
  the embedded monotonicity/keyframe-exact tests already guard both
  curves.
- 2026-12-29 — **M4 chunk 2: landing (sim side).** Machine-generated
  `tools/gen_gear.py` → `gear.rs`: every stock part with a
  `ModuleWheelBase` (14 parts — LT-1/2/5 legs, 6 wheel families, 5
  rover wheels) with wheelType, ModuleWheelDamage impact/stress
  tolerances, ModuleWheelSuspension maxLoad/springRatio/damperRatio and
  the part-level `crashTolerance` read from the raw cfgs (the recorded
  `path` is repo-root-relative — generator bug fixed before emitting;
  note stock file names ≠ internal part names: `GearMedium.cfg`
  declares `GearSmall`). New `landing.rs`: `LegState` machine
  (`toggle_legs`/`step_legs`, 1 s transients — documented
  approximation, clips are PC-only art), `resolve_touchdown`
  (deployed legs absorb impacts up to a documented 20 m/s tunable;
  otherwise the strictest attached part's `crashTolerance` governs,
  default 8 m/s when the cfg omits it — stock values cluster 6–15);
  `alt < 0` → Splashdown — **unreachable on the bare sphere until the
  M6 terrain/ocean mask exists** (branch unit-tested, documented).
  Wiring: `Part.leg_state` (gear-family parts start Retracted),
  `Vessel.{landed,splashed,destroyed}`; `flight::step` resolves contact
  in the ground-constraint block at the inward radial speed (before the
  constraint cancels it), landed vessels rest and lift off when engine
  thrust exceeds local weight; `save.rs` round-trips the flags +
  `legState` (NEXPART extension). 11 new tests (6 landing + 4 gear
  embedded + 1 save round-trip) → **75/75 green**. Also: one-off
  `cargo fmt` across the tree (the repo was never formatted; the
  landing commit carries it). Remaining M4: vessel recovery,
  app-side chute/leg indicators. *(recovery done in chunk 4)*
- 2026-12-29 — **M4 chunk 3: science data layer.**
  `tools/gen_science.py` → `science_defs.rs`: all 18 stock
  `EXPERIMENT_DEFINITION`s from the install's `ScienceDefs.cfg`
  (id, resolved English title from the #autoLOC comment, baseValue,
  scienceCap, dataScale, requireAtmosphere/requireNoAtmosphere,
  situationMask, biomeMask). New `science.rs`: situation bits
  (SrfLanded=1 … InSpaceHigh=32, cfg header authoritative),
  `situation_mask()` implementing the stock corridors — FlyingLow/High
  split at `flyingAltitudeThreshold` 18 km, InSpaceLow/High at
  `spaceAltitudeThreshold` 250 km (both `CelestialBodyScienceParams`
  class defaults, wiki-verified 2026-12-29), plus the wiki escape-rule
  (atmospheric flight on an escape trajectory ⇒ In Space Low);
  `available()` (stock `situationMask & mask != 0`); `ScienceStore`
  with a simplified award (base × multiplier, capped at scienceCap —
  the full data/transmission pipeline needs the PC-only decompile).
  Biomes unmodelled until M6; per-body multipliers default 1.0
  (overrides PC-only); persistence deferred to the science UI/economy
  chunk. 5 new tests → **80/80 green**.
- 2026-12-29 — **M4 chunk 4: vessel recovery.** `recovery.rs`:
  `recover(&RailsFlight) -> RecoveryReport` (vessel name, mass,
  science/funds hooks). Documented simplifications: no economy yet
  (funds 0 — stock recovery scales with part cost/entryCost, which the
  catalog carries for the M5 economy chunk); no experiment behaviour
  yet (science 0 — `ScienceStore` is the bank they will feed); KSP
  allows recovering any built vessel, pre-launch ones simply pay
  nothing. 2 new tests → **82/82 green**. **M4 sim-side list complete**
  (landing, science, recovery); remaining M4: per-body atmosphere
  polish + app-side chute/leg/landing indicators.
- 2026-12-29 — **M4 chunk 5: app-side indicators (flight HUD).**
  Three new HUD lines driven by the M4 sim state: **Status**
  (DESTROYED/SPLASHDOWN/LANDED/PRELAUNCH (pad)/FLYING — the pad rule
  matches `save::situation`'s LANDED class), **Chutes x/y out (n cut)
  · Legs x/y out** (blank when the vessel carries neither), and
  **Peak temp** (blank below 400 K). `G` toggles gear/legs via
  `landing::toggle_legs` (app convenience — stock binds gear to
  action groups, not a fixed key; documented in the header). Hint
  line updated. Verified by the workspace gate (nksp-app compiles
  under `cargo test --workspace`).
- 2026-12-29 — **M4 chunk 6: per-body atmosphere polish (wiki
  bodies).** `bodies.rs` gains **Kerbol** (root: μ 1.1723328e18, SOI ∞),
  **Eve** (μ 8.171730229211e12, atmo 90 km), **Duna** (μ 3.0136321e11,
  atmo 50 km, +PROGRESSION) and **Jool** (μ 2.82528004209995e14 —
  verified via escape velocity 9704.4 m/s — atmo 200 km), all
  wiki-sourced and cross-checked (fandom/kerbalpowers/KSPConstants/
  ksptot agree on μ, surface gravity, SOI, escape velocity); Eve's
  90 km depth uses the game value (the fandom's 96 708.6 m is the
  5e-6-atm tail cutoff); Jool's rotation period is contradictory
  between wikis (noted). 3 new tests (heliocentric Laplace SOI within
  0.5%, atmosphere depths, μ/r² consistency) → **85/85 green**.
  Atmosphere *curve models* for these bodies stay `atmo: None`
  (sharedassets9 decode is PC-only — documented); Laythe and the
  remaining inner-system bodies are a follow-up.
- 2026-12-29 — **M4 exit criteria met.** Remaining M4 follow-ups
  (documented, non-blocking): (a) **Ike** skipped — the KSPConstants
  dump is internally inconsistent for it (Laplace SOI with Minmus as
  primary gives ~8.2e6 m vs the dump's 1.05e6 m; μ/surface-gravity
  cross-check fine) — needs the PC decode or a better source;
  (b) curve models for Eve/Duna/Jool (PC-only); (c) science
  *behaviour* (experiment parts awarding through `ScienceStore`) is
  M5-adjacent; (d) M6 terrain/ocean mask for splashdown.
- 2026-12-29 — **M5 chunk 1: tech tree (data + domain logic).**
  `tools/gen_techtree.py` parses the stock `TechTree.cfg` (63 RDNodes;
  `#autoLOC` titles/descriptions resolved) → `tech_tree.rs` (id/title/
  description/cost/parents/any_to_unlock/pos/scale; 3 embedded tests:
  shape, any/all distribution 39/24, reachability from start). Stock
  unlock semantics verified (Fog-Of-Tech docs + KSPDocsSite):
  `anyToUnlock=true` (stock default) = ANY parent suffices (stock
  example: Stability needs Basic Rocketry OR Engineering 101);
  `false` = ALL parents (e.g. nuclearPropulsion). `tech.rs`:
  `TechState` (start unlocked at fresh career), `researchable()`
  (any/all rule), `research()` spends node cost from `ScienceStore`
  (new `spend()`), typed `TechError` (UnknownNode/AlreadyUnlocked/
  NotResearchable/InsufficientScience), `researchable_ids()` for the
  R&D UI. 5 new tests using real stock node pairs → **93/93 green**.
  Part gating (`TechRequired`) is the M5 chunk-2 candidate and is
  fully data-backed: **353/359 part cfgs carry it** (the only ones
  missing it are the 5 Prebuilt EVA/flag parts — available from the
  start — and VariantThemes.cfg, not a part). *(An earlier "8 files"
  note was a glob artifact: two-level glob vs the three-level
  Parts/<Category>/<Part>/<file>.cfg layout.)*
- 2026-12-29 — **M5 chunk 2: VAB tech gating.** `vab.rs`:
  `part_unlocked()` + `unlocked_parts()` — the catalog's existing
  `tech` field (from `TechRequired`, 353/359 parts) gates the VAB
  list: `""`/`"start"` available from the beginning, node ids need
  the node unlocked, `"Unresearcheable"` (PotatoComet/PotatoRoid)
  never research-available (documented). 2 new tests on real stock
  parts (mk1pod/fuelTankSmallFlat/PotatoRoid/Decoupler_1) →
  **95/95 green**. App-side VAB wiring waits for the career-state
  chunk (the app has no TechState resource yet).
- 2026-12-29 — **M5 chunk 3: career economy state.** `career.rs`:
  `CareerState` with the stock `GameParameters.CareerParams` defaults
  (KSPDocsSite + persistent.sfs samples verified: StartingFunds
  25 000, StartingReputation 0, all multipliers 1, TechTreeUrl =
  our TechTree.cfg path). `earn_funds`/`spend_funds` (gain/loss
  multipliers, zero floor, refusal on insufficient funds),
  `change_reputation` (separate gain/loss multipliers, clamped
  ±1000 per the wiki). 3 new tests → **98/98 green**. Documented
  scope: SFS persistence follows when the stock persistent.sfs
  career keys are verified (PC/online); recovery payouts wait for
  the M6 distance model (stock refund scales with distance from the
  recovery site: pad/runway 100%, KSC 98%, else distance-based).
- 2026-12-30 — **M5 chunk 4: contracts data layer.**
  `tools/gen_contracts.py` → `contract_defs.rs` (machine-generated,
  tests embedded): all **19 stock contract type templates** from
  `game-data/Squad/Contracts/Contracts.cfg` (ARM, Base, Flag, Grand,
  ISRU, Progression, Recovery, Satellite, Science, Sentinel,
  CometDetection, Station, Survey, Test, Tour, CometSample,
  RoverConstruction, VesselRepair, OrbitalConstruction) + Mission
  Control **weight dynamics** (`WEIGHTS`: default 30, min 10, max 90,
  accept +12, decline −8, withdraw −2/−1, avg available 10). Field
  presence varies per type (verified), so sparse fields are
  `Option`s; **Survey uses `Default*` key names** (aliased to the
  `Base*` schema); type-specific params are captured path-qualified
  in `extra_numeric`/`extra_bool` (strings skipped — documented;
  runtime generation will extend the generator). Spot values verified
  against the cfg (Flag: deadline 2130, advance 23 000, reward 58 000,
  rep 14/7; ARM solar-ejection extras). → **100/100 green**. Also
  fixed two carried warnings (`INSPACELow` non-upper-case allow,
  dead `tick_count` in rails.rs). Runtime contract *generation*
  (random planets/orbits/difficulty from templates) is the next
  chunk; SFS persistence of active contracts follows the career
  chunk.
- 2026-12-30 — **M5 chunk 5: runtime contract generation.**
  `contracts.rs`: stock semantics verified against KSPDocsSite
  (`Contracts.ContractSystem`, `Contracts.Contract`) + the stock
  multiplier table (DMagic forum post via ContractConfigurator wiki):
  `Prestige` (Trivial/Significant/Exceptional = 1.00/1.25/1.50 —
  the cfg's own comments confirm the easy/medium/hard mapping), the
  full 17-body reward multiplier table (Kerbin 1.0 … Eeloo 10.0),
  the stock 10-state machine, `generate()` (template × prestige ×
  body multipliers; seeded offer-expiry draw within the template's
  [expire_min, expire_max]), `WeightBook` (int weights per stock
  `ContractWeights`, +12/−8/−2/−1 outcome adjustments clamped to
  [10, 90], `WeightedContractChoice`-style pick), and a seeded
  xorshift64* (stock `GenerateContract` is seed-driven; no `rand`
  dependency). 5 new tests → **105/105 green**. Documented scope:
  the reputation-driven offer-count curve (`GameVariables.
  GetContractCounts`) waits for the PC-only `GameVariables` code;
  objective parameters (waypoints, survey ranges) wire into the
  template extras in a later chunk.
- 2026-12-30 — **M5 chunk 6: Kerbal crew (traits + roster).**
  `tools/gen_traits.py` → `trait_defs.rs` (machine-generated, tests
  embedded): the 4 stock EXPERIENCE_TRAITs from
  `game-data/Squad/Experience/Traits.cfg` (Pilot/Engineer/Scientist/
  Tourist) with #autoLOC-resolved titles/descriptions and their full
  EFFECT lists (19 effects; per-level `modifiers` + `level` captured).
  `kerbal.rs`: `START_ROSTER` (Jebediah/Bill/Bob/Valentina Kerman —
  wiki-verified; the roster is code-side, not cfg), `Kerbal` with
  per-trait levels, and the pure-data effect helpers
  `gee_tolerance()` / `science_return_multiplier()` (five cfg values
  map to levels 1–5, level 0 ⇒ base 1.0 — documented assumption,
  PC decode will confirm). 5 new tests → **110/110 green**.
  Documented scope: the experience→level curve and effect
  application semantics live in PC-only code (`KerbalExperience`);
  experience gain, level-ups, training and tourist funds behaviour
  are follow-ups.
- 2026-12-30 — **M5 chunk 7: tracking station (registry).**
  `tracking.rs`: `TrackedVessel` (pid/name/situation via
  `save::situation`/dominant body/mass/crew names/altitude),
  `TrackingStation` registry (insert-or-replace by pid, remove on
  recovery, get/list/count/contains) and `snapshot()` from a live
  `RailsFlight`. Stock semantics documented: every built/launched
  vessel appears (pad reads LANDED), recovery removes the entry
  (recovery.rs is the payout side — the app chunk wires both),
  docking merge keeps one entry (follow-up). Crew names carried but
  unassigned (Vessel has no crew field yet — kerbal.rs wiring is a
  follow-up). 3 new tests → **113/113 green**.
- 2026-12-30 — **M5 chunk 8: app-side career wiring.**
  `main.rs` inserts `TechState::new()` (start-only) +
  `CareerState::new()` (stock 25 000 funds / 0 rep) as resources; the
  flight HUD gains Funds + Reputation lines. `vab_ui.rs`: the parts
  catalog is now tech-gated (`filtered`/`filtered_idx` take the
  `TechState`; a stale click on a locked part is rejected with an
  error line) — closing the "VAB shows all 506 parts" gap. New test
  `tech_gating_hides_locked_parts` (composites part hidden in a fresh
  career, appears after researching the tree). Verification: the
  workspace gate (`cargo test --workspace`) is the authority — bevy
  was still compiling on the iPad when this chunk landed.
- 2026-12-30 — **M5 chunk 9: science behaviour (experiment collect).**
  Closes the M4 follow-up "experiments awarding through ScienceStore":
  `science::collect(store, exp, situation, multiplier)` — the
  situation-mask gate (stock greys invalid experiments out) +
  immediate banking via `award`. Simplified stock pipeline documented
  (transmit-vs-recovery split deferred — the full `ScienceExperiment`
  pipeline is PC-only). 2 new tests → **115/115 green**.
- 2026-12-30 — **M5 chunk 10: contract objectives and completion.**
  `contracts.rs`: `ContractEvent` (Launched/ReachedOrbit/Landed/
  SplashedDown/ScienceCollected/VesselRecovered), `ContractInstance::
  accept/apply/payout/penalty` + `progress` field. Generic
  event-count completion model (documented simplification — stock's
  per-type rules and the Survey prestige-tier waypoint counts 1/2/3
  wire from the generated extras in a follow-up): body-aware events
  advance active contracts; reaching the type target completes and
  pays the pre-scaled rewards through `CareerState` (gain/loss
  multipliers + clamps). 4 new tests → **119/119 green**.
- 2026-12-30 — **M5 chunk 11: career persistence (CAREER + SCENARIO
  nodes).** Stock layout decoded from three independent persistent.sfs
  samples + KSPDocsSite: `CAREER` (starting values + gain/loss
  multipliers) + `SCENARIO {Funding/Reputation/ResearchAndDevelopment}`
  (live funds/rep/sci + unlocked `Tech` entries — `RDTech.State` is
  {Unavailable, Available}, stock persists unlocked nodes only).
  `save.rs`: `career_to_nodes`/`career_from_nodes`/`CareerPersistence`;
  `tech.rs`: `TechState::restore` (unknown ids skipped, dedup).
  ScienceGainMultiplier/RepLossDeclined written as stock constant 1
  (documented gap). 2 new tests → **121/121 green**.
- 2026-12-30 — **M5 chunk 12: career persistence in the app save flow.**
  New `nksp-app/persistence.rs`: `save_career`/`load_career` write and
  read the career triple (`GAME` + `CAREER` + `SCENARIO×3` roots via
  `sfs::to_sfs`/`sfs::parse`, atomic tmp+rename) to `persistent.sfs`
  in the CWD (stock-shaped name; stock path is
  `<game>/saves/default/persistent.sfs`). `main.rs`: loads at startup
  (fresh stock defaults on missing/corrupt save, warning on stderr),
  saves after `app.run()` returns (stock writes persistent.sfs on
  quit). `ScienceStore` inserted as a resource; banked `points`
  round-trip as the R&D scenario's `sci`. Vessel/facility saving
  deferred — the flight vessel is a launch placeholder, stock saves
  every vessel. 3 new app-side tests (round-trip, missing save,
  missing CAREER); chunk 8's VAB-gating test and these run in the
  full-workspace gate for the first time.
- 2026-12-30 — **M5 chunk 13: R&D / tech-tree screen.** New
  `nksp-app/rd_ui.rs`: draws the stock tree from `tech_tree::NODES`,
  node boxes coloured by `node_state` (locked / researchable /
  unlocked / selected), select-then-research gated on banked
  science, `format_tech_error` surfaced on the HUD error line; the
  VAB gains an R&D button (`GameMode::Rd`, `ActionKind::OpenRd`).
  `short_title` truncates long node titles to the node-box width.
- 2026-12-30 — **M5 chunk 14: Mission Control / contracts screen.**
  New `nksp-app/contracts_ui.rs`: `ContractManager` holds the seeded
  offer list (`contracts::generate`) and the accepted contracts,
  renders each offer's prestige/body-scaled reward, advance and
  deadline, accepts/declines via `contracts::accept`/`decline`, and
  shows a career HUD (funds / rep / completed / failed). Launching
  fires `ContractEvent::Launched` → `apply_event`, which advances
  active contracts (payout on completion, penalty on failure). The
  VAB gains a MISSION CONTROL button (`GameMode::Contracts`).
- 2026-12-30 — **M5 chunk 15: tracking station screen.** New
  `nksp-app/tracking_ui.rs`: `TrackingRegistry` wraps
  `tracking::TrackingStation`; entering the screen snapshots the
  current vessel (`RailsFlight::new` + `tracking::snapshot`:
  pid / name / situation / mass / altitude around Kerbin) and
  registers it, then renders the tracked-vessel list. The VAB gains
  a TRACKING STATION button (`GameMode::Tracking`).
- 2026-12-30 — **M5 code-complete (chunks 12–15).** Committed as one
  unit — verified green together; the intermediate per-chunk app
  states were not individually compiled. Full-workspace gate green:
  **nksp-sim 121 + nksp-app 22 = 143 tests, 0 failures**. Playable
  demo = the Windows x64 build (CI). Remaining M5 items are
  cosmetic/deferred: stock tech-tree connection lines, per-type
  contract objective decoding, vessel+facility saving.
- 2026-12-30 — **M6 chunk 1: tech-tree connection lines + node
  selection.** The R&D screen now draws stock-style connection lines
  between parent/child nodes (`tree_edges` resolves every `parents`
  link; `line_bar` yields a centre-pivoted rotated bar per segment,
  Bevy UI rotating about a node's centre; `spawn_edges` draws them
  beneath the boxes). Also fixes a latent defect: node boxes had
  `RdNode` + `Interaction` but no `RdAction`, which the click query
  requires, so clicking a node never selected it. Nodes now carry
  `RdAction(Select(id))`; `RdNode` becomes a unit marker (its id
  payload was never read). Gate green: **nksp-sim 121 + nksp-app 26 =
  147 tests, 0 failures** (+4 line-geometry tests).
- 2026-12-30 — **M6 chunk 2: DejaVu Sans default font (tofu fix).**
  Bevy's bundled default (`FiraMono-subset.ttf`) is a *subset* that
  lacks `·`, `—`, `◀`, `▶`, `…`, `→`, `×`, `±`, `°`, `⚠`, `§` —
  they rendered as tofu (□) boxes across every screen (VAB part
  rows, R&D, tracking). KSP's own UI font is packed inside Unity
  assets (no loose .ttf in the install to lift), so the fix embeds
  DejaVu Sans (full Unicode coverage) via `include_bytes!` and
  installs it at `Assets<Font>`'s `AssetId::default()` — the slot
  every default `TextFont` (`Handle::<Font>::default()`) resolves
  to — replacing the subset. Baked into the binary, so dev, CI, and
  the shipped Windows exe render identically. Gate green:
  **nksp-sim 121 + nksp-app 26 = 147 tests, 0 failures**.
- 2026-12-31 — **Phase 1 #1 (commit A): save/resume the flight vessel + scene.**
  First chunk of the approved ROADMAP.md. `persistence.rs` rewritten to
  save/load the full game state: the career triple PLUS the current scene
  (Vab/Flight) and — in flight — the whole vessel (parts, staging,
  throttle, position/velocity) via the stock `save.rs` SFS machinery
  (`flight_from_parts` → `RailsFlight` → `flight_to_nodes`). On boot the
  game resumes into the saved flight (throttle/SAS restored) or opens the
  VAB; a corrupt vessel degrades gracefully to the VAB instead of bricking
  the career. New `B` key (`return_to_space_center`) despawns the flight
  scene + rebuilds the VAB so the player is never stranded mid-flight.
  `save.rs`: `vessel_to_node` made `pub`. ROADMAP.md added. Build was
  interrupted by an iOS VM suspend (SSH dropped); recovered via watchdog.
  Gate green: **nksp-sim 121 + nksp-app 28 = 149 tests, 0 failures**
  (+2 persistence tests).
- 2026-12-31 — **Phase 1 #1 (commit B): VAB design library — save/load
  `.craft` designs.** New `nksp_sim::designs`: stock-layout `.craft`
  serialization (loose `ship`/`version`/`description` headers + one
  `PART {name, istg}` block per part — the layout stock KSP writes, read
  by the existing `sfs` parser; verified against the reference craft
  file). Part names resolve through the catalog on load — unknown parts
  are errors, not silent drops. Documented deviation: no `pos`/`rot`
  (the VAB is a linear stack; the 3D editor arrives in Phase 2). New
  `nksp-app` `designs` module: 8 fixed slots under `Ships/VAB/`
  (`design-N.craft`), atomic tmp+rename writes, `Ok(None)` for missing
  slots — slots not free names (no text input in the app yet; named
  libraries arrive with the SPH hangar, Phase 1 #4). VAB UI gains a
  DESIGN LIBRARY section (slot ◀▶ + live saved/empty status + SAVE/LOAD
  buttons; feedback via the error label). `VabPartSpec` gains
  `PartialEq, Eq`. Gate #20 green first try: **nksp-app 32 + nksp-sim
  128 = 160 tests, 0 failures** (+11: round-trips, stock-format
  parsing, LF tolerance, unknown-part/name errors, missing-slot None,
  dir creation, slot naming). ROADMAP.md item 1 ticked (facilities =
  documented no-op — the app has no facility model).
- 2026-12-31 — **DPI fix: the UI fills the window at any display
  scaling.** PC verification of commit B exposed a pre-existing bug:
  the user's PC runs 200% scaling (AppliedDPI=192), and Bevy multiplies
  every `Val::Px` by the window scale factor — the 1280x720 design
  space overflowed the 640x360-logical viewport, so everything right of
  x=640 (the VAB right panel: BUILD SUMMARY, LAUNCH, R&D, DESIGN
  LIBRARY) was laid out off-screen and invisible. Found by pixel-scanning
  the captured window (pure-Python PNG decode; vision analysis alone is
  unreliable on the dark UI). Fix: `sync_ui_scale` sets Bevy's `UiScale`
  resource to `1 / window.scale_factor()` (write-only-on-change); Bevy
  multiplies UiScale by the camera scale factor, so design px map 1:1 to
  physical px on any display. Gate #21 green: 160 tests unchanged.
- 2026-12-31 — **Phase 1 #2 complete: the career loop closes.** Two
  commits. (a) `6a71d3d` — the generic "N events" contract model is
  replaced by stock-style per-type objectives for all 19 types
  (`ContractEvent` gains ReachedOrbit/Landed/SplashedDown/
  ScienceCollected/VesselRecovered/PartsTested/RecordFlight +
  `VesselInfo`; `apply_event` judges each type against its cfg
  extras; `Launched` is demoted to a prerequisite). (b) This chunk —
  the event plumbing: new `nksp-app::flight_events` module with a
  per-flight `FlightWatch` (reset on launch; primes from the saved
  state on resume so past milestones never re-fire) emitting
  ReachedOrbit (bound orbit with periapsis above the surface),
  Landed/SplashedDown (edge-triggered touchdowns), RecordFlight
  (stock cfg thresholds: 2 500 m/s, 100 km downrange great-circle);
  an `R`-key science run (`science::collect` on the situation mask,
  first available experiment — part-bound experiments are a
  follow-up); a VAB TEST PARTS button (aggregate PartsTested); and
  a tracking-station RECOVER VESSEL button paying stock-scaled
  funds — `nksp_sim::recovery` gains the distance model verified
  against the decompiled `VesselRecovery` (part value × lerp
  0.98→0.1 over the launch-site half-circumference, 1.0 within
  100 m; part costs resolve by catalog name then title). Documented
  approximations: Kerbin-only events (single-body app), name-based
  flag/wheel detection (`PartDef` has no category), template-rocket
  parts partially resolve against catalog titles. Gate #22 green:
  **183 tests (sim 143 + app 40), 0 failures** (+12: recovery
  economy ×5, flight-milestone logic ×7). ROADMAP.md item 2 ticked
  with the interplanetary limitation noted.
- 2027-01-01 — **Phase 1 #3–#7: the functional game is complete.**
  One batch (gate #24): **#3 docking & rendezvous** — `nksp_sim::docking`
  (relative motion, gentle-contact dock 3 m / 2 m/s, momentum-
  conserving merge with stage remapping) + tracking-station PLACE
  TARGET (passive 120 km circular-orbit target, blue visuals, HUD
  range/closing line). **#4 spaceplanes** — `PartDef.lift_area_m2`
  + `VesselState::on_runway` (winged craft launch horizontally),
  linear-AoA lift with stall clamp + CoP pitch torque in flight.rs,
  R.A.P.I.E.R `air_breathing` thrust scaling with atmosphere, wing
  lift-area table in vab.rs, `liftAreaM2`/`airBreathing` save fields
  (optional, back-compatible). **#5 EVA** — `nksp_sim::eva` (E
  launches/boards the kerbal from a command pod; MNSI-class jetpack
  with fuel burn, W/S thrust tilt, Space toggle, ground contact +
  drag; point-entity approximation of stock's KerbalEVA FSM).
  **#6 asteroids/comets + water** — water was already live (ocean =
  alt < 0, documented); `nksp_sim::asteroids` (vis-viva eccentric
  orbits, energy-conserving propagation) + PLACE ASTEROID + 100 m
  encounter notification. **#7 sound & music** — `tools/gen_audio.py`
  generates the WAV assets (engine rumble loop throttle-driven,
  impact/splash/stage one-shots on state edges, 32 s Am–F–C–G music
  loop; M mutes). ROADMAP.md items 3–7 ticked with the documented
  approximations.

## 7. Constants (Kerbin, KSP wiki values)

| Constant | Value |
|---|---|
| Radius | 600,000 m |
| μ (GM) | 3.5316×10¹² m³/s² |
| Surface gravity | 9.81 m/s² |
| Atmosphere | curve-driven (decoded from the install's sharedassets9): 21 pressure keys + 9 temperature keys, ideal-gas density chain; ρ(0) = 1.22498 kg/m³, top 70 km — see machine-generated `atmo.rs` |
| Day | 21,600 s (6 h) |
| SOI radius | 84,159,286 m |

TODO at M2/M4: verify Mun/Minmus/Duna/Jool constants against the wiki
(KSP wiki fetch was flaky today; values in code are marked accordingly).

## 8. What we need (from the user)

**Nothing blocking.** Everything in M0–M4 is code + procedural art.
Optional inputs that would help:
1. Any assets you want used (3D models, textures, music) — otherwise all procedural/CC0.
2. Whether to push the repo to GitHub (e.g. `Diam0ndNEX/NexKSP`) or keep it local.
3. If you have KSP1 installed and want exact part-stat cross-checks, point me at
   the install (GameData folder) — otherwise wiki values suffice.

## 9. Risks

- **Bevy 0.20 API churn** — pinned in Cargo.toml; upgrade deliberately, not transitively.
- **Physics feel** — KSP's feel comes from tuned constants; budget time for tuning passes in M1/M2.
- **VAB UI complexity** — the editor is half the game; M3 is the biggest single chunk.
- **f32/f64 boundary bugs** — mitigated by the single-conversion-point rule (§5.2).
- **Scope** — full 1:1 (career, contracts, EVA, space planes, all bodies) is
  KSP1's 15-year content depth; the roadmap reaches 1:1 *feel* incrementally,
  sandbox-first.
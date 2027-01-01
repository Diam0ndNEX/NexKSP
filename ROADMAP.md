# NexKSP Roadmap

> Approved by the user 2026-12-30 ("Yes"). This is the phase plan; the
> technical status log lives in PLAN.md. Tick items as work lands.

Ground rules (agreed):

- Order: finish the functional game first (Phase 1), then the visual pass (Phase 2).
- Rust stays the core (speed/sim). Other tools where Rust is weak: Python
  (data/codegen), C#/.NET AssetRipper (extract KSP's Unity-bundle art).
- Art comes from the real KSP files on the PC — extracted, not reinvented.
- Every step verified: tests → gate → commit → CI → install on PC → screenshot.

## Phase 1 — finish the functional game (~40% left)

Goal: a complete, saveable, playable KSP clone. Each item = one chunk
(build → tests → gate → commit → CI → PC install → verify), ordered by what
makes it a real KSP.

- [x] 1. **Save rockets** — persist built VAB designs + launched vessels + facilities.
- [x] 2. **Finish the career loop** — all 19 contract types completable + recovery payouts (launch-site distance model).
  Per-type objective rules (`6a71d3d`) + in-flight emitters (orbit /
  touchdown / science / records / part tests / recovery) + stock-scaled
  recovery funds. Limitation: the app flies a single Kerbin-centric
  vessel, so only Kerbin-body contracts complete in game; Mun/Minmus/
  Duna targets wait for interplanetary flight (item 6 / phase 1 #6).
- [x] 3. **Docking & rendezvous** — docking ports, two vessels meeting, merging into one ship. *(v1: `nksp_sim::docking` — relative motion, gentle-contact dock (3 m / 2 m/s), momentum-conserving merge with stage remapping; tracking-station PLACE TARGET button spawns a passive 120 km target; auto-dock on contact. Documented approximations: reference-point proximity stands in for 3D port alignment; the target is not persisted across saves.)*
- [x] 4. **Spaceplanes + SPH** — lift/drag for wings, control surfaces, air-breathing engines; spaceplane hangar + runway. *(v1: `PartDef.lift_area_m2` + `VesselState::on_runway` — winged craft launch horizontally; linear-AoA lift (stall-clamped, CoP-applied pitch torque) in flight.rs; R.A.P.I.E.R `air_breathing` thrust scales with atmosphere; wing lift area table in vab.rs. Documented: no control-surface parts exist in the catalog — fins provide stability via the CoP/CoM torque, as in stock.)*
- [x] 5. **EVA** — kerbals spacewalking and returning. *(v1: `nksp_sim::eva` — E launches/boards the kerbal from a command pod; MNSI-class jetpack with fuel burn, W/S thrust tilt, Space toggle; ground contact + drag; documented point-entity approximation of stock's KerbalEVA FSM.)*
- [x] 6. **Asteroids/comets + water** — special targets; ocean/terrain mask so splashdown works. *(Water: already live — `landing.rs` resolves ocean = altitude < 0 (Kerbin sea level is the 0 m reference; documented approximation, PQS terrain is PC-only). Asteroids: `nksp_sim::asteroids` — eccentric-orbit passive bodies (vis-viva placement, energy-conserving propagation); tracking-station PLACE ASTEROID button; encounter notification inside 100 m. Documented: v1 asteroids are rendezvous targets, not docking targets (no port aboard); equatorial orbits only; contract-objective integration is a follow-up.)*
- [x] 7. **Sound & music** — engine/impact/UI audio + KSP-style music. *(v1: `tools/gen_audio.py` generates the assets (44.1 kHz WAVs, pure stdlib): engine rumble loop (throttle-driven volume + playback rate), impact/splash/stage/click one-shots on state edges, and a 32 s Am–F–C–G ambient music loop; `M` mutes. Documented: synthesized stand-ins — stock's actual audio banks need the game-data extraction (Phase 2).)*

*Done when:* you can build, save, launch, dock, fly a spaceplane, walk on the
Mun, complete any contract, and reload it all — with sound.

## Phase 2 — make it look like KSP (from the real game files)

Goal: close the "looks bad" gap using KSP's actual art.

- [ ] 0. **Prove extraction first** — AssetRipper over KSP's Unity bundles → one real part (Mk1 pod) model + texture → convert to glTF/PNG → render in Bevy. De-risks the whole approach.
- [ ] 1. **Launch site** — rocket standing vertical on a real pad + launch tower/clamp; real terrain (not the flat plane); sky/atmosphere gradient; sun + shadows.
- [ ] 2. **Real part models** — swap the colored primitives for extracted KSP meshes + textures.
- [ ] 3. **UI closer to KSP** — restyle VAB/HUD; extract KSP fonts/sprites if possible.
- [ ] 4. **Atmosphere polish** — clouds, stars, reentry glow, exhaust.

*Done when:* the flight scene reads as KSP, not a prototype.

## Status log

- 2026-12-30: plan approved; starting Phase 1 #1 (save rockets).
- 2026-12-31: Phase 1 #1 complete — commit A (`74f5e73`) saves/resumes
  the flight vessel + scene; commit B adds the VAB design library
  (`Ships/VAB/design-N.craft`, 8 slots, stock `.craft` layout).
  Facilities: documented no-op — the app has no facility model.
- 2026-12-31: Phase 1 #2 complete — per-type contract rules
  (`6a71d3d`: the generic event-count model replaced by stock-style
  per-type objectives for all 19 types) + the event-plumbing chunk
  (flight-milestone emitters: orbit / touchdown / splashdown /
  records / science runs / part tests / vessel recovery; tracking-
  station RECOVER pays stock-scaled funds — part value × the
  launch-site distance factor, verified against the decompiled
  `VesselRecovery`). Kerbin-only limitation documented on the item.
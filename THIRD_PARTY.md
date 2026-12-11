# Third-party code

## Electrical SQLite storage

- [SQLite](https://sqlite.org/copyright.html) is public domain. Native builds
  use `rusqlite` 0.43 (MIT) and bundled SQLite via `libsqlite3-sys`.

## solidcore (Apache-2.0)

[solidcore](https://github.com/tangency-labs/solidcore), a Rust port of
NVIDIA's USD BRep SMLib and SM_API (Copyright (c) 2020-2026 NVIDIA
CORPORATION & AFFILIATES, Apache-2.0).

- Vendored crates `crates/step-export` and `crates/solidcore-record` (the
  Part 21 parser, STEP geometry and units readers, the neutral B-rep model and
  its ISO 10303-21 writer), with their `LICENSE` and `NOTICE`. What was copied
  and changed is in `crates/step-export/VENDORED.md`.
- `src/io/step_import.rs`: the readers for `SURFACE_OF_REVOLUTION`,
  `SURFACE_OF_LINEAR_EXTRUSION`, `OFFSET_SURFACE`, `RECTANGULAR_TRIMMED_SURFACE`,
  the Bezier, uniform and quasi-uniform B-splines (their implied knots),
  `PARABOLA`, `HYPERBOLA`, `PCURVE`, `POLY_LOOP`/`FACETED_BREP`, `VERTEX_LOOP`
  and uncertainty units follow solidcore's `solidcore-record/src/step/read.rs`
  and `units.rs`; the reader's caps follow its `p21.rs`, and the seeded panic
  fuzz test its `solidcore-step/tests/panic_fuzz.rs`.
- `src/io/step.rs`: the kernel body to STEP model adapter follows
  solidcore's `step-export/src/brep_to_model.rs`.
- `tests/fixtures/step/solidcore/*.step`: the STEP fixtures of
  `crates/solidcore-step/tests/fixtures/`, unchanged.
- `examples/step_eval.rs` writes the `eval FILE --json-out OUT` form that
  Solidcore's `bench/step/run.py` reads; no Solidcore code is copied.

## Open BIM Suite (LGPL-3.0-or-later)

[Open BIM Suite](https://github.com/OpenAEC-Foundation/open-bim-suite)
v2026.46.5, `src/drawing.rs`: the floor-plan sectioning in
`src/ifc_plan/section.rs` is adapted from it and distributed under GPL-3.0
(LGPL-3.0 section 2(b)).

## acadrust (MPL-2.0)

`vendor/acadrust` contains the complete tracked source of
[acadrust](https://github.com/hakanaktt/acadrust) at
`0ae3e9a9abe616487665b7fa60facb9a36aac916` (package 0.6.9), with its original
`LICENSE` and `THIRD_PARTY_NOTICES.md`. Origin/checksums and the local change are
in `vendor/acadrust/VENDORED.md` and `OCS_UPSTREAM_SHA256.json`.

The only production change emits the typed DXF HEADER `$ISOLINES` group 70;
eight custom codec probes and three app IO probes accompany the proposal.
The isolated codec red/green does not certify app/browser integration, legal
compliance or distribution approval. Release packaging must preserve the license
and notices and identify how recipients obtain the modified corresponding source.

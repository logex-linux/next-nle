# Shared Contracts

This package is the single source of truth for cross-agent data and control protocols.

## Source of truth

- `schemas/*.schema.json` — authoritative draft-07 JSON Schemas.
- `src/generated/*.ts` — generated from the schemas; never edit by hand.
- `rust/src/**` — manually aligned Rust types with serde and fixture tests.
- `fixtures/*.valid.json` — canonical positive examples.
- `fixtures/*.invalid.json` — negative examples that must be rejected.

## Protocols

1. `project.schema.json` — project manifest, canvases, tracks, clips, anchors, cue-to-SFX, variants.
2. `command.schema.json` — serializable `EditorCommand`, all-or-nothing transactions, typed conflict errors.
3. `rpc-mcp.schema.json` — JSON-RPC 2.0 methods and `core / motion / full` MCP tool tiers.
4. `shot-library.schema.json` — parameterized Vibe Motion shot definitions and continuity contracts.
5. `quality-audit.schema.json` — frames, motion windows, contact sheets, final freeze, and QC evidence.

## v1.1 additive surface

Contract version `1.1.0` remains backward compatible with `1.0.0` fixtures. New optional project fields include `checkpoints`, clip `linkGroupId`, source-out bounds, MG `anchorRefs`, and explicit `handoffIn` / `handoffOut`. New command bodies cover ripple insert/remove/trim and checkpoint upsert/remove. New public RPC methods cover composite compilation, media probe/proxy/cache ingest, and asynchronous export start/status.

`CommandClip` must preserve every schema-defined field plus unknown extension fields. Optional absent fields must be omitted during serialization rather than emitted as `null`.

## Time representation

All timeline time is signed 64-bit integer microseconds. The wire format is a base-10 decimal string so JavaScript does not lose precision. Use `parseI64Micros` / `formatI64Micros`; Rust exposes `I64Micros`.

## Change process

1. Add a proposed change to `docs/SYNC.md`.
2. Obtain Agent C approval and decide the contract version bump.
3. Update schemas, fixtures, Rust types, and generated TypeScript.
4. Run `npm run contracts:generate`, `npm run contracts:validate`, `npm run typecheck`, and `cargo test --workspace`.
5. Record the approved version and evidence in `docs/SYNC.md`.

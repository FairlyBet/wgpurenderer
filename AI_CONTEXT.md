# AI Context: WGPURenderer

Instructions for models working on this project.

## Read this first

**Start with [docs/README.md](docs/README.md).** The architecture lives there,
one document per layer. This file holds working rules only, not architecture.

Key documents:
- [docs/00-overview.md](docs/00-overview.md) — core idea and principles;
- [docs/04-shader.md](docs/04-shader.md) — how a shader and its input are declared;
- [docs/90-decisions.md](docs/90-decisions.md) — what has been decided, and why;
- [docs/91-wgpu30-notes.md](docs/91-wgpu30-notes.md) — wgpu 30 pitfalls.

## Current state

The project is in the design stage. The code under `wgpurenderer/src` is the
previous, CPU-driven iteration and is being replaced. **Do not extend or fix
it.** What gets carried over and what gets deleted is listed in
[docs/92-migration.md](docs/92-migration.md).

## Rules

1. **Decisions in `90-decisions.md` are not revisited mid-task.** If you think
   one is wrong, say so explicitly and propose a new journal entry — do not
   quietly work around it in code.

2. **Do not probe device capabilities at runtime.** Bindless is a hard
   precondition, checked once when the device is created. There must be no
   `if supports(...)` branches in the code.

3. **Verify wgpu facts against the sources, not from memory.** Versions move
   fast and search results lag behind. Local sources:
   `~/.cargo/registry/src/*/wgpu-types-30.0.1/`, `.../naga-28.0.0/`.
   Everything already verified is recorded in `91-wgpu30-notes.md`.

4. **No per-draw state changes.** No `set_bind_group`, no `set_vertex_buffer`
   between draws. What differs between objects is data in buffers.

5. **Inside the core, performance outweighs convenience.** Avoid cloning
   buffers and redundant API calls. `Rc<RefCell<..>>` on a hot path is a
   reason to reconsider the design.

## Style

- **Line endings**: LF only. Enforced by `.gitattributes` and `rustfmt.toml`.
- **Errors**: `Option` and `Result`. `cold_panic` is for unrecoverable logic
  errors only.
- **Math**: `glam`. For GPU structs use `Vec3A` and `Mat4` — `Vec3` and `Mat3`
  have layouts that do not match WGSL (see `04-shader.md`).
- **GPU structs**: `#[repr(C)]` plus `#[derive(GpuStruct)]`.
- **Documentation**: document public items. If a change touches the
  architecture, update the matching file under `docs/`; record any significant
  decision in `90-decisions.md`.

# 91 · wgpu 30: возможности и ловушки

> Целевая версия: **wgpu 30.0.1** (30.0.0 — 2026-07-01, 30.0.1 — 2026-08-21),
> naga **28.0.0**. Проверено 2026-09-21.

Справочник по тому, чем мы располагаем. Отмечено, что используется в нашей
архитектуре, а что просто есть на полке.

## Ломающие изменения 28 → 30, которые задевают нас

- **Push constants заменены на immediates** (29.0). Единый `immediate_size`
  в `PipelineLayoutDescriptor` вместо per-stage диапазонов, в WGSL —
  `var<immediate>`, в пассе — `set_immediates()` без указания стадий.
- **`get_current_texture()` возвращает `CurrentSurfaceTexture`** — enum,
  а не `Result`. `Suboptimal` не является ошибкой.
- **`bind_group_layouts: &[Option<&BindGroupLayout>]`** — в лэйауте
  допустимы дырки. То же для `VertexState::buffers` в 30.0. Мы этим
  пользуемся: шейдер без `group(1)` законен.
- **Error scopes стали thread-local и возвращают guard**:
  `let s = device.push_error_scope(..); let e = s.pop().await;`
- `enumerate_adapters` теперь `async`.
- `max_inter_stage_shader_components` → `max_inter_stage_shader_variables`
  (считаются локейшены, а не скаляры).
- `MipmapFilterMode` — отдельный тип от `FilterMode`.
- `WriteOnly<[u8]>` вместо `&mut [u8]` для write-only маппинга.
- `@builtin(primitive_index)` требует `enable primitive_index;` в шейдере.

## Ловушки, проверенные по исходникам

### Дефолтные лимиты запрещают bindless

```rust
// wgpu-types-30.0.1/src/limits.rs
max_binding_array_elements_per_shader_stage: 0,
max_binding_array_sampler_elements_per_shader_stage: 0,
max_immediate_size: 0,
```

Поднимать явно при создании устройства, иначе ошибка приходит поздно
и невнятно. См. [01-core.md](01-core.md).

### `@builtin(draw_index)` из WGSL недоступен

Фича `SHADER_DRAW_INDEX` существует, но в naga 28 `BuiltIn::DrawID`
достижим только из GLSL- и SPIR-V-фронтендов:

```rust
// naga-28.0.0/src/common/wgsl/to_wgsl.rs:195-202
Bi::BaseInstance | Bi::BaseVertex | Bi::CullDistance
| Bi::PointSize | Bi::DrawID | Bi::PointCoord
| Bi::WorkGroupSize => return None,
```

Обходится через `instance_index` + `first_instance`, см.
[06-draw.md](06-draw.md) и решение D-06.

### Раскладка `glam` не совпадает с WGSL для `Vec3` и `Mat3`

`glam::Vec3` выровнен по 4, WGSL `vec3<f32>` — по 16. `glam::Mat3` занимает
36 байт, WGSL `mat3x3<f32>` — 48. Использовать `Vec3A` и `Mat4`.
См. [04-shader.md](04-shader.md).

### immediates не меняются между дро в multi-draw

Ставятся один раз на пачку. Всё, что различается по дро, — через буфер.

### Storage-текстуры не собираются в bindless-массив

Тип в WGSL включает формат (`texture_storage_2d<rgba16float, write>`),
единого массива не существует. См. [03-bindless.md](03-bindless.md).

## Что мы используем

| Возможность | Где |
|---|---|
| `IMMEDIATES` | константы пачки |
| `TEXTURE_BINDING_ARRAY` + non-uniform indexing + partially bound | `group(0)` |
| `BUFFER_BINDING_ARRAY`, `STORAGE_RESOURCE_BINDING_ARRAY` | массивы буферов |
| `INDIRECT_FIRST_INSTANCE` | per-draw адресация |
| `MULTI_DRAW_INDIRECT_COUNT` | GPU-culling без readback |
| `LoadOp::DontCare` | пассы с гарантированным покрытием |
| `PIPELINE_CACHE` | дисковый кэш пайплайнов |
| `TIMESTAMP_QUERY` (+ inside encoders / passes) | профилирование |
| `Option` в `bind_group_layouts` | шейдеры без `group(1)` |

`multi_draw_indirect` фичи не требует — только
`DownlevelFlags::INDIRECT_EXECUTION`.

## Что есть на полке и пригодится позже

**Меш-шейдеры** (29.0). `EXPERIMENTAL_MESH_SHADER`, плюс `..._MULTIVIEW`
и `..._POINTS`. Task + mesh стадии, payload между ними, per-primitive выходы,
полная поддержка в WGSL. Vulkan нативно, Metal и DX12 тоже. В пассе —
`draw_mesh_tasks`.

**Ray tracing.** `EXPERIMENTAL_RAY_QUERY` (inline RT, самый практичный путь),
`EXPERIMENTAL_RAY_TRACING_PIPELINES`, `EXPERIMENTAL_RAY_HIT_VERTEX_RETURN`,
`SHADER_BARYCENTRICS`, процедурные AABB-геометрии,
`ACCELERATION_STRUCTURE_BINDING_ARRAY`. В 30.0 добавлен доступ к raw-хэндлам
и pNext-цепочкам Vulkan.

**Compute.** `SUBGROUP` / `SUBGROUP_VERTEX` / `SUBGROUP_BARRIER` (размеры
субгрупп переехали из `Limits` в `AdapterInfo`), `SHADER_F16`, `SHADER_F64`,
`SHADER_INT64`, атомики f32 и int64, `TEXTURE_ATOMIC`,
`EXPERIMENTAL_COOPERATIVE_MATRIX` (тензорные ядра),
`VERTEX_WRITABLE_STORAGE`, `MEMORY_DECORATION_COHERENT` / `..._VOLATILE`.

**Текстуры и вывод.** `TEXTURE_COMPONENT_SWIZZLE` (перестановка каналов
на уровне вью — убирает шейдерные варианты под разные раскладки),
HDR через `SurfaceConfiguration::color_space` и `Display::display_hdr_info`,
`EXTERNAL_TEXTURE`, NV12 и P010, `MULTISAMPLE_ARRAY`, компрессия
BC / ETC2 / ASTC, `DUAL_SOURCE_BLENDING`, `CLIP_DISTANCES`,
`DEPTH_CLIP_CONTROL`, `CONSERVATIVE_RASTERIZATION`.

**Multiview.** `MULTIVIEW` теперь на всех бэкендах, плюс `SELECTIVE_MULTIVIEW`
с битовой маской слоёв (`multiview_mask`) — каскады теней и VR за один пасс.

**Прочее.** `PASSTHROUGH_SHADERS` (готовый SPIR-V / DXIL / metallib мимо naga),
внешняя память (`VULKAN_EXTERNAL_MEMORY_WIN32` / `_FD` / `_DMA_BUF`),
`VULKAN_GOOGLE_DISPLAY_TIMING`, noop-бэкенд для юнит-тестов валидации без GPU,
`PIPELINE_STATISTICS_QUERY`, много `const fn default()` для сборки
дескрипторов в `const`, публичные `validate_device_descriptor`
и `validate_texture_descriptor`.

## Источники

- [wgpu CHANGELOG](https://github.com/gfx-rs/wgpu/blob/trunk/CHANGELOG.md)
- [wgpu 30.0.1 · FeaturesWGPU](https://docs.rs/wgpu/30.0.1/wgpu/struct.FeaturesWGPU.html)
- [wgpu 30.0.1 · FeaturesWebGPU](https://docs.rs/wgpu/30.0.1/wgpu/struct.FeaturesWebGPU.html)
- [wgpu 30.0.1 · RenderPass](https://docs.rs/wgpu/30.0.1/wgpu/struct.RenderPass.html)
- Локальные исходники: `wgpu-types-30.0.1/src/{features,limits}.rs`,
  `naga-28.0.0/src/{common/wgsl/to_wgsl.rs,front/wgsl/}`

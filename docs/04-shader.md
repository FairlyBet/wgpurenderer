# 04 · Shader — интерфейс шейдера

> Статус: `СПРОЕКТИРОВАН` · Слой: L1 · Модули: `shader/`, `wgpurenderer-macros`

Центральный документ. Он отвечает на вопрос «как описывается код шейдера
и вход к нему». Остальные слои обслуживают то, что описано здесь.

## Что делает

Связывает WGSL-код с типизированным описанием его входных данных и превращает
эту пару в пайплайн.

## В чём идея

Источник истины разделён:

- **Rust отвечает за данные.** Структуры объявляются один раз, на Rust.
  WGSL-объявления с корректными паддингами генерируются из них.
- **WGSL отвечает за логику.** Тело шейдера пишется руками, никакой
  кодогенерации выражений и никакого eDSL.

Так снимается главный источник тихих багов — расхождение раскладки структуры
между Rust и WGSL, — и при этом не теряется выразительность шейдерного кода.

Шов между двумя мирами проверяется **на этапе компиляции Rust**, а не в рантайме.

## Из чего состоит

| Элемент | Ответственность |
|---|---|
| `#[derive(GpuStruct)]` | раскладка данных: WGSL-текст структуры + проверка офсетов |
| `#[derive(Shader)]` | интерфейс: BGL для `group(1)`, прелюдия, размер immediates |
| `PreludeBuilder` | склейка финального исходника WGSL |
| `PipelineCache` | `PipelineKey -> RenderPipeline`, плюс дисковый `PIPELINE_CACHE` |

## `#[derive(GpuStruct)]`

Генерирует три вещи:

1. `impl bytemuck::Pod` — через проверку, а не слепо.
2. Константу с WGSL-текстом структуры, с явными паддингами по правилам std430.
3. **Compile-time assert'ы, что Rust-офсеты совпали с WGSL-офсетами.**

Третий пункт — причина, по которой дерайв вообще существует.

### Правила раскладки std430

| Тип WGSL | Размер | Выравнивание |
|---|---|---|
| `f32`, `u32`, `i32` | 4 | 4 |
| `vec2<f32>` | 8 | 8 |
| `vec3<f32>` | 12 | **16** |
| `vec4<f32>` | 16 | 16 |
| `mat4x4<f32>` | 64 | 16 |
| `mat3x3<f32>` | **48** (3 колонки по 16) | 16 |

Для структуры: выравнивание — максимум по полям, размер — округление вверх
до этого выравнивания. Для массива: шаг элемента — размер, округлённый
вверх до выравнивания элемента.

### Мины

| Тип | Rust (`glam`) | WGSL | Итог |
|---|---|---|---|
| `Vec3` | размер 12, **выравн. 4** | размер 12, **выравн. 16** | ❌ расходится |
| `Vec3A` | размер 16, выравн. 16 | — | ✅ подходит |
| `Mat3` | 3 × `Vec3` = 36 байт | 48 байт | ❌ расходится |
| `Mat4` | 64, выравн. 16 | 64, выравн. 16 | ✅ подходит |

Увидев `Vec3` или `Mat3` в поле, дерайв **обязан выдать ошибку компиляции**
с текстом «используй `Vec3A` / `Mat4` / добавь `_pad: u32`», а не молча
сгенерировать битую раскладку. Это тот класс багов, который в рантайме
проявляется как искажённая геометрия и ищется полдня.

### Пример

```rust
#[derive(GpuStruct)]
#[repr(C)]
pub struct PbrMaterial {
    pub base_color: Vec4,           // off  0
    pub emissive:   Vec3A,          // off 16
    pub albedo:     TextureHandle,  // off 32, в WGSL — u32
    pub normal:     TextureHandle,  // off 36
    pub metallic:   f32,            // off 40
    pub roughness:  f32,            // off 44
}   // size 48, align 16 — совпадает с обеих сторон, проверено при компиляции
```

## `#[derive(Shader)]`

```rust
#[derive(Shader)]
#[shader(source = "shaders/pbr.wgsl", vs = "vs_main", fs = "fs_main")]
pub struct Pbr {
    #[storage(read)]  materials: Slab<PbrMaterial>,
    #[storage(read)]  instances: Slab<InstanceData>,
    #[storage(read)]  draws:     GpuVec<DrawInfo>,
    #[immediate]      push:      PbrPush,
}
```

Генерирует:

- `BindGroupLayout` для `group(1)` — выведен из типов полей, руками не пишется;
- WGSL-прелюдию шейдера: объявления структур и биндингов;
- типизированный билдер бинд-группы — собрать её неправильно нельзя
  по построению, потому что типы полей и есть контракт;
- `immediate_size` для `PipelineLayoutDescriptor`.

Меш-шейдеры вписываются сюда же: меняется только набор стадий в атрибуте
(`task` / `mesh` вместо `vs`), интерфейсный слой не меняется. Поэтому
в описание геометрии нельзя зашивать «вершинный буфер плюс индексный».

## Сборка исходника WGSL

```
1. enable-директивы
2. движковая прелюдия:  group(0) — Frame, binding_array, хелперы
3. прелюдия шейдера:    сгенерированные struct'ы + group(1) + var<immediate>
4. тело .wgsl           — пишется руками
```

Пользователь пишет только пункт 4 и видит всё остальное как уже объявленное.

```wgsl
// --- 3, из дерайвов ---
struct PbrMaterial { base_color: vec4<f32>, emissive: vec3<f32>, _pad0: u32,
                     albedo: u32, normal: u32, metallic: f32, roughness: f32 }
struct DrawInfo    { material: u32, instance: u32, _pad: vec2<u32> }
@group(1) @binding(0) var<storage, read> materials: array<PbrMaterial>;
@group(1) @binding(1) var<storage, read> instances: array<InstanceData>;
@group(1) @binding(2) var<storage, read> draws:     array<DrawInfo>;

// --- 4, руками ---
@vertex
fn vs_main(@builtin(vertex_index) vi: u32,
           @builtin(instance_index) ii: u32) -> VsOut {
    let d    = draws[ii];              // per-draw адресация, см. 06-draw.md
    let inst = instances[d.instance];
    var out: VsOut;
    out.clip = frame.view_proj * inst.model * vec4(positions[vi], 1.0);
    out.draw = ii;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let m = materials[draws[in.draw].material];
    return tex(m.albedo, 0u, in.uv) * m.base_color;
}
```

## Простой случай

```rust
#[derive(Shader)]
#[shader(source = "shaders/mandelbrot.wgsl", vs = "fullscreen", fs = "fs_main")]
pub struct Mandelbrot {
    #[immediate] push: MandelbrotPush,   // center: Vec2, zoom: f32, iters: u32
}
```

Ноль слэбов, ноль бинд-групп, ноль геометрии, `draw(0..3, 0..1)`.
`group(1)` просто отсутствует — в wgpu 30 это законно, поле
`bind_group_layouts` принимает `Option`. Абстракция не протекает
в простой случай, и это проверка всего дизайна.

## Что такое материал

```rust
let mat: Handle<PbrMaterial> = pbr.materials.insert(PbrMaterial { .. });
// mat.index() -> u32, уезжает в DrawInfo
```

Типа `Material` в ядре движка **не существует**.

Состояние пайплайна — не свойство материала, а часть ключа:

```rust
PipelineKey = (ShaderId, RenderState, TargetLayout)
```

Непрозрачный и полупрозрачный варианты одного шейдера — это два пайплайна,
и в коде это видно явно, а не спрятано в поле материала.

## Кэш пайплайнов

- В памяти: `PipelineKey -> RenderPipeline`.
- На диске: фича `PIPELINE_CACHE`, сериализуемый кэш скомпилированных
  пайплайнов. Главный способ убрать фризы при первом появлении объекта
  в кадре, когда вариантов шейдеров становится много.

## Открытые вопросы

- Hot-reload WGSL: при выбранной схеме перегенерация прелюдии требует
  пересборки Rust. Вариант — прелюдия пишется на диск при сборке,
  тело перечитывается в рантайме.
- Варианты шейдера (`#ifdef`-подобное): через `override`-константы WGSL
  или через отдельные записи в `PipelineKey`?
- Валидация тела шейдера против прелюдии через naga на этапе сборки
  (`build.rs`), чтобы опечатка в WGSL ломала сборку, а не запуск.

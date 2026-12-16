# 01 · Core — контекст, устройство, поверхность

> Статус: `СПРОЕКТИРОВАН` · Слой: L0 · Модуль: `core/`

## Что делает

Инициализирует wgpu, проверяет, что адаптер тянет требуемый набор возможностей,
и владеет поверхностью вывода. Это единственное место, где движок разговаривает
с платформой.

## В чём идея

Bindless — не опция, а предусловие. Поэтому проверка возможностей происходит
**один раз при старте и жёстко**: либо адаптер подходит, либо движок не
запускается с внятным сообщением о том, чего именно не хватило. Дальше по коду
нет ни одной проверки `if supports(...)`.

Вторая идея: дефолтные лимиты wgpu запрещают bindless (см. ниже), поэтому
запрос лимитов — не формальность, а часть контракта.

## Из чего состоит

| Тип | Ответственность |
|---|---|
| `Context` | `Instance`, `Adapter`, `Device`, `Queue`; создание и владение |
| `DeviceRequirements` | требуемые фичи и лимиты одним местом |
| `CapabilityReport` | что адаптер умеет; при несовпадении — человекочитаемая ошибка |
| `Surface` | конфигурация, ресайз, получение кадра, презентация |

## Требования к устройству

```rust
required_features:
      Features::IMMEDIATES
    | Features::INDIRECT_FIRST_INSTANCE
    | Features::TEXTURE_BINDING_ARRAY
    | Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
    | Features::PARTIALLY_BOUND_BINDING_ARRAY
    | Features::BUFFER_BINDING_ARRAY
    | Features::STORAGE_RESOURCE_BINDING_ARRAY
    | Features::MULTI_DRAW_INDIRECT_COUNT
```

| Фича | Зачем именно она |
|---|---|
| `IMMEDIATES` | константы пачки без буфера и без бинд-группы |
| `INDIRECT_FIRST_INSTANCE` | per-draw адресация через `first_instance` — несущий механизм, см. [06-draw.md](06-draw.md) |
| `TEXTURE_BINDING_ARRAY` | `binding_array<texture_2d<f32>>` в `group(0)` |
| `..._NON_UNIFORM_INDEXING` | индексация этого массива значением из шейдера, а не константой |
| `PARTIALLY_BOUND_BINDING_ARRAY` | дырки в массиве: удаление текстуры не требует пересборки |
| `BUFFER_BINDING_ARRAY` + `STORAGE_RESOURCE_BINDING_ARRAY` | массивы storage-буферов |
| `MULTI_DRAW_INDIRECT_COUNT` | счётчик дро читается из буфера; без неё GPU-culling требует readback на CPU, то есть ровно ту синхронизацию, ради устранения которой всё затевалось |

Обычный `multi_draw_indirect` фичи **не требует** — только
`DownlevelFlags::INDIRECT_EXECUTION`, который есть везде кроме WebGL.

## Лимиты: обязательны к явному указанию

Дефолты wgpu 30 запрещают bindless полностью:

```rust
// wgpu-types-30.0.1/src/limits.rs
max_binding_array_elements_per_shader_stage: 0,          // !!
max_binding_array_sampler_elements_per_shader_stage: 0,  // !!
max_immediate_size: 0,                                   // !!
```

Наш запрос:

```rust
required_limits: Limits {
    max_immediate_size: 128,
    max_binding_array_elements_per_shader_stage: 1 << 16,
    max_binding_array_sampler_elements_per_shader_stage: 1024,
    max_storage_buffer_binding_size: /* подобрать под сцену */,
    ..Default::default()
}
```

Если этого не сделать, ошибка приходит поздно и выглядит невнятно.

## Поверхность

- Формат выбирается из `SurfaceCapabilities`, предпочтение sRGB.
- `get_current_texture()` в wgpu 30 возвращает **`CurrentSurfaceTexture`** —
  enum, а не `Result`. Варианты: `Success`, `Suboptimal`, `Outdated`, `Lost`,
  `Timeout`, `Occluded`, `Validation`.
  `Suboptimal` — **не ошибка**: кадр валиден, но свопчейн пора пересоздать.
- Цветовое пространство задаётся через `SurfaceConfiguration::color_space`
  (новое в 30.0). HDR-вывод — отложен, но поле в конфиге предусмотреть сразу.

## Открытые вопросы

- Нужна ли поддержка нескольких поверхностей одним `Context` (несколько окон)?
- Отдельная очередь для загрузок или всё через основную?

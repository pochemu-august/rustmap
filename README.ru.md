# RustMap

[![CI](https://github.com/pochemu-august/rustmap/actions/workflows/ci.yml/badge.svg)](https://github.com/pochemu-august/rustmap/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/pochemu-august/rustmap?include_prereleases&color=4da3ff)](https://github.com/pochemu-august/rustmap/releases)
[![Minecraft](https://img.shields.io/badge/Minecraft-26.4.1-62B47A?logo=minecraft&logoColor=white)](https://fabricmc.net/)
[![Fabric](https://img.shields.io/badge/Loader-Fabric%200.20+-dbd0b4)](https://fabricmc.net/)
[![Java](https://img.shields.io/badge/Java-25%E2%80%9327%20FFM-ED8B00)](https://openjdk.org/projects/panama/)
[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-5ec28b.svg)](LICENSE)

> **Языки:** [English](README.md) | **Русский**

**RustMap** — высокопроизводительный клиентский мод для **Minecraft 26.4.1 (Fabric)**, отображающий интерактивный бесконечный **2D-атлас мира и реалистичного рельефа сверху** до границ **±30 000 000** блоков — с процедурным видом «будто чанки уже прогружены», интерфейсом и эффектами в стиле `MinecraftSearch` и бесшовной заменой предикта реальными исследованными чанками.

Все ресурсоёмкие расчёты — точные 3D-сплайны рельефа и климат Minecraft 26.4.1, процедурный синтез поверхности сверху (глубина воды, льдины и айсберги, пляжи, скалы, кроны лесов), полный безопасный порт движка [`Cubitect/cubiomes`](https://github.com/Cubitect/cubiomes) на Rust с поддержкой 26.4.1, прогрессивная LOD-пирамида на `rayon` и построчный композитинг — выполняются в нативном ядре на **Rust** (`rustmap_native`) через **Java 25+ Foreign Function & Memory (FFM) API** (C-ABI v12) с **нулевыми задержками рендер-потока**.

---

## Ключевые возможности

- **Точный движок биомов и 3D-рельефа Minecraft 26.4.1 (`map-gen`):**
  - Побайтово точные `Xoroshiro128++` (MD5 `RandomSupport`), 48-битный `LegacyRandomSource`, `NormalNoise`, `PerlinNoise` и `SimplexNoise`.
  - Кубические сплайны Эрмита (`offset`, `factor`, 3D `depth`, `preliminary_surface_level`), полное 6D-дерево климата на **66 биомов** (включая все 5 подземных биомов: `deep_dark`, `lush_caves`, `dripstone_caves`, а также новые в 26.4.1 `sulfur_caves` и `ice_caves`), Незер и `TheEndBiomeSource` (с пустотным кольцом центра и 3D `EndSurfaceNoise`).
  - Автоматическая сверка 1-в-1 с ванильным `minecraft-26.4.1.jar` в `VanillaBiomeParityTest`.
- **Все 26 типов структур, варианты и расчёт спавна (порт `cubiomes` на Safe Rust):**
  - **Верхний мир (19):** Деревня (*5 пулов + флаг зомби-деревни*), Аванпост разбойников (*0.2 reducer + зона исключения 10 чанков + поворот*), Храм в пустыне, Храм в джунглях, Хижина ведьмы, Океанский монумент (*глубокий океан Y=36 + радиус 29*), Лесной особняк (*вкл. Бледный сад*), Древний город (*поворот Jigsaw `city_center` на Y=-27*), Крепость Энда / Stronghold (*точные 128 колец*), Дворец испытаний (*точный Y в -40..-20*), Затонувший корабль (*флаг на берегу*), Разрушенный портал (*гигантский / подземный*), Иглу (*флаг подвала*), Зарытый клад, Заброшенная шахта (*вариант в пустоши*), Подводные руины, Руины тропы, **Заброшенный лагерь (MC 26.4.1)**, Аметистовая жеода (*точный Y*), Пустынный колодец и точная оценка **мирового спавна** по сиду.
  - **Незер (4):** Крепость Незера, Руины бастиона (*флаг сокровищницы + откат к крепости в базальтовых дельтах*), Разрушенный портал, Ископаемые останки.
  - **Энд (3):** Город Энда, **Город Энда с кораблём (Элитры)** (*полный рекурсивный расчёт коллизий `EndCityPieces`*), Врата Энда.
- **Режим «Вид сверху: рельеф» (`T`) и плавная замена реальными чанками:**
  - Отрисовывает неисследованный мир по сиду так, будто чанки уже прогружены: батиметрия глубины океанов, заснеженные айсберги и льдины с тенями в `Frozen Ocean`, песчаные/каменистые пляжи, скальная порода на крутых склонах и 17 слоёв терракоты Бэдлендса, снежные шапки гор, процедурные кроны деревьев со светотенью, лавовые моря Незера и острова Энда.
  - По мере исследования мира настоящие прогруженные чанки (с точными мелкими озёрами лавы, тропинками и постройками игрока) плавно (за 240 мс) замещают предполагаемый рельеф. Переключение `Рельеф сверху ↔ Палитра биомов` работает мгновенно по клавише **`T`**.
- **Иммерсивный интерфейс и эффекты в стиле MinecraftSearch:**
  - Координатные линейки по краям экрана (`X →`, `Z ↓`), переключатель предпросмотра всех 3 измерений (`Верхний мир` / `Незер` / `Энд` с автопересчётом `÷8 / ×8`), строка быстрого перехода **`X / Z / Вперёд!`**, выезжающая боковая панель, правый док слоёв и кнопок зума `+/-`, нижняя панель иконок структур в 1 клик, живой цветовой индикатор биома под курсором, плавный зум в точку курсора и радарные импульсы найденных целей.
- **Прогрессивная LOD-пирамида без фризов и просадок FPS:**
  - **Два асинхронных фоновых воркера `rayon`:** генерация 2D-тайлов биомов (`TileCache` на 2048 тайлов с кроссфейдом 220 мс и fallback из родительских тайлов) и расчёт регионов структур (`StructureCache` с двухпоколенным кэшем на 131 тыс. записей и фоновым расчётом 128 колец Stronghold) выполняются полностью вне рендер-потока (`< 0.05 мс` на кадр).
  - **Построчное кэширование композитинга и `O(1)` кэш чанков:** `TileRowCursor` и построчный кэш чанков сокращают число обращений к `HashMap` в 20–60×, а `WorldCache` хранит только компактные 16×16 срезы поверхности (`2 КБ/чанк` — 16 000 чанков занимают ~32 МБ RAM).
- **Сохранение исследованных чанков, вейпоинты и точки смерти:**
  - Реальные чанки (со срезом потолка Незера, сохранением снега/льда и бесшовным `5×5` смешиванием биомов) сохраняются по мирам и измерениям в сжатые регионы `.rmr` (`<gameDir>/rustmap/worlds/`).
  - Создание пользовательских **вейпоинтов** (8 цветов, 8 иконок), просмотр и удаление **меток смерти**, сетка чанков `16×16` и регионов `512×512`, подсветка **слайм-чанков**, прыжок по введённым координатам `X, Z` и калькулятор **Незер ↔ Верхний мир (`÷8 / ×8`)** в меню по ПКМ.
- **Нативный рендер Minecraft 26.4.1 (Vulkan и OpenGL) и настройки в Mod Menu:**
  - Работает через `NativeImage` + `ExternalTextureProvider` + `GuiGraphicsExtractor.blit` — **100% совместимость с Vulkan (по умолчанию в 26.4.1) и OpenGL**, 0 сырых вызовов OpenGL.
  - Скомпилирован под `--release 25` (работает на **Java 25, 26 и 27** без флага `--enable-native-access=ALL-UNNAMED`).
  - Экран **Настроек** (из верхней панели карты и из вкладки **Mod Menu**) с сохранением в `config/rustmap.properties` (предсказание структур по умолчанию выключено и снабжено уведомлением о точности).

---

## Архитектура

```mermaid
flowchart LR
    subgraph JVM["Клиент Minecraft 26.4.1 (Java 25+ / Vulkan & OpenGL)"]
        UI["WorldMapScreen и Настройки"]
        R2D["Map2dRenderer (NativeImage + векторная стрелка)"]
        EXT["LoadedChunkExtractor и дисковый кэш .rmr"]
        FFM["FfmNativeBridge (java.lang.foreign)"]
    end

    subgraph RUST["rustmap_native (Safe Rust + C-ABI v11)"]
        ABI["map-ffi (Panic-Safe C-ABI v11)"]
        WC["map-core: O(1) WorldCache поверхностей и кодек RM3B"]
        TC["map-gen: Async TileCache + TileRowCursor"]
        SC["map-gen: Async StructureCache (26 типов + cubiomes)"]
        GEN["map-gen: Шумы MC 26.4.1, 3D-сплайны и R-Tree на 66 биомов"]
    end

    UI --> R2D
    UI --> FFM
    EXT --> FFM
    R2D <-->|"Direct ByteBuffer"| FFM
    FFM <-->|"Zero-Copy FFM"| ABI
    ABI --> WC
    ABI --> TC
    ABI --> SC
    TC -->|"пул rayon"| GEN
    SC -->|"пул rayon"| GEN
```

---

## Управление и горячие клавиши

| Клавиша / Мышь | Действие |
| :--- | :--- |
| `M` | Открыть / закрыть полноэкранный 2D-атлас мира |
| `Зажатая ЛКМ` или `WASD` / `Стрелки` | Плавное перемещение по всей карте до `±30 000 000` блоков |
| `Колесо мыши` или `Q` / `E` / `-` / `=` | Плавный экспоненциальный зум (`0.25` .. `96` блоков/пиксель) |
| `ПКМ по карте` | Меню: **Телепорт** (с привязкой к меткам и Y), **Добавить метку**, **Копировать X, Z**, **Незер ↔ Верхний мир (`÷8 / ×8`)**, **Центрировать** |
| `T` | Переключить **Реалистичный вид сверху (рельеф)** ↔ **Палитра биомов** |
| `C` | Переключить наложение исследованных реальных чанков |
| `F` | Открыть / закрыть панель вкладок (`Структ.` / `Биомы` / `Метки`) и переход по `X, Z` |
| `G` | Переключить сетку чанков `16×16` и границы регионов `512×512` |
| `I` | Показать / скрыть телеметрию и сид мира в правом углу (клик копирует сид) |
| `Пробел` / `Home` | Центрировать карту на игроке |
| `R` | Центрировать на игроке и сбросить масштаб |
| `Esc` / `M` | Закрыть открытое окно / закрыть карту |

---

## Структура монорепозитория

```text
rustmap/
├── rust-core/                 # Нативное ядро на Rust (unsafe запрещён вне map-ffi; 1 внешняя зависимость: rayon)
│   ├── map-core/              # Координаты, измерения, бинарный кодек RM3B, срез поверхности, O(1) LRU WorldCache
│   ├── map-gen/               # PRNG/шумы MC 26.4.1, 3D-сплайны, R-tree 66 биомов, порт cubiomes, фоновые воркеры
│   └── map-ffi/               # Panic-safe C-ABI v11 cdylib (`rustmap_native`) + счётчик аллокаций (`LIVE_OBJECTS`)
├── minecraft-mod/             # Клиентский мод Fabric 26.4.1 (--release 25, Java 25–27, -Xlint:all -Werror)
│   ├── src/main/              # WorldMapScreen, RustMapConfigScreen, Map2dRenderer, WorldMapDiskStorage, FfmNativeBridge
│   ├── src/modmenuStub/       # Compile-only стаб ModMenuApi (без жёсткой runtime-зависимости)
│   └── src/test/              # JUnit 5 тесты FFM ABI v11, безопасности хранилища и VanillaBiomeParityTest
└── docs/
    ├── en/                    # Архитектура и спецификация C-ABI v11 (English)
    └── ru/                    # Архитектура и спецификация C-ABI v11 (Русский)
```

---

## Установка

1. Установите **Minecraft 26.4.1**, **Fabric Loader `0.20.1+`** и **Fabric API** (опционально **Mod Menu**).
2. Скачайте актуальный `rustmap-<version>.jar` из раздела [**GitHub Releases**](https://github.com/pochemu-august/rustmap/releases) и положите его в `<gameDir>/mods/`.
3. Запустите игру и нажмите **`M`** в любом мире!

---

## Сборка и проверки качества

Требования: **Rust 1.85+** (`stable`, опционально `nightly` с `miri` и `cargo-mutants`) и **JDK 25+**.

```bash
# 1. Форматирование, строгий pedantic Clippy и тесты Rust
cd rust-core
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Опциональный глубокий аудит: проверка на UB и утечки (Miri) + мутационное тестирование
cargo +nightly miri test -p map-core
cargo mutants -p map-core

# 2. Сборка Fabric-мода + автотесты FFM и сверки с ванильным MC 26.4.1
cd ../minecraft-mod
./gradlew clean build --no-daemon
```

Готовый файл мода со встроенной нативной библиотекой создаётся по пути `minecraft-mod/build/libs/rustmap-1.0.0.jar`.

---

## Документация

- **Русский:** [Обзор архитектуры](docs/ru/architecture.md) · [Контракт C-ABI v12 и Java FFM](docs/ru/ffi-abi.md)
- **English:** [Architecture Overview](docs/en/architecture.md) · [C-ABI v12 & Java FFM Contract](docs/en/ffi-abi.md) · [Changelog](CHANGELOG.md)

## Лицензия и благодарности

- Распространяется под лицензией [MIT](LICENSE).
- Алгоритмы расчёта вариантов структур, поворотов Jigsaw, генерации деталей Городов Энда и оценки спавна в `rust-core/map-gen/src/cubiomes_ext.rs` представляют собой безопасный порт [**Cubitect/cubiomes**](https://github.com/Cubitect/cubiomes) на Rust (`Copyright (c) 2020 Cubitect`, MIT License — см. [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).

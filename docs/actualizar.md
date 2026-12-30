# Actualizar xo a otra versión de Bedrock

La versión de partida es Bedrock **1.26.70**, protocolo **2259**. Primero compara las instrucciones del juego para enviar mensajes. Después compara los datos que viajan dentro de esos mensajes. Un mismo número de protocolo puede servir para dos versiones que traen datos distintos.

## 1. Conseguir y comparar los esquemas

1. Abre la publicación de Mojang de la versión de partida y la de destino. Guarda el número de protocolo, la versión comercial y el commit de cada una. Descarga el código fuente de cada etiqueta y extrae sus carpetas `json/` y `developer_notes/` en dos carpetas de trabajo distintas. También puedes usar los ZIP `metadata.zip` y `developer_notes.zip` de cada publicación. Para el comparador, usa la carpeta extraída que contiene `MinecraftPacketIds.json`. [1.26.70](https://github.com/Mojang/bedrock-protocol-docs/releases/tag/v1.26.70) · [1.26.71](https://github.com/Mojang/bedrock-protocol-docs/releases/tag/v1.26.71)
2. Abre **Changelog → Compare** y elige los dos números de versión. Lee también las notas de `developer_notes/` de las versiones intermedias. En la referencia local, `legacy_changelogs/` guarda los cambios antiguos. `scripts/prepare-metadata.mts` reúne los archivos de los lanzamientos en `.cache/protocol-releases/`, `scripts/generate-protocol-data.mts` genera el historial de la web y `scripts/developer-notes.mts` lee las notas. Para este trabajo basta Python y los JSON de cada etiqueta. [Historial de Mojang](https://mojang.github.io/bedrock-protocol-docs/changelog/)
3. Desde la carpeta que contiene `xo/` y `notas/`, ejecuta lo siguiente con tus carpetas reales. Desde el repositorio de xo, la copia del comparador está en `docs/` y el último argumento puede ser `.`.

   ```powershell
   python notas/comparar_protocolo.py trabajo/1.26.70/json trabajo/1.26.71/json xo
   ```

4. Lee la lista de archivos añadidos (`+`), quitados (`-`) y modificados (`~`). Debajo, el comparador busca los números declarados en los `ID_*` de `crates/protocol/src`. Para cada paquete sigue los `$ref` locales a sus tipos, también cuando hay referencias en cadena. Los archivos Rust entre corchetes contienen el número o usan su constante. Si un número queda sin pareja (`?`), busca el nombre del paquete en el otro juego de esquemas para encontrar cambios de nombre o número. La comparación ignora los dos campos de versión de la cabecera de cada JSON. También señala cambios de texto. Revisa cada caso con el historial antes de tocar Rust.
5. Abre el JSON del paquete y su esquema de contenido. El número viene de `$metaProperties["[cereal:packet]"]`. Lee los campos en orden de `x-ordinal-index`, con sus tipos, tamaños, `x-serialization-options`, valores numéricos de las variantes y condiciones. Comprueba el escritor, el lector y cómo los llama el servidor. El orden en que aparecen las claves del JSON puede ser alfabético. Los esquemas también pueden omitir detalles de los datos enviados.

## 2. Pasar los cambios a xo y probarlos

| Mensaje o parte del juego | Dónde seguirlo en xo |
| --- | --- |
| Número de versión, entrada y cierre | `crates/protocol/src/handshake.rs` (`GAME_VERSION`, `PROTOCOL_VERSION`, `NetworkSettings`, `Disconnect`), `login.rs` y `crates/server/src/lib.rs` para el anuncio. Comprueba los valores que se guardan en `crates/storage/src/level_data.rs` por separado. |
| Paquetes de recursos, entrada al mundo, registro de objetos, formas, biomas, jigsaw | `crates/protocol/src/spawn.rs`, `game.rs`, `pack.rs`, `item.rs` y `biome.rs`. |
| Movimiento, acciones, inventario y fabricación | `crates/protocol/src/interaction.rs`, `inventory.rs`, `item.rs`, `recipe.rs` y `game.rs`. |
| Jugadores, actores, sonidos, texto, comandos y traslados | `crates/protocol/src/actor.rs`, `player.rs`, `text.rs`, `command.rs` y `game.rs`. |
| Terreno y caché | `crates/protocol/src/game.rs`, `chunk_cache.rs` y los lugares que los llaman desde el servidor. |

Por ejemplo, para llegar a 1.26.70 desde la estable anterior publicada (1.26.66), Mojang señala cambios en `NetworkSettings` (143), las acciones de `PlayerAuthInput` (144), inventario (30, 49, 50, 147 y 148), `StartGame` (11), `Text` (9), `CommandOutput` (79), `PlaySound` (86) y `Transfer` (85), entre otros. Las notas avisan además de estados nuevos en andamios y repetidores. Eso obliga a cotejar sus números de bloque aunque el código que escribe los mensajes siga igual. De 1.26.70 a 1.26.71, la misma página anuncia cero cambios de paquetes y mantiene 2259. [Historial estable de Mojang](https://mojang.github.io/bedrock-protocol-docs/changelog/)

La prueba local usó los 1.036 esquemas de la referencia etiquetada `v1.26.71` (`dce4607`), cuya cabecera JSON dice `1.26.70-beta.0` y 2259. Al pasarle dos veces la misma carpeta, el comparador encontró los 100 números de xo y marcó cero cambios. Para repetir la prueba con cambios, copia ese `json/` a otra carpeta. Quita `Queue?` de `properties` en `MessageAndParams.json` y `SCTP Recovery Profile` de `properties` en `NetworkSettingsPacketPayload.json`. Quita ambas entradas de sus listas `required` si aparecen ahí. Pasa la copia como primer argumento y el original como segundo. El resultado esperado son dos archivos con `~` y dos paquetes para revisar, `Text` (9, `game.rs`) y `NetworkSettings` (143, `handshake.rs`). Ambos campos aparecen entre los cambios publicados de 1.26.70. La referencia local solo traía una etiqueta y la descarga desde la terminal estaba bloqueada. Queda pendiente ejecutar el comparador entre los dos archivos completos de Mojang.

1. Prepara una prueba con los bytes esperados por cada formato que cambie. Usa `tests/protocol_handshake.rs`, `tests/protocol_spawn.rs`, `tests/protocol_game.rs`, `tests/protocol_interaction.rs`, `tests/protocol_inventory.rs` o la prueba del área correspondiente. Comprueba longitudes excesivas, datos cortados y valores fuera de rango antes de reservar memoria.
2. Prueba entrar con el cliente de destino, cargar terreno, colocar y romper un bloque, abrir creativo, fabricar, usar un horno y salir. Para cotejar con el servidor oficial basta observar lo que recibe un cliente normal y usar pruebas públicas de `@minecraft/server`. En el entorno local, `bds/hello/hello.py` y `blocks.py` documentan parte de las capturas existentes. Mantén las capturas fuera del repositorio. Evita símbolos privados, desensamblado, cambios en el ejecutable e inyección.
3. Ejecuta `..\comprobar.cmd` desde `xo/`. Guarda en el registro de trabajo las versiones, las fuentes de datos, las pruebas y cualquier diferencia que haya quedado sin comprobar.

## 3. Renovar los datos del juego

Los primeros lugares para mirar son `crates/vanilla/data/SOURCES.md` y `crates/gameplay/data/SOURCES.md`. Indican los commits de origen, el formato y las licencias. `mojang/bedrock-schemas` describe cómo leer archivos de paquetes de comportamiento. Para valores reales, usa los archivos de comportamiento publicados para esa versión cuando los haya, los mensajes a un cliente normal y pruebas del juego oficial. Conserva el archivo anterior si falta una fuente para verificar el nuevo.

Los NBT de estas tablas usan `NetworkLittleEndian`. Respeta el formato que lee `crates/vanilla/src/lib.rs`, aunque el dato de origen llegue en otro orden o no venga como NBT.

### `crates/vanilla/data/`

| Archivo | Origen actual | Cómo renovarlo |
| --- | --- | --- |
| `vanilla_items.nbt` | `server/world/vanilla_items.nbt` de Dragonfly. | Lee `ItemRegistry` (162). Escribe el compuesto por nombre, con `runtime_id`, `component_based`, `version` y `data`. Comprueba que todos los nombres e IDs del registro se conservan. |
| `creative_items.nbt` | `server/item/creative/creative_items.nbt` de Dragonfly. | Lee `CreativeContent` (145). Mantén orden, grupos e iconos. Resuelve los IDs con los registros nuevos de objetos y bloques, conserva los metadatos y NBT y pasa el resultado por `creative_content()`. |
| `voxel_shapes.nbt` | `server/world/voxel_shapes.nbt` de Dragonfly. | Lee `VoxelShapes` (337). Guarda `shapes`, `name_map` y `custom_shape_count`. Verifica las celdas y las coordenadas de cada forma además de su ID. |
| `block_states.nbt` | `server/world/block_states.nbt` de Dragonfly. | Enumera los bloques y prueba las combinaciones de estados con `BlockTypes`, `BlockStates` y `BlockPermutation` de la API de scripts. Guarda compuestos `name`/`states` consecutivos, con el estado por defecto primero para cada nombre. Comprueba los números calculados por `network_block_hash` en actualizaciones de bloque (21) o subchunks de la versión nueva. Revisa estados que la API no permita enumerar. |
| `collision_shapes.nbt` | `geometry.collision.boxes` de `blocks.json` de Cloudburst. | Comprueba qué formas del 337 corresponden a colisiones y si hay un vínculo claro con cada estado. Cuando falte, usa definiciones públicas de bloques y pruebas de colisión con el juego. Guarda una copia por forma en `shapes` y un índice `u16` en orden de bytes de menor a mayor peso por estado en `blocks`, siguiendo el orden de hashes de la paleta. Recalcula `palette` como hace `collision_shapes()`. Una paleta distinta obliga a revisar este archivo junto al anterior. |
| `biome_definitions.nbt` | Conversión de `stripped_biome_definitions.json` de Cloudburst. | Lee `BiomeDefinitionList` (122). Resuelve las tablas de cadenas del paquete, guarda los campos que usa `biome_definitions()` y compara los nombres y valores, incluidos los opcionales. |
| `max_stack_sizes.txt` | `maxStackSize` del registro extraído por MiNET, con correcciones de xo. | Usa los componentes de `ItemRegistry` (162) cuando incluyan `minecraft:max_stack_size`. Para lo demás comprueba el tamaño efectivo con `ItemStack.maxAmount` o al llenar una casilla, sobre todo los cubos. |
| `equipment_slots.txt` | `armorMaterial` y `allowOffhand` de MiNET, más reglas de cabeza cotejadas con PocketMine y Dragonfly. | Revisa los componentes publicados de objetos (`minecraft:wearable` y `minecraft:allow_off_hand`). Prueba que los objetos nuevos pueden equiparse en la ranura correspondiente y en la mano secundaria cuando proceda. |
| `armour.txt` | Tabla escrita para xo y cotejada con Dragonfly. | Comprueba defensa, durabilidad y resistencia al empuje con componentes públicos cuando estén disponibles y con partidas controladas en el oficial. |
| `block_mining.txt` | Dureza, resistencia a explosión y necesidad de herramienta de Cloudburst. Herramientas y niveles escritos para xo y cotejados con etiquetas de MiNET. | Revisa `minecraft:destructible_by_mining` y `minecraft:destructible_by_explosion` en los bloques publicados. Mide cuánto tarda en romperse y qué herramientas producen una caída. Mantén el caso especial de `minecraft:unknown`. |
| `block_drops.txt` | Tabla escrita para xo. | Usa las tablas de botín oficiales publicadas si existen. Comprueba las condiciones con la herramienta, Toque de seda, Fortuna y los estados de bloque. Conserva el orden, porque prevalece la primera regla que encaje. |
| `tools.txt` | Tabla escrita para xo, con daño cotejado con PocketMine y Dragonfly. | Comprueba daño, velocidad y durabilidad con los componentes publicados y con pruebas de acciones en el juego oficial. |
| `block_upgrades.nbt` | 34 archivos `nbt_upgrade_schema/` de `pmmp/BedrockBlockUpgradeSchema` (CC0). | Para reglas nuevas, busca una conversión pública comprobada o mide estados anteriores y nuevos en archivos de prueba propios. Conserva el orden y amplía `tests/block_upgrades.rs`. El registro de entrada solo permite comprobar el resultado nuevo. |
| `item_upgrades.nbt` | 27 archivos `id_meta_upgrade_schema/` de `pmmp/BedrockItemUpgradeSchema` (CC0). | Coteja nombres y metadatos antiguos con una fuente pública o con una prueba de conversión del juego. Cruza los nombres de destino con el registro 162. Conserva el orden de las reglas y prueba la lectura de objetos antiguos. |
| `SOURCES.md`, `LICENSE-dragonfly`, `LICENSE-cloudburst` | Registro de xo y avisos de las fuentes declaradas allí. | Actualiza la procedencia, versión, método y sumas de verificación de cada dato renovado. Conserva los avisos aplicables de los datos que sigan en el repositorio. |

`StartGame` (11) ofrece definiciones de bloques en su lista, sobre todo para contenido añadido. xo aún no guarda un `data_driven_blocks.nbt` en esta carpeta. Sigue `write_start_game` y `spawn.rs` si la lista cambia. `JigsawStructureData` (313) tampoco tiene archivo aquí. `write_jigsaw_structure_data` construye las secciones vacías. Guarda ambas capturas con la versión al preparar una renovación para poder comparar su contenido.

### `crates/gameplay/data/`

| Archivo | Origen actual | Cómo renovarlo |
| --- | --- | --- |
| `recipes.txt` | Recetas de mesa con forma y sin forma, convertidas del `recipes.json` de Cloudburst. | Lee `CraftingData` (52), cruza IDs con el 162 y coteja los archivos públicos de recetas. Conserva forma, prioridad, ingredientes, etiquetas y resultado. Anota recetas especiales o estaciones que `crafting.rs` todavía no representa. |
| `tags.txt` | `server/item/recipe/item_tags.json` de Dragonfly. | Lee las etiquetas de ingredientes del 52 y consigue sus miembros en definiciones públicas o comprobando qué objetos acepta cada receta en el juego. El nombre en el paquete no confirma por sí solo sus miembros. |
| `smelting.txt` | Entradas de horno, alto horno y ahumador del `recipes.json` de Cloudburst. | Cruza las recetas públicas `minecraft:recipe_furnace` con lo que anuncie el 52. Comprueba estación, ingrediente y resultado en el oficial, incluyendo las variantes de madera del carbón vegetal. |
| `fuels.txt` | Duraciones de Dragonfly en su código Go. | Coteja `minecraft:fuel` si está publicado para el objeto. Mide los ticks que dura cada combustible nuevo y si deja un recipiente. |
| `experience.txt` | Valores de horneado de Dragonfly y cinco valores de `0.1` completados en xo. | Mide la experiencia tras sacar tandas completas del horno. Usa varios objetos para distinguir valores fraccionarios y comprueba cada resultado modificado. |
| `combat.toml` | Ajustes de xo, con cambios registrados en `7b9c7f2` y `2037371`. | Conserva la configuración de xo en un cambio de versión. Si se cambia la regla por separado, prueba las caídas alrededor del umbral en `tests/combat.rs`. |
| `SOURCES.md`, `LICENSE-dragonfly`, `LICENSE-cloudburst` | Registro de xo y avisos de las fuentes declaradas allí. | Registra la procedencia y las sumas de verificación con fin de línea LF. Conserva los avisos aplicables. |

Pasa los archivos regenerados por `tests/vanilla.rs`, `tests/block_upgrades.rs`, `tests/crafting.rs` y `tests/furnaces.rs` según corresponda. Compara altas, bajas y valores por nombre, además de los bytes. Comprueba los datos que se cruzan entre sí, en particular bloques con formas, creativo con objetos y recetas con etiquetas. [Catálogo de esquemas de Mojang](https://github.com/Mojang/bedrock-schemas/blob/main/catalog.json)

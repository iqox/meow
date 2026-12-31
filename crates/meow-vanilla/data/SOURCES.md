# Sources of the Game Data


The join tables come from packets sent to a test client by Bedrock Dedicated Server 1.26.71 (protocol 2259). The `xo-tools` renewal tool writes the fields meow reads.

| File | Origin | SHA-256 |
|---|---|---|
| `vanilla_items.nbt` | ItemRegistry (162) | `5583079bafce2aa44fa1d67f8bae05ced09b20d449e3817749d8df31ea54f780` |
| `creative_items.nbt` | CreativeContent (145), with block hashes checked against the palette | `6885f0dd84e4d0baa74f5848bcddacb5275b505677ee936ed2e90129908f085d` |
| `voxel_shapes.nbt` | VoxelShapes (337) | `e6ba51717b98d822d2072afaf085da40ecb7d22663615b27bed50d40ecf8aeeb` |
| `biome_definitions.nbt` | BiomeDefinitionList (122), sorted by name | `5965c0138a4d353f8f0e5b363b34bd6ecbbb351a4d0adb09f6fb154eed09fbc7` |

`block_states.nbt` (SHA-256 `51dd86845922794a3973aeed9b84a88be596b048255757dd9f880112aac9c9d6`) is from `server/world/block_states.nbt` and `data_driven_blocks.nbt` (SHA-256 `7957ee3e6ce37885bf0f51cdd33fc598daac070c9352b16a7bb165e82114be94`, the same 125 blocks StartGame (11) of the official server describes) from `server/world/data_driven_blocks.nbt`, both in Dragonfly (`https://github.com/df-mc/dragonfly`), commit `c57ad881c65cfb68e23b572e58c9f72b4a8db106`, under the MIT License included in `LICENSE-dragonfly`. The official Script API returns extra legacy fields, omits some network permutations, and picks some different defaults. Network updates are needed to verify a replacement of this table.

`max_stack_sizes.txt` (SHA-256 `597edd3c7012848c934b3a9987ce542e117970ef28d5bead95ff68b0fa180db8`) lists facts, not code. Its values were taken from the `maxStackSize` field of `src/MiNET/MiNET.BdsExtract/Data/items-runtime.json` in MiNET (`https://github.com/NiclasOlofsson/MiNET`, commit `096d724a667a58ffe974b8397ce9ca109b630e16`), which was read from the Bedrock Dedicated Server `1.26.60.30`. That field holds the base value of each item, so the entries the game overrides at runtime were corrected: `minecraft:bucket` holds 16, every filled bucket holds 1, `minecraft:cake` holds 1, and `minecraft:armor_stand` holds 16. `minecraft:music_disc_flurry`, added in `1.26.70`, holds 1 like every other music disc.

`equipment_slots.txt` (SHA-256 `618ee87f001467c8e4563c5ea6994a956452893d402e13428173afb69ba296b7`) lists facts, not code, taken from the same MiNET file: the 30 items with an `armorMaterial` field, with the slot given by their name (`minecraft:elytra` uses the chest), and the 8 items whose `allowOffhand` field is true. That file does not mark the blocks worn on the head, so `minecraft:carved_pumpkin` and the seven mob heads were added following the armour inventory rules of PocketMine-MP and Dragonfly.

`collision_shapes.nbt` (SHA-256 `f67fb5f50c8998f2c065665de4ea59b551435aea232f9ad85c94a6e88434b7ad`) is a conversion of the `geometry.collision.boxes` field of `server/src/main/resources/data/blocks.json` in Cloudburst (`https://github.com/CloudburstMC/Cloudburst`, commit `07927599a7c4edf97ecd98be9a238233d244b012`). Equal shapes are stored once, the blocks are ordered by their network hash, and everything else in that file was left out. The directory of that file is distributed under the Apache License 2.0, included as `LICENSE-cloudburst`; the rest of Cloudburst uses another license and nothing was taken from it.

`block_mining.txt` (SHA-256 `c2133a08c6c06957306480ffc6ccee0529eed87835e6b0ad3a39a52bde0baef0`) takes the hardness, the need for a tool, and the resistance to explosions (`blast`, when it is not the hardness) from the `hardness`, `requiresCorrectToolForDrops`, and `explosionResistance` fields of the same `blocks.json` of Cloudburst, under the same license. The tool and tier of each block were written for this crate and compared with the `is_*_item_destructible` and `*_tier_destructible` tags the Bedrock Dedicated Server gives to the 1,479 blocks it shares with MiNET's extraction. `minecraft:unknown` is left out on purpose: it stands for a block of a map that meow does not know, so only creative mode and modules remove it.

`block_drops.txt` (SHA-256 `03f11e7399749b617f4cf4c17e43a13af08b91f5eb627d61c526b8050708c004`) and `tools.txt` (SHA-256 `e0840ddb681a7e1c17b91eb35d9b72a484410170a01f645548b690ee7cb4ffd0`) were written for this crate and list facts, not code. The attack damage of the swords, axes, pickaxes, and shovels is the same in PocketMine-MP and Dragonfly.

`armour.txt` (SHA-256 `360af227d69bb3afceed2e49179a80d5bdb2662a098bdd899af499bd564d44ce`) was written for this crate and lists the defence points, the durability, and the percentage of knockback that each piece of armour resists, compared with `server/item` in Dragonfly.

Each line of `block_drops.txt` is one case of a block, and the first case whose conditions hold is used. The conditions are `silk`, `shears`, `silk/shears`, `pickaxe`, `property=value`, and `%` with a chance in percent, or `-` for none; several are joined with commas. An item is written `name:count:chance`. A count is `2`, `2-5`, `2-5*` when Fortune multiplies it, `2-4+4` when each level of Fortune adds one to the maximum up to 4, or `3b57.14` for three attempts of 57.14 percent where each level adds one attempt. A chance with several values has one for each level of Fortune.

`block_upgrades.nbt` (SHA-256 `ea0a51f11a7fc10eda265d803487b2e4855181d46edb9598b84805685c02fcac`) is a conversion of the 34 files in `nbt_upgrade_schema/` of BedrockBlockUpgradeSchema (`https://github.com/pmmp/BedrockBlockUpgradeSchema`), which the PocketMine-MP project releases under CC0 1.0. The rules are grouped by block and the shared lists of values are written in full; the order of the files is kept.

`item_upgrades.nbt` (SHA-256 `f11a832f02a9dee04654271771824bfd836ee19487bc9711fc6d35433ba2812d`) is a conversion of the 27 files in `id_meta_upgrade_schema/` of BedrockItemUpgradeSchema (`https://github.com/pmmp/BedrockItemUpgradeSchema`), which the PocketMine-MP project releases under CC0 1.0. The order of the files is kept.

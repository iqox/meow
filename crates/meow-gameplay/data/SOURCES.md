# Sources of the Recipes

`recipes.txt` (SHA-256 `66e8435a4311ecc4b89d44f593e471774ee804c4b6af0023cf2f385fb9866dd9`) comes from the shaped and shapeless crafting-table sections of CraftingData (52) from Bedrock Dedicated Server 1.26.71 (protocol 2259), decoded by `xo-tools`. It covers all 2,695 entries in those sections, including 41 firework recipes. Other packet sections describe recipes that preserve a specific input's data, recipes calculated by the game, and recipes for other stations.

`tags.txt` (SHA-256 `d535cd1b695868c2ab7bdecdc8949e6bf3bd71a2da2ca997b86c10b9f53e0af6`) holds the eleven tags those recipes use and, from the tag table of Dragonfly, the three of the armour trims. The membership comes from `ItemStack.getTags()` on the same official server and agrees with the previous Dragonfly table.

`brewing.txt` (SHA-256 `deae9063eb3c7a32f3f6e5083cbba69845625b5e68be95bb2754c8b84571e419`) lists the 72 potion mixes: the number of the potion, the reagent, and the number of the result. They are the same for drinkable, splash, and lingering potions, and come from the potion table of the same Dragonfly commit.

The twelve netherite upgrades and the armour trims of the smithing table, in `src/crafting.rs`, follow the recipe table of the same Dragonfly commit named below.

A line of `recipes.txt` is the name, the priority, the size (`any` when the order does not matter), the ingredients, `>`, and the results with their count. `-` is an empty place, `#` starts a tag, and `=` gives the metadata of an item that has several variants. After the result count, `@` introduces the result's network NBT in hexadecimal. The hashes are of the files with Unix line endings.

`smelting.txt` (SHA-256 `eb7a1de974dd30de345114a672e3344f0b293ed9676fd30a340143680008c068`) comes from the official CraftingData furnace, blast furnace, and smoker entries. The charcoal recipe uses the official `logs_that_burn` tag. It is expanded to forty items using `ItemStack.getTags()`, with redundant entries merged. The result agrees with all 234 lines of the prior Cloudburst conversion.

`fuels.txt` (SHA-256 `e3a5d585a1a81322a38f8617b5a17032c6224a0591706bdc65a27f6755f32576`) lists the ticks each fuel burns in a furnace, from the values in the Go code of Dragonfly (`https://github.com/df-mc/dragonfly`, commit `c57ad881c65cfb68e23b572e58c9f72b4a8db106`), distributed under the MIT License, included as `LICENSE-dragonfly`. The prior recipe tables used the data directory of Cloudburst (`https://github.com/CloudburstMC/Cloudburst`, commit `07927599a7c4edf97ecd98be9a238233d244b012`), under the Apache License 2.0 included in `LICENSE-cloudburst`.

`experience.txt` (SHA-256 `d85e6456d6a4f7de162dee65b5484268a19d307b8e171ddf7e27616f4356d624`) lists the points that each smelted item gives, from the values in the Go code of the same commit of Dragonfly. Dragonfly does not smelt green dye, leaf litter, popped chorus fruit, resin bricks, or smooth basalt: they have 0.1 here, the usual value of the others.

A line of `smelting.txt` is the block, the name, the ingredient, `>`, and the result with its count; `=` gives the number of an item that has several. The hashes are of the files with Unix line endings.

The power each enchantment needs, its rarity, how easily each material is enchanted, and the way the enchanting table and the anvil count levels, in `src/enchanting.rs` and `src/anvils.rs`, were compared with the Go code of the same commit of Dragonfly, distributed under the MIT License, included as `LICENSE-dragonfly`.

`stonecutting.txt` (SHA-256 `82bb491ef86ee03c2c3162cc25611e78f273472d1229d092c03e38ab8f963259`) contains the 385 shapeless recipes for the stonecutter in `server/item/recipe/crafting_data.nbt` at the same Dragonfly commit, under the MIT License included as `LICENSE-dragonfly`. Each line lists the recipe number, priority, input and its metadata, and the output and count.

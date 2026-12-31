use std::collections::BTreeMap;
use std::sync::Arc;

use meow_nbt::NbtTag;

use super::{Flying, PROJECTILE_LIFE_TICKS, PlayerId, Projectile, Projectiles, column_position};
use crate::dropped_item::{IDENTIFIER, MOTION, POSITION, block_at, read_vector, to_wire};
use crate::level::Moving;

const TNT: &str = "minecraft:tnt";
const FUSE: &str = "Fuse";

impl Projectiles {
    pub(crate) fn ready_tnt(&mut self, limit: usize) -> Vec<([f32; 3], Option<PlayerId>)> {
        let ready: Vec<_> = self
            .flying
            .iter()
            .filter(|(_, flying)| flying.tnt_fuse().is_some_and(|left| left <= 1))
            .take(limit)
            .map(|(&id, flying)| (id, flying.position(), flying.thrower))
            .collect();
        ready
            .into_iter()
            .map(|(id, position, thrower)| {
                self.remove(id);
                (position, thrower)
            })
            .collect()
    }

    pub(crate) fn tnt_columns(&self) -> impl Iterator<Item = [i32; 2]> + '_ {
        self.flying
            .values()
            .filter(|flying| flying.projectile.fuse.is_some())
            .map(|flying| column_position(block_at(flying.position)))
    }

    pub(crate) fn saved_tnt(&self) -> BTreeMap<[i32; 2], Vec<Arc<NbtTag>>> {
        let mut chunks: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for flying in self.flying.values() {
            if let Some(tag) = flying.tnt_tag() {
                let chunk = column_position(block_at(flying.position));
                chunks.entry(chunk).or_default().push(Arc::new(tag));
            }
        }
        chunks
    }

    pub(crate) fn restore_tnt(&mut self, tag: &NbtTag, chunk: [i32; 2]) -> bool {
        let restored = || {
            if tag.get(IDENTIFIER)?.as_str()? != TNT {
                return None;
            }
            let position = read_vector(tag.get(POSITION)?)?;
            if column_position(block_at(position)) != chunk {
                return None;
            }
            let velocity = read_vector(tag.get(MOTION)?)?;
            let fuse = u32::try_from(tag.get(FUSE)?.as_i16()?).ok()?;
            (1..=PROJECTILE_LIFE_TICKS).contains(&fuse).then_some((
                fuse,
                to_wire(position),
                to_wire(velocity),
            ))
        };
        restored().is_some_and(|(fuse, position, velocity)| {
            self.launch(Projectile::primed_tnt(fuse), None, position, velocity)
                .is_some()
        })
    }
}

impl Flying {
    pub(super) fn tnt_fuse(&self) -> Option<u32> {
        Some(self.projectile.fuse?.saturating_sub(self.age))
    }

    fn tnt_tag(&self) -> Option<NbtTag> {
        let fuse = i16::try_from(self.tnt_fuse()?.max(1)).ok()?;
        let vector = |value: [f32; 3]| NbtTag::List(value.map(NbtTag::Float).to_vec());
        let velocity = if self.stuck.is_some() || self.parked {
            [0.0; 3]
        } else {
            to_wire(self.velocity)
        };
        let fields = [
            (IDENTIFIER, NbtTag::String(TNT.to_owned())),
            (POSITION, vector(self.position())),
            (MOTION, vector(velocity)),
            (FUSE, NbtTag::Short(fuse)),
        ];
        Some(NbtTag::Compound(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        ))
    }
}

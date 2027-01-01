use std::sync::Arc;

use bytes::Bytes;

use crate::batch::BatchStage;
use crate::game::GamePacket;

pub const MAX_PACKED_CATALOGS: usize = 16;

#[derive(Clone)]
struct PackedCatalog {
    packet: GamePacket,
    stage: BatchStage,
    body: Bytes,
}

#[derive(Clone, Default)]
pub struct PackedCatalogs(Vec<PackedCatalog>);

impl PackedCatalogs {
    #[must_use]
    pub fn find(&self, packet: &GamePacket, stage: BatchStage) -> Option<Bytes> {
        let mut packed = self.0.iter();
        packed
            .find(|packed| packed.stage == stage && is_same_catalog(&packed.packet, packet))
            .map(|packed| packed.body.clone())
    }

    pub fn keep(&mut self, packet: &GamePacket, stage: BatchStage, body: Bytes) {
        if !packet.is_catalog() || self.find(packet, stage).is_some() {
            return;
        }
        if self.0.len() >= MAX_PACKED_CATALOGS {
            self.0.remove(0);
        }
        self.0.push(PackedCatalog {
            packet: packet.clone(),
            stage,
            body,
        });
    }
}

fn is_same_catalog(kept: &GamePacket, asked: &GamePacket) -> bool {
    match (kept, asked) {
        (GamePacket::VoxelShapes(kept), GamePacket::VoxelShapes(asked)) => Arc::ptr_eq(kept, asked),
        (GamePacket::ItemRegistry(kept), GamePacket::ItemRegistry(asked)) => {
            Arc::ptr_eq(kept, asked)
        }
        (GamePacket::BiomeDefinitionList(kept), GamePacket::BiomeDefinitionList(asked)) => {
            Arc::ptr_eq(kept, asked)
        }
        (GamePacket::CreativeContent(kept), GamePacket::CreativeContent(asked)) => {
            Arc::ptr_eq(kept, asked)
        }
        (GamePacket::CraftingData(kept), GamePacket::CraftingData(asked)) => {
            Arc::ptr_eq(kept, asked)
        }
        _ => false,
    }
}

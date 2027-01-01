use std::error::Error;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use meow_protocol::{
    BatchCodec, BatchLimits, BatchMode, BatchStage, CompressionAlgorithm,
    DEFAULT_COMPRESSION_LEVEL, DEFAULT_COMPRESSION_THRESHOLD, GamePacket, MAX_PACKED_CATALOGS,
    PackedCatalogs, ProtocolError,
};

type TestResult = Result<(), Box<dyn Error>>;

const STAGE: BatchStage = BatchStage::PostSettings {
    algorithm: CompressionAlgorithm::Flate,
    threshold: DEFAULT_COMPRESSION_THRESHOLD,
    level: DEFAULT_COMPRESSION_LEVEL,
};

fn codec(mode: BatchMode) -> BatchCodec {
    let mut codec = BatchCodec::new(mode, BatchLimits::default());
    codec.set_stage(STAGE);
    codec
}

fn encoded(packet: &GamePacket) -> Result<BytesMut, ProtocolError> {
    let mut raw = BytesMut::new();
    packet.encode(&mut raw)?;
    Ok(raw)
}

#[test]
fn a_packed_batch_is_the_same_as_one_written_from_the_start() -> TestResult {
    let catalog = meow_vanilla::load()?;
    let packets = [
        GamePacket::VoxelShapes(Arc::clone(&catalog.voxel_shapes)),
        GamePacket::ItemRegistry(Arc::clone(&catalog.items)),
        GamePacket::BiomeDefinitionList(Arc::clone(&catalog.biomes)),
        GamePacket::CreativeContent(Arc::clone(&catalog.creative)),
        GamePacket::CraftingData(Arc::clone(&catalog.crafting)),
    ];
    for mode in [BatchMode::RakNet, BatchMode::NetherNet] {
        for packet in &packets {
            assert!(packet.is_catalog());
            let raw = encoded(packet)?;
            let mut plain = codec(mode);
            let mut packed = codec(mode);
            if mode == BatchMode::RakNet {
                plain.enable_encryption([7; 32])?;
                packed.enable_encryption([7; 32])?;
            }
            let body = codec(BatchMode::NetherNet).pack(&[&raw])?;
            for _ in 0..2 {
                let (mut expected, mut out) = (BytesMut::new(), BytesMut::new());
                plain.encode(&[&raw], &mut expected)?;
                packed.encode_packed(&body, &mut out)?;
                assert_eq!(out, expected);
            }
        }
    }
    Ok(())
}

#[test]
fn only_the_very_same_catalog_is_reused() {
    let first = GamePacket::ItemRegistry(Arc::from(Vec::new()));
    let equal = GamePacket::ItemRegistry(Arc::from(Vec::new()));
    let body = Bytes::from_static(b"first");
    let mut catalogs = PackedCatalogs::default();
    catalogs.keep(&first, STAGE, body.clone());
    assert_eq!(catalogs.find(&first.clone(), STAGE), Some(body.clone()));
    assert_eq!(catalogs.find(&equal, STAGE), None);
    assert_eq!(catalogs.find(&first, BatchStage::PreSettings), None);

    let other = GamePacket::SetTime(1);
    catalogs.keep(&other, STAGE, body);
    assert_eq!(catalogs.find(&other, STAGE), None);
}

#[test]
fn old_catalogs_leave_when_there_are_too_many() {
    let packets: Vec<_> = (0..=MAX_PACKED_CATALOGS)
        .map(|_| GamePacket::CreativeContent(Arc::default()))
        .collect();
    let mut catalogs = PackedCatalogs::default();
    for packet in &packets {
        catalogs.keep(packet, STAGE, Bytes::from_static(b"body"));
    }
    let kept = packets
        .iter()
        .filter(|packet| catalogs.find(packet, STAGE).is_some());
    assert_eq!(kept.count(), MAX_PACKED_CATALOGS);
    assert_eq!(catalogs.find(&packets[0], STAGE), None);
}

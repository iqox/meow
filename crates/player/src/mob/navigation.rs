use super::Mob;
use super::thought::Behavior;
use xo_protocol::CollisionBox;

use crate::dropped_item::{Body, Terrain, block_at, to_wire};
use crate::level::{chunk_of, is_inside};

const DROP_LIMIT: f32 = 1.01;
const STEP_HEIGHT: f64 = 1.0;
const ROUTE_SIZE: usize = 17;
pub(super) const WORLD_SEARCH_BUDGET: usize = 48;

impl Mob {
    pub(super) fn driven_step(
        &self,
        terrain: Terrain<'_>,
        body: Body,
        drive: [f64; 3],
        desired: [f64; 3],
    ) -> [f64; 3] {
        if drive == [0.0; 3] {
            return terrain.clip(body, desired);
        }
        let destination = translated(self.position, drive);
        match self.species.behavior {
            Behavior::Swimmer => {
                let [x, y, z] = destination;
                if terrain.submerges(to_wire([x, y + (body.high[1] - body.low[1]) / 2.0, z])) {
                    terrain.clip(body, drive)
                } else {
                    [0.0; 3]
                }
            }
            Behavior::Flyer => {
                if safe(terrain, destination) {
                    terrain.clip(body, desired)
                } else {
                    terrain.clip(body, self.velocity)
                }
            }
            _ => {
                if !self.ground && self.velocity[1] < -0.25 {
                    return terrain.clip(body, self.velocity);
                }
                let step = terrain.clip(body, desired);
                if let Some(walk) = grounded(
                    terrain,
                    self.position,
                    body,
                    [desired[0], 0.0, desired[2]],
                    step,
                ) {
                    return walk;
                }
                terrain.clip(body, self.velocity)
            }
        }
    }
}

fn translated(position: [f64; 3], step: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| position[axis] + step[axis])
}

fn safe(terrain: Terrain<'_>, at: [f64; 3]) -> bool {
    let at = to_wire(at);
    is_inside(at)
        && terrain.world.is_editable(chunk_of(at))
        && !terrain.submerges(at)
        && !matches!(
            terrain.name_at(at),
            Some(
                "minecraft:lava"
                    | "minecraft:flowing_lava"
                    | "minecraft:fire"
                    | "minecraft:soul_fire"
            )
        )
}

fn grounded(
    terrain: Terrain<'_>,
    from: [f64; 3],
    body: Body,
    direction: [f64; 3],
    flat: [f64; 3],
) -> Option<[f64; 3]> {
    let step = if aligned(direction, flat) {
        flat
    } else {
        let up = terrain.clip(body, [0.0, STEP_HEIGHT, 0.0]);
        if up[1] <= 0.0 {
            return None;
        }
        let raised = terrain.clip(body.moved(up), direction);
        if !aligned(direction, raised) {
            return None;
        }
        [raised[0], up[1], raised[2]]
    };
    let to = translated(from, step);
    if !safe(terrain, to) {
        return None;
    }
    let [x, y, z] = block_at(to);
    if step[1] == 0.0
        && to[1] == f64::from(y)
        && terrain
            .world
            .block([x, y - 1, z])
            .is_some_and(|block| terrain.collision.boxes(block) == [CollisionBox::CUBE])
    {
        return Some(step);
    }
    let reach = to[1] - from[1] + f64::from(DROP_LIMIT);
    #[allow(clippy::cast_possible_truncation)]
    let floor = terrain.floor_below(to_wire(to), 0.010_001, reach as f32)?;
    if (f64::from(floor[1]) - to[1]).abs() > 0.000_01 && !safe(terrain, floor.map(f64::from)) {
        return None;
    }
    if step[1] > 0.0 {
        let drop = terrain.clip(body.moved(step), [0.0, -step[1], 0.0]);
        return Some([step[0], step[1] + drop[1], step[2]]);
    }
    Some(step)
}

fn aligned(wanted: [f64; 3], actual: [f64; 3]) -> bool {
    (wanted[0] - actual[0]).abs() < 0.000_01 && (wanted[2] - actual[2]).abs() < 0.000_01
}

#[derive(Clone, Copy)]
struct Node {
    position: [f64; 3],
    offset: [i32; 2],
    parent: usize,
    depth: u8,
    open: bool,
}

pub(super) fn route(
    terrain: Terrain<'_>,
    origin: [f64; 3],
    body: Body,
    direction: [f64; 3],
    budget: &mut usize,
) -> Vec<[f64; 3]> {
    let goal = translated(origin, super::thought::horizontal(direction, 4.0));
    let root = Node {
        position: origin,
        offset: [0; 2],
        parent: 0,
        depth: 0,
        open: true,
    };
    let mut nodes = [root; ROUTE_SIZE];
    let mut count = 1;
    let mut best = None;
    let mut remaining = (*budget).min(ROUTE_SIZE - 1);
    let score = |node: Node| {
        let [x, _, z] = node.position;
        (goal[0] - x).hypot(goal[2] - z) + f64::from(node.depth) * 0.25
    };
    while remaining > 0 {
        let Some(index) = (0..count)
            .filter(|&i| nodes[i].open)
            .min_by(|&a, &b| score(nodes[a]).total_cmp(&score(nodes[b])))
        else {
            break;
        };
        nodes[index].open = false;
        let node = nodes[index];
        for [x, z] in [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .into_iter()
            .take(remaining)
        {
            let offset = [node.offset[0] + x, node.offset[1] + z];
            if nodes[..count].iter().any(|seen| seen.offset == offset) {
                continue;
            }
            remaining -= 1;
            *budget -= 1;
            let step = [f64::from(x), 0.0, f64::from(z)];
            let body = body.moved(std::array::from_fn(|axis| {
                node.position[axis] - origin[axis]
            }));
            let flat = terrain.clip(body, step);
            let Some(walk) = grounded(terrain, node.position, body, step, flat) else {
                continue;
            };
            let to = translated(node.position, walk);
            let Some(floor) = terrain.floor_below(to_wire(to), 0.10, DROP_LIMIT) else {
                continue;
            };
            let position = [to[0], f64::from(floor[1]), to[2]];
            nodes[count] = Node {
                position,
                offset,
                parent: index,
                depth: node.depth + 1,
                open: true,
            };
            if best.is_none_or(|i| score(nodes[count]) < score(nodes[i])) {
                best = Some(count);
            }
            count += 1;
        }
    }
    let mut path = Vec::new();
    let mut index = best.unwrap_or_default();
    while index != 0 {
        path.push(nodes[index].position);
        index = nodes[index].parent;
    }
    path
}

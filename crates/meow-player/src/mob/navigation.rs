use super::Mob;
use super::thought::{horizontal, scale_to};
use meow_protocol::CollisionBox;

use crate::dropped_item::{Body, Terrain, block_at, to_wire};
use crate::level::{chunk_of, is_inside};

const DROP_LIMIT: f32 = 1.01;
const STEP_HEIGHT: f64 = 1.0;
const ROUTE_SIZE: usize = 17;
const WORLD_SEARCH_BUDGET: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Navigation {
    Walk,
    Generic,
    Climb,
    Fly,
    Hover,
    Float,
    Amphibious,
}

impl Navigation {
    pub(super) fn read(text: &str) -> Option<Self> {
        Some(match text {
            "walk" => Self::Walk,
            "generic" => Self::Generic,
            "climb" => Self::Climb,
            "fly" => Self::Fly,
            "hover" => Self::Hover,
            "float" => Self::Float,
            "amphibious" => Self::Amphibious,
            _ => return None,
        })
    }

    pub(super) fn swims(self) -> bool {
        matches!(self, Self::Float | Self::Amphibious | Self::Generic)
    }

    pub(super) fn in_water(self, terrain: Terrain<'_>, body: Body) -> bool {
        terrain.submerges(to_wire(center(body)))
    }

    fn vertical(self) -> bool {
        self != Self::Walk
    }

    pub(super) fn direction(self, delta: [f64; 3], speed: f64) -> [f64; 3] {
        if self.vertical() {
            scale_to(delta, speed)
        } else {
            horizontal(delta, speed)
        }
    }

    pub(super) fn reached(self, delta: [f64; 3]) -> bool {
        delta[0].hypot(delta[2]) < 0.06 && (!self.vertical() || delta[1].abs() < 0.15)
    }

    fn flies(self) -> bool {
        matches!(self, Self::Fly | Self::Hover)
    }

    fn climbs(self, terrain: Terrain<'_>, body: Body, direction: [f64; 3]) -> bool {
        if !matches!(self, Self::Climb | Self::Generic) {
            return false;
        }
        let [x, y, z] = center(body);
        if terrain.name_at(to_wire([x, y, z])) == Some("minecraft:ladder")
            || terrain.name_at(to_wire([x, body.low[1], z])) == Some("minecraft:ladder")
        {
            return true;
        }
        if self != Self::Climb {
            return false;
        }
        let press = horizontal(direction, 0.14);
        press != [0.0; 3] && !aligned(press, terrain.clip(body, press))
    }

    fn step(
        self,
        terrain: Terrain<'_>,
        from: [f64; 3],
        body: Body,
        desired: [f64; 3],
    ) -> Option<[f64; 3]> {
        let flat = terrain.clip(body, desired);
        let to = body.moved(flat);
        let at = translated(from, flat);
        if self.flies() || self.swims() && self.in_water(terrain, to) {
            return safe(terrain, at, self.swims()).then_some(flat);
        }
        if self != Self::Float
            && self.climbs(terrain, body, desired)
            && (desired[1] > 0.0 || !aligned(desired, flat))
        {
            let up = terrain.clip(body, [0.0, desired[1].max(0.15), 0.0]);
            let across = terrain.clip(body.moved(up), [desired[0], 0.0, desired[2]]);
            let step = [across[0], up[1], across[2]];
            return safe(terrain, translated(from, step), false).then_some(step);
        }
        if self == Self::Float {
            return None;
        }
        let level = [desired[0], 0.0, desired[2]];
        let flat = if desired[1] > 0.0 {
            terrain.clip(body, level)
        } else {
            flat
        };
        grounded(terrain, from, body, level, flat, self.swims())
    }
}

fn center(body: Body) -> [f64; 3] {
    std::array::from_fn(|axis| body.low[axis].midpoint(body.high[axis]))
}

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
        let nav = self.species.navigation;
        let desired = if nav == Navigation::Float {
            drive
        } else {
            desired
        };
        if !nav.flies()
            && !nav.swims()
            && nav != Navigation::Climb
            && !self.ground
            && self.velocity[1] < -0.25
        {
            return terrain.clip(body, self.velocity);
        }
        nav.step(terrain, self.position, body, desired)
            .unwrap_or_else(|| terrain.clip(body, self.velocity))
    }
}

fn translated(position: [f64; 3], step: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| position[axis] + step[axis])
}

fn safe(terrain: Terrain<'_>, at: [f64; 3], water: bool) -> bool {
    let at = to_wire(at);
    is_inside(at)
        && terrain.world.is_editable(chunk_of(at))
        && (water || !terrain.submerges(at))
        && !hazardous(terrain, at)
}

fn grounded(
    terrain: Terrain<'_>,
    from: [f64; 3],
    body: Body,
    direction: [f64; 3],
    flat: [f64; 3],
    water: bool,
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
    if !safe(terrain, to, water) {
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
    if (f64::from(floor[1]) - to[1]).abs() > 0.000_01 && !safe(terrain, floor.map(f64::from), water)
    {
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
    offset: [i32; 3],
    parent: usize,
    cost: f64,
    open: bool,
}

#[derive(PartialEq, Eq)]
struct RouteKey {
    origin: [i32; 3],
    goal: [i32; 3],
    size: [i32; 2],
    navigation: Navigation,
}

pub(super) struct Routes {
    paths: Vec<(RouteKey, Vec<[f64; 3]>)>,
    remaining: usize,
}

impl Default for Routes {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            remaining: WORLD_SEARCH_BUDGET,
        }
    }
}

pub(super) fn route(
    terrain: Terrain<'_>,
    body: Body,
    nav: Navigation,
    direction: [f64; 3],
    destination: Option<[f64; 3]>,
    routes: &mut Routes,
) -> Option<Vec<[f64; 3]>> {
    let [x, _, z] = center(body);
    let origin = [x, body.low[1], z];
    let goal = destination
        .filter(|goal| {
            let delta: [f64; 3] = std::array::from_fn(|axis| goal[axis] - origin[axis]);
            delta
                .into_iter()
                .zip(direction)
                .map(|(a, b)| a * b)
                .sum::<f64>()
                > 0.0
        })
        .unwrap_or_else(|| translated(origin, nav.direction(direction, 4.0)));
    #[allow(clippy::cast_possible_truncation)]
    let size = [
        ((body.high[0] - body.low[0]) * 256.0).round() as i32,
        ((body.high[1] - body.low[1]) * 256.0).round() as i32,
    ];
    let key = RouteKey {
        origin: block_at(origin),
        goal: block_at(goal),
        size,
        navigation: nav,
    };
    if let Some((_, path)) = routes.paths.iter().find(|(saved, _)| *saved == key) {
        return Some(path.clone());
    }
    if routes.remaining < 4 {
        return None;
    }
    let path = search(terrain, body, origin, goal, nav, &mut routes.remaining);
    routes.paths.push((key, path.clone()));
    Some(path)
}

fn search(
    terrain: Terrain<'_>,
    body: Body,
    origin: [f64; 3],
    goal: [f64; 3],
    nav: Navigation,
    budget: &mut usize,
) -> Vec<[f64; 3]> {
    let root = Node {
        position: origin,
        offset: [0; 3],
        parent: 0,
        cost: 0.0,
        open: true,
    };
    let mut nodes = [root; ROUTE_SIZE];
    let mut count = 1;
    let mut best = None;
    let mut remaining = (*budget).min(ROUTE_SIZE - 1);
    let score = |node: Node| {
        let [x, y, z] = node.position;
        let vertical = if nav.vertical() {
            (goal[1] - y).abs()
        } else {
            0.0
        };
        (goal[0] - x).hypot(goal[2] - z) + vertical + node.cost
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
        let directions = [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 0, 1],
            [0, 0, -1],
            [0, 1, 0],
            [0, -1, 0],
        ];
        for edge in directions
            .into_iter()
            .take(if nav.vertical() { 6 } else { 4 })
        {
            if remaining == 0 {
                break;
            }
            let offset = std::array::from_fn(|axis| node.offset[axis] + edge[axis]);
            if nodes[..count].iter().any(|seen| seen.offset == offset) {
                continue;
            }
            remaining -= 1;
            *budget -= 1;
            let step = edge.map(f64::from);
            let body = body.moved(std::array::from_fn(|axis| {
                node.position[axis] - origin[axis]
            }));
            let Some(walk) = nav.step(terrain, node.position, body, step) else {
                continue;
            };
            if !aligned(step, walk) || (step[1] != 0.0 && (step[1] - walk[1]).abs() > 0.01) {
                continue;
            }
            let mut position = translated(node.position, walk);
            let moved = body.moved(walk);
            if !nav.flies()
                && !(nav.swims() && nav.in_water(terrain, moved))
                && !nav.climbs(terrain, moved, step)
            {
                let Some(floor) = terrain.floor_below(to_wire(position), 0.10, DROP_LIMIT) else {
                    continue;
                };
                position[1] = f64::from(floor[1]);
            }
            nodes[count] = Node {
                position,
                offset,
                parent: index,
                cost: node.cost + route_cost(terrain, position),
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

fn route_cost(terrain: Terrain<'_>, [x, y, z]: [f64; 3]) -> f64 {
    let danger = [
        [x + 1.0, y, z],
        [x - 1.0, y, z],
        [x, y, z + 1.0],
        [x, y, z - 1.0],
    ]
    .into_iter()
    .any(|at| hazardous(terrain, to_wire(at)));
    if danger { 0.85 } else { 0.25 }
}

fn hazardous(terrain: Terrain<'_>, at: [f32; 3]) -> bool {
    matches!(
        terrain.name_at(at),
        Some(
            "minecraft:lava" | "minecraft:flowing_lava" | "minecraft:fire" | "minecraft:soul_fire"
        )
    )
}

pub(super) fn closed_door(
    terrain: Terrain<'_>,
    body: Body,
    direction: [f64; 3],
) -> Option<[i32; 3]> {
    let step = horizontal(direction, 0.3);
    let clip = terrain.clip(body, step);
    if aligned(step, clip) {
        return None;
    }
    let area = body.moved(step);
    terrain.solids(area).into_iter().find_map(|(at, obstacle)| {
        let state = terrain.blocks.state(terrain.world.block(at)?)?;
        let name = state.name.strip_prefix("minecraft:")?;
        (name != "iron_door"
            && crate::placement::is_door(name)
            && !crate::support::is_set(&state.states, "open_bit")
            && (0..3).all(|axis| area.overlaps(&obstacle, axis)))
        .then_some(at)
    })
}

pub(super) fn clear_sight(terrain: Terrain<'_>, start: [f64; 3], end: [f64; 3]) -> bool {
    let step: [f64; 3] = std::array::from_fn(|axis| end[axis] - start[axis]);
    let mut block = block_at(start);
    let direction = step.map(|value| if value > 0.0 { 1 } else { -1 });
    let stride = step.map(|value| 1.0 / value.abs());
    let mut next: [f64; 3] = std::array::from_fn(|axis| {
        if step[axis] == 0.0 {
            f64::INFINITY
        } else {
            (f64::from(block[axis] + i32::from(direction[axis] > 0)) - start[axis]) / step[axis]
        }
    });
    let mut entered = 0.0;
    loop {
        let axis = if next[0] <= next[1] && next[0] <= next[2] {
            0
        } else if next[1] <= next[2] {
            1
        } else {
            2
        };
        let leaves = next[axis].min(1.0);
        let blocked = |body| crate::projectile::entry(body, start, step).is_some();
        if terrain.shapes_at(block).any(blocked) {
            return false;
        }
        let low_y = (start[1] + step[1] * entered).min(start[1] + step[1] * leaves);
        let [x, y, z] = block;
        if low_y <= f64::from(y) + 0.5 && terrain.shapes_at([x, y - 1, z]).any(blocked) {
            return false;
        }
        if next[axis] > 1.0 {
            return true;
        }
        block[axis] += direction[axis];
        entered = leaves;
        next[axis] += stride[axis];
    }
}

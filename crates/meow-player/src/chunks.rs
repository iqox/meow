pub const CHUNKS_PER_TICK: usize = 4;
pub const MAX_CHUNKS_PER_TICK: usize = 48;
const TICKS_TO_CATCH_UP: usize = 4;
const CELLS_PER_WORD: usize = 64;

#[derive(Clone, Debug)]
pub struct ChunkView {
    center: [i32; 2],
    radius: i32,
    sent: Grid,
    pending: Vec<[i32; 2]>,
}

#[derive(Clone, Debug)]
struct Grid {
    center: [i32; 2],
    radius: i32,
    cells: Box<[u64]>,
}

impl Grid {
    fn new(center: [i32; 2], radius: i32) -> Self {
        let side = usize::try_from(i64::from(radius) * 2 + 1).unwrap_or(0);
        Self {
            center,
            radius,
            cells: vec![0; (side * side).div_ceil(CELLS_PER_WORD)].into(),
        }
    }

    fn cell(&self, [x, z]: [i32; 2]) -> Option<(usize, u64)> {
        let radius = i64::from(self.radius);
        let side = 2 * radius + 1;
        let row = i64::from(x) - i64::from(self.center[0]) + radius;
        let place = i64::from(z) - i64::from(self.center[1]) + radius;
        if !(0..side).contains(&row) || !(0..side).contains(&place) {
            return None;
        }
        let cell = usize::try_from(row * side + place).ok()?;
        Some((cell / CELLS_PER_WORD, 1 << (cell % CELLS_PER_WORD)))
    }

    fn contains(&self, chunk: [i32; 2]) -> bool {
        self.cell(chunk)
            .and_then(|(word, bit)| Some(self.cells.get(word)? & bit != 0))
            .unwrap_or(false)
    }

    fn insert(&mut self, chunk: [i32; 2]) {
        if let Some((word, bit)) = self.cell(chunk)
            && let Some(word) = self.cells.get_mut(word)
        {
            *word |= bit;
        }
    }

    fn iter(&self) -> impl Iterator<Item = [i32; 2]> {
        circle(self.center, self.radius).filter(|chunk| self.contains(*chunk))
    }
}

impl ChunkView {
    #[must_use]
    pub fn new(center: [i32; 2], radius: i32, sent_radius: i32) -> Self {
        let mut view = Self {
            center,
            radius,
            sent: Grid::new(center, radius),
            pending: Vec::new(),
        };
        for chunk in circle(center, sent_radius.min(radius)) {
            view.sent.insert(chunk);
        }
        view.refresh();
        view
    }

    #[must_use]
    pub fn center(&self) -> [i32; 2] {
        self.center
    }

    #[must_use]
    pub fn radius(&self) -> i32 {
        self.radius
    }

    #[must_use]
    pub fn is_sent(&self, chunk: [i32; 2]) -> bool {
        self.sent.contains(chunk)
    }

    #[must_use]
    pub fn pending(&self) -> &[[i32; 2]] {
        &self.pending
    }

    pub fn chunks(&self) -> impl Iterator<Item = [i32; 2]> {
        self.sent.iter().chain(self.pending.iter().copied())
    }

    pub(crate) fn sent(&self) -> impl Iterator<Item = [i32; 2]> {
        self.sent.iter()
    }

    pub fn move_to(&mut self, center: [i32; 2]) -> bool {
        if center == self.center {
            return false;
        }
        self.center = center;
        self.refresh();
        true
    }

    pub fn set_radius(&mut self, radius: i32) {
        self.radius = radius;
        self.refresh();
    }

    pub fn next_batch(
        &mut self,
        allowance: usize,
        ready: impl Fn([i32; 2]) -> bool,
    ) -> Vec<[i32; 2]> {
        let share = self.pending.len() / TICKS_TO_CATCH_UP;
        let share = share.clamp(CHUNKS_PER_TICK, MAX_CHUNKS_PER_TICK);
        let batch: Vec<[i32; 2]> = self
            .pending
            .iter()
            .copied()
            .filter(|chunk| ready(*chunk))
            .take(share.min(allowance))
            .collect();
        if batch.is_empty() {
            return batch;
        }
        let mut selected = batch.iter().peekable();
        self.pending
            .retain(|chunk| selected.next_if_eq(&chunk).is_none());
        for chunk in &batch {
            self.sent.insert(*chunk);
        }
        batch
    }

    fn refresh(&mut self) {
        let (center, radius) = (self.center, self.radius);
        let known = std::mem::replace(&mut self.sent, Grid::new(center, radius));
        self.pending.clear();
        for chunk in circle(center, radius) {
            if known.contains(chunk) {
                self.sent.insert(chunk);
            } else {
                self.pending.push(chunk);
            }
        }
        self.pending
            .sort_unstable_by_key(|chunk| (distance(center, *chunk), *chunk));
    }
}

fn circle(center: [i32; 2], radius: i32) -> impl Iterator<Item = [i32; 2]> {
    (-radius..=radius)
        .flat_map(move |dx| {
            (-radius..=radius).filter_map(move |dz| {
                Some([center[0].checked_add(dx)?, center[1].checked_add(dz)?])
            })
        })
        .filter(move |chunk| within(center, radius, *chunk))
}

fn within(center: [i32; 2], radius: i32, chunk: [i32; 2]) -> bool {
    distance(center, chunk) <= i64::from(radius) * i64::from(radius)
}

fn distance(center: [i32; 2], chunk: [i32; 2]) -> i64 {
    let dx = i64::from(chunk[0]) - i64::from(center[0]);
    let dz = i64::from(chunk[1]) - i64::from(center[1]);
    dx * dx + dz * dz
}

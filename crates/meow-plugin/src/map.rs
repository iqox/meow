use meow_contract::{Order, PictureData};

use crate::wire::order;

const MAX_SIDE: u8 = 128;
const MAX_COLOURS: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picture {
    width: u8,
    height: u8,
    palette: Vec<[u8; 3]>,
    pixels: Vec<u8>,
}

impl Picture {
    #[must_use]
    pub fn new(width: u8, height: u8) -> Self {
        let is_valid = (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height);
        if !is_valid {
            return Self {
                width,
                height,
                palette: Vec::new(),
                pixels: Vec::new(),
            };
        }
        Self {
            width,
            height,
            palette: vec![[0; 3]],
            pixels: vec![0; usize::from(width) * usize::from(height)],
        }
    }

    #[must_use]
    pub fn fill(mut self, colour: [u8; 3]) -> Self {
        if self.pixels.is_empty() {
            return self;
        }
        self.palette.clear();
        self.palette.push(colour);
        self.pixels.fill(0);
        self
    }

    #[must_use]
    pub fn set(mut self, x: u8, y: u8, colour: [u8; 3]) -> Self {
        if self.pixels.is_empty() || x >= self.width || y >= self.height {
            return self;
        }
        let place = usize::from(y) * usize::from(self.width) + usize::from(x);
        if place < self.pixels.len() {
            let index = self.colour_index(colour);
            if let Some(pixel) = self.pixels.get_mut(place) {
                *pixel = index;
            }
        }
        self
    }

    #[must_use]
    pub fn rectangle(mut self, x: u8, y: u8, width: u8, height: u8, colour: [u8; 3]) -> Self {
        if self.pixels.is_empty() {
            return self;
        }
        let end_x = x.saturating_add(width).min(self.width);
        let end_y = y.saturating_add(height).min(self.height);
        if x >= end_x || y >= end_y {
            return self;
        }
        let index = self.colour_index(colour);
        let row_width = usize::from(self.width);
        let start_x = usize::from(x);
        let stop_x = usize::from(end_x);
        for row in usize::from(y)..usize::from(end_y) {
            let base = row * row_width;
            if let Some(slice) = self.pixels.get_mut(base + start_x..base + stop_x) {
                slice.fill(index);
            }
        }
        self
    }

    fn colour_index(&mut self, colour: [u8; 3]) -> u8 {
        if let Some(index) = self.palette.iter().position(|known| *known == colour) {
            return u8::try_from(index).unwrap_or(u8::MAX);
        }
        if self.palette.len() < MAX_COLOURS {
            let index = self.palette.len();
            self.palette.push(colour);
            return u8::try_from(index).unwrap_or(u8::MAX);
        }
        let nearest = self
            .palette
            .iter()
            .enumerate()
            .min_by_key(|(_, known)| colour_distance(**known, colour))
            .map_or(0, |(index, _)| index);
        u8::try_from(nearest).unwrap_or(u8::MAX)
    }

    fn wire(self) -> PictureData {
        PictureData {
            width: self.width,
            height: self.height,
            palette: self.palette,
            pixels: self.pixels,
        }
    }
}

pub fn draw_map(name: impl Into<String>, picture: Picture) {
    order(Order::DrawMap(name.into(), picture.wire()));
}

pub fn erase_map(name: impl Into<String>) {
    order(Order::EraseMap(name.into()));
}

fn colour_distance(first: [u8; 3], second: [u8; 3]) -> u32 {
    let mut total = 0_u32;
    for (left, right) in first.into_iter().zip(second) {
        let difference = i32::from(left) - i32::from(right);
        total = total.saturating_add(difference.unsigned_abs().pow(2));
    }
    total
}

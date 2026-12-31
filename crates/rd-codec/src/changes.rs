use rd_core::ScreenFrame;

/// Side length of the squares that are compared and sent separately
const TILE: u32 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Changes {
    None,
    /// Only these tiles differ
    Tiles(Vec<Rect>),
    /// The size changed, or so much that sending everything is cheaper
    Everything,
}

/// The squares that cover a picture of this size, row by row
pub fn all_tiles(width: u32, height: u32) -> impl Iterator<Item = Rect> {
    (0..height).step_by(TILE as usize).flat_map(move |y| {
        (0..width).step_by(TILE as usize).map(move |x| Rect {
            x,
            y,
            width: TILE.min(width - x),
            height: TILE.min(height - y),
        })
    })
}

/// Compare a frame with the one before it.
pub fn find_changes(previous: &ScreenFrame, current: &ScreenFrame) -> Changes {
    if (previous.width, previous.height, previous.format) != (current.width, current.height, current.format)
        || previous.data.len() != current.data.len()
        || !current.is_valid()
    {
        return Changes::Everything;
    }
    let (width, height) = (current.width, current.height);
    let stride = width as usize * 4;
    let tile_count = width.div_ceil(TILE) * height.div_ceil(TILE);
    let limit = (tile_count * 3 / 10) as usize;

    let mut tiles = Vec::new();
    for y in (0..height).step_by(TILE as usize) {
        let tile_height = TILE.min(height - y);
        let band = y as usize * stride..(y + tile_height) as usize * stride;
        let (old, new) = (&previous.data[band.clone()], &current.data[band]);
        // Most rows of tiles are unchanged, and comparing them at once is fastest
        if old == new {
            continue;
        }
        for x in (0..width).step_by(TILE as usize) {
            let tile_width = TILE.min(width - x);
            let columns = x as usize * 4..(x + tile_width) as usize * 4;
            let differs = old
                .chunks_exact(stride)
                .zip(new.chunks_exact(stride))
                .any(|(old, new)| old[columns.clone()] != new[columns.clone()]);
            if differs {
                tiles.push(Rect { x, y, width: tile_width, height: tile_height });
                if tiles.len() > limit {
                    return Changes::Everything;
                }
            }
        }
    }
    if tiles.is_empty() {
        Changes::None
    } else {
        Changes::Tiles(tiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> ScreenFrame {
        ScreenFrame { data: vec![0; (width * height * 4) as usize], width, height, ..Default::default() }
    }

    #[test]
    fn finds_only_the_changed_tiles() {
        let old = frame(1000, 700);
        assert_eq!(find_changes(&old, &old.clone()), Changes::None);

        let mut new = old.clone();
        // The last pixel lies in a tile cut off by the right and bottom edges
        *new.data.last_mut().unwrap() = 1;
        new.data[(130 * 1000 + 300) * 4] = 1;
        assert_eq!(
            find_changes(&old, &new),
            Changes::Tiles(vec![
                Rect { x: 256, y: 128, width: 128, height: 128 },
                Rect { x: 896, y: 640, width: 104, height: 60 },
            ])
        );
    }

    #[test]
    fn large_changes_and_new_sizes_mean_everything() {
        let old = frame(1000, 700);
        let mut new = old.clone();
        new.data.fill(9);
        assert_eq!(find_changes(&old, &new), Changes::Everything);
        assert_eq!(find_changes(&old, &frame(700, 1000)), Changes::Everything);
        assert_eq!(find_changes(&ScreenFrame::default(), &old), Changes::Everything);
    }
}

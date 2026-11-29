//! Grid spacing fills the usable desktop without adding overlapping partial edge cells.

pub const ORIGIN: f64 = 3.0;

/// A finite occupied set always has a free column. Do not collapse excess items
/// back onto (0,0) after an arbitrary number of off-screen columns.
pub fn first_free(
    occupied: &std::collections::HashSet<(i32, i32)>,
    _cols: i32,
    rows: i32,
) -> (i32, i32) {
    let rows = rows.max(1);
    for column in 0..=occupied.len() / rows as usize {
        for row in 0..rows {
            let cell = (column as i32, row);
            if !occupied.contains(&cell) {
                return cell;
            }
        }
    }
    unreachable!("a finite occupied set cannot fill the extra column")
}

/// Free placement deliberately permits shared cells; reloading must keep the same coordinates.
pub fn restore_position(
    (x, y): (f64, f64),
    cols: i32,
    rows: i32,
    align: bool,
    occupied: &std::collections::HashSet<(i32, i32)>,
) -> Option<(f64, f64)> {
    let (x, y) = if align {
        (x.round(), y.round())
    } else {
        (x, y)
    };
    if !x.is_finite()
        || !y.is_finite()
        || x < -0.01
        || y < -0.01
        || x > f64::from(cols) - 0.99
        || y > f64::from(rows) - 0.99
        || (align && occupied.contains(&(x.round() as i32, y.round() as i32)))
    {
        None
    } else {
        Some((x, y))
    }
}

/// Overflow stays at its stored coordinates. A menu takes the top-right cell only
/// when needed; tiles intersecting that reserved cell join the menu instead of being covered.
pub fn overflow_indices(
    positions: &[(f64, f64)],
    cols: i32,
    rows: i32,
    step: (f64, f64),
    tile: (f64, f64),
) -> Vec<usize> {
    let outside = |&(x, y): &(f64, f64)| {
        x < 0.0 || y < 0.0 || x > f64::from(cols - 1) + 0.01 || y > f64::from(rows - 1) + 0.01
    };
    if !positions.iter().any(outside) {
        return Vec::new();
    }
    let origin = |&(x, y): &(f64, f64)| {
        (
            (ORIGIN + x * step.0 + 1.0).round(),
            (ORIGIN + y * step.1).round(),
        )
    };
    let (right, top) = origin(&(f64::from(cols - 1), 0.0));
    positions
        .iter()
        .enumerate()
        .filter_map(|(index, point)| {
            let (x, y) = origin(point);
            let covered =
                x < right + tile.0 && x + tile.0 > right && y < top + tile.1 && y + tile.1 > top;
            (outside(point) || covered).then_some(index)
        })
        .collect()
}

/// Mutter may already have clipped the desktop to its work area; reserve the bar only once.
pub fn usable_height(actual: i32, monitor: i32, reserved: i32) -> f64 {
    actual.min((monitor - reserved).max(0)).max(0) as f64
}

/// Keep the cell count and saved grid coordinates, spreading spare pixels between cells.
/// `cell` remains the tile's reserved footprint; only the distance between origins grows.
pub fn axis(span: f64, cell: f64) -> (i32, f64) {
    let usable = (span - 2.0 * ORIGIN).max(0.0);
    let count = ((usable / cell).floor() as i32).max(1);
    let step = if count > 1 {
        (usable - cell) / f64::from(count - 1)
    } else {
        cell
    };
    (count, step)
}

/// Match the pixel-rounded origins used to draw tiles, including a fractional grid step.
pub fn cell_at(point: f64, step: f64, count: i32) -> i32 {
    let cell = (((point - ORIGIN) / step).floor() as i32).clamp(0, count - 1);
    if cell + 1 < count && (ORIGIN + f64::from(cell + 1) * step).round() <= point {
        cell + 1
    } else if cell > 0 && (ORIGIN + f64::from(cell) * step).round() > point {
        cell - 1
    } else {
        cell
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_free_positions_survive_reload_and_alignment_still_resolves_cells() {
        let mut occupied = std::collections::HashSet::new();
        for point in [(0.0, 0.0), (0.4, 0.0)] {
            assert_eq!(restore_position(point, 5, 3, false, &occupied), Some(point));
            occupied.insert((point.0.round() as i32, point.1.round() as i32));
        }
        assert_eq!(restore_position((0.4, 0.0), 5, 3, true, &occupied), None);
        assert_eq!(restore_position((5.0, 0.0), 5, 3, false, &occupied), None);
    }

    #[test]
    fn full_desktop_exposes_overflow_without_covering_or_changing_saved_positions() {
        let saved: Vec<_> = (0..16).map(|i| ((i / 3) as f64, (i % 3) as f64)).collect();
        let (cols, dx) = axis(800.0, 136.0);
        let (rows, dy) = axis(552.0, 180.0);
        assert_eq!((cols, rows), (5, 3));
        // Item 15 is outside; item 12 occupies the menu's reserved top-right cell.
        assert_eq!(
            overflow_indices(&saved, cols, rows, (dx, dy), (134.0, 180.0)),
            vec![12, 15]
        );
        assert_eq!(saved[15], (5.0, 0.0));
        let (wider, dx) = axis(1200.0, 136.0);
        assert!(overflow_indices(&saved, wider, rows, (dx, dy), (134.0, 180.0)).is_empty());
    }

    #[test]
    fn very_full_desktop_never_stacks_excess_items_at_the_first_cell() {
        let occupied: std::collections::HashSet<_> = (0..1200).map(|i| (i / 3, i % 3)).collect();
        assert_eq!(first_free(&occupied, 5, 3), (400, 0));
    }

    #[test]
    fn overflow_menu_also_clears_fractional_tiles_and_handles_a_single_visible_cell() {
        assert_eq!(
            overflow_indices(
                &[(1.6, 0.2), (3.0, 0.0)],
                3,
                2,
                (100.0, 100.0),
                (98.0, 100.0)
            ),
            vec![0, 1]
        );
        assert_eq!(
            overflow_indices(
                &[(0.0, 0.0), (1.0, 0.0)],
                1,
                1,
                (100.0, 100.0),
                (98.0, 100.0)
            ),
            vec![0, 1]
        );
    }

    #[test]
    fn last_cell_reaches_both_edges_without_overlapping() {
        for (width, height) in [
            (1920.0, 1080.0),
            (1366.0, 768.0),
            (1280.0, 720.0),
            (3840.0, 2160.0),
        ] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                for (cw, ch) in [(76.0, 80.0), (76.0, 100.0), (112.0, 148.0)] {
                    for text_scale in [1.0, 1.5, 2.0] {
                        let cw: f64 = cw + (text_scale - 1.0) * 24.0;
                        let ch: f64 = ch + (text_scale - 1.0) * 32.0;
                        for bar in [0.0, 48.0] {
                            for (span, cell) in [
                                (width / scale, cw.round()),
                                (height / scale - bar, ch.round()),
                            ] {
                                let (count, step) = axis(span, cell);
                                assert_eq!(
                                    count,
                                    (((span - 2.0 * ORIGIN) / cell).floor() as i32).max(1)
                                );
                                assert!(step >= cell - 0.000001, "adjacent tiles must not overlap");
                                if count > 1 {
                                    let last_end = ORIGIN + f64::from(count - 1) * step + cell;
                                    assert!((span - ORIGIN - last_end).abs() < 0.000001);
                                    // A drag to the final origin converts back to its saved integer cell.
                                    let last_start = ORIGIN + f64::from(count - 1) * step;
                                    assert_eq!(
                                        ((last_start - ORIGIN) / step).round() as i32,
                                        count - 1
                                    );
                                    for index in 0..count {
                                        let pixel = (ORIGIN + f64::from(index) * step).round();
                                        assert_eq!(cell_at(pixel, step, count), index);
                                        if index > 0 {
                                            assert_eq!(
                                                cell_at(pixel - 1.0, step, count),
                                                index - 1
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn exact_fit_keeps_existing_spacing() {
        assert_eq!(axis(766.0, 76.0), (10, 76.0));
        assert_eq!(axis(1006.0, 100.0), (10, 100.0));
    }

    #[test]
    fn taskbar_is_reserved_once_for_full_or_constrained_desktops() {
        assert_eq!(usable_height(900, 900, 48), 852.0);
        assert_eq!(usable_height(852, 900, 48), 852.0);
        assert_eq!(usable_height(900, 900, 0), 900.0);
        assert_eq!(usable_height(852, 900, 0), 852.0);
        assert_eq!(usable_height(0, 900, 48), 0.0);
        assert_eq!(usable_height(30, 30, 48), 0.0);
    }

    #[test]
    fn small_workareas_keep_one_finite_cell() {
        for span in [0.0, 1.0, 6.0, 50.0, 106.0, 180.0] {
            let (count, step) = axis(span, 100.0);
            assert_eq!(count, 1);
            assert_eq!(step, 100.0);
        }
    }
}

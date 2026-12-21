//! The quiet field of characters behind the window of a new conversation: dots, with a ripple in the upper left.

/// The characters of the ripple, from faint to strong.
const SHADES: [char; 7] = ['·', ':', '-', '=', '+', '*', '#'];

/// `rows` lines of `columns` cells, each a character and a space. It never changes, so it costs nothing after it is drawn.
pub(crate) fn backdrop(columns: usize, rows: usize) -> Vec<String> {
  (0..rows)
    .map(|row| {
      (0..columns)
        .flat_map(|column| {
          let (x, y) = (column as f32, row as f32 * 1.6);
          // Waves that die away with the distance from the corner.
          let wave = ((x * 0.22 + y * 0.31).sin() + (x * 0.11 - y * 0.47).sin()) * 0.5;
          let fade = (1. - (x * x + y * y * 3.).sqrt() / 55.).max(0.);
          let level = (wave.abs() * fade * SHADES.len() as f32) as usize;
          [SHADES[level.min(SHADES.len() - 1)], ' ']
        })
        .collect()
    })
    .collect()
}

//! Where the desktop dancer is drawn, as a coarse outline: the part of its window that catches
//! the mouse on X11.
//!
//! Asking X11 where the mouse is, to decide whether the window should catch it, does not work
//! under Wayland: XWayland only learns of the mouse while it is over an X11 window that takes
//! input, so a window that lets clicks through would never hear that the mouse came back. With
//! an outline the X server, and through it the Wayland compositor, decides by itself.

use egui_glow::glow::{self, HasContext};

/// A rectangle in pixels from the top left: x, y, width and height.
pub type Rectangle = [i32; 4];

/// What is at least this opaque can be grabbed: the dancer and its podium, but not its
/// reflection or the spotlights' beams.
pub const SOLID_ALPHA: u8 = 110;
/// The outline is measured in about this many rows at most.
const ROWS: i32 = 110;

/// Reads the outline from the frame just drawn, through a small copy the GPU scales down.
#[derive(Default)]
pub struct Outline {
    copy: Option<Copy>,
}

struct Copy {
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
    width: i32,
    height: i32,
    /// How many times the copy is halved; a cell is `1 << level` pixels wide.
    level: i32,
}

impl Outline {
    /// The rectangles that cover what the window shows, `width` × `height` pixels, with a cell
    /// to spare around it so that thin parts are easy to grab. Call it while the window's own
    /// framebuffer holds the finished frame. `None` if the graphics driver refuses.
    pub fn read(&mut self, gl: &glow::Context, width: i32, height: i32) -> Option<Vec<Rectangle>> {
        if width < 8 || height < 8 {
            return None;
        }
        unsafe {
            if self.copy.as_ref().map_or(true, |copy| (copy.width, copy.height) != (width, height)) {
                self.free(gl);
                self.copy = Copy::new(gl, width, height);
            }
            let copy = self.copy.as_ref()?;
            let (columns, rows) = ((width >> copy.level).max(1), (height >> copy.level).max(1));
            let mut pixels = vec![0u8; (columns * rows * 4) as usize];
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(copy.texture));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, 0, 0, width, height);
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(copy.framebuffer));
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.read_pixels(
                0,
                0,
                columns,
                rows,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);

            // OpenGL counts rows from the bottom.
            let solid: Vec<bool> = pixels
                .chunks_exact((columns * 4) as usize)
                .rev()
                .flat_map(|row| row.chunks_exact(4).map(|pixel| pixel[3] >= SOLID_ALPHA))
                .collect();
            Some(cover(&solid, columns as usize, width, height))
        }
    }

    fn free(&mut self, gl: &glow::Context) {
        if let Some(copy) = self.copy.take() {
            unsafe {
                gl.delete_framebuffer(copy.framebuffer);
                gl.delete_texture(copy.texture);
            }
        }
    }
}

impl Copy {
    unsafe fn new(gl: &glow::Context, width: i32, height: i32) -> Option<Self> {
        let level = (2..5).find(|level| height >> level <= ROWS).unwrap_or(5);
        let texture = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width,
            height,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_NEAREST as i32);
        gl.generate_mipmap(glow::TEXTURE_2D);
        gl.bind_texture(glow::TEXTURE_2D, None);
        let Ok(framebuffer) = gl.create_framebuffer() else {
            gl.delete_texture(texture);
            return None;
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), level);
        let complete = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if !complete {
            gl.delete_framebuffer(framebuffer);
            gl.delete_texture(texture);
            return None;
        }
        Some(Self {
            texture,
            framebuffer,
            width,
            height,
            level,
        })
    }
}

/// Covers the solid cells, and the cells around each, with rectangles. `solid` holds the rows
/// from the top, `columns` cells each, spread over `width` × `height` pixels.
fn cover(solid: &[bool], columns: usize, width: i32, height: i32) -> Vec<Rectangle> {
    let rows = solid.len() / columns.max(1);
    let near = |row: usize, column: usize| {
        (row.saturating_sub(1)..=(row + 1).min(rows - 1))
            .any(|row| (column.saturating_sub(1)..=(column + 1).min(columns - 1)).any(|column| solid[row * columns + column]))
    };
    let x = |column: usize| (column as i64 * i64::from(width) / columns as i64) as i32;
    let y = |row: usize| (row as i64 * i64::from(height) / rows as i64) as i32;

    let mut rectangles: Vec<Rectangle> = Vec::new();
    // The runs of cells in the row above, which the next row's extend when they are alike.
    let mut above: Vec<(usize, usize)> = Vec::new();
    for row in 0..rows {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for column in 0..columns {
            if near(row, column) {
                match runs.last_mut() {
                    Some(run) if run.1 == column => run.1 += 1,
                    _ => runs.push((column, column + 1)),
                }
            }
        }
        if !runs.is_empty() && runs == above {
            let bottom = y(row + 1);
            let from = rectangles.len() - runs.len();
            for rectangle in &mut rectangles[from..] {
                rectangle[3] = bottom - rectangle[1];
            }
        } else {
            rectangles.extend(runs.iter().map(|&(from, to)| [x(from), y(row), x(to) - x(from), y(row + 1) - y(row)]));
        }
        above = runs;
    }
    rectangles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains(rectangles: &[Rectangle], x: i32, y: i32) -> bool {
        rectangles.iter().any(|&[left, top, width, height]| (left..left + width).contains(&x) && (top..top + height).contains(&y))
    }

    #[test]
    fn the_outline_covers_what_is_drawn_and_little_more() {
        // A post two cells wide in the middle of ten by eight cells, over 100 by 81 pixels.
        let (columns, rows) = (10, 8);
        let solid: Vec<bool> = (0..rows * columns).map(|cell| (4..6).contains(&(cell % columns)) && cell / columns >= 3).collect();
        let outline = cover(&solid, columns, 100, 81);
        // Alike rows share a rectangle.
        assert_eq!(outline, [[30, 20, 40, 61]]);
        for (x, y) in [(45, 40), (32, 25), (69, 80)] {
            assert!(contains(&outline, x, y));
        }
        for (x, y) in [(10, 40), (90, 40), (50, 5)] {
            assert!(!contains(&outline, x, y));
        }
    }

    #[test]
    fn separate_parts_get_rectangles_of_their_own() {
        let solid = [
            true, false, false, false, false, true, //
            false, false, false, false, false, false, //
            false, false, false, false, false, false, //
        ];
        let outline = cover(&solid, 6, 60, 30);
        assert_eq!(outline, [[0, 0, 20, 20], [40, 0, 20, 20]]);
        assert!(cover(&[false; 18], 6, 60, 30).is_empty());
    }
}

//! Copy only the window geometry while the pool is mapped. Clients can put
//! multiple buffers in a pool, pad scanlines, or attach a HiDPI surface.
use crate::Layer;
use anyhow::{Context, Result, ensure};
use smithay::{
    reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_shm::Format},
    utils::{Logical, Rectangle},
    wayland::shm::{BufferData, with_buffer_contents},
};

struct Layout {
    offset: usize,
    stride: usize,
    row: usize,
    rows: usize,
    origin: (i32, i32),
}
impl Layout {
    fn checked(
        data: &BufferData,
        len: usize,
        scale: i32,
        geometry: Option<Rectangle<i32, Logical>>,
    ) -> Result<Self> {
        let BufferData {
            width,
            height,
            stride,
            offset,
            format,
        } = *data;
        ensure!(
            matches!(format, Format::Xrgb8888 | Format::Argb8888),
            "Unsupported SHM format"
        );
        ensure!(
            scale > 0 && width > 0 && height > 0 && width % scale == 0 && height % scale == 0,
            "Invalid surface size"
        );
        ensure!(
            offset >= 0 && stride > 0 && width <= stride / 4,
            "Invalid buffer stride or offset"
        );
        let end = offset as u64 + (height - 1) as u64 * stride as u64 + width as u64 * 4;
        ensure!(end <= len as u64, "Buffer outside SHM pool");
        let (w, h) = (width / scale, height / scale);
        let (x, y, r, b) = if let Some(g) = geometry {
            (
                g.loc.x.max(0),
                g.loc.y.max(0),
                w.min(g.loc.x.saturating_add(g.size.w)),
                h.min(g.loc.y.saturating_add(g.size.h)),
            )
        } else {
            (0, 0, w, h)
        };
        ensure!(r > x && b > y, "Empty window geometry");
        let row = ((r - x) * scale) as usize * 4;
        let rows = ((b - y) * scale) as usize;
        ensure!(
            row <= 8192 * 4 && rows <= 8192 && row <= 64 * 1024 * 1024 / rows,
            "Wayland frame exceeds 64 MiB or 8192 pixels per axis"
        );
        let offset =
            offset as usize + (y * scale) as usize * stride as usize + (x * scale) as usize * 4;
        Ok(Self {
            offset,
            stride: stride as usize,
            row,
            rows,
            origin: (x, y),
        })
    }
}

pub fn capture(
    buffer: &WlBuffer,
    scale: i32,
    geometry: Option<Rectangle<i32, Logical>>,
) -> Result<Layer> {
    with_buffer_contents(buffer, |pool, len, data| -> Result<Layer> {
        let layout = Layout::checked(&data, len, scale, geometry)?;
        let mut pixels = vec![0; layout.row * layout.rows];
        for (y, row) in pixels.chunks_exact_mut(layout.row).enumerate() {
            let offset = layout.offset + y * layout.stride;
            // SAFETY: checked() proves every source row lies in this pool and
            // each destination is an equally sized, independent allocation.
            // Never construct a Rust slice borrowing client-writable memory.
            unsafe { std::ptr::copy_nonoverlapping(pool.add(offset), row.as_mut_ptr(), row.len()) };
        }
        convert(&mut pixels, data.format);
        Ok(Layer {
            pixels: pixels.into(),
            width: layout.row as u32 / 4,
            height: layout.rows as u32,
            scale,
            origin: layout.origin,
        })
    })
    .context("Mapping Wayland SHM buffer")?
}

fn convert(pixels: &mut [u8], format: Format) {
    for p in pixels.chunks_exact_mut(4) {
        let [a, r, g, b] = u32::from_ne_bytes([p[0], p[1], p[2], p[3]]).to_be_bytes();
        p.copy_from_slice(&[r, g, b, if format == Format::Xrgb8888 { 255 } else { a }]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padding_geometry_and_scale() {
        let mut data = BufferData {
            format: Format::Argb8888,
            width: 10,
            height: 6,
            stride: 48,
            offset: 16,
        };
        let geom = Rectangle::new((1, 1).into(), (3, 1).into());
        let layout = Layout::checked(&data, 296, 2, Some(geom)).unwrap();
        assert_eq!((layout.offset, layout.row, layout.rows), (120, 24, 2));
        assert!(Layout::checked(&data, 295, 2, None).is_err());
        assert!(Layout::checked(&data, 296, 0, None).is_err());
        data.stride = 32;
        assert!(Layout::checked(&data, 296, 2, None).is_err());
    }
    #[test]
    fn native_byte_order_and_alpha() {
        let mut data = 0x80123456u32.to_ne_bytes();
        convert(&mut data, Format::Argb8888);
        assert_eq!(data, [0x12, 0x34, 0x56, 0x80]);
        let mut data = 0x00123456u32.to_ne_bytes();
        convert(&mut data, Format::Xrgb8888);
        assert_eq!(data, [0x12, 0x34, 0x56, 255]);
    }
}

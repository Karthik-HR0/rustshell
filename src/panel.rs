use crate::ui::Hit;
use smithay_client_toolkit::{
    shell::{wlr_layer::LayerSurface, WaylandSurface},
    shm::{slot::SlotPool, Shm},
};
use tiny_skia::{Color, Pixmap};
use wayland_client::protocol::{wl_output::WlOutput, wl_shm, wl_surface::WlSurface};

/// One layer-shell surface plus its shm pool and software framebuffer.
pub struct Panel {
    pub layer: LayerSurface,
    pub pool: SlotPool,
    pub w: u32,
    pub h: u32,
    pub scale: i32,
    pub configured: bool,
    pub output: Option<WlOutput>,
    pub out_name: String,
    pub hits: Vec<Hit>,
    pm: Option<Pixmap>,
}

impl Panel {
    pub fn new(layer: LayerSurface, shm: &Shm, w: u32, h: u32, output: Option<WlOutput>, out_name: String) -> Panel {
        let pool = SlotPool::new(64 * 1024, shm).expect("failed to create shm pool");
        Panel { layer, pool, w, h, scale: 1, configured: false, output, out_name, hits: Vec::new(), pm: None }
    }

    pub fn is(&self, s: &WlSurface) -> bool {
        self.layer.wl_surface() == s
    }

    /// A cleared framebuffer at physical size (reused between frames).
    pub fn begin(&mut self) -> Option<Pixmap> {
        let s = self.scale.max(1) as u32;
        let (pw, ph) = (self.w * s, self.h * s);
        if pw == 0 || ph == 0 {
            return None;
        }
        let mut pm = match self.pm.take() {
            Some(m) if m.width() == pw && m.height() == ph => m,
            _ => Pixmap::new(pw, ph)?,
        };
        pm.fill(Color::TRANSPARENT);
        Some(pm)
    }

    pub fn finish(&mut self, pm: Pixmap) {
        self.pm = Some(pm);
        self.present();
    }

    fn present(&mut self) {
        let Some(pm) = &self.pm else { return };
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let Ok((buffer, canvas)) = self.pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888) else { return };
        // tiny-skia is premultiplied RGBA; wl_shm Argb8888 (little endian) is premultiplied BGRA.
        for (dst, src) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        let surface = self.layer.wl_surface();
        surface.set_buffer_scale(self.scale);
        surface.damage_buffer(0, 0, pw, ph);
        let _ = buffer.attach_to(surface);
        self.layer.commit();
    }
}

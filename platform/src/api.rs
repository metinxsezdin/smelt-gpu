//! `ApiPlatform` for `PvrPlatform`: what reims-vgpu's `GraphicsDevice::with_platform` needs on top
//! of core's `Platform`. Three required methods; every other one keeps reims-vgpu's default.

use crate::cmd::RecordingExecutor;
use crate::prelude::*;
use crate::PvrPlatform;
use reims_vgpu::ApiPlatform;
use std::sync::OnceLock;

impl ApiPlatform for PvrPlatform {
    /// The process's one platform. Its executor only records (an honest error per commit) until
    /// smelt-cmd's real executor lands; a test or gpu-host that wants another one makes its own
    /// `PvrPlatform::new(executor)` and passes it to `with_platform`.
    fn process() -> Arc<Self> {
        static ONE: OnceLock<Arc<PvrPlatform>> = OnceLock::new();
        ONE.get_or_init(|| Arc::new(PvrPlatform::new(Arc::new(RecordingExecutor::default())))).clone()
    }

    fn metal_device(&self, registry_id: Option<u64>) -> Option<PvrDevice> {
        self.open_device(registry_id.unwrap_or(0))
    }

    /// The texture's CPU copy, rows top down. Until a GPU executor writes the texture, that is
    /// what `replaceRegion` (or nothing: zeros) put there.
    fn read_pixels(&self, texture: &PvrTexture, dst: &mut [u8], bytes_per_row: usize) {
        let t = texture.0.d.lock();
        let bpp = crate::caps::bpp(t.desc.pixel_format).unwrap_or(4) as usize;
        let row = t.desc.width as usize * bpp;
        let n = row.min(bytes_per_row);
        if n == 0 {
            return;
        }
        for (y, src) in t.bytes.chunks(row).enumerate() {
            let at = y * bytes_per_row;
            if at + n > dst.len() {
                break;
            }
            dst[at..at + n].copy_from_slice(&src[..n]);
        }
    }
}

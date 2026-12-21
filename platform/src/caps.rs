//! What the device says about itself: only what is true today, conservatively.

use reims_vgpu_vulkan::core::platform::caps::{DeviceCaps, Flags, Limits};
use reims_vgpu_vulkan::core::platform::types::{MtlSize, SizeAndAlign};
use reims_vgpu_vulkan::core::platform::values::TextureDesc;
use reims_vgpu_vulkan::core::platform::types::PixelFormatInfo;
use crate::unsupported;

/// `MTLPixelFormatBGRA8Unorm`, `RGBA8Unorm`: the only formats M4 handles.
pub const BGRA8: u64 = 80;
pub const RGBA8: u64 = 70;

pub fn device_caps(registry_id: u64) -> DeviceCaps {
    let limits = Limits {
        // M4 binds buffers 0..1 per stage; claim a small table we will lay out in PDS.
        max_vertex_buffers: 8,
        max_fragment_buffers: 8,
        max_compute_buffers: 8,
        max_texture_width_2d: 4096,
        max_texture_height_2d: 4096,
        max_texture_layers: 1,
        max_viewport_count: 1,
        max_total_compute_threads_per_threadgroup: 64,
        linear_texture_alignment_bytes: 256,
        device_linear_texture_alignment_bytes: 256,
        ..Limits::default() // 0: textures, samplers, threadgroup memory, tiles: none yet
    };
    let no = || Ok(false);
    DeviceCaps {
        name: Some("Smelt PowerVR DXT (Pixel 10 Pro), M4".into()),
        registry_id,
        gpu_core_count: None, // not measured
        max_threads_per_threadgroup: MtlSize { width: 64, height: 1, depth: 1 },
        max_vertex_amplification_count: 1,
        limits,
        flags: Flags::default(), // every optional feature: false
        sample_counts: [Ok(true), no(), no(), no()],
        // index = MTLPrimitiveType: triangle (3) only.
        primitive_types: std::array::from_fn(|i| Ok(i == 3)),
        families: [no(), no(), no(), no(), no(), no(), no()], // no Apple family claimed
        write_rounding_modes: [no(), no()],
        heap_buffer_page_private: Err(unsupported("heapBufferSizeAndAlignWithLength:options:")),
        min_linear_alignment_bgra8: Ok(256),
    }
}

pub fn tex2d(pixel_format: u64, width: u64, height: u64) -> TextureDesc {
    TextureDesc {
        texture_type: 2, // MTLTextureType2D
        pixel_format,
        width,
        height,
        depth: 1,
        mipmap_level_count: 1,
        sample_count: 1,
        array_length: 1,
        usage: 1, // ShaderRead, Metal's default
        resource_options: None,
        swizzle: None,
        resource_index: None,
        protection_options: None,
        framebuffer_only: None,
        is_drawable: None,
        write_swizzle_enabled: None,
        allow_gpu_optimized_contents: None,
        rotation: None,
    }
}

/// Bytes per pixel of a format we handle, else `None`.
pub fn bpp(format: u64) -> Option<u64> {
    matches!(format, BGRA8 | RGBA8).then_some(4)
}

/// Formats kept as objects (textures, pipeline colours) beyond `bpp`'s: BGRA8Unorm_sRGB (81), the iOS 3-target companions
/// RGBA16Float (115) and R32Float (55), and A8Unorm (1) masks. Kept only, for the executor to plan or refuse;
/// `pixel_format_info` describes them too (core refuses a pipeline whose colour format it cannot describe).
pub fn kept_bpp(format: u64) -> Option<u64> {
    bpp(format).or(match format {
        81 => Some(4),
        115 => Some(8),
        55 => Some(4),
        1 => Some(1),
        _ => None,
    })
}

pub fn pixel_format_info(format: u64) -> PixelFormatInfo {
    match kept_bpp(format) {
        Some(b) => PixelFormatInfo {
            name: Some(match format {
                BGRA8 => "BGRA8Unorm",
                81 => "BGRA8Unorm_sRGB",
                115 => "RGBA16Float",
                55 => "R32Float",
                1 => "A8Unorm",
                _ => "RGBA8Unorm",
            }.into()),
            block_bytes: b,
            block_width: 1,
            block_height: 1,
            block_depth: 1,
            ..Default::default()
        },
        None => PixelFormatInfo::default(), // unknown: zero, as Metal for an invalid format
    }
}

#[allow(dead_code)]
pub const NO_HEAP: SizeAndAlign = SizeAndAlign { size: 0, align: 0 };

/// The identity answers: nothing claimed (every family / feature set "unknown"), no format table.
pub fn identity_caps() -> reims_vgpu_vulkan::core::platform::caps::IdentityCaps {
    reims_vgpu_vulkan::core::platform::caps::IdentityCaps {
        architecture_name: Some("PowerVR DXT (Smelt)".into()),
        ..Default::default()
    }
}

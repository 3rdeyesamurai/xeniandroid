#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use gpu_mem_pool::{bc3d_slice_stride_bytes, BlockCount, TexelCount};

// ---------------------------------------------------------------------------
// Xenos 32x32 Macro-Tiled / Intra-Tile Micro-Tiled Address Arithmetic
// ---------------------------------------------------------------------------

/// Computes the tiled byte/element offset inside an Xbox 360 Xenos 32x32-block macro-tiled
/// surface with intra-tile micro-tiling (`xenolith` bit-permutation arithmetic).
#[must_use]
pub const fn tiled_offset_2d(x: u32, y: u32, pitch: u32, log_bpp: u32) -> u32 {
    let aligned_pitch = (pitch + 31) & !31;
    let macro_offset = ((y >> 5) * (aligned_pitch >> 5) + (x >> 5)) << (log_bpp + 7);
    let micro_offset = ((x & 7) + ((y & 6) << 2)) << log_bpp;
    let offset = macro_offset + ((micro_offset & !15) << 1) + (micro_offset & 15) + ((y & 8) << (3 + log_bpp)) + ((y & 1) << 4);
    let final_offset = (((offset & !0x1FF) << 3) + ((offset & 0x1C0) << 2) + (offset & 0x3F))
        + ((y & 16) << 7)
        + (((((y & 8) >> 2) + (x >> 3)) & 3) << 6);
    final_offset >> 6
}

/// Computes the packed mip-tail offset for Xenos mip levels whose shorter edge is `<= 16` texels
/// (all packed into a single 4 KB tail tile).
#[must_use]
pub const fn packed_mip_tail_offset(width: u32, height: u32, mip: u32) -> (u32, u32) {
    let w_mip = if width >> mip > 0 { width >> mip } else { 1 };
    let h_mip = if height >> mip > 0 { height >> mip } else { 1 };
    let min_dim = if w_mip < h_mip { w_mip } else { h_mip };
    if min_dim > 16 {
        return (0, 0);
    }
    let shift = if mip < 4 { mip } else { 4 };
    let tile_offset = if w_mip <= 16 && h_mip <= 16 {
        16 >> shift
    } else {
        0
    };
    (tile_offset, min_dim)
}

/// In-place 16-bit big-endian to little-endian byte swap (`data.chunks_exact_mut(2)`),
/// which LLVM vectorizes cleanly onto ARM64 NEON `rev16` instructions.
pub fn swap_16bit_endian_in_place(data: &mut [u8]) {
    for pair in data.chunks_exact_mut(2) {
        pair.swap(0, 1);
    }
}

/// Computes the exact 3D BC3/S3TC volume slice stride using `BlockCount` newtypes,
/// preventing 4.0x depth-slice overshoot.
#[must_use]
pub const fn validated_3d_bc_slice_stride(row_pitch_bytes: u32, height: TexelCount) -> u64 {
    bc3d_slice_stride_bytes(row_pitch_bytes, height)
}

/// Computes `BlockCount` along one axis for 4x4 block-compressed textures.
#[must_use]
pub const fn texels_to_blocks(texels: TexelCount) -> BlockCount {
    texels.to_bc_blocks()
}

// ---------------------------------------------------------------------------
// Console-Only Texture Decoders: CTX1, DXT5A, DXT3A
// ---------------------------------------------------------------------------

/// Reconstructs the unit normal's Z channel in shader/fallback math: `sqrt(max(0, 1 - x^2 - y^2))`.
#[must_use]
pub fn reconstruct_normal_z(x: f32, y: f32) -> f32 {
    let len_sq = x * x + y * y;
    (1.0_f32 - len_sq).max(0.0_f32).sqrt()
}

/// Decodes one 8-byte Xbox 360 `CTX1` (4 bpp two-channel normal-map) block into a 4x4 `R8G8_UNORM`
/// texel block (`[u8; 32]`, 2 bytes per texel).
#[must_use]
pub fn decode_ctx1_block_to_rg8(block: &[u8; 8]) -> [u8; 32] {
    let c0 = [block[0], block[1]];
    let c1 = [block[2], block[3]];
    let mut palette = [[0u8; 2]; 4];
    palette[0] = c0;
    palette[1] = c1;
    for ch in 0..2 {
        let v0 = u16::from(c0[ch]);
        let v1 = u16::from(c1[ch]);
        #[allow(clippy::cast_possible_truncation)]
        {
            palette[2][ch] = ((2 * v0 + v1 + 1) / 3) as u8;
            palette[3][ch] = ((v0 + 2 * v1 + 1) / 3) as u8;
        }
    }
    let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let mut out = [0u8; 32];
    for i in 0..16 {
        let idx = ((indices >> (i * 2)) & 0x3) as usize;
        out[i * 2] = palette[idx][0];
        out[i * 2 + 1] = palette[idx][1];
    }
    out
}

/// Decodes one 8-byte `DXT5A` (single-channel 3-bit alpha) block into 16 8-bit alpha values.
#[must_use]
pub fn decode_dxt5a_block(block: &[u8; 8]) -> [u8; 16] {
    let a0 = block[0];
    let a1 = block[1];
    let mut lut = [0u8; 8];
    lut[0] = a0;
    lut[1] = a1;
    if a0 > a1 {
        for i in 1..=6 {
            let num = (7 - i) * u16::from(a0) + i * u16::from(a1);
            #[allow(clippy::cast_possible_truncation)]
            {
                lut[1 + i as usize] = ((num + 3) / 7) as u8;
            }
        }
    } else {
        for i in 1..=4 {
            let num = (5 - i) * u16::from(a0) + i * u16::from(a1);
            #[allow(clippy::cast_possible_truncation)]
            {
                lut[1 + i as usize] = ((num + 2) / 5) as u8;
            }
        }
        lut[6] = 0;
        lut[7] = 255;
    }
    let mut bits: u64 = 0;
    for (i, &b) in block[2..8].iter().enumerate() {
        bits |= u64::from(b) << (i * 8);
    }
    let mut out = [0u8; 16];
    for (i, dst) in out.iter_mut().enumerate() {
        let idx = ((bits >> (i * 3)) & 0x7) as usize;
        *dst = lut[idx];
    }
    out
}

/// Decodes one 8-byte `DXT3A` (16 explicit 4-bit alpha values) block into 16 8-bit alpha values.
#[must_use]
pub fn decode_dxt3a_block(block: &[u8; 8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, &b) in block.iter().enumerate() {
        let lo = b & 0x0F;
        let hi = b >> 4;
        out[i * 2] = (lo << 4) | lo;
        out[i * 2 + 1] = (hi << 4) | hi;
    }
    out
}

// ---------------------------------------------------------------------------
// Tier 2: UBWC (Adreno) & AFBC (Mali) Vulkan Image Flag Guards
// ---------------------------------------------------------------------------

pub const VK_IMAGE_TILING_OPTIMAL: u32 = 0;
pub const VK_IMAGE_TILING_LINEAR: u32 = 1;
pub const VK_IMAGE_USAGE_STORAGE_BIT: u32 = 0x0000_0008;
pub const VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT: u32 = 0x0000_0008;

/// Returns `true` if Vulkan image flags preserve Qualcomm Adreno UBWC v5.0/v6.0 compression
/// (requires `VK_IMAGE_TILING_OPTIMAL` and no `VK_IMAGE_USAGE_STORAGE_BIT`).
#[must_use]
pub const fn is_ubwc_safe_image_flags(tiling: u32, usage: u32, create_flags: u32, pre_adreno_750: bool) -> bool {
    if tiling != VK_IMAGE_TILING_OPTIMAL {
        return false;
    }
    if (usage & VK_IMAGE_USAGE_STORAGE_BIT) != 0 {
        return false;
    }
    if pre_adreno_750 && (create_flags & VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT) != 0 {
        return false;
    }
    true
}

/// Returns `true` if Vulkan image flags preserve Arm Mali/Immortalis AFBC compression.
#[must_use]
pub const fn is_afbc_safe_image_flags(tiling: u32, usage: u32, sample_count: u32) -> bool {
    tiling == VK_IMAGE_TILING_OPTIMAL && sample_count == 1 && (usage & VK_IMAGE_USAGE_STORAGE_BIT) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endian_swap_reverses_16bit_pairs() {
        let mut bytes = [0x12, 0x34, 0xAB, 0xCD];
        swap_16bit_endian_in_place(&mut bytes);
        assert_eq!(bytes, [0x34, 0x12, 0xCD, 0xAB]);
    }

    #[test]
    fn ctx1_and_normal_z_decode() {
        let block = [0x00, 0x80, 0xFF, 0x80, 0x00, 0x00, 0x00, 0x00];
        let rg = decode_ctx1_block_to_rg8(&block);
        assert_eq!((rg[0], rg[1]), (0x00, 0x80));
        assert!((reconstruct_normal_z(0.0, 0.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn dxt3a_and_dxt5a_decode() {
        let dxt3 = [0xF0; 8];
        let out3 = decode_dxt3a_block(&dxt3);
        assert_eq!(out3[0], 0x00);
        assert_eq!(out3[1], 0xFF);

        let dxt5 = [200, 60, 0, 0, 0, 0, 0, 0];
        let out5 = decode_dxt5a_block(&dxt5);
        assert_eq!(out5[0], 200);
    }

    #[test]
    fn ubwc_and_afbc_flag_guards() {
        assert!(is_ubwc_safe_image_flags(VK_IMAGE_TILING_OPTIMAL, 0x01, 0, false));
        assert!(!is_ubwc_safe_image_flags(VK_IMAGE_TILING_LINEAR, 0x01, 0, false));
        assert!(!is_ubwc_safe_image_flags(
            VK_IMAGE_TILING_OPTIMAL,
            VK_IMAGE_USAGE_STORAGE_BIT,
            0,
            false
        ));
        assert!(is_afbc_safe_image_flags(VK_IMAGE_TILING_OPTIMAL, 0x01, 1));
        assert!(!is_afbc_safe_image_flags(VK_IMAGE_TILING_OPTIMAL, 0x01, 4));
    }

    #[test]
    fn validated_3d_stride_uses_block_count() {
        assert_eq!(validated_3d_bc_slice_stride(256, TexelCount(64)), 4096);
        assert_eq!(texels_to_blocks(TexelCount(64)), BlockCount(16));
    }
}

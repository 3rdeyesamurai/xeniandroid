//! Reference ports of upstream Xenia's Xenos texture addressing (`has207/xenia-edge` @ `8f8d7a3c`).
//!
//! Library-only (ADR-0005 amendment 1): no production caller, no FFI export. Production untiling and
//! decoding run in upstream C++ and compute shaders; these functions exist to test against them.
#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

/// `XE_STATUS_INVALID_ARG` from `emulator-core/src/main/cpp/include/xenia_android_ffi.h`.
pub const XE_STATUS_INVALID_ARG: i32 = -1;

// ---------------------------------------------------------------------------
// X-1: tiled addressing (`src/xenia/gpu/texture_address.h`)
// ---------------------------------------------------------------------------

/// `kStoragePitchHeightAlignmentBlocks` (`texture_address.h:66`).
pub const STORAGE_PITCH_HEIGHT_ALIGNMENT_BLOCKS: u32 = 32;

#[allow(clippy::cast_possible_wrap)] // `pitch >> 5` and `height >> 4` are below 2^28.
const fn to_i32(v: u32) -> i32 {
    v as i32
}

/// Port of `TiledCombine` (`texture_address.h:174`), evaluated in 64 bits; the 2D caller truncates.
const fn tiled_combine(outer_inner_bytes: i64, bank: i64, pipe: i64, y_lsb: i64) -> i64 {
    ((y_lsb << 4) | (pipe << 6) | (bank << 11))
        | (outer_inner_bytes & 0b1111)
        | (((outer_inner_bytes >> 4) & 0b1) << 5)
        | (((outer_inner_bytes >> 5) & 0b111) << 8)
        | ((outer_inner_bytes >> 8) << 12)
}

/// Byte offset of block `(x, y)` in a 2D tiled surface. Port of upstream `Tiled2D`
/// (`texture_address.h:190`); agrees with `GetTiledOffset2D` (`texture_util.cc:474`).
///
/// `pitch_aligned` is in blocks and must be a multiple of 32. Coordinates may be negative, as
/// upstream allows. 32-bit overflow wraps (upstream's range note keeps real surfaces below 2^31).
#[must_use]
pub fn tiled_2d(x: i32, y: i32, pitch_aligned: u32, bytes_per_block_log2: u32) -> i32 {
    debug_assert!(pitch_aligned.is_multiple_of(STORAGE_PITCH_HEIGHT_ALIGNMENT_BLOCKS));
    let outer_blocks = (y >> 5)
        .wrapping_mul(to_i32(pitch_aligned >> 5))
        .wrapping_add(x >> 5)
        .wrapping_shl(6);
    let inner_blocks = (((y >> 1) & 0b111) << 3) | (x & 0b111);
    let outer_inner_bytes = (outer_blocks | inner_blocks).wrapping_shl(bytes_per_block_log2);
    let bank = (y >> 4) & 0b1;
    let pipe = ((x >> 3) & 0b11) ^ (((y >> 3) & 0b1) << 1);
    #[allow(clippy::cast_possible_truncation)] // Upstream's `Address` is `int32_t` here.
    let offset = tiled_combine(
        i64::from(outer_inner_bytes),
        i64::from(bank),
        i64::from(pipe),
        i64::from(y & 1),
    ) as i32;
    offset
}

/// Byte offset of block `(x, y, z)` in a 3D tiled surface. Port of upstream `Tiled3D`
/// (`texture_address.h:213`); agrees with `GetTiledOffset3D` (`texture_util.cc:492`).
///
/// `pitch_aligned` and `height_aligned` are in blocks and must be multiples of 32.
#[must_use]
pub fn tiled_3d(
    x: i32,
    y: i32,
    z: i32,
    pitch_aligned: u32,
    height_aligned: u32,
    bytes_per_block_log2: u32,
) -> i64 {
    debug_assert!(pitch_aligned.is_multiple_of(STORAGE_PITCH_HEIGHT_ALIGNMENT_BLOCKS));
    debug_assert!(height_aligned.is_multiple_of(STORAGE_PITCH_HEIGHT_ALIGNMENT_BLOCKS));
    let outer_blocks = (z >> 2)
        .wrapping_mul(to_i32(height_aligned >> 4))
        .wrapping_add(y >> 4)
        .wrapping_mul(to_i32(pitch_aligned >> 5))
        .wrapping_add(x >> 5)
        .wrapping_shl(7);
    let inner_blocks = ((z & 0b11) << 5) | (((y >> 1) & 0b11) << 3) | (x & 0b111);
    let outer_inner_bytes =
        i64::from(outer_blocks | inner_blocks).wrapping_shl(bytes_per_block_log2);
    let bank = ((y >> 3) ^ (z >> 2)) & 0b1;
    let pipe = ((x >> 3) & 0b11) ^ (bank << 1);
    tiled_combine(
        outer_inner_bytes,
        i64::from(bank),
        i64::from(pipe),
        i64::from(y & 1),
    )
}

// ---------------------------------------------------------------------------
// X-2: packed mip tail (`src/xenia/gpu/texture_util.h` / `texture_util.cc`)
// ---------------------------------------------------------------------------

/// `xe::log2_ceil` for `u32` (`src/xenia/base/math.h:325`): `32 - lzcnt(v - 1)`, so `0 -> 32`.
const fn log2_ceil(v: u32) -> u32 {
    32 - v.wrapping_sub(1).leading_zeros()
}

/// Mip level where the packed tail starts. Port of `GetPackedMipLevel` (`texture_util.h:41`).
#[must_use]
pub const fn packed_mip_level(width: u32, height: u32) -> u32 {
    let log2_size = log2_ceil(if width < height { width } else { height });
    log2_size.saturating_sub(4)
}

/// Offset of `mip` inside the packed tail, in blocks, as `(x, y, z)`; `None` when `mip` is not
/// packed. Port of `GetPackedMipOffset` (`texture_util.cc:123`).
///
/// Sizes are in texels (`depth = 1` for non-3D). Upstream reads the block shifts from
/// `FormatInfo` for the format; here the caller passes them. Inputs for which upstream would
/// shift a 32-bit value by 32 or more (undefined in C++) yield 0 for that component.
#[must_use]
pub const fn packed_mip_offset(
    width: u32,
    height: u32,
    depth: u32,
    mip: u32,
    block_width_log2: u32,
    block_height_log2: u32,
) -> Option<(u32, u32, u32)> {
    const fn shl(v: u32, s: u32) -> u32 {
        match v.checked_shl(s) {
            Some(r) => r,
            None => 0,
        }
    }
    const fn shr(v: u32, s: u32) -> u32 {
        match v.checked_shr(s) {
            Some(r) => r,
            None => 0,
        }
    }

    let log2_width = log2_ceil(width);
    let log2_height = log2_ceil(height);
    let log2_size = if log2_width < log2_height {
        log2_width
    } else {
        log2_height
    };
    if log2_size > 4u32.saturating_add(mip) {
        return None;
    }
    let packed_mip_base = log2_size.saturating_sub(4);
    let packed_mip = mip - packed_mip_base;

    // A 2x1 texture is packed along X, like a square texture.
    let is_wide = log2_width > if log2_height > 1 { log2_height } else { 1 };
    let (x_blocks, y_blocks, z_blocks);
    if packed_mip < 3 {
        if is_wide {
            x_blocks = 0;
            y_blocks = 16 >> packed_mip;
        } else {
            x_blocks = 16 >> packed_mip;
            y_blocks = 0;
        }
        z_blocks = 0;
    } else {
        let offset;
        if is_wide {
            offset = shr(shl(1, log2_width - packed_mip_base), packed_mip - 2);
            x_blocks = offset;
            y_blocks = 0;
        } else {
            x_blocks = 0;
            offset = shr(shl(1, log2_height - packed_mip_base), packed_mip - 2);
            y_blocks = offset;
        }
        z_blocks = if offset < 4 {
            // Pack 1x1 Z mipmaps along Z - not reached for 2D.
            let log2_depth = log2_ceil(depth);
            if log2_depth > mip.saturating_add(1) {
                (log2_depth - mip).wrapping_mul(4)
            } else {
                4
            }
        } else {
            0
        };
    }
    Some((
        shr(x_blocks, block_width_log2),
        shr(y_blocks, block_height_log2),
        z_blocks,
    ))
}

// ---------------------------------------------------------------------------
// X-3: endian swap modes (`src/xenia/gpu/xenos.h`)
// ---------------------------------------------------------------------------

/// `xenos::Endian` (`xenos.h:191-202`).
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    None = 0,
    K8in16 = 1,
    K8in32 = 2,
    K16in32 = 3,
}

impl TryFrom<u32> for Endian {
    type Error = u32;

    /// Rejects values above 3 (the field is 2 bits wide in the fetch constant).
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::K8in16),
            2 => Ok(Self::K8in32),
            3 => Ok(Self::K16in32),
            other => Err(other),
        }
    }
}

/// Applies `GpuSwap` (`xenos.h:1119-1158`) to every unit of `data` in place: `K8in16` swaps the
/// bytes of each 16-bit unit; `K8in32` reverses each 32-bit unit; `K16in32` swaps the 16-bit
/// halves of each 32-bit unit; `None` leaves the data unchanged.
///
/// # Errors
/// [`XE_STATUS_INVALID_ARG`] when `data.len()` is not a multiple of the unit size (2 bytes for
/// `K8in16`, 4 bytes otherwise). `data` is left unchanged.
pub fn gpu_swap_in_place(data: &mut [u8], endian: Endian) -> Result<(), i32> {
    let unit = if endian == Endian::K8in16 { 2 } else { 4 };
    if !data.len().is_multiple_of(unit) {
        return Err(XE_STATUS_INVALID_ARG);
    }
    match endian {
        Endian::None => {}
        Endian::K8in16 => data.chunks_exact_mut(2).for_each(|u| u.swap(0, 1)),
        Endian::K8in32 => data.chunks_exact_mut(4).for_each(<[u8]>::reverse),
        Endian::K16in32 => data.chunks_exact_mut(4).for_each(|u| u.rotate_left(2)),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// X-4: block vs texel units
// ---------------------------------------------------------------------------

/// A count of 4x4 compression blocks along one axis.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockCount(pub u32);

/// A count of texels along one axis.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TexelCount(pub u32);

impl TexelCount {
    /// Blocks covering this many texels along a 4-texel block axis: `ceil(texels / 4)`.
    #[must_use]
    pub const fn to_bc_blocks(self) -> BlockCount {
        BlockCount(self.0.div_ceil(4))
    }
}

/// Byte distance between depth slices of a 4x4 block-compressed volume:
/// `row_pitch_bytes * ceil(height / 4)`. Using the texel height instead of the block height
/// overstates the stride by 4x.
#[must_use]
pub const fn bc_slice_stride_bytes(row_pitch_bytes: u32, height: TexelCount) -> u64 {
    (row_pitch_bytes as u64) * (height.to_bc_blocks().0 as u64)
}

// ---------------------------------------------------------------------------
// X-5: decoder test oracles
// ---------------------------------------------------------------------------
//
// Input blocks are the 8 bytes after the fetch constant's endian swap, read as two little-endian
// 32-bit words, which is how the upstream load shaders consume them after `XeEndianSwap32`.

/// Decodes one CTX1 block to 4x4 `R8G8` texels (row-major, `[r, g]` per texel).
///
/// Test oracle; production decoding is upstream's `texture_load_ctx1.cs.slang`
/// (`XeCTX1TwoBlocksRowToR8G8`, `XeDXTHighColorWeights` in `pixel_formats.xesli`). Endpoint 0 is
/// `(r, g) = (byte 1, byte 0)` and endpoint 1 is `(byte 3, byte 2)`; texel `i` uses bits
/// `2i..2i+2` of the second word: `0` = endpoint 0, `1` = endpoint 1, `2` = `(2e0 + e1) / 3`,
/// `3` = `(e0 + 2e1) / 3`, with truncating division.
#[must_use]
pub fn decode_ctx1_block_to_rg8(block: &[u8; 8]) -> [u8; 32] {
    let e0 = [u32::from(block[1]), u32::from(block[0])];
    let e1 = [u32::from(block[3]), u32::from(block[2])];
    let codes = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let mut out = [0u8; 32];
    for (i, texel) in out.chunks_exact_mut(2).enumerate() {
        let (w0, w1) = match (codes >> (2 * i)) & 0b11 {
            0 => (3, 0),
            1 => (0, 3),
            2 => (2, 1),
            _ => (1, 2),
        };
        for ch in 0..2 {
            #[allow(clippy::cast_possible_truncation)] // At most (3 * 255) / 3.
            {
                texel[ch] = ((w0 * e0[ch] + w1 * e1[ch]) / 3) as u8;
            }
        }
    }
    out
}

/// Decodes one DXT5A (BC4-style) block to 16 row-major 8-bit values.
///
/// Test oracle; production decoding is upstream's `texture_load_dxt5a_r8.cs.slang`
/// (`XeDXT5HighAlphaWeights`, `XeDXT5RowToA8` in `pixel_formats.xesli`). Endpoints are bytes 0
/// and 1; texel `i` uses bits `3i..3i+3` of bytes 2..8. When `a0 > a1`, code `c >= 2` is
/// `((8 - c) a0 + (c - 1) a1) / 7`; otherwise codes 2..=5 are `((6 - c) a0 + (c - 1) a1) / 5`,
/// code 6 is 0 and code 7 is 255. Division truncates.
#[must_use]
pub fn decode_dxt5a_block(block: &[u8; 8]) -> [u8; 16] {
    let a0 = u32::from(block[0]);
    let a1 = u32::from(block[1]);
    let mut lut = [0u32; 8];
    lut[0] = a0;
    lut[1] = a1;
    if a0 > a1 {
        for c in 2..8 {
            lut[c as usize] = ((8 - c) * a0 + (c - 1) * a1) / 7;
        }
    } else {
        for c in 2..6 {
            lut[c as usize] = ((6 - c) * a0 + (c - 1) * a1) / 5;
        }
        lut[6] = 0;
        lut[7] = 255;
    }
    let mut bits = [0u8; 8];
    bits[..6].copy_from_slice(&block[2..8]);
    let bits = u64::from_le_bytes(bits);
    let mut out = [0u8; 16];
    for (i, dst) in out.iter_mut().enumerate() {
        #[allow(clippy::cast_possible_truncation)] // Every table entry is at most 255.
        {
            *dst = lut[((bits >> (3 * i)) & 0b111) as usize] as u8;
        }
    }
    out
}

/// Decodes one DXT3A block (16 explicit 4-bit values) to 16 row-major 8-bit values.
///
/// Test oracle; production decoding is upstream's `texture_load_dxt3a.cs.slang`
/// (`XeDXT3FourBlocksRowToA8` in `pixel_formats.xesli`). Texel `i` is nibble `i` of the block,
/// low nibble first, expanded as `n * 17`.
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

#[cfg(all(test, feature = "alloc_guard"))]
#[global_allocator]
static ALLOC_GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[cfg(test)]
mod tests;

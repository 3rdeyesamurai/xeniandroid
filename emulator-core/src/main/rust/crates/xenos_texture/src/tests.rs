use super::*;

// Expected values below come from upstream's own source lines (`texture_address.h:164-238`,
// `texture_util.h:41-44`, `texture_util.cc:123-215` and `:472-518` @ `8f8d7a3c`), compiled
// verbatim with g++ 13.3 `-std=c++20 -fsanitize=undefined` in a throwaway harness (`FormatInfo`
// shifts passed as parameters). The harness reported zero `Tiled2D`/`GetTiledOffset2D` and zero
// `Tiled3D`/`GetTiledOffset3D` mismatches over the grids hashed here.
const UPSTREAM_TILED2D_HASH: u64 = 0xb49f_0584_5d87_9025;
const UPSTREAM_TILED2D_COUNT: u64 = 901_120;
const UPSTREAM_TILED3D_HASH: u64 = 0xf63c_cd1b_5db6_ae25;
const UPSTREAM_TILED3D_COUNT: u64 = 8_847_360;
const UPSTREAM_PACKED_MIP_HASH: u64 = 0x7ef1_8d1e_f568_94dd;
const UPSTREAM_PACKED_MIP_COUNT: u64 = 725_760;

struct Fnv(u64);

impl Fnv {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn mix(&mut self, v: i64) {
        for b in v.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Transcription of upstream `GetTiledOffset2D` (`texture_util.cc:474`), a formula independent of
/// `Tiled2D` (`UModel`'s `UnTexture.cpp`).
fn upstream_get_tiled_offset_2d(x: i32, y: i32, pitch: u32, log2: u32) -> i32 {
    let pitch = (pitch + 31) & !31;
    let macro_ = ((x >> 5) + (y >> 5) * to_i32(pitch >> 5)) << (log2 + 7);
    let micro = ((x & 7) + ((y & 0xE) << 2)) << log2;
    let offset = macro_ + ((micro & !0xF) << 1) + (micro & 0xF) + ((y & 1) << 4);
    ((offset & !0x1FF) << 3)
        + ((y & 16) << 7)
        + ((offset & 0x1C0) << 2)
        + (((((y & 8) >> 2) + (x >> 3)) & 3) << 6)
        + (offset & 0x3F)
}

/// Transcription of upstream `GetTiledOffset3D` (`texture_util.cc:492`, from `XGRAPHICS::TileVolume`).
fn upstream_get_tiled_offset_3d(x: i32, y: i32, z: i32, pitch: u32, height: u32, log2: u32) -> i32 {
    let pitch = (pitch + 31) & !31;
    let height = (height + 31) & !31;
    let macro_outer = ((y >> 4) + (z >> 2) * to_i32(height >> 4)) * to_i32(pitch >> 5);
    let macro_ = ((((x >> 5) + macro_outer) << (log2 + 6)) & 0xFFF_FFFF) << 1;
    let micro = (((x & 7) + ((y & 6) << 2)) << (log2 + 6)) >> 6;
    let offset_outer = ((y >> 3) + (z >> 2)) & 1;
    let offset1 = offset_outer + ((((x >> 3) + (offset_outer << 1)) & 3) << 1);
    let offset2 =
        ((macro_ + (micro & !15)) << 1) + (micro & 15) + ((z & 3) << (log2 + 6)) + ((y & 1) << 4);
    let mut address = (offset1 & 1) << 3;
    address += (offset2 >> 6) & 7;
    address <<= 3;
    address += offset1 & !1;
    address <<= 2;
    address += offset2 & !511;
    address <<= 3;
    address += offset2 & 63;
    address
}

#[test]
fn tiled_2d_matches_upstream_over_grid() {
    let mut h = Fnv::new();
    let mut n = 0u64;
    for log2 in 0..=4 {
        for pitch in (32..=256).step_by(32) {
            for y in -32..96 {
                for x in -32..to_i32(pitch) {
                    let got = tiled_2d(x, y, pitch, log2);
                    assert_eq!(
                        got,
                        upstream_get_tiled_offset_2d(x, y, pitch, log2),
                        "x={x} y={y} pitch={pitch} log2={log2}"
                    );
                    h.mix(i64::from(got));
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, UPSTREAM_TILED2D_COUNT);
    assert_eq!(h.0, UPSTREAM_TILED2D_HASH);
}

#[test]
fn tiled_3d_matches_upstream_over_grid() {
    let mut h = Fnv::new();
    let mut n = 0u64;
    for log2 in 0..=4 {
        for pitch in (32..=256).step_by(32) {
            for height in [32, 64] {
                for z in 0..8 {
                    for y in 0..96 {
                        for x in 0..to_i32(pitch) {
                            let got = tiled_3d(x, y, z, pitch, height, log2);
                            assert_eq!(
                                got,
                                i64::from(upstream_get_tiled_offset_3d(
                                    x, y, z, pitch, height, log2
                                )),
                                "x={x} y={y} z={z} pitch={pitch} height={height} log2={log2}"
                            );
                            h.mix(got);
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(n, UPSTREAM_TILED3D_COUNT);
    assert_eq!(h.0, UPSTREAM_TILED3D_HASH);
}

#[test]
fn tiled_fixed_vectors_from_upstream() {
    assert_eq!(tiled_2d(5, 9, 64, 2), 1204);
    let cases_2d: [(i32, i32, u32, u32, i32); 8] = [
        (0, 0, 32, 0, 0),
        (31, 31, 32, 0, 2431),
        (32, 0, 64, 2, 16 * 256),
        (7, 33, 96, 4, 49_968),
        (100, 50, 128, 3, 60_160),
        (-1, 0, 64, 2, -3860),
        (0, -1, 64, 2, -4208),
        (-33, -17, 256, 1, -19_586),
    ];
    for (x, y, p, l, want) in cases_2d {
        assert_eq!(tiled_2d(x, y, p, l), want, "({x},{y},{p},{l})");
    }
    let cases_3d: [(i32, i32, i32, u32, u32, u32, i64); 5] = [
        (0, 0, 0, 32, 32, 0, 0),
        (5, 9, 3, 64, 32, 2, 7348),
        (31, 63, 7, 32, 64, 4, 260_080),
        (200, 17, 5, 256, 64, 3, 760_016),
        (33, 40, 4, 96, 32, 1, 53_250),
    ];
    for (x, y, z, p, ht, l, want) in cases_3d {
        assert_eq!(
            tiled_3d(x, y, z, p, ht, l),
            want,
            "({x},{y},{z},{p},{ht},{l})"
        );
    }
}

#[test]
fn packed_mip_matches_upstream_over_sweep() {
    let mut sizes: Vec<u32> = (1..=40).collect();
    sizes.extend((6..=13).map(|s| 1u32 << s));
    let depths = [1u32, 2, 3, 4, 8, 16, 32];
    let shifts = [(0u32, 0u32), (2, 2), (2, 0)];
    let mut h = Fnv::new();
    let mut n = 0u64;
    for &w in &sizes {
        for &ht in &sizes {
            h.mix(i64::from(packed_mip_level(w, ht)));
            for &d in &depths {
                for mip in 0..=14 {
                    for &(ws, hs) in &shifts {
                        let packed = packed_mip_offset(w, ht, d, mip, ws, hs);
                        let (xb, yb, zb) = packed.unwrap_or((0, 0, 0));
                        h.mix(i64::from(packed.is_some()));
                        h.mix(i64::from(xb));
                        h.mix(i64::from(yb));
                        h.mix(i64::from(zb));
                        n += 1;
                    }
                }
            }
        }
    }
    assert_eq!(n, UPSTREAM_PACKED_MIP_COUNT);
    assert_eq!(h.0, UPSTREAM_PACKED_MIP_HASH);
}

#[test]
fn packed_mip_fixed_vectors() {
    // (width, height, depth, mip, wshift, hshift) -> upstream result.
    type Case = ((u32, u32, u32, u32, u32, u32), Option<(u32, u32, u32)>);
    let cases: [Case; 19] = [
        // 1D-like 256x1: packed from mip 0, wide.
        ((256, 1, 1, 0, 0, 0), Some((0, 16, 0))),
        ((256, 1, 1, 1, 0, 0), Some((0, 8, 0))),
        ((256, 1, 1, 4, 0, 0), Some((64, 0, 0))),
        ((256, 1, 1, 8, 0, 0), Some((4, 0, 0))),
        // Square 64x64: packed from mip 2; `packed_mip < 3` lays out along X.
        ((64, 64, 1, 1, 0, 0), None),
        ((64, 64, 1, 2, 0, 0), Some((16, 0, 0))),
        ((64, 64, 1, 3, 0, 0), Some((8, 0, 0))),
        ((64, 64, 1, 4, 0, 0), Some((4, 0, 0))),
        ((64, 64, 1, 5, 0, 0), Some((0, 8, 0))),
        ((64, 64, 1, 6, 0, 0), Some((0, 4, 0))),
        ((64, 64, 1, 2, 2, 2), Some((4, 0, 0))),
        // Wide 256x64: packed from mip 2; `packed_mip < 3` lays out along Y.
        ((256, 64, 1, 2, 0, 0), Some((0, 16, 0))),
        ((256, 64, 1, 3, 0, 0), Some((0, 8, 0))),
        ((256, 64, 1, 5, 0, 0), Some((32, 0, 0))),
        ((256, 64, 1, 6, 0, 0), Some((16, 0, 0))),
        ((256, 64, 1, 7, 2, 2), Some((2, 0, 0))),
        // Volumes.
        ((16, 16, 16, 0, 0, 0), Some((16, 0, 0))),
        ((16, 16, 16, 4, 0, 0), Some((0, 4, 0))),
        ((32, 32, 32, 5, 0, 0), Some((0, 4, 0))),
    ];
    for ((w, ht, d, mip, ws, hs), want) in cases {
        assert_eq!(
            packed_mip_offset(w, ht, d, mip, ws, hs),
            want,
            "{w}x{ht}x{d} mip {mip}"
        );
    }
    assert_eq!(packed_mip_level(256, 1), 0);
    assert_eq!(packed_mip_level(64, 64), 2);
    assert_eq!(packed_mip_level(256, 64), 2);
    assert_eq!(packed_mip_level(32, 32), 1);
    assert_eq!(packed_mip_level(33, 1000), 2);
}

#[test]
fn packed_mip_never_panics_on_extreme_inputs() {
    for &w in &[0u32, 1, u32::MAX] {
        for &ht in &[0u32, 1, u32::MAX] {
            for &mip in &[0u32, 31, 32, u32::MAX] {
                let _ = packed_mip_offset(w, ht, u32::MAX, mip, 31, 32);
                let _ = packed_mip_level(w, ht);
            }
        }
    }
}

#[test]
fn endian_enum_matches_xenos_h() {
    assert_eq!(Endian::try_from(0), Ok(Endian::None));
    assert_eq!(Endian::try_from(1), Ok(Endian::K8in16));
    assert_eq!(Endian::try_from(2), Ok(Endian::K8in32));
    assert_eq!(Endian::try_from(3), Ok(Endian::K16in32));
    assert_eq!(Endian::try_from(4), Err(4));
    assert_eq!(Endian::K16in32 as u32, 3);
}

/// `GpuSwapInline` (`xenos.h:1128-1150`) on a 32-bit value.
fn upstream_gpu_swap_u32(v: u32, e: Endian) -> u32 {
    match e {
        Endian::None => v,
        Endian::K8in16 => ((v << 8) & 0xFF00_FF00) | ((v >> 8) & 0x00FF_00FF),
        Endian::K8in32 => v.swap_bytes(),
        Endian::K16in32 => ((v >> 16) & 0xFFFF) | (v << 16),
    }
}

#[test]
fn gpu_swap_matches_upstream_gpu_swap() {
    let src: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0xA5, 0xB6, 0xC7, 0xD8];
    for e in [
        Endian::None,
        Endian::K8in16,
        Endian::K8in32,
        Endian::K16in32,
    ] {
        let mut buf = src;
        gpu_swap_in_place(&mut buf, e).expect("multiple of 4");
        for (got, orig) in buf.chunks_exact(4).zip(src.chunks_exact(4)) {
            let v = u32::from_le_bytes(orig.try_into().expect("4 bytes"));
            assert_eq!(
                u32::from_le_bytes(got.try_into().expect("4 bytes")),
                upstream_gpu_swap_u32(v, e),
                "{e:?}"
            );
        }
    }
    let mut b = [0x12, 0x34, 0xAB, 0xCD];
    gpu_swap_in_place(&mut b, Endian::K16in32).expect("ok");
    assert_eq!(b, [0xAB, 0xCD, 0x12, 0x34]);
}

#[test]
fn gpu_swap_rejects_partial_units_without_touching_data() {
    let mut odd = [1u8, 2, 3];
    assert_eq!(
        gpu_swap_in_place(&mut odd, Endian::K8in16),
        Err(XE_STATUS_INVALID_ARG)
    );
    assert_eq!(odd, [1, 2, 3]);
    let mut six = [1u8, 2, 3, 4, 5, 6];
    assert_eq!(
        gpu_swap_in_place(&mut six, Endian::K8in32),
        Err(XE_STATUS_INVALID_ARG)
    );
    assert_eq!(
        gpu_swap_in_place(&mut six, Endian::None),
        Err(XE_STATUS_INVALID_ARG)
    );
    assert_eq!(six, [1, 2, 3, 4, 5, 6]);
    gpu_swap_in_place(&mut six, Endian::K8in16).expect("2-byte units");
    assert_eq!(six, [2, 1, 4, 3, 6, 5]);
    gpu_swap_in_place(&mut [], Endian::K8in32).expect("empty is a whole number of units");
}

#[test]
fn bc3_volume_slice_stride_uses_blocks_not_texels() {
    // 64x64x32 BC3: 16 blocks per row * 16 bytes per block = 256-byte row pitch.
    let row_pitch = TexelCount(64).to_bc_blocks().0 * 16;
    assert_eq!(row_pitch, 256);
    let slice = bc_slice_stride_bytes(row_pitch, TexelCount(64));
    assert_eq!(slice, 16 * 256);
    assert_eq!(slice * 32, 128 * 1024);
    // The texel-height mistake would be 4x larger.
    assert_eq!(u64::from(row_pitch) * 64, slice * 4);
    assert_eq!(TexelCount(64).to_bc_blocks(), BlockCount(16));
    assert_eq!(TexelCount(1).to_bc_blocks(), BlockCount(1));
    assert_eq!(TexelCount(5).to_bc_blocks(), BlockCount(2));
    assert_eq!(TexelCount(0).to_bc_blocks(), BlockCount(0));
    assert_eq!(
        bc_slice_stride_bytes(u32::MAX, TexelCount(u32::MAX)),
        u64::from(u32::MAX) * (1 << 30)
    );
}

// --- Decoder oracles ---------------------------------------------------------------------------

#[test]
fn ctx1_known_answer() {
    // e0 = (r 0x90, g 0x30), e1 = (r 0x62, g 0x01); every row uses codes 0, 1, 2, 3.
    // code 2: r = (2*144 + 98) / 3 = 128, g = (2*48 + 1) / 3 = 32
    // code 3: r = (144 + 2*98) / 3 = 113, g = (48 + 2*1) / 3 = 16 (rounding would give 17)
    let block = [0x30, 0x90, 0x01, 0x62, 0xE4, 0xE4, 0xE4, 0xE4];
    let row = [144, 48, 98, 1, 128, 32, 113, 16];
    let out = decode_ctx1_block_to_rg8(&block);
    for r in 0..4 {
        assert_eq!(&out[r * 8..r * 8 + 8], &row, "row {r}");
    }
}

#[test]
fn dxt5a_known_answer_8_step() {
    // a0 = 255 > a1 = 0; texels 0..7 and 8..15 use codes 0..7 (24 bits 0xFAC688 each).
    // c >= 2: (8 - c) * 255 / 7 -> 218, 182, 145, 109, 72, 36 (rounding would give 219, 146, 73).
    let block = [255, 0, 0x88, 0xC6, 0xFA, 0x88, 0xC6, 0xFA];
    let half = [255, 0, 218, 182, 145, 109, 72, 36];
    let out = decode_dxt5a_block(&block);
    assert_eq!(&out[..8], &half);
    assert_eq!(&out[8..], &half);
}

#[test]
fn dxt5a_known_answer_6_step() {
    // a0 = 1 <= a1 = 255; codes 2..=5: ((6 - c) + (c - 1) * 255) / 5 -> 51, 102, 153, 204;
    // code 6 = 0, code 7 = 255.
    let block = [1, 255, 0x88, 0xC6, 0xFA, 0x88, 0xC6, 0xFA];
    let half = [1, 255, 51, 102, 153, 204, 0, 255];
    let out = decode_dxt5a_block(&block);
    assert_eq!(&out[..8], &half);
    assert_eq!(&out[8..], &half);
    // Equal endpoints take the 6-step branch (`end.x <= end.y`).
    let flat = decode_dxt5a_block(&[7, 7, 0x88, 0xC6, 0xFA, 0x88, 0xC6, 0xFA]);
    assert_eq!(&flat[..8], &[7, 7, 7, 7, 7, 7, 0, 255]);
}

#[test]
fn dxt3a_known_answer() {
    let block = [0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE];
    let want: [u8; 16] = core::array::from_fn(|i| u8::try_from(i * 17).expect("<= 255"));
    assert_eq!(decode_dxt3a_block(&block), want);
}

// Transcriptions of the shader helpers in `src/xenia/gpu/shaders/pixel_formats.xesli`.
fn xe_dxt_high_color_weights(codes: u32) -> u32 {
    let codes = ((codes & 0x5555_5555) << 1) | ((codes & 0xAAAA_AAAA) >> 1);
    codes ^ ((codes & 0xAAAA_AAAA) >> 1)
}

fn xe_ctx1_row(end_x: u32, end_y: u32, weights_high: u32) -> [u32; 2] {
    let weights_low = !weights_high;
    let row: [u32; 4] = core::array::from_fn(|i| {
        let s = 2 * u32::try_from(i).expect("< 4");
        ((weights_low >> s) & 3) * end_x + ((weights_high >> s) & 3) * end_y
    });
    let pack = |a: u32, b: u32| {
        ((a & 0xFFFF) / 3)
            | (((a >> 16) / 3) << 8)
            | (((b & 0xFFFF) / 3) << 16)
            | (((b >> 16) / 3) << 24)
    };
    [pack(row[0], row[1]), pack(row[2], row[3])]
}

fn shader_ctx1(block: [u8; 8]) -> [u8; 32] {
    let d0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
    let d1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let end_x = ((d0 >> 8) & 0xFF) | ((d0 & 0xFF) << 16);
    let end_y = (d0 >> 24) | (d0 & 0xFF_0000);
    let weights_high = xe_dxt_high_color_weights(d1);
    let mut out = [0u8; 32];
    for r in 0..4 {
        let words = xe_ctx1_row(end_x, end_y, weights_high >> (8 * r));
        out[r * 8..r * 8 + 4].copy_from_slice(&words[0].to_le_bytes());
        out[r * 8 + 4..r * 8 + 8].copy_from_slice(&words[1].to_le_bytes());
    }
    out
}

fn xe_dxt5_high_8step(codes: u32) -> u32 {
    let is_first =
        ((codes & 0x24_9249) | ((codes & 0x49_2492) >> 1) | ((codes & 0x92_4924) >> 2)) ^ 0x24_9249;
    let is_second = (codes & 0x24_9249) & !((codes & 0x49_2492) >> 1) & !((codes & 0x92_4924) >> 2);
    ((codes | is_first) - 0x24_9249) | is_second | (is_second << 1) | (is_second << 2)
}

fn xe_dxt5_high_6step(codes: u32) -> u32 {
    let mut is_constant = codes & 0x49_2492 & ((codes & 0x92_4924) >> 1);
    is_constant |= (is_constant << 1) | (is_constant >> 1);
    let constant_values = ((codes & 0x24_9249) | (0x49_2492 | 0x92_4924)) & is_constant;
    let is_first =
        ((codes & 0x24_9249) | ((codes & 0x49_2492) >> 1) | ((codes & 0x92_4924) >> 2)) ^ 0x24_9249;
    let is_second = (codes & 0x24_9249) & !((codes & 0x49_2492) >> 1) & !((codes & 0x92_4924) >> 2);
    let codes = ((codes | is_first) - 0x24_9249) | is_second | (is_second << 2);
    (codes & !is_constant) | constant_values
}

fn xe_dxt5_8step_row(e: (u32, u32), weights_high: u32) -> u32 {
    let weights_low = !weights_high;
    (0..4).fold(0, |acc, i| {
        let s = 3 * i;
        acc | (((e.0 * ((weights_low >> s) & 7) + e.1 * ((weights_high >> s) & 7)) / 7) << (8 * i))
    })
}

fn xe_dxt5_6step_row(e: (u32, u32), weights_6step: u32) -> u32 {
    let mut is_constant = weights_6step & 0x492 & ((weights_6step & 0x924) >> 1);
    is_constant |= (is_constant << 1) | (is_constant >> 1);
    let weights_high = weights_6step & !is_constant;
    let weights_low = (5u32 * 0x249).wrapping_sub(weights_high) & !is_constant;
    let row = (0..4).fold(0, |acc, i| {
        let s = 3 * i;
        acc | (((e.0 * ((weights_low >> s) & 7) + e.1 * ((weights_high >> s) & 7)) / 5) << (8 * i))
    });
    let c = weights_6step & is_constant;
    let c = (c & 1) | ((c & (1 << 3)) << 5) | ((c & (1 << 6)) << 10) | ((c & (1 << 9)) << 15);
    row + c * 0xFF
}

fn shader_dxt5a(block: [u8; 8]) -> [u8; 16] {
    let d0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
    let d1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let e = (d0 & 0xFF, (d0 >> 8) & 0xFF);
    let six = e.0 <= e.1;
    let weights = |codes: u32| {
        if six {
            xe_dxt5_high_6step(codes)
        } else {
            xe_dxt5_high_8step(codes)
        }
    };
    let row = |w: u32| {
        if six {
            xe_dxt5_6step_row(e, w)
        } else {
            xe_dxt5_8step_row(e, w)
        }
    };
    let w01 = weights((d0 >> 16) | ((d1 & 0xFF) << 16));
    let w23 = weights(d1 >> 8);
    let rows = [row(w01), row(w01 >> 12), row(w23), row(w23 >> 12)];
    let mut out = [0u8; 16];
    for (r, v) in rows.iter().enumerate() {
        out[r * 4..r * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn shader_dxt3a(block: [u8; 8]) -> [u8; 16] {
    let d0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
    let d1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let row = |a: u32| {
        (a & 0xF)
            | ((a & 0xFF) << 4)
            | ((a & 0xFF0) << 8)
            | ((a & 0xFF00) << 12)
            | ((a & 0xF000) << 16)
    };
    let rows = [row(d0), row(d0 >> 16), row(d1), row(d1 >> 16)];
    let mut out = [0u8; 16];
    for (r, v) in rows.iter().enumerate() {
        out[r * 4..r * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

#[test]
fn decoders_match_shader_math_on_many_blocks() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    };
    let mut blocks: Vec<[u8; 8]> = (0..20_000).map(|_| next()).collect();
    for a0 in 0..=255u8 {
        for a1 in [0u8, 1, 127, 128, 254, 255, a0] {
            let mut b = next();
            b[0] = a0;
            b[1] = a1;
            blocks.push(b);
        }
    }
    for b in &blocks {
        assert_eq!(
            decode_ctx1_block_to_rg8(b),
            shader_ctx1(*b),
            "CTX1 {b:02x?}"
        );
        assert_eq!(decode_dxt5a_block(b), shader_dxt5a(*b), "DXT5A {b:02x?}");
        assert_eq!(decode_dxt3a_block(b), shader_dxt3a(*b), "DXT3A {b:02x?}");
    }
}

#[cfg(feature = "alloc_guard")]
#[test]
fn hot_paths_do_not_allocate() {
    let mut offsets = [0i32; 32 * 32];
    let mut bytes = [0u8; 1024];
    assert_no_alloc::assert_no_alloc(|| {
        for (i, slot) in offsets.iter_mut().enumerate() {
            let i = to_i32(u32::try_from(i).unwrap_or(0));
            *slot = tiled_2d(i % 32, i / 32, 32, 2);
        }
        for e in [Endian::K8in16, Endian::K8in32, Endian::K16in32] {
            let _ = gpu_swap_in_place(&mut bytes, e);
        }
    });
    assert_eq!(offsets[0], 0);
}

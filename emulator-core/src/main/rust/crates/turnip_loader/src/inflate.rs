//! Pure-Rust RFC 1951 raw DEFLATE decompressor with hard output cap (zero dependencies).

/// Error returned when a DEFLATE stream is corrupt or exceeds the output cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InflateError;

const MAX_BITS: usize = 15;

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn ensure(&mut self, n: u32) -> Result<(), InflateError> {
        while self.bit_cnt < n {
            if self.pos >= self.data.len() {
                return Err(InflateError);
            }
            self.bit_buf |= u64::from(self.data[self.pos]) << self.bit_cnt;
            self.pos += 1;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, InflateError> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let mask = (1u64 << n) - 1;
        #[allow(clippy::cast_possible_truncation)]
        let val = (self.bit_buf & mask) as u32;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_cnt & 7;
        self.bit_buf >>= drop;
        self.bit_cnt -= drop;
    }

    fn read_u16_le_aligned(&mut self) -> Result<u16, InflateError> {
        self.align_byte();
        let lo = self.read_bits(8)?;
        let hi = self.read_bits(8)?;
        #[allow(clippy::cast_possible_truncation)]
        Ok((lo | (hi << 8)) as u16)
    }
}

struct Huffman {
    counts: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> Result<Self, InflateError> {
        let mut counts = [0u16; MAX_BITS + 1];
        for &len in lengths {
            let l = usize::from(len);
            if l > MAX_BITS {
                return Err(InflateError);
            }
            if l > 0 {
                counts[l] = counts[l].checked_add(1).ok_or(InflateError)?;
            }
        }
        let mut offsets = [0u16; MAX_BITS + 1];
        let mut total = 0u16;
        for bits in 1..=MAX_BITS {
            offsets[bits] = total;
            total = total.checked_add(counts[bits]).ok_or(InflateError)?;
        }
        let mut symbols = vec![0u16; usize::from(total)];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let l = usize::from(len);
                let idx = usize::from(offsets[l]);
                #[allow(clippy::cast_possible_truncation)]
                {
                    symbols[idx] = sym as u16;
                }
                offsets[l] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, InflateError> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..=MAX_BITS {
            #[allow(clippy::cast_possible_wrap)]
            let bit = reader.read_bits(1)? as i32;
            code |= bit;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                #[allow(clippy::cast_sign_loss)]
                let sym_idx = (index + (code - first)) as usize;
                return self.symbols.get(sym_idx).copied().ok_or(InflateError);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(InflateError)
    }
}

fn build_fixed_tables() -> Result<(Huffman, Huffman), InflateError> {
    let mut lit_len = [0u8; 288];
    lit_len[..144].fill(8);
    lit_len[144..256].fill(9);
    lit_len[256..280].fill(7);
    lit_len[280..288].fill(8);
    let dist = [5u8; 32];
    Ok((Huffman::build(&lit_len)?, Huffman::build(&dist)?))
}

fn build_dynamic_tables(reader: &mut BitReader<'_>) -> Result<(Huffman, Huffman), InflateError> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = (reader.read_bits(5)? as usize) + 257;
    let hdist = (reader.read_bits(5)? as usize) + 1;
    let hclen = (reader.read_bits(4)? as usize) + 4;
    if hlit > 286 || hdist > 30 {
        return Err(InflateError);
    }
    let mut cl_lens = [0u8; 19];
    for &idx in ORDER.iter().take(hclen) {
        #[allow(clippy::cast_possible_truncation)]
        {
            cl_lens[idx] = reader.read_bits(3)? as u8;
        }
    }
    let cl_tree = Huffman::build(&cl_lens)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_tree.decode(reader)?;
        match sym {
            0..=15 => {
                #[allow(clippy::cast_possible_truncation)]
                lengths.push(sym as u8);
            }
            16 => {
                let prev = *lengths.last().ok_or(InflateError)?;
                let rep = (reader.read_bits(2)? as usize) + 3;
                if lengths.len() + rep > total {
                    return Err(InflateError);
                }
                for _ in 0..rep {
                    lengths.push(prev);
                }
            }
            17 => {
                let rep = (reader.read_bits(3)? as usize) + 3;
                if lengths.len() + rep > total {
                    return Err(InflateError);
                }
                lengths.resize(lengths.len() + rep, 0);
            }
            18 => {
                let rep = (reader.read_bits(7)? as usize) + 11;
                if lengths.len() + rep > total {
                    return Err(InflateError);
                }
                lengths.resize(lengths.len() + rep, 0);
            }
            _ => return Err(InflateError),
        }
    }
    let lit = Huffman::build(&lengths[..hlit])?;
    let dist = Huffman::build(&lengths[hlit..])?;
    Ok((lit, dist))
}

/// Decompresses a raw RFC 1951 DEFLATE stream, aborting if output exceeds `max_output_bytes`.
///
/// # Errors
/// Returns `InflateError` if the stream is malformed or exceeds `max_output_bytes`.
pub fn inflate_raw(input: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, InflateError> {
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    let mut reader = BitReader::new(input);
    let mut out = Vec::new();

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                let len = usize::from(reader.read_u16_le_aligned()?);
                let nlen = usize::from(reader.read_u16_le_aligned()?);
                if (len ^ nlen) != 0xffff {
                    return Err(InflateError);
                }
                if out.len().saturating_add(len) > max_output_bytes {
                    return Err(InflateError);
                }
                for _ in 0..len {
                    #[allow(clippy::cast_possible_truncation)]
                    out.push(reader.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    build_fixed_tables()?
                } else {
                    build_dynamic_tables(&mut reader)?
                };
                loop {
                    let sym = lit_tree.decode(&mut reader)?;
                    match sym {
                        0..=255 => {
                            if out.len() >= max_output_bytes {
                                return Err(InflateError);
                            }
                            #[allow(clippy::cast_possible_truncation)]
                            out.push(sym as u8);
                        }
                        256 => break,
                        257..=285 => {
                            let lidx = usize::from(sym - 257);
                            let length =
                                LEN_BASE[lidx] + (reader.read_bits(LEN_EXTRA[lidx])? as usize);
                            let dsym = usize::from(dist_tree.decode(&mut reader)?);
                            if dsym >= 30 {
                                return Err(InflateError);
                            }
                            let dist =
                                DIST_BASE[dsym] + (reader.read_bits(DIST_EXTRA[dsym])? as usize);
                            if dist == 0 || dist > out.len() {
                                return Err(InflateError);
                            }
                            if out.len().saturating_add(length) > max_output_bytes {
                                return Err(InflateError);
                            }
                            for _ in 0..length {
                                let b = out[out.len() - dist];
                                out.push(b);
                            }
                        }
                        _ => return Err(InflateError),
                    }
                }
            }
            _ => return Err(InflateError),
        }
        if bfinal != 0 {
            break;
        }
    }

    Ok(out)
}

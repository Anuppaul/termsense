//! Minimal BLAKE2s with four-byte digest, matching the V1 training feature hash.
//! RFC 7693 compression; this is a feature hash, not an authentication primitive.
const IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];
const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];
fn g(v: &mut [u32; 16], indices: [usize; 4], x: u32, y: u32) {
    let [a, b, c, d] = indices;
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(12);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(8);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(7);
}
fn compress(h: &mut [u32; 8], block: &[u8; 64], count: u64, last: bool) {
    let mut m = [0u32; 16];
    for (slot, word) in m.iter_mut().zip(block.as_chunks::<4>().0) {
        *slot = u32::from_le_bytes(*word);
    }
    let mut v = [0u32; 16];
    v[..8].copy_from_slice(h);
    v[8..].copy_from_slice(&IV);
    v[12] ^= count as u32;
    v[13] ^= (count >> 32) as u32;
    if last {
        v[14] = !v[14];
    }
    for s in SIGMA {
        for (i, indices) in [
            [0, 4, 8, 12],
            [1, 5, 9, 13],
            [2, 6, 10, 14],
            [3, 7, 11, 15],
            [0, 5, 10, 15],
            [1, 6, 11, 12],
            [2, 7, 8, 13],
            [3, 4, 9, 14],
        ]
        .into_iter()
        .enumerate()
        {
            g(&mut v, indices, m[s[i * 2]], m[s[i * 2 + 1]]);
        }
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}
pub(super) fn hash(input: &[u8]) -> u32 {
    let mut h = IV;
    h[0] ^= 0x0101_0004;
    let mut count = 0u64;
    let mut remaining = input;
    while remaining.len() > 64 {
        let block: &[u8; 64] = remaining[..64].try_into().expect("64 bytes");
        count += 64;
        compress(&mut h, block, count, false);
        remaining = &remaining[64..];
    }
    let mut block = [0u8; 64];
    block[..remaining.len()].copy_from_slice(remaining);
    count += remaining.len() as u64;
    compress(&mut h, &block, count, true);
    h[0]
}

pub(super) fn hash_ascii_lower(parts: &[&[u8]]) -> u32 {
    let mut h = IV;
    h[0] ^= 0x0101_0004;
    let mut block = [0u8; 64];
    let mut used = 0;
    let mut count = 0;
    for mut part in parts.iter().copied() {
        while !part.is_empty() {
            if used == block.len() {
                block.make_ascii_lowercase();
                count += block.len() as u64;
                compress(&mut h, &block, count, false);
                used = 0;
            }
            let length = part.len().min(block.len() - used);
            let (prefix, rest) = part.split_at(length);
            block[used..used + length].copy_from_slice(prefix);
            used += length;
            part = rest;
        }
    }
    block[..used].make_ascii_lowercase();
    block[used..].fill(0);
    compress(&mut h, &block, count + used as u64, true);
    h[0]
}

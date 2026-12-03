//! Small allocation-free SHA-256 implementation for validating GFIR metadata.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

/// One SHA-256 compression step. Kept as a separate, non-inlined function: a WebAssembly engine that starts
/// in a baseline tier then promotes it to optimized code after a few calls, whereas one long loop in a
/// single call would run entirely in the slow tier.
#[inline(never)]
fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut words = [0u32; 64];
    for (index, word) in block.as_chunks::<4>().0.iter().enumerate() {
        words[index] = u32::from_be_bytes(*word);
    }
    for index in 16..64 {
        let x = words[index - 15];
        let y = words[index - 2];
        let sigma0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let sigma1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        words[index] = words[index - 16]
            .wrapping_add(sigma0)
            .wrapping_add(words[index - 7])
            .wrapping_add(sigma1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for index in 0..64 {
        let sum1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let temp1 = h
            .wrapping_add(sum1)
            .wrapping_add(choose)
            .wrapping_add(K[index])
            .wrapping_add(words[index]);
        let sum0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = sum0.wrapping_add(majority);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (dst, src) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *dst = dst.wrapping_add(src);
    }
}

pub fn digest_zeroed(input: &[u8], zero_start: usize, zero_len: usize) -> [u8; 32] {
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let padded_len = (input.len() + 9).div_ceil(64) * 64;
    let zero_end = zero_start.saturating_add(zero_len);
    let mut state = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    for block_index in 0..(padded_len / 64) {
        let block_start = block_index * 64;
        if block_start + 64 <= input.len() && (block_start + 64 <= zero_start || block_start >= zero_end) {
            // Fast path: a whole block of the input that does not touch the zeroed range.
            let mut block = [0u8; 64];
            block.copy_from_slice(&input[block_start..block_start + 64]);
            compress(&mut state, &block);
            continue;
        }
        let mut chunk = [0u8; 64];
        for (index, byte) in chunk.iter_mut().enumerate() {
            let offset = block_start + index;
            *byte = if offset < input.len() {
                if zero_start <= offset && offset < zero_end {
                    0
                } else {
                    input[offset]
                }
            } else if offset == input.len() {
                0x80
            } else if offset >= padded_len - 8 {
                bit_len.to_be_bytes()[offset - (padded_len - 8)]
            } else {
                0
            };
        }
        compress(&mut state, &chunk);
    }

    let mut output = [0u8; 32];
    for (chunk, word) in output.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_sha256_standard_vectors() {
        assert_eq!(
            digest_zeroed(b"abc", 0, 0),
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23, 0xb0,
                0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
            ]
        );
    }

    #[test]
    fn zeroed_digest_matches_a_copied_input() {
        let input = b"image metadata with a checksum placeholder";
        let mut expected = input.to_vec();
        expected[9..17].fill(0);
        assert_eq!(digest_zeroed(input, 9, 8), digest_zeroed(&expected, 0, 0));
    }
}

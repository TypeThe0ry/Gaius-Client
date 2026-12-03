//! mirror-of: java.lang.StrictMath
//! Scalar implementations mirror the fdlibm routines used by the JVM oracle.
#![allow(clippy::approx_constant, clippy::eq_op, clippy::excessive_precision)]
//!
//! The translated fdlibm routines retain the upstream notice:
//!
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//! Developed at SunSoft, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this software is freely
//! granted, provided that this notice is preserved.

#[inline]
pub fn sin(value: f64) -> f64 {
    let ix = high_word(value) & 0x7fff_ffff;
    if ix <= 0x3fe9_21fb {
        return kernel_sin(value, 0.0, false);
    }
    if ix >= 0x7ff0_0000 {
        return value - value;
    }
    let (n, y0, y1) = rem_pio2(value);
    match n & 3 {
        0 => kernel_sin(y0, y1, true),
        1 => kernel_cos(y0, y1),
        2 => -kernel_sin(y0, y1, true),
        _ => -kernel_cos(y0, y1),
    }
}

#[inline]
pub fn cos(value: f64) -> f64 {
    let ix = high_word(value) & 0x7fff_ffff;
    if ix <= 0x3fe9_21fb {
        return kernel_cos(value, 0.0);
    }
    if ix >= 0x7ff0_0000 {
        return value - value;
    }
    let (n, y0, y1) = rem_pio2(value);
    match n & 3 {
        0 => kernel_cos(y0, y1),
        1 => -kernel_sin(y0, y1, true),
        2 => -kernel_cos(y0, y1),
        _ => kernel_sin(y0, y1, true),
    }
}

#[inline]
fn high_word(value: f64) -> u32 {
    (value.to_bits() >> 32) as u32
}

#[inline]
fn kernel_sin(x: f64, y: f64, has_tail: bool) -> f64 {
    const HALF: f64 = 0.5;
    const S1: f64 = -1.66666666666666324348e-01;
    const S2: f64 = 8.33333333332248946124e-03;
    const S3: f64 = -1.98412698298579493134e-04;
    const S4: f64 = 2.75573137070700676789e-06;
    const S5: f64 = -2.50507602534068634195e-08;
    const S6: f64 = 1.58969099521155010221e-10;

    let ix = high_word(x) & 0x7fff_ffff;
    if ix < 0x3e40_0000 && (x as i32) == 0 {
        return x;
    }
    let z = x * x;
    let v = z * x;
    let r = S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)));
    if !has_tail {
        x + v * (S1 + z * r)
    } else {
        x - ((z * (HALF * y - v * r) - y) - v * S1)
    }
}

#[inline]
fn kernel_cos(x: f64, y: f64) -> f64 {
    const ONE: f64 = 1.0;
    const C1: f64 = 4.16666666666666019037e-02;
    const C2: f64 = -1.38888888888741095749e-03;
    const C3: f64 = 2.48015872894767294178e-05;
    const C4: f64 = -2.75573143513906633035e-07;
    const C5: f64 = 2.08757232129817482790e-09;
    const C6: f64 = -1.13596475577881948265e-11;

    let ix = high_word(x) & 0x7fff_ffff;
    if ix < 0x3e40_0000 && (x as i32) == 0 {
        return ONE;
    }
    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    if ix < 0x3fd3_3333 {
        ONE - (0.5 * z - (z * r - x * y))
    } else {
        let qx = if ix > 0x3fe9_0000 {
            0.28125
        } else {
            f64::from_bits(((ix - 0x0020_0000) as u64) << 32)
        };
        let hz = 0.5 * z - qx;
        let a = ONE - qx;
        a - (hz - (z * r - x * y))
    }
}

/// fdlibm `__ieee754_rem_pio2` for direct and medium magnitude arguments.
fn rem_pio2_medium(x: f64) -> Option<(i32, f64, f64)> {
    const HALF: f64 = 0.5;
    const INVPIO2: f64 = 6.36619772367581382433e-01;
    const PIO2_1: f64 = 1.57079632673412561417e+00;
    const PIO2_1T: f64 = 6.07710050650619224932e-11;
    const PIO2_2: f64 = 6.07710050630396597660e-11;
    const PIO2_2T: f64 = 2.02226624879595063154e-21;
    const PIO2_3: f64 = 2.02226624871116645580e-21;
    const PIO2_3T: f64 = 8.47842766036889956997e-32;
    const NPIO2_HW: [u32; 32] = [
        0x3ff9_21fb,
        0x4009_21fb,
        0x4012_d97c,
        0x4019_21fb,
        0x401f_6a7a,
        0x4022_d97c,
        0x4025_fdbb,
        0x4029_21fb,
        0x402c_463a,
        0x402f_6a7a,
        0x4031_475c,
        0x4032_d97c,
        0x4034_6b9c,
        0x4035_fdbb,
        0x4037_8fdb,
        0x4039_21fb,
        0x403a_b41b,
        0x403c_463a,
        0x403d_d85a,
        0x403f_6a7a,
        0x4040_7e4c,
        0x4041_475c,
        0x4042_106c,
        0x4042_d97c,
        0x4043_a28c,
        0x4044_6b9c,
        0x4045_34ac,
        0x4045_fdbb,
        0x4046_c6cb,
        0x4047_8fdb,
        0x4048_58eb,
        0x4049_21fb,
    ];

    let hx = high_word(x);
    let ix = hx & 0x7fff_ffff;
    if ix <= 0x3fe9_21fb {
        return Some((0, x, 0.0));
    }
    if ix < 0x4002_d97c {
        let (z, n) = if hx & 0x8000_0000 == 0 {
            (x - PIO2_1, 1)
        } else {
            (x + PIO2_1, -1)
        };
        if ix != 0x3ff9_21fb {
            if n > 0 {
                let y0 = z - PIO2_1T;
                return Some((n, y0, (z - y0) - PIO2_1T));
            }
            let y0 = z + PIO2_1T;
            return Some((n, y0, (z - y0) + PIO2_1T));
        }
        if n > 0 {
            let z = z - PIO2_2;
            let y0 = z - PIO2_2T;
            return Some((n, y0, (z - y0) - PIO2_2T));
        }
        let z = z + PIO2_2;
        let y0 = z + PIO2_2T;
        return Some((n, y0, (z - y0) + PIO2_2T));
    }
    if ix > 0x4139_21fb {
        return None;
    }

    let t = x.abs();
    let n = (t * INVPIO2 + HALF) as i32;
    let fnn = n as f64;
    let mut r = t - fnn * PIO2_1;
    let mut w = fnn * PIO2_1T;
    let mut y0;
    if n < 32 && ix != NPIO2_HW[(n - 1) as usize] {
        y0 = r - w;
    } else {
        let j = (ix >> 20) as i32;
        y0 = r - w;
        let mut i = j - ((high_word(y0) >> 20) as i32 & 0x7ff);
        if i > 16 {
            let t = r;
            w = fnn * PIO2_2;
            r = t - w;
            w = fnn * PIO2_2T - ((t - r) - w);
            y0 = r - w;
            i = j - ((high_word(y0) >> 20) as i32 & 0x7ff);
            if i > 49 {
                let t = r;
                w = fnn * PIO2_3;
                r = t - w;
                w = fnn * PIO2_3T - ((t - r) - w);
                y0 = r - w;
            }
        }
    }
    let mut y1 = (r - y0) - w;
    if hx & 0x8000_0000 != 0 {
        y0 = -y0;
        y1 = -y1;
        Some((-n, y0, y1))
    } else {
        Some((n, y0, y1))
    }
}

/// fdlibm `__ieee754_rem_pio2`, including the full-range Payne-Hanek reducer.
fn rem_pio2(x: f64) -> (i32, f64, f64) {
    rem_pio2_medium(x).unwrap_or_else(|| rem_pio2_large(x))
}

fn rem_pio2_large(x: f64) -> (i32, f64, f64) {
    const TWO24: f64 = 1.67772160000000000000e+07;
    const TWO_OVER_PI: [i32; 66] = [
        0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7,
        0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129, 0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C,
        0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11,
        0x8B5A0A, 0x6D1F6D, 0x367ECF, 0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7,
        0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3, 0x91615E,
        0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA, 0x73A8C9, 0x60E27B, 0xC08C6B,
    ];

    let hx = high_word(x);
    let ix = hx & 0x7fff_ffff;
    let e0 = (ix >> 20) as i32 - 1046;
    let mut z = with_high_word(x, ix.wrapping_sub((e0 as u32) << 20));
    let mut tx = [0.0f64; 3];
    for part in tx.iter_mut().take(2) {
        *part = (z as i32) as f64;
        z = (z - *part) * TWO24;
    }
    tx[2] = z;
    let mut nx = tx.len();
    while nx > 1 && tx[nx - 1] == 0.0 {
        nx -= 1;
    }
    let n = kernel_rem_pio2(&tx, e0, nx, &TWO_OVER_PI);
    let mut y0 = n.1;
    let mut y1 = n.2;
    let quadrant = n.0;
    if hx & 0x8000_0000 != 0 {
        y0 = -y0;
        y1 = -y1;
        (-quadrant, y0, y1)
    } else {
        (quadrant, y0, y1)
    }
}

/// Netlib fdlibm `__kernel_rem_pio2`, with `prec = 2` (double precision).
fn kernel_rem_pio2(x: &[f64; 3], e0: i32, nx: usize, ipio2: &[i32; 66]) -> (i32, f64, f64) {
    const INIT_JK: usize = 4;
    const TWO24: f64 = 1.67772160000000000000e+07;
    const TWON24: f64 = 5.96046447753906250000e-08;
    const PI_OVER_2: [f64; 8] = [
        1.57079625129699707031e+00,
        7.54978941586159635335e-08,
        5.39030252995776476554e-15,
        3.28200341580791294123e-22,
        1.27065575308067607349e-29,
        1.22933308981111328932e-36,
        2.73370053816464559624e-44,
        2.16741683877804819444e-51,
    ];

    let jx = nx - 1;
    let jv = ((e0 - 3) / 24).max(0) as usize;
    let mut q0 = e0 - 24 * (jv as i32 + 1);
    let jp = INIT_JK;
    let mut jz = INIT_JK;
    let mut f = [0.0f64; 20];
    let mut q = [0.0f64; 20];
    let mut iq = [0i32; 20];

    let m = jx + INIT_JK;
    for i in 0..=m {
        let source = jv as i32 - jx as i32 + i as i32;
        f[i] = if source < 0 { 0.0 } else { ipio2[source as usize] as f64 };
    }

    for i in 0..=INIT_JK {
        let mut fw = 0.0;
        for k in 0..=jx {
            fw += x[k] * f[jx + i - k];
        }
        q[i] = fw;
    }

    let mut n;
    let mut ih;
    let mut z;
    'recompute: loop {
        z = q[jz];
        for i in 0..jz {
            let fw = (TWON24 * z) as i32 as f64;
            iq[i] = (z - TWO24 * fw) as i32;
            z = q[jz - i - 1] + fw;
        }

        z = libm::scalbn(z, q0);
        z -= 8.0 * (z * 0.125).floor();
        n = z as i32;
        z -= n as f64;
        ih = 0;
        if q0 > 0 {
            let i = iq[jz - 1] >> (24 - q0);
            n += i;
            iq[jz - 1] -= i << (24 - q0);
            ih = iq[jz - 1] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[jz - 1] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }

        if ih > 0 {
            n += 1;
            let mut carry = 0;
            for word in iq.iter_mut().take(jz) {
                if carry == 0 {
                    if *word != 0 {
                        carry = 1;
                        *word = 0x0100_0000 - *word;
                    }
                } else {
                    *word = 0x00ff_ffff - *word;
                }
            }
            if q0 > 0 {
                match q0 {
                    1 => iq[jz - 1] &= 0x007f_ffff,
                    2 => iq[jz - 1] &= 0x003f_ffff,
                    _ => {}
                }
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry != 0 {
                    z -= libm::scalbn(1.0, q0);
                }
            }
        }

        if z == 0.0 {
            let has_tail_bits = (INIT_JK..=jz).rev().any(|i| iq[i] != 0);
            if !has_tail_bits {
                let mut k = 1usize;
                while k <= INIT_JK && iq[INIT_JK - k] == 0 {
                    k += 1;
                }
                assert!(k <= INIT_JK, "fdlibm remainder expansion exhausted");
                for i in (jz + 1)..=(jz + k) {
                    let source = jv + i;
                    f[jx + i] = ipio2[source] as f64;
                    let mut fw = 0.0;
                    for l in 0..=jx {
                        fw += x[l] * f[jx + i - l];
                    }
                    q[i] = fw;
                }
                jz += k;
                continue 'recompute;
            }
        }
        break 'recompute;
    }

    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z = libm::scalbn(z, -q0);
        if z >= TWO24 {
            let fw = (TWON24 * z) as i32 as f64;
            iq[jz] = (z - TWO24 * fw) as i32;
            jz += 1;
            q0 += 24;
            iq[jz] = fw as i32;
        } else {
            iq[jz] = z as i32;
        }
    }

    let mut fw = libm::scalbn(1.0, q0);
    for i in (0..=jz).rev() {
        q[i] = fw * iq[i] as f64;
        fw *= TWON24;
    }

    let mut fq = [0.0f64; 20];
    for i in (0..=jz).rev() {
        fw = 0.0;
        let max_k = jp.min(jz - i);
        for k in 0..=max_k {
            fw += PI_OVER_2[k] * q[i + k];
        }
        fq[jz - i] = fw;
    }

    fw = 0.0;
    for i in (0..=jz).rev() {
        fw += fq[i];
    }
    let y0 = if ih == 0 { fw } else { -fw };
    fw = fq[0] - fw;
    for item in fq.iter().take(jz + 1).skip(1) {
        fw += *item;
    }
    let y1 = if ih == 0 { fw } else { -fw };
    (n & 7, y0, y1)
}

#[inline]
pub fn pow(base: f64, exponent: f64) -> f64 {
    // Match StrictMath's specified special cases before delegating to libm.
    // libm follows the usual pow(1, NaN) => 1 rule, while StrictMath preserves
    // its NaN result; StrictMath also returns a negative canonical NaN for
    // unit-magnitude bases raised to an infinite exponent.
    if exponent == 0.0 {
        return 1.0;
    }
    if exponent.is_nan() {
        return f64::NAN;
    }
    if exponent.is_infinite() && base.abs() == 1.0 {
        return f64::from_bits(0xfff8_0000_0000_0000);
    }
    libm::pow(base, exponent)
}

#[inline]
pub fn log(value: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LG1: f64 = 6.666666666666735130e-01;
    const LG2: f64 = 3.999999999940941908e-01;
    const LG3: f64 = 2.857142874366239149e-01;
    const LG4: f64 = 2.222219843214978396e-01;
    const LG5: f64 = 1.818357216161805012e-01;
    const LG6: f64 = 1.531383769920937332e-01;
    const LG7: f64 = 1.479819860511658591e-01;

    let mut x = value;
    let mut hx = (x.to_bits() >> 32) as u32 as i32;
    let lx = x.to_bits() as u32;
    let mut k = 0i32;
    if hx < 0x0010_0000 {
        if ((hx as u32 & 0x7fff_ffff) | lx) == 0 {
            return -TWO54 / 0.0;
        }
        if hx < 0 {
            return (x - x) / 0.0;
        }
        k -= 54;
        x *= TWO54;
        hx = (x.to_bits() >> 32) as u32 as i32;
    }
    if hx >= 0x7ff0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000f_ffff;
    let i = (hx + 0x0009_5f64) & 0x0010_0000;
    x = with_high_word(x, (hx as u32) | ((i ^ 0x3ff0_0000) as u32));
    k += i >> 20;

    let f = x - 1.0;
    if (0x000f_ffff & (2 + hx)) < 3 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            let dk = k as f64;
            return dk * LN2_HI + dk * LN2_LO;
        }
        let r = f * f * (0.5 - 0.33333333333333333 * f);
        if k == 0 {
            return f - r;
        }
        let dk = k as f64;
        return dk * LN2_HI - ((r - dk * LN2_LO) - f);
    }

    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    let w = z * z;
    let i = hx - 0x0006_147a;
    let j = 0x0006_b851 - hx;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    if (i | j) > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            return f - (hfsq - s * (hfsq + r));
        }
        return dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f);
    }
    if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

#[inline]
pub fn log1p(value: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LP1: f64 = 6.666666666666735130e-01;
    const LP2: f64 = 3.999999999940941908e-01;
    const LP3: f64 = 2.857142874366239149e-01;
    const LP4: f64 = 2.222219843214978396e-01;
    const LP5: f64 = 1.818357216161805012e-01;
    const LP6: f64 = 1.531383769920937332e-01;
    const LP7: f64 = 1.479819860511658591e-01;

    let x = value;
    if x < -1.0 {
        // StrictMath returns its canonical positive NaN for the domain error.
        return f64::NAN;
    }
    let hx = (x.to_bits() >> 32) as u32 as i32;
    let ax = hx & 0x7fff_ffff;
    let mut k = 1i32;
    let mut hu = 0u32;
    let mut f = 0.0;
    let mut c = 0.0;
    if hx < 0x3fda_827a {
        if ax >= 0x3ff0_0000 {
            if x == -1.0 {
                return -TWO54 / 0.0;
            }
            return (x - x) / (x - x);
        }
        if ax < 0x3e20_0000 {
            if TWO54 + x > 0.0 && ax < 0x3c90_0000 {
                return x;
            }
            return x - x * x * 0.5;
        }
        if hx > 0 || hx <= 0xbfd2_bec3u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if hx >= 0x7ff0_0000 {
        return x + x;
    }
    if k != 0 {
        let mut u;
        if hx < 0x4340_0000 {
            u = 1.0 + x;
            hu = (u.to_bits() >> 32) as u32;
            k = (hu >> 20) as i32 - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) };
            c /= u;
        } else {
            u = x;
            hu = (u.to_bits() >> 32) as u32;
            k = (hu >> 20) as i32 - 1023;
            c = 0.0;
        }
        hu &= 0x000f_ffff;
        if hu < 0x0006_a09e {
            u = with_high_word(u, hu | 0x3ff0_0000);
        } else {
            k += 1;
            u = with_high_word(u, hu | 0x3fe0_0000);
            hu = (0x0010_0000 - hu) >> 2;
        }
        f = u - 1.0;
    }

    let hfsq = 0.5 * f * f;
    if hu == 0 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            c += k as f64 * LN2_LO;
            return k as f64 * LN2_HI + c;
        }
        let r = hfsq * (1.0 - 0.66666666666666666 * f);
        if k == 0 {
            return f - r;
        }
        return k as f64 * LN2_HI - ((r - (k as f64 * LN2_LO + c)) - f);
    }

    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * (LP1 + z * (LP2 + z * (LP3 + z * (LP4 + z * (LP5 + z * (LP6 + z * LP7))))));
    if k == 0 {
        f - (hfsq - s * (hfsq + r))
    } else {
        k as f64 * LN2_HI - ((hfsq - (s * (hfsq + r) + (k as f64 * LN2_LO + c))) - f)
    }
}

#[inline]
fn with_high_word(value: f64, high: u32) -> f64 {
    f64::from_bits(((high as u64) << 32) | (value.to_bits() & 0xffff_ffff))
}

#[inline]
pub fn sqrt(value: f64) -> f64 {
    libm::sqrt(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_cases_follow_ieee_rules() {
        assert_eq!(sin(0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(sin(-0.0).to_bits(), (-0.0f64).to_bits());
        assert!(sin(f64::INFINITY).is_nan());
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(pow(2.0, 10.0), 1024.0);
        assert_eq!(log(1.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(log1p(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(log1p(-2.0).to_bits(), f64::NAN.to_bits());
        assert!(sqrt(-1.0).is_nan());
    }
}

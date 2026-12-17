//! The little cryptography that signing in to PostgreSQL and MySQL needs: SHA-1, MD5, HMAC-SHA256,
//! PBKDF2 and RSA-OAEP encryption with a public key. SHA-256 comes from the sha2 crate.

use sha2::{Digest, Sha256};

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut h = Sha256::new();
    h.update(ipad);
    h.update(msg);
    let inner = h.finalize();
    let mut h = Sha256::new();
    h.update(opad);
    h.update(inner);
    h.finalize().into()
}

pub fn pbkdf2_sha256(pass: &[u8], salt: &[u8], iters: u32) -> [u8; 32] {
    let mut s = salt.to_vec();
    s.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(pass, &s);
    let mut out = u;
    for _ in 1..iters {
        u = hmac_sha256(pass, &u);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for i in 0..5 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4,
        11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i: u32| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0): (u32, u32, u32, u32) = (0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476);
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = (0..16).map(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    let _ = getrandom::getrandom(&mut v);
    v
}

// ---------------------------------------------------------------- RSA

/// Unsigned big numbers as little-endian 32-bit limbs.
fn from_be(b: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(b.len() / 4 + 1);
    let mut i = b.len();
    while i > 0 {
        let lo = i.saturating_sub(4);
        let mut limb = 0u32;
        for &x in &b[lo..i] {
            limb = (limb << 8) | x as u32;
        }
        out.push(limb);
        i = lo;
    }
    trim(&mut out);
    out
}

fn to_be(a: &[u32], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for (i, limb) in a.iter().enumerate() {
        for j in 0..4 {
            let pos = i * 4 + j;
            if pos < len {
                out[len - 1 - pos] = (limb >> (8 * j)) as u8;
            }
        }
    }
    out
}

fn trim(a: &mut Vec<u32>) {
    while a.len() > 1 && *a.last().unwrap() == 0 {
        a.pop();
    }
    if a.is_empty() {
        a.push(0);
    }
}

fn cmp(a: &[u32], b: &[u32]) -> std::cmp::Ordering {
    let la = a.iter().rposition(|&x| x != 0).map_or(0, |p| p + 1);
    let lb = b.iter().rposition(|&x| x != 0).map_or(0, |p| p + 1);
    if la != lb {
        return la.cmp(&lb);
    }
    for i in (0..la).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    std::cmp::Ordering::Equal
}

fn sub_in_place(a: &mut [u32], b: &[u32]) {
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let bi = *b.get(i).unwrap_or(&0) as i64;
        let mut d = a[i] as i64 - bi - borrow;
        if d < 0 {
            d += 1 << 32;
            borrow = 1;
        } else {
            borrow = 0;
        }
        a[i] = d as u32;
    }
}

fn mul(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = out[i + j] as u64 + x as u64 * y as u64 + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        let mut k = i + b.len();
        while carry > 0 {
            let t = out[k] as u64 + carry;
            out[k] = t as u32;
            carry = t >> 32;
            k += 1;
        }
    }
    trim(&mut out);
    out
}

/// a mod n, by shifting in one bit at a time.
fn rem(a: &[u32], n: &[u32]) -> Vec<u32> {
    let mut r = vec![0u32; n.len() + 1];
    let bits = a.len() * 32;
    for i in (0..bits).rev() {
        // r = r << 1 | bit
        let mut carry = (a[i / 32] >> (i % 32)) & 1;
        for limb in r.iter_mut() {
            let next = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next;
        }
        if cmp(&r, n) != std::cmp::Ordering::Less {
            sub_in_place(&mut r, n);
        }
    }
    trim(&mut r);
    r
}

fn modpow(base: &[u32], exp: &[u32], n: &[u32]) -> Vec<u32> {
    let mut result = vec![1u32];
    let b = rem(base, n);
    let ebits = exp.len() * 32;
    for i in (0..ebits).rev() {
        result = rem(&mul(&result, &result), n);
        if (exp[i / 32] >> (i % 32)) & 1 == 1 {
            result = rem(&mul(&result, &b), n);
        }
    }
    result
}

/// One DER element: (tag, contents, rest).
fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let first = *b.get(1)? as usize;
    let (len, start) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        let mut l = 0usize;
        for i in 0..n {
            l = (l << 8) | *b.get(2 + i)? as usize;
        }
        (l, 2 + n)
    };
    let end = start.checked_add(len)?;
    Some((tag, b.get(start..end)?, b.get(end..)?))
}

/// The modulus and exponent of a PEM public key (SubjectPublicKeyInfo or PKCS#1).
fn rsa_key(pem: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    use base64::Engine;
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).map(|l| l.trim()).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(body.as_bytes()).map_err(|_| "the server's public key isn't valid base64")?;
    let bad = || "the server's public key isn't an RSA key".to_string();
    let (_, seq, _) = der(&bytes).ok_or_else(bad)?;
    let (tag, first, rest) = der(seq).ok_or_else(bad)?;
    let rsa_seq = if tag == 0x30 {
        // SubjectPublicKeyInfo: algorithm, then a BIT STRING holding the RSA key
        let (_, bits, _) = der(rest).ok_or_else(bad)?;
        let (_, inner, _) = der(bits.get(1..).ok_or_else(bad)?).ok_or_else(bad)?;
        inner.to_vec()
    } else {
        // PKCS#1: modulus, exponent
        let mut v = vec![0x02u8];
        v.extend_from_slice(&der_len(first.len()));
        v.extend_from_slice(first);
        v.extend_from_slice(rest);
        v
    };
    let (_, n, rest) = der(&rsa_seq).ok_or_else(bad)?;
    let (_, e, _) = der(rest).ok_or_else(bad)?;
    let strip = |x: &[u8]| x.iter().skip_while(|&&b| b == 0).copied().collect::<Vec<u8>>();
    Ok((strip(n), strip(e)))
}

fn der_len(n: usize) -> Vec<u8> {
    if n < 0x80 {
        vec![n as u8]
    } else {
        let b = (n as u32).to_be_bytes();
        let s: Vec<u8> = b.iter().skip_while(|&&x| x == 0).copied().collect();
        let mut v = vec![0x80 | s.len() as u8];
        v.extend(s);
        v
    }
}

fn mgf1_sha1(seed: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut c = 0u32;
    while out.len() < len {
        let mut x = seed.to_vec();
        x.extend_from_slice(&c.to_be_bytes());
        out.extend_from_slice(&sha1(&x));
        c += 1;
    }
    out.truncate(len);
    out
}

/// RSA encryption with OAEP padding (SHA-1, MGF1), as MySQL's sign-in uses without TLS.
pub fn rsa_oaep_sha1(pem: &str, msg: &[u8]) -> Result<Vec<u8>, String> {
    let (n, e) = rsa_key(pem)?;
    let k = n.len();
    if msg.len() + 2 * 20 + 2 > k {
        return Err("the message is too long for the key".into());
    }
    let lhash = sha1(b"");
    let mut db = lhash.to_vec();
    db.extend(std::iter::repeat(0u8).take(k - msg.len() - 2 * 20 - 2));
    db.push(1);
    db.extend_from_slice(msg);
    let seed = random_bytes(20);
    let mask = mgf1_sha1(&seed, k - 20 - 1);
    let masked_db: Vec<u8> = db.iter().zip(mask.iter()).map(|(a, b)| a ^ b).collect();
    let smask = mgf1_sha1(&masked_db, 20);
    let masked_seed: Vec<u8> = seed.iter().zip(smask.iter()).map(|(a, b)| a ^ b).collect();
    let mut em = vec![0u8];
    em.extend(masked_seed);
    em.extend(masked_db);
    let c = modpow(&from_be(&em), &from_be(&e), &from_be(&n));
    Ok(to_be(&c, k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes() {
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_eq!(hex(&pbkdf2_sha256(b"password", b"salt", 1)), "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
        assert_eq!(hex(&pbkdf2_sha256(b"password", b"salt", 2)), "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43");
    }

    #[test]
    fn big_numbers() {
        // 4^13 mod 497 = 445
        assert_eq!(modpow(&[4], &[13], &[497]), vec![445]);
        let a = from_be(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x01]);
        assert_eq!(to_be(&a, 6), vec![0x01, 0, 0, 0, 0, 0x01]);
        // (2^64 + 5)^3 mod (2^61 - 1)
        let n = from_be(&(2u128.pow(61) - 1).to_be_bytes());
        let b = from_be(&(2u128.pow(64) + 5).to_be_bytes());
        let want = {
            let m: u128 = 2u128.pow(61) - 1;
            let x = (2u128.pow(64) + 5) % m;
            x * x % m * x % m
        };
        assert_eq!(to_be(&modpow(&b, &[3], &n), 16), want.to_be_bytes().to_vec());
    }
}

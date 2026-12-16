//! SSH public key and signature encodings at the OpenSSL adapter boundary.
use super::ssh_transport::{field, positive, put_mpint, put_string};

unsafe fn input<'a>(data: *const u8, len: usize, limit: usize) -> Option<&'a [u8]> {
    if len == 0 {
        Some(&[])
    } else if data.is_null() || len > limit {
        None
    } else {
        Some(std::slice::from_raw_parts(data, len))
    }
}

fn ec_curve(name: &[u8]) -> Option<(&'static [u8], usize)> {
    match name {
        b"ecdsa-sha2-nistp256" => Some((b"nistp256", 32)),
        b"ecdsa-sha2-nistp384" => Some((b"nistp384", 48)),
        b"ecdsa-sha2-nistp521" => Some((b"nistp521", 66)),
        _ => None,
    }
}

fn public_blob(name: &[u8], first: &[u8], second: &[u8]) -> Option<Vec<u8>> {
    let mut blob = Vec::new();
    put_string(&mut blob, name);
    match name {
        b"ssh-ed25519" if first.len() == 32 && second.is_empty() => put_string(&mut blob, first),
        b"ssh-rsa" => {
            put_mpint(&mut blob, first)?;
            put_mpint(&mut blob, second)?;
        }
        _ if second.is_empty() => {
            let (curve, size) = ec_curve(name)?;
            if first.len() != 1 + 2 * size || first[0] != 4 { return None; }
            put_string(&mut blob, curve);
            put_string(&mut blob, first);
        }
        _ => return None,
    }
    Some(blob)
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_public_blob(
    algorithm: *const u8, len: usize, first: *const u8, one: usize, second: *const u8, two: usize,
    output: *mut u8, capacity: usize,
) -> i32 {
    if output.is_null() { return -1; }
    std::panic::catch_unwind(|| {
        let blob = public_blob(input(algorithm, len, 64)?, input(first, one, 1024)?, input(second, two, 1024)?)?;
        if blob.len() > capacity { return None; }
        output.copy_from_nonoverlapping(blob.as_ptr(), blob.len());
        Some(blob.len() as i32)
    }).ok().flatten().unwrap_or(-1)
}

fn public_parts(name: &[u8], blob: &[u8]) -> Option<[i32; 4]> {
    let mut fields = blob;
    if field(&mut fields)? != name { return None; }
    let (first, second) = match name {
        b"ssh-ed25519" => {
            let key = field(&mut fields)?;
            if key.len() != 32 { return None; }
            (key, None)
        }
        b"ssh-rsa" => {
            let exponent = positive(field(&mut fields)?, 1024)?;
            let modulus = positive(field(&mut fields)?, 1024)?;
            let bits = modulus.len() * 8 - modulus[0].leading_zeros() as usize;
            if !(2048..=8192).contains(&bits) || modulus.last()? & 1 == 0
                || exponent.last()? & 1 == 0 || exponent == [1] { return None; }
            (exponent, Some(modulus))
        }
        _ => {
            let (curve, size) = ec_curve(name)?;
            if field(&mut fields)? != curve { return None; }
            let point = field(&mut fields)?;
            if point.len() != 1 + 2 * size || point[0] != 4 { return None; }
            (point, None)
        }
    };
    if !fields.is_empty() { return None; }
    let offset = |part: &[u8]| (part.as_ptr() as usize - blob.as_ptr() as usize) as i32;
    Some([offset(first), first.len() as i32, second.map_or(0, offset),
        second.map_or(0, |s| s.len() as i32)])
}

// Return offsets into the caller's blob. No pointers survive the pin.
#[no_mangle]
pub unsafe extern "C" fn tc_ssh_public_parts(
    algorithm: *const u8, len: usize, blob: *const u8, size: usize, parts: *mut i32,
) -> i32 {
    if parts.is_null() { return -1; }
    std::panic::catch_unwind(|| {
        let spans = public_parts(input(algorithm, len, 64)?, input(blob, size, 2100)?)?;
        parts.copy_from_nonoverlapping(spans.as_ptr(), 4);
        Some(1)
    }).ok().flatten().unwrap_or(-1)
}

fn proof_parts(name: &[u8], mut bytes: &[u8], width: usize) -> Option<(Vec<u8>, usize)> {
    match name {
        b"ssh-ed25519" if bytes.len() == 64 => Some((bytes.to_vec(), 0)),
        b"rsa-sha2-512" | b"rsa-sha2-256" if (256..=1024).contains(&width)
            && !bytes.is_empty() && bytes.len() <= width => {
            let mut padded = vec![0; width];
            padded[width - bytes.len()..].copy_from_slice(bytes);
            Some((padded, 0))
        }
        _ => {
            let (_, limit) = ec_curve(name)?;
            let r = positive(field(&mut bytes)?, limit)?;
            let s = positive(field(&mut bytes)?, limit)?;
            bytes.is_empty().then(|| ([r, s].concat(), r.len()))
        }
    }
}

// For ECDSA return unsigned r || s with the split at the first byte of s.
#[no_mangle]
pub unsafe extern "C" fn tc_ssh_proof_parts(
    algorithm: *const u8, len: usize, encoded: *const u8, size: usize, modulus_width: usize,
    output: *mut u8, capacity: usize, split: *mut i32,
) -> i32 {
    if output.is_null() || split.is_null() { return -1; }
    std::panic::catch_unwind(|| {
        let (proof, at) = proof_parts(input(algorithm, len, 64)?, input(encoded, size, 1024)?, modulus_width)?;
        if proof.len() > capacity { return None; }
        output.copy_from_nonoverlapping(proof.as_ptr(), proof.len());
        *split = at as i32;
        Some(proof.len() as i32)
    }).ok().flatten().unwrap_or(-1)
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_ecdsa_signature(
    algorithm: *const u8, len: usize, r: *const u8, one: usize, s: *const u8, two: usize,
    output: *mut u8, capacity: usize,
) -> i32 {
    if output.is_null() { return -1; }
    std::panic::catch_unwind(|| {
        let (_, limit) = ec_curve(input(algorithm, len, 64)?)?;
        let mut proof = Vec::new();
        put_mpint(&mut proof, positive(input(r, one, limit + 1)?, limit)?)?;
        put_mpint(&mut proof, positive(input(s, two, limit + 1)?, limit)?)?;
        if proof.len() > capacity { return None; }
        output.copy_from_nonoverlapping(proof.as_ptr(), proof.len());
        Some(proof.len() as i32)
    }).ok().flatten().unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecdsa_signature_translates_positive_der_integers_to_two_ssh_mpints() {
        let name = b"ecdsa-sha2-nistp256";
        let mut out = [0; 142];
        let encode = |r: &[u8], s: &[u8], out: &mut [u8]| unsafe {
            tc_ssh_ecdsa_signature(name.as_ptr(), name.len(), r.as_ptr(), r.len(),
                s.as_ptr(), s.len(), out.as_mut_ptr(), out.len())
        };
        assert_eq!(encode(&[0, 128], &[3], &mut out), 11);
        assert_eq!(&out[..11], b"\0\0\0\x02\0\x80\0\0\0\x01\x03");
        assert_eq!(encode(&[0, 128], &[3], &mut out[..10]), -1);
        assert_eq!(encode(&[128], &[3], &mut out), -1);
        assert_eq!(encode(&[1], &[0], &mut out), -1);
        assert_eq!(encode(&[1; 33], &[3], &mut out), -1);
    }

    #[test]
    fn proof_components_are_checked_and_sized_for_the_verifier() {
        let proof = |name: &[u8], encoded: &[u8], width: usize| {
            let mut out = [0x55; 1024];
            let mut split = -1;
            let size = unsafe {
                tc_ssh_proof_parts(name.as_ptr(), name.len(), encoded.as_ptr(), encoded.len(),
                    width, out.as_mut_ptr(), out.len(), &mut split)
            };
            (size > 0).then(|| (out[..size as usize].to_vec(), split))
        };
        let ec = b"ecdsa-sha2-nistp256";
        let pair = b"\0\0\0\x02\0\x80\0\0\0\x01\x03";
        assert_eq!(proof(ec, pair, 0), Some((vec![128, 3], 1)));
        assert_eq!(proof(ec, &pair[..10], 0), None);
        assert_eq!(proof(ec, b"\0\0\0\x01\x80\0\0\0\x01\x03", 0), None);
        assert_eq!(proof(ec, b"\0\0\0\x01\x01\0\0\0\x01\x03\0", 0), None);
        assert_eq!(proof(b"ssh-ed25519", &[1; 64], 0), Some((vec![1; 64], 0)));
        assert_eq!(proof(b"ssh-ed25519", &[1; 63], 0), None);
        let mut expected = vec![1; 256];
        expected[0] = 0;
        assert_eq!(proof(b"rsa-sha2-512", &[1; 255], 256), Some((expected, 0)));
        assert_eq!(proof(b"rsa-sha2-256", &[1; 257], 256), None);
        assert_eq!(proof(b"ssh-rsa", &[1; 256], 256), None);
    }

    #[test]
    fn public_keys_expose_only_the_matching_canonical_components() {
        let parts = |name: &[u8], blob: &[u8]| {
            let mut spans = [0; 4];
            let status = unsafe { tc_ssh_public_parts(name.as_ptr(), name.len(), blob.as_ptr(),
                blob.len(), spans.as_mut_ptr()) };
            (status == 1).then_some(spans)
        };
        let ed = b"\0\0\0\x0bssh-ed25519\0\0\0\x20abcdefghabcdefghabcdefghabcdefgh";
        assert_eq!(parts(b"ssh-ed25519", ed), Some([19, 32, 0, 0]));
        assert_eq!(parts(b"ssh-ed25519", &ed[..50]), None);
        let mut ec = b"\0\0\0\x13ecdsa-sha2-nistp384\0\0\0\x08nistp384\0\0\0\x61\x04".to_vec();
        ec.extend_from_slice(&[0x55; 96]);
        assert_eq!(parts(b"ecdsa-sha2-nistp384", &ec), Some([39, 97, 0, 0]));
        ec[34] = b'6';
        assert_eq!(parts(b"ecdsa-sha2-nistp384", &ec), None);
        let mut rsa = b"\0\0\0\x07ssh-rsa\0\0\0\x03\x01\0\x01\0\0\x01\x01\0".to_vec();
        rsa.extend_from_slice(&[0x81; 256]);
        assert_eq!(parts(b"ssh-rsa", &rsa), Some([15, 3, 23, 256]));
        assert_eq!(parts(b"rsa-sha2-512", &rsa), None);
        rsa.push(0);
        assert_eq!(parts(b"ssh-rsa", &rsa), None);
        rsa.pop();
        rsa[23] = 1;
        assert_eq!(parts(b"ssh-rsa", &rsa), None);
    }

    #[test]
    fn rsa_public_blob_uses_positive_exponent_and_modulus() {
        let name = b"ssh-rsa";
        let e = [1, 0, 1];
        let n = [0x81; 256];
        let mut out = [0; 279];
        let size = unsafe {
            tc_ssh_public_blob(name.as_ptr(), name.len(), e.as_ptr(), e.len(),
                n.as_ptr(), n.len(), out.as_mut_ptr(), out.len())
        };
        assert_eq!(size, 279);
        assert_eq!(&out[..23], b"\0\0\0\x07ssh-rsa\0\0\0\x03\x01\0\x01\0\0\x01\x01\0");
        assert_eq!(&out[23..], &n);
    }

    #[test]
    fn ecdsa_public_blob_includes_the_curve_and_uncompressed_point() {
        let name = b"ecdsa-sha2-nistp256";
        let mut point = [0x35; 65];
        point[0] = 4;
        let mut out = [0; 200];
        let encode = |point: &[u8], out: &mut [u8]| unsafe {
            tc_ssh_public_blob(name.as_ptr(), name.len(), point.as_ptr(), point.len(),
                std::ptr::null(), 0, out.as_mut_ptr(), out.len())
        };
        assert_eq!(encode(&point, &mut out), 104);
        assert_eq!(&out[..39], b"\0\0\0\x13ecdsa-sha2-nistp256\0\0\0\x08nistp256\0\0\0\x41");
        assert_eq!(&out[39..104], &point);
        assert_eq!(encode(&point[..64], &mut out), -1);
    }

    #[test]
    fn ed25519_public_blob_has_the_key_type_and_raw_key() {
        let name = b"ssh-ed25519";
        let public = b"abcdefghabcdefghabcdefghabcdefgh";
        let mut blob = [0; 64];
        let size = unsafe {
            tc_ssh_public_blob(name.as_ptr(), name.len(), public.as_ptr(), public.len(),
                std::ptr::null(), 0, blob.as_mut_ptr(), blob.len())
        };
        assert_eq!(size, 51);
        assert_eq!(&blob[..51], b"\0\0\0\x0bssh-ed25519\0\0\0\x20abcdefghabcdefghabcdefghabcdefgh");
    }
}

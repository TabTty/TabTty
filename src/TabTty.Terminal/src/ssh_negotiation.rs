//! Negotiate the peer's KEXINIT against the exact proposal sent by this session.
use std::slice;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Name {
    offset: i32,
    length: i32,
}

struct Proposal<'a> {
    lists: [&'a [u8]; 10],
    guess: bool,
}

fn names(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|&b| b == b',')
}

pub(super) fn valid_names(list: &[u8]) -> bool {
    list.is_empty()
        || names(list).all(|name| {
            !name.is_empty() && name.len() <= 64 && name.iter().all(|b| (33..=126).contains(b))
        })
}

fn parse(packet: &[u8]) -> Option<Proposal<'_>> {
    if packet.first() != Some(&20) {
        return None;
    }
    let mut rest = packet.get(17..)?;
    let mut lists = [&[][..]; 10];
    for list in &mut lists {
        let n = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        *list = rest.get(4..)?.get(..n)?;
        if !valid_names(list) {
            return None;
        }
        rest = &rest[4 + n..];
    }
    if rest.len() != 5 || rest[1..] != [0; 4] {
        return None;
    }
    Some(Proposal {
        lists,
        guess: rest[0] != 0,
    })
}

impl Name {
    pub(super) fn value<'a>(&self, proposal: &'a [u8]) -> &'a [u8] {
        &proposal[self.offset as usize..self.offset as usize + self.length as usize]
    }
}

pub(super) fn choose(
    client: &[u8],
    peer: &[u8],
    result: &mut [Name; 6],
    flags: &mut i32,
) -> Result<(), i32> {
    let local = parse(client).ok_or(-1)?;
    let remote = parse(peer).ok_or(-1)?;
    let mut selected = [&[][..]; 8];
    for i in 0..8 {
        if (i == 4 || i == 5) && !selected[i - 2].ends_with(b"-ctr") {
            continue;
        }
        let agreed = names(local.lists[i])
            .find(|name| {
                !name.is_empty()
                    && !(i == 0 && (name.starts_with(b"kex-strict-") || *name == b"ext-info-c"))
                    && names(remote.lists[i]).any(|offered| offered == *name)
            })
            .ok_or(i as i32 + 1)?;
        selected[i] = agreed;
        if i < result.len() {
            result[i] = Name {
                offset: (agreed.as_ptr() as usize - client.as_ptr() as usize) as i32,
                length: agreed.len() as i32,
            };
        }
    }
    let strict = names(remote.lists[0])
        .any(|n| n == b"kex-strict-s" || n == b"kex-strict-s-v00@openssh.com");
    let discard_guess =
        remote.guess && (0..2).any(|i| names(remote.lists[i]).next() != Some(selected[i]));
    *flags = strict as i32 | (discard_guess as i32) << 1;
    Ok(())
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_negotiate(
    client: *const u8,
    client_len: i32,
    peer: *const u8,
    peer_len: i32,
    result: &mut [Name; 6],
    flags: &mut i32,
) -> i32 {
    if client.is_null()
        || peer.is_null()
        || !(1..=262144).contains(&client_len)
        || !(1..=262144).contains(&peer_len)
    {
        return -1;
    }
    *result = [Name::default(); 6];
    let c = slice::from_raw_parts(client, client_len as usize);
    let p = slice::from_raw_parts(peer, peer_len as usize);
    match choose(c, p, result, flags) {
        Ok(()) => 0,
        Err(status) => status,
    }
}

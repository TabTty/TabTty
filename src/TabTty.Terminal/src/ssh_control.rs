//! Transport controls, extension fields and replies to unsolicited requests.
//! Messages borrow the input only for the duration of the call.
use super::ssh_channel::{number, wire};
use super::{ssh_negotiation::valid_names, ssh_transport::field};
use std::slice;

const AUTHENTICATING: u32 = 1;
const CONNECTED: u32 = 2;
const OPENING: u32 = 3;
const APPROVAL: u32 = 4;
const STARTUP_APPROVAL: u32 = 5;

#[repr(i32)]
#[derive(Debug, PartialEq)]
pub enum Action {
    InvalidChannel = -2,
    Invalid = -1,
    Pass = 0,
    Ignore,
    Message,
    Disconnect,
    Respond,
    Hold,
    StartupClosed,
    Rekey,
    GlobalReply,
    Extension,
    PromptLimit,
    ApprovalLimit,
}

// Matches NativeSshControl.Result. OPEN_FAILURE is the longest response.
#[repr(C)]
#[derive(Default)]
pub struct Result {
    offset: u32,
    length: u32,
    reply: [u8; 17],
}

fn decode(packet: &[u8], phase: u32, result: &mut Result) -> Option<Action> {
    let (&kind, mut rest) = packet.split_first()?;
    // During a changed-key decision, only transport controls and another
    // exchange may bypass the held payloads. A terminal CLOSE cancels startup
    // immediately. On a live channel it follows the data from the same key.
    if matches!(phase, APPROVAL | STARTUP_APPROVAL) && !matches!(kind, 1 | 2 | 4 | 20) {
        if kind == wire::CLOSE {
            match super::ssh_channel::targets_terminal(packet) {
                None => return Some(Action::InvalidChannel),
                Some(true) if phase == STARTUP_APPROVAL => return Some(Action::StartupClosed),
                _ => {}
            }
        }
        return Some(Action::Hold);
    }
    let mut borrow = |body: &[u8]| {
        result.offset = (body.as_ptr() as usize - packet.as_ptr() as usize) as u32;
        result.length = body.len() as u32;
    };
    let action = match kind {
        1 => {
            number(&mut rest)?;
            borrow(field(&mut rest)?);
            field(&mut rest)?;
            Action::Disconnect
        }
        2 => {
            field(&mut rest)?;
            Action::Ignore
        }
        4 => {
            rest = rest.get(1..)?;
            borrow(field(&mut rest)?);
            field(&mut rest)?;
            Action::Message
        }
        7 => return None,
        20 => return Some(Action::Rekey),
        53 if phase == AUTHENTICATING => {
            borrow(field(&mut rest)?);
            field(&mut rest)?;
            Action::Message
        }
        // Request-specific trailing fields are opaque for unsupported requests.
        80 => {
            field(&mut rest)?;
            if *rest.first()? == 0 {
                return Some(Action::Ignore);
            }
            result.reply[0] = 82;
            result.length = 1;
            return Some(Action::Respond);
        }
        // Keepalive is the only global request that the client issues.
        81 | 82 if matches!(phase, CONNECTED | OPENING) => {
            return Some(if phase == CONNECTED && rest.is_empty() {
                Action::GlobalReply
            } else {
                Action::InvalidChannel
            });
        }
        wire::OPEN if matches!(phase, CONNECTED | OPENING) => {
            field(&mut rest)?;
            let sender = number(&mut rest)?;
            number(&mut rest)?;
            number(&mut rest)?;
            result.reply[0] = wire::OPEN_FAILURE;
            result.reply[1..5].copy_from_slice(&sender.to_be_bytes());
            result.reply[8] = 1; // Administratively prohibited, empty description and language.
            result.length = result.reply.len() as u32;
            return Some(Action::Respond);
        }
        _ => return Some(Action::Pass),
    };
    rest.is_empty().then_some(action)
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_control(
    packet: *const u8,
    length: usize,
    phase: u32,
    output: *mut Result,
) -> Action {
    if packet.is_null()
        || output.is_null()
        || length == 0
        || length > u32::MAX as usize
        || phase > STARTUP_APPROVAL
    {
        return Action::Invalid;
    }
    let input = slice::from_raw_parts(packet, length);
    let mut result = Result::default();
    let action = decode(input, phase, &mut result).unwrap_or_else(|| {
        if matches!(phase, CONNECTED | OPENING) && input[0] == wire::OPEN {
            Action::InvalidChannel
        } else {
            Action::Invalid
        }
    });
    output.write(result);
    action
}

// Recognize only the supported user signature algorithms. Unknown names are
// valid, but no peer-controlled string has to survive the current packet.
const SIGNATURES: [&[u8]; 6] = [
    b"rsa-sha2-512",
    b"rsa-sha2-256",
    b"ssh-ed25519",
    b"ecdsa-sha2-nistp256",
    b"ecdsa-sha2-nistp384",
    b"ecdsa-sha2-nistp521",
];

fn extensions(mut rest: &[u8]) -> Option<u32> {
    let count = number(&mut rest)? as usize;
    // Each entry has two lengths and at least one name byte. Store only
    // the two offsets into the bounded packet and sort them in place.
    if count > rest.len() / 9 { return None; }
    let fields = rest;
    let mut names = Vec::new();
    names.try_reserve_exact(count).ok()?;
    let mut allowed = u32::MAX;
    for _ in 0..count {
        let name = field(&mut rest)?;
        let end = fields.len() - rest.len();
        let value = field(&mut rest)?;
        if name.is_empty() || !name.iter().all(u8::is_ascii_graphic) {
            return None;
        }
        names.push(((end - name.len()) as u32, end as u32));
        if name == b"server-sig-algs" {
            if !valid_names(value) {
                return None;
            }
            allowed = 0;
            for name in value.split(|&b| b == b',') {
                if let Some(index) = SIGNATURES.iter().position(|&s| s == name) {
                    allowed |= 1 << index;
                }
            }
        }
    }
    if !rest.is_empty() { return None; }
    let name_at = |&(start, end): &(u32, u32)| &fields[start as usize..end as usize];
    names.sort_unstable_by_key(name_at);
    names.windows(2).all(|pair| name_at(&pair[0]) != name_at(&pair[1])).then_some(allowed)
}

#[repr(C)]
#[derive(Default)]
pub struct Extensions {
    stage: u32,
    signatures: u32,
}

const PROMPT: u32 = 0;
const SERVICE_REPLY: u32 = 1;
const AUTH_REPLY: u32 = 2;
const FIRST: u32 = 0;
const NORMAL: u32 = 1;
const EXPECT_SUCCESS: u32 = 2;
const COMPLETE: u32 = 3;
const HELD_EXTENSION: u32 = 4;

impl Extensions {
    // A prompt may read a packet ahead of the protocol reader. Only consume
    // the initial extension here. A held authentication reply is replayed
    // once the user has approved the host key.
    fn receive(&mut self, packet: &[u8], phase: u32) -> Option<bool> {
        let (&kind, body) = packet.split_first()?;
        if self.stage == FIRST {
            self.signatures = if kind == 7 {
                extensions(body)?
            } else {
                u32::MAX
            };
            self.stage = NORMAL;
            return Some(kind == 7);
        }
        if phase == PROMPT {
            // Check physical adjacency before the prompt can consume IGNORE
            // or a rekey out of the stream of held authentication replies.
            if self.stage == HELD_EXTENSION {
                if kind != 52 {
                    return None;
                }
                self.stage = NORMAL;
            } else if kind == 7 && self.stage == NORMAL {
                self.stage = HELD_EXTENSION;
            }
            return Some(false);
        }
        if self.stage == HELD_EXTENSION && kind == 7 {
            // Approval ended before the next physical read. Revalidate
            // the held extension at its position in the protocol stream.
            self.stage = NORMAL;
        }
        if self.stage == EXPECT_SUCCESS {
            if kind != 52 {
                return None;
            }
            self.stage = COMPLETE;
        }
        if kind != 7 {
            return Some(false);
        }
        if phase != AUTH_REPLY || self.stage != NORMAL {
            return None;
        }
        extensions(body)?;
        self.stage = EXPECT_SUCCESS;
        Some(true)
    }

    fn candidates(&self, key: &[u8]) -> impl Iterator<Item = &'static [u8]> + '_ {
        let rsa = key == b"ssh-rsa";
        let position = SIGNATURES.iter().position(|&s| s == key);
        SIGNATURES
            .iter()
            .enumerate()
            .filter_map(move |(index, &s)| {
                let matches = if rsa {
                    index < 2
                } else {
                    index >= 2 && Some(index) == position
                };
                (matches && self.signatures & (1 << index) != 0).then_some(s)
            })
    }
}

const CONTROL_LIMIT: u32 = 128;

#[repr(C)]
#[derive(Default)]
pub struct ReplyBudget {
    used: u32,
    exhausted: u32,
}

impl ReplyBudget {
    fn admit(&mut self, phase: u32, action: Action, pending: u32) -> Action {
        // Capacity takes precedence when the next rekey would exceed both limits.
        if phase == PROMPT && action == Action::Rekey && tc_ssh_can_queue_approval(pending) == 0 {
            return Action::ApprovalLimit;
        }
        // Held packets are counted when replayed. A final EXT_INFO shares
        // the authentication success slot, but the service extension counts.
        if matches!(action, Action::Hold | Action::StartupClosed)
            || (action == Action::Extension && phase != SERVICE_REPLY)
        {
            return action;
        }
        if self.used >= CONTROL_LIMIT {
            return if phase == PROMPT {
                Action::PromptLimit
            } else {
                Action::Invalid
            };
        }
        self.used += 1;
        self.exhausted = (self.used == CONTROL_LIMIT) as u32;
        action
    }
}

#[no_mangle]
pub extern "C" fn tc_ssh_can_queue_approval(count: u32) -> i32 {
    (count < CONTROL_LIMIT) as i32
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_reply(
    state: &mut Extensions,
    budget: &mut ReplyBudget,
    packet: *const u8,
    length: usize,
    phase: u32,
    control: u32,
    pending: u32,
    result: &mut Result,
) -> Action {
    *result = Result::default();
    if packet.is_null()
        || length == 0
        || length > u32::MAX as usize
        || !matches!(phase, PROMPT | SERVICE_REPLY | AUTH_REPLY)
    {
        return Action::Invalid;
    }
    let packet = slice::from_raw_parts(packet, length);
    let action = match state.receive(packet, phase) {
        Some(true) => Action::Extension,
        Some(false) => decode(packet, control, result).unwrap_or(Action::Invalid),
        None => Action::Invalid,
    };
    budget.admit(phase, action, pending)
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_signature_at(
    state: &Extensions,
    key: *const u8,
    length: usize,
    index: usize,
    output: *mut u8,
    capacity: usize,
) -> i32 {
    if key.is_null() || output.is_null() || length > 64 {
        return -1;
    }
    match state
        .candidates(slice::from_raw_parts(key, length))
        .nth(index)
    {
        Some(name) if name.len() <= capacity => {
            std::ptr::copy_nonoverlapping(name.as_ptr(), output, name.len());
            name.len() as i32
        }
        Some(_) => -1,
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_final_extension_shares_the_authentication_reply_slot() {
        for phase in [SERVICE_REPLY, AUTH_REPLY] {
            let mut budget = ReplyBudget::default();
            for _ in 0..127 {
                assert_eq!(budget.admit(phase, Action::Ignore, 0), Action::Ignore);
            }
            assert_eq!(budget.admit(phase, Action::Extension, 0), Action::Extension);
            assert_eq!(budget.exhausted != 0, phase == SERVICE_REPLY);
            let last = if phase == AUTH_REPLY {
                Action::Pass
            } else {
                Action::Invalid
            };
            assert_eq!(budget.admit(phase, Action::Pass, 0), last);
            assert_eq!(budget.exhausted, 1);
        }
    }

    #[test]
    fn held_payloads_do_not_consume_prompt_control_slots() {
        let mut budget = ReplyBudget::default();
        for _ in 0..128 {
            assert_eq!(budget.admit(PROMPT, Action::Ignore, 0), Action::Ignore);
        }
        assert_eq!(budget.admit(PROMPT, Action::Hold, 0), Action::Hold);
        assert_eq!(budget.admit(PROMPT, Action::Rekey, 0), Action::PromptLimit);
        assert_eq!(
            budget.admit(PROMPT, Action::Rekey, 128),
            Action::ApprovalLimit
        );
        assert_eq!(tc_ssh_can_queue_approval(127), 1);
        assert_eq!(tc_ssh_can_queue_approval(128), 0);
    }

    #[test]
    fn prompt_dispatch_preserves_channel_order() {
        let mut r = Result::default();
        for phase in [APPROVAL, STARTUP_APPROVAL] {
            assert_eq!(decode(&[20], phase, &mut r), Some(Action::Rekey));
            assert_eq!(
                decode(&[2, 0, 0, 0, 0], phase, &mut r),
                Some(Action::Ignore)
            );
            for kind in [7, 52, 53, 80, 81, 82, 90, 94, 95, 96] {
                assert_eq!(decode(&[kind], phase, &mut r), Some(Action::Hold));
            }
            assert_eq!(decode(&[97, 0, 0, 0, 1], phase, &mut r), Some(Action::Hold));
            assert_eq!(
                decode(&[97, 0, 0, 0], phase, &mut r),
                Some(Action::InvalidChannel)
            );
            assert_eq!(
                decode(&[97, 0, 0, 0, 0, 1], phase, &mut r),
                Some(Action::InvalidChannel)
            );
        }
        let close = [97, 0, 0, 0, 0];
        assert_eq!(
            decode(&close, STARTUP_APPROVAL, &mut r),
            Some(Action::StartupClosed)
        );
        assert_eq!(decode(&close, APPROVAL, &mut r), Some(Action::Hold));
    }

    #[test]
    fn global_replies_are_empty_and_require_a_started_channel() {
        let mut r = Result::default();
        for kind in [81, 82] {
            assert_eq!(
                decode(&[kind], OPENING, &mut r),
                Some(Action::InvalidChannel)
            );
            assert_eq!(
                decode(&[kind], CONNECTED, &mut r),
                Some(Action::GlobalReply)
            );
            assert_eq!(
                decode(&[kind, 0], CONNECTED, &mut r),
                Some(Action::InvalidChannel)
            );
        }
    }

    #[test]
    fn unsolicited_requests() {
        let mut r = Result::default();
        let open = b"\x5a\0\0\0\x01x\x12\x34\x56\x78\0\0\0\x01\0\0\0\x01extra";
        for end in 0..18 {
            assert_eq!(decode(&open[..end], CONNECTED, &mut r), None);
        }
        assert_eq!(decode(open, CONNECTED, &mut r), Some(Action::Respond));
        assert_eq!(&r.reply, b"\x5c\x12\x34\x56\x78\0\0\0\x01\0\0\0\0\0\0\0\0");
        assert_eq!(
            decode(b"P\0\0\0\x01x\0", CONNECTED, &mut r),
            Some(Action::Ignore)
        );
        assert_eq!(decode(b"P\0\0\0\x01x", CONNECTED, &mut r), None);
        assert_eq!(
            decode(b"P\0\0\0\x01x\x01", CONNECTED, &mut r),
            Some(Action::Respond)
        );
        assert_eq!(&r.reply[..r.length as usize], &[82]);
    }

    #[test]
    #[ignore = "uses the process allocation counter, run with --test-threads=1"]
    fn many_extensions_fit_within_one_packet_of_scratch() {
        let count = 16_384u32;
        let mut packet = vec![7];
        packet.extend(count.to_be_bytes());
        for n in 0..count {
            packet.extend(5u32.to_be_bytes());
            packet.extend(format!("{n:05}").as_bytes());
            packet.extend(0u32.to_be_bytes());
        }
        let check = |bytes: &[u8]| unsafe {
            tc_ssh_reply(&mut Extensions::default(), &mut ReplyBudget::default(),
                bytes.as_ptr(), bytes.len(), SERVICE_REPLY, AUTHENTICATING, 0, &mut Result::default())
        };
        let scratch = crate::model::recording_work::measure("SSH extension names", || {
            assert_eq!(check(&packet), Action::Extension);
        });
        assert!(scratch <= 256 * 1024);
        let end = packet.len() - 4;
        packet[end - 5..end].copy_from_slice(b"00000");
        assert_eq!(check(&packet), Action::Invalid);
    }

    #[test]
    fn extensions_validate_before_publication() {
        let mut ext = b"\x07\0\0\0\x01\0\0\0\x0fserver-sig-algs\0\0\0\x03a,b".to_vec();
        assert_eq!(extensions(&ext[1..]), Some(0));
        ext[4] = 2;
        ext.extend_from_within(5..);
        assert_eq!(extensions(&ext[1..]), None);
        ext.truncate(31);
        ext[4] = 1;
        ext[30] = b',';
        assert_eq!(extensions(&ext[1..]), None);
    }

    #[test]
    fn approval_cannot_filter_a_packet_between_extension_and_success() {
        let mut state = Extensions::default();
        let ext = b"\x07\0\0\0\0";
        assert_eq!(state.receive(&[6], SERVICE_REPLY), Some(false));
        assert_eq!(state.receive(ext, PROMPT), Some(false));
        assert_eq!(state.receive(b"\x02\0\0\0\0", PROMPT), None);
        assert_eq!(state.receive(&[52], PROMPT), Some(false));
        // Reading the held pair after approval still validates both fields.
        assert_eq!(state.receive(ext, AUTH_REPLY), Some(true));
        assert_eq!(state.receive(&[52], AUTH_REPLY), Some(false));
    }

    #[test]
    fn extension_order_and_user_signatures() {
        let mut state = Extensions::default();
        let ext = b"\x07\0\0\0\x01\0\0\0\x0fserver-sig-algs\0\0\0\x0crsa-sha2-256";
        assert_eq!(state.receive(ext, PROMPT), Some(true));
        assert_eq!(
            state.candidates(b"ssh-rsa").collect::<Vec<_>>(),
            vec![b"rsa-sha2-256"]
        );
        assert_eq!(state.candidates(b"ssh-ed25519").count(), 0);
        assert_eq!(state.receive(ext, SERVICE_REPLY), None);
        assert_eq!(state.receive(ext, PROMPT), Some(false));
        assert_eq!(state.receive(ext, AUTH_REPLY), Some(true));
        assert_eq!(state.receive(&[2], AUTH_REPLY), None);
        assert_eq!(state.receive(&[52], AUTH_REPLY), Some(false));
        assert_eq!(state.receive(ext, AUTH_REPLY), None);
        let mut state = Extensions::default();
        assert_eq!(state.receive(&[6], SERVICE_REPLY), Some(false));
        assert_eq!(state.candidates(b"ssh-rsa").count(), 2);
        assert_eq!(state.candidates(b"ssh-ed25519").count(), 1);
    }

    #[test]
    fn transport_messages_are_exact() {
        let mut r = Result::default();
        let banner = b"5\0\0\0\x02hi\0\0\0\0";
        assert_eq!(decode(banner, CONNECTED, &mut r), Some(Action::Pass));
        assert_eq!(
            decode(banner, AUTHENTICATING, &mut r),
            Some(Action::Message)
        );
        assert_eq!((r.offset, r.length), (5, 2));
        assert_eq!(decode(b"\x02\0\0\0\0a", CONNECTED, &mut r), None);
        assert_eq!(
            decode(b"\x04\0\0\0\0\0\0\0\0\0", CONNECTED, &mut r),
            Some(Action::Message)
        );
        assert_eq!(
            decode(b"\x01\0\0\0\x01\0\0\0\0\0\0\0\0", CONNECTED, &mut r),
            Some(Action::Disconnect)
        );
    }
}

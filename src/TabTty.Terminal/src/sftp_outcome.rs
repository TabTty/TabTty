//! Interpret the settled SSH send cursor together with the ordered reply.
//! A packet failure cannot disprove a reply already accepted by the channel.
use super::session_order::PacketProgress;

const MUTATION: u32 = 1;
const FAILED: u32 = 2;
const REPLY: u32 = 4;
const DRAINED: u32 = 8;

const UNISSUED: i32 = 0;
const WAIT: i32 = 1;
const DRAIN: i32 = 2;
const RESOLVED: i32 = 3;
const CLOSE: i32 = 4;
const UNKNOWN: i32 = 5;

#[no_mangle]
pub extern "C" fn tc_sftp_outcome(send: i32, flags: u32) -> i32 {
    // The transfer writer settles each cursor exactly once before calling.
    // An uncertain non-final packet or interrupted prefix cannot form a request.
    let failed = match send {
        PacketProgress::RESUME => return UNISSUED,
        PacketProgress::COMPLETE => flags & FAILED != 0,
        PacketProgress::FINAL_UNCERTAIN => true,
        _ => return CLOSE,
    };
    if failed && flags & DRAINED == 0 {
        DRAIN
    } else if flags & REPLY != 0 {
        RESOLVED
    } else if !failed {
        WAIT
    } else if flags & MUTATION != 0 {
        UNKNOWN
    } else {
        CLOSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_final_write_drains_accepted_replies_before_a_mutation_becomes_unknown() {
        // A cancelled prefix cannot be completed with a second request.
        assert_eq!(tc_sftp_outcome(0, MUTATION | FAILED), UNISSUED);
        assert_eq!(tc_sftp_outcome(4, MUTATION | FAILED), CLOSE);
        assert_eq!(tc_sftp_outcome(2, MUTATION | FAILED), CLOSE);
        assert_eq!(tc_sftp_outcome(1, MUTATION), WAIT);
        for send in [1, 3] {
            let flags = FAILED | MUTATION;
            assert_eq!(tc_sftp_outcome(send, flags), DRAIN);
            assert_eq!(tc_sftp_outcome(send, flags | DRAINED | REPLY), RESOLVED);
            assert_eq!(tc_sftp_outcome(send, flags | DRAINED), UNKNOWN);
            assert_eq!(tc_sftp_outcome(send, FAILED | DRAINED), CLOSE);
        }
        assert_eq!(tc_sftp_outcome(1, MUTATION | REPLY), RESOLVED);
    }
}

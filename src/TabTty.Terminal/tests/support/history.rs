use super::Handle;
use std::{mem::MaybeUninit, ptr, slice};
use tabtty_terminal::{tc_history_prepare, tc_history_read, HistoryPageView, HistoryPoint, HistoryRange};

#[derive(Debug, PartialEq)]
pub(super) struct Fragment {
    pub(super) text: String,
    pub(super) at: HistoryPoint,
    pub(super) stored: i64,
}

pub(super) struct Page {
    pub(super) view: HistoryPageView,
    pub(super) fragments: Vec<Fragment>,
}

impl Handle {
    pub(super) fn page(
        &self,
        range: Option<&HistoryRange>,
        start: Option<&HistoryPoint>,
        bytes: u32,
        budget: u32,
    ) -> Result<Page, i32> {
        let mut out = [const { MaybeUninit::uninit() }; 128];
        let mut view = HistoryPageView::default();
        unsafe {
            let status = tc_history_read(
                self.0,
                range.map_or(ptr::null(), ptr::from_ref),
                start.map_or(ptr::null(), ptr::from_ref),
                out.len() as u32,
                bytes,
                budget,
                out.as_mut_ptr(),
                &mut view,
            );
            if status != 0 {
                return Err(status);
            }
            let fragments = out[..view.count as usize]
                .iter()
                .map(|slot| {
                    let f = slot.assume_init_ref();
                    let text = slice::from_raw_parts(f.text, f.length as usize);
                    Fragment {
                        text: String::from_utf16(text).unwrap(),
                        at: f.position,
                        stored: f.cluster_offset,
                    }
                })
                .collect();
            Ok(Page { view, fragments })
        }
    }

    pub(super) fn history(&self) -> Page {
        let mut count = 0;
        assert_eq!(
            unsafe { tc_history_prepare(self.0, 31, 37, 1, &mut count) },
            0
        );
        self.page(None, None, 262144, 384 * 1024).unwrap()
    }
}

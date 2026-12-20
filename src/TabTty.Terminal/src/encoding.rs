// Resolve a profile once, before making either remote receiver. UTF-8 uses
// the built-in decoder and has no legacy provider or converter workspace.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LegacyEncoding {
    Windows(u32),
    #[cfg(windows)]
    Icu(IcuEncoding),
}

impl LegacyEncoding {
    pub(crate) fn for_profile(page: u32) -> Result<Option<Self>, i32> {
        if page == 0 {
            return Ok(None);
        }
        #[cfg(windows)]
        return Self::select(page).map(Some);
        #[cfg(not(windows))]
        Err(1)
    }

    pub(crate) fn select(page: u32) -> Result<Self, i32> {
        match page {
            437 | 737 | 775 | 850 | 852 | 855 | 857 | 860..=866 | 869 | 874 | 932 | 936
            | 949 | 950 | 1250..=1258 | 20866 | 28591..=28599 | 28603 | 28605 => Ok(Self::Windows(page)),
            #[cfg(windows)]
            51932 => Ok(Self::Icu(IcuEncoding::EucJp)),
            #[cfg(windows)]
            50220 => Ok(Self::Icu(IcuEncoding::Jis)),
            #[cfg(windows)]
            28600 => Ok(Self::Icu(IcuEncoding::Iso8859_10)),
            #[cfg(windows)]
            28601 => Ok(Self::Icu(IcuEncoding::Iso8859_11)),
            #[cfg(windows)]
            28604 => Ok(Self::Icu(IcuEncoding::Iso8859_14)),
            _ => Err(1),
        }
    }

    pub(crate) fn workspace_bytes(self) -> u64 {
        match self {
            Self::Windows(_) => 0,
            // Both source converters and one preview clone can coexist.
            #[cfg(windows)]
            Self::Icu(IcuEncoding::Jis) => 32 * 1024,
            #[cfg(windows)]
            Self::Icu(_) => 16 * 1024,
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IcuEncoding {
    EucJp,
    Jis,
    Iso8859_10,
    Iso8859_11,
    Iso8859_14,
}

#[cfg(windows)]
impl IcuEncoding {
    pub(crate) fn name(self, shift_kana: bool) -> &'static [u8] {
        match self {
            Self::EucJp => b"euc-jp-2007\0",
            Self::Jis if shift_kana => b"ISO_2022,locale=ja,version=3\0",
            Self::Jis => b"ISO_2022,locale=ja,version=4\0",
            Self::Iso8859_10 => b"iso-8859-10\0",
            Self::Iso8859_11 => b"iso-8859-11\0",
            Self::Iso8859_14 => b"iso-8859-14\0",
        }
    }

    pub(crate) fn accepts_unit(self, bytes: &[u8]) -> bool {
        self != Self::EucJp || matches!(
            bytes,
            [0..=0x7f] | [0x8e, 0xa1..=0xdf] | [0xa1..=0xfe, 0xa1..=0xfe]
        )
    }
}

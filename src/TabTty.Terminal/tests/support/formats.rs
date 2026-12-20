// Independent values from the recording ABI. Only TERMINAL is a feed flag.
pub const TERMINAL: u32 = 1;
pub const TEXT: u32 = 2;
pub const RAW: u32 = 8;
pub const ALL_FORMATS: u32 = TERMINAL | TEXT | RAW;
pub const RECORDING_MASKS: [u32; 8] = [
    0, TERMINAL, TEXT, TERMINAL | TEXT, RAW, RAW | TERMINAL, RAW | TEXT, ALL_FORMATS,
];

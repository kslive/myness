//! Hardware keys common to the Myness worker and the macOS fullscreen view.
pub fn key_code(v: u64) -> Option<u16> {
    Some(match v {
        8 => 51,
        9 => 48,
        13 => 36,
        27 => 53,
        32 => 49,
        16 | 160 => 56,
        17 | 162 => 59,
        18 | 164 => 58,
        161 => 60,
        163 => 62,
        165 => 61,
        91 => 55,
        92 => 54,
        33 => 116,
        34 => 121,
        35 => 119,
        36 => 115,
        37 => 123,
        38 => 126,
        39 => 124,
        40 => 125,
        45 => 114,
        46 => 117,
        48..=57 => [29, 18, 19, 20, 21, 23, 22, 26, 28, 25][v as usize - 48],
        65..=90 => [
            0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7,
            16, 6,
        ][v as usize - 65],
        96..=105 => [82, 83, 84, 85, 86, 87, 88, 89, 91, 92][v as usize - 96],
        106 => 67,
        107 => 69,
        109 => 78,
        110 => 65,
        111 => 75,
        112..=123 => [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111][v as usize - 112],
        186 => 41,
        187 => 24,
        188 => 43,
        189 => 27,
        190 => 47,
        191 => 44,
        192 => 50,
        219 => 33,
        220 => 42,
        221 => 30,
        222 => 39,
        _ => return None,
    })
}

pub fn panel_code(code: u16) -> Option<u64> {
    (1..=254).find(|&v| key_code(v) == Some(code))
}
#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() {
        for n in 0..=254 {
            if let Some(key) = super::key_code(n) {
                assert_eq!(super::panel_code(key).and_then(super::key_code), Some(key));
            }
        }
    }
}

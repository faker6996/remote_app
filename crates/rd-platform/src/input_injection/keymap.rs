//! Physical key mapping.
//!
//! `KeyCode` carries a Linux evdev code (`KEY_*` in `input-event-codes.h`), which names a key by its
//! position and not by the character it types. Each host translates it to its own code here.
//! Keys without an equivalent give `None` and are ignored.
//!
//! Compiled on every platform so that all tables are tested everywhere.
#![allow(dead_code)]

/// X11 keycodes are evdev codes shifted by 8, and limited to 8..=255.
pub fn to_x11(key: u32) -> Option<u8> {
    match key {
        1..=247 => Some(key as u8 + 8),
        _ => None,
    }
}

/// How to press a key with `SendInput`: by scan code, or by virtual key when `vk` is not 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsKey {
    pub vk: u16,
    pub scan: u16,
    pub extended: bool,
}

pub fn to_windows(key: u32) -> Option<WindowsKey> {
    let scan = |scan| Some(WindowsKey { vk: 0, scan, extended: false });
    let extended = |scan| Some(WindowsKey { vk: 0, scan, extended: true });
    match key {
        // These have irregular scan codes, so press them by virtual key
        69 => Some(WindowsKey { vk: 0x90, scan: 0x45, extended: true }), // NumLock
        99 => Some(WindowsKey { vk: 0x2C, scan: 0x37, extended: true }), // PrintScreen
        119 => Some(WindowsKey { vk: 0x13, scan: 0x45, extended: false }), // Pause
        // evdev reuses the PC scan codes for the main block, F1-F12 and the numpad
        1..=83 | 86..=88 => scan(key as u16),
        89 => scan(0x73),      // IntlRo
        117 => scan(0x59),     // NumpadEqual
        121 => scan(0x7E),     // NumpadComma
        124 => scan(0x7D),     // IntlYen
        96 => extended(0x1C),  // NumpadEnter
        97 => extended(0x1D),  // ControlRight
        98 => extended(0x35),  // NumpadDivide
        100 => extended(0x38), // AltRight
        102 => extended(0x47), // Home
        103 => extended(0x48), // ArrowUp
        104 => extended(0x49), // PageUp
        105 => extended(0x4B), // ArrowLeft
        106 => extended(0x4D), // ArrowRight
        107 => extended(0x4F), // End
        108 => extended(0x50), // ArrowDown
        109 => extended(0x51), // PageDown
        110 => extended(0x52), // Insert
        111 => extended(0x53), // Delete
        125 => extended(0x5B), // MetaLeft
        126 => extended(0x5C), // MetaRight
        127 => extended(0x5D), // ContextMenu
        _ => None,
    }
}

/// macOS virtual key codes (`kVK_*` in Carbon's `Events.h`).
pub fn to_macos(key: u32) -> Option<u16> {
    Some(match key {
        1 => 53, // Escape
        2 => 18,
        3 => 19,
        4 => 20,
        5 => 21,
        6 => 23, // 1-5
        7 => 22,
        8 => 26,
        9 => 28,
        10 => 25,
        11 => 29, // 6-0
        12 => 27,
        13 => 24,
        14 => 51,
        15 => 48, // - = Backspace Tab
        16 => 12,
        17 => 13,
        18 => 14,
        19 => 15,
        20 => 17, // QWERT
        21 => 16,
        22 => 32,
        23 => 34,
        24 => 31,
        25 => 35, // YUIOP
        26 => 33,
        27 => 30,
        28 => 36,
        29 => 59, // [ ] Enter ControlLeft
        30 => 0,
        31 => 1,
        32 => 2,
        33 => 3,
        34 => 5, // ASDFG
        35 => 4,
        36 => 38,
        37 => 40,
        38 => 37, // HJKL
        39 => 41,
        40 => 39,
        41 => 50,
        42 => 56,
        43 => 42, // ; ' ` ShiftLeft \
        44 => 6,
        45 => 7,
        46 => 8,
        47 => 9,
        48 => 11,
        49 => 45,
        50 => 46, // ZXCVBNM
        51 => 43,
        52 => 47,
        53 => 44,
        54 => 60, // , . / ShiftRight
        55 => 67,
        56 => 58,
        57 => 49,
        58 => 57, // Numpad* AltLeft Space CapsLock
        59 => 122,
        60 => 120,
        61 => 99,
        62 => 118,
        63 => 96, // F1-F5
        64 => 97,
        65 => 98,
        66 => 100,
        67 => 101,
        68 => 109, // F6-F10
        87 => 103,
        88 => 111, // F11 F12
        69 => 71,
        70 => 107, // NumLock=Clear ScrollLock=F14
        71 => 89,
        72 => 91,
        73 => 92,
        74 => 78, // Numpad 7 8 9 -
        75 => 86,
        76 => 87,
        77 => 88,
        78 => 69, // Numpad 4 5 6 +
        79 => 83,
        80 => 84,
        81 => 85,
        82 => 82,
        83 => 65, // Numpad 1 2 3 0 .
        96 => 76,
        98 => 75,
        117 => 81,
        121 => 95, // Numpad Enter / = ,
        86 => 10,
        89 => 94,
        124 => 93, // IntlBackslash IntlRo IntlYen
        97 => 62,
        100 => 61,
        125 => 55,
        126 => 54,
        127 => 110, // right modifiers, Meta, ContextMenu
        99 => 105,
        119 => 113,
        110 => 114, // PrintScreen=F13 Pause=F15 Insert=Help
        102 => 115,
        107 => 119,
        104 => 116,
        109 => 121,
        111 => 117, // Home End PageUp PageDown Delete
        103 => 126,
        105 => 123,
        106 => 124,
        108 => 125, // arrows
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every key the viewer sends (see `KEY_CODES` in rd-desktop/src/remoteInput.ts)
    fn viewer_keys() -> impl Iterator<Item = u32> {
        (1..=83).chain(86..=89).chain(96..=100).chain(102..=111).chain([117, 119, 121]).chain(124..=127)
    }

    #[test]
    fn viewer_keys_map_to_distinct_keys_everywhere() {
        let count = viewer_keys().count();
        assert_eq!(viewer_keys().map(|k| to_x11(k).unwrap()).collect::<HashSet<_>>().len(), count);
        assert_eq!(viewer_keys().map(|k| to_macos(k).unwrap()).collect::<HashSet<_>>().len(), count);
        let windows: HashSet<_> =
            viewer_keys().map(|k| to_windows(k).unwrap()).map(|k| (k.vk, k.scan, k.extended)).collect();
        assert_eq!(windows.len(), count);
    }

    #[test]
    fn known_keys() {
        let scan = |scan, extended| Some(WindowsKey { vk: 0, scan, extended });
        // (evdev, X11, Windows, macOS)
        for (key, x11, windows, macos) in [
            (30, 38, scan(0x1E, false), 0),    // A
            (57, 65, scan(0x39, false), 49),   // Space
            (63, 71, scan(0x3F, false), 96),   // F5
            (87, 95, scan(0x57, false), 103),  // F11
            (83, 91, scan(0x53, false), 65),   // NumpadDecimal
            (111, 119, scan(0x53, true), 117), // Delete
            (97, 105, scan(0x1D, true), 62),   // ControlRight
        ] {
            assert_eq!(to_x11(key), Some(x11));
            assert_eq!(to_windows(key), windows);
            assert_eq!(to_macos(key), Some(macos));
        }
    }

    #[test]
    fn unknown_keys_are_ignored() {
        for key in [0, 248, 255, 256 + 30, u32::MAX] {
            assert_eq!(to_x11(key), None);
            assert_eq!(to_windows(key), None);
            assert_eq!(to_macos(key), None);
        }
    }
}

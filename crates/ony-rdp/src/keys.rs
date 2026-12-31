// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Mac keys to what a Windows server reads, ported from mRemoteNXT's `RDPView.swift`
//! (`handleKey`, `flagsChanged`, the kVK tables and `KeyboardLayoutID`).
//!
//! Plain typing goes out as characters, so any Mac layout types what it shows, unless the
//! server has been told a Windows layout that matches the Mac's exactly; then it goes out as
//! key positions, which console programs such as PowerShell need. Shortcuts always go out
//! as positions: Windows reads a character event as text and ignores the modifiers held
//! with it, so Ctrl plus the character c would type a c. Command stands in for Ctrl.
//!
//! A layout can also be chosen, in Settings or for a connection (`LayoutChoice`); it is
//! announced as it is, and typing goes out as characters unless it is the Mac's own layout.
//! A character is not typed through another layout's own keys (mRemoteNXT's
//! `WindowsLayouts.swift`); it goes out as the character.

use std::collections::HashSet;

/// Keys the engine sends by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Space,
    Up,
    Down,
    Left,
    Right,
    Delete,
    Shift,
    Control,
    Alt,
    Command,
}

/// One thing to send to the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Special(SpecialKey, bool),
    Scancode { code: u8, extended: bool, down: bool },
    Unicode(u16, bool),
}

/// Which Command key stands in for Ctrl; the other stays the Mac's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommandAsCtrl {
    #[default]
    Both,
    Left,
    Right,
}

impl CommandAsCtrl {
    pub fn from_pref(value: &str) -> CommandAsCtrl {
        match value {
            "left" => CommandAsCtrl::Left,
            "right" => CommandAsCtrl::Right,
            _ => CommandAsCtrl::Both,
        }
    }
}

/// The Mac's modifier keys, with the two Command keys told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub control: bool,
    pub shift: bool,
    pub option: bool,
    pub command: bool,
    pub left_command: bool,
    pub right_command: bool,
}

impl Modifiers {
    /// From `NSEvent.modifierFlags`, device bits included (NX_DEVICELCMDKEYMASK 0x08,
    /// NX_DEVICERCMDKEYMASK 0x10).
    pub fn from_ns_flags(raw: u64) -> Modifiers {
        Modifiers {
            shift: raw & (1 << 17) != 0,
            control: raw & (1 << 18) != 0,
            option: raw & (1 << 19) != 0,
            command: raw & (1 << 20) != 0,
            left_command: raw & 0x08 != 0,
            right_command: raw & 0x10 != 0,
        }
    }
}

/// How keys are sent, from Settings and the session.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeySettings {
    /// Off: Option only types what the Mac layout puts on it, and never reaches the server as Alt.
    pub option_sends_alt: bool,
    pub command_as_ctrl: CommandAsCtrl,
    /// A Windows layout that matches the Mac's on both levels was announced: type by position.
    pub layout_exact: bool,
    /// The keyboard has the ISO shape (the extra key left of Z).
    pub iso: bool,
}

/// One key event from the Mac: its virtual key code and what it types.
#[derive(Clone, Debug, Default)]
pub struct MacKey {
    pub code: u16,
    pub down: bool,
    pub modifiers: Modifiers,
    /// `characters`: what the layout types, Option included. Empty for a dead key.
    pub characters: String,
    /// `charactersIgnoringModifiers`.
    pub characters_ignoring: String,
}

/// One key event from a toolkit that names the key rather than numbering it, which is what
/// GPUI gives off macOS: the name, the modifiers held, and what the key types.
#[derive(Clone, Debug, Default)]
pub struct NamedKey {
    /// GPUI's name for the key: "a", "5", "tab", "f7", ",". Lowercase.
    pub name: String,
    pub down: bool,
    pub modifiers: Modifiers,
    /// What the layout types with it (GPUI's `key_char`); empty for a key that types nothing.
    pub text: String,
}

/// The modifiers as the server last heard them, and keys whose release must be swallowed.
#[derive(Default, Debug)]
pub struct KeyState {
    sent_ctrl: bool,
    sent_shift: bool,
    sent_alt: bool,
    tapped: HashSet<u16>,
}

const KVK_DELETE: u16 = 51;

impl KeyState {
    fn redirected_command(m: Modifiers, s: &KeySettings) -> bool {
        m.command
            && match s.command_as_ctrl {
                CommandAsCtrl::Both => true,
                CommandAsCtrl::Left => m.left_command,
                CommandAsCtrl::Right => m.right_command,
            }
    }

    /// The Mac's modifiers changed (`flagsChanged`).
    pub fn modifiers_changed(&mut self, m: Modifiers, s: &KeySettings) -> Vec<Action> {
        let mut out = Vec::new();
        let ctrl = m.control || Self::redirected_command(m, s);
        if ctrl != self.sent_ctrl {
            out.push(Action::Special(SpecialKey::Control, ctrl));
            self.sent_ctrl = ctrl;
        }
        if m.shift != self.sent_shift {
            out.push(Action::Special(SpecialKey::Shift, m.shift));
            self.sent_shift = m.shift;
        }
        let alt = m.option && s.option_sends_alt;
        if alt != self.sent_alt {
            out.push(Action::Special(SpecialKey::Alt, alt));
            self.sent_alt = alt;
        }
        out
    }

    /// Lets go of every modifier the server holds: the session lost the keyboard.
    pub fn release_all(&mut self) -> Vec<Action> {
        let m = Modifiers::default();
        self.tapped.clear();
        self.modifiers_changed(m, &KeySettings::default())
    }

    /// A key went down or up (`handleKey`).
    pub fn key(&mut self, e: &MacKey, s: &KeySettings) -> Vec<Action> {
        let mut out = Vec::new();
        let m = e.modifiers;
        let redirected = Self::redirected_command(m, s);
        // A Command key that does not stand in for Ctrl belongs to the Mac.
        if m.command && !redirected {
            return out;
        }
        let ctrl_held = m.control || redirected;
        // Ctrl+Option+Delete is the Mac spelling of Ctrl+Alt+Del.
        if e.code == KVK_DELETE && ctrl_held && m.option {
            if e.down {
                if !self.sent_alt {
                    out.push(Action::Special(SpecialKey::Alt, true));
                }
                out.push(Action::Special(SpecialKey::Delete, true));
                out.push(Action::Special(SpecialKey::Delete, false));
                if !self.sent_alt {
                    out.push(Action::Special(SpecialKey::Alt, false));
                }
            }
            return out;
        }
        if let Some(special) = special_key(e.code) {
            out.push(Action::Special(special, e.down));
            return out;
        }
        if let Some((code, extended)) = extra_key(e.code) {
            out.push(Action::Scancode { code, extended, down: e.down });
            return out;
        }
        // Shortcuts go out as positions.
        if ctrl_held {
            if let Some(code) = scancode(e.code, s.iso) {
                out.push(Action::Scancode { code, extended: false, down: e.down });
                return out;
            }
        }
        let option_composes = m.option && e.characters != e.characters_ignoring;
        if !e.down && self.tapped.remove(&e.code) {
            return out;
        }
        if s.layout_exact && !option_composes {
            if let Some(code) = scancode(e.code, s.iso) {
                out.push(Action::Scancode { code, extended: false, down: e.down });
                return out;
            }
        }
        // The character the layout produces, Option included. None: a dead key, whose
        // character comes with the next press.
        let Some(ch) = e.characters.chars().next() else { return out };
        // Alt is down on the server for Option; a composed character would arrive as an
        // accelerator. Let go of it for the character.
        if e.down && self.sent_alt && option_composes {
            out.push(Action::Special(SpecialKey::Alt, false));
            self.sent_alt = false;
        }
        let mut units = [0u16; 2];
        for unit in ch.encode_utf16(&mut units).iter() {
            out.push(Action::Unicode(*unit, e.down));
        }
        out
    }

    /// A key went down or up, named rather than numbered: [`key`](Self::key) where the
    /// toolkit reports no virtual key code (GPUI, so Linux).
    ///
    /// The rules are the same. Typing goes out as characters, so every layout types what it
    /// shows; the keys outside the typing block, and anything held with Ctrl or Alt, go out
    /// as positions, which is how Windows reads an accelerator.
    ///
    /// The position a name stands for is the one it has on a US keyboard, because GPUI
    /// carries no hardware key code (checked in gpui-pre 0.3.16; the development plan's
    /// risk 3 is the patch that would add it). On another Latin layout a shortcut therefore
    /// reaches the server as the key of the same character rather than of the same place:
    /// Ctrl+A typed on AZERTY arrives as the server's Ctrl+A, not Ctrl+Q. Typing is exact
    /// on every layout either way.
    pub fn named_key(&mut self, e: &NamedKey, s: &KeySettings) -> Vec<Action> {
        let mut out = Vec::new();
        let m = e.modifiers;
        let alt_held = m.option && s.option_sends_alt;
        // Ctrl+Alt+Del, which a PC keyboard types as it stands.
        if e.name == "delete" && m.control && m.option {
            if e.down {
                if !self.sent_alt {
                    out.push(Action::Special(SpecialKey::Alt, true));
                }
                out.push(Action::Special(SpecialKey::Delete, true));
                out.push(Action::Special(SpecialKey::Delete, false));
                if !self.sent_alt {
                    out.push(Action::Special(SpecialKey::Alt, false));
                }
            }
            return out;
        }
        if let Some(special) = special_by_name(&e.name) {
            out.push(Action::Special(special, e.down));
            return out;
        }
        if let Some((code, extended)) = extra_by_name(&e.name) {
            out.push(Action::Scancode { code, extended, down: e.down });
            return out;
        }
        // A shortcut, an accelerator, or a layout the server was told about: by position.
        if m.control || alt_held || s.layout_exact {
            if let Some(code) = scancode_by_name(&e.name) {
                out.push(Action::Scancode { code, extended: false, down: e.down });
                return out;
            }
        }
        // Otherwise the character the layout types.
        let Some(ch) = e.text.chars().next() else { return out };
        let mut units = [0u16; 2];
        for unit in ch.encode_utf16(&mut units).iter() {
            out.push(Action::Unicode(*unit, e.down));
        }
        out
    }
}

/// macOS virtual key code to PC set-1 scancode for the main typing block, by position.
pub fn scancode(code: u16, iso: bool) -> Option<u8> {
    Some(match code {
        0 => 0x1E,
        11 => 0x30,
        8 => 0x2E,
        2 => 0x20,
        14 => 0x12,
        3 => 0x21,
        5 => 0x22,
        4 => 0x23,
        34 => 0x17,
        38 => 0x24,
        40 => 0x25,
        37 => 0x26,
        46 => 0x32,
        45 => 0x31,
        31 => 0x18,
        35 => 0x19,
        12 => 0x10,
        15 => 0x13,
        1 => 0x1F,
        17 => 0x14,
        32 => 0x16,
        9 => 0x2F,
        13 => 0x11,
        7 => 0x2D,
        16 => 0x15,
        6 => 0x2C,
        29 => 0x0B,
        18 => 0x02,
        19 => 0x03,
        20 => 0x04,
        21 => 0x05,
        23 => 0x06,
        22 => 0x07,
        26 => 0x08,
        28 => 0x09,
        25 => 0x0A,
        27 => 0x0C,
        24 => 0x0D,
        33 => 0x1A,
        30 => 0x1B,
        42 => 0x2B,
        41 => 0x27,
        39 => 0x28,
        // kVK_ANSI_Grave: on an ISO keyboard the extra key left of Z (the PC's 102nd key).
        50 => {
            if iso {
                0x56
            } else {
                0x29
            }
        }
        // kVK_ISO_Section: the key left of 1 on an ISO keyboard.
        10 => 0x29,
        43 => 0x33,
        47 => 0x34,
        44 => 0x35,
        _ => return None,
    })
}

/// Keys the engine sends by name.
pub fn special_key(code: u16) -> Option<SpecialKey> {
    Some(match code {
        36 | 76 => SpecialKey::Enter,
        51 => SpecialKey::Backspace,
        117 => SpecialKey::Delete,
        48 => SpecialKey::Tab,
        53 => SpecialKey::Escape,
        49 => SpecialKey::Space,
        126 => SpecialKey::Up,
        125 => SpecialKey::Down,
        123 => SpecialKey::Left,
        124 => SpecialKey::Right,
        _ => return None,
    })
}

/// Keys mRemoteNXT left out: function keys and the navigation block, as set-1 scancodes
/// (extended where Windows marks them so). Ony: added.
pub fn extra_key(code: u16) -> Option<(u8, bool)> {
    Some(match code {
        122 => (0x3B, false), // F1
        120 => (0x3C, false),
        99 => (0x3D, false),
        118 => (0x3E, false),
        96 => (0x3F, false),
        97 => (0x40, false),
        98 => (0x41, false),
        100 => (0x42, false),
        101 => (0x43, false),
        109 => (0x44, false), // F10
        103 => (0x57, false), // F11
        111 => (0x58, false), // F12
        115 => (0x47, true),  // Home
        119 => (0x4F, true),  // End
        116 => (0x49, true),  // Page Up
        121 => (0x51, true),  // Page Down
        114 => (0x52, true),  // Help, where PC keyboards have Insert
        _ => return None,
    })
}

/// A key's name to the [`SpecialKey`] the engine sends it as. The names are GPUI's.
/// Ony: added for the platforms that name their keys.
pub fn special_by_name(name: &str) -> Option<SpecialKey> {
    Some(match name {
        "enter" => SpecialKey::Enter,
        "backspace" => SpecialKey::Backspace,
        "delete" => SpecialKey::Delete,
        "tab" => SpecialKey::Tab,
        "escape" => SpecialKey::Escape,
        "space" => SpecialKey::Space,
        "up" => SpecialKey::Up,
        "down" => SpecialKey::Down,
        "left" => SpecialKey::Left,
        "right" => SpecialKey::Right,
        _ => return None,
    })
}

/// A key's name to the set-1 scancode of the function and navigation keys, extended where
/// Windows marks them so, as [`extra_key`] has them. Ony: added.
pub fn extra_by_name(name: &str) -> Option<(u8, bool)> {
    let function = |n: u8| match n {
        1..=10 => Some((0x3A + n, false)),
        11 => Some((0x57, false)),
        12 => Some((0x58, false)),
        _ => None,
    };
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return function(number);
    }
    Some(match name {
        "home" => (0x47, true),
        "end" => (0x4F, true),
        "pageup" => (0x49, true),
        "pagedown" => (0x51, true),
        "insert" => (0x52, true),
        _ => return None,
    })
}

/// A key's name to the set-1 scancode of the place that name has on a US keyboard, the same
/// codes [`scancode`] gives for the Mac's key positions. Ony: added.
pub fn scancode_by_name(name: &str) -> Option<u8> {
    let mut characters = name.chars();
    let single = match (characters.next(), characters.next()) {
        (Some(c), None) => c,
        _ => return None,
    };
    Some(match single {
        'a' => 0x1E,
        'b' => 0x30,
        'c' => 0x2E,
        'd' => 0x20,
        'e' => 0x12,
        'f' => 0x21,
        'g' => 0x22,
        'h' => 0x23,
        'i' => 0x17,
        'j' => 0x24,
        'k' => 0x25,
        'l' => 0x26,
        'm' => 0x32,
        'n' => 0x31,
        'o' => 0x18,
        'p' => 0x19,
        'q' => 0x10,
        'r' => 0x13,
        's' => 0x1F,
        't' => 0x14,
        'u' => 0x16,
        'v' => 0x2F,
        'w' => 0x11,
        'x' => 0x2D,
        'y' => 0x15,
        'z' => 0x2C,
        '1' => 0x02,
        '2' => 0x03,
        '3' => 0x04,
        '4' => 0x05,
        '5' => 0x06,
        '6' => 0x07,
        '7' => 0x08,
        '8' => 0x09,
        '9' => 0x0A,
        '0' => 0x0B,
        '-' => 0x0C,
        '=' => 0x0D,
        '[' => 0x1A,
        ']' => 0x1B,
        '\\' => 0x2B,
        ';' => 0x27,
        '\'' => 0x28,
        '`' => 0x29,
        ',' => 0x33,
        '.' => 0x34,
        '/' => 0x35,
        _ => return None,
    })
}

/// How well a Windows layout matches the Mac's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// Every key of the base and Shift levels agrees.
    Exact,
    /// Letters and digits agree, some punctuation does not.
    Closest,
}

/// The Windows layout (KLID) for a macOS input source id (`com.apple.keylayout.<name>`),
/// as mRemoteNXT checked them. None: none close enough; typing goes out as characters.
pub fn klid_for_input_source(id: &str) -> Option<(u32, Match)> {
    use Match::*;
    let name = id.strip_prefix("com.apple.keylayout.")?;
    Some(match name {
        "US" | "ABC" | "USExtended" | "Australian" | "Canadian" | "Dutch" | "Brazilian" => (0x0000_0409, Exact),
        "ABC-India" => (0x0000_0409, Closest),
        "USInternational-PC" | "Brazilian-Pro" => (0x0002_0409, Exact),
        "Dvorak" | "DVORAK-QWERTYCMD" => (0x0001_0409, Exact),
        "Dvorak-Left" => (0x0003_0409, Exact),
        "Dvorak-Right" => (0x0004_0409, Exact),
        "Maori" => (0x0000_0481, Exact),
        "NewZealand" => (0x0000_0481, Closest),
        "Maltese" => (0x0000_043A, Closest),
        "British-PC" => (0x0000_0809, Exact),
        "British" => (0x0000_0809, Closest),
        "Irish" | "IrishExtended" => (0x0000_1809, Closest),
        "Welsh" => (0x0000_0452, Closest),
        "Canadian-CSA" => (0x0001_1009, Exact),
        "CanadianFrench-PC" => (0x0000_1009, Closest),
        "German" | "German-DIN-2137" | "ABC-QWERTZ" | "Austrian" => (0x0000_0407, Exact),
        "SwissGerman" => (0x0000_0807, Exact),
        "SwissFrench" => (0x0000_100C, Exact),
        "French" | "French-numerical" | "ABC-AZERTY" | "Belgian" => (0x0000_080C, Exact),
        "French-PC" => (0x0000_040C, Exact),
        "Italian-Pro" => (0x0000_0410, Exact),
        "Spanish-ISO" => (0x0000_040A, Exact),
        "Spanish" => (0x0000_040A, Closest),
        "LatinAmerican" => (0x0000_080A, Exact),
        "Portuguese" => (0x0000_0816, Closest),
        "Brazilian-ABNT2" => (0x0001_0416, Exact),
        "Swedish" | "Swedish-Pro" | "SwedishSami-PC" => (0x0000_041D, Exact),
        "Finnish" => (0x0000_040B, Exact),
        "FinnishExtended" => (0x0002_083B, Exact),
        "FinnishSami-PC" => (0x0001_083B, Exact),
        "Danish" => (0x0000_0406, Exact),
        "Norwegian" | "NorwegianExtended" | "NorwegianSami-PC" => (0x0000_0414, Closest),
        "Icelandic" => (0x0000_040F, Exact),
        "Faroese" => (0x0000_0438, Exact),
        "PolishPro" => (0x0000_0415, Exact),
        "Polish" => (0x0001_0415, Closest),
        "Czech" => (0x0000_0405, Exact),
        "Czech-QWERTY" => (0x0001_0405, Exact),
        "Slovak" => (0x0000_041B, Exact),
        "Slovak-QWERTY" => (0x0001_041B, Exact),
        "Hungarian" => (0x0000_040E, Exact),
        "Croatian-PC" => (0x0000_041A, Exact),
        "Romanian-Standard" => (0x0001_0418, Exact),
        "Romanian" => (0x0001_0418, Closest),
        "Albanian" => (0x0000_041C, Closest),
        "Estonian" => (0x0000_0425, Exact),
        "Lithuanian" => (0x0001_0427, Exact),
        "Lithuanian-LST1582" => (0x0002_0427, Closest),
        "Latvian" => (0x0001_0426, Closest),
        "Turkish-Standard" => (0x0001_041F, Exact),
        "Turkish" => (0x0001_041F, Closest),
        "Turkish-QWERTY-PC" => (0x0000_041F, Exact),
        "Turkish-QWERTY" => (0x0000_041F, Closest),
        "Azeri" => (0x0000_042C, Exact),
        "RussianWin" => (0x0000_0419, Exact),
        "Russian" => (0x0000_0419, Closest),
        "Russian-Phonetic" => (0x0002_0419, Exact),
        "Ukrainian-PC" => (0x0000_0422, Exact),
        "Ukrainian" => (0x0000_0422, Closest),
        "Byelorussian" => (0x0000_0423, Exact),
        "Bulgarian" => (0x0000_0402, Exact),
        "Bulgarian-Phonetic" => (0x0004_0402, Exact),
        "Serbian" => (0x0000_0C1A, Exact),
        "Macedonian" => (0x0000_042F, Closest),
        "Kazakh" => (0x0000_043F, Closest),
        "Greek" => (0x0000_0408, Exact),
        "GreekPolytonic" => (0x0006_0408, Closest),
        "Hebrew-PC" => (0x0000_040D, Exact),
        "Hebrew" => (0x0000_040D, Closest),
        "ArabicPC" | "Arabic" => (0x0000_0401, Closest),
        "Persian-ISIRI2901" => (0x0005_0429, Exact),
        "Persian" => (0x0005_0429, Closest),
        "Georgian-QWERTY" => (0x0001_0437, Exact),
        "Thai" => (0x0000_041E, Exact),
        "Thai-PattaChote" => (0x0001_041E, Exact),
        "Vietnamese" => (0x0000_042A, Exact),
        _ => return None,
    })
}

/// The Windows keyboard layouts a session can be given, by KLID, named as Windows names them:
/// every layout `klid_for_input_source` can announce, so a layout chosen in Settings or for a
/// connection is one the automatic choice could also make.
pub const WINDOWS_LAYOUTS: &[(u32, &str)] = &[
    (0x0000_0409, "US"),
    (0x0002_0409, "United States-International"),
    (0x0001_0409, "United States-Dvorak"),
    (0x0003_0409, "United States-Dvorak for left hand"),
    (0x0004_0409, "United States-Dvorak for right hand"),
    (0x0000_0809, "United Kingdom"),
    (0x0000_0452, "United Kingdom Extended"),
    (0x0000_1809, "Irish"),
    (0x0000_0481, "Maori"),
    (0x0000_043A, "Maltese 47-Key"),
    (0x0001_1009, "Canadian Multilingual Standard"),
    (0x0000_1009, "Canadian French"),
    (0x0000_0407, "German"),
    (0x0000_0807, "Swiss German"),
    (0x0000_100C, "Swiss French"),
    (0x0000_040C, "French"),
    (0x0000_080C, "Belgian French"),
    (0x0000_0410, "Italian"),
    (0x0000_040A, "Spanish"),
    (0x0000_080A, "Latin American"),
    (0x0000_0816, "Portuguese"),
    (0x0001_0416, "Portuguese (Brazil ABNT2)"),
    (0x0000_041D, "Swedish"),
    (0x0000_040B, "Finnish"),
    (0x0002_083B, "Finnish with Sami"),
    (0x0001_083B, "Sami Extended Finland-Sweden"),
    (0x0000_0406, "Danish"),
    (0x0000_0414, "Norwegian"),
    (0x0000_040F, "Icelandic"),
    (0x0000_0438, "Faeroese"),
    (0x0000_0415, "Polish (Programmers)"),
    (0x0001_0415, "Polish (214)"),
    (0x0000_0405, "Czech"),
    (0x0001_0405, "Czech (QWERTY)"),
    (0x0000_041B, "Slovak"),
    (0x0001_041B, "Slovak (QWERTY)"),
    (0x0000_040E, "Hungarian"),
    (0x0000_041A, "Croatian"),
    (0x0001_0418, "Romanian (Standard)"),
    (0x0000_041C, "Albanian"),
    (0x0000_0425, "Estonian"),
    (0x0001_0427, "Lithuanian"),
    (0x0002_0427, "Lithuanian Standard"),
    (0x0001_0426, "Latvian (QWERTY)"),
    (0x0000_041F, "Turkish Q"),
    (0x0001_041F, "Turkish F"),
    (0x0000_042C, "Azerbaijani Latin"),
    (0x0000_0419, "Russian"),
    (0x0002_0419, "Russian - Mnemonic"),
    (0x0000_0422, "Ukrainian"),
    (0x0000_0423, "Belarusian"),
    (0x0000_0402, "Bulgarian (Typewriter)"),
    (0x0004_0402, "Bulgarian (Phonetic Traditional)"),
    (0x0000_0C1A, "Serbian (Cyrillic)"),
    (0x0000_042F, "Macedonian"),
    (0x0000_043F, "Kazakh"),
    (0x0000_0408, "Greek"),
    (0x0006_0408, "Greek Polytonic"),
    (0x0000_040D, "Hebrew"),
    (0x0000_0401, "Arabic (101)"),
    (0x0005_0429, "Persian (Standard)"),
    (0x0001_0437, "Georgian (QWERTY)"),
    (0x0000_041E, "Thai Kedmanee"),
    (0x0001_041E, "Thai Pattachote"),
    (0x0000_042A, "Vietnamese"),
];

/// The name Windows gives a layout Ony knows.
pub fn layout_name(klid: u32) -> Option<&'static str> {
    WINDOWS_LAYOUTS.iter().find(|(k, _)| *k == klid).map(|(_, name)| *name)
}

/// Which layout a session is given, as the `rdpKeyboardLayout` preference and the
/// `OnyRdpKeyboardLayout` attribute write it: "auto", or a KLID as eight hex digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutChoice {
    /// On a Mac, the Mac's own layout when Windows has it; elsewhere none is announced.
    Automatic,
    /// This layout, whatever the keyboard here is.
    Layout(u32),
}

impl LayoutChoice {
    /// None for anything else, a layout Ony does not know included: then the next place to
    /// look decides (the connection's folders, then Settings, then Automatic).
    pub fn parse(value: &str) -> Option<LayoutChoice> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("auto") {
            return Some(LayoutChoice::Automatic);
        }
        if value.len() != 8 {
            return None;
        }
        let klid = u32::from_str_radix(value, 16).ok()?;
        layout_name(klid).map(|_| LayoutChoice::Layout(klid))
    }

    /// As it is written down.
    pub fn value(self) -> String {
        match self {
            LayoutChoice::Automatic => "auto".to_owned(),
            LayoutChoice::Layout(klid) => format!("{klid:08X}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;
    use SpecialKey::*;

    #[test]
    fn every_layout_the_automatic_choice_can_make_can_be_chosen() {
        let ids = [
            "US",
            "ABC-India",
            "USInternational-PC",
            "Dvorak",
            "Dvorak-Left",
            "Dvorak-Right",
            "Maori",
            "Maltese",
            "British-PC",
            "Irish",
            "Welsh",
            "Canadian-CSA",
            "CanadianFrench-PC",
            "German",
            "SwissGerman",
            "SwissFrench",
            "French",
            "French-PC",
            "Italian-Pro",
            "Spanish-ISO",
            "LatinAmerican",
            "Portuguese",
            "Brazilian-ABNT2",
            "Swedish",
            "Finnish",
            "FinnishExtended",
            "FinnishSami-PC",
            "Danish",
            "Norwegian",
            "Icelandic",
            "Faroese",
            "PolishPro",
            "Polish",
            "Czech",
            "Czech-QWERTY",
            "Slovak",
            "Slovak-QWERTY",
            "Hungarian",
            "Croatian-PC",
            "Romanian-Standard",
            "Albanian",
            "Estonian",
            "Lithuanian",
            "Lithuanian-LST1582",
            "Latvian",
            "Turkish-Standard",
            "Turkish-QWERTY-PC",
            "Azeri",
            "RussianWin",
            "Russian-Phonetic",
            "Ukrainian-PC",
            "Byelorussian",
            "Bulgarian",
            "Bulgarian-Phonetic",
            "Serbian",
            "Macedonian",
            "Kazakh",
            "Greek",
            "GreekPolytonic",
            "Hebrew-PC",
            "ArabicPC",
            "Persian-ISIRI2901",
            "Georgian-QWERTY",
            "Thai",
            "Thai-PattaChote",
            "Vietnamese",
        ];
        for id in ids {
            let (klid, _) = klid_for_input_source(&format!("com.apple.keylayout.{id}")).unwrap();
            assert!(layout_name(klid).is_some(), "{id}: {klid:08X} has no name");
        }
        let mut klids: Vec<u32> = WINDOWS_LAYOUTS.iter().map(|(k, _)| *k).collect();
        klids.sort_unstable();
        klids.dedup();
        assert_eq!(klids.len(), WINDOWS_LAYOUTS.len(), "a layout is listed twice");
    }

    #[test]
    fn a_layout_choice_reads_as_it_is_written() {
        assert_eq!(LayoutChoice::parse("auto"), Some(LayoutChoice::Automatic));
        assert_eq!(LayoutChoice::parse(" Auto "), Some(LayoutChoice::Automatic));
        assert_eq!(LayoutChoice::parse("0001041F"), Some(LayoutChoice::Layout(0x0001_041F)));
        assert_eq!(LayoutChoice::parse("0001041f"), Some(LayoutChoice::Layout(0x0001_041F)));
        assert_eq!(LayoutChoice::Layout(0x0001_041F).value(), "0001041F");
        assert_eq!(LayoutChoice::Automatic.value(), "auto");
        // Not a choice: the next place to look decides.
        for nonsense in ["", "41F", "0000041F0", "12345678", "German", "0x00000407"] {
            assert_eq!(LayoutChoice::parse(nonsense), None, "{nonsense:?}");
        }
    }

    fn key(code: u16, down: bool, m: Modifiers, chars: &str, ignoring: &str) -> MacKey {
        MacKey { code, down, modifiers: m, characters: chars.into(), characters_ignoring: ignoring.into() }
    }

    fn settings() -> KeySettings {
        KeySettings { option_sends_alt: true, ..Default::default() }
    }

    #[test]
    fn command_stands_in_for_ctrl_and_shortcuts_go_by_position() {
        let mut k = KeyState::default();
        let s = settings();
        let cmd = Modifiers { command: true, left_command: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(cmd, &s), vec![Special(Control, true)]);
        assert_eq!(k.key(&key(8, true, cmd, "c", "c"), &s), vec![Scancode { code: 0x2E, extended: false, down: true }]);
        assert_eq!(
            k.key(&key(8, false, cmd, "c", "c"), &s),
            vec![Scancode { code: 0x2E, extended: false, down: false }]
        );
        assert_eq!(k.modifiers_changed(Modifiers::default(), &s), vec![Special(Control, false)]);
    }

    #[test]
    fn a_command_key_kept_for_the_mac_sends_nothing() {
        let mut k = KeyState::default();
        let s = KeySettings { command_as_ctrl: CommandAsCtrl::Left, ..settings() };
        let right = Modifiers { command: true, right_command: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(right, &s), vec![]);
        assert_eq!(k.key(&key(8, true, right, "c", "c"), &s), vec![]);
    }

    #[test]
    fn plain_typing_goes_as_characters_unless_the_layout_matches() {
        let mut k = KeyState::default();
        let s = settings();
        // Turkish Q: the key of i types ı.
        assert_eq!(k.key(&key(34, true, Modifiers::default(), "ı", "ı"), &s), vec![Unicode(0x0131, true)]);
        let exact = KeySettings { layout_exact: true, ..settings() };
        assert_eq!(
            k.key(&key(34, true, Modifiers::default(), "ı", "ı"), &exact),
            vec![Scancode { code: 0x17, extended: false, down: true }]
        );
    }

    #[test]
    fn option_composed_characters_let_go_of_alt() {
        let mut k = KeyState::default();
        let s = settings();
        let opt = Modifiers { option: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(opt, &s), vec![Special(Alt, true)]);
        // German Mac: Option+L types @.
        assert_eq!(k.key(&key(37, true, opt, "@", "l"), &s), vec![Special(Alt, false), Unicode(0x40, true)]);
        assert_eq!(k.key(&key(37, false, opt, "@", "l"), &s), vec![Unicode(0x40, false)]);
        assert_eq!(k.modifiers_changed(Modifiers::default(), &s), vec![]);
    }

    #[test]
    fn ctrl_option_delete_is_ctrl_alt_del() {
        let mut k = KeyState::default();
        let s = KeySettings { option_sends_alt: false, ..settings() };
        let m = Modifiers { control: true, option: true, ..Default::default() };
        k.modifiers_changed(m, &s);
        assert_eq!(
            k.key(&key(51, true, m, "", ""), &s),
            vec![Special(Alt, true), Special(Delete, true), Special(Delete, false), Special(Alt, false)]
        );
        assert_eq!(k.key(&key(51, false, m, "", ""), &s), vec![]);
    }

    fn named(name: &str, down: bool, m: Modifiers, text: &str) -> NamedKey {
        NamedKey { name: name.into(), down, modifiers: m, text: text.into() }
    }

    #[test]
    fn a_named_key_sends_the_specials_and_the_navigation_block_by_position() {
        let mut k = KeyState::default();
        let s = settings();
        assert_eq!(k.named_key(&named("enter", true, Modifiers::default(), "\r"), &s), vec![Special(Enter, true)]);
        assert_eq!(k.named_key(&named("left", false, Modifiers::default(), ""), &s), vec![Special(Left, false)]);
        assert_eq!(
            k.named_key(&named("home", true, Modifiers::default(), ""), &s),
            vec![Scancode { code: 0x47, extended: true, down: true }]
        );
        assert_eq!(
            k.named_key(&named("f1", true, Modifiers::default(), ""), &s),
            vec![Scancode { code: 0x3B, extended: false, down: true }]
        );
        assert_eq!(
            k.named_key(&named("f11", true, Modifiers::default(), ""), &s),
            vec![Scancode { code: 0x57, extended: false, down: true }]
        );
        // Not a key of the keyboard: nothing is sent and nothing panics.
        assert_eq!(k.named_key(&named("f13", true, Modifiers::default(), ""), &s), vec![]);
    }

    #[test]
    fn a_named_key_types_characters_and_shortcuts_go_by_position() {
        let mut k = KeyState::default();
        let s = settings();
        // Typing: the character the layout produced, whatever key it sits on.
        assert_eq!(k.named_key(&named("a", true, Modifiers::default(), "a"), &s), vec![Unicode(b'a' as u16, true)]);
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(k.named_key(&named("a", true, shift, "A"), &s), vec![Unicode(b'A' as u16, true)]);
        // A character of its own, from a layout Ony knows nothing about.
        assert_eq!(k.named_key(&named("e", true, Modifiers::default(), "é"), &s), vec![Unicode('é' as u16, true)]);
        // Ctrl and Alt are accelerators: Windows reads those as positions, so the place the
        // name has on a US keyboard goes out instead of the character.
        let ctrl = Modifiers { control: true, ..Default::default() };
        assert_eq!(
            k.named_key(&named("a", true, ctrl, "\u{1}"), &s),
            vec![Scancode { code: 0x1E, extended: false, down: true }]
        );
        let alt = Modifiers { option: true, ..Default::default() };
        assert_eq!(
            k.named_key(&named("f", true, alt, ""), &s),
            vec![Scancode { code: 0x21, extended: false, down: true }]
        );
        // Punctuation and digits have their places too.
        assert_eq!(
            k.named_key(&named("/", true, ctrl, ""), &s),
            vec![Scancode { code: 0x35, extended: false, down: true }]
        );
        assert_eq!(
            k.named_key(&named("7", true, ctrl, ""), &s),
            vec![Scancode { code: 0x08, extended: false, down: true }]
        );
    }

    #[test]
    fn a_named_ctrl_alt_delete_is_the_three_keys_windows_waits_for() {
        let mut k = KeyState::default();
        let s = settings();
        let both = Modifiers { control: true, option: true, ..Default::default() };
        assert_eq!(
            k.named_key(&named("delete", true, both, ""), &s),
            vec![Special(Alt, true), Special(Delete, true), Special(Delete, false), Special(Alt, false)]
        );
        // The release of the same keys adds nothing.
        assert_eq!(k.named_key(&named("delete", false, both, ""), &s), vec![]);
    }

    #[test]
    fn special_and_extra_keys() {
        let mut k = KeyState::default();
        let s = settings();
        assert_eq!(k.key(&key(36, true, Modifiers::default(), "\r", "\r"), &s), vec![Special(Enter, true)]);
        assert_eq!(k.key(&key(123, false, Modifiers::default(), "", ""), &s), vec![Special(Left, false)]);
        assert_eq!(
            k.key(&key(115, true, Modifiers::default(), "", ""), &s),
            vec![Scancode { code: 0x47, extended: true, down: true }]
        );
        assert_eq!(
            k.key(&key(122, true, Modifiers::default(), "", ""), &s),
            vec![Scancode { code: 0x3B, extended: false, down: true }]
        );
    }

    #[test]
    fn a_dead_key_waits_and_astral_characters_go_as_two_units() {
        let mut k = KeyState::default();
        let s = settings();
        assert_eq!(k.key(&key(33, true, Modifiers::default(), "", "´"), &s), vec![]);
        assert_eq!(
            k.key(&key(0, true, Modifiers::default(), "😀", "a"), &s),
            vec![Unicode(0xD83D, true), Unicode(0xDE00, true)]
        );
    }

    #[test]
    fn iso_keyboards_swap_the_two_keys_left_of_one_and_z() {
        assert_eq!(scancode(50, false), Some(0x29));
        assert_eq!(scancode(50, true), Some(0x56));
        assert_eq!(scancode(10, true), Some(0x29));
    }

    #[test]
    fn layouts() {
        assert_eq!(klid_for_input_source("com.apple.keylayout.US"), Some((0x409, Match::Exact)));
        assert_eq!(klid_for_input_source("com.apple.keylayout.Romanian-Standard"), Some((0x0001_0418, Match::Exact)));
        assert_eq!(klid_for_input_source("com.apple.keylayout.Turkish"), Some((0x0001_041F, Match::Closest)));
        assert_eq!(klid_for_input_source("com.apple.keylayout.Colemak"), None);
        assert_eq!(klid_for_input_source("com.apple.inputmethod.Kotoeri"), None);
    }

    #[test]
    fn flags() {
        let m = Modifiers::from_ns_flags((1 << 20) | 0x10 | (1 << 17));
        assert!(m.command && m.right_command && !m.left_command && m.shift && !m.option);
    }
}

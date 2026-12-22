//! Validated, portable representation of a Windows global hotkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub modifiers: u32,
    pub key: u32,
    pub label: String,
}
pub const DEFAULT: &str = "Ctrl+Alt+Space";
pub const DEFAULT_PIN: &str = "Space";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseMode {
    GlobalHotkey,
    PinShortcut,
    Keystroke,
}

fn parse_primary_key(upper: &str, mode: ParseMode) -> Option<(u32, String)> {
    let extended_allowed = mode != ParseMode::GlobalHotkey;
    match upper {
        "SPACE" | "空格" => Some((0x20, "Space".into())),
        "TAB" => Some((0x09, "Tab".into())),
        "ENTER" | "RETURN" | "回车" => Some((0x0d, "Enter".into())),
        "INSERT" | "INS" | "插入" => Some((0x2d, "Insert".into())),
        "DELETE" | "DEL" | "删除" => Some((0x2e, "Delete".into())),
        "HOME" => Some((0x24, "Home".into())),
        "END" => Some((0x23, "End".into())),
        "PAGEUP" => Some((0x21, "PageUp".into())),
        "PAGEDOWN" => Some((0x22, "PageDown".into())),
        "BACKSPACE" | "退格" if extended_allowed => Some((0x08, "Backspace".into())),
        "ESCAPE" | "ESC" | "退出" if mode == ParseMode::Keystroke => Some((0x1b, "Esc".into())),
        "UP" | "ARROWUP" | "上" if extended_allowed => Some((0x26, "Up".into())),
        "DOWN" | "ARROWDOWN" | "下" if extended_allowed => Some((0x28, "Down".into())),
        "LEFT" | "ARROWLEFT" | "左" if extended_allowed => Some((0x25, "Left".into())),
        "RIGHT" | "ARROWRIGHT" | "右" if extended_allowed => Some((0x27, "Right".into())),
        "PRINTSCREEN" | "PRTSC" | "截图" if extended_allowed => {
            Some((0x2c, "PrintScreen".into()))
        }
        "PAUSE" if extended_allowed => Some((0x13, "Pause".into())),
        "SCROLLLOCK" if extended_allowed => Some((0x91, "ScrollLock".into())),
        "CAPSLOCK" if mode == ParseMode::Keystroke => Some((0x14, "CapsLock".into())),
        "VOLUMEMUTE" | "AUDIOVOLUMEMUTE" | "静音" if mode == ParseMode::Keystroke => {
            Some((0xad, "VolumeMute".into()))
        }
        "VOLUMEDOWN" | "AUDIOVOLUMEDOWN" | "音量减" | "减小音量"
            if mode == ParseMode::Keystroke =>
        {
            Some((0xae, "VolumeDown".into()))
        }
        "VOLUMEUP" | "AUDIOVOLUMEUP" | "音量加" | "增大音量" if mode == ParseMode::Keystroke => {
            Some((0xaf, "VolumeUp".into()))
        }
        "MEDIANEXT" | "MEDIATRACKNEXT" | "下一曲" if mode == ParseMode::Keystroke => {
            Some((0xb0, "MediaNext".into()))
        }
        "MEDIAPREV" | "MEDIATRACKPREVIOUS" | "上一曲" if mode == ParseMode::Keystroke => {
            Some((0xb1, "MediaPrev".into()))
        }
        "MEDIASTOP" | "停止播放" if mode == ParseMode::Keystroke => {
            Some((0xb2, "MediaStop".into()))
        }
        "MEDIAPLAYPAUSE" | "播放暂停" if mode == ParseMode::Keystroke => {
            Some((0xb3, "MediaPlayPause".into()))
        }
        "`" | "BACKQUOTE" => Some((0xc0, "`".into())),
        "-" | "MINUS" => Some((0xbd, "-".into())),
        "=" | "EQUAL" => Some((0xbb, "=".into())),
        "[" | "BRACKETLEFT" => Some((0xdb, "[".into())),
        "]" | "BRACKETRIGHT" => Some((0xdd, "]".into())),
        "\\" | "BACKSLASH" => Some((0xdc, "\\".into())),
        ";" | "SEMICOLON" => Some((0xba, ";".into())),
        "'" | "QUOTE" => Some((0xde, "'".into())),
        "," | "COMMA" => Some((0xbc, ",".into())),
        "." | "PERIOD" => Some((0xbe, ".".into())),
        "/" | "SLASH" => Some((0xbf, "/".into())),
        _ if upper.len() == 1 && upper.as_bytes()[0].is_ascii_alphanumeric() => {
            Some((u32::from(upper.as_bytes()[0]), upper.to_string()))
        }
        _ if upper.starts_with("NUMPAD") => {
            let digit = upper["NUMPAD".len()..].parse::<u32>().ok()?;
            (digit <= 9).then(|| (0x60 + digit, format!("Numpad{digit}")))
        }
        _ if upper.starts_with('F') => {
            let n = upper[1..].parse::<u32>().ok()?;
            (1..=24).contains(&n).then(|| (0x6f + n, upper.to_string()))
        }
        _ => None,
    }
}

fn map_physical_code(code: &str) -> &str {
    match code {
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "AudioVolumeMute" => "VolumeMute",
        "AudioVolumeDown" => "VolumeDown",
        "AudioVolumeUp" => "VolumeUp",
        "MediaTrackNext" => "MediaNext",
        "MediaTrackPrevious" => "MediaPrev",
        other => other
            .strip_prefix("Key")
            .or_else(|| other.strip_prefix("Digit"))
            .unwrap_or(other),
    }
}

/// Physical codes remain stable when Ctrl/Alt or an input method consumes text.
pub fn physical_name(code: &str) -> Option<String> {
    let name = map_physical_code(code);
    parse(&format!("Ctrl+{name}"))
        .ok()
        .map(|_| name.to_string())
}

/// Physical key name accepted by local pin shortcuts or simulated keystrokes.
pub fn physical_key_name(code: &str, keystroke: bool) -> Option<String> {
    let name = map_physical_code(code);
    let upper = name.to_ascii_uppercase();
    let mode = if keystroke {
        ParseMode::Keystroke
    } else {
        ParseMode::PinShortcut
    };
    parse_primary_key(&upper, mode).map(|(_, canonical)| canonical)
}

pub fn is_extended_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x21..=0x28 | 0x2c..=0x2e | 0x5b | 0x5c | 0xad..=0xb3
    )
}

impl Shortcut {
    pub fn matches(&self, key_name: &str, ctrl: bool, alt: bool, shift: bool, win: bool) -> bool {
        let mut mods = 0u32;
        if ctrl {
            mods |= 2;
        }
        if alt {
            mods |= 1;
        }
        if shift {
            mods |= 4;
        }
        if win {
            mods |= 8;
        }
        if mods != self.modifiers {
            return false;
        }
        let upper = key_name.to_ascii_uppercase();
        parse_primary_key(&upper, ParseMode::Keystroke).is_some_and(|(code, _)| code == self.key)
    }
}

fn parse_with_mode(value: &str, mode: ParseMode) -> Result<Shortcut, String> {
    let mut modifiers = 0u32;
    let mut key = None;
    let mut name = String::new();
    for token in value.split('+').map(str::trim) {
        if token.is_empty() {
            continue;
        }
        let upper = token.to_ascii_uppercase();
        let modifier = match upper.as_str() {
            "CTRL" | "CONTROL" => 2,
            "ALT" => 1,
            "SHIFT" => 4,
            "WIN" | "META" => 8,
            _ => 0,
        };
        if modifier != 0 {
            modifiers |= modifier;
            continue;
        }
        if key.is_some() {
            return Err(
                crate::i18n::t("只允许一个主按键", "Only one primary key is allowed.").into(),
            );
        }
        if upper.starts_with("NUMPAD")
            && upper["NUMPAD".len()..]
                .parse::<u32>()
                .ok()
                .is_none_or(|d| d > 9)
        {
            return Err(crate::i18n::t("无效小键盘数字键", "Invalid numpad digit.").into());
        }
        if upper.starts_with('F')
            && upper.len() > 1
            && upper[1..].bytes().all(|b| b.is_ascii_digit())
            && !(1..=24).contains(&upper[1..].parse::<u32>().unwrap_or(0))
        {
            return Err(
                crate::i18n::t("功能键应为 F1–F24", "Function keys must be F1–F24.").into(),
            );
        }
        let Some((code, canonical)) = parse_primary_key(&upper, mode) else {
            return Err(match mode {
                ParseMode::GlobalHotkey => crate::i18n::t(
                    "使用 Ctrl、Alt、Shift、Win 与常用按键或功能键组合",
                    "Combine Ctrl, Alt, Shift, or Win with a standard or function key.",
                ),
                ParseMode::PinShortcut => crate::i18n::t(
                    "请按下空格、功能键或组合键（不能使用 Esc）",
                    "Press Space, a function key, or a key combination (Esc is reserved).",
                ),
                ParseMode::Keystroke => crate::i18n::t(
                    "不支持的按键，请使用常见按键、功能键或媒体键",
                    "Unsupported key; use a standard, function, or media key.",
                ),
            }
            .into());
        };
        name = canonical;
        key = Some(code);
    }

    if mode == ParseMode::Keystroke && key.is_none() && modifiers.is_power_of_two() {
        let (key, label) = match modifiers {
            1 => (0x12, "Alt"),
            2 => (0x11, "Ctrl"),
            4 => (0x10, "Shift"),
            _ => (0x5b, "Win"),
        };
        return Ok(Shortcut {
            modifiers: 0,
            key,
            label: label.into(),
        });
    }

    let key = key.ok_or_else(|| match mode {
        ParseMode::Keystroke => crate::i18n::t(
            "请录制或选择按键，或只选一个修饰键",
            "Record or choose a key, or select a single modifier.",
        ),
        _ => crate::i18n::t("请按下完整的组合键", "Press a complete key combination."),
    })?;

    match mode {
        ParseMode::GlobalHotkey => {
            if modifiers & (1 | 2 | 8) == 0 {
                return Err(crate::i18n::t(
                    "请至少包含 Ctrl、Alt 或 Win",
                    "Include at least Ctrl, Alt, or Win.",
                )
                .into());
            }
        }
        ParseMode::PinShortcut => {
            let reserved_bare =
                matches!(key, 0x08 | 0x09 | 0x0d | 0x1b | 0x23..=0x28 | 0x2e | 0x71);
            if modifiers == 0 && reserved_bare {
                return Err(crate::i18n::t(
                    "该单键已用于窗口导航或编辑，请配合 Ctrl/Alt/Shift 使用",
                    "This bare key is reserved for navigation or editing; combine it with Ctrl, Alt, or Shift.",
                )
                .into());
            }
        }
        ParseMode::Keystroke => {
            if modifiers == 8 && key == u32::from(b'L') {
                return Err(crate::i18n::t(
                    "Win+L 受 Windows 安全限制无法模拟，请改用「系统功能 → 锁定屏幕」",
                    "Windows blocks simulated Win+L; use System Action -> Lock Screen instead.",
                )
                .into());
            }
            if modifiers == (2 | 1) && key == 0x2e {
                return Err(crate::i18n::t(
                    "Ctrl+Alt+Delete 受 Windows 安全限制无法模拟",
                    "Windows blocks simulated Ctrl+Alt+Delete.",
                )
                .into());
            }
        }
    }

    let mut parts = Vec::new();
    for (bit, label) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")] {
        if modifiers & bit != 0 {
            parts.push(label.to_string());
        }
    }
    parts.push(name);
    Ok(Shortcut {
        modifiers,
        key,
        label: parts.join("+"),
    })
}

pub fn parse(value: &str) -> Result<Shortcut, String> {
    parse_with_mode(value, ParseMode::GlobalHotkey)
}

pub fn parse_pin_shortcut(value: &str) -> Result<Shortcut, String> {
    parse_with_mode(value, ParseMode::PinShortcut)
}

pub fn pin_conflict(shortcut: &Shortcut, global: Option<&Shortcut>) -> Option<&'static str> {
    use crate::i18n::t;
    if global
        .is_some_and(|other| other.key == shortcut.key && other.modifiers == shortcut.modifiers)
    {
        return Some(t(
            "已用于全局呼出，请换一个快捷键",
            "Already used by the global hotkey. Choose another shortcut.",
        ));
    }
    match (shortcut.modifiers, shortcut.key) {
        (2 | 6, 0x46) => Some(t(
            "已用于搜索，请换一个快捷键",
            "Already used for search. Choose another shortcut.",
        )),
        (2 | 6, 0x4e) => Some(t(
            "已用于添加项目，请换一个快捷键",
            "Already used to add items. Choose another shortcut.",
        )),
        (2 | 6, 0xbc) => Some(t(
            "已用于设置，请换一个快捷键",
            "Already used for settings. Choose another shortcut.",
        )),
        (2 | 6, 0x30 | 0x60 | 0xbb | 0xbd) => Some(t(
            "已用于界面缩放，请换一个快捷键",
            "Already used for zoom. Choose another shortcut.",
        )),
        (2 | 6, 0x09) | (4, 0x23..=0x28) => Some(t(
            "已用于导航，请换一个快捷键",
            "Already used for navigation. Choose another shortcut.",
        )),
        (1 | 4, 0x0d) => Some(t(
            "已用于项目操作，请换一个快捷键",
            "Already used for item actions. Choose another shortcut.",
        )),
        _ => None,
    }
}

pub fn parse_keystroke(value: &str) -> Result<Shortcut, String> {
    parse_with_mode(value, ParseMode::Keystroke)
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct KeystrokeInput {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub primary: String,
}

impl KeystrokeInput {
    pub fn from_keys(keys: &str) -> Self {
        let mut input = Self::default();
        input.merge_keys(keys);
        input
    }

    pub fn merge_keys(&mut self, text: &str) {
        let mut primary = Vec::new();
        for token in text.split('+').map(str::trim) {
            match token.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => self.ctrl = true,
                "ALT" => self.alt = true,
                "SHIFT" => self.shift = true,
                "WIN" | "META" => self.win = true,
                "" => (),
                _ => primary.push(token),
            }
        }
        self.primary = primary.join("+");
    }

    pub fn keys(&self) -> String {
        let text = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
            (!self.primary.is_empty(), self.primary.as_str()),
        ]
        .into_iter()
        .filter_map(|(selected, key)| selected.then_some(key))
        .collect::<Vec<_>>()
        .join("+");
        parse_keystroke(&text)
            .map(|shortcut| shortcut.label)
            .unwrap_or(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_keystrokes_round_trip() {
        for keys in [
            "Win+D",
            "Ctrl+Shift+S",
            "Alt+Tab",
            "Win+.",
            "F12",
            "Esc",
            "MediaPlayPause",
            "PrintScreen",
        ] {
            assert_eq!(KeystrokeInput::from_keys(keys).keys(), keys);
        }
        let input = KeystrokeInput::from_keys(" meta + d ");
        assert!(input.win);
        assert_eq!(input.primary, "d");
        assert_eq!(input.keys(), "Win+D");
    }

    #[test]
    fn standalone_modifiers_are_only_keystroke_items() {
        for label in ["Win", "Ctrl", "Alt", "Shift"] {
            let input = KeystrokeInput::from_keys(label);
            assert!(input.primary.is_empty());
            assert_eq!(parse_keystroke(&input.keys()).unwrap().label, label);
            assert!(parse(label).is_err());
            assert!(parse_pin_shortcut(label).is_err());
        }
    }

    #[test]
    fn typed_modifiers_and_buttons_combine_without_duplicates() {
        let mut input = KeystrokeInput::from_keys("Control+");
        input.merge_keys("Shift+");
        input.primary = "s".into();
        assert_eq!(input.keys(), "Ctrl+Shift+S");
        input.shift = false;
        input.merge_keys("ctrl+Alt+Space");
        assert_eq!(input.keys(), "Ctrl+Alt+Space");
    }

    #[test]
    fn editor_keeps_invalid_input_for_validation() {
        for keys in ["", "Ctrl+Alt", "Win+L", "Ctrl+Alt+Delete", "A+B", "Unknown"] {
            assert!(parse_keystroke(&KeystrokeInput::from_keys(keys).keys()).is_err());
        }
    }

    #[test]
    fn validates_and_canonicalizes() {
        assert_eq!(physical_name("KeyK").as_deref(), Some("K"));
        assert_eq!(physical_name("Space").as_deref(), Some("Space"));
        assert_eq!(physical_name("F12").as_deref(), Some("F12"));
        assert_eq!(physical_name("Backquote").as_deref(), Some("`"));
        assert_eq!(physical_name("Semicolon").as_deref(), Some(";"));
        assert_eq!(physical_name("Numpad1").as_deref(), Some("Numpad1"));
        assert!(physical_name("ControlLeft").is_none());
        assert_eq!(parse(" alt + ctrl + space ").unwrap().label, DEFAULT);
        assert_eq!(parse("Ctrl+Shift+F12").unwrap().key, 0x7b);
        assert_eq!(parse("Ctrl+`").unwrap().key, 0xc0);
        assert_eq!(parse("Alt+Insert").unwrap().key, 0x2d);
        assert_eq!(
            parse("Ctrl+Shift+Numpad5").unwrap().label,
            "Ctrl+Shift+Numpad5"
        );
        for bad in [
            "A",
            "Shift+A",
            "Ctrl",
            "Ctrl+A+B",
            "Alt+F25",
            "Ctrl+Numpad10",
        ] {
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    fn pin_shortcut_and_keystroke_rules() {
        for reserved in [
            "Ctrl+F",
            "Ctrl+N",
            "Ctrl+Shift+Tab",
            "Shift+Enter",
            "Alt+Enter",
            "Ctrl+0",
            "Ctrl+,",
        ] {
            assert!(pin_conflict(&parse_pin_shortcut(reserved).unwrap(), None).is_some());
        }
        let global = parse(DEFAULT).unwrap();
        assert!(pin_conflict(&global, Some(&global)).is_some());
        assert!(pin_conflict(&parse_pin_shortcut("Ctrl+P").unwrap(), Some(&global)).is_none());
        let space = parse_pin_shortcut("space").unwrap();
        assert_eq!(space.label, DEFAULT_PIN);
        assert!(space.matches("Space", false, false, false, false));
        assert!(!space.matches("Space", true, false, false, false));

        let ctrl_p = parse_pin_shortcut("ctrl + p").unwrap();
        assert_eq!(ctrl_p.label, "Ctrl+P");
        assert!(ctrl_p.matches("P", true, false, false, false));

        assert!(parse_pin_shortcut("F3").is_ok());
        assert!(parse_pin_shortcut("Enter").is_err());
        assert!(parse_pin_shortcut("F2").is_err());
        assert!(parse_pin_shortcut("Esc").is_err());
        assert!(parse_pin_shortcut("Ctrl+Enter").is_ok());

        assert_eq!(parse_keystroke("win+d").unwrap().label, "Win+D");
        assert_eq!(parse_keystroke("Win").unwrap().key, 0x5b);
        assert_eq!(parse_keystroke("PrintScreen").unwrap().key, 0x2c);
        assert_eq!(parse_keystroke("VolumeMute").unwrap().key, 0xad);
        assert!(parse_keystroke("Win+L").is_err());
        assert!(parse_keystroke("Ctrl+Alt+Delete").is_err());
        assert!(is_extended_vk(0x5b));
        assert!(is_extended_vk(0x2c));
        assert!(!is_extended_vk(u32::from(b'D')));

        for (alias, canonical) in [
            ("回车", "Enter"),
            ("退格", "Backspace"),
            ("删除", "Delete"),
            ("插入", "Insert"),
            ("ins", "Insert"),
            ("退出", "Esc"),
            ("上", "Up"),
            ("下", "Down"),
            ("左", "Left"),
            ("右", "Right"),
            ("截图", "PrintScreen"),
            ("静音", "VolumeMute"),
            ("音量加", "VolumeUp"),
            ("音量减", "VolumeDown"),
            ("增大音量", "VolumeUp"),
            ("减小音量", "VolumeDown"),
            ("下一曲", "MediaNext"),
            ("上一曲", "MediaPrev"),
            ("停止播放", "MediaStop"),
            ("播放暂停", "MediaPlayPause"),
        ] {
            assert_eq!(
                parse_keystroke(alias).unwrap(),
                parse_keystroke(canonical).unwrap(),
                "alias={alias}"
            );
        }
    }
}

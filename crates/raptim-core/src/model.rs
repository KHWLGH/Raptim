pub use crate::url_norm::app_scheme;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashMap};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{}{}", crate::i18n::t("数据库操作失败：", "Database error: "), .0)]
    Database(#[from] rusqlite::Error),
    #[error("{}{}", crate::i18n::t("文件操作失败：", "File operation failed: "), .0)]
    Io(#[from] std::io::Error),
    #[error("{}{}", crate::i18n::t("数据格式无效：", "Invalid data format: "), .0)]
    Json(#[from] serde_json::Error),
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShowMode {
    #[default]
    Normal,
    Maximized,
    Minimized,
}
impl ShowMode {
    pub fn index(self) -> i32 {
        match self {
            Self::Normal => 0,
            Self::Maximized => 1,
            Self::Minimized => 2,
        }
    }
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Maximized,
            2 => Self::Minimized,
            _ => Self::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SystemAction {
    #[default]
    ShowDesktop,
    TaskView,
    Screenshot,
    ClipboardHistory,
    EmojiPanel,
    LockScreen,
    ScreenOff,
    Sleep,
    Hibernate,
    SignOut,
    Restart,
    Shutdown,
    VolumeMute,
    VolumeUp,
    VolumeDown,
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    FileExplorer,
    RecycleBin,
    EmptyRecycleBin,
    TaskManager,
    Calculator,
    Notepad,
    CommandPrompt,
    PowerShell,
    RemoteDesktop,
    OnScreenKeyboard,
    Magnifier,
    WindowsSettings,
    ControlPanel,
    NetworkSettings,
    BluetoothSettings,
    SoundSettings,
    DisplaySettings,
    PowerSettings,
    AppsSettings,
    StartupApps,
    DeviceManager,
    Services,
    DiskCleanup,
    RegistryEditor,
}

impl SystemAction {
    pub const ALL: &'static [Self] = &[
        Self::ShowDesktop,
        Self::TaskView,
        Self::Screenshot,
        Self::ClipboardHistory,
        Self::EmojiPanel,
        Self::LockScreen,
        Self::ScreenOff,
        Self::Sleep,
        Self::Hibernate,
        Self::SignOut,
        Self::Restart,
        Self::Shutdown,
        Self::VolumeMute,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::MediaPlayPause,
        Self::MediaNext,
        Self::MediaPrev,
        Self::FileExplorer,
        Self::RecycleBin,
        Self::EmptyRecycleBin,
        Self::TaskManager,
        Self::Calculator,
        Self::Notepad,
        Self::CommandPrompt,
        Self::PowerShell,
        Self::RemoteDesktop,
        Self::OnScreenKeyboard,
        Self::Magnifier,
        Self::WindowsSettings,
        Self::ControlPanel,
        Self::NetworkSettings,
        Self::BluetoothSettings,
        Self::SoundSettings,
        Self::DisplaySettings,
        Self::PowerSettings,
        Self::AppsSettings,
        Self::StartupApps,
        Self::DeviceManager,
        Self::Services,
        Self::DiskCleanup,
        Self::RegistryEditor,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::ShowDesktop => "show_desktop",
            Self::TaskView => "task_view",
            Self::Screenshot => "screenshot",
            Self::ClipboardHistory => "clipboard_history",
            Self::EmojiPanel => "emoji_panel",
            Self::LockScreen => "lock_screen",
            Self::ScreenOff => "screen_off",
            Self::Sleep => "sleep",
            Self::Hibernate => "hibernate",
            Self::SignOut => "sign_out",
            Self::Restart => "restart",
            Self::Shutdown => "shutdown",
            Self::VolumeMute => "volume_mute",
            Self::VolumeUp => "volume_up",
            Self::VolumeDown => "volume_down",
            Self::MediaPlayPause => "media_play_pause",
            Self::MediaNext => "media_next",
            Self::MediaPrev => "media_prev",
            Self::FileExplorer => "file_explorer",
            Self::RecycleBin => "recycle_bin",
            Self::EmptyRecycleBin => "empty_recycle_bin",
            Self::TaskManager => "task_manager",
            Self::Calculator => "calculator",
            Self::Notepad => "notepad",
            Self::CommandPrompt => "command_prompt",
            Self::PowerShell => "powershell",
            Self::RemoteDesktop => "remote_desktop",
            Self::OnScreenKeyboard => "on_screen_keyboard",
            Self::Magnifier => "magnifier",
            Self::WindowsSettings => "windows_settings",
            Self::ControlPanel => "control_panel",
            Self::NetworkSettings => "network_settings",
            Self::BluetoothSettings => "bluetooth_settings",
            Self::SoundSettings => "sound_settings",
            Self::DisplaySettings => "display_settings",
            Self::PowerSettings => "power_settings",
            Self::AppsSettings => "apps_settings",
            Self::StartupApps => "startup_apps",
            Self::DeviceManager => "device_manager",
            Self::Services => "services",
            Self::DiskCleanup => "disk_cleanup",
            Self::RegistryEditor => "registry_editor",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.code() == code)
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&a| a == self).unwrap_or(0)
    }

    pub fn from_index(index: i32) -> Self {
        Self::ALL
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or_default()
    }

    pub fn label_for(self, locale: crate::i18n::Locale) -> &'static str {
        let (zh, en) = match self {
            Self::ShowDesktop => ("显示桌面", "Show Desktop"),
            Self::TaskView => ("任务视图", "Task View"),
            Self::Screenshot => ("屏幕截图", "Screenshot"),
            Self::ClipboardHistory => ("剪贴板历史", "Clipboard History"),
            Self::EmojiPanel => ("表情符号面板", "Emoji Panel"),
            Self::LockScreen => ("锁定屏幕", "Lock Screen"),
            Self::ScreenOff => ("关闭显示器", "Turn Off Display"),
            Self::Sleep => ("睡眠", "Sleep"),
            Self::Hibernate => ("休眠", "Hibernate"),
            Self::SignOut => ("注销当前用户", "Sign Out"),
            Self::Restart => ("重启电脑", "Restart"),
            Self::Shutdown => ("关机", "Shut Down"),
            Self::VolumeMute => ("静音切换", "Mute / Unmute"),
            Self::VolumeUp => ("增大音量", "Volume Up"),
            Self::VolumeDown => ("减小音量", "Volume Down"),
            Self::MediaPlayPause => ("播放 / 暂停", "Play / Pause"),
            Self::MediaNext => ("下一曲", "Next Track"),
            Self::MediaPrev => ("上一曲", "Previous Track"),
            Self::FileExplorer => ("文件资源管理器", "File Explorer"),
            Self::RecycleBin => ("打开回收站", "Open Recycle Bin"),
            Self::EmptyRecycleBin => ("清空回收站", "Empty Recycle Bin"),
            Self::TaskManager => ("任务管理器", "Task Manager"),
            Self::Calculator => ("计算器", "Calculator"),
            Self::Notepad => ("记事本", "Notepad"),
            Self::CommandPrompt => ("命令提示符", "Command Prompt"),
            Self::PowerShell => ("PowerShell", "PowerShell"),
            Self::RemoteDesktop => ("远程桌面连接", "Remote Desktop"),
            Self::OnScreenKeyboard => ("屏幕键盘", "On-Screen Keyboard"),
            Self::Magnifier => ("放大镜", "Magnifier"),
            Self::WindowsSettings => ("Windows 设置", "Windows Settings"),
            Self::ControlPanel => ("控制面板", "Control Panel"),
            Self::NetworkSettings => ("网络设置", "Network Settings"),
            Self::BluetoothSettings => ("蓝牙与设备", "Bluetooth & Devices"),
            Self::SoundSettings => ("声音设置", "Sound Settings"),
            Self::DisplaySettings => ("显示设置", "Display Settings"),
            Self::PowerSettings => ("电源与电池设置", "Power & Battery"),
            Self::AppsSettings => ("已安装的应用", "Installed Apps"),
            Self::StartupApps => ("启动应用设置", "Startup Apps"),
            Self::DeviceManager => ("设备管理器", "Device Manager"),
            Self::Services => ("系统服务", "Services"),
            Self::DiskCleanup => ("磁盘清理", "Disk Cleanup"),
            Self::RegistryEditor => ("注册表编辑器", "Registry Editor"),
        };
        crate::i18n::t_for(locale, zh, en)
    }

    pub fn label(self) -> &'static str {
        self.label_for(crate::i18n::locale())
    }

    pub fn group_label_for(self, locale: crate::i18n::Locale) -> &'static str {
        let (zh, en) = match self {
            Self::ShowDesktop
            | Self::TaskView
            | Self::Screenshot
            | Self::ClipboardHistory
            | Self::EmojiPanel => ("桌面", "Desktop"),
            Self::LockScreen
            | Self::ScreenOff
            | Self::Sleep
            | Self::Hibernate
            | Self::SignOut
            | Self::Restart
            | Self::Shutdown => ("电源", "Power"),
            Self::VolumeMute
            | Self::VolumeUp
            | Self::VolumeDown
            | Self::MediaPlayPause
            | Self::MediaNext
            | Self::MediaPrev => ("媒体", "Media"),
            Self::FileExplorer
            | Self::RecycleBin
            | Self::EmptyRecycleBin
            | Self::TaskManager
            | Self::Calculator
            | Self::Notepad
            | Self::CommandPrompt
            | Self::PowerShell
            | Self::RemoteDesktop
            | Self::OnScreenKeyboard
            | Self::Magnifier => ("工具", "Tools"),
            Self::WindowsSettings
            | Self::ControlPanel
            | Self::NetworkSettings
            | Self::BluetoothSettings
            | Self::SoundSettings
            | Self::DisplaySettings
            | Self::PowerSettings
            | Self::AppsSettings
            | Self::StartupApps
            | Self::DeviceManager
            | Self::Services
            | Self::DiskCleanup
            | Self::RegistryEditor => ("设置", "Settings"),
        };
        crate::i18n::t_for(locale, zh, en)
    }

    pub fn dropdown_label(self) -> String {
        let locale = crate::i18n::locale();
        format!(
            "{} · {}",
            self.group_label_for(locale),
            self.label_for(locale)
        )
    }

    pub const fn is_destructive(self) -> bool {
        matches!(self, Self::SignOut | Self::Restart | Self::Shutdown)
    }

    pub const fn needs_hide_before_run(self) -> bool {
        matches!(
            self,
            Self::ShowDesktop
                | Self::TaskView
                | Self::Screenshot
                | Self::ClipboardHistory
                | Self::EmojiPanel
                | Self::ScreenOff
        )
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Program {
        path: String,
        arguments: String,
        working_dir: String,
        elevated: bool,
        show: ShowMode,
    },
    File {
        path: String,
    },
    Folder {
        path: String,
    },
    Url {
        url: String,
    },
    Shortcut {
        path: String,
        show: ShowMode,
    },
    App {
        aumid: String,
    },
    SystemAction {
        action: SystemAction,
    },
    Keystroke {
        keys: String,
    },
}

/// Single-pass `Deserialize` for `Target`: avoids Serde's internally-tagged `Content` heap
/// buffering while enforcing exact `deny_unknown_fields`, duplicate-field, and missing-field
/// semantics regardless of JSON field order.
impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Clone, Copy)]
        enum TargetKind {
            Program,
            File,
            Folder,
            Url,
            Shortcut,
            App,
            SystemAction,
            Keystroke,
        }

        const KINDS: &[&str] = &[
            "program",
            "file",
            "folder",
            "url",
            "shortcut",
            "app",
            "system_action",
            "keystroke",
        ];

        impl<'de> Deserialize<'de> for TargetKind {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                struct KindVisitor;
                impl serde::de::Visitor<'_> for KindVisitor {
                    type Value = TargetKind;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a target kind")
                    }
                    fn visit_str<E: serde::de::Error>(
                        self,
                        v: &str,
                    ) -> std::result::Result<Self::Value, E> {
                        match v {
                            "program" => Ok(TargetKind::Program),
                            "file" => Ok(TargetKind::File),
                            "folder" => Ok(TargetKind::Folder),
                            "url" => Ok(TargetKind::Url),
                            "shortcut" => Ok(TargetKind::Shortcut),
                            "app" => Ok(TargetKind::App),
                            "system_action" => Ok(TargetKind::SystemAction),
                            "keystroke" => Ok(TargetKind::Keystroke),
                            other => Err(E::unknown_variant(other, KINDS)),
                        }
                    }
                }
                deserializer.deserialize_str(KindVisitor)
            }
        }

        enum Field {
            Kind,
            Path,
            Arguments,
            WorkingDir,
            Elevated,
            Show,
            Url,
            Aumid,
            Action,
            Keys,
        }

        const ALL_FIELDS: &[&str] = &[
            "kind",
            "path",
            "arguments",
            "working_dir",
            "elevated",
            "show",
            "url",
            "aumid",
            "action",
            "keys",
        ];

        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                struct FieldVisitor;
                impl serde::de::Visitor<'_> for FieldVisitor {
                    type Value = Field;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("a target field")
                    }
                    fn visit_str<E: serde::de::Error>(
                        self,
                        v: &str,
                    ) -> std::result::Result<Self::Value, E> {
                        match v {
                            "kind" => Ok(Field::Kind),
                            "path" => Ok(Field::Path),
                            "arguments" => Ok(Field::Arguments),
                            "working_dir" => Ok(Field::WorkingDir),
                            "elevated" => Ok(Field::Elevated),
                            "show" => Ok(Field::Show),
                            "url" => Ok(Field::Url),
                            "aumid" => Ok(Field::Aumid),
                            "action" => Ok(Field::Action),
                            "keys" => Ok(Field::Keys),
                            other => Err(E::unknown_field(other, ALL_FIELDS)),
                        }
                    }
                }
                deserializer.deserialize_identifier(FieldVisitor)
            }
        }

        struct TargetVisitor;
        impl<'de> serde::de::Visitor<'de> for TargetVisitor {
            type Value = Target;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a Target object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                use serde::de::Error as _;

                let mut kind: Option<TargetKind> = None;
                let mut path: Option<String> = None;
                let mut arguments: Option<String> = None;
                let mut working_dir: Option<String> = None;
                let mut elevated: Option<bool> = None;
                let mut show: Option<ShowMode> = None;
                let mut url: Option<String> = None;
                let mut aumid: Option<String> = None;
                let mut action: Option<SystemAction> = None;
                let mut keys: Option<String> = None;

                while let Some(field) = map.next_key::<Field>()? {
                    match field {
                        Field::Kind => {
                            if kind.is_some() {
                                return Err(A::Error::duplicate_field("kind"));
                            }
                            kind = Some(map.next_value()?);
                        }
                        Field::Path => {
                            if path.is_some() {
                                return Err(A::Error::duplicate_field("path"));
                            }
                            path = Some(map.next_value()?);
                        }
                        Field::Arguments => {
                            if arguments.is_some() {
                                return Err(A::Error::duplicate_field("arguments"));
                            }
                            arguments = Some(map.next_value()?);
                        }
                        Field::WorkingDir => {
                            if working_dir.is_some() {
                                return Err(A::Error::duplicate_field("working_dir"));
                            }
                            working_dir = Some(map.next_value()?);
                        }
                        Field::Elevated => {
                            if elevated.is_some() {
                                return Err(A::Error::duplicate_field("elevated"));
                            }
                            elevated = Some(map.next_value()?);
                        }
                        Field::Show => {
                            if show.is_some() {
                                return Err(A::Error::duplicate_field("show"));
                            }
                            show = Some(map.next_value()?);
                        }
                        Field::Url => {
                            if url.is_some() {
                                return Err(A::Error::duplicate_field("url"));
                            }
                            url = Some(map.next_value()?);
                        }
                        Field::Aumid => {
                            if aumid.is_some() {
                                return Err(A::Error::duplicate_field("aumid"));
                            }
                            aumid = Some(map.next_value()?);
                        }
                        Field::Action => {
                            if action.is_some() {
                                return Err(A::Error::duplicate_field("action"));
                            }
                            action = Some(map.next_value()?);
                        }
                        Field::Keys => {
                            if keys.is_some() {
                                return Err(A::Error::duplicate_field("keys"));
                            }
                            keys = Some(map.next_value()?);
                        }
                    }
                }

                let seen = u16::from(path.is_some())
                    | (u16::from(arguments.is_some()) << 1)
                    | (u16::from(working_dir.is_some()) << 2)
                    | (u16::from(elevated.is_some()) << 3)
                    | (u16::from(show.is_some()) << 4)
                    | (u16::from(url.is_some()) << 5)
                    | (u16::from(aumid.is_some()) << 6)
                    | (u16::from(action.is_some()) << 7)
                    | (u16::from(keys.is_some()) << 8);

                let reject_extras = |allowed: u16, expected: &'static [&'static str]| {
                    let extra = seen & !allowed;
                    if extra != 0 {
                        let idx = extra.trailing_zeros() as usize;
                        return Err(A::Error::unknown_field(ALL_FIELDS[idx + 1], expected));
                    }
                    Ok(())
                };

                match kind.ok_or_else(|| A::Error::missing_field("kind"))? {
                    TargetKind::Program => {
                        reject_extras(
                            0b0_0001_1111,
                            &["path", "arguments", "working_dir", "elevated", "show"],
                        )?;
                        Ok(Target::Program {
                            path: path.ok_or_else(|| A::Error::missing_field("path"))?,
                            arguments: arguments
                                .ok_or_else(|| A::Error::missing_field("arguments"))?,
                            working_dir: working_dir
                                .ok_or_else(|| A::Error::missing_field("working_dir"))?,
                            elevated: elevated
                                .ok_or_else(|| A::Error::missing_field("elevated"))?,
                            show: show.ok_or_else(|| A::Error::missing_field("show"))?,
                        })
                    }
                    TargetKind::File => {
                        reject_extras(0b0_0000_0001, &["path"])?;
                        Ok(Target::File {
                            path: path.ok_or_else(|| A::Error::missing_field("path"))?,
                        })
                    }
                    TargetKind::Folder => {
                        reject_extras(0b0_0000_0001, &["path"])?;
                        Ok(Target::Folder {
                            path: path.ok_or_else(|| A::Error::missing_field("path"))?,
                        })
                    }
                    TargetKind::Url => {
                        reject_extras(0b0_0010_0000, &["url"])?;
                        Ok(Target::Url {
                            url: url.ok_or_else(|| A::Error::missing_field("url"))?,
                        })
                    }
                    TargetKind::Shortcut => {
                        reject_extras(0b0_0001_0001, &["path", "show"])?;
                        Ok(Target::Shortcut {
                            path: path.ok_or_else(|| A::Error::missing_field("path"))?,
                            show: show.ok_or_else(|| A::Error::missing_field("show"))?,
                        })
                    }
                    TargetKind::App => {
                        reject_extras(0b0_0100_0000, &["aumid"])?;
                        Ok(Target::App {
                            aumid: aumid.ok_or_else(|| A::Error::missing_field("aumid"))?,
                        })
                    }
                    TargetKind::SystemAction => {
                        reject_extras(0b0_1000_0000, &["action"])?;
                        Ok(Target::SystemAction {
                            action: action.ok_or_else(|| A::Error::missing_field("action"))?,
                        })
                    }
                    TargetKind::Keystroke => {
                        reject_extras(0b1_0000_0000, &["keys"])?;
                        Ok(Target::Keystroke {
                            keys: keys.ok_or_else(|| A::Error::missing_field("keys"))?,
                        })
                    }
                }
            }
        }

        deserializer.deserialize_map(TargetVisitor)
    }
}
pub(crate) fn has_unsafe_url_char(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\'))
}

fn valid_web_url(url: &str) -> bool {
    crate::url_norm::is_valid_fast_http_url(url) || crate::url_norm::parse_web_url(url).is_some()
}

/// Borrow explicit links exactly as entered. Only bare web addresses need an owned
/// value with an added HTTPS scheme. This also lets the editor distinguish the two.
pub fn normalize_url_input(input: &str) -> Option<Cow<'_, str>> {
    let text = input.trim();
    let text = text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(text)
        .trim();
    if text.is_empty() || text.len() > 32760 || has_unsafe_url_char(text) {
        return None;
    }
    if crate::url_norm::is_web_url(text) {
        return (text.len() <= 2040
            && text.split_once(':')?.1.starts_with("//")
            && valid_web_url(text))
        .then_some(Cow::Borrowed(text));
    }
    if app_scheme(text).is_some() {
        return Some(Cow::Borrowed(text));
    }

    // Keep host:port and nested links such as example.org/?next=steam://... on the web path.
    let authority = text.split(['/', '?', '#']).next()?;
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    if text.len() > 2040
        || authority.contains('@')
        || (authority.ends_with(':') && text[authority.len()..].starts_with("//"))
        || matches!(host, "." | "..")
        || !port.bytes().all(|b| b.is_ascii_digit())
        || (!host.eq_ignore_ascii_case("localhost") && !host.contains('.'))
    {
        return None;
    }
    let candidate = format!("https://{text}");
    valid_web_url(&candidate).then_some(Cow::Owned(candidate))
}

pub fn normalize_url(input: &str) -> Option<String> {
    normalize_url_input(input).map(Cow::into_owned)
}

/// Auto-detection must leave bare filenames and host:port pairs alone.
pub fn is_explicit_url(input: &str) -> bool {
    input.contains(':') && matches!(normalize_url_input(input), Some(Cow::Borrowed(_)))
}

impl Target {
    /// Only web links can request a favicon. Other protocols use the local handler's icon.
    pub fn is_web_url(&self) -> bool {
        matches!(self, Self::Url { url } if crate::url_norm::is_web_url(url))
    }

    pub fn app_protocol(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Url { url } => app_scheme(url),
            _ => None,
        }
    }

    pub fn supports_local_icon(&self) -> bool {
        !self.is_web_url() && !matches!(self, Self::SystemAction { .. } | Self::Keystroke { .. })
    }

    pub fn value(&self) -> &str {
        match self {
            Self::Program { path, .. }
            | Self::File { path }
            | Self::Folder { path }
            | Self::Shortcut { path, .. } => path,
            Self::Url { url } => url,
            Self::App { aumid } => aumid,
            Self::SystemAction { action } => action.code(),
            Self::Keystroke { keys } => keys,
        }
    }
    pub fn kind_index(&self) -> i32 {
        match self {
            Self::Program { .. } => 0,
            Self::File { .. } => 1,
            Self::Folder { .. } => 2,
            Self::Url { .. } => 3,
            Self::Shortcut { .. } => 4,
            Self::App { .. } => 5,
            Self::SystemAction { .. } => 6,
            Self::Keystroke { .. } => 7,
        }
    }
    pub fn validate(&self) -> Result<()> {
        if let Self::SystemAction { .. } = self {
            return Ok(());
        }
        if let Self::Keystroke { keys } = self {
            crate::hotkey::parse_keystroke(keys).map_err(Error::Invalid)?;
            return Ok(());
        }
        let value = self.value();
        if value.trim().is_empty() || value.contains('\0') || value.len() > 32760 {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "请输入有效目标（不能包含空字符或超过长度限制）",
                    "Enter a valid target (no null bytes or oversized values).",
                )
                .into(),
            ));
        }
        match self {
            Self::Url { url } => {
                if has_unsafe_url_char(url) {
                    return Err(Error::Invalid(
                        crate::i18n::t(
                            "链接不能包含空白、控制字符、引号、尖括号或反斜杠",
                            "Links cannot contain whitespace, control characters, quotes, angle brackets, or backslashes.",
                        )
                        .into(),
                    ));
                }
                let valid = if self.is_web_url() {
                    valid_web_url(url)
                } else {
                    app_scheme(url).is_some()
                };
                if !valid {
                    return Err(Error::Invalid(
                        crate::i18n::t(
                            "请输入有效的网址或应用链接，例如 example.com 或 steam://run/730",
                            "Enter a website or app link, e.g. example.com or steam://run/730.",
                        )
                        .into(),
                    ));
                }
            }
            Self::Program {
                arguments,
                working_dir,
                ..
            } if (arguments.contains('\0')
                || working_dir.contains('\0')
                || arguments.len() > 32760
                || working_dir.len() > 32760) =>
            {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "参数或工作目录无效",
                        "Invalid arguments or working directory.",
                    )
                    .into(),
                ));
            }
            _ => {}
        }
        // Do not probe filesystem availability: offline/network targets must remain editable.
        if matches!(
            self,
            Self::Program { .. } | Self::File { .. } | Self::Folder { .. } | Self::Shortcut { .. }
        ) {
            let bytes = value.as_bytes();
            let drive_absolute = bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/');
            let unc = value.starts_with("\\\\") && value.len() > 2;
            let root_relative = (value.starts_with('\\') && !value.starts_with("\\\\"))
                || (value.starts_with('/') && !value.starts_with("//"));
            if !drive_absolute
                && !unc
                && !root_relative
                && !value.starts_with(".\\")
                && !value.starts_with("..\\")
                && !value.starts_with("./")
                && !value.starts_with("../")
            {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "请选择绝对路径，例如 C:\\Apps\\app.exe",
                        "Choose a valid path, e.g. C:\\Apps\\app.exe.",
                    )
                    .into(),
                ));
            }
        }
        Ok(())
    }
    /// Re-points a target at a new path, keeping every other field: relocating a broken link
    /// must not silently drop arguments, working directory, elevation or window mode.
    pub fn with_path(&self, path: &str) -> Result<Self> {
        let path = path.to_string();
        Ok(match self {
            Self::Program {
                arguments,
                working_dir,
                elevated,
                show,
                ..
            } => Self::Program {
                path,
                arguments: arguments.clone(),
                working_dir: working_dir.clone(),
                elevated: *elevated,
                show: *show,
            },
            Self::File { .. } => Self::File { path },
            Self::Folder { .. } => Self::Folder { path },
            Self::Shortcut { show, .. } => Self::Shortcut { path, show: *show },
            Self::Url { .. }
            | Self::App { .. }
            | Self::SystemAction { .. }
            | Self::Keystroke { .. } => {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "该类型没有可重新定位的文件路径",
                        "This target type has no file path to relocate.",
                    )
                    .into(),
                ));
            }
        })
    }
    pub fn relocatable(&self) -> bool {
        !matches!(
            self,
            Self::Url { .. }
                | Self::App { .. }
                | Self::SystemAction { .. }
                | Self::Keystroke { .. }
        )
    }
    pub(crate) fn write_non_path_duplicate_key_into(&self, out: &mut String) {
        match self {
            // URL path and query can be case-sensitive.
            Self::Url { url } => {
                if crate::url_norm::write_canonical_http_url_into(url, out) {
                    return;
                }
                if let Some(scheme) = self.app_protocol() {
                    out.push_str(&scheme);
                    out.push_str(&url[scheme.len()..]);
                } else {
                    match crate::url_norm::Url::parse(url) {
                        Ok(u) => out.push_str(u.as_str()),
                        Err(_) => out.push_str(url),
                    }
                }
            }
            Self::App { aumid } => {
                out.push_str("5|");
                append_normalized_path(aumid, out);
            }
            Self::SystemAction { action } => {
                out.push_str("6|");
                out.push_str(action.code());
            }
            Self::Keystroke { keys } => {
                out.push_str("7|");
                match crate::hotkey::parse_keystroke(keys) {
                    Ok(spec) => {
                        for b in spec.label.bytes() {
                            out.push(char::from(b.to_ascii_lowercase()));
                        }
                    }
                    Err(_) => {
                        for ch in keys.trim().chars() {
                            out.push(ch.to_ascii_lowercase());
                        }
                    }
                }
            }
            _ => unreachable!("path targets use Store::write_storage_key_into"),
        }
    }

    pub fn duplicate_key(&self) -> String {
        match self {
            Self::Url { url } => {
                let mut key = String::with_capacity(url.len() + 1);
                self.write_non_path_duplicate_key_into(&mut key);
                key
            }
            Self::App { aumid } => {
                let mut key = String::with_capacity(aumid.len() + 2);
                self.write_non_path_duplicate_key_into(&mut key);
                key
            }
            Self::SystemAction { action } => {
                let mut key = String::with_capacity(action.code().len() + 2);
                self.write_non_path_duplicate_key_into(&mut key);
                key
            }
            Self::Keystroke { keys } => {
                let mut key = String::with_capacity(keys.len() + 2);
                self.write_non_path_duplicate_key_into(&mut key);
                key
            }
            Self::Program {
                path,
                arguments,
                working_dir,
                elevated,
                show,
            } => {
                use std::fmt::Write as _;
                let mut key =
                    String::with_capacity(path.len() + arguments.len() + working_dir.len() + 32);
                append_normalized_path(path, &mut key);
                key.push('|');
                key.push_str(arguments);
                key.push('|');
                append_normalized_path(working_dir, &mut key);
                key.push('|');
                key.push_str(if *elevated { "true" } else { "false" });
                key.push('|');
                let _ = write!(key, "{}", show.index());
                key
            }
            Self::Shortcut { path, show } => {
                use std::fmt::Write as _;
                let mut key = String::with_capacity(path.len() + 16);
                let _ = write!(key, "{}", self.kind_index());
                key.push('|');
                append_normalized_path(path, &mut key);
                key.push('|');
                let _ = write!(key, "{}", show.index());
                key
            }
            _ => {
                use std::fmt::Write as _;
                let value = self.value();
                let mut key = String::with_capacity(value.len() + 12);
                let _ = write!(key, "{}", self.kind_index());
                key.push('|');
                append_normalized_path(value, &mut key);
                key
            }
        }
    }
}

fn append_normalized_path(value: &str, result: &mut String) {
    if value.is_ascii() {
        result.extend(value.bytes().map(|byte| {
            char::from(if byte == b'/' {
                b'\\'
            } else {
                byte.to_ascii_lowercase()
            })
        }));
        return;
    }
    if value.contains('Σ') {
        for character in value.to_lowercase().chars() {
            result.push(if character == '/' { '\\' } else { character });
        }
        return;
    }
    for character in value.chars() {
        if character == '/' {
            result.push('\\');
        } else {
            result.extend(character.to_lowercase());
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub position: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Embedded PNG bytes; travels with JSON exports. The database keeps this in its own BLOB
    /// column, so only exports and the shell IPC pay the text encoding.
    #[serde(default, with = "base64_bytes")]
    pub icon: Vec<u8>,
    pub id: i64,
    pub collection_id: i64,
    pub name: String,
    pub aliases: String,
    pub notes: String,
    pub target: Target,
    pub position: i64,
}
/// Serde's default for `Vec<u8>` is a JSON array of integers, which costs about 3.6 text bytes per
/// icon byte and parses one number token per byte. Base64 is 1.33 and decodes in one pass.
mod base64_bytes {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::cell::RefCell;

    thread_local! {
        static ENCODE_BUF: RefCell<String> = const { RefCell::new(String::new()) };
    }

    pub(super) fn serialize<S: serde::Serializer>(
        bytes: &[u8],
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        if bytes.is_empty() {
            serializer.serialize_str("")
        } else {
            ENCODE_BUF.with(|cell| {
                let mut buffer = cell.borrow_mut();
                buffer.clear();
                STANDARD.encode_string(bytes, &mut buffer);
                let result = serializer.serialize_str(&buffer);
                if buffer.capacity() > 64 * 1024 {
                    buffer.clear();
                    buffer.shrink_to(64 * 1024);
                }
                result
            })
        }
    }
    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Vec<u8>, D::Error> {
        struct Base64Visitor;

        impl<'de> serde::de::Visitor<'de> for Base64Visitor {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a base64-encoded string")
            }

            fn visit_str<E: serde::de::Error>(
                self,
                value: &str,
            ) -> std::result::Result<Self::Value, E> {
                if value.is_empty() {
                    Ok(Vec::new())
                } else {
                    let mut decoded = Vec::with_capacity(base64::decoded_len_estimate(value.len()));
                    STANDARD
                        .decode_vec(value.as_bytes(), &mut decoded)
                        .map_err(E::custom)?;
                    Ok(decoded)
                }
            }

            fn visit_string<E: serde::de::Error>(
                self,
                value: String,
            ) -> std::result::Result<Self::Value, E> {
                self.visit_str(&value)
            }
        }

        deserializer.deserialize_str(Base64Visitor)
    }
}
impl Entry {
    #[inline]
    pub fn list_detail(&self) -> std::borrow::Cow<'_, str> {
        if !self.notes.is_empty() {
            let bytes = self.notes.as_bytes();
            if !bytes.contains(&b'\n') && !bytes.contains(&b'\r') {
                let len = bytes.len();
                let first_ok = matches!(bytes[0], 0x21..=0x7E | 0xE4..=0xE9);
                let last = bytes[len - 1];
                let last_ok = (0x21..=0x7E).contains(&last)
                    || (last >= 0x80 && len >= 3 && (0xE4..=0xE9).contains(&bytes[len - 3]));
                if first_ok && last_ok {
                    return std::borrow::Cow::Borrowed(&self.notes);
                }
                let note = self.notes.trim();
                if !note.is_empty() {
                    return std::borrow::Cow::Borrowed(note);
                }
            } else {
                let mut out = String::new();
                for line in self.notes.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(line);
                }
                if !out.is_empty() {
                    return std::borrow::Cow::Owned(out);
                }
            }
        }
        match &self.target {
            Target::SystemAction { action } => std::borrow::Cow::Borrowed(action.label()),
            Target::Program { path, .. }
            | Target::File { path }
            | Target::Folder { path }
            | Target::Shortcut { path, .. } => std::borrow::Cow::Borrowed(path),
            Target::Url { url } => std::borrow::Cow::Borrowed(url),
            Target::App { aumid } => std::borrow::Cow::Borrowed(aumid),
            Target::Keystroke { keys } => std::borrow::Cow::Borrowed(keys),
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.icon.len() > 256 * 1024 {
            return Err(Error::Invalid(
                crate::i18n::t("图标数据过大", "Icon data is too large.").into(),
            ));
        }
        validate_name(&self.name)?;
        if self.aliases.len() > 8192 || self.notes.len() > 32760 {
            return Err(Error::Invalid(
                crate::i18n::t("别名或备注过长", "Aliases or notes are too long.").into(),
            ));
        }
        self.target.validate()
    }
}
pub fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.chars().count() > 200 || name.contains('\0') {
        Err(Error::Invalid(
            crate::i18n::t(
                "名称不能为空，且最多 200 个字符",
                "Name cannot be empty and must be at most 200 characters.",
            )
            .into(),
        ))
    } else {
        Ok(())
    }
}

pub const DEFAULT_UI_SCALE_PERCENT: u16 = 100;
pub const UI_SCALE_MIN_PERCENT: u16 = 80;
pub const UI_SCALE_MAX_PERCENT: u16 = 175;
pub const UI_SCALE_UI_MIN_PERCENT: u16 = 80;
pub const UI_SCALE_UI_MAX_PERCENT: u16 = 150;
pub const UI_SCALE_STEP_PERCENT: u16 = 5;

fn is_default_text_scale(percent: &u16) -> bool {
    *percent == DEFAULT_UI_SCALE_PERCENT
}

pub fn step_ui_scale_percent(current: u16, delta: i32) -> u16 {
    if delta == 0 {
        return DEFAULT_UI_SCALE_PERCENT;
    }
    let step = UI_SCALE_STEP_PERCENT;
    if delta > 0 {
        if current >= UI_SCALE_UI_MAX_PERCENT {
            return UI_SCALE_UI_MAX_PERCENT;
        }
        let clamped = current.max(UI_SCALE_UI_MIN_PERCENT);
        (((clamped / step) + 1) * step).min(UI_SCALE_UI_MAX_PERCENT)
    } else {
        if current <= UI_SCALE_UI_MIN_PERCENT {
            return UI_SCALE_UI_MIN_PERCENT;
        }
        if current > UI_SCALE_UI_MAX_PERCENT {
            return UI_SCALE_UI_MAX_PERCENT;
        }
        let prev = if current.is_multiple_of(step) {
            current.saturating_sub(step)
        } else {
            (current / step) * step
        };
        prev.max(UI_SCALE_UI_MIN_PERCENT)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LinkedFolder {
    pub collection_id: i64,
    pub path: String,
}

/// View overrides for a single group or category. `None` inherits the global default in `Settings`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CollectionView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_size: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_icon_labels: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_line_icon_labels: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_view: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_list: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_view: Option<bool>,
}

pub const MAX_COLLECTION_ICON_PNG_BYTES: usize = 16 * 1024;
pub const MAX_COLLECTION_ICON_EDGE: u32 = 32;
pub const MAX_COLLECTION_ICONS: usize = 256;

/// Small customizable icon attached to a top-level group or subcategory.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CollectionIcon {
    Preset { id: String },
    CustomPng { png_base64: String },
}

/// Curated category-friendly presets backed by compiled `raptim-icons-vec` colored vectors.
pub const COLLECTION_ICON_PRESETS: &[(&str, SystemAction, &str, &str)] = &[
    ("folder", SystemAction::FileExplorer, "文件", "Files"),
    ("apps", SystemAction::AppsSettings, "应用", "Apps"),
    ("desktop", SystemAction::ShowDesktop, "桌面", "Desktop"),
    ("windows", SystemAction::TaskView, "窗口", "Windows"),
    ("terminal", SystemAction::PowerShell, "终端", "Terminal"),
    ("cmd", SystemAction::CommandPrompt, "命令行", "Command"),
    (
        "settings",
        SystemAction::WindowsSettings,
        "设置",
        "Settings",
    ),
    ("control", SystemAction::ControlPanel, "控制", "Control"),
    ("network", SystemAction::NetworkSettings, "网络", "Network"),
    (
        "bluetooth",
        SystemAction::BluetoothSettings,
        "蓝牙",
        "Bluetooth",
    ),
    ("audio", SystemAction::SoundSettings, "音频", "Audio"),
    ("media", SystemAction::MediaPlayPause, "媒体", "Media"),
    ("volume", SystemAction::VolumeUp, "音量", "Volume"),
    ("display", SystemAction::DisplaySettings, "显示", "Display"),
    ("camera", SystemAction::Screenshot, "截图", "Capture"),
    (
        "clipboard",
        SystemAction::ClipboardHistory,
        "剪贴板",
        "Clipboard",
    ),
    ("emoji", SystemAction::EmojiPanel, "表情", "Emoji"),
    ("notes", SystemAction::Notepad, "笔记", "Notes"),
    ("calc", SystemAction::Calculator, "计算", "Calc"),
    ("monitor", SystemAction::TaskManager, "监控", "Monitor"),
    ("hardware", SystemAction::DeviceManager, "设备", "Devices"),
    ("remote", SystemAction::RemoteDesktop, "远程", "Remote"),
    ("power", SystemAction::PowerSettings, "电源", "Power"),
    ("cleanup", SystemAction::DiskCleanup, "清理", "Cleanup"),
];

pub fn collection_icon_preset(id: &str) -> Option<SystemAction> {
    COLLECTION_ICON_PRESETS
        .iter()
        .find_map(|&(preset_id, action, _, _)| (preset_id == id).then_some(action))
}

pub fn encode_collection_icon_png(bytes: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    STANDARD.encode(bytes)
}

/// Validates and decodes a base64-encoded custom collection icon PNG (`<= 16 KiB`, PNG header).
pub fn decode_collection_icon_png(png_base64: &str) -> Result<Vec<u8>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if png_base64.is_empty() {
        return Err(Error::Invalid(
            crate::i18n::t(
                "自定义分组图标数据为空",
                "Custom collection icon data is empty.",
            )
            .into(),
        ));
    }
    let max_b64_len = MAX_COLLECTION_ICON_PNG_BYTES.div_ceil(3) * 4;
    if png_base64.len() > max_b64_len {
        return Err(Error::Invalid(
            crate::i18n::t(
                "自定义分组图标过大（最大 16 KB）",
                "Custom collection icon is too large (max 16 KB).",
            )
            .into(),
        ));
    }
    let decoded = STANDARD.decode(png_base64.as_bytes()).map_err(|_| {
        Error::Invalid(
            crate::i18n::t(
                "自定义分组图标 Base64 无效",
                "Custom collection icon has invalid Base64 data.",
            )
            .into(),
        )
    })?;
    if decoded.is_empty()
        || decoded.len() > MAX_COLLECTION_ICON_PNG_BYTES
        || !decoded.starts_with(b"\x89PNG\r\n\x1a\n")
    {
        return Err(Error::Invalid(
            crate::i18n::t(
                "自定义分组图标必须为不超过 16 KB 的有效 PNG",
                "Custom collection icon must be a valid PNG up to 16 KB.",
            )
            .into(),
        ));
    }
    Ok(decoded)
}

/// Mutually exclusive workspace card layout modes resolved from `Settings` / `CollectionView`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutMode {
    #[default]
    IconGrid,
    Tile,
    RegularList,
    CompactList,
}

/// Resolved view parameters for one collection (global defaults + its override).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectiveView {
    pub icon_size: u8,
    pub show_icon_labels: bool,
    pub single_line_icon_labels: bool,
    pub list_view: bool,
    pub compact_list: bool,
    pub tile_view: bool,
}

impl EffectiveView {
    #[inline]
    pub const fn layout_mode(self) -> LayoutMode {
        if self.list_view {
            if self.compact_list {
                LayoutMode::CompactList
            } else {
                LayoutMode::RegularList
            }
        } else if self.tile_view {
            LayoutMode::Tile
        } else {
            LayoutMode::IconGrid
        }
    }

    #[inline]
    pub fn set_layout_mode(&mut self, mode: LayoutMode) {
        match mode {
            LayoutMode::IconGrid => {
                self.list_view = false;
                self.tile_view = false;
            }
            LayoutMode::Tile => {
                self.list_view = false;
                self.tile_view = true;
            }
            LayoutMode::RegularList => {
                self.list_view = true;
                self.compact_list = false;
                self.tile_view = false;
            }
            LayoutMode::CompactList => {
                self.list_view = true;
                self.compact_list = true;
                self.tile_view = false;
            }
        }
    }

    #[inline]
    pub fn set_icon_grid_size(&mut self, icon_size: u8) {
        self.icon_size = icon_size.min(2);
        self.list_view = false;
        self.tile_view = false;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub hotkey: String,
    pub hotkey_enabled: bool,
    pub pin_shortcut_enabled: bool,
    pub pin_shortcut: String,
    pub summon_at_cursor: bool,
    pub summon_position: Option<u8>,
    pub middle_click_summon: bool,
    pub middle_click_long_press: bool,
    pub middle_click_scope: u8,
    /// Double-click blank desktop area to summon/hide.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub double_click_desktop_summon: bool,
    /// Double-click blank taskbar area to summon/hide.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub double_click_taskbar_summon: bool,
    pub autostart: bool,
    pub theme_mode: u8,
    pub language: u8,
    pub ui_scale_percent: u16,
    /// Installed family name only. An empty name uses the language-specific Fluent stack.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font_family: String,
    #[serde(skip_serializing_if = "is_default_text_scale")]
    pub text_scale_percent: u16,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub center_category_names: bool,
    pub double_click: bool,
    pub type_to_search: bool,
    pub recent_items: bool,
    pub middle_reveal: bool,
    pub double_click_add: bool,
    pub icon_size: u8,
    pub show_icon_labels: bool,
    /// Render icon-grid labels on a single ellipsized line for uniform compact row height.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single_line_icon_labels: bool,
    pub list_view: bool,
    pub compact_list: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tile_view: bool,
    pub hide_category_rail: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_workspace_frame: bool,
    pub edge_hide: bool,
    /// Keep the last docked edge/corner position when hiding after a hotkey/cursor summon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_dock_on_summon: bool,
    pub edge_hover_reveal: bool,
    /// Omit false so existing libraries retain the 0.3.11 side trigger (#25).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub corner_reveal_only: bool,
    pub edge_strip_visible: bool,
    pub edge_strip_width_px: u32,
    pub edge_reveal_delay_ms: u32,
    pub edge_collapse_delay_ms: u32,
    #[serde(rename = "hot_corner_enabled", skip_serializing)]
    pub legacy_corner_enabled: bool,
    #[serde(rename = "hot_corners", skip_serializing)]
    pub legacy_corner_mask: u8,
    #[serde(rename = "hot_corner_delay_ms", skip_serializing)]
    pub legacy_corner_delay_ms: u32,
    pub hide_on_focus_loss: bool,
    pub hover_switch: bool,
    pub hover_delay_ms: u32,
    pub wheel_switch_tabs: bool,
    pub relative_paths: bool,
    pub hide_after_launch: bool,
    pub launch_on_cursor_screen: bool,
    /// Skip the confirmation modal when deleting single or selected entries (8s undo remains).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skip_entry_delete_confirm: bool,
    pub fullscreen_protection: bool,
    /// Opt-in local record of protection decisions; those rows can contain local paths.
    pub protection_log: bool,
    pub protected_apps: Vec<String>,
    /// Subcategories bound to local folders as read-only mirrors (event-driven sync).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked_folders: Vec<LinkedFolder>,
    /// Per-group / per-category view overrides keyed by collection ID.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub collection_views: HashMap<i64, CollectionView>,
    /// Optional small icons assigned to groups or subcategories, keyed by collection ID.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub collection_icons: HashMap<i64, CollectionIcon>,
}
impl Settings {
    pub const SUMMON_POSITION_REMEMBER: u8 = 0;
    pub const SUMMON_POSITION_CURSOR_SCREEN: u8 = 1;
    pub const SUMMON_POSITION_AT_CURSOR: u8 = 2;
    pub const MIDDLE_CLICK_SCOPE_GLOBAL: u8 = 0;
    pub const MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR: u8 = 1;
    pub const DEFAULT_EDGE_REVEAL_DELAY_MS: u32 = 120;
    pub const EDGE_REVEAL_DELAY_MIN_MS: u32 = 0;
    pub const EDGE_REVEAL_DELAY_MAX_MS: u32 = 1000;
    pub const EDGE_REVEAL_DELAY_STEP_MS: u32 = 20;
    pub const DEFAULT_EDGE_COLLAPSE_DELAY_MS: u32 = 250;
    pub const EDGE_COLLAPSE_DELAY_MIN_MS: u32 = 100;
    pub const EDGE_COLLAPSE_DELAY_MAX_MS: u32 = 2000;
    pub const EDGE_COLLAPSE_DELAY_STEP_MS: u32 = 50;
    pub const DEFAULT_HOVER_DELAY_MS: u32 = 350;
    pub const HOVER_DELAY_MIN_MS: u32 = 100;
    pub const HOVER_DELAY_MAX_MS: u32 = 2000;
    pub const HOVER_DELAY_STEP_MS: u32 = 50;

    /// New libraries start with the smaller corner target. Existing settings and backups
    /// that lack this preference use the serialization default instead.
    pub fn for_new_library() -> Self {
        Self {
            corner_reveal_only: true,
            ..Self::default()
        }
    }

    pub fn effective_edge_hide(&self) -> bool {
        self.edge_hide || self.legacy_corner_enabled
    }

    pub fn effective_summon_position(&self) -> u8 {
        self.summon_position.unwrap_or(if self.summon_at_cursor {
            Self::SUMMON_POSITION_AT_CURSOR
        } else {
            Self::SUMMON_POSITION_REMEMBER
        })
    }

    pub fn linked_folder(&self, collection_id: i64) -> Option<&str> {
        self.linked_folders
            .iter()
            .find(|link| link.collection_id == collection_id)
            .map(|link| link.path.as_str())
    }

    pub fn is_linked_category(&self, collection_id: i64) -> bool {
        self.linked_folder(collection_id).is_some()
    }

    pub const fn default_layout_mode(&self) -> LayoutMode {
        if self.list_view {
            if self.compact_list {
                LayoutMode::CompactList
            } else {
                LayoutMode::RegularList
            }
        } else if self.tile_view {
            LayoutMode::Tile
        } else {
            LayoutMode::IconGrid
        }
    }

    pub fn set_default_layout_mode(&mut self, mode: LayoutMode) {
        match mode {
            LayoutMode::IconGrid => {
                self.list_view = false;
                self.tile_view = false;
            }
            LayoutMode::Tile => {
                self.list_view = false;
                self.tile_view = true;
            }
            LayoutMode::RegularList => {
                self.list_view = true;
                self.compact_list = false;
                self.tile_view = false;
            }
            LayoutMode::CompactList => {
                self.list_view = true;
                self.compact_list = true;
                self.tile_view = false;
            }
        }
    }

    /// Returns the effective view for a group or category, inheriting global defaults for unset fields.
    pub fn view_for(&self, collection_id: i64) -> EffectiveView {
        let mut view = EffectiveView {
            icon_size: self.icon_size,
            show_icon_labels: self.show_icon_labels,
            single_line_icon_labels: self.single_line_icon_labels,
            list_view: self.list_view,
            compact_list: self.compact_list,
            tile_view: self.tile_view,
        };
        if let Some(override_view) = self.collection_views.get(&collection_id) {
            if let Some(v) = override_view.icon_size {
                view.icon_size = v;
            }
            if let Some(v) = override_view.show_icon_labels {
                view.show_icon_labels = v;
            }
            if let Some(v) = override_view.single_line_icon_labels {
                view.single_line_icon_labels = v;
            }
            if let Some(v) = override_view.list_view {
                view.list_view = v;
            }
            if let Some(v) = override_view.compact_list {
                view.compact_list = v;
            }
            if let Some(v) = override_view.tile_view {
                view.tile_view = v;
            }
        }
        view
    }

    /// Stores only fields that differ from the global defaults; reverting to the defaults
    /// removes the override so future global changes apply again.
    pub fn set_view_for(&mut self, collection_id: i64, view: EffectiveView) {
        let override_view = CollectionView {
            icon_size: (view.icon_size != self.icon_size).then_some(view.icon_size),
            show_icon_labels: (view.show_icon_labels != self.show_icon_labels)
                .then_some(view.show_icon_labels),
            single_line_icon_labels: (view.single_line_icon_labels != self.single_line_icon_labels)
                .then_some(view.single_line_icon_labels),
            list_view: (view.list_view != self.list_view).then_some(view.list_view),
            compact_list: (view.compact_list != self.compact_list).then_some(view.compact_list),
            tile_view: (view.tile_view != self.tile_view).then_some(view.tile_view),
        };
        if override_view == CollectionView::default() {
            self.collection_views.remove(&collection_id);
        } else {
            self.collection_views.insert(collection_id, override_view);
        }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: crate::hotkey::DEFAULT.into(),
            hotkey_enabled: true,
            pin_shortcut_enabled: true,
            pin_shortcut: crate::hotkey::DEFAULT_PIN.into(),
            summon_at_cursor: false,
            summon_position: None,
            middle_click_summon: false,
            middle_click_long_press: true,
            middle_click_scope: Self::MIDDLE_CLICK_SCOPE_GLOBAL,
            double_click_desktop_summon: false,
            double_click_taskbar_summon: false,
            autostart: false,
            theme_mode: 0,
            language: 0,
            ui_scale_percent: DEFAULT_UI_SCALE_PERCENT,
            font_family: String::new(),
            text_scale_percent: DEFAULT_UI_SCALE_PERCENT,
            center_category_names: false,
            double_click: false,
            type_to_search: false,
            recent_items: true,
            middle_reveal: false,
            double_click_add: false,
            icon_size: 1,
            show_icon_labels: true,
            single_line_icon_labels: false,
            list_view: false,
            compact_list: false,
            tile_view: false,
            hide_category_rail: false,
            hide_workspace_frame: false,
            edge_hide: true,
            keep_dock_on_summon: false,
            edge_hover_reveal: true,
            corner_reveal_only: false,
            edge_strip_visible: true,
            edge_strip_width_px: 1,
            edge_reveal_delay_ms: Self::DEFAULT_EDGE_REVEAL_DELAY_MS,
            edge_collapse_delay_ms: Self::DEFAULT_EDGE_COLLAPSE_DELAY_MS,
            legacy_corner_enabled: false,
            legacy_corner_mask: 0,
            legacy_corner_delay_ms: 0,
            hide_on_focus_loss: false,
            hover_switch: false,
            hover_delay_ms: Self::DEFAULT_HOVER_DELAY_MS,
            wheel_switch_tabs: false,
            relative_paths: false,
            hide_after_launch: false,
            launch_on_cursor_screen: false,
            skip_entry_delete_confirm: false,
            fullscreen_protection: true,
            protection_log: false,
            protected_apps: vec![],
            linked_folders: vec![],
            collection_views: HashMap::new(),
            collection_icons: HashMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub format_version: u32,
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub settings: Settings,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_without_accessing_targets() {
        assert!(
            Target::Url {
                url: "javascript:alert(1)".into()
            }
            .validate()
            .is_err()
        );
        assert!(
            Target::Url {
                url: "https://example.com/a".into()
            }
            .validate()
            .is_ok()
        );
    }
    #[test]
    fn validates_supported_windows_path_forms() {
        let validate = |path: &str| Target::File { path: path.into() }.validate();
        for path in [
            r"C:\Apps\app.exe",
            r"\Program Files\app.exe",
            r"\",
            "/Program Files/app.exe",
            "/",
            r".\app.exe",
            r"..\app.exe",
            "./app.exe",
            "../app.exe",
            r"\\server\share\a.txt",
            r"\\offline\share\中文.txt",
        ] {
            assert!(validate(path).is_ok(), "{path:?}");
        }
        for path in ["relative.exe", r"sub\app.exe", r"\\", "//"] {
            assert!(validate(path).is_err(), "{path:?}");
        }
    }
    #[test]
    fn list_detail_uses_trimmed_notes_or_the_target() {
        let path = r".\Tools\app.exe";
        let mut entry = Entry {
            icon: vec![],
            id: 1,
            collection_id: 2,
            name: "Tool".into(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::File { path: path.into() },
            position: 0,
        };
        for (notes, expected) in [
            ("  Single remark  ", "Single remark"),
            ("  First\r\n\t\r\n Second  \n Third ", "First Second Third"),
            (" \t\n  ", path),
            ("", path),
        ] {
            entry.notes = notes.into();
            assert_eq!(entry.list_detail(), expected);
        }
        entry.notes = "  note  ".into();
        assert!(matches!(
            entry.list_detail(),
            std::borrow::Cow::Borrowed("note")
        ));
        entry.notes.clear();
        assert!(matches!(
            entry.list_detail(),
            std::borrow::Cow::Borrowed(r".\Tools\app.exe")
        ));
        entry.notes = "first\nsecond".into();
        assert!(matches!(entry.list_detail(), std::borrow::Cow::Owned(_)));
    }
    #[test]
    fn older_settings_default_to_standard_list() {
        let settings: Settings = serde_json::from_str(r#"{"list_view":true}"#).unwrap();
        assert!(settings.list_view);
        assert!(!settings.compact_list);
        assert!(settings.show_icon_labels);
        assert!(settings.edge_hover_reveal);
        assert!(!settings.summon_at_cursor);
        assert!(!settings.launch_on_cursor_screen);
        assert_eq!(settings.ui_scale_percent, DEFAULT_UI_SCALE_PERCENT);
    }
    #[test]
    fn legacy_corner_settings_are_read_without_reenabling_global_triggers() {
        let settings: Settings = serde_json::from_str(r#"{"edge_hide":false,"hot_corner_enabled":true,"hot_corners":9,"hot_corner_delay_ms":160}"#).unwrap();
        assert!(settings.effective_edge_hide());
        assert!(
            !serde_json::to_string(&settings)
                .unwrap()
                .contains("hot_corner")
        );
    }

    #[test]
    fn settings_summon_and_edge_defaults_and_effective_position() {
        let defaults = Settings::default();
        assert!(defaults.hotkey_enabled);
        assert_eq!(defaults.summon_position, None);
        assert!(!defaults.middle_click_summon);
        assert!(defaults.middle_click_long_press);
        assert_eq!(
            defaults.middle_click_scope,
            Settings::MIDDLE_CLICK_SCOPE_GLOBAL
        );
        assert_eq!(defaults.edge_reveal_delay_ms, 120);
        assert!(defaults.edge_hover_reveal);
        assert!(defaults.show_icon_labels);
        assert!(!defaults.launch_on_cursor_screen);

        let none_remember = Settings {
            summon_position: None,
            summon_at_cursor: false,
            ..Settings::default()
        };
        assert_eq!(
            none_remember.effective_summon_position(),
            Settings::SUMMON_POSITION_REMEMBER
        );

        let none_cursor = Settings {
            summon_position: None,
            summon_at_cursor: true,
            ..Settings::default()
        };
        assert_eq!(
            none_cursor.effective_summon_position(),
            Settings::SUMMON_POSITION_AT_CURSOR
        );

        let some_screen_false = Settings {
            summon_position: Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
            summon_at_cursor: false,
            ..Settings::default()
        };
        assert_eq!(
            some_screen_false.effective_summon_position(),
            Settings::SUMMON_POSITION_CURSOR_SCREEN
        );

        let some_screen_true = Settings {
            summon_position: Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
            summon_at_cursor: true,
            ..Settings::default()
        };
        assert_eq!(
            some_screen_true.effective_summon_position(),
            Settings::SUMMON_POSITION_CURSOR_SCREEN
        );
    }

    #[test]
    fn keep_dock_on_summon_defaults_false_and_skips_default_serialization() {
        let defaults = Settings::default();
        assert!(!defaults.keep_dock_on_summon);
        let json = serde_json::to_value(&defaults).unwrap();
        assert!(json.get("keep_dock_on_summon").is_none());

        let enabled = Settings {
            keep_dock_on_summon: true,
            ..Settings::default()
        };
        let encoded = serde_json::to_string(&enabled).unwrap();
        assert!(encoded.contains("\"keep_dock_on_summon\":true"));
        let decoded: Settings = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.keep_dock_on_summon);
    }

    #[test]
    fn double_click_summon_defaults_false_skips_default_serialization_and_round_trips() {
        let defaults = Settings::default();
        assert!(!defaults.double_click_desktop_summon);
        assert!(!defaults.double_click_taskbar_summon);
        let json = serde_json::to_value(&defaults).unwrap();
        assert!(json.get("double_click_desktop_summon").is_none());
        assert!(json.get("double_click_taskbar_summon").is_none());

        let enabled = Settings {
            double_click_desktop_summon: true,
            double_click_taskbar_summon: true,
            ..Settings::default()
        };
        let encoded = serde_json::to_string(&enabled).unwrap();
        let decoded: Settings = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.double_click_desktop_summon);
        assert!(decoded.double_click_taskbar_summon);

        let legacy: Settings = serde_json::from_str(r#"{"icon_size":1}"#).unwrap();
        assert!(!legacy.double_click_desktop_summon);
        assert!(!legacy.double_click_taskbar_summon);
    }
    #[test]
    fn ui_scale_steps_cleanly_in_five_percent_increments() {
        assert_eq!(step_ui_scale_percent(100, 1), 105);
        assert_eq!(step_ui_scale_percent(105, 1), 110);
        assert_eq!(step_ui_scale_percent(150, 1), 150);
        assert_eq!(step_ui_scale_percent(100, -1), 95);
        assert_eq!(step_ui_scale_percent(85, -1), 80);
        assert_eq!(step_ui_scale_percent(80, -1), 80);
        assert_eq!(step_ui_scale_percent(125, 0), 100);
        assert_eq!(step_ui_scale_percent(103, 1), 105);
        assert_eq!(step_ui_scale_percent(103, -1), 100);
        assert_eq!(step_ui_scale_percent(175, 1), 150);
        assert_eq!(step_ui_scale_percent(175, -1), 150);
    }
    #[test]
    fn tile_view_defaults_false_omits_when_false_and_roundtrips_when_true() {
        let defaults = Settings::default();
        assert!(!defaults.tile_view);
        let default_json = serde_json::to_string(&defaults).unwrap();
        assert!(!default_json.contains("tile_view"));

        let legacy: Settings = serde_json::from_str(r#"{"list_view":false}"#).unwrap();
        assert!(!legacy.tile_view);

        let enabled = Settings {
            tile_view: true,
            ..Settings::default()
        };
        let enabled_json = serde_json::to_string(&enabled).unwrap();
        assert!(enabled_json.contains(r#""tile_view":true"#));
        let parsed: Settings = serde_json::from_str(&enabled_json).unwrap();
        assert!(parsed.tile_view);
    }
    #[test]
    fn hide_workspace_frame_defaults_false_omits_when_false_and_roundtrips_when_true() {
        let defaults = Settings::default();
        assert!(!defaults.hide_workspace_frame);
        let default_json = serde_json::to_string(&defaults).unwrap();
        assert!(!default_json.contains("hide_workspace_frame"));

        let legacy: Settings = serde_json::from_str(r#"{"hide_category_rail":false}"#).unwrap();
        assert!(!legacy.hide_workspace_frame);

        let enabled = Settings {
            hide_workspace_frame: true,
            ..Settings::default()
        };
        let enabled_json = serde_json::to_string(&enabled).unwrap();
        assert!(enabled_json.contains(r#""hide_workspace_frame":true"#));
        let parsed: Settings = serde_json::from_str(&enabled_json).unwrap();
        assert!(parsed.hide_workspace_frame);
    }
    /// What a person types in the address box, or drags in from a browser tab, has to be enough on
    /// its own; anything that is not a host must stay None so it is never launched.
    #[test]
    fn addresses_without_a_scheme_are_completed_as_https() {
        assert_eq!(
            normalize_url("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_url("  www.example.com/a?b=1#x  ").as_deref(),
            Some("https://www.example.com/a?b=1#x")
        );
        assert_eq!(
            normalize_url("localhost:8080").as_deref(),
            Some("https://localhost:8080")
        );
        assert_eq!(
            normalize_url("Localhost:8080").as_deref(),
            Some("https://Localhost:8080")
        );
        assert_eq!(
            normalize_url("example.com/go?u=https://other.com").as_deref(),
            Some("https://example.com/go?u=https://other.com")
        );
        assert_eq!(
            normalize_url("127.0.0.1:9/p").as_deref(),
            Some("https://127.0.0.1:9/p")
        );
        assert_eq!(
            normalize_url("\"http://example.com/\"").as_deref(),
            Some("http://example.com/"),
            "a written-out scheme is kept exactly as typed"
        );
        for rejected in [
            "",
            "   ",
            "notaurl",
            "C:\\Apps\\app.exe",
            "带 空格",
            "mailto:a b@c.com",
            "ftp://",
            "example.com:port",
            "javascript:alert(1)",
            "https://example.com/my file.html",
            "https://example.com/a\"b",
            "https://example.com/?q=\" --proxy-server=http://127.0.0.1",
            "https://example.com/a\r\nb",
            "https://example.com/a\tb",
            "https://example.com/a\x07b",
            "https://example.com/<tag>",
            "https://example.com/a>b",
            "https://example.com\\path",
        ] {
            assert_eq!(
                normalize_url(rejected),
                None,
                "{rejected} is not an address"
            );
        }
    }

    #[test]
    fn application_links_preserve_payload_and_only_fold_the_scheme() {
        for raw in [
            "steam://rungameid/570",
            "steam://run/730//+map%20Dust/",
            "steam://open/library",
            "vscode://file/C:/Work/Main.rs:42:3",
            "com.epicgames.launcher://apps/Foo%3ABar?action=launch&silent=true",
            "obsidian://open?vault=Work&file=文档%2FNote#Part",
            "my+app.win-2://Open/../A//b?mode=Light#Tab",
            "mailto:a@b.com?subject=Hello%20World",
            "tel:+12345",
            "ms-settings:",
            "ms-settings:display",
            "spotify:track:AbC",
            "magnet:?xt=urn:btih:ABC",
            "ftp://example.com",
        ] {
            assert_eq!(normalize_url(raw).as_deref(), Some(raw));
            let link = Target::Url { url: raw.into() };
            link.validate().unwrap();
            assert!(!link.is_web_url() && link.supports_local_icon());
            let (scheme, rest) = raw.split_once(':').unwrap();
            let upper = Target::Url {
                url: format!("{}:{rest}", scheme.to_ascii_uppercase()),
            };
            assert_eq!(link.duplicate_key(), upper.duplicate_key(), "{raw}");
            assert_eq!(link.duplicate_key(), raw);
            let json = serde_json::to_string(&link).unwrap();
            assert_eq!(serde_json::from_str::<Target>(&json).unwrap(), link);
        }
        assert_eq!(
            normalize_url("example.org/?next=steam://open/library").as_deref(),
            Some("https://example.org/?next=steam://open/library")
        );
        let site = Target::Url {
            url: "HTTPS://Site.Example:443/Path".into(),
        };
        assert!(site.is_web_url() && !site.supports_local_icon());
        assert_eq!(site.duplicate_key(), "https://site.example/Path");
    }

    #[test]
    fn malformed_unsafe_and_local_paths_are_not_application_links() {
        for raw in [
            "steam://",
            "steam:run/730",
            "steam://run/7 30",
            "steam://run/7\n30",
            "steam://run/1\"--test",
            "steam://run/<id>",
            "steam://run/1\0",
            "1scheme://open",
            "a_b://open",
            "C://Tools/x.exe",
            "D:/a.txt",
            r"\\server\file",
            r"steam://run\file",
            "file:///C:/app.exe",
            "JAVASCRIPT://example.com",
            "javascript:alert(1)",
            "data://text/html",
            "vbscript://test",
            "shell://AppsFolder",
            "ms-msdt://test",
            "Title:Chapter",
            "example.com:port",
            "./app.exe",
        ] {
            assert_eq!(normalize_url(raw), None, "{raw:?}");
            assert!(
                Target::Url { url: raw.into() }.validate().is_err(),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn url_validation_rejects_unsafe_raw_characters() {
        for unsafe_url in [
            "https://example.com/my file.html",
            " https://example.com ",
            "https://example.com/a\r\nb",
            "https://example.com/a\tb",
            "https://example.com/a\x07b",
            "https://example.com/a\"b",
            "https://example.com/?q=\" --proxy-server=http://127.0.0.1",
            "https://example.com/<script>",
            "https://example.com/a>b",
            "https://example.com\\path",
        ] {
            assert!(
                Target::Url {
                    url: unsafe_url.into()
                }
                .validate()
                .is_err(),
                "{unsafe_url:?} must be rejected"
            );
        }
        assert!(
            Target::Url {
                url: "https://example.com/路径?a=1&b=2#frag".into()
            }
            .validate()
            .is_ok()
        );
    }
    #[test]
    fn url_paths_remain_case_sensitive() {
        assert_ne!(
            Target::Url {
                url: "https://example.com/A".into()
            }
            .duplicate_key(),
            Target::Url {
                url: "https://example.com/a".into()
            }
            .duplicate_key()
        );
    }

    #[test]
    fn duplicate_keys_match_the_original_normalization() {
        let targets = [
            Target::File {
                path: "C:/Apps/Tool.EXE".into(),
            },
            Target::Folder {
                path: "C:\\文档/项目".into(),
            },
            Target::Shortcut {
                path: "C:/Links/Tool.lnk".into(),
                show: ShowMode::Minimized,
            },
            Target::Program {
                path: "C:/Apps/Tool.EXE".into(),
                arguments: "--Name Value".into(),
                working_dir: "C:/Apps/工作".into(),
                elevated: true,
                show: ShowMode::Maximized,
            },
        ];
        for target in targets {
            let expected = match &target {
                Target::Program {
                    path,
                    arguments,
                    working_dir,
                    elevated,
                    show,
                } => format!(
                    "{}|{}|{}|{}|{}",
                    path.replace('/', "\\").to_lowercase(),
                    arguments,
                    working_dir.replace('/', "\\").to_lowercase(),
                    elevated,
                    show.index()
                ),
                Target::Shortcut { path, show } => format!(
                    "{}|{}|{}",
                    target.kind_index(),
                    path.replace('/', "\\").to_lowercase(),
                    show.index()
                ),
                _ => format!(
                    "{}|{}",
                    target.kind_index(),
                    target.value().replace('/', "\\").to_lowercase()
                ),
            };
            assert_eq!(target.duplicate_key(), expected);
        }
    }

    #[test]
    fn base64_icon_json_roundtrips_empty_and_nonempty_values() {
        for icon in [Vec::new(), vec![0, 1, 2, 127, 128, 255]] {
            let mut entry = Entry {
                icon: icon.clone(),
                id: 1,
                collection_id: 2,
                name: "icon".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::File {
                    path: r"C:\icon.png".into(),
                },
                position: 0,
            };
            let encoded = serde_json::to_string(&entry).unwrap();
            entry.icon.clear();
            let decoded: Entry = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded.icon, icon);
        }
    }
    fn program(show: ShowMode) -> Target {
        Target::Program {
            path: "C:\\Apps\\tool.exe".into(),
            arguments: "--flag".into(),
            working_dir: "C:\\Apps".into(),
            elevated: false,
            show,
        }
    }
    #[test]
    fn window_mode_participates_in_duplicate_keys() {
        // Otherwise 普通 and 最小化 for the same exe would be rejected as the same entry.
        assert_ne!(
            program(ShowMode::Normal).duplicate_key(),
            program(ShowMode::Minimized).duplicate_key()
        );
        assert_eq!(
            program(ShowMode::Maximized).duplicate_key(),
            match program(ShowMode::Maximized) {
                Target::Program {
                    path,
                    arguments,
                    elevated,
                    show,
                    ..
                } => Target::Program {
                    path,
                    arguments,
                    working_dir: "C:/Apps".into(),
                    elevated,
                    show,
                },
                _ => unreachable!(),
            }
            .duplicate_key()
        );
        assert_ne!(
            Target::Shortcut {
                path: "C:\\Links\\tool.lnk".into(),
                show: ShowMode::Normal
            }
            .duplicate_key(),
            Target::Shortcut {
                path: "C:\\Links\\tool.lnk".into(),
                show: ShowMode::Maximized
            }
            .duplicate_key()
        );
    }
    #[test]
    fn with_path_keeps_every_other_field_and_refuses_pathless_targets() {
        let moved = program(ShowMode::Minimized)
            .with_path("D:\\New\\tool.exe")
            .unwrap();
        assert_eq!(
            moved,
            Target::Program {
                path: "D:\\New\\tool.exe".into(),
                arguments: "--flag".into(),
                working_dir: "C:\\Apps".into(),
                elevated: false,
                show: ShowMode::Minimized
            }
        );
        let shortcut = Target::Shortcut {
            path: "C:\\Links\\old.lnk".into(),
            show: ShowMode::Maximized,
        }
        .with_path("C:\\Links\\new.lnk")
        .unwrap();
        assert_eq!(
            shortcut,
            Target::Shortcut {
                path: "C:\\Links\\new.lnk".into(),
                show: ShowMode::Maximized
            }
        );
        assert!(
            Target::Url {
                url: "https://example.com".into()
            }
            .with_path("C:\\x")
            .is_err()
        );
        assert!(
            Target::App {
                aumid: "Example.App!Entry".into()
            }
            .with_path("C:\\x")
            .is_err()
        );
        assert!(program(ShowMode::Normal).relocatable());
        assert!(
            !Target::App {
                aumid: "Example.App!Entry".into()
            }
            .relocatable()
        );
        assert!(
            Target::SystemAction {
                action: SystemAction::ShowDesktop
            }
            .with_path("C:\\x")
            .is_err()
        );
        assert!(
            !Target::SystemAction {
                action: SystemAction::ShowDesktop
            }
            .relocatable()
        );
        assert!(
            Target::Keystroke {
                keys: "Win+D".into()
            }
            .with_path("C:\\x")
            .is_err()
        );
        assert!(
            !Target::Keystroke {
                keys: "Win+D".into()
            }
            .relocatable()
        );
    }

    #[test]
    fn system_actions_and_keystrokes_validate_and_deduplicate() {
        let mut codes = std::collections::HashSet::new();
        for (i, &action) in SystemAction::ALL.iter().enumerate() {
            assert!(codes.insert(action.code()), "duplicate code {:?}", action);
            assert_eq!(SystemAction::from_code(action.code()), Some(action));
            assert_eq!(action.index(), i);
            assert_eq!(SystemAction::from_index(i as i32), action);
            assert!(!action.label_for(crate::i18n::Locale::ZhCn).is_empty());
            assert!(!action.label_for(crate::i18n::Locale::EnUs).is_empty());
            let target = Target::SystemAction { action };
            assert!(target.validate().is_ok());
            let json = serde_json::to_string(&target).unwrap();
            let roundtrip: Target = serde_json::from_str(&json).unwrap();
            assert_eq!(roundtrip, target);
        }
        assert!(SystemAction::Shutdown.is_destructive());
        assert!(SystemAction::Restart.is_destructive());
        assert!(SystemAction::SignOut.is_destructive());
        assert!(!SystemAction::LockScreen.is_destructive());

        let k1 = Target::Keystroke {
            keys: "shift + ctrl + s".into(),
        };
        let k2 = Target::Keystroke {
            keys: "Ctrl+Shift+S".into(),
        };
        assert!(k1.validate().is_ok());
        assert_eq!(k1.duplicate_key(), k2.duplicate_key());
        assert!(
            Target::Keystroke {
                keys: "Win+L".into()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn target_single_pass_deserialize_enforces_strict_schema_and_field_order() {
        // Every variant round-trips and supports `kind` appearing last as well as first.
        let cases = [
            Target::Program {
                path: r"C:\Apps\tool.exe".into(),
                arguments: "--flag".into(),
                working_dir: r"C:\Apps".into(),
                elevated: true,
                show: ShowMode::Maximized,
            },
            Target::File {
                path: r"C:\Docs\readme.md".into(),
            },
            Target::Folder {
                path: r"C:\Docs".into(),
            },
            Target::Url {
                url: "https://example.com/a?b=1".into(),
            },
            Target::Shortcut {
                path: r"C:\Links\a.lnk".into(),
                show: ShowMode::Minimized,
            },
            Target::App {
                aumid: "Example.App!Entry".into(),
            },
            Target::SystemAction {
                action: SystemAction::TaskManager,
            },
            Target::Keystroke {
                keys: "Ctrl+Shift+S".into(),
            },
        ];
        for target in &cases {
            let json = serde_json::to_string(target).unwrap();
            let parsed: Target = serde_json::from_str(&json).unwrap();
            assert_eq!(&parsed, target);
        }

        // `kind` placed last in JSON object.
        assert_eq!(
            serde_json::from_str::<Target>(
                r#"{"show":"maximized","elevated":false,"working_dir":"C:\\","arguments":"","path":"C:\\a.exe","kind":"program"}"#
            )
            .unwrap(),
            Target::Program {
                path: r"C:\a.exe".into(),
                arguments: String::new(),
                working_dir: r"C:\".into(),
                elevated: false,
                show: ShowMode::Maximized,
            }
        );

        // Unknown fields, cross-variant extra fields, duplicate fields, and missing fields all fail.
        for bad in [
            r#"{"kind":"file","path":"C:\\a","extra":1}"#,
            r#"{"kind":"file","path":"C:\\a","url":"https://example.com"}"#,
            r#"{"kind":"url","url":"https://example.com","path":"C:\\a"}"#,
            r#"{"kind":"shortcut","path":"C:\\a.lnk","show":"normal","elevated":false}"#,
            r#"{"kind":"file","kind":"file","path":"C:\\a"}"#,
            r#"{"kind":"file","path":"C:\\a","path":"C:\\b"}"#,
            r#"{"path":"C:\\a"}"#,
            r#"{"kind":"file"}"#,
            r#"{"kind":"program","path":"C:\\a.exe","arguments":"","working_dir":"","elevated":false}"#,
            r#"{"kind":"unknown_variant","path":"C:\\a"}"#,
        ] {
            assert!(
                serde_json::from_str::<Target>(bad).is_err(),
                "expected error for {bad}"
            );
        }

        // list_detail trims Unicode ideographic space (U+3000) while fast-pathing CJK text.
        let mut entry = Entry {
            icon: Vec::new(),
            id: 1,
            collection_id: 2,
            name: "Tool".into(),
            aliases: String::new(),
            notes: "\u{3000}中文备注\u{3000}".into(),
            target: Target::File {
                path: r"C:\a.exe".into(),
            },
            position: 0,
        };
        assert_eq!(entry.list_detail(), "中文备注");
        entry.notes = "基准项目 中文".into();
        assert!(matches!(
            entry.list_detail(),
            std::borrow::Cow::Borrowed("基准项目 中文")
        ));
    }

    #[test]
    fn collection_views_are_independent_and_inherit_global_defaults() {
        let mut settings = Settings::default();
        assert_eq!(
            settings.view_for(2),
            EffectiveView {
                icon_size: 1,
                show_icon_labels: true,
                single_line_icon_labels: false,
                list_view: false,
                compact_list: false,
                tile_view: false,
            }
        );

        // Category 2 switches to standard list; category 3 stays on the global grid default.
        let mut list_view = settings.view_for(2);
        list_view.list_view = true;
        settings.set_view_for(2, list_view);
        assert!(settings.view_for(2).list_view);
        assert!(!settings.view_for(3).list_view);
        assert_eq!(settings.collection_views.len(), 1);
        assert_eq!(settings.collection_views[&2].list_view, Some(true));
        assert!(settings.collection_views[&2].icon_size.is_none());

        // Group 1 (waterfall) keeps its own compact list while category 2 is untouched.
        let mut compact = settings.view_for(1);
        compact.list_view = true;
        compact.compact_list = true;
        settings.set_view_for(1, compact);
        assert!(settings.view_for(1).compact_list);
        assert!(!settings.view_for(2).compact_list);
        assert!(settings.view_for(2).list_view);

        // Reverting to the global default drops the override entirely.
        let defaults = settings.view_for(3);
        settings.set_view_for(2, defaults);
        assert!(!settings.collection_views.contains_key(&2));
        assert_eq!(settings.collection_views.len(), 1);
        assert!(settings.view_for(1).compact_list);

        // Old settings payloads without `collection_views` remain valid.
        let legacy: Settings = serde_json::from_str(r#"{"icon_size":2,"list_view":true}"#).unwrap();
        assert!(legacy.collection_views.is_empty());
        assert!(legacy.view_for(9).list_view);
        assert_eq!(legacy.view_for(9).icon_size, 2);
    }

    #[test]
    fn layout_mode_roundtrips_without_overlapping_flags() {
        let mut settings = Settings::default();
        assert_eq!(settings.default_layout_mode(), LayoutMode::IconGrid);

        for mode in [
            LayoutMode::Tile,
            LayoutMode::RegularList,
            LayoutMode::CompactList,
            LayoutMode::IconGrid,
        ] {
            settings.set_default_layout_mode(mode);
            assert_eq!(settings.default_layout_mode(), mode);
            assert_eq!(settings.view_for(1).layout_mode(), mode);
            assert!(!(settings.list_view && settings.tile_view));
        }

        let mut view = settings.view_for(1);
        view.set_layout_mode(LayoutMode::Tile);
        assert_eq!(view.layout_mode(), LayoutMode::Tile);
        view.set_icon_grid_size(2);
        assert_eq!(view.layout_mode(), LayoutMode::IconGrid);
        assert_eq!(view.icon_size, 2);
    }

    #[test]
    fn skip_entry_delete_confirm_and_single_line_labels_default_false_and_skip_serialization() {
        let defaults = Settings::default();
        assert!(!defaults.skip_entry_delete_confirm);
        assert!(!defaults.single_line_icon_labels);
        assert!(defaults.collection_icons.is_empty());
        let json = serde_json::to_value(&defaults).unwrap();
        assert!(json.get("skip_entry_delete_confirm").is_none());
        assert!(json.get("single_line_icon_labels").is_none());
        assert!(json.get("collection_icons").is_none());

        let mut settings = Settings {
            skip_entry_delete_confirm: true,
            single_line_icon_labels: true,
            ..Settings::default()
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        assert!(encoded.contains("\"skip_entry_delete_confirm\":true"));
        assert!(encoded.contains("\"single_line_icon_labels\":true"));
        let decoded: Settings = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.skip_entry_delete_confirm);
        assert!(decoded.single_line_icon_labels);

        // Per-collection single-line override inherits global and reverts cleanly.
        let mut cat_view = settings.view_for(2);
        assert!(cat_view.single_line_icon_labels);
        cat_view.single_line_icon_labels = false;
        settings.set_view_for(2, cat_view);
        assert!(!settings.view_for(2).single_line_icon_labels);
        assert!(settings.view_for(3).single_line_icon_labels);
        assert_eq!(
            settings.collection_views[&2].single_line_icon_labels,
            Some(false)
        );
        let reverted = settings.view_for(3);
        settings.set_view_for(2, reverted);
        assert!(!settings.collection_views.contains_key(&2));
    }

    #[test]
    fn collection_icon_presets_are_unique_and_png_roundtrips() {
        let mut ids = std::collections::HashSet::new();
        assert!(COLLECTION_ICON_PRESETS.len() >= 20);
        for &(id, action, zh, en) in COLLECTION_ICON_PRESETS {
            assert!(ids.insert(id), "duplicate preset id: {id}");
            assert!(!zh.is_empty() && !en.is_empty());
            assert_eq!(collection_icon_preset(id), Some(action));
            let icon = CollectionIcon::Preset { id: id.into() };
            let encoded = serde_json::to_string(&icon).unwrap();
            assert_eq!(
                serde_json::from_str::<CollectionIcon>(&encoded).unwrap(),
                icon
            );
        }
        assert_eq!(collection_icon_preset("nonexistent"), None);
        assert!(
            serde_json::from_str::<CollectionIcon>(r#"{"kind":"preset","id":"folder","extra":1}"#)
                .is_err()
        );

        let png = b"\x89PNG\r\n\x1a\nfake";
        let b64 = encode_collection_icon_png(png);
        assert_eq!(decode_collection_icon_png(&b64).unwrap(), png);
        assert!(decode_collection_icon_png("").is_err());
        assert!(decode_collection_icon_png("!!!not-base64!!!").is_err());
        assert!(decode_collection_icon_png(&encode_collection_icon_png(b"not-a-png")).is_err());
        let too_big = vec![0x89u8; MAX_COLLECTION_ICON_PNG_BYTES + 1];
        assert!(decode_collection_icon_png(&encode_collection_icon_png(&too_big)).is_err());
    }
}

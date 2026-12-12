use crate::model::{SystemAction, Target};
use slint::Image;
use std::cell::OnceCell;

fn artwork(action: SystemAction) -> &'static [u8] {
    macro_rules! svg {
        ($name:literal) => {
            include_bytes!(concat!("../../ui/icons/system/", $name, ".svg"))
        };
    }
    match action {
        SystemAction::ShowDesktop => svg!("monitor"),
        SystemAction::TaskView => svg!("panels-top-left"),
        SystemAction::Screenshot => svg!("scan"),
        SystemAction::ClipboardHistory => svg!("clipboard-list"),
        SystemAction::EmojiPanel => svg!("smile"),
        SystemAction::LockScreen => svg!("lock-keyhole"),
        SystemAction::ScreenOff => svg!("monitor-off"),
        SystemAction::Sleep => svg!("moon"),
        SystemAction::Hibernate => svg!("bed"),
        SystemAction::SignOut => svg!("log-out"),
        SystemAction::Restart => svg!("rotate-cw"),
        SystemAction::Shutdown => svg!("power"),
        SystemAction::VolumeMute => svg!("volume-x"),
        SystemAction::VolumeUp => svg!("volume-2"),
        SystemAction::VolumeDown => svg!("volume-1"),
        SystemAction::MediaPlayPause => svg!("circle-play"),
        SystemAction::MediaNext => svg!("skip-forward"),
        SystemAction::MediaPrev => svg!("skip-back"),
        SystemAction::FileExplorer => svg!("folder-open"),
        SystemAction::RecycleBin => svg!("trash-2"),
        SystemAction::EmptyRecycleBin => svg!("trash"),
        SystemAction::TaskManager => svg!("activity"),
        SystemAction::Calculator => svg!("calculator"),
        SystemAction::Notepad => svg!("notebook-pen"),
        SystemAction::CommandPrompt => svg!("terminal"),
        SystemAction::PowerShell => svg!("square-terminal"),
        SystemAction::RemoteDesktop => svg!("monitor-up"),
        SystemAction::OnScreenKeyboard => svg!("keyboard"),
        SystemAction::Magnifier => svg!("zoom-in"),
        SystemAction::WindowsSettings => svg!("settings"),
        SystemAction::ControlPanel => svg!("sliders-horizontal"),
        SystemAction::NetworkSettings => svg!("network"),
        SystemAction::BluetoothSettings => svg!("bluetooth"),
        SystemAction::SoundSettings => svg!("headphones"),
        SystemAction::DisplaySettings => svg!("monitor-cog"),
        SystemAction::PowerSettings => svg!("battery-charging"),
        SystemAction::AppsSettings => svg!("layout-grid"),
        SystemAction::StartupApps => svg!("rocket"),
        SystemAction::DeviceManager => svg!("cpu"),
        SystemAction::Services => svg!("cog"),
        SystemAction::DiskCleanup => svg!("hard-drive"),
        SystemAction::RegistryEditor => svg!("blocks"),
    }
}

pub fn system_action_icon(action: SystemAction) -> Image {
    thread_local! {
        static ICONS: [OnceCell<Image>; SystemAction::ALL.len()] = const {
            [const { OnceCell::new() }; SystemAction::ALL.len()]
        };
    }
    ICONS.with(|icons| {
        icons[action.index()]
            .get_or_init(|| Image::load_from_svg_data(artwork(action)).unwrap_or_default())
            .clone()
    })
}

pub fn target_icon(target: &Target, custom: Image) -> Image {
    match target {
        Target::SystemAction { action } if custom.size().width == 0 => system_action_icon(*action),
        _ => custom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_action_has_distinct_decodable_artwork() {
        let mut seen = std::collections::HashSet::new();
        for &action in SystemAction::ALL {
            assert!(seen.insert(artwork(action)), "{action:?}");
            assert!(system_action_icon(action).size().width > 0, "{action:?}");
        }
    }

    #[test]
    fn custom_icon_overrides_the_current_action_until_reset() {
        let target = Target::SystemAction {
            action: SystemAction::Calculator,
        };
        let custom = system_action_icon(SystemAction::Notepad);
        assert_eq!(target_icon(&target, custom.clone()), custom);
        assert_eq!(
            target_icon(&target, Image::default()),
            system_action_icon(SystemAction::Calculator)
        );
    }
}

use crate::model::SystemAction;

pub fn artwork(action: SystemAction) -> &'static [u8] {
    macro_rules! svg {
        ($name:literal) => {
            include_bytes!(concat!("../../../../ui/icons/system/", $name, ".svg"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_action_has_distinct_svg_artwork() {
        let mut seen = std::collections::HashSet::new();
        for &action in SystemAction::ALL {
            let svg = artwork(action);
            assert!(seen.insert(svg), "{action:?}");
            let text = std::str::from_utf8(svg).expect("SVG artwork must be UTF-8");
            assert!(text.contains("<svg"), "{action:?}");
        }
    }
}

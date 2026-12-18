//! The browser's input as egui's, apart from the browser so that it is tested natively

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use egui::{CursorIcon, Key, Modifiers, MouseWheelUnit, PointerButton};

/// The key of a `KeyboardEvent.key`
pub fn key(name: &str) -> Option<Key> {
    Key::from_name(name)
}

/// The text a key types: none for a key that doesn't, or with Ctrl or ⌘
pub fn text(name: &str, modifiers: Modifiers) -> Option<&str> {
    let one = name.chars().count() == 1;
    (one && !modifiers.ctrl && !modifiers.mac_cmd).then_some(name)
}

/// The modifiers of an event: ⌘ is the command key on a Mac, Ctrl elsewhere
pub fn modifiers(alt: bool, ctrl: bool, shift: bool, meta: bool, mac: bool) -> Modifiers {
    Modifiers {
        alt,
        ctrl,
        shift,
        mac_cmd: mac && meta,
        command: if mac { meta } else { ctrl },
    }
}

/// The button of a `MouseEvent.button`
pub fn button(button: i16) -> Option<PointerButton> {
    match button {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Middle),
        2 => Some(PointerButton::Secondary),
        3 => Some(PointerButton::Extra1),
        4 => Some(PointerButton::Extra2),
        _ => None,
    }
}

/// The unit of a `WheelEvent.deltaMode`
pub fn wheel_unit(mode: u32) -> Option<MouseWheelUnit> {
    match mode {
        0 => Some(MouseWheelUnit::Point),
        1 => Some(MouseWheelUnit::Line),
        2 => Some(MouseWheelUnit::Page),
        _ => None,
    }
}

/// How much a pinch on a trackpad zooms, which the browser gives as a wheel with Ctrl: as a
/// native app does
pub fn pinch(delta_y: f32) -> f32 {
    (-0.01 * delta_y).exp()
}

/// The keys whose own action in the page the view takes over while it has the focus: the page
/// doesn't scroll under a viewer played with Space
pub fn taken(key: Key) -> bool {
    matches!(
        key,
        Key::Space | Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
    )
}

/// The CSS cursor of egui's
pub fn cursor(icon: CursorIcon) -> &'static str {
    match icon {
        CursorIcon::None => "none",
        CursorIcon::PointingHand => "pointer",
        CursorIcon::Grab => "grab",
        CursorIcon::Grabbing => "grabbing",
        CursorIcon::Crosshair => "crosshair",
        CursorIcon::Text => "text",
        CursorIcon::Move => "move",
        CursorIcon::AllScroll => "all-scroll",
        CursorIcon::NotAllowed | CursorIcon::NoDrop => "not-allowed",
        CursorIcon::Help => "help",
        CursorIcon::Wait => "wait",
        CursorIcon::Progress => "progress",
        CursorIcon::ZoomIn => "zoom-in",
        CursorIcon::ZoomOut => "zoom-out",
        CursorIcon::ResizeHorizontal | CursorIcon::ResizeEast | CursorIcon::ResizeWest => {
            "ew-resize"
        }
        CursorIcon::ResizeVertical | CursorIcon::ResizeNorth | CursorIcon::ResizeSouth => {
            "ns-resize"
        }
        CursorIcon::ResizeColumn => "col-resize",
        CursorIcon::ResizeRow => "row-resize",
        CursorIcon::ResizeNeSw | CursorIcon::ResizeNorthEast | CursorIcon::ResizeSouthWest => {
            "nesw-resize"
        }
        CursorIcon::ResizeNwSe | CursorIcon::ResizeNorthWest | CursorIcon::ResizeSouthEast => {
            "nwse-resize"
        }
        _ => "default",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_those_of_the_browser() {
        assert_eq!(key(" "), Some(Key::Space));
        assert_eq!(key("ArrowLeft"), Some(Key::ArrowLeft));
        assert_eq!(key("a"), Some(Key::A));
        assert_eq!(key("Dead"), None);
        let none = Modifiers::NONE;
        assert_eq!(text("é", none), Some("é"));
        assert_eq!(text("ArrowLeft", none), None);
        assert_eq!(text("c", modifiers(false, true, false, false, false)), None);
    }

    #[test]
    fn the_command_key_is_that_of_the_system() {
        let mac = modifiers(false, false, false, true, true);
        assert!(mac.command && mac.mac_cmd);
        let windows = modifiers(false, true, false, true, false);
        assert!(windows.command && !windows.mac_cmd);
    }

    #[test]
    fn a_pinch_out_zooms_in() {
        assert!(pinch(-10.0) > 1.0 && pinch(10.0) < 1.0);
        assert_eq!(wheel_unit(1), Some(MouseWheelUnit::Line));
        assert_eq!(button(2), Some(PointerButton::Secondary));
        assert_eq!(cursor(CursorIcon::Grabbing), "grabbing");
    }
}

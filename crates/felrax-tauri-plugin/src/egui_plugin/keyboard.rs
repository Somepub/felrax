use tauri_runtime::window::CursorIcon;
use tauri_runtime_wry::tao::event::KeyEvent;
use tauri_runtime_wry::tao::keyboard::{Key, KeyCode};

pub(super) fn translate_logical_key(key: &Key) -> Option<egui::Key> {
    match key {
        Key::Character(ch) => {
            let ch = ch.chars().next()?;
            match ch {
                'a'..='z' | 'A'..='Z' => {
                    let key_char = ch.to_ascii_uppercase();
                    match key_char {
                        'A' => Some(egui::Key::A),
                        'B' => Some(egui::Key::B),
                        'C' => Some(egui::Key::C),
                        'D' => Some(egui::Key::D),
                        'E' => Some(egui::Key::E),
                        'F' => Some(egui::Key::F),
                        'G' => Some(egui::Key::G),
                        'H' => Some(egui::Key::H),
                        'I' => Some(egui::Key::I),
                        'J' => Some(egui::Key::J),
                        'K' => Some(egui::Key::K),
                        'L' => Some(egui::Key::L),
                        'M' => Some(egui::Key::M),
                        'N' => Some(egui::Key::N),
                        'O' => Some(egui::Key::O),
                        'P' => Some(egui::Key::P),
                        'Q' => Some(egui::Key::Q),
                        'R' => Some(egui::Key::R),
                        'S' => Some(egui::Key::S),
                        'T' => Some(egui::Key::T),
                        'U' => Some(egui::Key::U),
                        'V' => Some(egui::Key::V),
                        'W' => Some(egui::Key::W),
                        'X' => Some(egui::Key::X),
                        'Y' => Some(egui::Key::Y),
                        'Z' => Some(egui::Key::Z),
                        _ => None,
                    }
                }
                '0'..='9' => match ch {
                    '0' => Some(egui::Key::Num0),
                    '1' => Some(egui::Key::Num1),
                    '2' => Some(egui::Key::Num2),
                    '3' => Some(egui::Key::Num3),
                    '4' => Some(egui::Key::Num4),
                    '5' => Some(egui::Key::Num5),
                    '6' => Some(egui::Key::Num6),
                    '7' => Some(egui::Key::Num7),
                    '8' => Some(egui::Key::Num8),
                    '9' => Some(egui::Key::Num9),
                    _ => None,
                },
                ' ' => Some(egui::Key::Space),
                ':' => Some(egui::Key::Colon),
                ',' => Some(egui::Key::Comma),
                '\\' => Some(egui::Key::Backslash),
                '/' => Some(egui::Key::Slash),
                '|' => Some(egui::Key::Pipe),
                '?' => Some(egui::Key::Questionmark),
                '!' => Some(egui::Key::Exclamationmark),
                '[' => Some(egui::Key::OpenBracket),
                ']' => Some(egui::Key::CloseBracket),
                '{' => Some(egui::Key::OpenCurlyBracket),
                '}' => Some(egui::Key::CloseCurlyBracket),
                '`' => Some(egui::Key::Backtick),
                '-' => Some(egui::Key::Minus),
                '.' => Some(egui::Key::Period),
                '+' => Some(egui::Key::Plus),
                '=' => Some(egui::Key::Equals),
                ';' => Some(egui::Key::Semicolon),
                '\'' => Some(egui::Key::Quote),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) fn translate_physical_key(key: &KeyCode) -> Option<egui::Key> {
    match key {
        KeyCode::ArrowDown => Some(egui::Key::ArrowDown),
        KeyCode::ArrowLeft => Some(egui::Key::ArrowLeft),
        KeyCode::ArrowRight => Some(egui::Key::ArrowRight),
        KeyCode::ArrowUp => Some(egui::Key::ArrowUp),
        KeyCode::Escape => Some(egui::Key::Escape),
        KeyCode::Tab => Some(egui::Key::Tab),
        KeyCode::Backspace => Some(egui::Key::Backspace),
        KeyCode::Delete => Some(egui::Key::Delete),
        KeyCode::Enter | KeyCode::NumpadEnter => Some(egui::Key::Enter),
        KeyCode::Space => Some(egui::Key::Space),
        KeyCode::Insert => Some(egui::Key::Insert),
        KeyCode::Home => Some(egui::Key::Home),
        KeyCode::End => Some(egui::Key::End),
        KeyCode::PageUp => Some(egui::Key::PageUp),
        KeyCode::PageDown => Some(egui::Key::PageDown),
        KeyCode::Comma => Some(egui::Key::Comma),
        KeyCode::Period => Some(egui::Key::Period),
        KeyCode::Semicolon => Some(egui::Key::Semicolon),
        KeyCode::Backslash => Some(egui::Key::Backslash),
        KeyCode::Slash | KeyCode::NumpadDivide => Some(egui::Key::Slash),
        KeyCode::BracketLeft => Some(egui::Key::OpenBracket),
        KeyCode::BracketRight => Some(egui::Key::CloseBracket),
        KeyCode::Backquote => Some(egui::Key::Backtick),
        KeyCode::Quote => Some(egui::Key::Quote),
        KeyCode::Cut => Some(egui::Key::Cut),
        KeyCode::Copy => Some(egui::Key::Copy),
        KeyCode::Paste => Some(egui::Key::Paste),
        KeyCode::Minus | KeyCode::NumpadSubtract => Some(egui::Key::Minus),
        KeyCode::NumpadAdd => Some(egui::Key::Plus),
        KeyCode::Equal => Some(egui::Key::Equals),
        KeyCode::Digit0 | KeyCode::Numpad0 => Some(egui::Key::Num0),
        KeyCode::Digit1 | KeyCode::Numpad1 => Some(egui::Key::Num1),
        KeyCode::Digit2 | KeyCode::Numpad2 => Some(egui::Key::Num2),
        KeyCode::Digit3 | KeyCode::Numpad3 => Some(egui::Key::Num3),
        KeyCode::Digit4 | KeyCode::Numpad4 => Some(egui::Key::Num4),
        KeyCode::Digit5 | KeyCode::Numpad5 => Some(egui::Key::Num5),
        KeyCode::Digit6 | KeyCode::Numpad6 => Some(egui::Key::Num6),
        KeyCode::Digit7 | KeyCode::Numpad7 => Some(egui::Key::Num7),
        KeyCode::Digit8 | KeyCode::Numpad8 => Some(egui::Key::Num8),
        KeyCode::Digit9 | KeyCode::Numpad9 => Some(egui::Key::Num9),
        KeyCode::KeyA => Some(egui::Key::A),
        KeyCode::KeyB => Some(egui::Key::B),
        KeyCode::KeyC => Some(egui::Key::C),
        KeyCode::KeyD => Some(egui::Key::D),
        KeyCode::KeyE => Some(egui::Key::E),
        KeyCode::KeyF => Some(egui::Key::F),
        KeyCode::KeyG => Some(egui::Key::G),
        KeyCode::KeyH => Some(egui::Key::H),
        KeyCode::KeyI => Some(egui::Key::I),
        KeyCode::KeyJ => Some(egui::Key::J),
        KeyCode::KeyK => Some(egui::Key::K),
        KeyCode::KeyL => Some(egui::Key::L),
        KeyCode::KeyM => Some(egui::Key::M),
        KeyCode::KeyN => Some(egui::Key::N),
        KeyCode::KeyO => Some(egui::Key::O),
        KeyCode::KeyP => Some(egui::Key::P),
        KeyCode::KeyQ => Some(egui::Key::Q),
        KeyCode::KeyR => Some(egui::Key::R),
        KeyCode::KeyS => Some(egui::Key::S),
        KeyCode::KeyT => Some(egui::Key::T),
        KeyCode::KeyU => Some(egui::Key::U),
        KeyCode::KeyV => Some(egui::Key::V),
        KeyCode::KeyW => Some(egui::Key::W),
        KeyCode::KeyX => Some(egui::Key::X),
        KeyCode::KeyY => Some(egui::Key::Y),
        KeyCode::KeyZ => Some(egui::Key::Z),
        KeyCode::F1 => Some(egui::Key::F1),
        KeyCode::F2 => Some(egui::Key::F2),
        KeyCode::F3 => Some(egui::Key::F3),
        KeyCode::F4 => Some(egui::Key::F4),
        KeyCode::F5 => Some(egui::Key::F5),
        KeyCode::F6 => Some(egui::Key::F6),
        KeyCode::F7 => Some(egui::Key::F7),
        KeyCode::F8 => Some(egui::Key::F8),
        KeyCode::F9 => Some(egui::Key::F9),
        KeyCode::F10 => Some(egui::Key::F10),
        KeyCode::F11 => Some(egui::Key::F11),
        KeyCode::F12 => Some(egui::Key::F12),
        _ => None,
    }
}

fn is_printable(character: char) -> bool {
    !character.is_ascii_control()
        && !(''..='').contains(&character)
        && !('󰀀'..='󿿽').contains(&character)
        && !('􀀀'..='􏿽').contains(&character)
}

pub(super) fn keyboard_text(event: &KeyEvent, modifiers: egui::Modifiers) -> Option<String> {
    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
        return None;
    }

    let text = event.text.or(match &event.logical_key {
        Key::Character(text) => Some(*text),
        _ => None,
    })?;
    let mut text = text
        .chars()
        .filter(|character| is_printable(*character))
        .collect::<String>();
    if text.is_empty() {
        return None;
    }

    if modifiers.shift
        && let Some((plain, shifted)) = shifted_physical_text(&event.physical_key)
        && text == plain
    {
        text.clear();
        text.push_str(shifted);
    }

    Some(text)
}

fn shifted_physical_text(key: &KeyCode) -> Option<(&'static str, &'static str)> {
    match key {
        KeyCode::KeyA => Some(("a", "A")),
        KeyCode::KeyB => Some(("b", "B")),
        KeyCode::KeyC => Some(("c", "C")),
        KeyCode::KeyD => Some(("d", "D")),
        KeyCode::KeyE => Some(("e", "E")),
        KeyCode::KeyF => Some(("f", "F")),
        KeyCode::KeyG => Some(("g", "G")),
        KeyCode::KeyH => Some(("h", "H")),
        KeyCode::KeyI => Some(("i", "I")),
        KeyCode::KeyJ => Some(("j", "J")),
        KeyCode::KeyK => Some(("k", "K")),
        KeyCode::KeyL => Some(("l", "L")),
        KeyCode::KeyM => Some(("m", "M")),
        KeyCode::KeyN => Some(("n", "N")),
        KeyCode::KeyO => Some(("o", "O")),
        KeyCode::KeyP => Some(("p", "P")),
        KeyCode::KeyQ => Some(("q", "Q")),
        KeyCode::KeyR => Some(("r", "R")),
        KeyCode::KeyS => Some(("s", "S")),
        KeyCode::KeyT => Some(("t", "T")),
        KeyCode::KeyU => Some(("u", "U")),
        KeyCode::KeyV => Some(("v", "V")),
        KeyCode::KeyW => Some(("w", "W")),
        KeyCode::KeyX => Some(("x", "X")),
        KeyCode::KeyY => Some(("y", "Y")),
        KeyCode::KeyZ => Some(("z", "Z")),
        KeyCode::Digit0 => Some(("0", ")")),
        KeyCode::Digit1 => Some(("1", "!")),
        KeyCode::Digit2 => Some(("2", "@")),
        KeyCode::Digit3 => Some(("3", "#")),
        KeyCode::Digit4 => Some(("4", "$")),
        KeyCode::Digit5 => Some(("5", "%")),
        KeyCode::Digit6 => Some(("6", "^")),
        KeyCode::Digit7 => Some(("7", "&")),
        KeyCode::Digit8 => Some(("8", "*")),
        KeyCode::Digit9 => Some(("9", "(")),
        KeyCode::Backquote => Some(("`", "~")),
        KeyCode::Minus => Some(("-", "_")),
        KeyCode::Equal => Some(("=", "+")),
        KeyCode::BracketLeft => Some(("[", "{")),
        KeyCode::BracketRight => Some(("]", "}")),
        KeyCode::Backslash => Some(("\\", "|")),
        KeyCode::Semicolon => Some((";", ":")),
        KeyCode::Quote => Some(("'", "\"")),
        KeyCode::Comma => Some((",", "<")),
        KeyCode::Period => Some((".", ">")),
        KeyCode::Slash => Some(("/", "?")),
        _ => None,
    }
}

pub(super) fn is_cut_command(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    key == egui::Key::Cut
        || (modifiers.command && key == egui::Key::X)
        || (cfg!(target_os = "windows") && modifiers.shift && key == egui::Key::Delete)
}

pub(super) fn is_copy_command(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    key == egui::Key::Copy
        || (modifiers.command && key == egui::Key::C)
        || (cfg!(target_os = "windows") && modifiers.ctrl && key == egui::Key::Insert)
}

pub(super) fn is_paste_command(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    key == egui::Key::Paste
        || (modifiers.command && key == egui::Key::V)
        || (cfg!(target_os = "windows") && modifiers.shift && key == egui::Key::Insert)
}

pub(super) fn egui_cursor_to_tauri_cursor(egui_cursor: egui::CursorIcon) -> CursorIcon {
    match egui_cursor {
        egui::CursorIcon::Default => CursorIcon::Default,
        egui::CursorIcon::None => CursorIcon::Default,
        egui::CursorIcon::ContextMenu => CursorIcon::ContextMenu,
        egui::CursorIcon::Help => CursorIcon::Help,
        egui::CursorIcon::PointingHand => CursorIcon::Hand,
        egui::CursorIcon::Progress => CursorIcon::Progress,
        egui::CursorIcon::Wait => CursorIcon::Wait,
        egui::CursorIcon::Cell => CursorIcon::Cell,
        egui::CursorIcon::Crosshair => CursorIcon::Crosshair,
        egui::CursorIcon::Text => CursorIcon::Text,
        egui::CursorIcon::VerticalText => CursorIcon::VerticalText,
        egui::CursorIcon::Alias => CursorIcon::Alias,
        egui::CursorIcon::Copy => CursorIcon::Copy,
        egui::CursorIcon::Move => CursorIcon::Move,
        egui::CursorIcon::NoDrop => CursorIcon::NoDrop,
        egui::CursorIcon::NotAllowed => CursorIcon::NotAllowed,
        egui::CursorIcon::Grab => CursorIcon::Grab,
        egui::CursorIcon::Grabbing => CursorIcon::Grabbing,
        egui::CursorIcon::AllScroll => CursorIcon::AllScroll,
        egui::CursorIcon::ResizeHorizontal => CursorIcon::EwResize,
        egui::CursorIcon::ResizeNeSw => CursorIcon::NeswResize,
        egui::CursorIcon::ResizeNwSe => CursorIcon::NwseResize,
        egui::CursorIcon::ResizeVertical => CursorIcon::NsResize,
        egui::CursorIcon::ZoomIn => CursorIcon::ZoomIn,
        egui::CursorIcon::ZoomOut => CursorIcon::ZoomOut,
        _ => CursorIcon::Default,
    }
}

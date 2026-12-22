//! scrcpy v3.3.1 binary control protocol encoders and Android key/motion constants.

pub const MSG_TYPE_INJECT_KEYCODE: u8 = 0;
pub const MSG_TYPE_INJECT_TEXT: u8 = 1;
pub const MSG_TYPE_INJECT_TOUCH_EVENT: u8 = 2;
pub const MSG_TYPE_INJECT_SCROLL_EVENT: u8 = 3;
pub const MSG_TYPE_BACK_OR_SCREEN_ON: u8 = 4;
pub const MSG_TYPE_SET_CLIPBOARD: u8 = 9;
pub const MSG_TYPE_SET_DISPLAY_POWER: u8 = 10;

pub const DEVICE_MSG_TYPE_CLIPBOARD: u8 = 0;
pub const DEVICE_MSG_TYPE_ACK_CLIPBOARD: u8 = 1;
pub const DEVICE_MSG_TYPE_UHID_OUTPUT: u8 = 2;

pub const POINTER_ID_MOUSE: u64 = u64::MAX; // -1
pub const POINTER_ID_GENERIC_FINGER: u64 = (-2i64) as u64;
pub const POINTER_ID_VIRTUAL_FINGER: u64 = (-3i64) as u64;

pub const AKEY_EVENT_ACTION_DOWN: u8 = 0;
pub const AKEY_EVENT_ACTION_UP: u8 = 1;

pub const AMOTION_EVENT_ACTION_DOWN: u8 = 0;
pub const AMOTION_EVENT_ACTION_UP: u8 = 1;
pub const AMOTION_EVENT_ACTION_MOVE: u8 = 2;
pub const AMOTION_EVENT_ACTION_CANCEL: u8 = 3;

pub const AMOTION_EVENT_BUTTON_PRIMARY: u32 = 1 << 0;

pub const KEYCODE_HOME: u32 = 3;
pub const KEYCODE_BACK: u32 = 4;
pub const KEYCODE_DPAD_UP: u32 = 19;
pub const KEYCODE_DPAD_DOWN: u32 = 20;
pub const KEYCODE_DPAD_LEFT: u32 = 21;
pub const KEYCODE_DPAD_RIGHT: u32 = 22;
pub const KEYCODE_VOLUME_UP: u32 = 24;
pub const KEYCODE_VOLUME_DOWN: u32 = 25;
pub const KEYCODE_POWER: u32 = 26;
pub const KEYCODE_TAB: u32 = 61;
pub const KEYCODE_SPACE: u32 = 62;
pub const KEYCODE_ENTER: u32 = 66;
pub const KEYCODE_DEL: u32 = 67;
pub const KEYCODE_PAGE_UP: u32 = 92;
pub const KEYCODE_PAGE_DOWN: u32 = 93;
pub const KEYCODE_ESCAPE: u32 = 111;
pub const KEYCODE_FORWARD_DEL: u32 = 112;
pub const KEYCODE_MOVE_HOME: u32 = 122;
pub const KEYCODE_MOVE_END: u32 = 123;
pub const KEYCODE_RECENTS: u32 = 187;

pub const INJECT_TEXT_MAX_BYTES: usize = 300;
pub const CLIPBOARD_TEXT_MAX_BYTES: usize = (1 << 18) - 14;

pub fn keycode_from_name(name: &str) -> Option<u32> {
    let normalized = name.trim().to_ascii_lowercase().replace('-', "_");
    match normalized.as_str() {
        "back" => Some(KEYCODE_BACK),
        "home" => Some(KEYCODE_HOME),
        "recents" | "app_switch" | "overview" => Some(KEYCODE_RECENTS),
        "enter" | "return" => Some(KEYCODE_ENTER),
        "backspace" | "del" => Some(KEYCODE_DEL),
        "delete" | "forward_del" => Some(KEYCODE_FORWARD_DEL),
        "power" => Some(KEYCODE_POWER),
        "volume_up" | "vol_up" => Some(KEYCODE_VOLUME_UP),
        "volume_down" | "vol_down" => Some(KEYCODE_VOLUME_DOWN),
        "tab" => Some(KEYCODE_TAB),
        "space" => Some(KEYCODE_SPACE),
        "escape" | "esc" => Some(KEYCODE_ESCAPE),
        "up" | "arrow_up" | "dpad_up" => Some(KEYCODE_DPAD_UP),
        "down" | "arrow_down" | "dpad_down" => Some(KEYCODE_DPAD_DOWN),
        "left" | "arrow_left" | "dpad_left" => Some(KEYCODE_DPAD_LEFT),
        "right" | "arrow_right" | "dpad_right" => Some(KEYCODE_DPAD_RIGHT),
        "page_up" | "pageup" => Some(KEYCODE_PAGE_UP),
        "page_down" | "pagedown" => Some(KEYCODE_PAGE_DOWN),
        "move_home" => Some(KEYCODE_MOVE_HOME),
        "move_end" | "end" => Some(KEYCODE_MOVE_END),
        _ => normalized
            .strip_prefix("keycode:")
            .unwrap_or(&normalized)
            .parse::<u32>()
            .ok(),
    }
}

pub fn float_to_u16fp(f: f32) -> u16 {
    let clamped = f.clamp(0.0, 1.0);
    let scaled = (clamped * 65536.0) as u32;
    scaled.min(0xFFFF) as u16
}

pub fn float_to_i16fp(f: f32) -> i16 {
    let clamped = f.clamp(-1.0, 1.0);
    let scaled = (clamped * 32768.0) as i32;
    scaled.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

pub fn encode_inject_keycode(action: u8, keycode: u32, repeat: u32, metastate: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(14);
    buf.push(MSG_TYPE_INJECT_KEYCODE);
    buf.push(action);
    buf.extend_from_slice(&keycode.to_be_bytes());
    buf.extend_from_slice(&repeat.to_be_bytes());
    buf.extend_from_slice(&metastate.to_be_bytes());
    buf
}

pub fn encode_inject_text(text: &str) -> Vec<u8> {
    let truncated = truncate_utf8(text, INJECT_TEXT_MAX_BYTES);
    let len = truncated.len() as u32;
    let mut buf = Vec::with_capacity(5 + truncated.len());
    buf.push(MSG_TYPE_INJECT_TEXT);
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(truncated.as_bytes());
    buf
}

#[allow(clippy::too_many_arguments)]
pub fn encode_inject_touch(
    action: u8,
    pointer_id: u64,
    x: i32,
    y: i32,
    screen_width: u16,
    screen_height: u16,
    pressure: f32,
    action_button: u32,
    buttons: u32,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(32);
    buf.push(MSG_TYPE_INJECT_TOUCH_EVENT);
    buf.push(action);
    buf.extend_from_slice(&pointer_id.to_be_bytes());
    buf.extend_from_slice(&x.to_be_bytes());
    buf.extend_from_slice(&y.to_be_bytes());
    buf.extend_from_slice(&screen_width.to_be_bytes());
    buf.extend_from_slice(&screen_height.to_be_bytes());
    buf.extend_from_slice(&float_to_u16fp(pressure).to_be_bytes());
    buf.extend_from_slice(&action_button.to_be_bytes());
    buf.extend_from_slice(&buttons.to_be_bytes());
    buf
}

pub fn encode_inject_scroll(
    x: i32,
    y: i32,
    screen_width: u16,
    screen_height: u16,
    hscroll: f32,
    vscroll: f32,
    buttons: u32,
) -> Vec<u8> {
    let h_norm = (hscroll / 16.0).clamp(-1.0, 1.0);
    let v_norm = (vscroll / 16.0).clamp(-1.0, 1.0);
    let mut buf = Vec::with_capacity(21);
    buf.push(MSG_TYPE_INJECT_SCROLL_EVENT);
    buf.extend_from_slice(&x.to_be_bytes());
    buf.extend_from_slice(&y.to_be_bytes());
    buf.extend_from_slice(&screen_width.to_be_bytes());
    buf.extend_from_slice(&screen_height.to_be_bytes());
    buf.extend_from_slice(&float_to_i16fp(h_norm).to_be_bytes());
    buf.extend_from_slice(&float_to_i16fp(v_norm).to_be_bytes());
    buf.extend_from_slice(&buttons.to_be_bytes());
    buf
}

pub fn encode_back_or_screen_on(action: u8) -> Vec<u8> {
    vec![MSG_TYPE_BACK_OR_SCREEN_ON, action]
}

pub fn encode_set_clipboard(sequence: u64, paste: bool, text: &str) -> Vec<u8> {
    let truncated = truncate_utf8(text, CLIPBOARD_TEXT_MAX_BYTES);
    let len = truncated.len() as u32;
    let mut buf = Vec::with_capacity(14 + truncated.len());
    buf.push(MSG_TYPE_SET_CLIPBOARD);
    buf.extend_from_slice(&sequence.to_be_bytes());
    buf.push(u8::from(paste));
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(truncated.as_bytes());
    buf
}

pub fn encode_set_display_power(on: bool) -> Vec<u8> {
    vec![MSG_TYPE_SET_DISPLAY_POWER, u8::from(on)]
}

pub fn split_utf8_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + max_bytes).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            break;
        }
        chunks.push(&text[start..end]);
        start = end;
    }
    chunks
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut idx = max_bytes;
    while !s.is_char_boundary(idx) {
        idx -= 1;
    }
    &s[..idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_control_messages_exact_sizes() {
        let key = encode_inject_keycode(AKEY_EVENT_ACTION_DOWN, KEYCODE_HOME, 0, 0);
        assert_eq!(key.len(), 14);
        assert_eq!(key[0], MSG_TYPE_INJECT_KEYCODE);
        assert_eq!(&key[2..6], &3u32.to_be_bytes());

        let touch = encode_inject_touch(
            AMOTION_EVENT_ACTION_DOWN,
            POINTER_ID_GENERIC_FINGER,
            540,
            1212,
            1080,
            2424,
            1.0,
            AMOTION_EVENT_BUTTON_PRIMARY,
            AMOTION_EVENT_BUTTON_PRIMARY,
        );
        assert_eq!(touch.len(), 32);
        assert_eq!(touch[0], MSG_TYPE_INJECT_TOUCH_EVENT);
        assert_eq!(&touch[22..24], &0xFFFFu16.to_be_bytes());

        let scroll = encode_inject_scroll(540, 1212, 1080, 2424, 0.0, -4.0, 0);
        assert_eq!(scroll.len(), 21);
        assert_eq!(scroll[0], MSG_TYPE_INJECT_SCROLL_EVENT);

        let pwr = encode_set_display_power(false);
        assert_eq!(pwr, vec![10, 0]);

        let clip = encode_set_clipboard(42, true, "hi");
        assert_eq!(clip.len(), 16);
        assert_eq!(clip[0], 9);
        assert_eq!(clip[9], 1);
    }
}

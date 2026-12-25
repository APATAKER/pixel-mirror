pub mod control;
pub mod session;

pub use control::{
    encode_back_or_screen_on, encode_inject_keycode, encode_inject_scroll, encode_inject_text,
    encode_inject_touch, encode_set_clipboard, encode_set_display_power, keycode_from_name,
    AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_CANCEL,
    AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_ACTION_MOVE, AMOTION_EVENT_ACTION_UP,
    AMOTION_EVENT_BUTTON_PRIMARY, KEYCODE_BACK, KEYCODE_DEL, KEYCODE_ENTER, KEYCODE_HOME,
    KEYCODE_POWER, KEYCODE_RECENTS, KEYCODE_VOLUME_DOWN, KEYCODE_VOLUME_UP,
    POINTER_ID_GENERIC_FINGER, POINTER_ID_MOUSE, POINTER_ID_VIRTUAL_FINGER,
};
pub use session::{ScrcpySession, SessionStartConfig, SharedFrame, StatusEvent, StreamHub};

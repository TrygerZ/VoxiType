//! Behavioral tests for platform-aware VoiceCommand keyboard shortcuts.

use enigo::Key;

use crate::injection::command::{command_chord, KeyChord, VoiceCommand};
use crate::injection::letter_key;

#[test]
fn macos_delete_word_uses_option_backspace() {
    assert_eq!(
        command_chord(VoiceCommand::DeleteWord, true),
        Some(KeyChord {
            modifiers: vec![Key::Alt],
            key: Key::Backspace,
        })
    );
}

#[test]
fn non_macos_delete_word_uses_ctrl_backspace() {
    assert_eq!(
        command_chord(VoiceCommand::DeleteWord, false),
        Some(KeyChord {
            modifiers: vec![Key::Control],
            key: Key::Backspace,
        })
    );
}

#[test]
fn macos_redo_uses_cmd_shift_z() {
    assert_eq!(
        command_chord(VoiceCommand::Redo, true),
        Some(KeyChord {
            modifiers: vec![Key::Meta, Key::Shift],
            key: letter_key('z'),
        })
    );
}

#[test]
fn non_macos_redo_uses_ctrl_y() {
    assert_eq!(
        command_chord(VoiceCommand::Redo, false),
        Some(KeyChord {
            modifiers: vec![Key::Control],
            key: letter_key('y'),
        })
    );
}

#[test]
fn standard_combos_adapt_primary_modifier_per_platform() {
    for (cmd, letter) in [
        (VoiceCommand::SelectAll, 'a'),
        (VoiceCommand::Copy, 'c'),
        (VoiceCommand::Paste, 'v'),
        (VoiceCommand::Cut, 'x'),
        (VoiceCommand::Undo, 'z'),
        (VoiceCommand::Save, 's'),
    ] {
        assert_eq!(
            command_chord(cmd, true),
            Some(KeyChord {
                modifiers: vec![Key::Meta],
                key: letter_key(letter),
            }),
            "macOS chord for {cmd:?}"
        );
        assert_eq!(
            command_chord(cmd, false),
            Some(KeyChord {
                modifiers: vec![Key::Control],
                key: letter_key(letter),
            }),
            "non-macOS chord for {cmd:?}"
        );
    }

    for non_chord in [
        VoiceCommand::NewLine,
        VoiceCommand::NewParagraph,
        VoiceCommand::Tab,
        VoiceCommand::Backspace,
        VoiceCommand::Escape,
    ] {
        assert_eq!(command_chord(non_chord, true), None);
        assert_eq!(command_chord(non_chord, false), None);
    }
}

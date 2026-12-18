//! Voice command mode: map spoken phrases to editing keystrokes.
//!
//! When command mode is active, the transcribed text is matched against a set
//! of known commands ("new line", "baris baru", "delete that", ...) and the
//! corresponding key action is simulated instead of injecting the literal text.

use enigo::{Direction, Enigo, Key, Keyboard};

use super::{letter_key, new_enigo};
use crate::error::{AppError, Result};

/// A recognized editing action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceCommand {
    NewLine,
    NewParagraph,
    Tab,
    Backspace,
    DeleteWord,
    SelectAll,
    Copy,
    Paste,
    Cut,
    Undo,
    Redo,
    Save,
    Escape,
}

impl VoiceCommand {
    /// Match a normalized phrase (lowercased, trimmed) to a command.
    pub fn from_phrase(phrase: &str) -> Option<Self> {
        let p = phrase
            .trim()
            .trim_end_matches(['.', '!', '?'])
            .trim()
            .to_lowercase();
        match p.as_str() {
            "new line" | "newline" | "baris baru" | "enter" => Some(Self::NewLine),
            "new paragraph" | "paragraf baru" => Some(Self::NewParagraph),
            "tab" | "indent" => Some(Self::Tab),
            "backspace" | "hapus" | "delete" => Some(Self::Backspace),
            "delete word" | "hapus kata" => Some(Self::DeleteWord),
            "select all" | "pilih semua" => Some(Self::SelectAll),
            "copy" | "salin" => Some(Self::Copy),
            "paste" | "tempel" => Some(Self::Paste),
            "cut" | "potong" => Some(Self::Cut),
            "undo" | "batal" => Some(Self::Undo),
            "redo" | "ulangi" => Some(Self::Redo),
            "save" | "simpan" => Some(Self::Save),
            "escape" | "batalkan" => Some(Self::Escape),
            _ => None,
        }
    }
}

/// Verify that the current foreground window matches the window that was active
/// when capture started. Fails closed: an unverifiable start (no window handle
/// was captured) aborts, and a changed window aborts, so editing macros never
/// run in the wrong application.
pub fn verify_target_window(expected: Option<isize>, current: Option<isize>) -> Result<()> {
    let Some(expected) = expected else {
        tracing::warn!("No target window captured at recording start; aborting command injection");
        return Err(AppError::injection(
            "Command aborted: target window could not be verified",
        ));
    };
    if current != Some(expected) {
        let current_display = current
            .map(|h| h.to_string())
            .unwrap_or_else(|| "none".to_string());
        tracing::warn!(
            "Foreground window changed from {expected} to {current_display}; aborting command injection"
        );
        return Err(AppError::injection(format!(
            "Command aborted: target window changed from {expected} to {current_display}"
        )));
    }
    Ok(())
}

/// Modifier-plus-key chord executed for an editing voice command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyChord {
    pub modifiers: Vec<Key>,
    pub key: Key,
}

pub(crate) fn command_chord(command: VoiceCommand, is_macos: bool) -> Option<KeyChord> {
    let primary = if is_macos { Key::Meta } else { Key::Control };
    let chord = |modifiers: Vec<Key>, key: Key| Some(KeyChord { modifiers, key });
    match command {
        VoiceCommand::DeleteWord => {
            // Option+Backspace (macOS) or Ctrl+Backspace (Win/Linux) deletes the previous word.
            let modifier = if is_macos { Key::Alt } else { Key::Control };
            chord(vec![modifier], Key::Backspace)
        }
        VoiceCommand::Redo if is_macos => chord(vec![Key::Meta, Key::Shift], letter_key('z')),
        VoiceCommand::Redo => chord(vec![Key::Control], letter_key('y')),
        VoiceCommand::SelectAll => chord(vec![primary], letter_key('a')),
        VoiceCommand::Copy => chord(vec![primary], letter_key('c')),
        VoiceCommand::Paste => chord(vec![primary], letter_key('v')),
        VoiceCommand::Cut => chord(vec![primary], letter_key('x')),
        VoiceCommand::Undo => chord(vec![primary], letter_key('z')),
        VoiceCommand::Save => chord(vec![primary], letter_key('s')),
        VoiceCommand::NewLine
        | VoiceCommand::NewParagraph
        | VoiceCommand::Tab
        | VoiceCommand::Backspace
        | VoiceCommand::Escape => None,
    }
}

/// RAII guard that releases every pressed modifier key in reverse order on drop.
struct ModifiersGuard<'a> {
    enigo: &'a mut Enigo,
    pressed: Vec<Key>,
}

impl Drop for ModifiersGuard<'_> {
    fn drop(&mut self) {
        for &key in self.pressed.iter().rev() {
            let _ = self.enigo.key(key, Direction::Release);
        }
    }
}

fn execute_chord(
    enigo: &mut Enigo,
    chord: KeyChord,
    map_err: impl Fn(enigo::InputError) -> AppError,
) -> Result<()> {
    let mut guard = ModifiersGuard {
        enigo,
        pressed: Vec::with_capacity(chord.modifiers.len()),
    };
    for modifier in chord.modifiers {
        guard
            .enigo
            .key(modifier, Direction::Press)
            .map_err(&map_err)?;
        guard.pressed.push(modifier);
    }
    guard
        .enigo
        .key(chord.key, Direction::Click)
        .map_err(&map_err)?;
    Ok(())
}

/// Execute a voice command by simulating the corresponding keystrokes.
pub fn execute(command: VoiceCommand) -> Result<()> {
    let mut enigo = new_enigo()?;

    let map_err = |e| AppError::injection(format!("Keystroke failed: {e}"));

    if let Some(chord) = command_chord(command, cfg!(target_os = "macos")) {
        return execute_chord(&mut enigo, chord, map_err);
    }

    match command {
        VoiceCommand::NewLine => {
            enigo.key(Key::Return, Direction::Click).map_err(map_err)?;
        }
        VoiceCommand::NewParagraph => {
            enigo.key(Key::Return, Direction::Click).map_err(map_err)?;
            enigo.key(Key::Return, Direction::Click).map_err(map_err)?;
        }
        VoiceCommand::Tab => {
            enigo.key(Key::Tab, Direction::Click).map_err(map_err)?;
        }
        VoiceCommand::Backspace => {
            enigo
                .key(Key::Backspace, Direction::Click)
                .map_err(map_err)?;
        }
        VoiceCommand::Escape => {
            enigo.key(Key::Escape, Direction::Click).map_err(map_err)?;
        }
        VoiceCommand::DeleteWord
        | VoiceCommand::SelectAll
        | VoiceCommand::Copy
        | VoiceCommand::Paste
        | VoiceCommand::Cut
        | VoiceCommand::Undo
        | VoiceCommand::Redo
        | VoiceCommand::Save => {
            return Err(AppError::injection(format!(
                "Missing key chord for command {command:?}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Layout-independent letter key for combo commands (excludes `DeleteWord`).
    fn combo_key(command: VoiceCommand) -> Option<Key> {
        if command == VoiceCommand::DeleteWord {
            return None;
        }
        command_chord(command, cfg!(target_os = "macos")).map(|chord| chord.key)
    }

    #[test]
    fn matches_known_phrases_both_languages() {
        assert_eq!(
            VoiceCommand::from_phrase("new line"),
            Some(VoiceCommand::NewLine)
        );
        assert_eq!(
            VoiceCommand::from_phrase("Baris Baru"),
            Some(VoiceCommand::NewLine)
        );
        assert_eq!(
            VoiceCommand::from_phrase("select all"),
            Some(VoiceCommand::SelectAll)
        );
        assert_eq!(
            VoiceCommand::from_phrase("simpan."),
            Some(VoiceCommand::Save)
        );
    }

    #[test]
    fn rejects_unknown_phrases() {
        assert_eq!(VoiceCommand::from_phrase("halo dunia"), None);
        assert_eq!(VoiceCommand::from_phrase(""), None);
    }

    #[test]
    fn combo_commands_map_to_layout_independent_letter_keys() {
        assert_eq!(combo_key(VoiceCommand::SelectAll), Some(letter_key('a')));
        assert_eq!(combo_key(VoiceCommand::Copy), Some(letter_key('c')));
        assert_eq!(combo_key(VoiceCommand::Paste), Some(letter_key('v')));
        assert_eq!(combo_key(VoiceCommand::Cut), Some(letter_key('x')));
        assert_eq!(combo_key(VoiceCommand::Undo), Some(letter_key('z')));
        let expected_redo = if cfg!(target_os = "macos") {
            letter_key('z')
        } else {
            letter_key('y')
        };
        assert_eq!(combo_key(VoiceCommand::Redo), Some(expected_redo));
        assert_eq!(combo_key(VoiceCommand::Save), Some(letter_key('s')));
    }

    #[test]
    fn non_combo_commands_have_no_combo_key() {
        assert_eq!(combo_key(VoiceCommand::NewLine), None);
        assert_eq!(combo_key(VoiceCommand::Tab), None);
        assert_eq!(combo_key(VoiceCommand::Escape), None);
    }

    #[test]
    fn verifies_target_window_matches() {
        assert!(verify_target_window(Some(100), Some(100)).is_ok());

        let err_diff = verify_target_window(Some(100), Some(200)).unwrap_err();
        assert_eq!(err_diff.code, crate::error::ErrorCode::InjectionFailed);

        let err_lost = verify_target_window(Some(100), None).unwrap_err();
        assert_eq!(err_lost.code, crate::error::ErrorCode::InjectionFailed);
    }

    #[test]
    fn verifies_target_window_fails_closed_when_unverifiable() {
        // No window handle captured at start: verification is impossible, so abort.
        let err_unknown = verify_target_window(None, Some(100)).unwrap_err();
        assert_eq!(err_unknown.code, crate::error::ErrorCode::InjectionFailed);

        let err_both_none = verify_target_window(None, None).unwrap_err();
        assert_eq!(err_both_none.code, crate::error::ErrorCode::InjectionFailed);
    }
}

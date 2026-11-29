//! Bounded, locale-independent numeric input for scene and stamp controls.

use winit::keyboard::KeyCode;

pub(crate) struct Draft {
    pub index: usize,
    pub text: String,
    pub range: (f32, f32),
    edited: bool,
}

#[derive(PartialEq, Eq)]
pub(crate) enum Action {
    Redraw,
    Cancel,
    Commit,
    Blur,
}

impl Draft {
    pub fn new(index: usize, value: f32, range: (f32, f32)) -> Self {
        Self {
            index,
            text: value.to_string(),
            range,
            edited: false,
        }
    }

    /// An untouched draft leaves the model (including its precision) intact.
    pub fn value(&self) -> Result<Option<f32>, &'static str> {
        self.edited
            .then(|| parse(&self.text, self.range))
            .transpose()
    }

    pub fn key(&mut self, code: KeyCode, text: Option<&str>) -> Action {
        match code {
            KeyCode::Escape => return Action::Cancel,
            KeyCode::Enter | KeyCode::NumpadEnter => return Action::Commit,
            KeyCode::Tab | KeyCode::F1 | KeyCode::F2 | KeyCode::F3 | KeyCode::F4 => {
                return Action::Blur;
            }
            KeyCode::Backspace | KeyCode::Delete => {
                if !self.edited || code == KeyCode::Delete {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
                self.edited = true;
            }
            _ => {
                let input = text.filter(|s| !s.is_empty()).or(match code {
                    KeyCode::Numpad0 => Some("0"),
                    KeyCode::Numpad1 => Some("1"),
                    KeyCode::Numpad2 => Some("2"),
                    KeyCode::Numpad3 => Some("3"),
                    KeyCode::Numpad4 => Some("4"),
                    KeyCode::Numpad5 => Some("5"),
                    KeyCode::Numpad6 => Some("6"),
                    KeyCode::Numpad7 => Some("7"),
                    KeyCode::Numpad8 => Some("8"),
                    KeyCode::Numpad9 => Some("9"),
                    KeyCode::NumpadDecimal => Some("."),
                    KeyCode::NumpadSubtract => Some("-"),
                    KeyCode::NumpadAdd => Some("+"),
                    _ => None,
                });
                if let Some(input) = input.filter(|s| accepts(s)) {
                    let previous = if self.edited { self.text.len() } else { 0 };
                    if previous + input.len() <= 32 {
                        self.text.truncate(previous);
                        self.text.push_str(input);
                        self.edited = true;
                    }
                }
            }
        }
        Action::Redraw
    }
}

/// Parse a complete finite decimal value within the field's declared range.
fn parse(text: &str, range: (f32, f32)) -> Result<f32, &'static str> {
    if !range.0.is_finite() || !range.1.is_finite() || range.0 > range.1 {
        return Err("invalid numeric field range");
    }
    let value: f32 = text.trim().parse().map_err(|_| "enter a decimal number")?;
    if !value.is_finite() {
        return Err("number must be finite");
    }
    if !(range.0..=range.1).contains(&value) {
        return Err("number is outside the displayed range");
    }
    Ok(value)
}

/// A draft may be incomplete. Validate its syntax and range on commit.
fn accepts(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 32
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_complete_finite_values_and_rejects_invalid_values() {
        for text in ["0", "-1.25", "+3.5", "2e-2"] {
            assert!(parse(text, (-2.0, 4.0)).is_ok(), "{text}");
        }
        for text in ["", "nan", "inf", "1.2.3", "-2.01", "4.01"] {
            assert!(parse(text, (-2.0, 4.0)).is_err(), "{text}");
        }
        assert!(accepts("1.2.3")); // Editable, although it cannot commit.
        assert!(!accepts("λ"));
        assert!(!accepts(&"1".repeat(33)));
    }

    #[test]
    fn first_input_replaces_value_and_preserves_partial_draft() {
        let mut draft = Draft::new(1, 50., (0., 100.));
        assert_eq!(draft.value(), Ok(None));
        draft.key(KeyCode::Digit2, Some("2"));
        draft.key(KeyCode::KeyE, Some("e"));
        assert_eq!(draft.text, "2e");
        assert!(draft.value().is_err());
        draft.key(KeyCode::Numpad1, None);
        assert_eq!(draft.value(), Ok(Some(20.)));
        assert!(draft.key(KeyCode::NumpadEnter, None) == Action::Commit);
    }
}

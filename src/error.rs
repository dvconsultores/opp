//! Fixed error codes for the masking core.
//!
//! Nothing in this module carries text from the request (constitution VII): an error is
//! a reason code plus an optional numeric position.

use std::fmt;

/// The fixed reason codes of the masking core. Messages and statuses: data-model.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// `x-opp` is not in the expected format.
    InvalidMap,
    /// A field rule has an action other than mask, keep or drop.
    UnknownAction,
    /// A type label does not match `^[A-Z][A-Z0-9_]{0,31}$`.
    InvalidType,
    /// An entity value is empty or whitespace only.
    EmptyValue,
    /// One value is declared under two different types.
    ConflictingEntity,
    /// A row value is an object or an array.
    InvalidFieldValue,
    /// A marker names a data block that is not declared.
    UnknownBlock,
    /// A row has a field with no declared action (strict mode).
    UndeclaredField,
    /// Masking could not be completed; nothing may be forwarded.
    MaskingFailed,
}

impl Reason {
    /// Stable machine-readable code.
    pub fn code(self) -> &'static str {
        match self {
            Reason::InvalidMap => "invalid_map",
            Reason::UnknownAction => "unknown_action",
            Reason::InvalidType => "invalid_type",
            Reason::EmptyValue => "empty_value",
            Reason::ConflictingEntity => "conflicting_entity",
            Reason::InvalidFieldValue => "invalid_field_value",
            Reason::UnknownBlock => "unknown_block",
            Reason::UndeclaredField => "undeclared_field",
            Reason::MaskingFailed => "masking_failed",
        }
    }

    /// Fixed human-readable message. Never contains request data.
    pub fn message(self) -> &'static str {
        match self {
            Reason::InvalidMap => "x-opp is not in the expected format",
            Reason::UnknownAction => "field action must be mask, keep or drop",
            Reason::InvalidType => {
                "type label must be uppercase letters, digits or underscores, starting with a letter, at most 32 characters"
            }
            Reason::EmptyValue => "entity value must not be empty",
            Reason::ConflictingEntity => "the same value is declared under two types",
            Reason::InvalidFieldValue => "row values must be text, number, true/false or null",
            Reason::UnknownBlock => "a marker refers to a data block that is not declared",
            Reason::UndeclaredField => "a row has a field with no declared action (strict mode)",
            Reason::MaskingFailed => "masking could not be completed; nothing was forwarded",
        }
    }

    /// HTTP status the proxy layer will use in `002`.
    pub fn status(self) -> u16 {
        match self {
            Reason::MaskingFailed => 500,
            _ => 400,
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// 1-based index of the offending element. Never holds text from the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    /// `entity N`
    Entity(usize),
    /// `block N`
    Block(usize),
    /// `block N, field M`
    BlockField { block: usize, field: usize },
    /// `block N, row R`
    BlockRow { block: usize, row: usize },
    /// `message K`
    Message(usize),
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Position::Entity(n) => write!(f, "entity {n}"),
            Position::Block(n) => write!(f, "block {n}"),
            Position::BlockField { block, field } => write!(f, "block {block}, field {field}"),
            Position::BlockRow { block, row } => write!(f, "block {block}, row {row}"),
            Position::Message(n) => write!(f, "message {n}"),
        }
    }
}

/// A rejection with a fixed reason and an optional position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OppError {
    /// Why the request was rejected.
    pub reason: Reason,
    /// Where it was noticed, if that can be said without quoting the request.
    pub position: Option<Position>,
}

impl OppError {
    pub(crate) fn new(reason: Reason) -> Self {
        Self {
            reason,
            position: None,
        }
    }

    pub(crate) fn at(reason: Reason, position: Position) -> Self {
        Self {
            reason,
            position: Some(position),
        }
    }
}

impl fmt::Display for OppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason.message())?;
        if let Some(position) = self.position {
            write!(f, " ({position})")?;
        }
        Ok(())
    }
}

impl std::error::Error for OppError {}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Reason; 9] = [
        Reason::InvalidMap,
        Reason::UnknownAction,
        Reason::InvalidType,
        Reason::EmptyValue,
        Reason::ConflictingEntity,
        Reason::InvalidFieldValue,
        Reason::UnknownBlock,
        Reason::UndeclaredField,
        Reason::MaskingFailed,
    ];

    #[test]
    fn every_reason_has_code_message_and_status() {
        let expected = [
            ("invalid_map", 400),
            ("unknown_action", 400),
            ("invalid_type", 400),
            ("empty_value", 400),
            ("conflicting_entity", 400),
            ("invalid_field_value", 400),
            ("unknown_block", 400),
            ("undeclared_field", 400),
            ("masking_failed", 500),
        ];
        for (reason, (code, status)) in ALL.iter().zip(expected.iter()) {
            assert_eq!(reason.code(), *code);
            assert_eq!(reason.status(), *status);
            assert!(!reason.message().is_empty());
            assert_eq!(reason.to_string(), *code);
        }
    }

    #[test]
    fn position_display_forms() {
        assert_eq!(Position::Entity(4).to_string(), "entity 4");
        assert_eq!(Position::Block(2).to_string(), "block 2");
        assert_eq!(
            Position::BlockField { block: 2, field: 3 }.to_string(),
            "block 2, field 3"
        );
        assert_eq!(
            Position::BlockRow { block: 2, row: 17 }.to_string(),
            "block 2, row 17"
        );
        assert_eq!(Position::Message(5).to_string(), "message 5");
    }

    #[test]
    fn error_display_is_message_plus_position() {
        let e = OppError::at(
            Reason::UnknownAction,
            Position::BlockField { block: 1, field: 3 },
        );
        assert_eq!(
            e.to_string(),
            "field action must be mask, keep or drop (block 1, field 3)"
        );
        let e = OppError::new(Reason::MaskingFailed);
        assert_eq!(
            e.to_string(),
            "masking could not be completed; nothing was forwarded"
        );
        assert_eq!(
            format!("{e:?}"),
            "OppError { reason: MaskingFailed, position: None }"
        );
    }
}

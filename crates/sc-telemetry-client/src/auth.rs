// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! The telemetry passphrase and the interceptor that sends it as `authorization: Bearer <passphrase>`.

use std::{fmt, sync::Arc};

use tonic::{
    metadata::{Ascii, MetadataValue},
    service::{interceptor::InterceptedService, Interceptor},
    transport::Channel,
    Request, Status,
};

/// The longest passphrase, in bytes, that [`Passphrase::parse`] accepts. The game rejects a longer one.
pub const PASSPHRASE_MAX: usize = 128;

/// What the player sees when the game rejects the passphrase.
pub const PASSPHRASE_HINT: &str =
    "Wrong or missing passphrase. Copy it from Options > Comms, FOIP, VR & Head Tracking in the game.";

/// A channel whose every call carries the passphrase, if there is one.
pub type Link = InterceptedService<Channel, Bearer>;

/// A checked passphrase. `Debug` and `Display` never show it.
#[derive(Clone, PartialEq, Eq)]
pub struct Passphrase(Arc<str>);

/// Why [`Passphrase::parse`] refused a pasted passphrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PassphraseError {
    /// The trimmed passphrase is longer than [`PASSPHRASE_MAX`] bytes.
    #[error("the passphrase is longer than {PASSPHRASE_MAX} characters")]
    TooLong,
    /// The trimmed passphrase holds a byte outside printable ASCII (`0x20..=0x7E`).
    #[error("the passphrase may hold only printable ASCII characters")]
    NotPrintableAscii,
}

impl Passphrase {
    /// Trims what the player pasted; an empty result is no passphrase.
    ///
    /// Returns `Ok(None)` when the trimmed text is empty. Returns an error when the trimmed text
    /// holds a byte outside printable ASCII or is longer than [`PASSPHRASE_MAX`] bytes.
    pub fn parse(pasted: &str) -> Result<Option<Self>, PassphraseError> {
        let trimmed = pasted.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        if !trimmed.bytes().all(|byte| (0x20..0x7f).contains(&byte)) {
            return Err(PassphraseError::NotPrintableAscii);
        }
        if trimmed.len() > PASSPHRASE_MAX {
            return Err(PassphraseError::TooLong);
        }
        Ok(Some(Self(Arc::from(trimmed))))
    }

    fn header(&self) -> MetadataValue<Ascii> {
        let mut value: MetadataValue<Ascii> = format!("Bearer {}", self.0)
            .parse()
            .expect("printable ASCII is a valid metadata value");
        value.set_sensitive(true);
        value
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passphrase(..)")
    }
}

/// Adds `authorization` to every call; with no passphrase, sends none.
#[derive(Clone, Debug, Default)]
pub struct Bearer(Option<MetadataValue<Ascii>>);

impl Bearer {
    /// Makes an interceptor that sends `authorization: Bearer <passphrase>` on every call.
    /// With `None`, it sends no `authorization` header.
    pub fn new(passphrase: Option<&Passphrase>) -> Self {
        Self(passphrase.map(Passphrase::header))
    }
}

impl Interceptor for Bearer {
    fn call(&mut self, mut request: Request<()>) -> Result<Request<()>, Status> {
        if let Some(value) = &self.0 {
            request
                .metadata_mut()
                .insert("authorization", value.clone());
        }
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_passphrase_is_trimmed_and_blank_is_none() {
        let parsed = Passphrase::parse("  pilot-vanguard-missile\n").expect("valid");
        assert_eq!(
            parsed.map(|p| p.header()),
            Some("Bearer pilot-vanguard-missile".parse().expect("ascii"))
        );
        assert_eq!(Passphrase::parse(" \t "), Ok(None));
    }

    #[test]
    fn a_passphrase_outside_printable_ascii_or_too_long_is_refused() {
        assert_eq!(
            Passphrase::parse("pilot-vänguard"),
            Err(PassphraseError::NotPrintableAscii)
        );
        assert_eq!(
            Passphrase::parse("pilot\u{7}x"),
            Err(PassphraseError::NotPrintableAscii)
        );
        assert!(Passphrase::parse(&"a".repeat(PASSPHRASE_MAX)).is_ok());
        assert_eq!(
            Passphrase::parse(&"a".repeat(PASSPHRASE_MAX + 1)),
            Err(PassphraseError::TooLong)
        );
    }

    #[test]
    fn debug_never_shows_the_passphrase() {
        let parsed = Passphrase::parse("secret-words-here").expect("valid");
        assert!(!format!("{parsed:?}").contains("secret"));
        let bearer = Bearer::new(parsed.as_ref());
        assert!(!format!("{bearer:?}").contains("secret"));
    }

    #[test]
    fn the_interceptor_adds_the_header_only_with_a_passphrase() {
        let parsed = Passphrase::parse("a b").expect("valid");
        let request = Bearer::new(parsed.as_ref())
            .call(Request::new(()))
            .expect("passes");
        assert_eq!(
            request
                .metadata()
                .get("authorization")
                .map(|v| v.to_str().ok()),
            Some(Some("Bearer a b"))
        );
        let request = Bearer::new(None).call(Request::new(())).expect("passes");
        assert!(request.metadata().get("authorization").is_none());
    }
}

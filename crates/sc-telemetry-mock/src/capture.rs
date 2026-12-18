// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Capture files: varint-length-delimited `TelemetryStreamResponse` records, no header and no timestamps.

use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
};

use prost::Message;
use sc_telemetry_proto::v1::TelemetryStreamResponse;

/// An error from reading or writing a capture.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    /// The file could not be opened, created, read or written.
    #[error("reading the capture failed: {0}")]
    Io(#[from] io::Error),

    #[error("capture record {index} did not decode: {source}")]
    /// A record is truncated or is not a valid `TelemetryStreamResponse`.
    Decode {
        /// The zero-based index of the record that did not decode.
        index: usize,
        /// The error from `prost`.
        #[source]
        source: prost::DecodeError,
    },
}

/// Writes one frame as a record: its length as a varint, then the encoded message.
pub fn write_frame(out: &mut impl Write, frame: &TelemetryStreamResponse) -> io::Result<()> {
    out.write_all(&frame.encode_length_delimited_to_vec())
}

/// Writes `frames` as consecutive records. An empty slice writes nothing.
pub fn write(out: &mut impl Write, frames: &[TelemetryStreamResponse]) -> io::Result<()> {
    for frame in frames {
        write_frame(out, frame)?;
    }
    Ok(())
}

/// Creates or truncates the file at `path` and writes `frames` to it as a capture.
pub fn write_file(
    path: impl AsRef<Path>,
    frames: &[TelemetryStreamResponse],
) -> Result<(), CaptureError> {
    let mut out = BufWriter::new(File::create(path)?);
    write(&mut out, frames)?;
    out.flush()?;
    Ok(())
}

/// Reads `input` to its end and decodes every record, in order.
///
/// Empty input gives no frames. A truncated or invalid record gives [`CaptureError::Decode`].
pub fn read(input: &mut impl Read) -> Result<Vec<TelemetryStreamResponse>, CaptureError> {
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;

    let mut rest = bytes.as_slice();
    let mut frames = Vec::new();
    while !rest.is_empty() {
        let frame =
            TelemetryStreamResponse::decode_length_delimited(&mut rest).map_err(|source| {
                CaptureError::Decode {
                    index: frames.len(),
                    source,
                }
            })?;
        frames.push(frame);
    }
    Ok(frames)
}

/// Opens the capture at `path` and decodes every record, in order.
pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<TelemetryStreamResponse>, CaptureError> {
    let mut input = BufReader::new(File::open(path)?);
    read(&mut input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample_frames;

    #[test]
    fn frames_survive_a_round_trip() {
        let frames = sample_frames(5);
        let mut buffer = Vec::new();
        write(&mut buffer, &frames).expect("writing to a Vec cannot fail");

        assert_eq!(read(&mut buffer.as_slice()).expect("valid capture"), frames);
    }

    #[test]
    fn an_empty_capture_is_an_empty_file_and_reads_back_as_no_frames() {
        let mut buffer = Vec::new();
        write(&mut buffer, &[]).expect("writing to a Vec cannot fail");
        assert!(buffer.is_empty());
        assert!(read(&mut buffer.as_slice())
            .expect("valid capture")
            .is_empty());
    }

    #[test]
    fn a_record_is_a_varint_length_then_the_message() {
        let frames = sample_frames(1);
        let mut buffer = Vec::new();
        write(&mut buffer, &frames).expect("writing to a Vec cannot fail");

        let payload = frames[0].encode_to_vec();
        let length = u8::try_from(payload.len()).expect("a sample frame is well under 128 bytes");
        assert_eq!(
            buffer[0], length,
            "a short record's length is one varint byte"
        );
        assert_eq!(&buffer[1..], payload.as_slice());
    }

    #[test]
    fn a_truncated_record_is_an_error_and_names_its_index() {
        let frames = sample_frames(3);
        let mut buffer = Vec::new();
        write(&mut buffer, &frames).expect("writing to a Vec cannot fail");
        buffer.truncate(buffer.len() - 1);

        match read(&mut buffer.as_slice()) {
            Err(CaptureError::Decode { index, .. }) => assert_eq!(index, 2),
            other => panic!("expected a decode error at record 2, got {other:?}"),
        }
    }

    #[test]
    fn a_capture_round_trips_through_a_file() {
        let path = std::env::temp_dir().join(format!(
            "sc-telemetry-mock-capture-{}.pb",
            std::process::id()
        ));
        let frames = sample_frames(4);

        write_file(&path, &frames).expect("write the capture");
        assert_eq!(read_file(&path).expect("read it back"), frames);

        std::fs::remove_file(&path).expect("clean up");
    }
}

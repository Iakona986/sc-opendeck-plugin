// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Corrupts encoded `TelemetryStream` messages below tonic, where the shared codec cannot reach.

use std::{
    collections::BTreeSet,
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use bytes::{Bytes, BytesMut};
use http_body::{Body as HttpBody, Frame, SizeHint};
use tonic::{body::Body, server::NamedService, Status};
use tower::Service;

use crate::state::MockState;

const TELEMETRY_STREAM_PATH: &str = "/sc.game.telemetry.v1.GameTelemetryService/TelemetryStream";

// One compression byte plus a `u32` length.
const GRPC_HEADER_LEN: usize = 5;

#[derive(Clone)]
pub(crate) struct CorruptingService<S> {
    inner: S,
    state: Arc<MockState>,
}

impl<S> CorruptingService<S> {
    pub(crate) fn new(inner: S, state: Arc<MockState>) -> Self {
        Self { inner, state }
    }
}

impl<S: NamedService> NamedService for CorruptingService<S> {
    const NAME: &'static str = S::NAME;
}

impl<S> Service<http::Request<Body>> for CorruptingService<S>
where
    S: Service<http::Request<Body>, Response = http::Response<Body>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = http::Response<Body>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let is_stream = request.uri().path() == TELEMETRY_STREAM_PATH;
        let state = Arc::clone(&self.state);
        let future = self.inner.call(request);

        Box::pin(async move {
            let response = future.await?;
            let corrupt = state.corrupt_frames();
            if !is_stream || corrupt.is_empty() {
                return Ok(response);
            }

            let (parts, body) = response.into_parts();
            let body = Body::new(CorruptBody {
                inner: body,
                state,
                corrupt,
                index: 0,
            });
            Ok(http::Response::from_parts(parts, body))
        })
    }
}

struct CorruptBody {
    inner: Body,
    state: Arc<MockState>,
    corrupt: BTreeSet<usize>,
    index: usize,
}

impl HttpBody for CorruptBody {
    type Data = Bytes;
    type Error = Status;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let this = self.get_mut();

        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                Ok(data) => {
                    let index = this.index;
                    this.index += 1;

                    let data = if this.corrupt.contains(&index) {
                        this.state.record_corrupted_frame();
                        corrupt_payload(data)
                    } else {
                        data
                    };
                    Poll::Ready(Some(Ok(Frame::data(data))))
                }
                Err(frame) => Poll::Ready(Some(Ok(frame))),
            },
            other => other,
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

// Keeps the header so prost, not tonic, fails: `0xFF` is a varint that never terminates.
fn corrupt_payload(data: Bytes) -> Bytes {
    if data.len() <= GRPC_HEADER_LEN {
        return data;
    }

    let mut corrupted = BytesMut::from(&data[..]);
    for byte in &mut corrupted[GRPC_HEADER_LEN..] {
        *byte = 0xFF;
    }
    corrupted.freeze()
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;
    use sc_telemetry_proto::v1::TelemetryStreamResponse;

    #[test]
    fn corrupted_payloads_no_longer_decode() {
        let frame = crate::sample_frames(1).remove(0);
        let encoded = frame.encode_to_vec();
        assert!(
            !encoded.is_empty(),
            "sample frames must not encode to zero bytes"
        );

        let mut wire = BytesMut::with_capacity(GRPC_HEADER_LEN + encoded.len());
        wire.extend_from_slice(&[0]);
        wire.extend_from_slice(&(encoded.len() as u32).to_be_bytes());
        wire.extend_from_slice(&encoded);

        let corrupted = corrupt_payload(wire.freeze());
        assert_eq!(
            corrupted.len(),
            GRPC_HEADER_LEN + encoded.len(),
            "corruption must preserve length or the framing breaks instead of the message"
        );
        assert_eq!(
            &corrupted[..GRPC_HEADER_LEN],
            &[0, 0, 0, 0, encoded.len() as u8]
        );
        assert!(
            TelemetryStreamResponse::decode(&corrupted[GRPC_HEADER_LEN..]).is_err(),
            "payload should not decode any more"
        );
    }

    #[test]
    fn payload_free_messages_are_left_alone() {
        let empty = Bytes::from_static(&[0, 0, 0, 0, 0]);
        assert_eq!(corrupt_payload(empty.clone()), empty);
    }
}

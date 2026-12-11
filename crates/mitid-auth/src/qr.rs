//! Construction of MitID's two alternating QR channel-binding frames.

use std::{fmt, time::Duration};

use qrcode::{Color, EcLevel, QrCode, Version, bits::Bits};
use thiserror::Error;

use crate::api;

const QUIET_ZONE_MODULES: usize = 1;
const FIRST_FRAME_HOLD: Duration = Duration::from_secs(2);
const LATER_FRAME_HOLD: Duration = Duration::from_secs(1);
// A version 40 QR code at level M can hold at most 2331 byte-mode bytes.
// JSON framing and escaping use some of that capacity too.
const MAX_BINDING_BYTES: usize = 2 * 2331;

#[derive(Debug, Error)]
pub enum QrError {
    #[error("the QR channel-binding value is empty")]
    EmptyBinding,
    #[error("the QR channel-binding value must be ASCII")]
    NonAsciiBinding,
    #[error("could not serialise the QR payload")]
    Payload(#[from] serde_json::Error),
    #[error("could not encode the QR payload: {0:?}")]
    Encoding(qrcode::types::QrError),
    #[error("the QR encoder returned an invalid matrix shape")]
    MatrixShape,
}

/// A row-major QR bit matrix. `true` is a dark module; the one-module quiet
/// zone used by the reference browser clients is included.
#[derive(Clone, PartialEq, Eq)]
pub struct QrMatrix {
    rows: Vec<Vec<bool>>,
}

impl QrMatrix {
    pub fn rows(&self) -> &[Vec<bool>] {
        &self.rows
    }

    pub fn width(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    pub fn height(&self) -> usize {
        self.rows.len()
    }
}

impl fmt::Debug for QrMatrix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QrMatrix")
            .field("width", &self.width())
            .field("height", &self.height())
            .finish()
    }
}

/// One encoded half of a MitID channel-binding value.
#[derive(Clone)]
pub struct QrFrame {
    payload: String,
    matrix: QrMatrix,
}

impl QrFrame {
    pub fn payload(&self) -> &str {
        &self.payload
    }

    pub fn matrix(&self) -> &QrMatrix {
        &self.matrix
    }
}

impl fmt::Debug for QrFrame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QrFrame")
            .field("matrix", &self.matrix)
            .finish_non_exhaustive()
    }
}

/// The two frames shown in turn. Sequence numbers start at zero: frame 0,
/// frame 1, frame 0, frame 1, and so on.
#[derive(Clone)]
pub struct QrFrames {
    frames: [QrFrame; 2],
    update_count: u64,
}

impl QrFrames {
    pub fn new(channel_binding: &str, update_count: u64) -> Result<Self, QrError> {
        if channel_binding.is_empty() {
            return Err(QrError::EmptyBinding);
        }
        if channel_binding.len() > MAX_BINDING_BYTES {
            return Err(qrcode::types::QrError::DataTooLong.into());
        }
        if !channel_binding.is_ascii() {
            return Err(QrError::NonAsciiBinding);
        }
        let midpoint = channel_binding.len() / 2;
        let (first, second) = channel_binding.split_at(midpoint);
        Ok(Self {
            frames: [
                encode_frame(1, first, update_count)?,
                encode_frame(2, second, update_count)?,
            ],
            update_count,
        })
    }

    pub fn update_count(&self) -> u64 {
        self.update_count
    }

    /// Selects a frame by animation sequence number, not just by part number.
    pub fn frame(&self, sequence: usize) -> &QrFrame {
        // A remainder of two is always in bounds for the two-element array.
        &self.frames[sequence % 2]
    }

    /// The first displayed frame gets two seconds; every later swap gets one.
    /// This is presentation timing observed in reference clients, not a server field.
    pub fn hold_for(&self, sequence: usize) -> Duration {
        if sequence == 0 {
            FIRST_FRAME_HOLD
        } else {
            LATER_FRAME_HOLD
        }
    }
}

impl fmt::Debug for QrFrames {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QrFrames")
            .field("update_count", &self.update_count)
            .finish_non_exhaustive()
    }
}

impl From<qrcode::types::QrError> for QrError {
    fn from(error: qrcode::types::QrError) -> Self {
        Self::Encoding(error)
    }
}

fn encode_byte_payload(payload: &[u8]) -> Result<QrCode, QrError> {
    // Python qrcode, used by the reference clients, keeps this JSON in one
    // byte-mode segment. QrCode::new() instead applies a different mixed-mode
    // optimiser, which produces a different (though valid) matrix.
    for version in 1..=40 {
        let mut bits = Bits::new(Version::Normal(version));
        if let Err(error) = bits.push_byte_data(payload) {
            if error == qrcode::types::QrError::DataTooLong {
                continue;
            }
            return Err(QrError::Encoding(error));
        }
        match bits.push_terminator(EcLevel::M) {
            Ok(()) => return Ok(QrCode::with_bits(bits, EcLevel::M)?),
            Err(qrcode::types::QrError::DataTooLong) => continue,
            Err(error) => return Err(QrError::Encoding(error)),
        }
    }
    Err(QrError::Encoding(qrcode::types::QrError::DataTooLong))
}

fn encode_frame(part: u8, binding_half: &str, update_count: u64) -> Result<QrFrame, QrError> {
    let payload = serde_json::to_string(&api::QrPayload {
        v: 1,
        p: part,
        t: 2,
        h: binding_half,
        uc: update_count,
    })?;
    let code = encode_byte_payload(payload.as_bytes())?;
    let width = code.width();
    let colors = code.to_colors();
    let core = colors
        .chunks(width)
        .map(|row| {
            row.iter()
                .map(|color| *color == Color::Dark)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    if core.len() != width || core.iter().any(|row| row.len() != width) {
        return Err(QrError::MatrixShape);
    }

    let outer_width = width + 2 * QUIET_ZONE_MODULES;
    let mut rows = Vec::with_capacity(outer_width);
    for _ in 0..QUIET_ZONE_MODULES {
        rows.push(vec![false; outer_width]);
    }
    for row in core {
        let mut bordered = Vec::with_capacity(outer_width);
        bordered.extend(std::iter::repeat_n(false, QUIET_ZONE_MODULES));
        bordered.extend(row);
        bordered.extend(std::iter::repeat_n(false, QUIET_ZONE_MODULES));
        rows.push(bordered);
    }
    for _ in 0..QUIET_ZONE_MODULES {
        rows.push(vec![false; outer_width]);
    }

    Ok(QrFrame {
        payload,
        matrix: QrMatrix { rows },
    })
}
